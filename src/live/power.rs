//! Electricity production per type and grid frequency, read from the Rebase
//! Grid API when somebody asks and then reused. Production is read per map
//! zone: what the zone publishes first, then all of it in one call.
use super::europe::grid_entity;
use super::gb;
use super::service::{
    Fetch, Post, allowed_in, cache_path, iso, loopback_host, open_cache, storage, url,
};
use crate::rights::Credit;
use crate::rights::private_live::{PRIVATE_LIVE_POWER_SCOPE, can_cache_live};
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

const GRID: &str = "https://grid.rebase.energy/api/v1";
/// Row name in the series cache; no Grid series is called this.
const STORED: &str = "control-room.production";
const GENERATION: &str = "production.realised_output.actual_generation_per_type.";
const REALISED_LOAD: &str = "consumption.realised_load.";
/// What the zone uses: its load, which leaves out what storage takes in, and
/// that part. Name in the Grid API, name served here.
const CONSUMPTION: [(&str, &str); 3] = [
    ("total_load", "load"),
    ("pumped_storage_pumping_load", "hydro_pumped_storage"),
    (
        "actual_consumption_per_type.energy_storage",
        "energy_storage",
    ),
];
const SETTLED: &str = "production.settlement.settlement_net_production.";
const FREQUENCY: &str = "frequency.measurement.synchronous_area_frequency";
/// Minimum spacing between reads, per zone and for frequency.
const PRODUCTION_TTL: i64 = 900;
const FREQUENCY_TTL: i64 = 60;
/// After a failure the next request may try again this soon.
const RETRY: i64 = 60;
const GENERATION_HOURS: i64 = 30;
const SETTLED_DAYS: i64 = 10;
/// Samples older than this are not shown.
const FREQUENCY_MINUTES: i64 = 45;
/// Sources publish down to every second; one sample per step is enough.
const SAMPLE_SECONDS: i64 = 10;
const PAGES: usize = 5;

/// Synchronous area, Grid provider, rights provider.
const AREAS: [(&str, &str, &str); 4] = [
    ("NSA", "svk", "rebase-svk"),
    ("CESA", "mavir", "rebase-mavir"),
    ("GBSA", "bmrs", "rebase-bmrs"),
    ("ISA", "smartgriddashboard", "rebase-eirgrid"),
];

