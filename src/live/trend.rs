//! Daily day-ahead price and consumption of one zone, about a year back, from the
//! same sources as the other views. Read when asked for; the daily figures are
//! worked out from the stored values. Prices set in another currency than the
//! euro are those that the collection has stored, each converted with its own
//! day's rate. A day is a Central European calendar day, so it has 23 or 25 hours
//! when the clocks change.
use super::catalog::{CATALOG, CatalogZone, PRICE, grid_entity, zone_id};
use super::choice;
use super::collect;
use super::gb;
use super::grid;
use super::national::{self, Foreign};
use super::net::{Access, Fetch, Local, allowed_in, midnight, uncached};
use super::origins::{Origin, Read, TypeSeries, loads};
use super::parse::whole_hours;
use super::rates::{self, in_euro};
use super::series::{self, LOAD};
use crate::error::{ApiError, Query};
use crate::rights::Credit;
use crate::rights::private_live::{PRIVATE_LIVE_EUROPE_SCOPE, PRIVATE_LIVE_POWER_SCOPE};
use crate::store::{Answer, Area, Fetched, Key, Measure, Status, Store, Value};
use axum::{Router, extract::State, response::Response, routing::get};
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
/// Elexon answers for about four weeks at most. These can touch two days more.
const BRITISH_DAYS: i64 = 26;

/// What a trend is read from.
#[derive(Clone, Copy)]
enum Wanted<'a> {
    /// The price that ENTSO-E has for the Grid entity.
    Price(&'a str),
    Load(&'static Origin, &'a str),
}
const PRICE_UNIT: &str = "EUR/MWh";

/// One day of prices or consumption, in the unit of the series.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = TrendDay))]
struct Day {
    /// The day, in Swedish time.
    date: NaiveDate,
    /// Mean of the values there are, weighted by their length.
    mean: f64,
    /// The lowest value.
    min: f64,
    /// The highest value.
    max: f64,
    /// Some of the day has no value, such as today's consumption.
    partial: bool,
    /// Whose consumption the day's figures leave out. Omitted when nobody is
    /// known to be missing.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schema(value_type = String))]
    missing: Option<&'static str>,
    #[serde(skip)]
    seconds: i64,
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
                missing: None,
                seconds,
            })
        })
        .collect()
}

/// The days of the best source, and those of the next where it has nothing or
/// less than half as much. A day is of one source: a part of it from another
/// would shift its mean.
fn filled(best: Vec<Day>, next: Vec<Day>) -> Vec<Day> {
    let mut days: BTreeMap<_, _> = next.into_iter().map(|d| (d.date, d)).collect();
    for day in best {
        let other = days.get(&day.date).map_or(0, |d| d.seconds);
        if day.seconds * 2 >= other {
            days.insert(day.date, day);
        }
    }
    days.into_values().collect()
}

/// The first and the last day shown, and when they begin and end.
fn shown() -> (NaiveDate, NaiveDate, DateTime<Utc>, DateTime<Utc>) {
    let today = local_date(Utc::now());
    let first = today - Duration::days(SHOWN_DAYS);
    let after = midnight(today + Duration::days(1));
    (first, today, midnight(first), after)
}

/// The time in parts of so many days.
fn spans(
    from: DateTime<Utc>,
    end: DateTime<Utc>,
    days: i64,
) -> impl Iterator<Item = (DateTime<Utc>, DateTime<Utc>)> {
    let step = Duration::days(days);
    let starts = std::iter::successors(Some(from), move |&at| Some(at + step));
    let starts = starts.take_while(move |&at| at < end);
    starts.map(move |at| (at, (at + step).min(end)))
}

pub(super) struct Trend {
    fetch: Fetch,
    /// One lock per zone, so that two requests do not read the same.
    reading: Mutex<BTreeMap<String, Arc<Mutex<()>>>>,
    store: Store,
    access: Access,
}

impl Trend {
    pub(super) fn new(fetch: Fetch, store: Store) -> Self {
        Self {
            fetch,
            reading: Mutex::default(),
            store,
            access: Access::default(),
        }
    }

