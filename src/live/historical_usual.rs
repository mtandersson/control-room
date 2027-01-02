//! Baselines for the selected completed historical hour. Unlike live usual,
//! this service owns only a Store. It cannot fetch or schedule anything.
use super::{
    history::{HistoryReading, hourly},
    origins::{self, Kind},
    usual::{Usual, normal_range},
};
use crate::{
    rights::{
        Credit, Operation, RightsKey, Viewer, private_live::PRIVATE_LIVE_POWER_SCOPE,
        private_live_registry,
    },
    store::{Area, Store, Value},
};
use chrono::{
    DateTime, Datelike, Duration, LocalResult, Months, NaiveDate, TimeZone, Timelike, Utc,
};
use chrono_tz::Tz;
use serde::Serialize;
use std::collections::BTreeMap;

pub(super) const YEARS: u32 = 3;
pub(super) const SIDE_DAYS: i64 = 15;
/// The recent-only window is long enough to reach 30 complete days despite gaps.
pub(super) const RECENT_NORMAL_DAYS: i64 = 45;
/// Retrospective comparison uses the same bounded width, centered on the
/// selected local date (22 days on either side, excluding that date).
const CENTERED_SIDE_DAYS: i64 = RECENT_NORMAL_DAYS / 2;

pub(super) fn completed_hour(now: DateTime<Utc>) -> DateTime<Utc> {
    DateTime::from_timestamp(now.timestamp().div_euclid(3600) * 3600, 0)
        .expect("current completed UTC hour")
}

/// Counts for one comparison season.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct HistoricalUsualSeason {
    /// Year of the anniversary (a window may cross New Year).
    year: i32,
    /// Unambiguous local day-hours available to compare, at most 31 (44 in the centered recent window).
    eligible_days: usize,
    /// Complete retained day-hours not flagged as estimated.
    /// A source may label its measured readings preliminary; see its credit.
    comparable_days: usize,
    /// Whether this season contributes to the quantiles.
    used: bool,
}

/// Same-source baseline for one production type, never a sum of other fuels.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct HistoricalUsualType {
    /// Production type as named by the historical frame.
    #[serde(rename = "type")]
    kind: String,
    /// Median, quartiles and 5th/95th percentiles in MW; null without sufficient comparable history.
    #[cfg_attr(test, schema(required = true))]
    range: Option<Usual>,
    /// Source of the comparable stored baseline, null if unavailable.
    #[cfg_attr(test, schema(required = true))]
    source: Option<Credit>,
    /// Comparable measured days, even if too few for a normal range.
    days: usize,
    /// Coverage of the three prior seasons and the recent window, including unused ones.
    seasons: Vec<HistoricalUsualSeason>,
    /// Why the selected type has no comparable baseline; null when available.
    #[cfg_attr(test, schema(required = true))]
    unavailable: Option<String>,
}

/// Retrospective seasonal baseline for the last completed hour of the historical frame.
/// The nearby dates center on the selected local day (22 days on each side);
/// only measured intervals completed by the current completed UTC hour qualify.
/// Uses the latest stored observations, including later imports and revisions.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
pub(super) struct HistoricalUsual {
    /// Bidding zone's civil time zone, or null if no verified calendar is known.
    #[cfg_attr(test, schema(required = true))]
    timezone: Option<String>,
    /// Local start and UTC offset of the selected completed hour, or null without a calendar.
    #[cfg_attr(test, schema(required = true))]
    local_start: Option<String>,
    /// Why the whole baseline is unavailable, e.g. a clock-change hour.
    #[cfg_attr(test, schema(required = true))]
    unavailable: Option<String>,
    /// One entry for each known selected-hour generation type.
    types: Vec<HistoricalUsualType>,
}

