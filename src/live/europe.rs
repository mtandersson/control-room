//! Europe-wide day-ahead prices, physical flows and transfer capacity from the
//! Rebase Grid API. One HTTP request per series, paced to the API's limit, so
//! the cache fills progressively. Each series is kept in the private SQLite
//! cache, and collection stops when nobody has asked for the view for a while.
use super::service::{Fetch, allowed_in, cache_path, iso, loopback_host, open_cache, storage, url};
use crate::demo::ZONES as PLACES;
use crate::rights::PRIVATE_LIVE_EUROPE_SCOPE;
use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use std::{collections::BTreeMap, path::Path, sync::Arc};
use tokio::{sync::Mutex, time::Instant};

/// Request spacing: the keyed tier allows 240 a minute, the open tier 20 per
/// address, of which the SE1–SE4 view takes eight at once every five minutes.
const KEYED_SPACING: std::time::Duration = std::time::Duration::from_millis(300);
const OPEN_SPACING: std::time::Duration = std::time::Duration::from_millis(5500);
/// Collection continues this long after the latest request for the view.
const IDLE: std::time::Duration = std::time::Duration::from_secs(600);
/// Older flows and capacity are no longer shown as the latest ones.
const SHOWN_HOURS: i64 = 12;
const RETRY: std::time::Duration = std::time::Duration::from_secs(300);
const PRICE: &str = "price.day_ahead.day_ahead_auction_price";
const FLOW: &str = "exchange.physical_flow.physical_flow";

#[derive(Deserialize)]
struct Catalog {
    zones: Vec<CatalogZone>,
    borders: Vec<CatalogBorder>,
}
#[derive(Deserialize)]
struct CatalogZone {
    /// Map geometry id.
    id: String,
    /// Rebase Grid entity id.
    entity: String,
    price: bool,
}
/// Positive flow and `forward` capacity are `a` → `b`.
#[derive(Deserialize)]
struct CatalogBorder {
    a: String,
    b: String,
    entity: String,
    capacity: Option<CatalogCapacity>,
}
#[derive(Deserialize)]
struct CatalogCapacity {
    /// May differ from the flow entity: JAO publishes Germany as `DE`.
    entity: String,
    kind: Kind,
}
/// Which capacity measure a border has. They are not comparable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    /// JAO flow-based maximum bilateral exchange, Nordic region.
    Nordic,
    /// The same for the Core region.
    Core,
    /// ENTSO-E day-ahead net transfer capacity.
    Ntc,
}

/// Rebase Grid entity of a map zone. Swedish zones are also known by their
/// market names, which differ from the map's ids for SE1 and SE2.
pub(super) fn grid_entity(zone: &str) -> Option<String> {
    catalog()
        .zones
        .into_iter()
        .find(|z| z.id == zone || z.entity.strip_prefix("SE-") == Some(zone))
        .map(|z| z.entity)
}

fn catalog() -> Catalog {
    serde_json::from_str(include_str!("europe_catalog.json")).expect("static catalog")
}

