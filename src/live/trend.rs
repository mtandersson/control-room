//! Daily day-ahead price and consumption of one zone, about a year back, from
//! the Rebase Grid API. Read when asked for, and only the daily figures are
//! kept. A day is a Central European calendar day, so it has 23 or 25 hours
//! when the clocks change.
use super::europe::grid_entity;
use super::parse::steps;
use super::service::{Fetch, allowed_in, cache_path, iso, loopback_host, open_cache, storage, url};
use crate::rights::Credit;
use crate::rights::private_live::{
    PRIVATE_LIVE_EUROPE_SCOPE, PRIVATE_LIVE_POWER_SCOPE, can_cache_live,
};
use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{DateTime, Duration, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Europe::Stockholm;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use std::{collections::BTreeMap, path::Path, sync::Arc};
use tokio::sync::Mutex;

/// Row name in the series cache; no Grid series is called this.
const STORED: &str = "control-room.trend";
/// Days kept, and reached on the first read.
const KEPT_DAYS: i64 = 400;
/// Later reads reach this far, which also picks up revisions.
const AGAIN_DAYS: i64 = 40;
/// One request's span: a year of quarters is over the size limit for a body.
const CHUNK_DAYS: i64 = 90;
const TTL: i64 = 6 * 3600;
const RETRY: i64 = 300;

#[derive(Clone, Copy)]
struct Measure {
    name: &'static str,
    unit: &'static str,
    scope: &'static str,
    rights: &'static str,
}
const PRICE: Measure = Measure {
    name: "price.day_ahead.day_ahead_auction_price",
    unit: "EUR/MWh",
    scope: PRIVATE_LIVE_EUROPE_SCOPE,
    rights: "day-ahead-price",
};
const LOAD: Measure = Measure {
    name: "consumption.realised_load.total_load",
    unit: "MW",
    scope: PRIVATE_LIVE_POWER_SCOPE,
    rights: "total-load",
};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Day {
    date: NaiveDate,
    /// Of the values there are, weighted by their length.
    mean: f64,
    min: f64,
    max: f64,
    /// Some of the day has no value.
    partial: bool,
}

/// Each value with the length of its interval.
type Points = BTreeMap<DateTime<Utc>, (Duration, f64)>;

fn midnight(date: NaiveDate) -> Option<DateTime<Utc>> {
    Stockholm
        .from_local_datetime(&date.and_time(NaiveTime::MIN))
        .earliest()
        .map(|at| at.with_timezone(&Utc))
}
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

/// The days from `first` to `last` that have any value.
fn daily(points: &Points, first: NaiveDate, last: NaiveDate) -> Vec<Day> {
    // Seconds covered, the value-seconds, the lowest and the highest.
    let mut days: BTreeMap<NaiveDate, (i64, f64, f64, f64)> = BTreeMap::new();
    let starts: Vec<_> = points.keys().copied().collect();
    // One response's label stands in where the neighbours do not tell.
    let fallback = points.values().map(|&(label, _)| label);
    let timed = fallback.enumerate().map(|(i, label)| {
        let near = i.saturating_sub(1)..(i + 2).min(starts.len());
        steps(&starts[near.clone()], label)[i - near.start]
    });
    for ((&at, &(_, value)), step) in points.iter().zip(timed) {
        let date = local_date(at);
        if date < first || date > last {
            continue;
        }
        let day = days.entry(date).or_insert((0, 0.0, value, value));
        day.0 += step.num_seconds();
        day.1 += value * step.num_seconds() as f64;
        day.2 = day.2.min(value);
        day.3 = day.3.max(value);
    }
    days.into_iter()
        .filter_map(|(date, (seconds, sum, min, max))| {
            let length = midnight(date.succ_opt()?)? - midnight(date)?;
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

/// Last good days of one measure. A failed read keeps them, marked stale.
#[derive(Default, Clone, Serialize, Deserialize)]
struct Slot {
    days: Vec<Day>,
    fetched_at: Option<DateTime<Utc>>,
    #[serde(skip)]
    attempted_at: Option<DateTime<Utc>>,
    #[serde(skip)]
    failed: bool,
}
impl Slot {
    fn due(&self, now: DateTime<Utc>) -> bool {
        let (last, ttl) = if self.failed {
            (self.attempted_at, RETRY)
        } else {
            (self.fetched_at, TTL)
        };
        last.is_none_or(|at| {
            // A new day has values of its own, however fresh the last read.
            now < at || now - at >= Duration::seconds(ttl) || local_date(at) != local_date(now)
        })
    }
    /// Newly read days replace the same dates; old ones are dropped.
    fn keep(&mut self, new: Vec<Day>, today: NaiveDate) {
        let mut days: BTreeMap<NaiveDate, Day> = self.days.iter().map(|d| (d.date, *d)).collect();
        days.extend(new.into_iter().map(|d| (d.date, d)));
        let oldest = today - Duration::days(KEPT_DAYS);
        self.days = days.into_values().filter(|d| d.date >= oldest).collect();
    }
    fn status(&self) -> &'static str {
        match (self.fetched_at, self.failed) {
            (Some(_), false) => "ok",
            (Some(_), true) => "stale",
            (None, _) => "unavailable",
        }
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
struct Zone {
    price: Slot,
    load: Slot,
}

pub(super) struct Trend {
    fetch: Fetch,
    /// One lock per zone.
    zones: Mutex<BTreeMap<String, Arc<Mutex<Zone>>>>,
    database: Option<SqlitePool>,
}

impl Trend {
    pub(super) fn new(fetch: Fetch) -> Self {
        Self {
            fetch,
            zones: Mutex::default(),
            database: None,
        }
    }

    pub(super) async fn with_local_cache(self) -> Self {
        self.with_cache(&cache_path()).await
    }

    async fn with_cache(mut self, path: &Path) -> Self {
        if !can_cache_live() {
            return self;
        }
        let Some(pool) = open_cache(path).await else {
            return self;
        };
        match storage::load_series(&pool).await {
            Ok(rows) => {
                let zones = self.zones.get_mut();
                for (entity, name, payload) in rows {
                    if name == STORED
                        && let Ok(zone) = serde_json::from_slice::<Zone>(&payload)
                    {
                        zones.insert(entity, Arc::new(Mutex::new(zone)));
                    }
                }
            }
            Err(_) => eprintln!("Cannot read private live cache. Starting fresh."),
        }
        self.database = Some(pool);
        self
    }

    /// Every request must answer, or the earlier days are kept as they are.
    async fn read(
        &self,
        entity: &str,
        measure: Measure,
        first: NaiveDate,
        last: NaiveDate,
    ) -> Option<Vec<Day>> {
        let mut points = Points::new();
        let end = midnight(last.succ_opt()?)?;
        let mut from = midnight(first)?;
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
        Some(daily(&points, first, last))
    }

    /// Reads the measure if it is due. Returns its credit while it is allowed.
    async fn refresh(&self, entity: &str, measure: Measure, slot: &mut Slot) -> Option<Credit> {
        let credit = allowed_in(measure.scope, "rebase-entsoe", measure.rights);
        // After the review period earlier values go too.
        if credit.is_none() {
            *slot = Slot::default();
        }
        let now = Utc::now();
        if credit.is_some() && slot.due(now) {
            let today = local_date(now);
            // Far back again if the last read is too old to overlap.
            let back = match slot.fetched_at {
                Some(at) if now - at < Duration::days(AGAIN_DAYS - 1) => AGAIN_DAYS,
                _ => KEPT_DAYS,
            };
            let first = today - Duration::days(back);
            let result = self.read(entity, measure, first, today).await;
            // Waiting for the source can take longer than the retry spacing.
            let now = Utc::now();
            slot.attempted_at = Some(now);
            slot.failed = result.is_none();
            if let Some(days) = result {
                slot.keep(days, today);
                slot.fetched_at = Some(now);
            }
        }
        credit
    }

    async fn trend(&self, id: String, entity: String) -> Body {
        let zone = self
            .zones
            .lock()
            .await
            .entry(entity.clone())
            .or_default()
            .clone();
        let mut zone = zone.lock().await;
        let read_at = (zone.price.fetched_at, zone.load.fetched_at);
        let price = self.refresh(&entity, PRICE, &mut zone.price).await;
        let load = self.refresh(&entity, LOAD, &mut zone.load).await;
        if read_at != (zone.price.fetched_at, zone.load.fetched_at) {
            self.save(&entity, &zone).await;
        }
        let series = |slot: &Slot, credit: &Option<Credit>| SeriesView {
            status: slot.status(),
            days: slot.days.clone(),
            source: credit
                .as_ref()
                .filter(|_| !slot.days.is_empty())
                .map(|credit| SourceView {
                    attribution: credit.attribution,
                    terms: credit.terms,
                    source: credit.source,
                }),
        };
        Body {
            mode: "private-live-trend",
            zone: id,
            price: series(&zone.price, &price),
            load: series(&zone.load, &load),
        }
    }

    async fn save(&self, entity: &str, zone: &Zone) {
        if let Some(pool) = &self.database
            && can_cache_live()
            && let Ok(payload) = serde_json::to_vec(zone)
            && storage::save_series(pool, entity, STORED, payload)
                .await
                .is_err()
        {
            eprintln!("Cannot save private live cache. Keeping values in memory.");
        }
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
        Ok(body) => ([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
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
        let start = midnight(day).unwrap();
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
            let days = daily(&quarters(day, whole, -5.0), day, day);
            assert_eq!(
                (days.len(), days[0].partial, days[0].mean),
                (1, false, -5.0)
            );
            assert!(daily(&quarters(day, whole - 1, 0.0), day, day)[0].partial);
        }
        let mut points = quarters(date(1, 15), 2, -10.0);
        let later = midnight(date(1, 15)).unwrap() + Duration::hours(1);
        points.insert(later, (Duration::hours(1), 0.0));
        let day = daily(&points, date(1, 15), date(1, 15))[0];
        // Half an hour at -10 and an hour at 0.
        assert_eq!((day.mean, day.min, day.max), (-3.33, -10.0, 0.0));
    }

    #[test]
    fn a_revised_day_replaces_the_earlier_one() {
        let day = |d, mean| Day {
            date: date(3, d),
            mean,
            min: mean,
            max: mean,
            partial: false,
        };
        let mut slot = Slot::default();
        slot.keep(vec![day(1, 1.0), day(2, 2.0)], date(3, 2));
        slot.keep(vec![day(2, 3.0)], date(3, 3));
        assert_eq!(slot.days, [day(1, 1.0), day(2, 3.0)]);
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
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("live.sqlite");
        let (calls, down) = (Arc::new(AtomicUsize::new(0)), Arc::default());
        let service = Trend::new(fake(calls.clone(), down))
            .with_cache(&path)
            .await;
        let body = service.trend("SE3".into(), "SE-SE3".into()).await;
        assert_eq!((body.price.status, body.load.days.len()), ("ok", 1));
        // Five parts of a year for each of the two measures.
        assert_eq!(calls.load(Ordering::SeqCst), 10);
        let again = Trend::new(fake(calls.clone(), Arc::default()))
            .with_cache(&path)
            .await;
        let body = again.trend("SE3".into(), "SE-SE3".into()).await;
        assert_eq!(body.price.days.len(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 10);
    }

    #[tokio::test]
    async fn a_source_that_does_not_answer_is_unavailable() {
        let down = Arc::new(AtomicBool::new(true));
        let service = Trend::new(fake(Arc::default(), down));
        let body = service.trend("SE3".into(), "SE-SE3".into()).await;
        assert_eq!(body.price.status, "unavailable");
        assert!(body.price.days.is_empty() && body.price.source.is_none());
    }
}
