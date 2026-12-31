//! Daily day-ahead price and consumption of one zone, about a year back, from
//! the Rebase Grid API. Read when asked for; the daily figures are worked out
//! from the stored values. Prices set in another currency than the euro are
//! those that the collection has stored, each converted with its own day's rate. A day is a Central European calendar day, so it has 23 or 25 hours
//! when the clocks change.
use super::catalog::{grid_entity, zone_id};
use super::grid;
use super::national::{self, Foreign};
use super::net::{Fetch, allowed_in, loopback_host, midnight};
use super::parse::whole_hours;
use super::rates::{self, in_euro};
use super::series;
use crate::rights::Credit;
use crate::rights::private_live::{PRIVATE_LIVE_EUROPE_SCOPE, PRIVATE_LIVE_POWER_SCOPE};
use crate::store::{self, Answer, Area, Fetched, Key, Status, Store, Value};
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
use ts_rs::TS;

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

#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[ts(rename = "TrendDay")]
struct Day {
    date: NaiveDate,
    /// Of the values there are, weighted by their length.
    mean: f64,
    min: f64,
    max: f64,
    /// Some of the day has no value.
    partial: bool,
}

fn local_date(at: DateTime<Utc>) -> NaiveDate {
    at.with_timezone(&Stockholm).date_naive()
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
        let wanted = grid::Wanted {
            entity,
            name: measure.name,
            provider: "entsoe",
            unit: measure.unit,
        };
        let mut found = BTreeMap::new();
        let end = midnight(last.succ_opt()?);
        let mut from = midnight(first);
        while from < end {
            let to = (from + Duration::days(CHUNK_DAYS)).min(end);
            let values = grid::labelled(&self.fetch, wanted, from, to).await?;
            found.extend(values.into_iter().map(|v| (v.start, v)));
            from = to;
        }
        Some(grid::timed(found.into_values().collect()))
    }

    /// The measure's days, read again first if they are due.
    async fn series(&self, entity: &str, measure: Measure) -> Result<SeriesView, sqlx::Error> {
        let zone = zone_id(entity).unwrap_or(entity);
        let mut view = SeriesView::empty();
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
        view.days = own.map_or(Vec::new(), |s| match measure.stored {
            store::Measure::Load => daily(whole_hours(&s.values), first, today),
            _ => daily(&s.values, first, today),
        });
        if !view.days.is_empty() {
            view.source = Some(credit);
        }
        Ok(view)
    }

    /// The price of a zone with another currency, from what is stored.
    async fn converted(&self, own: Foreign) -> Result<SeriesView, sqlx::Error> {
        let mut view = SeriesView::empty();
        let (name, source) = own.price;
        let allowed = |provider, rights| allowed_in(PRIVATE_LIVE_EUROPE_SCOPE, provider, rights);
        let (Some(credit), Some(rate_credit)) = (
            allowed(source, PRICE.rights),
            allowed(own.currency.source, "exchange-rate"),
        ) else {
            return Ok(view);
        };
        let read = self.store.fetched(&series::job(own.zone, name)).await?;
        let today = local_date(Utc::now());
        let first = today - Duration::days(SHOWN_DAYS);
        let (from, to) = (midnight(first), midnight(today + Duration::days(1)));
        let area = Area::Zone(own.zone.to_owned());
        let prices = self.store.read(PRICE.stored, &area, from, to).await?;
        let area = Area::Currency(own.currency.code.to_owned());
        let before = from - Duration::days(rates::RATE_DAYS);
        let measure = store::Measure::ExchangeRate;
        let rates = self.store.read(measure, &area, before, to).await?;
        let prices = prices.iter().find(|s| s.source == source);
        let rates = rates.iter().find(|s| s.source == own.currency.source);
        if let (Some(prices), Some(rates)) = (prices, rates) {
            let euro = in_euro(&prices.values, &rates.values, own.time);
            view.days = daily(&euro.collect::<Vec<_>>(), first, today);
        }
        if !view.days.is_empty() {
            view.status = Fetched::status(read);
            view.source = Some(credit);
            view.rate_source = Some(rate_credit);
        }
        Ok(view)
    }

    async fn price(&self, entity: &str) -> Result<SeriesView, sqlx::Error> {
        match zone_id(entity).and_then(national::foreign) {
            Some(own) => self.converted(own).await,
            None => self.series(entity, PRICE).await,
        }
    }

    async fn load(&self, entity: &str) -> Result<SeriesView, sqlx::Error> {
        if zone_id(entity).and_then(grid_entity).is_none() {
            return Ok(SeriesView::empty());
        }
        self.series(entity, LOAD).await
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
        let (price, load) = tokio::try_join!(self.price(&entity), self.load(&entity))?;
        Ok(Body {
            mode: "private-live-trend",
            zone: id,
            price,
            load,
        })
    }
}

#[derive(Serialize, TS)]
#[ts(rename = "TrendSeries")]
struct SeriesView {
    status: Status,
    /// Oldest first; a day without any value is left out.
    days: Vec<Day>,
    source: Option<Credit>,
    /// Set where the prices are converted to EUR.
    rate_source: Option<Credit>,
}
impl SeriesView {
    fn empty() -> Self {
        Self {
            status: Status::Unavailable,
            days: Vec::new(),
            source: None,
            rate_source: None,
        }
    }
}
#[derive(Serialize, TS)]
#[ts(rename = "Trend")]
pub(super) struct Body {
    #[ts(type = "'private-live-trend'")]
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
    // Iceland has a price, but nothing in the Grid API.
    let own = || national::foreign(&id).map(|own| own.zone.to_owned());
    let Some(entity) = grid_entity(&id).or_else(own) else {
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
    use super::super::net::iso;
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    fn date(month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, month, day).unwrap()
    }
    fn quarters(day: NaiveDate, count: i64, value: f64) -> Vec<Value> {
        let start = midnight(day);
        (0..count)
            .map(|i| {
                let step = Duration::minutes(15);
                let at = start + step * i as i32;
                Value::new(at, at + step, value)
            })
            .collect()
    }