    /// Every request must answer, or the earlier days are kept as they are.
    async fn read(
        &self,
        wanted: Wanted<'_>,
        key: &Key,
        first: NaiveDate,
        last: NaiveDate,
    ) -> Option<Vec<Value>> {
        let end = midnight(last.succ_opt()?);
        let whole = async |entity, name, provider, unit| {
            let wanted = grid::Wanted {
                entity,
                name,
                provider,
                unit,
            };
            let mut found = grid::Slots::default();
            for (from, to) in spans(midnight(first), end, CHUNK_DAYS) {
                self.access.allows(key).then_some(())?;
                found.extend(grid::slots(&self.fetch, wanted, from, to).await?)?;
            }
            found.values()
        };
        match wanted {
            Wanted::Price(entity) => whole(entity, PRICE, "entsoe", PRICE_UNIT).await,
            Wanted::Load(origin, _) if origin.provider == "elexon" => {
                let mut found = BTreeMap::new();
                for (from, to) in spans(midnight(first), end, BRITISH_DAYS) {
                    self.access.allows(key).then_some(())?;
                    let values =
                        gb::demand(&self.fetch, from, to.min(Utc::now()).max(from)).await?;
                    found.extend(values.into_iter().map(|v| (v.0, v)));
                }
                let value = |(start, end, value)| Value::new(start, end, value);
                Some(found.into_values().map(value).collect())
            }
            Wanted::Load(origin, entity) => {
                let mut parts = Vec::new();
                for entity in origin.entities(entity) {
                    let values = whole(entity, LOAD, origin.provider, origin.unit).await?;
                    let series = vec![TypeSeries {
                        kind: "total_load".into(),
                        points: origin.in_mw(values),
                    }];
                    parts.push(Read {
                        series,
                        failed: Vec::new(),
                    });
                }
                Some(origin.shaped(parts)?.series.pop()?.points)
            }
        }
    }

    /// Reads the job again if it is due, and tells how it stands.
    async fn refresh(
        &self,
        job: &str,
        wanted: Wanted<'_>,
        key: Key,
    ) -> Result<Option<Fetched>, sqlx::Error> {
        let now = Utc::now();
        let today = local_date(now);
        let read = self.store.fetched(job).await?;
        if !self.access.allows(&key) {
            return Ok(None);
        }
        // A new day has values of its own, however fresh the last read.
        let new_day = read.is_some_and(|r| !r.failed && local_date(r.attempted) != today);
        if !new_day && !Fetched::due(read, now, TTL, RETRY) {
            return Ok(read);
        }
        // Far back again if the last read is too old to overlap.
        let back = match read.and_then(|r| r.covered) {
            Some((_, to)) if now - to < Duration::days(AGAIN_DAYS - 1) => AGAIN_DAYS,
            _ => SHOWN_DAYS,
        };
        let first = today - Duration::days(back);
        let result = self.read(wanted, &key, first, today).await;
        // Waiting for the source can take longer than the retry spacing.
        let read_at = Utc::now();
        if !self.access.allows(&key) {
            return Ok(None);
        }
        match result {
            Some(values) => {
                let answer = Answer {
                    covers: Some((midnight(first), now)),
                    ..Answer::new(job, vec![(key, values)])
                };
                self.store.save(answer, read_at).await;
            }
            None => self.store.save_failure(job, read_at).await,
        }
        self.store.fetched(job).await
    }

    /// Prices in euro, read again first if they are due.
    async fn euro(&self, zone: &CatalogZone) -> Result<SeriesView, sqlx::Error> {
        let mut view = SeriesView::empty();
        let allowed = |(provider, rights)| collect::allowed(provider, rights);
        let area = Area::Zone(zone.id.clone());
        let key = Key {
            measure: Measure::DayAheadPrice,
            area: area.clone(),
            variant: String::new(),
            source: "rebase-entsoe",
            unit: PRICE_UNIT,
        };
        let permitted = |source| {
            self.access.allows(&Key {
                source,
                ..key.clone()
            })
        };
        let read = if zone.entsoe_only && permitted("entsoe") {
            // Only the collection can read direct-only zones.
            let job = series::job(&zone.entity, PRICE);
            self.store.fetched(&job).await?
        } else if !zone.entsoe_only && permitted("rebase-entsoe") {
            let job = format!("trend/day-ahead-price/{}", zone.id);
            self.refresh(&job, Wanted::Price(&zone.entity), key.clone())
                .await?
        } else {
            // One provider's expiry must not hide another provider's retained data.
            None
        };
        let (first, today, from, to) = shown();
        let mut found = self
            .store
            .read(Measure::DayAheadPrice, &area, from, to)
            .await?;
        found.retain(|s| {
            let known = choice::PRICES.into_iter().find(|p| *p == s.source);
            known.is_some_and(|p| permitted(p) && allowed((p, "day-ahead-price")).is_some())
        });
        let fresh_source = if zone.entsoe_only {
            "entsoe"
        } else {
            "rebase-entsoe"
        };
        view.status = if permitted(fresh_source) {
            Fetched::status(read)
        } else {
            Status::Unavailable
        };
        let (values, used) = choice::stored_price(found);
        view.days = daily(&values, first, today);
        if !view.days.is_empty() {
            // There are those that the collection has read for the map.
            if view.status == Status::Unavailable {
                view.status = Status::Stale;
            }
            view.sources = used.into_iter().filter_map(allowed).collect();
        }
        Ok(view)
    }

