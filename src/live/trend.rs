//! Daily day-ahead price and consumption of one zone, about a year back, from
//! the Rebase Grid API. Read when asked for; the daily figures are worked out
//! from the stored values. A day is a Central European calendar day, so it has 23 or 25 hours
//! when the clocks change.
use super::europe::{grid_entity, zone_id};
use super::parse::steps;
use super::service::{Fetch, allowed_in, iso, loopback_host, midnight, url};
use crate::rights::private_live::{PRIVATE_LIVE_EUROPE_SCOPE, PRIVATE_LIVE_POWER_SCOPE};
use crate::store::{self, Answer, Area, Fetched, Key, Store, Value};
use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use chrono_tz::Europe::Stockholm;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};
use tokio::sync::Mutex;

/// Days shown, and reached on the first read.
const SHOWN_DAYS: i64 = 400;
/// Later reads reach this far, which also picks up revisions.
const AGAIN_DAYS: i64 = 40;
/// One request's span: a year of quarters is over the size limit for a body.
const CHUNK_DAYS: i64 = 90;
const TTL: Duration = Duration::hours(6);
const RETRY: Duration = Duration::minutes(5);
const SOURCE: &str = "rebase-entsoe";

#[derive(Clone, Copy)]
struct Measure {
    name: &'static str,
    unit: &'static str,
    scope: &'static str,
    rights: &'static str,
    stored: store::Measure,
}
const PRICE: Measure = Measure {
    name: "price.day_ahead.day_ahead_auction_price",
    unit: "EUR/MWh",
    scope: PRIVATE_LIVE_EUROPE_SCOPE,
    rights: "day-ahead-price",
    stored: store::Measure::DayAheadPrice,
};
const LOAD: Measure = Measure {
    name: "consumption.realised_load.total_load",
    unit: "MW",
    scope: PRIVATE_LIVE_POWER_SCOPE,
    rights: "total-load",
    stored: store::Measure::Load,
};

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
struct Day {
    date: NaiveDate,
    /// Of the values there are, weighted by their length.
    mean: f64,
    min: f64,
    max: f64,
    /// Some of the day has no value.
    partial: bool,
}

/// Each value with the length that its response is labelled with.
type Points = BTreeMap<DateTime<Utc>, (Duration, f64)>;

fn local_date(at: DateTime<Utc>) -> NaiveDate {
    at.with_timezone(&Stockholm).date_naive()
}

fn parse(body: &[u8], entity: &str, measure: Measure, into: &mut Points) -> Option<()> {
    #[derive(Deserialize)]
    struct Page {
        entity: String,
        name: String,
        provider: String,
        unit: String,
        resolution: String,
        points: Vec<Row>,
    }
    #[derive(Deserialize)]
    struct Row {
        valid_time: DateTime<Utc>,
        value: Option<f64>,
    }
    let page: Page = serde_json::from_slice(body).ok()?;
    let step = match page.resolution.as_str() {
        "PT15M" => Duration::minutes(15),
        "PT30M" => Duration::minutes(30),
        "PT60M" | "PT1H" => Duration::hours(1),
        _ => return None,
    };
    if page.entity != entity
        || page.name != measure.name
        || page.provider != "entsoe"
        || page.unit != measure.unit
    {
        return None;
    }
    for row in page.points {
        if let Some(value) = row.value {
            into.insert(row.valid_time, (step, value.is_finite().then_some(value)?));
        }
    }
    Some(())
}

/// The values with their intervals.
fn timed(points: &Points) -> Vec<Value> {
    let starts: Vec<_> = points.keys().copied().collect();
    let point = |(i, (&at, &(label, value)))| {
        let i: usize = i;
        // One response's label stands in where the neighbours do not tell.
        let near = i.saturating_sub(1)..(i + 2).min(starts.len());
        let step = steps(&starts[near.clone()], label)[i - near.start];
        Value::new(at, at + step, value)
    };
    points.iter().enumerate().map(point).collect()
}

/// The days from `first` to `last` that have any value.
fn daily(values: &[Value], first: NaiveDate, last: NaiveDate) -> Vec<Day> {
    // Seconds covered, the value-seconds, the lowest and the highest.
    let mut days: BTreeMap<NaiveDate, (i64, f64, f64, f64)> = BTreeMap::new();
    for v in values {
        let date = local_date(v.start);
        if date < first || date > last {
            continue;
        }
        let seconds = (v.end - v.start).num_seconds();
        let day = days.entry(date).or_insert((0, 0.0, v.value, v.value));
        day.0 += seconds;
        day.1 += v.value * seconds as f64;
        day.2 = day.2.min(v.value);
        day.3 = day.3.max(v.value);
    }
    days.into_iter()
        .filter_map(|(date, (seconds, sum, min, max))| {
            let length = midnight(date.succ_opt()?) - midnight(date);
            Some(Day {
                date,
                mean: (sum / seconds as f64 * 100.0).round() / 100.0,
                min,
                max,
                partial: seconds < length.num_seconds(),
            })
        })
        .collect()
}

