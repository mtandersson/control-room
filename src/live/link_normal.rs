//! Stored-only seasonal physical-flow baselines for a single canonical border.
//! One exact authorized source, with the same civil-hour calendar and complete
//! measured hourly means as historical production. No collector or fetch state.
use super::{
    catalog::CATALOG,
    collect::allowed,
    historical_usual::{self, Calendar},
    history::hourly,
    net::{Local, stored_allowed, uncached},
    usual::{Usual, normal_range},
};
use crate::{
    error::{ApiError, Query},
    rights::{Credit, private_live::can_cache_live},
    store::{Area, Store, Value},
};
use axum::{
    Router,
    extract::{Path, State},
    response::Response,
    routing::get,
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const HOURS: i64 = 24;
const SECONDS: i64 = 3600;

#[derive(Deserialize)]
#[cfg_attr(test, derive(utoipa::IntoParams))]
#[cfg_attr(test, into_params(parameter_in = Query))]
struct Selection {
    /// Completed UTC hour boundary, exclusive end of the displayed completed hours.
    at: DateTime<Utc>,
    /// Exact retained physical-flow registry source of the displayed series.
    source: String,
    /// Also compute a reference for the partially displayed next hour.
    partial: Option<bool>,
    /// Center the recent comparison around the selected local date, using
    /// available completed measurements through the current completed UTC hour.
    /// Omit to infer historical mode when at precedes the current UTC hour.
    historical: Option<bool>,
}

/// Expected signed MW for one complete ordinary civil hour of the link.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct LinkNormalHour {
    /// Beginning of the displayed UTC hour.
    start: DateTime<Utc>,
    /// Exclusive end of the displayed UTC hour.
    end: DateTime<Utc>,
    /// 5th, 25th, 50th, 75th and 95th percentiles of other comparable complete hours.
    /// Null for inadequate history or an ambiguous/skipped civil hour.
    #[cfg_attr(test, schema(required = true))]
    range: Option<Usual>,
    /// Count of complete comparable measured day-hours, even if insufficient.
    days: usize,
    /// Number of distinct comparison seasons with complete measured samples.
    seasons: usize,
}

/// Seasonal distribution for the 24 completed hours and optional partial
/// hour overlapping the shown window.
/// Positive MW follows the canonical border direction; not a capacity limit.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct LinkNormal {
    /// Canonical origin of positive flow.
    a: String,
    /// Canonical destination of positive flow.
    b: String,
    /// Exclusive UTC boundary of the displayed completed hours, not the sample cutoff.
    at: DateTime<Utc>,
    /// Whether a reference for the partially displayed next hour is included.
    partial: bool,
    /// The civil market clock of side a; null where no calendar is known.
    #[cfg_attr(test, schema(required = true))]
    timezone: Option<String>,
    /// Exact registry source of all samples (no source blending).
    source_id: String,
    /// Attribution and terms of that source.
    source: Credit,
    /// 24 ordinary UTC-hour records, plus one if partial, with explicit unavailable ranges.
    hours: Vec<LinkNormalHour>,
}

// One query, up to 25 × 138 distinct hour windows, using the existing
// (series_id,start_s) index. The predecessor permits partial overlap, but
// hourly() rejects incomplete/overlapping rows, legacy and estimates.
// Do not scan decades of intervening observations or load other sources.
const SAMPLES: &str = "
WITH hours AS (SELECT value AS start_s FROM json_each(?1)),
 selected AS (
 SELECT id FROM series WHERE measure='physical_flow' AND area_kind='border'
 AND area=?2 AND to_area=?3 AND variant='' AND source=?4 AND unit='MW'
 )
SELECT h.start_s,o.start_s,o.end_s,o.value,o.estimated,o.grid_interval_unverified
FROM selected s CROSS JOIN hours h CROSS JOIN observations o ON o.series_id=s.id
 AND o.start_s>=coalesce((SELECT max(start_s) FROM observations WHERE series_id=s.id AND start_s<h.start_s),h.start_s)
 AND o.start_s<h.start_s+3600 AND o.end_s>h.start_s
 AND o.end_s<=?5