fn allowed(provider: &str, series: &str) -> Option<Credit> {
    allowed_in(PRIVATE_LIVE_POWER_SCOPE, provider, series)
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Value {
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    value: f64,
}
#[derive(Clone, Serialize, Deserialize)]
struct TypeSeries {
    #[serde(rename = "type")]
    kind: String,
    /// Average power in MW.
    points: Vec<Value>,
}
/// Energy of one complete market day.
#[derive(Clone, Serialize, Deserialize)]
struct Day {
    date: NaiveDate,
    #[serde(rename = "type")]
    kind: String,
    gwh: f64,
}

/// Last good values of one source. A failed read keeps them, marked stale.
#[derive(Clone, Serialize, Deserialize)]
struct Slot<T> {
    data: Option<T>,
    fetched_at: Option<DateTime<Utc>>,
    #[serde(default)]
    attempted_at: Option<DateTime<Utc>>,
    failed: bool,
}
impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self {
            data: None,
            fetched_at: None,
            attempted_at: None,
            failed: false,
        }
    }
}
impl<T> Slot<T> {
    fn due(&self, ttl: i64, now: DateTime<Utc>) -> bool {
        let ttl = Duration::seconds(if self.failed { RETRY } else { ttl });
        self.attempted_at
            .is_none_or(|at| now < at || now - at >= ttl)
    }
    fn put(&mut self, result: Option<T>, now: DateTime<Utc>) {
        self.attempted_at = Some(now);
        self.failed = result.is_none();
        if let Some(data) = result {
            self.data = Some(data);
            self.fetched_at = Some(now);
        }
    }
    fn status(&self) -> &'static str {
        match (&self.data, self.failed) {
            (Some(_), false) => "ok",
            (Some(_), true) => "stale",
            (None, _) => "unavailable",
        }
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
struct Zone {
    generation: Slot<Vec<TypeSeries>>,
    /// Absent from rows stored before it was read.
    #[serde(default)]
    consumption: Slot<Vec<TypeSeries>>,
    settled: Slot<Vec<Day>>,
}

#[derive(Deserialize)]
struct Series {
    entity: String,
    name: String,
    provider: String,
    unit: Option<String>,
    resolution: Option<String>,
    #[serde(default)]
    points: Vec<Row>,
    /// Set instead of values when the API could not read this one series.
    error: Option<serde_json::Value>,
}
#[derive(Deserialize)]
struct Row {
    valid_time: DateTime<Utc>,
    value: Option<f64>,
}

/// A series' values with their intervals. `None` if it is not what was asked for.
fn values(series: &Series, unit: &str) -> Option<Vec<Value>> {
    let step = match series.resolution.as_deref()? {
        "PT1S" => Duration::seconds(1),
        "PT5S" => Duration::seconds(5),
        "PT10S" => Duration::seconds(10),
        "PT15S" => Duration::seconds(15),
        "PT1M" => Duration::minutes(1),
        "PT15M" => Duration::minutes(15),
        "PT30M" => Duration::minutes(30),
        "PT60M" | "PT1H" => Duration::hours(1),
        _ => return None,
    };
    if series.unit.as_deref()? != unit {
        return None;
    }
    let mut values = BTreeMap::new();
    for row in &series.points {
        if let Some(value) = row.value {
            if !value.is_finite() {
                return None;
            }
            let point = Value {
                start: row.valid_time,
                end: row.valid_time + step,
                value,
            };
            if values.insert(row.valid_time, point).is_some() {
                return None;
            }
        }
    }
    Some(values.into_values().collect())
}

fn midnight(date: NaiveDate) -> DateTime<Utc> {
    Stockholm
        .from_local_datetime(&date.and_time(NaiveTime::MIN))
        .earliest()
        .expect("Stockholm midnight exists")
        .with_timezone(&Utc)
}

/// One many-series read: what answered, and the types that could not be read.
struct Read {
    series: Vec<TypeSeries>,
    failed: Vec<String>,
}

/// Stores a read. A type that failed keeps its earlier values, marked stale,
/// for as long as they fall within the hours that are read.
fn put_types(slot: &mut Slot<Vec<TypeSeries>>, read: Option<Read>, now: DateTime<Utc>) {
    let partial = read.as_ref().is_some_and(|r| !r.failed.is_empty());
    let result = read.map(|read| {
        let mut series = read.series;
        series.extend(
            slot.data
                .iter()
                .flatten()
                .filter(|s| read.failed.contains(&s.kind))
                .cloned()
                .map(|mut s| {
                    let oldest = now - Duration::hours(GENERATION_HOURS);
                    s.points.retain(|p| p.start >= oldest);
                    s
                })
                .filter(|s| !s.points.is_empty()),
        );
        series.sort_by(|a, b| a.kind.cmp(&b.kind));
        series
    });
    slot.put(result, now);
    slot.failed |= partial;
}

/// Sums to market days. A day with any interval missing is left out.
fn days(kind: &str, points: &[Value]) -> Vec<Day> {
    let mut sums: BTreeMap<NaiveDate, (Duration, f64)> = BTreeMap::new();
    for p in points {
        let date = p.start.with_timezone(&Stockholm).date_naive();
        let sum = sums.entry(date).or_insert((Duration::zero(), 0.0));
        let length = p.end - p.start;
        sum.0 += length;
        sum.1 += p.value * length.num_seconds() as f64 / 3600.0;
    }
    sums.into_iter()
        .filter(|&(date, (covered, _))| {
            covered == midnight(date + Duration::days(1)) - midnight(date)
        })
        .map(|(date, (_, mwh))| Day {
            date,
            kind: kind.to_owned(),
            gwh: mwh / 1000.0,
        })
        .collect()
}

pub(super) struct Power {
    fetch: Fetch,
    post: Post,
    /// One lock per zone, so a slow read holds up only its own zone.
    zones: Mutex<BTreeMap<String, Arc<Mutex<Zone>>>>,
    /// One lock per area, so a hanging source holds up only its own.
    frequency: [Mutex<Slot<Vec<Value>>>; AREAS.len()],
    database: Option<SqlitePool>,
}

impl Power {
    pub(super) fn new(fetch: Fetch, post: Post) -> Self {
        Self {
            fetch,
            post,
            zones: Mutex::default(),
            frequency: Default::default(),
            database: None,
        }
    }

