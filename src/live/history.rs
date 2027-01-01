//! Stored-only hours for the historical zone drawer. This module owns no fetch
//! client, collector or scheduler: moving a slider cannot start a source read.
use super::{
    catalog::{CATALOG, zone_id},
    collect,
    historical_usual::{self, HistoricalUsual},
    net::{Local, allowed_in, uncached},
    origins::{self, Kind, Origin},
    parts,
};
use crate::{
    error::{ApiError, Query},
    rights::{
        Credit,
        private_live::{PRIVATE_LIVE_POWER_SCOPE, can_cache_live},
    },
    store::{Area, Measure, Series, Store, Value},
};
use axum::{Router, extract::State, response::Response, routing::get};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const HOURS: i64 = 24;
const SECONDS: i64 = 3600;

/// One type of production or consumption in a single completed hour.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
pub(super) struct HistoryReading {
    /// Fuel or consumption type, such as solar, load or energy_storage.
    #[serde(rename = "type")]
    pub(super) kind: String,
    /// Mean power over the whole selected hour, or null if not covered.
    #[cfg_attr(test, schema(required = true))]
    pub(super) mw: Option<f64>,
    /// Credit of the source actually chosen for this hour, null without a reading.
    #[cfg_attr(test, schema(required = true))]
    pub(super) source: Option<Credit>,
    /// Published estimated/provisional values, never an interpolation by this API.
    pub(super) estimated: bool,
    /// Disclosed scope omissions or why the value is absent.
    pub(super) missing: Vec<String>,
}
/// One incident physical border in a single completed hour.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct HistoryFlow {
    /// Canonical zone from which positive flow leaves.
    a: String,
    /// Canonical zone into which positive flow enters.
    b: String,
    /// Signed hourly mean, positive a → b. Null is not a measured zero.
    #[cfg_attr(test, schema(required = true))]
    mw: Option<f64>,
    /// Credit of the source actually chosen for this hour, null without a reading.
    #[cfg_attr(test, schema(required = true))]
    source: Option<Credit>,
    /// Whether any contributing interval was marked estimated by the source.
    estimated: bool,
}
/// Reported power components aligned to one completed UTC hour.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct HistoryHour {
    /// Inclusive UTC start.
    start: DateTime<Utc>,
    /// Exclusive UTC end.
    end: DateTime<Utc>,
    /// Generation readings by known type, in MW.
    generation: Vec<HistoryReading>,
    /// Total load in MW, excluding storage; null without a full-hour reading.
    #[cfg_attr(test, schema(required = true))]
    load: Option<HistoryReading>,
    /// Empty when no storage series has been reported in this window; not a measured zero.
    storage: Vec<HistoryReading>,
    /// Every catalog border incident on the zone, even when not reported.
    flows: Vec<HistoryFlow>,
    /// All known expected components cover this hour with no disclosed omissions.
    /// This does not prove that the sources report all physical production or use.
    comparable: bool,
    /// Named missing or incomplete generation, consumption, storage and borders.
    missing: Vec<String>,
}
/// Stored per-hour readings for a selected bidding zone.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct ZoneHistory {
    #[cfg_attr(test, schema(schema_with = super::api::private_live_zone_history))]
    mode: &'static str,
    /// Canonical catalog ID of the selected zone.
    zone: String,
    /// The end of the last completed UTC hour (the selected instant, exclusive).
    at: DateTime<Utc>,
    /// Exactly 24 consecutive completed UTC hours, oldest first. Stored data may
    /// have been revised since the selected time; no later delivery interval is used.
    #[cfg_attr(test, schema(min_items = 24, max_items = 24))]
    hours: Vec<HistoryHour>,
    /// Historically aligned seasonal usual production for the last completed hour.
    usual: HistoricalUsual,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(utoipa::IntoParams))]
#[cfg_attr(test, into_params(parameter_in = Query))]
struct Selection {
    /// Canonical catalog ID of the bidding zone.
    zone: String,
    /// A completed UTC hour boundary, exclusive end of the window.
    at: DateTime<Utc>,
}

/// One source's stored series, carrying its own credit and disclosure.
struct Candidate<'a> {
    points: &'a [Value],
    source: Credit,
    missing: Vec<String>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Mean {
    pub(super) mw: f64,
    pub(super) estimated: bool,
}