ORDER BY h.start_s,o.start_s";

async fn samples(
    store: &Store,
    a: &str,
    b: &str,
    source: &str,
    at: DateTime<Utc>,
    calendars: &[Option<Calendar>],
) -> Result<BTreeMap<i64, Vec<Value>>, sqlx::Error> {
    let hours: BTreeSet<_> = calendars
        .iter()
        .flatten()
        .flat_map(|calendar| calendar.windows.iter().map(|w| w.start.timestamp()))
        .collect();
    let mut result = BTreeMap::<i64, Vec<Value>>::new();
    if hours.is_empty() {
        return Ok(result);
    }
    let hours = serde_json::json!(hours).to_string();
    type Row = (i64, i64, i64, f64, bool, bool);
    let rows: Vec<Row> = sqlx::query_as(SAMPLES)
        .bind(hours)
        .bind(a)
        .bind(b)
        .bind(source)
        .bind(at.timestamp())
        .fetch_all(store.reader_pool())
        .await?;
    for (hour, start, end, value, estimated, legacy_unverified) in rows {
        let (Some(start), Some(end)) = (
            DateTime::from_timestamp(start, 0),
            DateTime::from_timestamp(end, 0),
        ) else {
            continue;
        };
        result.entry(hour).or_default().push(Value {
            start,
            end,
            value,
            estimated,
            legacy_unverified,
        });
    }
    Ok(result)
}

#[derive(Clone, Copy)]
struct Frame {
    at: DateTime<Utc>,
    partial: bool,
    /// None keeps trailing live comparison; Some is the current completed
    /// boundary for a retrospective centered comparison.
    historical_cutoff: Option<DateTime<Utc>>,
}

impl Frame {
    fn new(
        at: DateTime<Utc>,
        partial: bool,
        historical: Option<bool>,
        completed: DateTime<Utc>,
    ) -> Self {
        Self {
            at,
            partial,
            historical_cutoff: historical.unwrap_or(at < completed).then_some(completed),
        }
    }
}

async fn normal(
    store: &Store,
    a: &str,
    b: &str,
    frame: Frame,
    source_id: &str,
    source: Credit,
) -> Result<LinkNormal, sqlx::Error> {
    let Frame {
        at,
        partial,
        historical_cutoff,
    } = frame;
    let cutoff = historical_cutoff.unwrap_or(at);
    let tz = historical_usual::timezone(a);
    let starts: Vec<_> = (0..HOURS + i64::from(partial))
        .map(|h| at - Duration::hours(HOURS - h))
        .collect();
    // Only the comparison dates change; the displayed 24/25 hour window
    // stays at the selected instant. Live comparisons remain trailing.
    let calendars: Vec<_> = starts
        .iter()
        .map(|&s| {
            tz.and_then(|tz| {
                let end = s + Duration::hours(1);
                if historical_cutoff.is_some() {
                    historical_usual::centered_calendar(tz, end, cutoff)
                } else {
                    historical_usual::calendar(tz, end, cutoff)
                }
            })
        })
        .collect();
    let values = samples(store, a, b, source_id, cutoff, &calendars).await?;
    let hours = starts
        .into_iter()
        .zip(calendars)
        .map(|(start, calendar)| {
            let mut days = Vec::new();
            let mut seasons = BTreeSet::new();
            if let Some(calendar) = calendar {
                for w in calendar.windows {
                    if let Some(mean) = values
                        .get(&w.start.timestamp())
                        .and_then(|points| hourly(points, w.start, cutoff))
                        .filter(|m| !m.estimated && m.mw.is_finite())
                    {
                        days.push(mean.mw);
                        seasons.insert(w.season);
                    }
                }
            }
            let count = days.len();
            let range = normal_range(days);
            LinkNormalHour {
                start,
                end: start + Duration::hours(1),
                range,
                days: count,
                seasons: seasons.len(),
            }
        })
        .collect();
    Ok(LinkNormal {
        a: a.into(),
        b: b.into(),
        at,
        partial,
        timezone: tz.map(|tz| tz.name().into()),
        source_id: source_id.into(),
        source,
        hours,
    })
}