pub(super) struct Trend {
    fetch: Fetch,
    /// One lock per zone, so that two requests do not read the same.
    reading: Mutex<BTreeMap<String, Arc<Mutex<()>>>>,
    store: Store,
}

impl Trend {
    pub(super) fn new(fetch: Fetch, store: Store) -> Self {
        Self {
            fetch,
            reading: Mutex::default(),
            store,
        }
    }

    /// Every request must answer, or the earlier days are kept as they are.
    async fn read(
        &self,
        entity: &str,
        measure: Measure,
        first: NaiveDate,
        last: NaiveDate,
    ) -> Option<Vec<Value>> {
        let mut points = Points::new();
        let end = midnight(last.succ_opt()?);
        let mut from = midnight(first);
        while from < end {
            let to = (from + Duration::days(CHUNK_DAYS)).min(end);
            let body = (self.fetch)(url(
                &format!(
                    "https://grid.rebase.energy/api/v1/entities/{entity}/timeseries/{}/values",
                    measure.name
                ),
                &[
                    ("provider", "entsoe"),
                    ("start", &iso(from)),
                    ("end", &iso(to)),
                ],
            ))
            .await?;
            parse(&body, entity, measure, &mut points)?;
            from = to;
        }
        Some(timed(&points))
    }

    /// The measure's days, read again first if they are due.
    async fn series(&self, entity: &str, measure: Measure) -> Result<SeriesView, sqlx::Error> {
        let zone = zone_id(entity).unwrap_or(entity);
        let mut view = SeriesView {
            status: "unavailable",
            days: Vec::new(),
            source: None,
        };
        // After the review period earlier values are not shown either.
        let Some(credit) = allowed_in(measure.scope, SOURCE, measure.rights) else {
            return Ok(view);
        };
        let job = format!("trend/{}/{zone}", measure.rights);
        let area = Area::Zone(zone.to_owned());
        let now = Utc::now();
        let today = local_date(now);
        let mut read = self.store.fetched(&job).await?;
        // A new day has values of its own, however fresh the last read.
        let new_day = read.is_some_and(|r| !r.failed && local_date(r.attempted) != today);
        if new_day || Fetched::due(read, now, TTL, RETRY) {
            // Far back again if the last read is too old to overlap.
            let back = match read.and_then(|r| r.covered) {
                Some((_, to)) if now - to < Duration::days(AGAIN_DAYS - 1) => AGAIN_DAYS,
                _ => SHOWN_DAYS,
            };
            let first = today - Duration::days(back);
            let result = self.read(entity, measure, first, today).await;
            // Waiting for the source can take longer than the retry spacing.
            let read_at = Utc::now();
            match result {
                Some(values) => {
                    let key = Key {
                        measure: measure.stored,
                        area: area.clone(),
                        variant: String::new(),
                        source: SOURCE,
                        unit: measure.unit,
                    };
                    let answer = Answer {
                        covers: Some((midnight(first), now)),
                        ..Answer::new(&job, vec![(key, values)])
                    };
                    self.store.save(answer, read_at).await;
                }
                None => self.store.save_failure(&job, read_at).await,
            }
            read = self.store.fetched(&job).await?;
        }
        view.status = Fetched::status(read);
        // What other views have read of it is there too, but is not a trend.
        if read.and_then(|r| r.succeeded).is_none() {
            return Ok(view);
        }
        let first = today - Duration::days(SHOWN_DAYS);
        let (from, to) = (midnight(first), midnight(today + Duration::days(1)));
        let found = self.store.read(measure.stored, &area, from, to).await?;
        let own = found.iter().find(|s| s.source == SOURCE);
        view.days = own.map_or(Vec::new(), |s| daily(&s.values, first, today));
        if !view.days.is_empty() {
            view.source = Some(SourceView {
                attribution: credit.attribution,
                terms: credit.terms,
                source: credit.source,
            });
        }
        Ok(view)
    }

    async fn trend(&self, id: String, entity: String) -> Result<Body, sqlx::Error> {
        let lock = self
            .reading
            .lock()
            .await
            .entry(entity.clone())
            .or_default()
            .clone();
        let _only = lock.lock().await;
        let (price, load) =
            tokio::try_join!(self.series(&entity, PRICE), self.series(&entity, LOAD))?;
        Ok(Body {
            mode: "private-live-trend",
            zone: id,
            price,
            load,
        })
    }
}

