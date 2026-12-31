//! Inspect local intervals without deriving missing or zero-valued measurements.
use super::{Collector, Range, ReadAt, Work, seconds};
use crate::live::origins::Kind;
use crate::store::{Fetched, Key, Measure, Series, Store, Value};
use chrono::{DateTime, Duration, Utc};

// Accumulate the smallest enclosing window of the observed holes. A single
// request can repair several gaps, but cannot exceed the original chunk.
fn include(gaps: &mut Option<Range>, range: Range, from: DateTime<Utc>, to: DateTime<Utc>) {
    let (from, to) = (from.max(range.from), to.min(range.to));
    if from < to {
        *gaps = Some(gaps.map_or(Range { from, to }, |old| Range {
            from: old.from.min(from),
            to: old.to.max(to),
        }));
    }
}

/// For a known scalar chunk previously verified in full, even a missing
/// first/last interval (or all rows) is a hole. Occupied intervals, including
/// estimates, are not repairable by gap-only insertion and are left alone.
pub(super) fn uncovered(values: &[Value], range: Range) -> Option<Range> {
    let mut gaps = None;
    let mut until = range.from;
    for value in values {
        include(&mut gaps, range, until, value.start);
        until = until.max(value.end);
    }
    include(&mut gaps, range, until, range.to);
    gaps
}

/// A multi-series source may never report a particular fuel/storage type.
/// Only infer an interior candidate from that exact series, with two real,
/// contiguous measurements of the same native cadence on either side.
/// Never infer leading/trailing holes, a missing type, or a zero value.
pub(super) fn interior_gaps(values: &[Value], range: Range, gaps: &mut Option<Range>) {
    for window in values.windows(4) {
        let [a, b, c, d] = window else { unreachable!() };
        let cadence = b.end - b.start;
        if window.iter().any(|v| v.estimated)
            || cadence.num_seconds() <= 0
            || cadence > Duration::hours(1)
            || window.iter().any(|v| v.end - v.start != cadence)
            || a.end != b.start
            || c.end != d.start
            || b.end >= c.start
            || (c.start - b.end).num_seconds() % cadence.num_seconds() != 0
        {
            continue;
        }
        include(gaps, range, b.end, c.start);
    }
}

pub(super) fn exact_series<'a>(all: &'a [Series], key: &Key) -> &'a [Value] {
    all.iter()
        .find(|s| s.source == key.source && s.variant == key.variant && s.unit == key.unit)
        .map_or(&[], |s| s.values.as_slice())
}

pub(super) async fn scalar_values(
    store: &Store,
    key: &Key,
    range: Range,
) -> Result<Vec<Series>, sqlx::Error> {
    store
        .read(key.measure, &key.area, range.from, range.to)
        .await
}

pub(super) async fn scalar_complete(
    store: &Store,
    key: &Key,
    range: Range,
) -> Result<bool, sqlx::Error> {
    let all = scalar_values(store, key, range).await?;
    let actual: Vec<_> = exact_series(&all, key)
        .iter()
        .copied()
        .filter(|v| !v.estimated)
        .collect();
    Ok(seconds(&actual, range) == (range.to - range.from).num_seconds())
}

pub(super) async fn local_gap(
    store: &Store,
    collector: &Collector,
    task: &Work,
    state: Fetched,
) -> Result<Option<Range>, sqlx::Error> {
    let range = task.range;
    // Include neighbouring observations at chunk boundaries. Four consecutive
    // hourly observations need at most two hours of context on each side.
    let around = Range {
        from: range.from - Duration::hours(2),
        to: range.to + Duration::hours(2),
    };
    let mut gaps = None;
    let was_full = state
        .covered
        .is_some_and(|(from, to)| from <= range.from && to >= range.to);
    if let Some(key) = task.scalar_key(collector) {
        let all = scalar_values(store, &key, around).await?;
        let values = exact_series(&all, &key);
        if was_full {
            gaps = uncovered(values, range);
        } else {
            interior_gaps(values, range, &mut gaps);
        }
    } else if let ReadAt::Power { zone, origin, .. } = task.read {
        let measures: &[_] = match origin.kind {
            Kind::Generation => &[Measure::Generation],
            Kind::Consumption => &[Measure::Load, Measure::StorageLoad],
            Kind::Settled => return Ok(None),
        };
        let keys: Vec<_> = measures.iter().map(|&m| (m, origin.area(zone))).collect();
        let all = store.read_many(&keys, around.from, around.to).await?;
        for series in all.values().flatten() {
            if series.source == origin.source && series.unit == "MW" {
                interior_gaps(&series.values, range, &mut gaps);
            }
        }
        // Only these origins require every one of these components in a
        // successful full answer. Their absence can be detected even after
        // all rows of a component were withdrawn.
        let fixed: &[_] = match origin.kind {
            Kind::Generation => origin.required_generation_types(),
            Kind::Consumption if !origin.supports_storage() => &[""],
            _ => &[],
        };
        if was_full {
            let measure = if origin.kind == Kind::Consumption {
                Measure::Load
            } else {
                Measure::Generation
            };
            for &variant in fixed {
                let key = Key {
                    measure,
                    area: origin.area(zone),
                    variant: variant.into(),
                    source: origin.source,
                    unit: "MW",
                };
                let series = all
                    .get(&(measure, key.area.clone()))
                    .map_or(&[][..], Vec::as_slice);
                if let Some(gap) = uncovered(exact_series(series, &key), range) {
                    include(&mut gaps, range, gap.from, gap.to);
                }
            }
        }
        // A verified, previously full multi-series chunk has at least one
        // real returned series, but its exact set is not recorded. Do not
        // invent expectations for deleted/absent variants.
    }
    Ok(gaps.map(|mut gap| {
        if matches!(task.read, ReadAt::Grid { direct: true, .. }) {
            // The existing direct ENTSO-E reader accepts whole UTC hours.
            gap.from = DateTime::from_timestamp(gap.from.timestamp().div_euclid(3600) * 3600, 0)
                .unwrap()
                .max(range.from);
            gap.to =
                DateTime::from_timestamp((gap.to.timestamp() + 3599).div_euclid(3600) * 3600, 0)
                    .unwrap()
                    .min(range.to);
        }
        gap
    }))
}