// Use each bidding zone's own civil/market clock. The German-Luxembourg
// and Irish single-market clocks have the same offsets in both constituents.
// Mainland Spain/Portugal zones do not include the islands in other time zones.
pub(super) fn timezone(zone: &str) -> Option<Tz> {
    let name = match zone {
        "AL" => "Europe/Tirane",
        "AT" => "Europe/Vienna",
        "BA" => "Europe/Sarajevo",
        "BE" => "Europe/Brussels",
        "BG" => "Europe/Sofia",
        "CH" => "Europe/Zurich",
        "CY" => "Asia/Nicosia",
        "CZ" => "Europe/Prague",
        "DE_LU" => "Europe/Berlin",
        "DK_1" | "DK2" => "Europe/Copenhagen",
        "EE" => "Europe/Tallinn",
        "ES" => "Europe/Madrid",
        "FI" => "Europe/Helsinki",
        "FR" => "Europe/Paris",
        "GB" => "Europe/London",
        "GR" => "Europe/Athens",
        "HR" => "Europe/Zagreb",
        "HU" => "Europe/Budapest",
        "IS" => "Atlantic/Reykjavik",
        "IT_CALA" | "IT_CNOR" | "IT_CSUD" | "IT_NORD" | "IT_SARD" | "IT_SICI" | "IT_SUD" => {
            "Europe/Rome"
        }
        "LT" => "Europe/Vilnius",
        "LV" => "Europe/Riga",
        "MD" => "Europe/Chisinau",
        "ME" => "Europe/Podgorica",
        "MK" => "Europe/Skopje",
        "MT" => "Europe/Malta",
        "NL" => "Europe/Amsterdam",
        "NO_1" | "NO_2" | "NO_3" | "NO_4" | "NO_5" => "Europe/Oslo",
        "PL" => "Europe/Warsaw",
        "PT" => "Europe/Lisbon",
        "RO" => "Europe/Bucharest",
        "RS" | "XK" => "Europe/Belgrade",
        "SE_1" | "SE_2" | "SE3" | "SE4" => "Europe/Stockholm",
        "IE_SEM" => "Europe/Dublin",
        "SI" => "Europe/Ljubljana",
        "SK" => "Europe/Bratislava",
        "TR" => "Europe/Istanbul",
        "UA" => "Europe/Kyiv",
        _ => return None,
    };
    name.parse().ok()
}

// One unambiguous civil-clock hour of elapsed duration 60 minutes.
// Never double-weight the repeated autumn hour, nor artificially insert a
// spring-forward hour; a start whose end jumps is also excluded.
pub(super) fn civil_hour(tz: Tz, date: NaiveDate, hour: u32) -> Option<DateTime<Utc>> {
    let start = date.and_hms_opt(hour, 0, 0)?;
    let LocalResult::Single(local) = tz.from_local_datetime(&start) else {
        return None;
    };
    let utc = local.with_timezone(&Utc);
    let next = utc + Duration::hours(1);
    (next.with_timezone(&tz).naive_local() == start + Duration::hours(1)).then_some(utc)
}

/// Comparable local-day hours, excluding the target date and requiring a complete hour.
fn adjacent_hours(
    tz: Tz,
    target: DateTime<Utc>,
    cutoff: DateTime<Utc>,
    centered: bool,
) -> impl Iterator<Item = DateTime<Utc>> {
    let local = target.with_timezone(&tz);
    let shifts = if centered {
        -CENTERED_SIDE_DAYS..CENTERED_SIDE_DAYS + 1
    } else {
        -RECENT_NORMAL_DAYS..0
    };
    shifts.filter(|&shift| shift != 0).filter_map(move |shift| {
        let date = local
            .date_naive()
            .checked_add_signed(Duration::days(shift))?;
        let start = civil_hour(tz, date, local.hour())?;
        (start + Duration::hours(1) <= cutoff).then_some(start)
    })
}

#[derive(Clone, Copy)]
pub(super) struct Window {
    pub(super) season: usize,
    pub(super) start: DateTime<Utc>,
}
pub(super) struct Calendar {
    pub(super) years: Vec<i32>,
    pub(super) windows: Vec<Window>,
}
pub(super) fn calendar(tz: Tz, at: DateTime<Utc>, cutoff: DateTime<Utc>) -> Option<Calendar> {
    calendar_for(tz, at, cutoff, false)
}

pub(super) fn centered_calendar(
    tz: Tz,
    at: DateTime<Utc>,
    cutoff: DateTime<Utc>,
) -> Option<Calendar> {
    calendar_for(tz, at, cutoff, true)
}