/// Require contiguous coverage; refuse gaps, overlaps, multi-hour/daily data,
/// and any delivery interval ending after the selected instant. A zero is data.
pub(super) fn hourly(points: &[Value], start: DateTime<Utc>, at: DateTime<Utc>) -> Option<Mean> {
    let end = start + Duration::hours(1);
    let mut cursor = start;
    let mut energy = 0.0;
    let mut estimated = false;
    for p in points.iter().filter(|p| p.start < end && p.end > start) {
        if p.legacy_unverified
            || p.end > at
            || p.end <= p.start
            || p.end - p.start > Duration::hours(1)
            || !p.value.is_finite()
        {
            return None;
        }
        let first = p.start.max(start);
        let last = p.end.min(end);
        if first != cursor || last <= first {
            return None;
        }
        energy += (last - first).num_seconds() as f64 * p.value;
        cursor = last;
        estimated |= p.estimated;
    }
    (cursor == end).then_some(Mean {
        mw: energy / SECONDS as f64,
        estimated,
    })
}

impl HistoryReading {
    fn absent(kind: &str) -> Self {
        Self {
            kind: kind.into(),
            mw: None,
            source: None,
            estimated: false,
            missing: vec!["No complete hourly reading".into()],
        }
    }
    fn from(kind: &str, candidate: &Candidate<'_>, mean: Mean) -> Self {
        Self {
            kind: kind.into(),
            mw: Some(mean.mw),
            source: Some(candidate.source),
            estimated: mean.estimated,
            missing: candidate.missing.clone(),
        }
    }
    fn complete(&self) -> bool {
        self.mw.is_some() && self.missing.is_empty()
    }
}

type Stored = BTreeMap<(Measure, Area), Vec<Series>>;
type Types<'a> = BTreeMap<String, Candidate<'a>>;

fn for_origin<'a>(
    stored: &'a Stored,
    origin: &Origin,
    zone: &str,
    measure: Measure,
    at: DateTime<Utc>,
) -> Types<'a> {
    let Some(source) = allowed_in(PRIVATE_LIVE_POWER_SCOPE, origin.source, origin.rights) else {
        return Types::new();
    };
    stored
        .get(&(measure, origin.area(zone)))
        .into_iter()
        .flatten()
        .filter(|s| {
            s.source == origin.source
                && s.unit == "MW"
                && known(&s.values, at)
                && (measure == Measure::Load) == s.variant.is_empty()
        })
        .map(|s| {
            let kind = if measure == Measure::Load {
                "load"
            } else {
                &s.variant
            };
            let mut missing: Vec<_> = origin
                .without(kind)
                .into_iter()
                .map(str::to_owned)
                .collect();
            // Elexon's figures for GB are for the transmission grid. Both its
            // generation and consumption exclude small plants on local grids
            // (see origins::described); even a fully aligned hour is partial.
            if zone == "GB" && origin.source == "elexon" {
                missing.push("Small plants on local distribution grids".into());
            }
            (
                kind.to_owned(),
                Candidate {
                    points: &s.values,
                    source,
                    missing,
                },
            )
        })
        .collect()
}

// Only historically applicable sub-hourly/hourly series establish a roster.
// A future-only interval or a daily average cannot make a type look expected.
fn known(points: &[Value], at: DateTime<Utc>) -> bool {
    points.iter().any(|p| {
        p.end <= at
            && p.end > p.start
            && (p.legacy_unverified || p.end - p.start <= Duration::hours(1))
    })
}