    #[test]
    fn a_day_follows_the_clock_changes_and_keeps_negative_and_zero() {
        for (day, whole) in [(date(3, 29), 92), (date(10, 25), 100), (date(1, 15), 96)] {
            let days = daily(&grid::timed(quarters(day, whole, -5.0)), day, day);
            assert_eq!(
                (days.len(), days[0].partial, days[0].mean),
                (1, false, -5.0)
            );
            assert!(daily(&grid::timed(quarters(day, whole - 1, 0.0)), day, day)[0].partial);
        }
        let mut points = quarters(date(1, 15), 2, -10.0);
        let later = midnight(date(1, 15)) + Duration::hours(1);
        points.push(Value::new(later, later + Duration::hours(1), 0.0));
        let day = daily(&grid::timed(points), date(1, 15), date(1, 15))[0];
        // Half an hour at -10 and an hour at 0.
        assert_eq!((day.mean, day.min, day.max), (-3.33, -10.0, 0.0));
    }

    fn fake(calls: Arc<AtomicUsize>, down: Arc<AtomicBool>) -> Fetch {
        Arc::new(move |url: reqwest::Url| {
            calls.fetch_add(1, Ordering::SeqCst);
            let path: Vec<&str> = url.path().split('/').collect();
            let (entity, name) = (path[4].to_owned(), path[6].to_owned());
            let unit = if name == PRICE.name { "EUR/MWh" } else { "MW" };
            // A whole hour, and then a quarter that is far too high.
            let hour = midnight(local_date(Utc::now()));
            let rows = [0, 15, 30, 45, 60].map(|minute| {
                let value = if minute < 60 { 40.0 } else { 400.0 };
                serde_json::json!({"valid_time": iso(hour + Duration::minutes(minute)), "value": value})
            });
            let body = serde_json::json!({"entity":entity,"name":name,"provider":"entsoe",
                "unit":unit,"resolution":"PT15M","points":rows});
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
        assert_eq!((body.price.status, body.load.days.len()), (Status::Ok, 1));
        // The hour that is not complete counts for prices only.
        assert_eq!(
            (body.price.days[0].max, body.load.days[0].max),
            (400.0, 40.0)
        );
        // Five parts of a year for each of the two measures.
        assert_eq!(calls.load(Ordering::SeqCst), 10);
        let again = Trend::new(fake(calls.clone(), down.clone()), store.clone());
        assert_eq!(read(&again).await.price.days.len(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 10);
        // Then only the last weeks, in one part each.
        store.age(Duration::hours(7)).await;
        assert_eq!(read(&again).await.price.status, Status::Ok);
        assert_eq!(calls.load(Ordering::SeqCst), 12);
        // What was read stays when the source does not answer.
        store.age(Duration::hours(7)).await;
        down.store(true, Ordering::SeqCst);
        let body = read(&again).await;
        assert_eq!(
            (body.price.status, body.price.days.len()),
            (Status::Stale, 1)
        );
    }

    #[tokio::test]
    async fn a_price_in_another_currency_has_the_rate_of_each_day() {
        let store = Store::in_memory().await.unwrap();
        let service = Trend::new(Arc::new(|_| Box::pin(async { None })), store.clone());
        let read = async || {
            let body = service.trend("TR".into(), "TR".into()).await;
            body.unwrap().price
        };
        assert_eq!(read().await.status, Status::Unavailable);
        let now = Utc::now();
        let noon = |back| midnight(local_date(now) - Duration::days(back)) + Duration::hours(12);
        let own = national::foreign("TR").unwrap();
        let save = async |measure, area, source, unit, values: [f64; 2], hours| {
            let key = Key {
                measure,
                area,
                variant: String::new(),
                source,
                unit,
            };
            let value = |(back, v)| Value::new(noon(back), noon(back) + Duration::hours(hours), v);
            let values = [40, 2].into_iter().zip(values).map(value).collect();
            let job = series::job("TR", own.price.0);
            store
                .save(Answer::new(&job, vec![(key, values)]), now)
                .await;
        };
        let (zone, currency) = (Area::Zone("TR".into()), Area::Currency("TRY".into()));
        let measure = store::Measure::ExchangeRate;
        save(PRICE.stored, zone, "epias", "TRY/MWh", [100.0, 100.0], 1).await;
        // A price without a rate is not shown.
        assert!(read().await.days.is_empty());
        save(measure, currency, "ecb", "EUR/TRY", [0.5, 0.25], 24).await;
        let price = read().await;
        assert_eq!(price.status, Status::Ok);
        let means: Vec<f64> = price.days.iter().map(|d| d.mean).collect();
        assert_eq!(means, [50.0, 25.0]);
        assert!(price.rate_source.is_some());
    }

    #[tokio::test]
    async fn a_source_that_does_not_answer_is_unavailable() {
        let down = Arc::new(AtomicBool::new(true));
        let service = Trend::new(
            fake(Arc::default(), down),
            Store::in_memory().await.unwrap(),
        );
        let body = service.trend("SE3".into(), "SE-SE3".into()).await.unwrap();
        assert_eq!(body.price.status, Status::Unavailable);
        assert!(body.price.days.is_empty() && body.price.source.is_none());
    }
}