    pub(super) async fn with_local_cache(self) -> Self {
        self.with_cache(&cache_path()).await
    }

    /// Restores production. Frequency is stale within minutes and is not kept.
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

    /// Generation, consumption and settlement series that the zone has.
    async fn listing(&self, entity: &str) -> Option<Vec<(String, String)>> {
        #[derive(Deserialize)]
        struct Listing {
            id: String,
            timeseries: Vec<Item>,
        }
        #[derive(Deserialize)]
        struct Item {
            name: String,
            provider: String,
        }
        let body = (self.fetch)(url(&format!("{GRID}/entities/{entity}/timeseries"), &[])).await?;
        let listing: Listing = serde_json::from_slice(&body).ok()?;
        (listing.id == entity).then(|| {
            listing
                .timeseries
                .into_iter()
                .filter(|i| {
                    (i.provider == "entsoe"
                        && (i.name.starts_with(GENERATION)
                            || i.name.strip_prefix(REALISED_LOAD).is_some_and(|name| {
                                CONSUMPTION.iter().any(|(grid, _)| *grid == name)
                            })))
                        || (i.provider == "esett" && i.name.starts_with(SETTLED))
                })
                .map(|i| (i.name, i.provider))
                .collect()
        })
    }

    /// Many series over one range in one request, following pages. Returns
    /// each series' type and values; only requested series are accepted.
    async fn many(
        &self,
        entity: &str,
        prefix: &str,
        provider: &str,
        names: &[(String, String)],
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Option<Read> {
        #[derive(Deserialize)]
        struct Page {
            series: Vec<Series>,
            next: Option<String>,
        }
        let wanted: Vec<&str> = names
            .iter()
            .filter(|(name, p)| p == provider && name.starts_with(prefix))
            .map(|(name, _)| name.as_str())
            .collect();
        if wanted.is_empty() {
            return Some(Read {
                series: Vec::new(),
                failed: Vec::new(),
            });
        }
        let mut query = serde_json::json!({
            "start": iso(from),
            "end": iso(to),
            "series": wanted
                .iter()
                .map(|name| serde_json::json!({"entity": entity, "name": name, "provider": provider}))
                .collect::<Vec<_>>(),
        });
        let mut found: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        let mut failed = Vec::new();
        for _ in 0..PAGES {
            let body = (self.post)(
                url(&format!("{GRID}/timeseries/values"), &[]),
                serde_json::to_vec(&query).ok()?,
            )
            .await?;
            let page: Page = serde_json::from_slice(&body).ok()?;
            for series in page.series {
                if series.entity != entity
                    || series.provider != provider
                    || !wanted.contains(&series.name.as_str())
                {
                    return None;
                }
                let kind = series.name.strip_prefix(prefix)?.to_owned();
                if series.error.is_some() {
                    failed.push(kind);
                    continue;
                }
                // A series without values here carries no unit to check.
                if series.points.is_empty() {
                    continue;
                }
                found
                    .entry(kind)
                    .or_default()
                    .extend(values(&series, "MW")?);
            }
            match page.next {
                Some(next) => query["cursor"] = next.into(),
                None => {
                    // Errors and no values at all is a failed read.
                    if found.is_empty() && !failed.is_empty() {
                        return None;
                    }
                    return Some(Read {
                        series: found
                            .into_iter()
                            .map(|(kind, points)| TypeSeries { kind, points })
                            .collect(),
                        failed,
                    });
                }
            }
        }
        None
    }

    async fn refresh(&self, entity: &str, zone: &mut Zone, now: DateTime<Utc>) {
        let generation = zone.generation.due(PRODUCTION_TTL, now);
        // GB's generation comes from Elexon, and eSett does not cover it.
        let british = entity == "GB";
        let settled = !british && zone.settled.due(PRODUCTION_TTL, now);
        let consumption = !british && zone.consumption.due(PRODUCTION_TTL, now);
        if !generation && !settled && !consumption {
            return;
        }
        if british && generation && allowed("elexon", "generation").is_some() {
            let from = now - Duration::hours(GENERATION_HOURS);
            let result = gb::generation(&self.fetch, from, now).await.map(|kinds| {
                let value = |(start, end, value)| Value { start, end, value };
                kinds
                    .into_iter()
                    .map(|(kind, points)| TypeSeries {
                        kind,
                        points: points.into_iter().map(value).collect(),
                    })
                    .collect()
            });
            zone.generation.put(result, now);
        }
        let names = if british {
            None
        } else {
            self.listing(entity).await
        };
        if generation && !british {
            let result = match &names {
                Some(names) if allowed("rebase-entsoe", "generation").is_some() => {
                    let from = now - Duration::hours(GENERATION_HOURS);
                    self.many(entity, GENERATION, "entsoe", names, from, now)
                        .await
                }
                _ => None,
            };
            put_types(&mut zone.generation, result, now);
        }
        if consumption {
            let result = match &names {
                Some(names) if allowed("rebase-entsoe", "total-load").is_some() => {
                    let from = now - Duration::hours(GENERATION_HOURS);
                    self.many(entity, REALISED_LOAD, "entsoe", names, from, now)
                        .await
                }
                _ => None,
            };
            let served = |kind: String| {
                let known = CONSUMPTION.iter().find(|(grid, _)| *grid == kind);
                known.map_or(kind, |(_, name)| (*name).to_owned())
            };
            let result = result.map(|read| Read {
                series: read
                    .series
                    .into_iter()
                    .map(|s| TypeSeries {
                        kind: served(s.kind),
                        ..s
                    })
                    .collect(),
                failed: read.failed.into_iter().map(served).collect(),
            });
            put_types(&mut zone.consumption, result, now);
        }
        if settled {
            let today = now.with_timezone(&Stockholm).date_naive();
            let first = today - Duration::days(SETTLED_DAYS);
            let result = match &names {
                Some(names) if allowed("rebase-esett", "settled-production").is_some() => {
                    let (from, to) = (midnight(first), midnight(today));
                    self.many(entity, SETTLED, "esett", names, from, to).await
                }
                _ => None,
            };
            let partial = result.as_ref().is_some_and(|r| !r.failed.is_empty());
            let result = result.map(|read| {
                let mut all: Vec<Day> = read
                    .series
                    .iter()
                    .flat_map(|s| days(&s.kind, &s.points))
                    .collect();
                all.extend(
                    zone.settled
                        .data
                        .iter()
                        .flatten()
                        .filter(|d| d.date >= first && read.failed.contains(&d.kind))
                        .cloned(),
                );
                all.sort_by(|a, b| (a.date, &a.kind).cmp(&(b.date, &b.kind)));
                all
            });
            zone.settled.put(result, now);
            zone.settled.failed |= partial;
        }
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

    async fn production(&self, id: String, entity: String) -> Production {
        let slot = self
            .zones
            .lock()
            .await
            .entry(entity.clone())
            .or_default()
            .clone();
        let mut zone = slot.lock().await;
        // All grants share one review period. After it, earlier values go too.
        let provider = if entity == "GB" {
            "elexon"
        } else {
            "rebase-entsoe"
        };
        if allowed(provider, "generation").is_none() {
            *zone = Zone::default();
        }
        let now = Utc::now();
        self.refresh(&entity, &mut zone, now).await;
        // Each dataset needs its own grant to be served.
        let generation = allowed(provider, "generation")
            .and_then(|_| zone.generation.data.clone())
            .unwrap_or_default();
        let consumption = allowed("rebase-entsoe", "total-load")
            .and_then(|_| zone.consumption.data.clone())
            .unwrap_or_default();
        let settled = allowed("rebase-esett", "settled-production")
            .and_then(|_| zone.settled.data.clone())
            .unwrap_or_default();
        let sources = [
            (!generation.is_empty(), provider, "generation"),
            (!consumption.is_empty(), "rebase-entsoe", "total-load"),
            (!settled.is_empty(), "rebase-esett", "settled-production"),
        ]
        .into_iter()
        .filter(|(used, ..)| *used)
        .filter_map(|(_, provider, series)| allowed(provider, series).map(SourceView::from))
        .collect();
        Production {
            mode: "private-live-production",
            generated_at: now,
            zone: id,
            generation_status: zone.generation.status(),
            generation_fetched_at: zone.generation.fetched_at,
            generation,
            consumption_status: zone.consumption.status(),
            consumption,
            settled_status: zone.settled.status(),
            settled,
            sources,
        }
    }

    async fn samples(&self, area: &str, provider: &str, now: DateTime<Utc>) -> Option<Vec<Value>> {
        let entity = format!("sync:{area}");
        let body = (self.fetch)(url(
            &format!("{GRID}/entities/{entity}/timeseries/{FREQUENCY}/values"),
            &[
                ("provider", provider),
                ("start", &iso(now - Duration::minutes(FREQUENCY_MINUTES))),
                ("end", &iso(now)),
            ],
        ))
        .await?;
        let series: Series = serde_json::from_slice(&body).ok()?;
        if series.entity != entity || series.name != FREQUENCY || series.provider != provider {
            return None;
        }
        let mut steps = BTreeMap::new();
        for value in values(&series, "Hz")? {
            steps.insert(value.start.timestamp().div_euclid(SAMPLE_SECONDS), value);
        }
        Some(steps.into_values().collect())
    }

    async fn area(&self, index: usize, now: DateTime<Utc>) -> (Area, Option<Credit>) {
        let (id, provider, rights) = AREAS[index];
        let mut slot = self.frequency[index].lock().await;
        let credit = allowed(rights, "frequency");
        if slot.due(FREQUENCY_TTL, now) {
            let result = match credit {
                Some(_) => self.samples(id, provider, now).await,
                None => None,
            };
            slot.put(result, now);
        }
        let samples: Vec<Sample> = slot
            .data
            .iter()
            .flatten()
            .filter(|v| credit.is_some() && now - v.start < Duration::minutes(FREQUENCY_MINUTES))
            .map(|v| Sample {
                at: v.start,
                hz: v.value,
            })
            .collect();
        let credit = credit.filter(|_| !samples.is_empty());
        let area = Area {
            id,
            status: if samples.is_empty() {
                "unavailable"
            } else {
                slot.status()
            },
            latest: samples.last().copied(),
            samples,
        };
        (area, credit)
    }

    async fn frequency(&self) -> Frequency {
        let now = Utc::now();
        let read =
            futures_util::future::join_all((0..AREAS.len()).map(|i| self.area(i, now))).await;
        let (areas, credits): (Vec<_>, Vec<_>) = read.into_iter().unzip();
        Frequency {
            mode: "private-live-frequency",
            generated_at: now,
            areas,
            sources: credits
                .into_iter()
                .flatten()
                .map(SourceView::from)
                .collect(),
        }
    }
}

#[derive(Serialize)]
struct SourceView {
    attribution: &'static str,
    terms: &'static str,
    source: &'static str,
}
impl From<Credit> for SourceView {
    fn from(credit: Credit) -> Self {
        Self {
            attribution: credit.attribution,
            terms: credit.terms,
            source: credit.source,
        }
    }
}
#[derive(Serialize)]
struct Production {
    mode: &'static str,
    generated_at: DateTime<Utc>,
    zone: String,
    generation_status: &'static str,
    generation_fetched_at: Option<DateTime<Utc>>,
    /// Actual generation per type; types may end at different times.
    generation: Vec<TypeSeries>,
    consumption_status: &'static str,
    /// `load`, and what storage took in per type, which `load` leaves out.
    consumption: Vec<TypeSeries>,
    settled_status: &'static str,
    /// Settled net production per type and complete day; trails by days.
    settled: Vec<Day>,
    sources: Vec<SourceView>,
}
#[derive(Clone, Copy, Serialize)]
struct Sample {
    at: DateTime<Utc>,
    hz: f64,
}
#[derive(Serialize)]
struct Area {
    /// Synchronous area code.
    id: &'static str,
    status: &'static str,
    latest: Option<Sample>,
    samples: Vec<Sample>,
}
#[derive(Serialize)]
struct Frequency {
    mode: &'static str,
    generated_at: DateTime<Utc>,
    areas: Vec<Area>,
    sources: Vec<SourceView>,
}

#[derive(Deserialize)]
struct Selection {
    zone: Option<String>,
}

fn reply<T: Serialize>(body: T) -> Response {
    ([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

async fn production(
    State(service): State<Arc<Power>>,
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
    match tokio::spawn(async move { service.production(id, entity).await }).await {
        Ok(body) => reply(body),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn frequency(State(service): State<Arc<Power>>, headers: HeaderMap) -> Response {
    if !loopback_host(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    match tokio::spawn(async move { service.frequency().await }).await {
        Ok(body) => reply(body),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

pub(super) fn router(service: Power) -> Router {
    Router::new()
        .route("/api/v1/live/production", get(production))
        .route("/api/v1/live/frequency", get(frequency))
        .with_state(Arc::new(service))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use serde_json::{Value as Json_, json};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    /// Invented values only.
    fn fake(calls: Arc<AtomicUsize>) -> (Fetch, Post) {
        let counted = calls.clone();
        let fetch: Fetch = Arc::new(move |url: reqwest::Url| {
            counted.fetch_add(1, Ordering::SeqCst);
            let path: Vec<&str> = url.path().split('/').collect();
            let entity = path[4].to_owned();
            let body = if path.len() == 6 {
                json!({"id":entity,"timeseries":[
                    {"name":format!("{GENERATION}nuclear"),"provider":"entsoe"},
                    {"name":format!("{GENERATION}solar"),"provider":"entsoe"},
                    {"name":format!("{REALISED_LOAD}total_load"),"provider":"entsoe"},
                    {"name":format!("{REALISED_LOAD}consumption_estimate"),"provider":"entsoe"},
                    {"name":format!("{SETTLED}hydro"),"provider":"esett"},
                    {"name":"price.other","provider":"entsoe"},
                ]})
            } else {
                let provider = url.query_pairs().find(|(k, _)| k == "provider").unwrap().1;
                // Two samples in one step and one in the next.
                let base = (Utc::now().timestamp() - 60).div_euclid(10) * 10;
                let points: Vec<Json_> = [(0, 49.9), (1, 50.0), (10, 50.1)]
                    .iter()
                    .map(|(s, hz)| {
                        let at = DateTime::from_timestamp(base + s, 0).unwrap();
                        json!({"valid_time":iso(at),"value":hz})
                    })
                    .collect();
                json!({"entity":entity,"name":FREQUENCY,"provider":provider,"unit":"Hz",
                    "resolution":"PT1S","points":points})
            };
            Box::pin(async move { Some(serde_json::to_vec(&body).unwrap()) })
        });
        let post: Post = Arc::new(move |_, request: Vec<u8>| {
            calls.fetch_add(1, Ordering::SeqCst);
            let request: Json_ = serde_json::from_slice(&request).unwrap();
            let start: DateTime<Utc> = serde_json::from_value(request["start"].clone()).unwrap();
            let end: DateTime<Utc> = serde_json::from_value(request["end"].clone()).unwrap();
            let series: Vec<Json_> = request["series"]
                .as_array()
                .unwrap()
                .iter()
                .map(|asked| {
                    let mut series = asked.clone();
                    let name = asked["name"].as_str().unwrap();
                    // Solar has nothing in the window.
                    let hours = if name.ends_with("solar") {
                        0
                    } else {
                        (end - start).num_hours()
                    };
                    series["unit"] = "MW".into();
                    series["resolution"] = "PT1H".into();
                    series["points"] = (0..hours)
                        .map(
                            |h| json!({"valid_time":iso(start + Duration::hours(h)),"value":100.0}),
                        )
                        .collect();
                    series
                })
                .collect();
            let body = json!({"series":series,"next":null});
            Box::pin(async move { Some(serde_json::to_vec(&body).unwrap()) })
        });
        (fetch, post)
    }

    fn app(calls: Arc<AtomicUsize>) -> Router {
        let (fetch, post) = fake(calls);
        router(Power::new(fetch, post))
    }

    async fn request(app: &Router, path: &str, host: &str) -> (StatusCode, Json_) {
        let request = Request::get(path)
            .header(header::HOST, host)
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 21)
            .await
            .unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    const SE3: &str = "/api/v1/live/production?zone=SE3";

    #[tokio::test]
    async fn production_is_read_once_per_zone_and_kept_apart_by_type() {
        let calls = Arc::new(AtomicUsize::new(0));
        let app = app(calls.clone());
        let (status, body) = request(&app, SE3, "localhost").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["generation_status"], "ok");
        // A type without values is left out, not shown as zero.
        assert_eq!(body["generation"].as_array().unwrap().len(), 1);
        assert_eq!(body["generation"][0]["type"], "nuclear");
        assert_eq!(body["generation"][0]["points"][0]["value"], 100.0);
        let consumption = body["consumption"].as_array().unwrap();
        assert_eq!(consumption.len(), 1);
        assert_eq!(consumption[0]["type"], "load");
        assert_eq!(body["consumption_status"], "ok");
        assert_eq!(body["settled"][0]["type"], "hydro");
        assert_eq!(
            body["settled"].as_array().unwrap().len(),
            SETTLED_DAYS as usize
        );
        assert_eq!(body["sources"].as_array().unwrap().len(), 3);
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        request(&app, SE3, "localhost").await;
        assert_eq!(calls.load(Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn stored_production_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("live.sqlite");
        let calls = Arc::new(AtomicUsize::new(0));
        let start = || async {
            let (fetch, post) = fake(calls.clone());
            router(Power::new(fetch, post).with_cache(&path).await)
        };
        let (_, before) = request(&start().await, SE3, "localhost").await;
        let (_, after) = request(&start().await, SE3, "localhost").await;
        assert_eq!(before["generation"], after["generation"]);
        assert_eq!(before["consumption"], after["consumption"]);
        assert_eq!(calls.load(Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn a_series_the_api_cannot_read_keeps_its_earlier_values() {
        let failing: Arc<std::sync::Mutex<&str>> = Arc::default();
        let (fetch, post) = fake(Arc::default());
        let switch = failing.clone();
        let post: Post = Arc::new(move |url, request| {
            let answer = post(url, request);
            let broken = *switch.lock().unwrap();
            Box::pin(async move {
                let mut body: Json_ = serde_json::from_slice(&answer.await?).ok()?;
                for series in body["series"].as_array_mut()? {
                    let name = series["name"].as_str()?;
                    if !broken.is_empty() && name.contains(broken) {
                        *series = json!({"entity":series["entity"],"name":name,
                            "provider":series["provider"],"error":{"code":"platform_unavailable"}});
                    }
                }
                serde_json::to_vec(&body).ok()
            })
        });
        let power = Power::new(fetch, post);
        let mut zone = Zone::default();
        let now = Utc::now();
        power.refresh("SE-SE3", &mut zone, now).await;
        assert_eq!(zone.generation.status(), "ok");
        // Every series of a dataset failing, and then one of them.
        for (step, broken) in [(1, "production."), (2, "nuclear"), (3, "total_load")] {
            *failing.lock().unwrap() = broken;
            let later = now + Duration::seconds(step * PRODUCTION_TTL);
            power.refresh("SE-SE3", &mut zone, later).await;
            let (failed, other) = match broken {
                "total_load" => (&zone.consumption, &zone.generation),
                _ => (&zone.generation, &zone.consumption),
            };
            assert_eq!(failed.status(), "stale", "{broken}");
            assert_eq!(other.status(), "ok", "{broken}");
            assert_eq!(zone.generation.data.as_ref().unwrap()[0].kind, "nuclear");
        }
        assert_eq!(zone.consumption.data.as_ref().unwrap()[0].kind, "load");
        assert_eq!(zone.settled.status(), "ok");
    }

    #[test]
    fn a_type_that_keeps_failing_is_dropped_when_its_values_are_old() {
        let now = Utc::now();
        let mut slot = Slot::default();
        let read = |kind: &str, at, failed: &[&str]| {
            Some(Read {
                series: vec![TypeSeries {
                    kind: kind.into(),
                    points: vec![Value {
                        start: at,
                        end: at + Duration::hours(1),
                        value: 1.0,
                    }],
                }],
                failed: failed.iter().map(|k| (*k).to_owned()).collect(),
            })
        };
        put_types(&mut slot, read("other", now, &[]), now);
        for (hours, kinds) in [(GENERATION_HOURS, 2), (GENERATION_HOURS + 1, 1)] {
            let later = now + Duration::hours(hours);
            put_types(&mut slot, read("nuclear", later, &["other"]), later);
            assert_eq!(slot.data.as_ref().unwrap().len(), kinds);
            assert_eq!(slot.status(), "stale");
        }
    }

    #[tokio::test]
    async fn frequency_is_thinned_per_area() {
        let calls = Arc::new(AtomicUsize::new(0));
        let app = app(calls.clone());
        let (_, body) = request(&app, "/api/v1/live/frequency", "127.0.0.1").await;
        assert_eq!(body["areas"][0]["id"], "NSA");
        assert_eq!(body["areas"][0]["samples"].as_array().unwrap().len(), 2);
        assert_eq!(body["areas"][0]["samples"][0]["hz"], 50.0);
        assert_eq!(body["areas"][0]["latest"]["hz"], 50.1);
        request(&app, "/api/v1/live/frequency", "127.0.0.1").await;
        assert_eq!(calls.load(Ordering::SeqCst), AREAS.len());
    }

    #[tokio::test]
    async fn refused_requests_contact_nothing() {
        let calls = Arc::new(AtomicUsize::new(0));
        let app = app(calls.clone());
        for (path, host, expected) in [
            (SE3, "attacker.example", StatusCode::FORBIDDEN),
            (
                "/api/v1/live/frequency",
                "attacker.example",
                StatusCode::FORBIDDEN,
            ),
            (
                "/api/v1/live/production",
                "localhost",
                StatusCode::BAD_REQUEST,
            ),
            (
                "/api/v1/live/production?zone=../x",
                "localhost",
                StatusCode::NOT_FOUND,
            ),
        ] {
            assert_eq!(request(&app, path, host).await.0, expected, "{path}");
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn swedish_zones_answer_to_map_and_market_names() {
        for zone in ["SE1", "SE_1"] {
            assert_eq!(grid_entity(zone).as_deref(), Some("SE-SE1"));
        }
        assert_eq!(grid_entity("SE3").as_deref(), Some("SE-SE3"));
    }

    #[test]
    fn an_incomplete_day_is_left_out() {
        let start = midnight(NaiveDate::from_ymd_opt(2026, 3, 29).unwrap());
        let hour = |h| Value {
            start: start + Duration::hours(h),
            end: start + Duration::hours(h + 1),
            value: 1000.0,
        };
        // The day the clocks go forward has 23 hours.
        let points: Vec<Value> = (0..23).map(hour).collect();
        assert_eq!(days("hydro", &points)[0].gwh, 23.0);
        assert!(days("hydro", &points[1..]).is_empty());
    }
}