fn expected(types: &[Types<'_>]) -> BTreeSet<String> {
    types
        .iter()
        .flat_map(|origin| origin.keys().cloned())
        .collect()
}

/// Respect primary origin first. The generation sources may group fuels
/// differently; never add a second origin's unmatched categories to a first
/// origin's total. Same-type fallback values can be shown if the first origin
/// knows that type, with mixed-source coverage explicitly marked incomplete.
/// If no primary type covers this hour, select the next origin.
fn generation(
    types: &[Types<'_>],
    expected: &BTreeSet<String>,
    start: DateTime<Utc>,
    at: DateTime<Utc>,
) -> Vec<HistoryReading> {
    let present = types.iter().position(|origin| {
        origin
            .values()
            .any(|c| hourly(c.points, start, at).is_some())
    });
    expected
        .iter()
        .map(|kind| {
            let Some(first) = present else {
                return HistoryReading::absent(kind);
            };
            let Some(known_type) = types[first].get(kind) else {
                return HistoryReading::absent(kind);
            };
            if let Some(mean) = hourly(known_type.points, start, at) {
                return HistoryReading::from(kind, known_type, mean);
            }
            if let Some((c, mean)) = types[first + 1..]
                .iter()
                .filter_map(|origin| origin.get(kind))
                .find_map(|c| hourly(c.points, start, at).map(|mean| (c, mean)))
            {
                let mut row = HistoryReading::from(kind, c, mean);
                row.missing
                    .push("Different generation sources contribute to this hour".into());
                return row;
            }
            HistoryReading::absent(kind)
        })
        .collect()
}

/// Load and storage only combine identical named measures. A fallback is
/// permitted for a *whole* hour, never stitched between providers.
fn selected(
    types: &[Types<'_>],
    kind: &str,
    start: DateTime<Utc>,
    at: DateTime<Utc>,
) -> HistoryReading {
    types
        .iter()
        .filter_map(|origin| origin.get(kind))
        .find_map(|c| hourly(c.points, start, at).map(|mean| HistoryReading::from(kind, c, mean)))
        .unwrap_or_else(|| HistoryReading::absent(kind))
}

/// Germany's own grid control areas are stored separately. Only fill a type
/// without its national figure; every missing control area is named. We never
/// use the current job's timestamps as evidence of historical coverage.
fn german(
    stored: &Stored,
    rows: &mut Vec<HistoryReading>,
    start: DateTime<Utc>,
    at: DateTime<Utc>,
) {
    let Some(source) = parts::credit() else {
        return;
    };
    for (kind, _, operators) in parts::TYPES {
        let idx = rows.iter().position(|r| r.kind == kind);
        if idx.is_some_and(|i| rows[i].mw.is_some()) {
            continue;
        }
        let mut missing = Vec::new();
        let mut count = 0;
        let mut mw = 0.0;
        let mut estimated = false;
        for (name, area, _) in operators {
            let found = stored
                .get(&(Measure::Generation, Area::Zone((*area).into())))
                .into_iter()
                .flatten()
                .find(|s| s.source == "entsoe" && s.unit == "MW" && s.variant == kind)
                .and_then(|s| hourly(&s.values, start, at));
            if let Some(mean) = found {
                count += 1;
                mw += mean.mw;
                estimated |= mean.estimated;
            } else {
                missing.push((*name).to_owned());
            }
        }
        if count == 0 {
            continue;
        }
        if kind != "wind_offshore" {
            missing.push("Luxembourg".into());
        }
        let row = HistoryReading {
            kind: kind.into(),
            mw: Some(mw),
            source: Some(source),
            estimated,
            missing,
        };
        if let Some(i) = idx {
            rows[i] = row;
        } else {
            rows.push(row);
        }
    }
    rows.sort_by(|a, b| a.kind.cmp(&b.kind));
}

fn flow(stored: &Stored, a: &str, b: &str, start: DateTime<Utc>, at: DateTime<Utc>) -> HistoryFlow {
    // Like the map, give the operator's own reading precedence over ENTSO-E.
    // Prefer a complete hour from one provider; do not blend publishers.
    let priority = |source: &str| match source {
        "energinet" => 0,
        "fingrid" => 1,
        "svk" => 2,
        "elexon" => 3,
        "entsoe" => 4,
        "rebase-entsoe" => 5,
        _ => 6,
    };
    let found = stored
        .get(&(Measure::PhysicalFlow, Area::Border(a.into(), b.into())))
        .into_iter()
        .flatten()
        .filter(|s| s.unit == "MW" && s.variant.is_empty())
        .filter_map(|s| {
            Some((
                priority(&s.source),
                collect::allowed(&s.source, "physical-flow")?,
                hourly(&s.values, start, at)?,
            ))
        })
        .min_by_key(|(priority, ..)| *priority);
    HistoryFlow {
        a: a.into(),
        b: b.into(),
        mw: found.map(|(_, _, m)| m.mw),
        source: found.map(|(_, c, _)| c),
        estimated: found.is_some_and(|(_, _, m)| m.estimated),
    }
}

async fn history(store: &Store, id: &str, at: DateTime<Utc>) -> Result<ZoneHistory, sqlx::Error> {
    let from = at - Duration::hours(HOURS);
    let origins = origins::origins(id);
    let borders: Vec<_> = CATALOG
        .borders
        .iter()
        .filter(|b| b.a == id || b.b == id)
        .collect();
    let mut needed = BTreeSet::new();
    for origin in origins {
        match origin.kind {
            Kind::Generation => {
                needed.insert((Measure::Generation, origin.area(id)));
            }
            Kind::Consumption => {
                for measure in [Measure::Load, Measure::StorageLoad] {
                    needed.insert((measure, origin.area(id)));
                }
            }
            Kind::Settled => {}
        }
    }
    if id == parts::ZONE {
        for (_, _, operators) in parts::TYPES {
            for (_, area, _) in operators {
                needed.insert((Measure::Generation, Area::Zone((*area).into())));
            }
        }
    }
    for b in &borders {
        needed.insert((
            Measure::PhysicalFlow,
            Area::Border(b.a.clone(), b.b.clone()),
        ));
    }
    let stored = store
        .read_many_raw(&needed.into_iter().collect::<Vec<_>>(), from, at)
        .await?;
    let types = |kind, measure| {
        origins
            .iter()
            .filter(|o| o.kind == kind)
            .map(|o| for_origin(&stored, o, id, measure, at))
            .collect::<Vec<_>>()
    };
    let generation_types = types(Kind::Generation, Measure::Generation);
    // Use the same load origins as trend, so secondary storage-only sources
    // cannot accidentally become the selected whole-zone load.
    let load_types = origins::loads(id)
        .map(|o| for_origin(&stored, o, id, Measure::Load, at))
        .collect::<Vec<_>>();
    let storage_types = types(Kind::Consumption, Measure::StorageLoad);
    let mut expected_generation = expected(&generation_types);
    if id == parts::ZONE && parts::credit().is_some() {
        for (kind, _, operators) in parts::TYPES {
            if operators.iter().any(|(_, area, _)| {
                stored
                    .get(&(Measure::Generation, Area::Zone((*area).into())))
                    .into_iter()
                    .flatten()
                    .any(|s| {
                        s.source == "entsoe"
                            && s.unit == "MW"
                            && s.variant == kind
                            && known(&s.values, at)
                    })
            }) {
                expected_generation.insert(kind.into());
            }
        }
    }
    let expected_storage = expected(&storage_types);
    let mut hours = Vec::new();
    for n in 0..HOURS {
        let start = from + Duration::hours(n);
        let mut generation = generation(&generation_types, &expected_generation, start, at);
        if id == parts::ZONE {
            german(&stored, &mut generation, start, at);
        }
        let load = selected(&load_types, "load", start, at);
        let storage: Vec<_> = expected_storage
            .iter()
            .map(|kind| selected(&storage_types, kind, start, at))
            .collect();
        let flows: Vec<_> = borders
            .iter()
            .map(|b| flow(&stored, &b.a, &b.b, start, at))
            .collect();
        let mut missing = Vec::new();
        if generation.is_empty() {
            missing.push("No generation series reported".into());
        }
        for (label, row) in generation
            .iter()
            .map(|r| ("Generation", r))
            .chain(storage.iter().map(|r| ("Storage", r)))
            .chain([("Consumption", &load)])
        {
            if !row.complete() {
                missing.push(format!("{label} {}: {}", row.kind, row.missing.join(", ")));
            }
        }
        for border in flows.iter().filter(|b| b.mw.is_none()) {
            missing.push(format!(
                "Flow {}–{}: no complete hourly reading",
                border.a, border.b
            ));
        }
        if stored.iter().any(|((measure, _), series)| {
            series.iter().any(|s| {
                let allowed = match measure {
                    Measure::Generation => {
                        allowed_in(PRIVATE_LIVE_POWER_SCOPE, &s.source, "generation")
                    }
                    Measure::Load | Measure::StorageLoad => {
                        allowed_in(PRIVATE_LIVE_POWER_SCOPE, &s.source, "total-load")
                    }
                    Measure::PhysicalFlow => collect::allowed(&s.source, "physical-flow"),
                    _ => None,
                };
                allowed.is_some()
                    && s.values.iter().any(|p| {
                        p.legacy_unverified && p.start < start + Duration::hours(1) && p.end > start
                    })
            })
        }) {
            missing.push("Unverified legacy Grid interval; see Data explorer".into());
        }
        let comparable = missing.is_empty();
        hours.push(HistoryHour {
            start,
            end: start + Duration::hours(1),
            generation,
            load: load.mw.is_some().then_some(load),
            storage,
            flows,
            comparable,
            missing,
        });
    }
    let usual =
        historical_usual::baseline(store, id, at, &hours.last().expect("24 hours").generation)
            .await?;
    Ok(ZoneHistory {
        mode: "private-live-zone-history",
        zone: id.into(),
        at,
        hours,
        usual,
    })
}

/// Get a zone's stored historical detail frame
///
/// The 24 completed UTC hours before the selected exclusive boundary. Every
/// component is aligned to a full hour and carries its own source. The selected
/// hour also has a stored-only seasonal usual-production baseline with
/// comparable-sample coverage. No network
/// request is made; unavailable readings remain missing, never zero.
#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/live/zone-history", operation_id = "getZoneHistory", params(Selection),
    responses(
        (status = 200, description = "Stored hourly history for the selected zone; no upstream requests", body = ZoneHistory, content_type = "application/json", headers(("Cache-Control" = String, description = "no-store"))),
        crate::error::responses::Invalid,
        crate::error::responses::Denied,
        crate::error::responses::UnknownZone,
        crate::error::responses::Database,
    )
))]
async fn frame(
    _: Local,
    State(store): State<Store>,
    Query(query): Query<Selection>,
) -> Result<Response, ApiError> {
    if !can_cache_live() {
        return Err(ApiError::NO_RIGHTS);
    }
    let Some(id) = zone_id(&query.zone) else {
        return Err(ApiError::ZONE);
    };
    if !CATALOG.zones.iter().any(|z| z.id == id) {
        return Err(ApiError::ZONE);
    }
    let at = query.at;
    if at.timestamp() % SECONDS != 0
        || at.timestamp_subsec_nanos() != 0
        || at.timestamp() < SECONDS * HOURS
        || at.timestamp() > Utc::now().timestamp().div_euclid(SECONDS) * SECONDS
    {
        return Err(ApiError::invalid(
            "The time must be a completed UTC hour boundary.",
        ));
    }
    Ok(uncached(history(&store, id, at).await?))
}