    /// The price of a zone with another currency, from what is stored.
    async fn converted(&self, own: Foreign) -> Result<SeriesView, sqlx::Error> {
        let mut view = SeriesView::empty();
        let (name, source) = own.price;
        let allowed = |provider, rights| allowed_in(PRIVATE_LIVE_EUROPE_SCOPE, provider, rights);
        let (Some(credit), Some(rate_credit)) = (
            allowed(source, "day-ahead-price"),
            allowed(own.currency.source, "exchange-rate"),
        ) else {
            return Ok(view);
        };
        let read = self.store.fetched(&series::job(own.zone, name)).await?;
        let (first, today, from, to) = shown();
        let area = Area::Zone(own.zone.to_owned());
        let prices = self
            .store
            .read(Measure::DayAheadPrice, &area, from, to)
            .await?;
        let area = Area::Currency(own.currency.code.to_owned());
        let before = from - Duration::days(rates::RATE_DAYS);
        let measure = Measure::ExchangeRate;
        let rates = self.store.read(measure, &area, before, to).await?;
        let prices = prices.iter().find(|s| s.source == source);
        let rates = rates.iter().find(|s| s.source == own.currency.source);
        if let (Some(prices), Some(rates)) = (prices, rates) {
            let euro = in_euro(&prices.values, &rates.values, own.time);
            view.days = daily(&euro.collect::<Vec<_>>(), first, today);
        }
        if !view.days.is_empty() {
            view.status = Fetched::status(read);
            view.sources = vec![credit];
            view.rate_source = Some(rate_credit);
        }
        Ok(view)
    }

    async fn price(&self, id: &str) -> Result<SeriesView, sqlx::Error> {
        if let Some(own) = national::foreign(id) {
            return self.converted(own).await;
        }
        match CATALOG.zones.iter().find(|z| z.id == id && z.price) {
            Some(zone) => self.euro(zone).await,
            None => Ok(SeriesView::empty()),
        }
    }

    /// Consumption from the sources that the zone panel uses, in the same order.
    async fn load(&self, id: &str, entity: &str) -> Result<SeriesView, sqlx::Error> {
        let mut view = SeriesView::empty();
        if grid_entity(id).is_none() {
            return Ok(view);
        }
        let (first, today, from, to) = shown();
        let mut reads = Vec::new();
        for origin in loads(id) {
            let rights = |origin: &Origin| {
                allowed_in(PRIVATE_LIVE_POWER_SCOPE, origin.source, origin.rights)
            };
            let Some(credit) = rights(origin) else {
                continue;
            };
            let area = origin.area(id);
            let key = Key {
                measure: Measure::Load,
                area: area.clone(),
                variant: String::new(),
                source: origin.source,
                unit: "MW",
            };
            let job = origin.job(id).replace("production/", "trend/");
            let read = self.refresh(&job, Wanted::Load(origin, entity), key);
            let read = read.await?;
            reads.push(Fetched::status(read));
            if read.and_then(|r| r.succeeded).is_none() {
                continue;
            }
            let found = self.store.read(Measure::Load, &area, from, to).await?;
            let own = found.iter().find(|s| s.source == origin.source);
            let mut days = own.map_or(Vec::new(), |s| daily(whole_hours(&s.values), first, today));
            for day in &mut days {
                day.missing = origin.without("load");
            }
            let before = view.days.clone();
            view.days = filled(before.clone(), days);
            if view.days != before {
                view.sources.push(credit);
            }
        }
        view.status = if reads.iter().all(|&s| s == Status::Unavailable) {
            Status::Unavailable
        } else if reads.iter().any(|&s| s != Status::Ok) {
            Status::Stale
        } else {
            Status::Ok
        };
        view.note = (id == "GB").then_some(
            "Demand on the transmission grid. What small plants on the local grids deliver \
             is not in it.",
        );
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
        let zone = zone_id(&entity).unwrap_or(&entity);
        let (price, load) = tokio::try_join!(self.price(zone), self.load(zone, &entity))?;
        Ok(Body {
            mode: "private-live-trend",
            zone: id,
            price,
            load,
        })
    }
}