fn calendar_for(
    tz: Tz,
    at: DateTime<Utc>,
    cutoff: DateTime<Utc>,
    centered: bool,
) -> Option<Calendar> {
    let start = at - Duration::hours(1);
    let local = start.with_timezone(&tz);
    let date = local.date_naive();
    let hour = local.hour();
    // The actual selected hour itself must satisfy the same rules.
    if civil_hour(tz, date, hour) != Some(start) {
        return None;
    }
    let mut years = Vec::new();
    let mut windows = Vec::new();
    for years_back in 1..=YEARS {
        // chrono clamps leap-day anniversaries to the last day of February.
        let centre = date.checked_sub_months(Months::new(12 * years_back))?;
        let season = years.len();
        years.push(centre.year());
        for shift in -SIDE_DAYS..=SIDE_DAYS {
            let day = centre.checked_add_signed(Duration::days(shift))?;
            if let Some(start) = civil_hour(tz, day, hour)
                && start + Duration::hours(1) <= cutoff
            {
                windows.push(Window { season, start });
            }
        }
    }
    let season = years.len();
    years.push(date.year());
    windows
        .extend(adjacent_hours(tz, start, cutoff, centered).map(|start| Window { season, start }));
    Some(Calendar { years, windows })
}

fn derivative(source: &str, rights: &str) -> Option<Credit> {
    private_live_registry()
        .authorize(
            RightsKey {
                provider: source,
                series: rights,
                scope: PRIVATE_LIVE_POWER_SCOPE,
            },
            &Viewer::local_owner(),
            Operation::DerivativeApi,
            |credit| credit,
        )
        .ok()
}