pub(super) fn router(store: Store) -> Router {
    Router::new()
        .route("/api/v1/live/zone-history", get(frame))
        .with_state(store)
}
#[cfg(test)]
pub(super) fn openapi() -> utoipa::openapi::OpenApi {
    #[derive(utoipa::OpenApi)]
    #[openapi(paths(frame))]
    struct Api;
    <Api as utoipa::OpenApi>::openapi()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_hour_has_no_gaps_overlap_or_future_values() {
        let t = DateTime::from_timestamp(3600, 0).unwrap();
        let end = t + Duration::hours(1);
        let at = |s| t + Duration::seconds(s);
        let p = |start, stop, value| Value::new(at(start), at(stop), value);
        assert_eq!(
            hourly(&[p(0, 900, 0.0), p(900, 3600, 4.0)], t, end),
            Some(Mean {
                mw: 3.0,
                estimated: false
            })
        );
        assert_eq!(hourly(&[p(0, 1000, 1.0), p(1001, 3600, 1.0)], t, end), None);
        assert_eq!(hourly(&[p(0, 1000, 1.0), p(999, 3600, 1.0)], t, end), None);
        assert_eq!(hourly(&[p(0, 3601, 1.0)], t, end), None);
        assert_eq!(hourly(&[p(-3600, 3600, 1.0)], t, end), None);
        // A sub-hour interval crossing the hour boundary contributes its actual
        // overlap, but only where the complete interval is known at `end`.
        assert_eq!(
            hourly(&[p(-300, 300, 6.0), p(300, 3600, 0.0)], t, end),
            Some(Mean {
                mw: 0.5,
                estimated: false
            })
        );
    }
}