/// Get a link's stored seasonal normal flow
///
/// 24 completed hours (plus an optional partial displayed hour) of same-source signed physical-flow quantiles, using
/// complete measured hours of the same civil hour around other days and
/// seasons. Historical comparisons use nearby dates on both sides of the
/// selected local day up to the current completed hour; live comparisons
/// use only preceding dates. No provider requests.
#[cfg_attr(test, utoipa::path(
    get,path="/api/v1/live/links/{id}/normal",operation_id="getLinkNormal",
    params(("id"=String,Path,description="Canonical link ID from the Europe map."),Selection),
    responses(
        (status=200,description="Stored normal link flow; no upstream requests",body=LinkNormal,content_type="application/json",headers(("Cache-Control"=String,description="no-store"))),
        (status=404,description="Unknown link ID",body=ApiError),
        crate::error::responses::Invalid,
        crate::error::responses::Denied,
        crate::error::responses::Database,
    )
))]
async fn frame(
    _: Local,
    State(store): State<Store>,
    Path(id): Path<String>,
    Query(query): Query<Selection>,
) -> Result<Response, ApiError> {
    if !can_cache_live() {
        return Err(ApiError::NO_RIGHTS);
    }
    let border = CATALOG
        .borders
        .iter()
        .find(|b| format!("{}-{}", b.a, b.b) == id)
        .ok_or(ApiError::NOT_FOUND)?;
    let at = query.at;
    let completed = historical_usual::completed_hour(Utc::now());
    if at.timestamp() % SECONDS != 0
        || at.timestamp_subsec_nanos() != 0
        || at.timestamp() < SECONDS * HOURS
        || at > completed
    {
        return Err(ApiError::invalid(
            "The time must be a completed UTC hour boundary.",
        ));
    }
    let area = Area::Border(border.a.clone(), border.b.clone());
    if !stored_allowed("physical_flow", &query.source, &area) {
        return Err(ApiError::NO_RIGHTS);
    }
    let source = allowed(&query.source, "physical-flow").ok_or(ApiError::NO_RIGHTS)?;
    Ok(uncached(
        normal(
            &store,
            &border.a,
            &border.b,
            Frame::new(
                at,
                query.partial.unwrap_or(false),
                query.historical,
                completed,
            ),
            &query.source,
            source,
        )
        .await?,
    ))
}
pub(super) fn router(store: Store) -> Router {
    Router::new()
        .route("/api/v1/live/links/{id}/normal", get(frame))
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
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;

    fn instant(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }
    async fn row(
        store: &Store,
        id: i64,
        start: DateTime<Utc>,
        minutes: i64,
        value: f64,
        estimated: bool,
        legacy: bool,
    ) {
        sqlx::query("INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s,grid_interval_unverified) VALUES(?,?,?,?,?,0,?)")
            .bind(id).bind(start.timestamp()).bind((start+Duration::minutes(minutes)).timestamp())
            .bind(value).bind(estimated).bind(legacy).execute(store.reader_pool()).await.unwrap();
    }

    #[tokio::test]
    async fn exact_source_complete_signed_hour_normals_and_no_hindsight() {
        let store = Store::in_memory().await.unwrap();
        sqlx::raw_sql("INSERT INTO series VALUES(1,'physical_flow','border','ES','FR','','rebase-entsoe','MW'),
        (2,'physical_flow','border','ES','FR','','entsoe','MW'),
        (3,'physical_flow','border','FR','ES','','rebase-entsoe','MW'),
        (4,'physical_flow','border','ES','FR','','rebase-entsoe','kW'),
        (5,'physical_flow','border','ES','FR','variant','rebase-entsoe','MW')")
            .execute(store.reader_pool()).await.unwrap();
        let at = instant("2026-01-20T12:00:00Z");
        let tz = historical_usual::timezone("ES").unwrap();
        let first = at - Duration::hours(24);
        for h in 0..24 {
            let start = first + Duration::hours(h);
            let cal = historical_usual::calendar(tz, start + Duration::hours(1), at).unwrap();
            let sign = if h % 3 == 0 {
                -100.
            } else if h % 3 == 1 {
                0.
            } else {
                200.
            };
            // Each day-hour's 15+45min differing input weights count once;
            // two prior seasons, sixteen days each except the intentionally
            // incomplete hour, plus corrupt/estimated/legacy samples.
            for season in 0..2 {
                for (i, w) in cal
                    .windows
                    .iter()
                    .filter(|w| w.season == season)
                    .take(if h == 4 {
                        14
                    } else if h == 5 {
                        5
                    } else {
                        19
                    })
                    .enumerate()
                {
                    match i {
                        0 => row(&store, 1, w.start, 60, 999., true, false).await,
                        1 => row(&store, 1, w.start, 60, 999., false, true).await,
                        2 => row(&store, 1, w.start, 30, 999., false, false).await,
                        _ => {
                            row(&store, 1, w.start, 15, sign - 30., false, false).await;
                            row(
                                &store,
                                1,
                                w.start + Duration::minutes(15),
                                45,
                                sign + 10.,
                                false,
                                false,
                            )
                            .await;
                        }
                    }
                    // Tempting, incompatible samples must not fill gaps:
                    for id in 2..=5 {
                        row(&store, id, w.start, 60, 99999., false, false).await;
                    }
                }
            }
            row(&store, 1, start, 60, 99999., false, false).await;
            row(
                &store,
                1,
                start + Duration::days(1),
                60,
                99999.,
                false,
                false,
            )
            .await;
        }
        let got = normal(
            &store,
            "ES",
            "FR",
            Frame {
                at,
                partial: false,
                historical_cutoff: None,
            },
            "rebase-entsoe",
            allowed("rebase-entsoe", "physical-flow").unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(got.timezone.as_deref(), Some("Europe/Madrid"));
        assert_eq!(got.hours.len(), 24);
        for (h, row) in got.hours.iter().enumerate() {
            assert_eq!(row.start, first + Duration::hours(h as i64));
            assert_eq!(row.seasons, 2);
            let expected_days = if h == 4 {
                22
            } else if h == 5 {
                4
            } else {
                32
            };
            assert_eq!(row.days, expected_days);
            let mw = if h % 3 == 0 {
                -100.
            } else if h % 3 == 1 {
                0.
            } else {
                200.
            };
            assert_eq!(row.range, normal_range(vec![mw; expected_days]));
        }
        // Valid route uses same exact source and at; reverse/denied/partial time rejected.
        let app = router(store);
        for (link, source, time, status) in [
            (
                "ES-FR",
                "rebase-entsoe",
                "2026-01-20T12:00:00Z",
                StatusCode::OK,
            ),
            (
                "FR-ES",
                "rebase-entsoe",
                "2026-01-20T12:00:00Z",
                StatusCode::NOT_FOUND,
            ),
            (
                "ES-FR",
                "denied",
                "2026-01-20T12:00:00Z",
                StatusCode::FORBIDDEN,
            ),
            (
                "ES-FR",
                "svk",
                "2026-01-20T12:00:00Z",
                StatusCode::FORBIDDEN,
            ),
            (
                "ES-FR",
                "rebase-entsoe",
                "2026-01-20T12:15:00Z",
                StatusCode::BAD_REQUEST,
            ),
            (
                "ES-FR",
                "rebase-entsoe",
                "2099-01-20T12:00:00Z",
                StatusCode::BAD_REQUEST,
            ),
        ] {
            let request = Request::get(format!(
                "/api/v1/live/links/{link}/normal?source={source}&at={time}&historical=false"
            ))
            .header("host", "localhost")
            .body(Body::empty())
            .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), status);
            assert_eq!(response.headers()["cache-control"], "no-store");
            if status == StatusCode::OK {
                let body: serde_json::Value = serde_json::from_slice(
                    &to_bytes(response.into_body(), usize::MAX).await.unwrap(),
                )
                .unwrap();
                assert_eq!(body["hours"][0]["range"]["normal"], -100.);
                assert_eq!(body["hours"][0]["range"]["q25"], -100.);
                assert_eq!(body["hours"][0]["range"]["q75"], -100.);
                assert_eq!(body["hours"][4]["range"]["confidence"], "preliminary");
                assert_eq!(body["hours"][5]["range"], serde_json::Value::Null);
                assert_eq!(body["source_id"], "rebase-entsoe");
            }
        }
    }

    #[tokio::test]
    async fn one_prior_season_and_recent_days_are_enough_but_future_neighbours_are_not() {
        let store = Store::in_memory().await.unwrap();
        sqlx::raw_sql("INSERT INTO series VALUES(1,'physical_flow','border','ES','FR','','rebase-entsoe','MW')")
            .execute(store.reader_pool()).await.unwrap();
        let at = instant("2026-07-20T13:00:00Z");
        let target = at - Duration::hours(1);
        let tz = historical_usual::timezone("ES").unwrap();
        let cal = historical_usual::calendar(tz, at, at).unwrap();
        // 16 days of one prior season and 14 nearby days qualify.
        for season in [2, 3] {
            for w in cal
                .windows
                .iter()
                .filter(|w| w.season == season)
                .rev()
                .take(if season == 2 { 16 } else { 14 })
            {
                row(
                    &store,
                    1,
                    w.start,
                    60,
                    if season == 2 { -20. } else { 20. },
                    false,
                    false,
                )
                .await;
            }
        }
        // Displayed target and future (relative to selected boundary) excluded.
        for shift in 0..=15 {
            row(
                &store,
                1,
                target + Duration::days(shift),
                60,
                9999.,
                false,
                false,
            )
            .await;
        }
        let source = allowed("rebase-entsoe", "physical-flow").unwrap();
        let answer = normal(
            &store,
            "ES",
            "FR",
            Frame {
                at,
                partial: false,
                historical_cutoff: None,
            },
            "rebase-entsoe",
            source,
        )
        .await
        .unwrap();
        let selected = answer.hours.last().unwrap();
        assert_eq!((selected.days, selected.seasons), (30, 2));
        assert_eq!(
            selected.range,
            Some(Usual {
                low: -20.,
                q25: -20.,
                normal: -20.,
                q75: 20.,
                high: 20.,
                days: 30,
                confidence: super::super::usual::NormalConfidence::Established
            })
        );
        let partial = normal(
            &store,
            "ES",
            "FR",
            Frame {
                at: target,
                partial: true,
                historical_cutoff: None,
            },
            "rebase-entsoe",
            source,
        )
        .await
        .unwrap();
        assert_eq!(partial.hours.len(), 25);
        assert!(partial.partial);
        let reference = partial.hours.last().unwrap();
        assert_eq!((reference.start, reference.end), (target, at));
        assert_eq!((reference.days, reference.seasons), (30, 2));
        assert_eq!(reference.range, selected.range);
        let earlier = normal(
            &store,
            "ES",
            "FR",
            Frame {
                at: at - Duration::days(7),
                partial: false,
                historical_cutoff: None,
            },
            "rebase-entsoe",
            source,
        )
        .await
        .unwrap();
        assert_eq!(
            earlier.hours.last().unwrap().range.unwrap().confidence,
            super::super::usual::NormalConfidence::Preliminary
        );
    }

    #[tokio::test]
    async fn recent_only_link_ranges_progress_after_seven_and_thirty_days() {
        use super::super::usual::NormalConfidence;
        let store = Store::in_memory().await.unwrap();
        sqlx::raw_sql("INSERT INTO series VALUES(1,'physical_flow','border','ES','FR','','rebase-entsoe','MW')")
            .execute(store.reader_pool()).await.unwrap();
        let at = instant("2026-01-20T13:00:00Z");
        let tz = historical_usual::timezone("ES").unwrap();
        let source = allowed("rebase-entsoe", "physical-flow").unwrap();
        for (h, days) in [6, 7, 29, 30].into_iter().enumerate() {
            let target = at - Duration::hours(4 - h as i64);
            let cal = historical_usual::calendar(tz, target + Duration::hours(1), at).unwrap();
            for w in cal
                .windows
                .iter()
                .filter(|w| w.season == 3)
                .rev()
                .take(days)
            {
                row(
                    &store,
                    1,
                    w.start,
                    60,
                    if h % 2 == 0 { 0. } else { -50. },
                    false,
                    false,
                )
                .await;
            }
            row(
                &store,
                1,
                target + Duration::days(1),
                60,
                99999.,
                false,
                false,
            )
            .await;
        }
        let answer = normal(
            &store,
            "ES",
            "FR",
            Frame {
                at,
                partial: false,
                historical_cutoff: None,
            },
            "rebase-entsoe",
            source,
        )
        .await
        .unwrap();
        for (h, days) in [6, 7, 29, 30].into_iter().enumerate() {
            let hour = &answer.hours[20 + h];
            assert_eq!((hour.days, hour.seasons), (days, 1));
            assert_eq!(
                hour.range.map(|r| (r.normal, r.days, r.confidence)),
                (days >= 7).then_some((
                    if h % 2 == 0 { 0. } else { -50. },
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

    #[test]
    fn current_and_historical_modes_are_independent_of_partial_hour() {
        let now = instant("2027-01-02T11:24:37Z");
        let completed = historical_usual::completed_hour(now);
        assert_eq!(completed, instant("2027-01-02T11:00:00Z"));
        for partial in [false, true] {
            for (at, explicit, expected) in [
                (completed, None, None),
                (completed, Some(false), None),
                (completed, Some(true), Some(completed)),
                (completed - Duration::hours(1), None, Some(completed)),
                (completed - Duration::hours(1), Some(false), None),
            ] {
                let frame = Frame::new(at, partial, explicit, completed);
                assert_eq!(frame.historical_cutoff, expected);
                assert_eq!(frame.at, at);
                assert_eq!(frame.partial, partial);
            }
        }
    }

    #[tokio::test]
    async fn centered_link_includes_later_days_without_shifting_the_chart() {
        let store = Store::in_memory().await.unwrap();
        sqlx::raw_sql("INSERT INTO series VALUES(1,'physical_flow','border','ES','FR','','rebase-entsoe','MW'),(2,'physical_flow','border','ES','FR','','entsoe','MW')")
            .execute(store.reader_pool()).await.unwrap();
        let at = instant("2026-12-30T04:00:00Z");
        let target = at - Duration::hours(1);
        let cutoff = at + Duration::days(2);
        let source = allowed("rebase-entsoe", "physical-flow").unwrap();
        for d in -6..0 {
            row(
                &store,
                1,
                target + Duration::days(d),
                60,
                -10.,
                false,
                false,
            )
            .await;
        }
        // Target, out of scope, estimates, alternate source and not-yet-completed
        // day-hours do not count.
        row(&store, 1, target, 60, 99999., false, false).await;
        row(
            &store,
            1,
            target + Duration::days(3),
            60,
            99999.,
            false,
            false,
        )
        .await;
        row(
            &store,
            1,
            target - Duration::days(23),
            60,
            99999.,
            false,
            false,
        )
        .await;
        row(
            &store,
            1,
            target + Duration::days(23),
            60,
            99999.,
            false,
            false,
        )
        .await;
        row(
            &store,
            1,
            target - Duration::days(7),
            60,
            99999.,
            true,
            false,
        )
        .await;
        row(
            &store,
            2,
            target + Duration::days(1),
            60,
            99999.,
            false,
            false,
        )
        .await;
        let frame = Frame {
            at,
            partial: false,
            historical_cutoff: Some(cutoff),
        };
        let query = |frame| normal(&store, "ES", "FR", frame, "rebase-entsoe", source);
        let first = query(frame).await.unwrap();
        assert_eq!(first.hours.len(), 24);
        assert_eq!(first.hours[0].start, at - Duration::hours(24));
        assert_eq!(first.hours.last().unwrap().end, at);
        assert_eq!(first.hours.last().unwrap().days, 6);
        assert!(first.hours.last().unwrap().range.is_none());

        row(&store, 1, target + Duration::days(1), 60, 90., false, false).await;
        let later = query(frame).await.unwrap();
        let last = later.hours.last().unwrap();
        assert_eq!(last.days, 7);
        assert_eq!(last.range.unwrap().normal, -10.);
        assert!((last.range.unwrap().high - 60.).abs() < 1e-8);
        // Same displayed partial hour uses the identical normal, not a shifted
        // or resampled chart.
        let partial = query(Frame {
            at: target,
            partial: true,
            ..frame
        })
        .await
        .unwrap();
        assert_eq!(partial.hours.len(), 25);
        assert_eq!(partial.hours.last().unwrap().range, last.range);
        assert_eq!(partial.hours.last().unwrap().end, at);
        // Live remains trailing (including its 45-day range), with no days
        // subsequent to that live hour used in the comparison.
        let live = query(Frame {
            historical_cutoff: None,
            ..frame
        })
        .await
        .unwrap();
        assert_eq!(live.hours.last().unwrap().days, 7);
        assert_eq!(
            live.hours.last().unwrap().range,
            normal_range(vec![-10.; 6].into_iter().chain([99999.]).collect())
        );
        // Actual current-hour frame supports explicitly selecting historical
        // mode as well; future cutoff never pulls a not-yet-completed day.
        let current = query(Frame {
            historical_cutoff: Some(at),
            ..frame
        })
        .await
        .unwrap();
        assert_eq!(current.hours.last().unwrap().days, 6);
    }

    #[tokio::test]
    async fn clock_change_hours_are_never_invented_and_indexed_windows_stay_bounded() {
        let store = Store::in_memory().await.unwrap();
        let tz = historical_usual::timezone("ES").unwrap();
        for at in [
            instant("2026-03-29T04:00:00Z"),
            instant("2026-10-25T04:00:00Z"),
        ] {
            let start = at - Duration::hours(24);
            let calendars: Vec<_> = (0..24)
                .map(|h| historical_usual::calendar(tz, start + Duration::hours(h + 1), at))
                .collect();
            assert!(calendars.iter().any(Option::is_none));
            assert!(
                calendars
                    .iter()
                    .flatten()
                    .map(|c| c.windows.len())
                    .sum::<usize>()
                    <= 24 * 138
            );
            let got = normal(
                &store,
                "ES",
                "FR",
                Frame {
                    at,
                    partial: false,
                    historical_cutoff: Some(at + Duration::days(20)),
                },
                "entsoe",
                allowed("entsoe", "physical-flow").unwrap(),
            )
            .await
            .unwrap();
            assert!(got.hours.iter().all(|h| h.range.is_none() && h.days == 0));
        }
        let query = sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {SAMPLES}"));
        let plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(query)
            .bind("[100,200]")
            .bind("ES")
            .bind("FR")
            .bind("rebase-entsoe")
            .bind(3600_i64)
            .fetch_all(store.reader_pool())
            .await
            .unwrap();
        assert!(
            plan.iter()
                .any(|r| r.3.contains("SEARCH o USING PRIMARY KEY") && r.3.contains("start_s")),
            "{plan:?}"
        );
    }
}