/// Daily figures, and where they are from.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = TrendSeries))]
struct SeriesView {
    /// How the reads are doing. `unavailable` also when no source has the
    /// measure for the zone.
    status: Status,
    /// Today and at most 400 days before it, oldest first; a day without any
    /// value is left out.
    days: Vec<Day>,
    /// Who is to be credited for the days. Empty when there are none.
    sources: Vec<Credit>,
    /// What to know of the figures, for people. Null when there is nothing.
    #[cfg_attr(test, schema(required = true))]
    note: Option<&'static str>,
    /// Who is to be credited for the exchange rates. Null for consumption, for
    /// prices that were set in EUR, and when there are no days.
    #[cfg_attr(test, schema(required = true))]
    rate_source: Option<Credit>,
}
impl SeriesView {
    fn empty() -> Self {
        Self {
            status: Status::Unavailable,
            days: Vec::new(),
            sources: Vec::new(),
            note: None,
            rate_source: None,
        }
    }
}
/// A zone's daily prices and consumption for a year and a month.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = Trend))]
pub(super) struct Body {
    #[cfg_attr(test, schema(schema_with = super::api::private_live_trend))]
    mode: &'static str,
    /// The zone as named in the request.
    zone: String,
    /// Day-ahead price in EUR/MWh.
    price: SeriesView,
    /// Consumption as average power in MW.
    load: SeriesView,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(utoipa::IntoParams))]
#[cfg_attr(test, into_params(parameter_in = Query))]
struct Selection {
    /// Zone name as in `/api/v1/zones`.
    zone: String,
}

/// Get a year of prices and consumption per day
///
/// The first answer for a zone can take a minute or two, as the year is read
/// from the sources. After that the latest days are read again on a new day and
/// at most every six hours, or five minutes after a failure. Prices that were
/// not set in EUR, and those only ENTSO-E itself has, are what the server has
/// collected so far, which can be less than a year.
#[cfg_attr(test, utoipa::path(
    get,
    path = "/api/v1/live/trend",
    operation_id = "getTrend",
    params(Selection),
    responses(
        (status = 200, description = "Successful response", body = Body, content_type = "application/json", headers(("Cache-Control" = String, description = "no-store"))),
        crate::error::responses::Denied,
        crate::error::responses::Invalid,
        crate::error::responses::UnknownZone,
        crate::error::responses::Internal,
        crate::error::responses::Database,
    )
))]
async fn trend(
    _: Local,
    State(service): State<Arc<Trend>>,
    Query(selection): Query<Selection>,
) -> Result<Response, ApiError> {
    let id = selection.zone;
    // Iceland has a price, but nothing in the Grid API.
    let own = || national::foreign(&id).map(|own| own.zone.to_owned());
    let Some(entity) = grid_entity(&id).or_else(own) else {
        return Err(ApiError::ZONE);
    };
    // A task of its own: a disconnecting client must not cancel the read.
    let read = tokio::spawn(async move { service.trend(id, entity).await });
    Ok(uncached(read.await??))
}

pub(super) fn router(service: Trend) -> Router {
    Router::new()
        .route("/api/v1/live/trend", get(trend))
        .with_state(Arc::new(service))
}