// Match the selected actual source, full area/scope and type exactly;
// no provider substitutions, partial German control-area sums, or modeled
// NED estimates as measured baselines. The stored flag is also respected.
fn matching_source(
    zone: &str,
    reading: &HistoryReading,
) -> Result<(&'static str, Credit), &'static str> {
    if reading.mw.is_none() {
        return Err("No complete selected-hour production reading.");
    }
    if reading.estimated {
        return Err("Selected-hour production is flagged as estimated or provisional.");
    }
    if !reading.missing.is_empty() {
        return Err("Selected-hour production has incomplete or mixed source scope.");
    }
    let Some(source) = reading.source else {
        return Err("Selected-hour source not known.");
    };
    let mut matched = origins::origins(zone)
        .iter()
        .filter(|o| {
            o.kind == Kind::Generation
                && o.area(zone) == Area::Zone(zone.into())
                && o.without(&reading.kind).is_none()
                && o.provider != "ned"
                && !(zone == "GB" && o.source == "elexon")
        })
        .filter_map(|o| {
            derivative(o.source, o.rights)
                .filter(|credit| *credit == source)
                .map(|credit| (o.source, credit))
        });
    let found = matched
        .next()
        .ok_or("No comparable whole-zone source and derivative grant for this type.")?;
    if matched.next().is_some() {
        return Err("Selected-hour source is ambiguous.");
    }
    Ok(found)
}

// Read only the approved (source,type) pairs and up to 138 candidate windows.
// The predecessor may overlap the start; the per-series primary-key range
// avoids scanning the intervening years.
const SAMPLES:&str="
WITH wanted AS (
 SELECT json_extract(value,'$[0]') AS source,json_extract(value,'$[1]') AS variant FROM json_each(?1)
),
hours AS (
 SELECT value AS start_s FROM json_each(?2)
),
selected AS (
 SELECT s.id,s.variant,s.source FROM wanted w JOIN series s
 ON s.measure='generation' AND s.area_kind='zone' AND s.area=?3 AND s.to_area=''
 AND s.variant=w.variant AND s.source=w.source AND s.unit='MW'
)
SELECT s.source,s.variant,h.start_s,o.start_s,o.end_s,o.value,o.estimated,o.grid_interval_unverified
FROM selected s CROSS JOIN hours h CROSS JOIN observations o ON o.series_id=s.id
 AND o.start_s>=coalesce((SELECT max(start_s) FROM observations WHERE series_id=s.id AND start_s<h.start_s),h.start_s)
 AND o.start_s<h.start_s+3600 AND o.end_s>h.start_s
 AND o.end_s<=?4
ORDER BY s.id,h.start_s,o.start_s";

type Samples = BTreeMap<(String, String, i64), Vec<Value>>;
async fn samples(
    store: &Store,
    zone: &str,
    now: DateTime<Utc>,
    calendar: &Calendar,
    wanted: &[(&str, &str)],
) -> Result<Samples, sqlx::Error> {
    if wanted.is_empty() {
        return Ok(Samples::new());
    }
    let types = serde_json::json!(wanted).to_string();
    let hours = serde_json::json!(
        calendar
            .windows
            .iter()
            .map(|w| w.start.timestamp())
            .collect::<Vec<_>>()
    )
    .to_string();
    type Row = (String, String, i64, i64, i64, f64, bool, bool);
    let rows: Vec<Row> = sqlx::query_as(SAMPLES)
        .bind(types)
        .bind(hours)
        .bind(zone)
        .bind(now.timestamp())
        .fetch_all(store.reader_pool())
        .await?;
    let mut out = Samples::new();
    for (source, kind, h, start, end, mw, estimated, legacy_unverified) in rows {
        // Corrupt/out-of-range dates are not usable observations.
        let Some(start) = DateTime::from_timestamp(start, 0) else {
            continue;
        };
        let Some(end) = DateTime::from_timestamp(end, 0) else {
            continue;
        };
        out.entry((source, kind, h)).or_default().push(Value {
            start,
            end,
            value: mw,
            estimated,
            legacy_unverified,
        });
    }
    Ok(out)
}

fn unavailable(kind: &str, reason: &str) -> HistoricalUsualType {
    HistoricalUsualType {
        kind: kind.into(),
        range: None,
        source: None,
        days: 0,
        seasons: Vec::new(),
        unavailable: Some(reason.into()),
    }
}
fn summarize(
    kind: &str,
    source: &str,
    credit: Credit,
    calendar: &Calendar,
    values: &Samples,
    now: DateTime<Utc>,
) -> HistoricalUsualType {
    let mut seasons: Vec<_> = calendar
        .years
        .iter()
        .map(|year| HistoricalUsualSeason {
            year: *year,
            eligible_days: 0,
            comparable_days: 0,
            used: false,
        })
        .collect();
    let mut by_season = vec![Vec::<f64>::new(); seasons.len()];
    for window in &calendar.windows {
        seasons[window.season].eligible_days += 1;
        if let Some(points) = values.get(&(source.into(), kind.into(), window.start.timestamp()))
            && let Some(mean) =
                hourly(points, window.start, now).filter(|m| !m.estimated && m.mw.is_finite())
        {
            // Preserve sign (including genuine negative net generation) and zero.
            by_season[window.season].push(mean.mw);
        }
    }
    for (s, days) in seasons.iter_mut().zip(&by_season) {
        s.comparable_days = days.len();
    }
    let days = by_season.iter().map(Vec::len).sum();
    let range = normal_range(by_season.into_iter().flatten().collect());
    if range.is_some() {
        for s in &mut seasons {
            s.used = s.comparable_days > 0;
        }
    }
    HistoricalUsualType {
        kind: kind.into(),
        range,
        source: range.map(|_| credit),
        days,
        seasons,
        unavailable: range
            .is_none()
            .then(|| format!("Normal requires at least 7 comparable days; {days} available.")),
    }
}

pub(super) async fn baseline(
    store: &Store,
    zone: &str,
    at: DateTime<Utc>,
    readings: &[HistoryReading],
) -> Result<HistoricalUsual, sqlx::Error> {
    baseline_at(store, zone, at, readings, completed_hour(Utc::now())).await
}

/// Historical comparison may use measurements delivered after the selection,
/// but never after the actual current completed-hour cutoff. Unlike the
/// actual frame, the retrospective comparison is not an as-of prediction.
async fn baseline_at(
    store: &Store,
    zone: &str,
    at: DateTime<Utc>,
    readings: &[HistoryReading],
    cutoff: DateTime<Utc>,
) -> Result<HistoricalUsual, sqlx::Error> {
    let tz = timezone(zone);
    let local_start = tz.map(|tz| {
        (at - Duration::hours(1))
            .with_timezone(&tz)
            .format("%Y-%m-%d %H:%M %:z")
            .to_string()
    });
    let mut result = HistoricalUsual {
        timezone: tz.map(|tz| tz.name().into()),
        local_start,
        unavailable: None,
        types: Vec::new(),
    };
    let Some(tz) = tz else {
        let reason = "No verified local market calendar.";
        result.unavailable = Some(reason.into());
        result.types = readings
            .iter()
            .map(|r| unavailable(&r.kind, reason))
            .collect();
        return Ok(result);
    };
    let Some(calendar) = centered_calendar(tz, at, cutoff) else {
        let reason =
            "This local hour is ambiguous or crosses a clock change; no comparable ordinary hour.";
        result.unavailable = Some(reason.into());
        result.types = readings
            .iter()
            .map(|r| unavailable(&r.kind, reason))
            .collect();
        return Ok(result);
    };
    if readings.is_empty() {
        result.unavailable = Some("No known production types for the selected hour.".into());
        return Ok(result);
    }
    let candidates: Vec<_> = readings
        .iter()
        .map(|r| (r, matching_source(zone, r)))
        .collect();
    let wanted: Vec<_> = candidates
        .iter()
        .filter_map(|(r, s)| s.ok().map(|(source, _)| (source, r.kind.as_str())))
        .collect();
    let values = samples(store, zone, cutoff, &calendar, &wanted).await?;
    result.types = candidates
        .into_iter()
        .map(|(r, s)| match s {
            Ok((source, credit)) => summarize(&r.kind, source, credit, &calendar, &values, cutoff),
            Err(reason) => unavailable(&r.kind, reason),
        })
        .collect();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Answer, Key, Measure};

    fn test_calendar(tz: Tz, at: DateTime<Utc>) -> Option<Calendar> {
        calendar(tz, at, at + Duration::days(16))
    }

    fn instant(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    #[test]
    fn catalog_has_civil_clocks_and_calendar_excludes_dst_and_clamps_leap_day() {
        for zone in &super::super::catalog::CATALOG.zones {
            assert!(timezone(&zone.id).is_some(), "no clock: {}", zone.id);
        }
        let se = timezone("SE4").unwrap();
        let fi = timezone("FI").unwrap();
        let at = instant("2024-02-29T13:00:00Z");
        let cal = test_calendar(se, at).unwrap();
        assert_eq!(cal.years, [2023, 2022, 2021, 2024]);
        assert_eq!(cal.windows.len(), 138);
        assert!(
            cal.windows
                .iter()
                .any(|w| w.start == instant("2023-02-28T12:00:00Z"))
        );
        for w in test_calendar(fi, at).unwrap().windows {
            assert_eq!(w.start.with_timezone(&fi).hour(), 14);
        }
        for at in [
            "2025-10-26T01:00:00Z",
            "2025-10-26T02:00:00Z",
            "2025-03-30T01:00:00Z",
        ] {
            assert!(test_calendar(se, instant(at)).is_none(), "{at}");
        }
        let cal = test_calendar(se, instant("2025-03-29T01:00:00Z")).unwrap();
        assert!(cal.windows.len() < 138);
        assert!(
            cal.windows
                .iter()
                .all(|w| w.start.with_timezone(&se).hour() == 1)
        );
        assert!(test_calendar(timezone("TR").unwrap(), instant("2025-01-01T22:00:00Z")).is_some());
        assert_eq!(
            test_calendar(se, instant("2024-12-31T23:00:00Z"))
                .unwrap()
                .years,
            [2023, 2022, 2021, 2024]
        );
    }

    fn key(measure: Measure, source: &'static str, variant: &str) -> Key {
        Key {
            measure,
            area: Area::Zone("SE4".into()),
            variant: variant.into(),
            source,
            unit: "MW",
        }
    }
    fn value(start: DateTime<Utc>, mw: f64, estimated: bool) -> Value {
        Value {
            start,
            end: start + Duration::hours(1),
            value: mw,
            estimated,
            legacy_unverified: false,
        }
    }
    fn reading(kind: &str) -> HistoryReading {
        HistoryReading {
            kind: kind.into(),
            mw: Some(-4.0),
            source: derivative("rebase-entsoe", "generation"),
            estimated: false,
            missing: vec![],
        }
    }

    #[tokio::test]
    async fn same_source_history_includes_late_revisions_and_backfills() {
        let store = Store::in_memory().await.unwrap();
        let at = instant("2025-01-15T13:00:00Z");
        let cal = test_calendar(timezone("SE4").unwrap(), at).unwrap();
        let starts: Vec<Vec<_>> = (0..3)
            .map(|i| {
                cal.windows
                    .iter()
                    .filter(|w| w.season == i)
                    .map(|w| w.start)
                    .collect()
            })
            .collect();
        let kind = "hydro_pumped_storage";
        let target = key(Measure::Generation, "rebase-entsoe", kind);
        let mut points = vec![];
        for (i, days) in starts.iter().enumerate() {
            for (j, &start) in days.iter().take([16, 16, 14][i]).enumerate() {
                points.push(value(
                    start,
                    if i == 0 { -10.0 } else { 0.0 },
                    i == 1 && j == 0,
                ));
            }
        }
        // A missing second half cannot be repaired with storage or another provider.
        let start = starts[2][14];
        points.push(Value {
            start,
            end: start + Duration::minutes(30),
            value: 11.0,
            estimated: false,
            legacy_unverified: false,
        });
        store
            .save(
                Answer::new(
                    "synthetic-original",
                    vec![
                        (target.clone(), points),
                        (
                            key(Measure::StorageLoad, "rebase-entsoe", kind),
                            vec![value(start, 99.0, false)],
                        ),
                        (
                            key(Measure::Generation, "entsoe", kind),
                            vec![value(start, 77.0, false)],
                        ),
                    ],
                ),
                at - Duration::days(1),
            )
            .await;
        // A later changed revision replaces one earlier observation, and a
        // later backfill supplies a different day.
        store
            .save(
                Answer::new(
                    "synthetic-late",
                    vec![(
                        target,
                        vec![
                            value(starts[0][0], 999.0, false),
                            value(starts[0][16], 999.0, false),
                        ],
                    )],
                ),
                at + Duration::hours(1),
            )
            .await;
        let result = baseline(&store, "SE4", at, &[reading(kind)]).await.unwrap();
        let r = &result.types[0];
        assert_eq!(
            r.range,
            Some(Usual {
                low: -10.0,
                q25: -10.0,
                normal: 0.0,
                q75: 0.0,
                high: 0.0,
                days: 46,
                confidence: super::super::usual::NormalConfidence::Established
            })
        );
        assert_eq!(r.days, 46);
        assert_eq!(
            r.seasons
                .iter()
                .map(|s| (s.comparable_days, s.used))
                .collect::<Vec<_>>(),
            [(17, true), (15, true), (14, true), (0, false)]
        );
        assert!(r.source.is_some() && r.unavailable.is_none());
        let earlier = baseline(&store, "SE4", at - Duration::days(2), &[reading(kind)])
            .await
            .unwrap();
        assert_eq!(earlier.types[0].range, r.range);
        let mut estimate = reading(kind);
        estimate.estimated = true;
        let mut partial = reading(kind);
        partial.missing.push("incomplete scope".into());
        let mut absent = reading(kind);
        absent.mw = None;
        for r in [estimate, partial, absent] {
            let frame = baseline(&store, "SE4", at, &[r]).await.unwrap();
            assert!(frame.types[0].range.is_none() && frame.types[0].unavailable.is_some());
        }
    }

    #[tokio::test]
    async fn moving_back_centers_comparable_days_on_each_selected_date() {
        let store = Store::in_memory().await.unwrap();
        let at = instant("2025-06-20T13:00:00Z");
        let shifted = at - Duration::hours(101);
        let kind = "solar";
        let target = key(Measure::Generation, "rebase-entsoe", kind);
        let mut points = Vec::new();
        for (hour, mw) in [(at, 10.0), (shifted, 42.0)] {
            let start = hour - Duration::hours(1);
            // 16 + 14 days qualify, including both edges of the window.
            for day in -15..=0 {
                points.push(value(
                    start - Months::new(12) + Duration::days(day),
                    mw,
                    false,
                ));
            }
            for day in 2..=15 {
                points.push(value(
                    start - Months::new(24) + Duration::days(day),
                    mw,
                    false,
                ));
            }
            points.push(value(
                start - Months::new(24) + Duration::days(16),
                999.0,
                false,
            ));
            points.push(value(start, 999.0, false));
            points.push(value(start + Duration::days(1), mw, false));
            points.push(value(start + Duration::days(2), mw, false));
            points.push(value(start + Duration::days(3), mw, true));
        }
        store
            .save(
                Answer::new("other-years", vec![(target, points)]),
                at + Duration::days(2),
            )
            .await;
        for (hour, expected) in [(at, 10.0), (shifted, 42.0)] {
            let frame = baseline(&store, "SE4", hour, &[reading(kind)])
                .await
                .unwrap();
            let row = &frame.types[0];
            assert_eq!(row.days, 32);
            assert_eq!(row.seasons.last().unwrap().comparable_days, 2);
            assert_eq!(row.range.unwrap().normal, expected);
        }
    }

    #[tokio::test]
    async fn historical_recent_only_progresses_across_centered_days() {
        use super::super::usual::NormalConfidence;
        for days in [6, 7, 29, 30] {
            let store = Store::in_memory().await.unwrap();
            let at = instant("2026-01-20T13:00:00Z");
            let cutoff = at + Duration::days(22);
            let cal = centered_calendar(timezone("SE4").unwrap(), at, cutoff).unwrap();
            let kind = "solar";
            let mut points: Vec<_> = cal
                .windows
                .iter()
                .filter(|w| w.season == 3)
                .rev()
                .take(days)
                .map(|w| value(w.start, 0., false))
                .collect();
            // The target day and dates outside the centered window are excluded.
            points.extend(
                [0, 23, -23, 45, -45]
                    .map(|d| value(at - Duration::hours(1) + Duration::days(d), 99999., false)),
            );
            store
                .save(
                    Answer::new(
                        "fixture",
                        vec![(key(Measure::Generation, "rebase-entsoe", kind), points)],
                    ),
                    at + Duration::days(10),
                )
                .await;
            let result = baseline_at(&store, "SE4", at, &[reading(kind)], cutoff)
                .await
                .unwrap();
            let row = &result.types[0];
            assert_eq!(row.days, days);
            assert_eq!(
                row.seasons.iter().filter(|s| s.used).count(),
                usize::from(days >= 7)
            );
            assert_eq!(
                row.range.map(|r| (r.normal, r.days, r.confidence)),
                (days >= 7).then_some((
                    0.,
                    days,
                    if days < 30 {
                        NormalConfidence::Preliminary
                    } else {
                        NormalConfidence::Established
                    }
                ))
            );
        }
    }

    #[tokio::test]
    async fn centered_recent_cutoff_and_newly_retained_days() {
        let store = Store::in_memory().await.unwrap();
        let kind = "solar";
        let at = instant("2026-12-30T04:00:00Z");
        let target = at - Duration::hours(1);
        let cutoff = at + Duration::days(2);
        let tz = timezone("SE4").unwrap();
        let centered = centered_calendar(tz, at, at + Duration::days(45)).unwrap();
        let recent: Vec<_> = centered
            .windows
            .iter()
            .filter(|w| w.season == 3)
            .map(|w| w.start)
            .collect();
        assert_eq!(recent.len(), 44);
        assert_eq!(recent[0], target - Duration::days(22));
        assert_eq!(recent[43], target + Duration::days(22));
        assert!(!recent.contains(&target));
        // Six earlier days initially; later measured dates are allowed, but
        // actual future hours, target day and out-of-window values never count.
        let mut points: Vec<_> = (-6..0)
            .map(|d| value(target + Duration::days(d), -10., false))
            .collect();
        points
            .extend([0, 3, 10, 23, -23].map(|d| value(target + Duration::days(d), 99999., false)));
        // A comparison interval ending after the actual cutoff cannot
        // become a complete hour just by clipping its overlap.
        let start = target + Duration::days(2);
        points.push(Value::new(
            start - Duration::minutes(15),
            start + Duration::minutes(45),
            99999.,
        ));
        points.push(Value::new(
            start + Duration::minutes(45),
            start + Duration::minutes(75),
            99999.,
        ));
        let k = key(Measure::Generation, "rebase-entsoe", kind);
        store
            .save(Answer::new("earlier", vec![(k.clone(), points)]), cutoff)
            .await;
        let before = baseline_at(&store, "SE4", at, &[reading(kind)], cutoff)
            .await
            .unwrap();
        assert_eq!(before.types[0].days, 6);
        assert!(before.types[0].range.is_none());

        // Reopening the exact same historical hour after retained data arrives
        // includes the new completed day without a provider request or cache.
        store
            .save(
                Answer::new(
                    "later",
                    vec![(k, vec![value(target + Duration::days(1), 90., false)])],
                ),
                cutoff,
            )
            .await;
        let after = baseline_at(&store, "SE4", at, &[reading(kind)], cutoff)
            .await
            .unwrap();
        assert_eq!(after.types[0].days, 7);
        let range = after.types[0].range.unwrap();
        assert_eq!(range.normal, -10.);
        assert_eq!(
            range.confidence,
            super::super::usual::NormalConfidence::Preliminary
        );
        assert!((range.high - 60.).abs() < 1e-8);
        let no_later = baseline_at(&store, "SE4", at, &[reading(kind)], at)
            .await
            .unwrap();
        assert_eq!(no_later.types[0].days, 6);
    }

    #[test]
    fn centered_calendar_uses_same_civil_clock_across_dst() {
        let tz = timezone("SE4").unwrap();
        let at = instant("2026-03-26T02:00:00Z"); // local 02:00 start
        let cal = centered_calendar(tz, at, at + Duration::days(30)).unwrap();
        let recent: Vec<_> = cal
            .windows
            .iter()
            .filter(|w| w.season == 3)
            .map(|w| w.start)
            .collect();
        assert!(recent.iter().all(|s| s.with_timezone(&tz).hour() == 2));
        // Spring-forward local 02 never exists, all other days count once.
        assert_eq!(recent.len(), 43);
        assert!(
            !recent.iter().any(|s| s.with_timezone(&tz).date_naive()
                == NaiveDate::from_ymd_opt(2026, 3, 29).unwrap())
        );
        assert!(recent.contains(&instant("2026-03-31T00:00:00Z")));
        assert!(
            centered_calendar(
                tz,
                instant("2026-10-25T02:00:00Z"),
                instant("2026-11-25T00:00:00Z")
            )
            .is_none()
        );
    }

    #[test]
    fn modeled_partial_and_wrong_source_are_not_baseline_candidates() {
        let mut r = reading("solar");
        assert!(matching_source("SE4", &r).is_ok());
        assert!(matching_source("GB", &r).is_err());
        r.source = derivative("rebase-ned", "generation");
        assert!(r.source.is_some());
        assert!(matching_source("NL", &r).is_err());
        r.source = derivative("rebase-entsoe", "generation");
        assert!(matching_source("NL", &r).is_err(), "partial Dutch solar");
        r.source = derivative("elexon", "generation");
        assert!(r.source.is_some());
        r.missing
            .push("Small plants on local distribution grids".into());
        assert!(matching_source("GB", &r).is_err());
        assert!(derivative("unreviewed", "generation").is_none());
    }

    #[tokio::test]
    async fn measured_danish_preliminary_production_keeps_credit_but_excludes_flagged_values() {
        let store = Store::in_memory().await.unwrap();
        let at = instant("2025-01-15T13:00:00Z");
        let cal = test_calendar(timezone("DK2").unwrap(), at).unwrap();
        let kind = "onshore_wind";
        let target = Key {
            area: Area::Zone("DK2".into()),
            ..key(Measure::Generation, "rebase-energinet", kind)
        };
        let mut points = Vec::new();
        for season in 0..2 {
            for (i, w) in cal
                .windows
                .iter()
                .filter(|w| w.season == season)
                .take(16)
                .enumerate()
            {
                points.push(value(w.start, if i == 0 { 999.0 } else { 40.0 }, i == 0));
            }
        }
        store
            .save(
                Answer::new("synthetic-dk", vec![(target, points)]),
                at - Duration::days(1),
            )
            .await;
        let mut r = reading(kind);
        r.source = derivative("rebase-energinet", "generation");
        let frame = baseline(&store, "DK2", at, &[r]).await.unwrap();
        let row = &frame.types[0];
        assert_eq!(row.days, 30);
        assert_eq!(
            row.range,
            Some(Usual {
                low: 40.0,
                q25: 40.0,
                normal: 40.0,
                q75: 40.0,
                high: 40.0,
                days: 30,
                confidence: super::super::usual::NormalConfidence::Established
            })
        );
        assert!(
            row.source
                .unwrap()
                .attribution
                .contains("Preliminary production by plant class")
        );
    }

    #[tokio::test]
    async fn indexed_lookup_does_not_scan_intervening_years() {
        let store = Store::in_memory().await.unwrap();
        let explain = format!("EXPLAIN QUERY PLAN {SAMPLES}");
        let plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(explain))
            .bind(r#"[["rebase-entsoe","solar"]]"#)
            .bind("[100,200]")
            .bind("SE4")
            .bind(3600_i64)
            .fetch_all(store.reader_pool())
            .await
            .unwrap();
        let lines = plan.iter().map(|r| r.3.as_str()).collect::<Vec<_>>();
        assert!(
            lines
                .iter()
                .any(|s| s.contains("SEARCH o USING PRIMARY KEY") && s.contains("start_s")),
            "{lines:?}"
        );
    }
}