#[derive(Serialize)]
struct SourceView {
    attribution: &'static str,
    terms: &'static str,
    source: &'static str,
}
#[derive(Serialize)]
struct SeriesView {
    status: &'static str,
    /// Oldest first; a day without any value is left out.
    days: Vec<Day>,
    source: Option<SourceView>,
}
#[derive(Serialize)]
struct Body {
    mode: &'static str,
    zone: String,
    price: SeriesView,
    load: SeriesView,
}

#[derive(Deserialize)]
struct Selection {
    zone: Option<String>,
}

async fn trend(
    State(service): State<Arc<Trend>>,
    Query(selection): Query<Selection>,
    headers: HeaderMap,
) -> Response {
    if !loopback_host(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(id) = selection.zone else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Some(entity) = grid_entity(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    // A task of its own: a disconnecting client must not cancel the read.
    match tokio::spawn(async move { service.trend(id, entity).await }).await {
        Ok(Ok(body)) => ([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response(),
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

pub(super) fn router(service: Trend) -> Router {
    Router::new()
        .route("/api/v1/live/trend", get(trend))
        .with_state(Arc::new(service))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    fn date(month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, month, day).unwrap()
    }
    fn quarters(day: NaiveDate, count: i64, value: f64) -> Points {
        let start = midnight(day);
        (0..count)
            .map(|i| {
                let step = Duration::minutes(15);
                (start + step * i as i32, (step, value))
            })
            .collect()
    }

    #[test]
    fn a_day_follows_the_clock_changes_and_keeps_negative_and_zero() {
        for (day, whole) in [(date(3, 29), 92), (date(10, 25), 100), (date(1, 15), 96)] {
            let days = daily(&timed(&quarters(day, whole, -5.0)), day, day);
            assert_eq!(
                (days.len(), days[0].partial, days[0].mean),
                (1, false, -5.0)
            );
            assert!(daily(&timed(&quarters(day, whole - 1, 0.0)), day, day)[0].partial);
        }
        let mut points = quarters(date(1, 15), 2, -10.0);
        let later = midnight(date(1, 15)) + Duration::hours(1);
        points.insert(later, (Duration::hours(1), 0.0));
        let day = daily(&timed(&points), date(1, 15), date(1, 15))[0];
        // Half an hour at -10 and an hour at 0.
        assert_eq!((day.mean, day.min, day.max), (-3.33, -10.0, 0.0));
    }

    fn fake(calls: Arc<AtomicUsize>, down: Arc<AtomicBool>) -> Fetch {
        Arc::new(move |url: reqwest::Url| {
            calls.fetch_add(1, Ordering::SeqCst);
            let path: Vec<&str> = url.path().split('/').collect();
            let (entity, name) = (path[4].to_owned(), path[6].to_owned());
            let unit = if name == PRICE.name { "EUR/MWh" } else { "MW" };
            let body = serde_json::json!({"entity":entity,"name":name,"provider":"entsoe",
                "unit":unit,"resolution":"PT60M",
                "points":[{"valid_time": iso(Utc::now()), "value": 40.0}]});
            let down = down.load(Ordering::SeqCst);
            Box::pin(async move { (!down).then(|| serde_json::to_vec(&body).unwrap()) })
        })
    }

    #[tokio::test]
    async fn a_year_is_read_in_parts_once_and_kept() {
        let store = Store::in_memory().await.unwrap();
        let (calls, down) = (
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        let service = Trend::new(fake(calls.clone(), down.clone()), store.clone());
        let read = async |service: &Trend| {
            let body = service.trend("SE3".into(), "SE-SE3".into()).await;
            body.unwrap()
        };
        let body = read(&service).await;
        assert_eq!((body.price.status, body.load.days.len()), ("ok", 1));
        // Five parts of a year for each of the two measures.
        assert_eq!(calls.load(Ordering::SeqCst), 10);
        let again = Trend::new(fake(calls.clone(), down.clone()), store.clone());
        assert_eq!(read(&again).await.price.days.len(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 10);
        // Then only the last weeks, in one part each.
        store.age(Duration::hours(7)).await;
        assert_eq!(read(&again).await.price.status, "ok");
        assert_eq!(calls.load(Ordering::SeqCst), 12);
        // What was read stays when the source does not answer.
        store.age(Duration::hours(7)).await;
        down.store(true, Ordering::SeqCst);
        let body = read(&again).await;
        assert_eq!((body.price.status, body.price.days.len()), ("stale", 1));
    }

    #[tokio::test]
    async fn a_source_that_does_not_answer_is_unavailable() {
        let down = Arc::new(AtomicBool::new(true));
        let service = Trend::new(
            fake(Arc::default(), down),
            Store::in_memory().await.unwrap(),
        );
        let body = service.trend("SE3".into(), "SE-SE3".into()).await.unwrap();
        assert_eq!(body.price.status, "unavailable");
        assert!(body.price.days.is_empty() && body.price.source.is_none());
    }
}