#[cfg(test)]
pub(super) fn openapi() -> utoipa::openapi::OpenApi {
    #[derive(utoipa::OpenApi)]
    #[openapi(paths(trend))]
    struct Api;
    <Api as utoipa::OpenApi>::openapi()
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
            let days = daily(&quarters(day, whole, -5.0), day, day);
            assert_eq!(
                (days.len(), days[0].partial, days[0].mean),
                (1, false, -5.0)
            );
            assert!(daily(&quarters(day, whole - 1, 0.0), day, day)[0].partial);
        }
        let mut points = quarters(date(1, 15), 2, -10.0);
        let later = midnight(date(1, 15)) + Duration::hours(1);
        points.push(Value::new(later, later + Duration::hours(1), 0.0));
        let day = daily(&points, date(1, 15), date(1, 15))[0];
        // Half an hour at -10 and an hour at 0.
        assert_eq!((day.mean, day.min, day.max), (-3.33, -10.0, 0.0));
    }

    #[tokio::test]
    async fn adjacent_trend_windows_preserve_native_resolution_and_boundary_nulls() {
        let first = date(5, 1);
        let boundary = midnight(first) + Duration::days(CHUNK_DAYS);
        let fetch: Fetch = Arc::new(move |url| {
            let from: DateTime<Utc> = url
                .query_pairs()
                .find(|(k, _)| k == "start")
                .unwrap()
                .1
                .parse()
                .unwrap();
            let first = from < boundary;
            let (resolution, rows) = if first {
                ("PT1H", vec![(-60, Some(5.0))])
            } else {
                (
                    "PT15M",
                    vec![(0, Some(100.0)), (15, None), (30, Some(0.0)), (45, None)],
                )
            };
            let body = serde_json::json!({"entity":"SE-SE3","name":PRICE,"provider":"entsoe",
                "unit":PRICE_UNIT,"resolution":resolution,"points":rows.into_iter().map(|(m,value)| serde_json::json!({
                    "valid_time":iso(boundary + Duration::minutes(m)), "value":value,
                })).collect::<Vec<_>>()});
            Box::pin(async move { Some(serde_json::to_vec(&body).unwrap()) })
        });
        let service = Trend::new(fetch, Store::in_memory().await.unwrap());
        let points = service
            .read(
                Wanted::Price("SE-SE3"),
                &Key {
                    measure: Measure::DayAheadPrice,
                    area: Area::Zone("SE3".into()),
                    variant: String::new(),
                    source: "rebase-entsoe",
                    unit: PRICE_UNIT,
                },
                first,
                first + Duration::days(CHUNK_DAYS),
            )
            .await
            .unwrap();
        assert_eq!(
            points
                .iter()
                .map(|v| (v.end - v.start).num_minutes())
                .collect::<Vec<_>>(),
            [60, 15, 15]
        );
        assert_eq!(points[2].start, boundary + Duration::minutes(30));
        assert_eq!(points[2].value, 0.);
        let shown = daily(&points, local_date(boundary), local_date(boundary));
        assert!(shown[0].partial);
        assert_eq!(shown[0].seconds, 1800);
    }

    fn fake(calls: Arc<AtomicUsize>, down: Arc<AtomicBool>) -> Fetch {
        Arc::new(move |url: reqwest::Url| {
            calls.fetch_add(1, Ordering::SeqCst);
            let path: Vec<&str> = url.path().split('/').collect();
            let (entity, name) = (path[4].to_owned(), path[6].to_owned());
            let unit = if name == PRICE { "EUR/MWh" } else { "MW" };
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
            let body = service.trend("IS".into(), "IS".into()).await;
            body.unwrap().price
        };
        assert_eq!(read().await.status, Status::Unavailable);
        let now = Utc::now();
        let noon = |back| midnight(local_date(now) - Duration::days(back)) + Duration::hours(12);
        let own = national::foreign("IS").unwrap();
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
            let job = series::job("IS", own.price.0);
            store
                .save(Answer::new(&job, vec![(key, values)]), now)
                .await;
        };
        let (zone, currency) = (Area::Zone("IS".into()), Area::Currency("ISK".into()));
        let measure = Measure::ExchangeRate;
        save(
            Measure::DayAheadPrice,
            zone,
            "elma",
            "ISK/MWh",
            [100.0, 100.0],
            1,
        )
        .await;
        // A price without a rate is not shown.
        assert!(read().await.days.is_empty());
        save(measure, currency, "ecb", "EUR/ISK", [0.5, 0.25], 24).await;
        let price = read().await;
        assert_eq!(price.status, Status::Ok);
        let means: Vec<f64> = price.days.iter().map(|d| d.mean).collect();
        assert_eq!(means, [50.0, 25.0]);
        assert!(price.rate_source.is_some());
    }

    /// Hours with one value for each provider: the last 14 days from ENTSO-E, and
    /// the last days from the others, up to noon today.
    fn several(down: &'static [&'static str]) -> Fetch {
        Arc::new(move |url: reqwest::Url| {
            let path: Vec<&str> = url.path().split('/').collect();
            let (entity, name) = (path[4].to_owned(), path[6].to_owned());
            let asked = |key| url.query_pairs().find(|(k, _)| k == key).unwrap().1;
            let provider = asked("provider").into_owned();
            let (days, until, unit, value) = match (&*provider, &*entity) {
                ("ned", _) => (2, 12, "kWh", 9_000_000.0),
                ("smartgriddashboard", "IE") => (2, 12, "MW", 4000.0),
                ("smartgriddashboard", _) => (2, 12, "MW", 700.0),
                _ => (14, 20, "MW", 3000.0),
            };
            let day = midnight(local_date(Utc::now()));
            let (from, to) = (asked("start").into_owned(), asked("end").into_owned());
            // The clocks may have changed since.
            let first = midnight(local_date(Utc::now()) - Duration::days(days));
            let rows: Vec<_> = (0..(day - first).num_hours() + until)
                .map(|hour| iso(first + Duration::hours(hour)))
                .filter(|at| (&from..&to).contains(&at))
                .map(|at| serde_json::json!({"valid_time": at, "value": value}))
                .collect();
            let body = serde_json::json!({"entity":entity,"name":name,"provider":provider,
                "unit":unit,"resolution":"PT1H","points":rows});
            let up = !down.contains(&&*provider);
            Box::pin(async move { up.then(|| serde_json::to_vec(&body).unwrap()) })
        })
    }

    #[tokio::test]
    async fn consumption_is_from_the_zones_own_source_and_before_it_from_the_next() {
        for (zone, own, missing) in [
            ("NL", 9000.0, "what most small plants supply"),
            ("IE_SEM", 4700.0, "Northern Ireland"),
        ] {
            let store = Store::in_memory().await.unwrap();
            let service = Trend::new(several(&[]), store);
            let entity = grid_entity(zone).unwrap();
            let load = service.trend(zone.into(), entity).await.unwrap().load;
            assert_eq!((load.status, load.days.len()), (Status::Ok, 15), "{zone}");
            let brief = |d: &Day| (d.mean, d.missing);
            assert_eq!(brief(&load.days[11]), (3000.0, Some(missing)));
            // Today too, although the next source has more of it.
            for day in &load.days[12..] {
                assert_eq!(brief(day), (own, None));
            }
            assert!(load.days[14].partial);
            assert_eq!(load.sources.len(), 2);
        }
    }

    #[tokio::test]
    async fn without_the_zones_own_source_the_next_has_all_days() {
        let store = Store::in_memory().await.unwrap();
        let service = Trend::new(several(&["ned"]), store);
        let load = service.trend("NL".into(), "NL".into()).await.unwrap().load;
        assert_eq!((load.status, load.days.len()), (Status::Stale, 15));
        assert!(load.days.iter().all(|d| d.missing.is_some()));
        assert_eq!(load.sources.len(), 1);
    }

    #[test]
    fn a_day_with_little_of_the_best_source_is_from_the_next() {
        let day = date(1, 15);
        let of = |count, value| daily(&quarters(day, count, value), day, day);
        let mean = |best, next| filled(of(best, 1.0), of(next, 2.0))[0].mean;
        assert_eq!((mean(48, 96), mean(47, 96), mean(4, 0)), (1.0, 2.0, 1.0));
    }

    #[tokio::test]
    async fn british_consumption_is_read_in_parts_and_described() {
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let asked = calls.clone();
        let fetch: Fetch = Arc::new(move |url| {
            if url.path().ends_with("demand/outturn") {
                let days: Vec<NaiveDate> =
                    url.query_pairs().map(|(_, v)| v.parse().unwrap()).collect();
                asked.lock().unwrap().push((days[1] - days[0]).num_days());
            }
            let at = iso(midnight(local_date(Utc::now())));
            let body = serde_json::json!({"data": [{"publishTime": at, "startTime": at, "initialDemandOutturn": 100}]});
            Box::pin(async move { serde_json::to_vec(&body).ok() })
        });
        let service = Trend::new(fetch, Store::in_memory().await.unwrap());
        let load = service.trend("GB".into(), "GB".into()).await.unwrap().load;
        assert_eq!(load.status, Status::Ok);
        assert!(load.note.is_some());
        let calls = calls.lock().unwrap();
        // At most 28 days, both ends counted.
        assert!(calls.len() == 16 && calls.iter().all(|days| (0..28).contains(days)));
    }

    #[tokio::test]
    async fn euro_trend_retains_other_sources_when_rebase_grant_expires_in_flight() {
        use std::sync::atomic::AtomicI64;
        let clock = Arc::new(AtomicI64::new(10));
        let after = clock.clone();
        let store = Store::in_memory().await.unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let original = fake(calls.clone(), Arc::new(AtomicBool::new(false)));
        let fetch: Fetch = Arc::new(move |url| {
            let result = original(url);
            let after = after.clone();
            Box::pin(async move {
                let body = result.await;
                after.store(20, Ordering::SeqCst);
                body
            })
        });
        let now = Utc::now();
        let first = midnight(local_date(now) - Duration::days(3));
        let area = Area::Zone("SE3".into());
        for (source, value) in [
            ("entsoe", 25.),
            ("rebase-entsoe", 99.),
            ("elprisetjustnu", 35.),
        ] {
            let key = Key {
                measure: Measure::DayAheadPrice,
                area: area.clone(),
                variant: String::new(),
                source,
                unit: PRICE_UNIT,
            };
            let at = if source == "elprisetjustnu" {
                first + Duration::days(1)
            } else {
                first
            };
            store
                .save(
                    Answer::new(
                        source,
                        vec![(key, vec![Value::new(at, at + Duration::hours(1), value)])],
                    ),
                    now,
                )
                .await;
        }
        let mut trend = Trend::new(fetch, store.clone());
        trend.access = super::super::net::test_price_access(
            &[
                ("rebase-entsoe", 20),
                ("entsoe", 40),
                ("elprisetjustnu", 60),
            ],
            clock.clone(),
        );
        let zone = CATALOG.zones.iter().find(|z| z.id == "SE3").unwrap();
        let result = trend.euro(zone).await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            result.days.iter().map(|d| d.mean).collect::<Vec<_>>(),
            [25., 35.]
        );
        assert_eq!(result.status, Status::Stale);
        assert!(
            store
                .fetched("trend/day-ahead-price/SE3")
                .await
                .unwrap()
                .is_none()
        );
        let rows = store
            .read(
                Measure::DayAheadPrice,
                &area,
                first,
                now + Duration::days(1),
            )
            .await
            .unwrap();
        let old = rows.iter().find(|s| s.source == "rebase-entsoe").unwrap();
        assert_eq!(old.values.len(), 1);
        assert_eq!(old.values[0].value, 99.);
        // At later source-specific expiry, no new call and only the
        // independently authorized Swedish alternative remains.
        clock.store(40, Ordering::SeqCst);
        let again = trend.euro(zone).await.unwrap();
        assert_eq!(again.days.iter().map(|d| d.mean).collect::<Vec<_>>(), [35.]);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn what_entsoe_lacks_of_a_swedish_price_is_filled_in_as_on_the_map() {
        let store = Store::in_memory().await.unwrap();
        let day = |back| midnight(local_date(Utc::now()) - Duration::days(back));
        for (source, back, value) in [
            ("elprisetjustnu", 3, 7.0),
            ("elprisetjustnu", 2, 7.0),
            ("entsoe", 2, 5.0),
        ] {
            let key = Key {
                measure: Measure::DayAheadPrice,
                area: Area::Zone("SE3".into()),
                variant: String::new(),
                source,
                unit: PRICE_UNIT,
            };
            let value = Value::new(day(back), day(back) + Duration::hours(1), value);
            let job = format!("{source}{back}");
            let answer = Answer::new(&job, vec![(key, vec![value])]);
            store.save(answer, Utc::now()).await;
        }
        let price = async |down: bool, store: &Store| {
            let down = Arc::new(AtomicBool::new(down));
            let service = Trend::new(fake(Arc::default(), down), store.clone());
            let body = service.trend("SE3".into(), "SE-SE3".into()).await;
            body.unwrap().price
        };
        // They are there when the year could not be read, too.
        let short = price(true, &store).await;
        assert_eq!((short.status, short.days.len()), (Status::Stale, 2));
        store.age(Duration::hours(7)).await;
        let price = price(false, &store).await;
        let means: Vec<f64> = price.days.iter().map(|d| d.mean).collect();
        assert_eq!(means[..2], [7.0, 5.0]);
        assert_eq!((means.len(), price.sources.len()), (3, 3));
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
        assert!(body.price.days.is_empty() && body.price.sources.is_empty());
    }
}