/// Order is collection priority.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Price,
    Flow,
    Capacity,
}
impl Group {
    fn rights(self) -> &'static str {
        match self {
            Group::Price => "day-ahead-price",
            Group::Flow => "physical-flow",
            Group::Capacity => "transfer-capacity",
        }
    }
    fn refresh(self) -> std::time::Duration {
        std::time::Duration::from_secs(match self {
            Group::Price => 3600,
            Group::Flow => 1800,
            Group::Capacity => 6 * 3600,
        })
    }
    /// Hours before and after now.
    fn window(self) -> (i64, i64) {
        match self {
            Group::Price => (24, 48),
            Group::Flow => (36, 0),
            Group::Capacity => (36, 24),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct SeriesId {
    entity: String,
    name: String,
}
struct Spec {
    id: SeriesId,
    group: Group,
    provider: &'static str,
    unit: &'static str,
}

fn specs(catalog: &Catalog) -> Vec<Spec> {
    let spec = |group, entity: &str, name: String, provider, unit| Spec {
        id: SeriesId {
            entity: entity.to_owned(),
            name,
        },
        group,
        provider,
        unit,
    };
    let mut specs = Vec::new();
    for zone in catalog.zones.iter().filter(|z| z.price) {
        specs.push(spec(
            Group::Price,
            &zone.entity,
            PRICE.into(),
            "entsoe",
            "EUR/MWh",
        ));
    }
    for border in &catalog.borders {
        specs.push(spec(
            Group::Flow,
            &border.entity,
            FLOW.into(),
            "entsoe",
            "MW",
        ));
    }
    for capacity in catalog.borders.iter().filter_map(|b| b.capacity.as_ref()) {
        for direction in ["forward", "reverse"] {
            let provider = match capacity.kind {
                Kind::Ntc => "entsoe",
                _ => "jao",
            };
            specs.push(spec(
                Group::Capacity,
                &capacity.entity,
                capacity_name(capacity.kind, direction),
                provider,
                "MW",
            ));
        }
    }
    specs
}

fn capacity_name(kind: Kind, direction: &str) -> String {
    let base = match kind {
        Kind::Nordic => "flow_based.flow_based_max_exchange.nordic",
        Kind::Core => "flow_based.flow_based_max_exchange.core",
        Kind::Ntc => "ntc_atc.day_ahead_ntc",
    };
    format!("exchange_capacity.{base}.{direction}")
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Value {
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    value: f64,
}

fn parse(body: &[u8], spec: &Spec) -> Option<Vec<Value>> {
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
    if page.entity != spec.id.entity
        || page.name != spec.id.name
        || page.provider != spec.provider
        || page.unit != spec.unit
    {
        return None;
    }
    let mut values = BTreeMap::new();
    for row in page.points {
        if let Some(value) = row.value {
            let value = Value {
                start: row.valid_time,
                end: row.valid_time + step,
                value: value.is_finite().then_some(value)?,
            };
            if values.insert(row.valid_time, value).is_some() {
                return None;
            }
        }
    }
    Some(values.into_values().collect())
}

#[derive(Default)]
struct Entry {
    /// `None` until a read succeeds; a failed read keeps the earlier values.
    values: Option<Vec<Value>>,
    /// When to read again; `None` has never been tried.
    due: Option<Instant>,
    failed: bool,
}
impl Entry {
    fn status(&self) -> &'static str {
        match (&self.values, self.failed) {
            (Some(v), false) if v.is_empty() => "unavailable",
            (Some(_), false) => "ok",
            (Some(_), true) => "stale",
            (None, true) => "unavailable",
            (None, false) => "pending",
        }
    }
}

#[derive(Default)]
struct Cache {
    entries: BTreeMap<SeriesId, Entry>,
    viewed: Option<Instant>,
    collecting: bool,
}

pub struct Europe {
    fetch: Fetch,
    keyed: bool,
    catalog: Catalog,
    specs: Vec<Spec>,
    cache: Mutex<Cache>,
    database: Option<SqlitePool>,
}

fn allowed(provider: &str, series: &str) -> Option<crate::rights::Credit> {
    allowed_in(PRIVATE_LIVE_EUROPE_SCOPE, provider, series)
}
fn rights_provider(provider: &str) -> &'static str {
    if provider == "jao" {
        "rebase-jao"
    } else {
        "rebase-entsoe"
    }
}

impl Europe {
    /// `keyed` says that `fetch` authenticates to the Grid API.
    pub fn new(fetch: Fetch, keyed: bool) -> Self {
        let catalog = catalog();
        let specs = specs(&catalog);
        Self {
            fetch,
            keyed,
            catalog,
            specs,
            cache: Mutex::default(),
            database: None,
        }
    }

    pub async fn with_local_cache(self) -> Self {
        self.with_cache(&cache_path()).await
    }

    /// Restores stored series; each is read again when its own age says so.
    async fn with_cache(mut self, path: &Path) -> Self {
        if allowed("rebase-entsoe", "physical-flow").is_none() {
            return self;
        }
        let Some(pool) = open_cache(path).await else {
            return self;
        };
        match storage::load_series(&pool).await {
            Ok(rows) => {
                let (now, wall) = (Instant::now(), Utc::now());
                let entries = &mut self.cache.get_mut().entries;
                for (entity, name, payload) in rows {
                    let id = SeriesId { entity, name };
                    let Some(spec) = self.specs.iter().find(|s| s.id == id) else {
                        continue;
                    };
                    let Ok((read_at, values)) =
                        serde_json::from_slice::<(DateTime<Utc>, Vec<Value>)>(&payload)
                    else {
                        continue;
                    };
                    let age = (wall - read_at).to_std().unwrap_or_default();
                    let entry = Entry {
                        values: Some(values),
                        due: Some(now + spec.group.refresh().saturating_sub(age)),
                        failed: false,
                    };
                    entries.insert(id, entry);
                }
            }
            Err(_) => eprintln!("Cannot read private live cache. Starting fresh."),
        }
        self.database = Some(pool);
        self
    }

    /// The next series to read: untried ones in priority order, then the one
    /// that has been due longest.
    fn due(&self, cache: &Cache, now: Instant) -> Option<&Spec> {
        let mut overdue: Option<(Instant, &Spec)> = None;
        for spec in &self.specs {
            let Some(due) = cache.entries.get(&spec.id).and_then(|e| e.due) else {
                return Some(spec);
            };
            if due <= now && overdue.is_none_or(|(oldest, _)| due < oldest) {
                overdue = Some((due, spec));
            }
        }
        overdue.map(|(_, spec)| spec)
    }

    async fn read(&self, spec: &Spec) -> Option<Vec<Value>> {
        allowed(rights_provider(spec.provider), spec.group.rights())?;
        let now = Utc::now();
        let (back, ahead) = spec.group.window();
        let body = (self.fetch)(url(
            &format!(
                "https://grid.rebase.energy/api/v1/entities/{}/timeseries/{}/values",
                spec.id.entity, spec.id.name
            ),
            &[
                ("provider", spec.provider),
                ("start", &iso(now - Duration::hours(back))),
                ("end", &iso(now + Duration::hours(ahead))),
            ],
        ))
        .await?;
        parse(&body, spec)
    }

    async fn collect(self: Arc<Self>) {
        let spacing = if self.keyed {
            KEYED_SPACING
        } else {
            OPEN_SPACING
        };
        loop {
            let next = {
                let mut cache = self.cache.lock().await;
                let now = Instant::now();
                if cache.viewed.is_none_or(|at| now.duration_since(at) > IDLE) {
                    cache.collecting = false;
                    return;
                }
                let next = self.due(&cache, now);
                // Claimed until the read answers, so it is not picked again.
                if let Some(spec) = next {
                    cache.entries.entry(spec.id.clone()).or_default().due = Some(now + RETRY);
                }
                next.map(|spec| spec.id.clone())
            };
            if let Some(id) = next {
                let this = self.clone();
                // Concurrent reads, spaced starts: a slow series holds up nobody.
                tokio::spawn(async move {
                    let Some(spec) = this.specs.iter().find(|s| s.id == id) else {
                        return;
                    };
                    let result = this.read(spec).await;
                    let stored = result
                        .as_ref()
                        .and_then(|values| serde_json::to_vec(&(Utc::now(), values)).ok());
                    {
                        let mut cache = this.cache.lock().await;
                        let entry = cache.entries.entry(id.clone()).or_default();
                        entry.failed = result.is_none();
                        if result.is_some() {
                            entry.values = result;
                            entry.due = Some(Instant::now() + spec.group.refresh());
                        }
                    }
                    if let (Some(pool), Some(stored)) = (&this.database, stored)
                        && storage::save_series(pool, &id.entity, &id.name, stored)
                            .await
                            .is_err()
                    {
                        eprintln!("Cannot save private live cache. Keeping values in memory.");
                    }
                });
            }
            tokio::time::sleep(spacing).await;
        }
    }

    async fn snapshot(self: &Arc<Self>, zone: Option<&str>) -> Snapshot {
        let mut cache = self.cache.lock().await;
        cache.viewed = Some(Instant::now());
        // All grants share one review period. After it, earlier values go too.
        if allowed("rebase-entsoe", "physical-flow").is_none() {
            cache.entries.clear();
        }
        if !cache.collecting {
            cache.collecting = true;
            tokio::spawn(self.clone().collect());
        }
        self.view(&cache, zone, Utc::now())
    }

    fn view(&self, cache: &Cache, selected: Option<&str>, now: DateTime<Utc>) -> Snapshot {
        let entry = |entity: &str, name: String| {
            cache.entries.get(&SeriesId {
                entity: entity.to_owned(),
                name,
            })
        };
        let values = |e: Option<&Entry>| e.and_then(|e| e.values.clone()).unwrap_or_default();
        let status = |e: Option<&Entry>| e.map_or("pending", Entry::status);
        let at = |values: &[Value], when: DateTime<Utc>| {
            values
                .iter()
                .find(|v| v.start <= when && when < v.end)
                .map(|v| v.value)
        };
        let mut used: Vec<(&str, &str)> = Vec::new();
        let mut series = Vec::new();
        let zones = self
            .catalog
            .zones
            .iter()
            .filter_map(|zone| {
                let place = PLACES.iter().find(|p| p.id == zone.id)?;
                let price = zone.price.then(|| entry(&zone.entity, PRICE.into()));
                let points = values(price.flatten());
                if !points.is_empty() {
                    used.push(("rebase-entsoe", "day-ahead-price"));
                }
                let current = points
                    .iter()
                    .find(|v| v.start <= now && now < v.end)
                    .copied();
                if selected == Some(zone.id.as_str()) {
                    series = points;
                }
                Some(ZoneView {
                    id: zone.id.clone(),
                    label: place.label,
                    longitude: place.longitude,
                    latitude: place.latitude,
                    status: price.map_or("none", status),
                    price: current,
                })
            })
            .collect();
        let borders = self
            .catalog
            .borders
            .iter()
            .map(|border| {
                let flow_entry = entry(&border.entity, FLOW.into());
                let flow = values(flow_entry)
                    .iter()
                    .rfind(|v| v.start <= now)
                    .filter(|v| now - v.start < Duration::hours(SHOWN_HOURS))
                    .map(|v| Flow {
                        at: v.start,
                        mw: v.value,
                    });
                if flow.is_some() {
                    used.push(("rebase-entsoe", "physical-flow"));
                }
                let capacity = border.capacity.as_ref().map(|c| {
                    let read =
                        |direction| values(entry(&c.entity, capacity_name(c.kind, direction)));
                    let (forward, reverse) = (read("forward"), read("reverse"));
                    if !forward.is_empty() || !reverse.is_empty() {
                        let provider = if c.kind == Kind::Ntc {
                            "rebase-entsoe"
                        } else {
                            "rebase-jao"
                        };
                        used.push((provider, "transfer-capacity"));
                    }
                    let both = |when| Maximum {
                        at: when,
                        a_to_b: at(&forward, when),
                        b_to_a: at(&reverse, when),
                    };
                    // Some series lag behind the clock. Show the newest interval
                    // that has begun, with its time, rather than nothing.
                    let newest = forward
                        .iter()
                        .chain(&reverse)
                        .map(|v| v.start)
                        .filter(|&start| start <= now && now - start < Duration::hours(SHOWN_HOURS))
                        .max()
                        .map(|start| {
                            let running = forward
                                .iter()
                                .chain(&reverse)
                                .any(|v| v.start == start && now < v.end);
                            both(if running { now } else { start })
                        });
                    (c.kind, newest, flow.map(|f| both(f.at)))
                });
                BorderView {
                    a: border.a.clone(),
                    b: border.b.clone(),
                    flow,
                    flow_status: status(flow_entry),
                    capacity_kind: capacity.as_ref().map(|c| c.0),
                    capacity_now: capacity.as_ref().and_then(|c| c.1),
                    capacity_at_flow: capacity.and_then(|c| c.2),
                }
            })
            .collect();
        used.sort_unstable();
        used.dedup();
        let mut sources: Vec<SourceView> = used
            .into_iter()
            .filter_map(|(provider, series)| allowed(provider, series))
            .map(|credit| SourceView {
                attribution: credit.attribution,
                terms: credit.terms,
                source: credit.source,
            })
            .collect();
        sources.dedup_by_key(|s| s.attribution);
        let answered = |e: &&Entry| e.values.is_some() || e.failed;
        Snapshot {
            mode: "private-live-europe",
            generated_at: now,
            progress: Progress {
                keyed: self.keyed,
                read: cache.entries.values().filter(answered).count(),
                failed: cache.entries.values().filter(|e| e.failed).count(),
                total: self.specs.len(),
            },
            zones,
            borders,
            series_zone: selected.map(str::to_owned),
            series,
            sources,
        }
    }
}

#[derive(Serialize)]
struct Progress {
    keyed: bool,
    read: usize,
    failed: usize,
    total: usize,
}
#[derive(Serialize)]
struct ZoneView {
    id: String,
    label: &'static str,
    longitude: f64,
    latitude: f64,
    status: &'static str,
    /// The delivery interval that is running now.
    price: Option<Value>,
}
#[derive(Clone, Copy, Serialize)]
struct Flow {
    at: DateTime<Utc>,
    mw: f64,
}
#[derive(Clone, Copy, Serialize)]
struct Maximum {
    /// The time the values apply to.
    at: DateTime<Utc>,
    a_to_b: Option<f64>,
    b_to_a: Option<f64>,
}
#[derive(Serialize)]
struct BorderView {
    a: String,
    b: String,
    flow: Option<Flow>,
    flow_status: &'static str,
    capacity_kind: Option<Kind>,
    capacity_now: Option<Maximum>,
    capacity_at_flow: Option<Maximum>,
}
#[derive(Serialize)]
struct SourceView {
    attribution: &'static str,
    terms: &'static str,
    source: &'static str,
}
#[derive(Serialize)]
struct Snapshot {
    mode: &'static str,
    generated_at: DateTime<Utc>,
    progress: Progress,
    zones: Vec<ZoneView>,
    borders: Vec<BorderView>,
    /// Day-ahead prices of the zone named in the request.
    series_zone: Option<String>,
    series: Vec<Value>,
    sources: Vec<SourceView>,
}

#[derive(Deserialize)]
struct Selection {
    zone: Option<String>,
}

async fn europe(
    State(service): State<Arc<Europe>>,
    Query(selection): Query<Selection>,
    headers: HeaderMap,
) -> Response {
    if !loopback_host(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let snapshot = service.snapshot(selection.zone.as_deref()).await;
    ([(header::CACHE_CONTROL, "no-store")], Json(snapshot)).into_response()
}

pub fn router(service: Europe) -> Router {
    Router::new()
        .route("/api/v1/live/europe", get(europe))
        .with_state(Arc::new(service))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use serde_json::{Value as Json_, json};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    /// Invented values only: 10 forward, 20 reverse, 30 for anything else.
    fn fake(calls: Arc<AtomicUsize>) -> Fetch {
        Arc::new(move |url: reqwest::Url| {
            calls.fetch_add(1, Ordering::SeqCst);
            let path: Vec<&str> = url.path().split('/').collect();
            let (entity, name) = (path[4].to_owned(), path[6].to_owned());
            let provider = url
                .query_pairs()
                .find(|(k, _)| k == "provider")
                .unwrap()
                .1
                .into_owned();
            let unit = if name == PRICE { "EUR/MWh" } else { "MW" };
            let value = if name.ends_with("forward") {
                10.0
            } else if name.ends_with("reverse") {
                20.0
            } else {
                30.0
            };
            let points: Vec<Json_> = (-40..=1)
                .map(|h| {
                    json!({"valid_time": iso(Utc::now() + Duration::hours(h) - Duration::minutes(1)),
                        "value": value})
                })
                .collect();
            let body = json!({"entity":entity,"name":name,"provider":provider,"unit":unit,
                "resolution":"PT1H","points":points});
            Box::pin(async move { Some(serde_json::to_vec(&body).unwrap()) })
        })
    }

    async fn request(app: &Router, host: &str) -> (StatusCode, Json_) {
        let request = Request::get("/api/v1/live/europe?zone=FR")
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

    #[test]
    fn catalog_matches_the_map_and_has_no_duplicates() {
        let catalog = catalog();
        for zone in &catalog.zones {
            assert!(PLACES.iter().any(|p| p.id == zone.id), "{}", zone.id);
        }
        for border in &catalog.borders {
            for end in [&border.a, &border.b] {
                assert!(catalog.zones.iter().any(|z| &z.id == end), "{end}");
            }
        }
        let ids: std::collections::BTreeSet<_> =
            specs(&catalog).into_iter().map(|s| s.id).collect();
        assert_eq!(ids.len(), specs(&catalog).len());
    }

    #[tokio::test(start_paused = true)]
    async fn fills_at_the_open_tier_pace_and_stops_when_nobody_looks() {
        let calls = Arc::new(AtomicUsize::new(0));
        let app = router(Europe::new(fake(calls.clone()), false));
        let (status, first) = request(&app, "localhost").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(first["progress"]["read"], 0);
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        assert!(calls.load(Ordering::SeqCst) <= 12);
        tokio::time::sleep(IDLE * 2).await;
        let stopped = calls.load(Ordering::SeqCst);
        tokio::time::sleep(IDLE).await;
        assert_eq!(calls.load(Ordering::SeqCst), stopped);
    }

    #[tokio::test(start_paused = true)]
    async fn values_keep_their_direction_and_measure() {
        let app = router(Europe::new(fake(Arc::default()), true));
        request(&app, "localhost").await;
        tokio::time::sleep(std::time::Duration::from_secs(200)).await;
        let (_, body) = request(&app, "localhost").await;
        assert_eq!(body["progress"]["read"], body["progress"]["total"]);
        assert_eq!(body["progress"]["failed"], 0);
        let border = body["borders"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["a"] == "DE_LU" && b["b"] == "FR")
            .unwrap()
            .clone();
        assert_eq!(border["capacity_kind"], "core");
        assert_eq!(border["capacity_at_flow"]["a_to_b"], 10.0);
        assert_eq!(border["capacity_now"]["b_to_a"], 20.0);
        assert!(border["capacity_now"]["at"].is_string());
        assert_eq!(border["flow"]["mw"], 30.0);
        assert!(!body["series"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn an_old_flow_is_not_shown_as_the_latest() {
        let europe = Europe::new(fake(Arc::default()), true);
        let now = Utc::now();
        let mut cache = Cache::default();
        let start = now - Duration::days(2);
        cache.entries.insert(
            SeriesId {
                entity: "border:DE-LU~FR".into(),
                name: FLOW.into(),
            },
            Entry {
                values: Some(vec![Value {
                    start,
                    end: start + Duration::hours(1),
                    value: 1.0,
                }]),
                ..Entry::default()
            },
        );
        let view = europe.view(&cache, None, now);
        assert!(view.borders.iter().all(|b| b.flow.is_none()));
    }

    #[tokio::test]
    async fn stored_series_survive_a_restart_and_are_not_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("live.sqlite");
        let calls = Arc::new(AtomicUsize::new(0));
        let first = Europe::new(fake(calls.clone()), true)
            .with_cache(&path)
            .await;
        let spec = &first.specs[0];
        let values = first.read(spec).await.unwrap();
        storage::save_series(
            first.database.as_ref().unwrap(),
            &spec.id.entity,
            &spec.id.name,
            serde_json::to_vec(&(Utc::now(), &values)).unwrap(),
        )
        .await
        .unwrap();

        let second = Europe::new(fake(calls), true).with_cache(&path).await;
        let cache = second.cache.lock().await;
        assert_eq!(cache.entries[&spec.id].values.as_ref(), Some(&values));
        // Fresh enough: the next read is for something else.
        assert_ne!(second.due(&cache, Instant::now()).unwrap().id, spec.id);
    }

    #[tokio::test]
    async fn foreign_host_is_refused_without_upstream_calls() {
        let calls = Arc::new(AtomicUsize::new(0));
        let app = router(Europe::new(fake(calls.clone()), false));
        let (status, _) = request(&app, "attacker.example").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }
}
