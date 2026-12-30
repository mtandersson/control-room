//! Fetching, caching and the single read route of the private view.
use super::parse::{self, BORDERS, Day, Flow, Monthly, Point};
use crate::rights::{
    Confidential, Credit, Operation, PRIVATE_LIVE_SCOPE, RightsKey, Viewer, private_live_registry,
};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{DateTime, Duration, NaiveDate, NaiveTime, SecondsFormat, TimeZone, Utc};
use chrono_tz::Europe::Stockholm;
use futures_util::future::{BoxFuture, join_all};
use reqwest::{Client, Url, redirect::Policy};
pub(super) mod storage;
use crate::rights::private_live::can_cache_live;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};
use tokio::sync::{Mutex, OwnedMutexGuard, watch};

/// Minimum spacing between upstream refreshes, also after a failure.
const TTL: std::time::Duration = std::time::Duration::from_secs(300);
/// With nothing saved, the first answer waits at most this long for the values
/// on the map. The page reads again while the rest is on its way.
const FIRST_WAIT: std::time::Duration = std::time::Duration::from_secs(3);
/// Swedish time before which tomorrow's prices are not asked for at
/// elprisetjustnu.se, which would be in vain every five minutes.
const PUBLISHED: NaiveTime = NaiveTime::from_hms_opt(12, 45, 0).expect("a time of day");
const MAX_BODY: usize = 4 * 1024 * 1024;
const ZONES: [&str; 4] = ["SE1", "SE2", "SE3", "SE4"];
/// Market balance area codes of the same zones.
const ZONE_EIC: [&str; 4] = [
    "10Y1001A1001A44P",
    "10Y1001A1001A45N",
    "10Y1001A1001A46L",
    "10Y1001A1001A47J",
];
const PRICE: &str = "price.day_ahead.day_ahead_auction_price";
const LOAD: &str = "consumption.realised_load.total_load";
const SVK_RESOURCE: &str = "4aa94b88-9f42-4f0a-a6a8-8e47aadc782a";

/// GET one fixed HTTPS URL. Injected so tests never touch the network.
pub type Fetch = Arc<dyn Fn(Url) -> BoxFuture<'static, Option<Vec<u8>>> + Send + Sync>;

/// POST a JSON query to one fixed HTTPS URL. Only the Rebase Grid API's
/// many-series read needs it.
pub type Post = Arc<dyn Fn(Url, Vec<u8>) -> BoxFuture<'static, Option<Vec<u8>>> + Send + Sync>;

pub(super) async fn body_of(request: reqwest::RequestBuilder) -> Option<Vec<u8>> {
    let mut response = request.send().await.ok()?;
    if response.status() != reqwest::StatusCode::OK {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len() + chunk.len() > MAX_BODY {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    Some(body)
}

pub(super) fn network(
    grid_key: Option<Confidential<String>>,
    fingrid_key: Option<Confidential<String>>,
    entsoe_key: Option<Confidential<String>>,
    epias: Option<super::epias::Login>,
) -> Result<(Fetch, Post, Option<Post>), reqwest::Error> {
    let client = Client::builder()
        .https_only(true)
        .redirect(Policy::none())
        .timeout(std::time::Duration::from_secs(30))
        .user_agent("control-room")
        .build()?;
    let epias = epias.map(|login| super::epias::post(client.clone(), login));
    let key = grid_key.map(Arc::new);
    let fingrid_key = fingrid_key.map(Arc::new);
    let entsoe_key = entsoe_key.map(Arc::new);
    let (poster, post_key) = (client.clone(), key.clone());
    let post: Post = Arc::new(move |url: Url, json: Vec<u8>| {
        let mut request = poster
            .post(url.clone())
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(json);
        if let (Some("grid.rebase.energy"), Some(key)) = (url.host_str(), post_key.as_ref()) {
            request = request.header("X-API-Key", key.expose_to_transport());
        }
        Box::pin(body_of(request))
    });
    let fetch: Fetch = Arc::new(move |url: Url| {
        let mut request = client.get(url.clone());
        // Each key goes to its own origin only.
        if let (Some("grid.rebase.energy"), Some(key)) = (url.host_str(), key.as_ref()) {
            request = request.header("X-API-Key", key.expose_to_transport());
        }
        if let (Some("data.fingrid.fi"), Some(key)) = (url.host_str(), fingrid_key.as_ref()) {
            request = request.header("x-api-key", key.expose_to_transport());
        }
        if let (Some(super::entsoe::HOST), Some(key)) = (url.host_str(), entsoe_key.as_ref()) {
            request = request
                .header("SECURITY_TOKEN", key.expose_to_transport())
                // The platform often takes tens of seconds.
                .timeout(std::time::Duration::from_secs(90));
        }
        Box::pin(body_of(request))
    });
    Ok((fetch, post, epias))
}

/// Last good value of one source. A failed refresh keeps it, marked stale.
#[derive(Clone, Serialize, Deserialize)]
struct Slot<T> {
    data: Option<T>,
    fetched_at: Option<DateTime<Utc>>,
    failed: bool,
}
impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self {
            data: None,
            fetched_at: None,
            failed: false,
        }
    }
}
impl<T> Slot<T> {
    fn put(&mut self, result: Option<T>, now: DateTime<Utc>) {
        self.failed = result.is_none();
        if let Some(data) = result {
            self.data = Some(data);
            self.fetched_at = Some(now);
        }
    }
    fn due(&self, interval: Duration) -> bool {
        self.failed
            || self.fetched_at.is_none_or(|at| {
                let age = Utc::now() - at;
                age < Duration::zero() || age >= interval
            })
    }

    fn status(&self) -> &'static str {
        match (&self.data, self.failed) {
            (Some(_), false) => "ok",
            (Some(_), true) => "stale",
            (None, true) => "unavailable",
            (None, false) => "pending",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Price {
    provider: PriceSource,
    #[serde(default)]
    fallback_starts: Vec<DateTime<Utc>>,
    points: Vec<Point>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
enum PriceSource {
    Rebase,
    Elpriset,
}

impl Price {
    fn merge(mut points: Vec<Point>, fallback: Vec<Point>, now: DateTime<Utc>) -> Option<Self> {
        let provider = if points.is_empty() {
            PriceSource::Elpriset
        } else {
            PriceSource::Rebase
        };
        let mut fallback_starts = Vec::new();
        // Keep delivery intervals intact. An hourly price must never overwrite
        // or duplicate a quarter already reported by the primary provider.
        for point in fallback {
            if !points
                .iter()
                .any(|p| p.start < point.end && point.start < p.end)
            {
                fallback_starts.push(point.start);
                points.push(point);
            }
        }
        points.sort_by_key(|p| p.start);
        points
            .iter()
            .any(|p| p.start <= now && now < p.end)
            .then_some(Self {
                provider,
                points,
                fallback_starts,
            })
    }
}

type Flows = BTreeMap<(&'static str, &'static str), Flow>;
type Capacity = BTreeMap<DateTime<Utc>, BTreeMap<String, f64>>;

#[derive(Default, Clone, Serialize, Deserialize)]
struct Cache {
    refreshed: Option<DateTime<Utc>>,
    price: [Slot<Price>; 4],
    load: [Slot<Vec<Point>>; 4],
    flow: Slot<[Option<Flow>; BORDERS.len()]>,
    fingrid: Slot<[Option<Flow>; BORDERS.len()]>,
    energinet: Slot<[Option<Flow>; BORDERS.len()]>,
    settlement: [Slot<Vec<Day>>; 4],
    capacity: Slot<Capacity>,
    monthly: Slot<Monthly>,
}

impl Cache {
    fn fresh(&self) -> bool {
        self.refreshed
            .is_some_and(|at| (Utc::now() - at).to_std().is_ok_and(|age| age < TTL))
    }
}

pub struct Service {
    fetch: Fetch,
    fingrid: bool,
    cache: Mutex<Cache>,
    refreshing: Arc<Mutex<()>>,
    /// Set when every source on the map has answered or failed once, or the
    /// first request has waited long enough for them.
    map_read: watch::Sender<bool>,
    database: Option<sqlx::SqlitePool>,
}

fn allowed(provider: &str, series: &str) -> Option<Credit> {
    allowed_in(PRIVATE_LIVE_SCOPE, provider, series)
}

pub(super) fn allowed_in(scope: &str, provider: &str, series: &str) -> Option<Credit> {
    private_live_registry()
        .authorize(
            RightsKey {
                provider,
                series,
                scope,
            },
            &Viewer::local_owner(),
            Operation::ReadApi,
            |credit| credit,
        )
        .ok()
}

fn zone_name(eic: &str) -> Option<&'static str> {
    ZONE_EIC.iter().position(|&e| e == eic).map(|i| ZONES[i])
}

pub(super) fn url(base: &str, query: &[(&str, &str)]) -> Url {
    let mut url = Url::parse(base).expect("static public URL");
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    url
}
pub(super) fn iso(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn midnight(date: NaiveDate) -> DateTime<Utc> {
    Stockholm
        .from_local_datetime(&date.and_time(NaiveTime::MIN))
        .earliest()
        .expect("Stockholm midnight exists")
        .with_timezone(&Utc)
}

/// From the start of the Swedish market day before `now` to the end of the one
/// after it. Consumption trails by more than an hour, so just after midnight the
/// newest values still belong to yesterday.
fn window(now: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
    let today = now.with_timezone(&Stockholm).date_naive();
    (
        midnight(today - Duration::days(1)),
        midnight(today + Duration::days(2)),
    )
}

/// Shared by both views. An empty setting means memory only.
pub(super) fn cache_path() -> std::path::PathBuf {
    std::env::var_os("CONTROL_ROOM_LIVE_CACHE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "data/private-live.sqlite".into())
}

pub(super) async fn open_cache(path: &std::path::Path) -> Option<sqlx::SqlitePool> {
    if path.as_os_str().is_empty() {
        return None;
    }
    if let Some(dir) = path.parent()
        && std::fs::create_dir_all(dir).is_err()
    {
        eprintln!("Cannot create private live cache directory. Using memory only.");
        return None;
    }
    let pool = storage::open(path).await.ok();
    if pool.is_none() {
        eprintln!("Cannot open private live cache. Using memory only.");
    }
    pool
}

impl Service {
    pub fn new(fetch: Fetch) -> Self {
        Self {
            fetch,
            fingrid: false,
            cache: Mutex::default(),
            refreshing: Arc::default(),
            map_read: watch::Sender::new(false),
            database: None,
        }
    }
    pub async fn with_local_cache(self) -> Self {
        self.with_cache(&cache_path()).await
    }

    async fn with_cache(mut self, path: &std::path::Path) -> Self {
        if !can_cache_live() {
            return self;
        }
        let Some(pool) = open_cache(path).await else {
            return self;
        };
        match storage::load(&pool).await {
            Ok(mut cache) => {
                if !self.fingrid {
                    cache.fingrid = Slot::default();
                }
                *self.cache.get_mut() = cache;
            }
            Err(_) => eprintln!("Cannot read private live cache. Starting fresh."),
        }
        self.database = Some(pool);
        self
    }

    /// Also read Fingrid. `fetch` must then authenticate to data.fingrid.fi.
    pub fn with_fingrid(mut self) -> Self {
        self.fingrid = true;
        self
    }

    async fn grid(&self, series: &str, zone: &str, name: &str, unit: &str) -> Option<Vec<Point>> {
        allowed("rebase-entsoe", series)?;
        let (from, to) = window(Utc::now());
        let entity = format!("SE-{zone}");
        let body = (self.fetch)(url(
            &format!(
                "https://grid.rebase.energy/api/v1/entities/{entity}/timeseries/{name}/values"
            ),
            &[
                ("provider", "entsoe"),
                ("start", &iso(from)),
                ("end", &iso(to)),
            ],
        ))
        .await?;
        let points = parse::grid(&body, &entity, name, unit).ok()?;
        (!points.is_empty()).then_some(points)
    }

    async fn elpriset(&self, zone: &str, primary: &[Point]) -> Option<Vec<Point>> {
        allowed("elprisetjustnu", "day-ahead-price")?;
        let now = Utc::now();
        let today = now.with_timezone(&Stockholm).date_naive();
        let mut points = Vec::new();
        // Tomorrow is published around 13:00; its absence is normal.
        let published = now.with_timezone(&Stockholm).time() >= PUBLISHED;
        for date in [today - Duration::days(1), today, today + Duration::days(1)] {
            if date > today && !published {
                continue;
            }
            let start = midnight(date);
            let end = midnight(date + Duration::days(1));
            let mut covered = start;
            for p in primary {
                if p.start > covered {
                    break;
                }
                covered = covered.max(p.end);
            }
            if covered >= end {
                continue;
            }
            let path = format!(
                "https://www.elprisetjustnu.se/api/v1/prices/{}_{zone}.json",
                date.format("%Y/%m-%d")
            );
            if let Some(body) = (self.fetch)(url(&path, &[])).await
                && let Ok(day) = parse::elpriset(&body)
            {
                points.extend(day);
            }
        }
        (!points.is_empty()).then_some(points)
    }

    async fn price(&self, zone: &str) -> Option<Price> {
        let now = Utc::now();
        let primary = self
            .grid("day-ahead-price", zone, PRICE, "EUR/MWh")
            .await
            .unwrap_or_default();
        let fallback = self.elpriset(zone, &primary).await.unwrap_or_default();
        Price::merge(primary, fallback, now)
    }

    async fn flows(&self) -> Option<Flows> {
        allowed("svk", "physical-flow")?;
        let body = (self.fetch)(url(
            "https://data.svk.se/api/3/action/datastore_search",
            &[
                ("resource_id", SVK_RESOURCE),
                ("limit", "1000"),
                ("sort", "start_time_utc desc"),
            ],
        ))
        .await?;
        parse::svk(&body).ok().filter(|f| !f.is_empty())
    }

    /// Measured flows on the Finnish borders, much fresher than the Svk page.
    /// One request per refresh stays far inside Fingrid's per-key limits.
    async fn fingrid_flows(&self) -> Option<Flows> {
        if !self.fingrid {
            return None;
        }
        allowed("fingrid", "physical-flow")?;
        let now = Utc::now();
        let body = (self.fetch)(url(
            "https://data.fingrid.fi/api/data",
            &[
                ("datasets", "60,61"),
                ("startTime", &iso(now - Duration::hours(12))),
                ("endTime", &iso(now)),
                ("format", "json"),
                ("pageSize", "200"),
            ],
        ))
        .await?;
        parse::fingrid(&body).ok().filter(|f| !f.is_empty())
    }

    /// Fresher preliminary flows on the Danish borders.
    async fn energinet_flows(&self) -> Option<Flows> {
        allowed("energinet", "physical-flow")?;
        let start = (Utc::now() - Duration::hours(6))
            .format("%Y-%m-%dT%H:%M")
            .to_string();
        let body = (self.fetch)(url(
            "https://api.energidataservice.dk/dataset/ElectricityProdex5MinRealtime",
            &[
                ("start", &start),
                ("timezone", "UTC"),
                ("columns", "Minutes5UTC,PriceArea,ExchangeSweden"),
                ("sort", "Minutes5UTC desc"),
                ("limit", "200"),
            ],
        ))
        .await?;
        parse::energinet(&body).ok().filter(|f| !f.is_empty())
    }

    /// Daily settled consumption. Settlement trails delivery by some days.
    async fn settlement(&self, zone: &str) -> Option<Vec<Day>> {
        allowed("esett", "settlement-consumption")?;
        let today = midnight(Utc::now().with_timezone(&Stockholm).date_naive());
        let body = (self.fetch)(url(
            "https://api.opendata.esett.com/EXP15/Consumption",
            &[
                (
                    "start",
                    &(today - Duration::days(10))
                        .format("%Y-%m-%dT%H:%M:%S.000Z")
                        .to_string(),
                ),
                ("end", &today.format("%Y-%m-%dT%H:%M:%S.000Z").to_string()),
                ("mba", zone),
            ],
        ))
        .await?;
        parse::esett(&body, zone_name(zone)?)
            .ok()
            .filter(|d| !d.is_empty())
    }

    async fn capacity(&self) -> Option<Capacity> {
        allowed("jao", "nordic-max-exchange")?;
        // The publication tool accepts at most two days. Reach back far enough
        // to match the delayed flow observations.
        let from = Utc::now() - Duration::hours(12);
        let body = (self.fetch)(url(
            "https://publicationtool.jao.eu/nordic/api/data/maxExchanges",
            &[
                ("FromUtc", &iso(from)),
                ("ToUtc", &iso(from + Duration::days(2))),
            ],
        ))
        .await?;
        parse::jao(&body).ok().filter(|c| !c.is_empty())
    }

    async fn monthly(&self) -> Option<Monthly> {
        allowed("scb", "monthly-use")?;
        let body = (self.fetch)(url(
            "https://statistikdatabasen.scb.se/api/v2/tables/TAB78/data",
            &[
                ("lang", "sv"),
                ("outputFormat", "json-stat2"),
                ("valueCodes[ProdAnv]", "Användning"),
                ("valueCodes[Elomrade]", "*"),
                ("valueCodes[ContentsCode]", "00000023"),
                ("valueCodes[Tid]", "top(13)"),
            ],
        ))
        .await?;
        parse::scb(&body).ok()
    }

    /// Each source's values are kept as soon as it answers, so that a slow one
    /// holds up nothing else.
    async fn keep<T>(
        &self,
        read: impl Future<Output = Option<T>>,
        slot: impl FnOnce(&mut Cache) -> &mut Slot<T>,
    ) {
        let result = read.await;
        slot(&mut *self.cache.lock().await).put(result, Utc::now());
    }

    async fn refresh_map(&self) {
        let by_border =
            |flows: Option<Flows>| flows.map(|f| BORDERS.map(|key| f.get(&key).copied()));
        tokio::join!(
            join_all(ZONES.iter().enumerate().map(|(i, zone)| {
                self.keep(self.price(zone), move |cache| &mut cache.price[i])
            })),
            join_all(ZONES.iter().enumerate().map(|(i, zone)| {
                let load = self.grid("total-load", zone, LOAD, "MW");
                self.keep(load, move |cache| &mut cache.load[i])
            })),
            self.keep(async { by_border(self.flows().await) }, |c| &mut c.flow),
            self.keep(async { by_border(self.fingrid_flows().await) }, |c| {
                &mut c.fingrid
            }),
            self.keep(async { by_border(self.energinet_flows().await) }, |c| {
                &mut c.energinet
            }),
            self.keep(self.capacity(), |c| &mut c.capacity),
        );
        self.map_read.send_replace(true);
    }

    async fn refresh_history(&self) {
        let zones = ZONE_EIC.iter().enumerate().map(|(i, zone)| async move {
            if !self.cache.lock().await.settlement[i].due(Duration::hours(1)) {
                return;
            }
            let mut days = self.settlement(zone).await;
            let slot = &mut self.cache.lock().await.settlement[i];
            if let Some(new) = &mut days {
                // Keep complete days outside the upstream window. New revisions win.
                let cutoff = Utc::now().with_timezone(&Stockholm).date_naive() - Duration::days(90);
                let mut by_date = BTreeMap::new();
                for day in slot.data.iter().flatten().chain(new.iter()) {
                    if day.date >= cutoff {
                        by_date.insert(day.date, *day);
                    }
                }
                *new = by_date.into_values().collect();
            }
            slot.put(days, Utc::now());
        });
        tokio::join!(join_all(zones), async {
            let due = self.cache.lock().await.monthly.due(Duration::days(1));
            if due {
                self.keep(self.monthly(), |cache| &mut cache.monthly).await;
            }
        });
    }

    /// `_only` keeps a second refresh from starting until this one is saved.
    async fn refresh(&self, _only: OwnedMutexGuard<()>) {
        tokio::join!(self.refresh_map(), self.refresh_history());
        let mut done = self.cache.lock().await.clone();
        done.refreshed = Some(Utc::now());
        if let Some(pool) = &self.database
            && can_cache_live()
            && storage::save(pool, &done).await.is_err()
        {
            eprintln!("Cannot save private live cache. Keeping observations in memory.");
        }
        self.cache.lock().await.refreshed = done.refreshed;
    }

    /// Keeps the values fresh for as long as the server runs, whether anyone
    /// looks or not. Values saved before a restart are first read again when
    /// their own age says so.
    pub async fn collect(self: Arc<Self>) {
        loop {
            // Waits for a refresh that a request has started.
            let only = self.refreshing.clone().lock_owned().await;
            let reviewed = allowed("svk", "physical-flow").is_some();
            if reviewed && !self.cache.lock().await.fresh() {
                self.refresh(only).await;
            } else {
                drop(only);
            }
            let refreshed = self.cache.lock().await.refreshed;
            let age = refreshed.and_then(|at| (Utc::now() - at).to_std().ok());
            // Without a time to go by, a full interval.
            let left = TTL.saturating_sub(age.unwrap_or_default());
            tokio::time::sleep(left.max(std::time::Duration::from_secs(1))).await;
        }
    }

    async fn snapshot(self: Arc<Self>) -> Snapshot {
        if allowed("svk", "physical-flow").is_none() {
            let mut cache = self.cache.lock().await;
            *cache = Cache::default();
            return view(&cache, self.fingrid, false, Utc::now());
        }
        if let Ok(only) = self.refreshing.clone().try_lock_owned()
            && !self.cache.lock().await.fresh()
        {
            // In the background: what is there already is served meanwhile.
            let service = self.clone();
            tokio::spawn(async move { service.refresh(only).await });
        }
        if self.cache.lock().await.refreshed.is_none() {
            let mut read = self.map_read.subscribe();
            let late = tokio::time::timeout(FIRST_WAIT, read.wait_for(|&read| read))
                .await
                .is_err();
            if late {
                // Late sources hold up only the first request, not the next ones.
                self.map_read.send_replace(true);
            }
        }
        let mut cache = self.cache.lock().await;
        // The review may have ended during the wait.
        if allowed("svk", "physical-flow").is_none() {
            *cache = Cache::default();
            return view(&cache, self.fingrid, false, Utc::now());
        }
        view(&cache, self.fingrid, !cache.fresh(), Utc::now())
    }
}

#[derive(Serialize)]
struct SeriesView {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    fallback_starts: Vec<DateTime<Utc>>,
    status: &'static str,
    fetched_at: Option<DateTime<Utc>>,
    source: Option<&'static str>,
    points: Vec<Point>,
}
#[derive(Serialize)]
struct ZoneView {
    id: &'static str,
    price: SeriesView,
    load: SeriesView,
}
/// Maximum bilateral exchange in one interval. Not simultaneously achievable
/// across borders and not additive.
#[derive(Serialize)]
struct Maximum {
    at: DateTime<Utc>,
    a_to_b: Option<f64>,
    b_to_a: Option<f64>,
}
#[derive(Serialize)]
struct BorderView {
    a: &'static str,
    b: &'static str,
    /// Separately published virtual border (SouthWest Link).
    link: Option<&'static str>,
    flow: Option<Flow>,
    flow_source: Option<&'static str>,
    capacity_now: Option<Maximum>,
    capacity_at_flow: Option<Maximum>,
}
#[derive(Serialize)]
struct SourceView {
    id: &'static str,
    attribution: &'static str,
    terms: &'static str,
    source: &'static str,
}
#[derive(Serialize)]
struct Settlement {
    id: &'static str,
    status: &'static str,
    days: Vec<Day>,
}
#[derive(Serialize)]
struct Snapshot {
    refreshing: bool,
    mode: &'static str,
    generated_at: DateTime<Utc>,
    zones: Vec<ZoneView>,
    flow_status: &'static str,
    /// Absent when no Fingrid key is configured.
    fingrid_status: Option<&'static str>,
    capacity_status: &'static str,
    borders: Vec<BorderView>,
    energinet_status: &'static str,
    /// Settled daily consumption per zone, in SE1–SE4 order.
    settlement: Vec<Settlement>,
    monthly_status: &'static str,
    monthly_use: Option<Monthly>,
    sources: Vec<SourceView>,
}

fn maximum(capacity: Option<&Capacity>, at: DateTime<Utc>, a: &str, b: &str) -> Option<Maximum> {
    let (&start, columns) = capacity?.range(..=at).next_back()?;
    // An older interval must not stand in for a missing one.
    if at - start >= Duration::minutes(15) {
        return None;
    }
    let a_to_b = columns.get(&format!("{a}_{b}")).copied();
    let b_to_a = columns.get(&format!("{b}_{a}")).copied();
    (a_to_b.is_some() || b_to_a.is_some()).then_some(Maximum {
        at: start,
        a_to_b,
        b_to_a,
    })
}

fn view(cache: &Cache, fingrid: bool, refreshing: bool, now: DateTime<Utc>) -> Snapshot {
    // Nothing is on its way unless a refresh runs.
    let shown = |status| match status {
        "pending" if !refreshing => "unavailable",
        status => status,
    };
    let mut used: Vec<(&str, &str)> = Vec::new();
    let zones = ZONES
        .iter()
        .enumerate()
        .map(|(i, &id)| {
            let (price, load) = (&cache.price[i], &cache.load[i]);
            let provider = price.data.as_ref().map(|p| match p.provider {
                PriceSource::Rebase => "rebase-entsoe",
                PriceSource::Elpriset => "elprisetjustnu",
            });
            if let Some(p) = provider {
                used.push((p, "day-ahead-price"));
            }
            let fallback_starts = price
                .data
                .as_ref()
                .map(|p| p.fallback_starts.clone())
                .unwrap_or_default();
            if !fallback_starts.is_empty() {
                used.push(("elprisetjustnu", "day-ahead-price"));
            }
            if load.data.is_some() {
                used.push(("rebase-entsoe", "total-load"));
            }
            ZoneView {
                id,
                price: SeriesView {
                    status: shown(price.status()),
                    fetched_at: price.fetched_at,
                    source: provider,
                    fallback_starts,
                    points: price.data.as_ref().map_or(Vec::new(), |p| p.points.clone()),
                },
                load: SeriesView {
                    status: shown(load.status()),
                    fallback_starts: Vec::new(),
                    fetched_at: load.fetched_at,
                    source: load.data.as_ref().map(|_| "rebase-entsoe"),
                    points: load.data.clone().unwrap_or_default(),
                },
            }
        })
        .collect();
    if cache.capacity.data.is_some() {
        used.push(("jao", "nordic-max-exchange"));
    }
    let capacity = cache.capacity.data.as_ref();
    let mut borders = Vec::new();
    for (i, (a, b)) in BORDERS.into_iter().enumerate() {
        // The newer measurement wins; the two publishers are never mixed.
        let read =
            |slot: &Slot<[Option<Flow>; BORDERS.len()]>| slot.data.as_ref().and_then(|f| f[i]);
        // Ties go to the later entry: the neighbour's measurement over Svk's.
        let newest = [
            (read(&cache.flow), "svk"),
            (read(&cache.fingrid), "fingrid"),
            (read(&cache.energinet), "energinet"),
        ]
        .into_iter()
        .filter_map(|(flow, source)| Some((flow?, source)))
        .max_by_key(|(flow, _)| flow.at);
        let (flow, flow_source) = newest.map(|(f, s)| (Some(f), Some(s))).unwrap_or_default();
        if let Some(source) = flow_source {
            used.push((source, "physical-flow"));
        }
        borders.push(BorderView {
            a,
            b,
            link: None,
            flow,
            flow_source,
            capacity_now: maximum(capacity, now, a, b),
            capacity_at_flow: flow.and_then(|f| maximum(capacity, f.at, a, b)),
        });
        if (a, b) == ("SE3", "SE4") {
            borders.push(BorderView {
                a,
                b,
                link: Some("SouthWest Link"),
                flow: None,
                flow_source: None,
                capacity_now: maximum(capacity, now, "SE3SWL", "SE4").map(|mut m| {
                    m.b_to_a = maximum(capacity, now, "SE4", "SE3SWL").and_then(|r| r.a_to_b);
                    m
                }),
                capacity_at_flow: None,
            });
        }
    }
    if cache.settlement.iter().any(|s| s.data.is_some()) {
        used.push(("esett", "settlement-consumption"));
    }
    let settlement = ZONES
        .iter()
        .zip(&cache.settlement)
        .map(|(&id, slot)| Settlement {
            id,
            status: shown(slot.status()),
            days: slot.data.clone().unwrap_or_default(),
        })
        .collect();
    if cache.monthly.data.is_some() {
        used.push(("scb", "monthly-use"));
    }
    used.sort_unstable();
    used.dedup();
    let mut sources: Vec<SourceView> = used
        .into_iter()
        .filter_map(|(provider, series)| {
            allowed(provider, series).map(|credit| SourceView {
                id: match provider {
                    "rebase-entsoe" => "rebase-entsoe",
                    "elprisetjustnu" => "elprisetjustnu",
                    "svk" => "svk",
                    "fingrid" => "fingrid",
                    "energinet" => "energinet",
                    "esett" => "esett",
                    "scb" => "scb",
                    _ => "jao",
                },
                attribution: credit.attribution,
                terms: credit.terms,
                source: credit.source,
            })
        })
        .collect();
    sources.dedup_by_key(|s| s.attribution);
    Snapshot {
        refreshing,
        mode: "private-live",
        generated_at: now,
        zones,
        flow_status: shown(cache.flow.status()),
        fingrid_status: fingrid.then(|| shown(cache.fingrid.status())),
        capacity_status: shown(cache.capacity.status()),
        borders,
        energinet_status: shown(cache.energinet.status()),
        settlement,
        monthly_status: shown(cache.monthly.status()),
        monthly_use: cache.monthly.data.clone(),
        sources,
    }
}

/// Guards against another website reaching a loopback server by DNS rebinding.
pub(super) fn loopback_host(headers: &HeaderMap) -> bool {
    let Some(host) = headers.get(header::HOST).and_then(|h| h.to_str().ok()) else {
        return false;
    };
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    };
    matches!(name, "localhost" | "127.0.0.1" | "::1")
}

async fn live(State(service): State<Arc<Service>>, headers: HeaderMap) -> Response {
    if !loopback_host(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    // A task of its own: a client that disconnects must not cancel the refresh,
    // or every reload would contact all sources again.
    let Ok(snapshot) = tokio::spawn(async move { service.snapshot().await }).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    ([(header::CACHE_CONTROL, "no-store")], Json(snapshot)).into_response()
}

pub fn router(service: Arc<Service>) -> Router {
    Router::new()
        .route("/api/v1/live/se", get(live))
        // Lets the frontend detect the mode without causing upstream requests.
        .route(
            "/api/v1/live/se/available",
            get(|| async { StatusCode::NO_CONTENT }),
        )
        .with_state(service)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use serde_json::{Value, json};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::Semaphore;
    use tower::ServiceExt;

    fn router(service: Service) -> Router {
        super::router(Arc::new(service))
    }

    /// Invented values only. Rebase price fails, so the fallback is used.
    fn fake(calls: Arc<AtomicUsize>) -> Fetch {
        Arc::new(move |url: Url| {
            calls.fetch_add(1, Ordering::SeqCst);
            let now = Utc::now();
            let body = match url.host_str() {
                Some("www.elprisetjustnu.se") => Some(json!([{"EUR_per_kWh":0.042,
                    "time_start":iso(now),"time_end":iso(now + Duration::minutes(15))}])),
                _ => None,
            };
            Box::pin(async move { body.map(|b| serde_json::to_vec(&b).unwrap()) })
        })
    }

    /// The answer once every source has been read and saved.
    async fn get(app: &Router, host: &str) -> (StatusCode, Value) {
        loop {
            let (status, body) = get_now(app, host).await;
            if body["refreshing"] != true {
                return (status, body);
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    async fn get_now(app: &Router, host: &str) -> (StatusCode, Value) {
        let request = Request::get("/api/v1/live/se")
            .header(header::HOST, host)
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    #[tokio::test]
    async fn sources_fail_independently_and_are_cached() {
        let calls = Arc::new(AtomicUsize::new(0));
        let app = router(Service::new(fake(calls.clone())));
        let (status, body) = get(&app, "127.0.0.1:8080").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["mode"], "private-live");
        assert_eq!(body["zones"][0]["price"]["source"], "elprisetjustnu");
        assert_eq!(body["zones"][0]["load"]["status"], "unavailable");
        assert_eq!(body["flow_status"], "unavailable");
        assert!(body["borders"][0]["flow"].is_null());
        let after_first = calls.load(Ordering::SeqCst);
        get(&app, "localhost:8080").await;
        assert_eq!(calls.load(Ordering::SeqCst), after_first);
    }

    #[tokio::test]
    async fn restart_reuses_fresh_data_then_refreshes_once_without_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("live.sqlite");
        let calls = Arc::new(AtomicUsize::new(0));
        let first = router(Service::new(fake(calls.clone())).with_cache(&path).await);
        let (_, before) = get(&first, "localhost").await;
        drop(first);
        let count = calls.load(Ordering::SeqCst);
        let second = router(Service::new(fake(calls.clone())).with_cache(&path).await);
        let (_, after) = get(&second, "localhost").await;
        assert_eq!(before["zones"], after["zones"]);
        assert_eq!(calls.load(Ordering::SeqCst), count);
        drop(second);

        let pool = storage::open(&path).await.unwrap();
        let mut old = storage::load(&pool).await.unwrap();
        old.refreshed = Some(Utc::now() - Duration::minutes(10));
        old.settlement[0].put(
            Some(vec![Day {
                date: Utc::now().date_naive(),
                gwh: 42.0,
            }]),
            Utc::now(),
        );
        storage::save(&pool, &old).await.unwrap();
        pool.close().await;

        let blocked = Arc::new(Semaphore::new(0));
        let gate = blocked.clone();
        let requests = Arc::new(AtomicUsize::new(0));
        let counter = requests.clone();
        let service = Arc::new(
            Service::new(Arc::new(move |url| {
                if url.path().contains("SE-SE1/timeseries/consumption") {
                    counter.fetch_add(1, Ordering::SeqCst);
                }
                let gate = gate.clone();
                Box::pin(async move {
                    gate.acquire().await.unwrap().forget();
                    None
                })
            }))
            .with_cache(&path)
            .await,
        );
        for _ in 0..2 {
            let pending = tokio::time::timeout(
                std::time::Duration::from_secs(2),
                service.clone().snapshot(),
            )
            .await
            .unwrap();
            assert!(pending.refreshing);
            assert!(!pending.zones[0].price.points.is_empty());
        }
        blocked.add_permits(100);
        drop(service.refreshing.lock().await);
        let done = service.clone().snapshot().await;
        assert!(!done.refreshing);
        assert_eq!(requests.load(Ordering::SeqCst), 1);
        assert_eq!(done.zones[0].price.status, "stale");
        assert_eq!(done.settlement[0].status, "ok");
        let persisted = storage::load(service.database.as_ref().unwrap())
            .await
            .unwrap();
        assert_eq!(persisted.price[0].status(), "stale");
        assert_eq!(persisted.price[0].fetched_at, old.price[0].fetched_at);
    }

    #[tokio::test]
    async fn values_are_read_without_a_request_and_fresh_ones_not_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("live.sqlite");
        let start = async || {
            let calls = Arc::new(AtomicUsize::new(0));
            let service = Service::new(fake(calls.clone())).with_cache(&path).await;
            let service = Arc::new(service);
            (calls, service.clone(), tokio::spawn(service.collect()))
        };
        let saved = async |service: &Service| {
            storage::load(service.database.as_ref().unwrap())
                .await
                .unwrap()
        };
        let (calls, service, task) = start().await;
        while saved(&service).await.refreshed.is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        task.abort();
        assert!(calls.load(Ordering::SeqCst) > 0);

        let (calls, service, task) = start().await;
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        task.abort();
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        // Older than the interval: read again, still without a request.
        let mut old = saved(&service).await;
        old.refreshed = Some(Utc::now() - Duration::minutes(6));
        storage::save(service.database.as_ref().unwrap(), &old)
            .await
            .unwrap();
        let (calls, service, task) = start().await;
        while saved(&service).await.refreshed == old.refreshed {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        task.abort();
        assert!(calls.load(Ordering::SeqCst) > 0);
    }

    #[tokio::test]
    async fn damaged_snapshot_is_replaced_and_disabled_fingrid_is_hidden() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("live.sqlite");
        let pool = storage::open(&path).await.unwrap();
        sqlx::query("INSERT INTO private_live_v1 VALUES (1, X'FF')")
            .execute(&pool)
            .await
            .unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let service = Service::new(fake(calls.clone())).with_cache(&path).await;
        get(&router(service), "localhost").await;
        let mut saved = storage::load(&pool).await.unwrap();
        assert_eq!(saved.price[0].status(), "ok");
        let mut flows = [None; BORDERS.len()];
        flows[0] = Some(Flow {
            at: Utc::now(),
            mw: 123.0,
        });
        saved.fingrid.put(Some(flows), Utc::now());
        storage::save(&pool, &saved).await.unwrap();
        let service = Service::new(fake(calls)).with_cache(&path).await;
        let snapshot = Arc::new(service).snapshot().await;
        assert!(snapshot.borders[0].flow.is_none());
        assert!(snapshot.fingrid_status.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_source_does_not_hold_up_the_first_map() {
        async fn first(slow: &'static str) -> (Value, std::time::Duration, Router, Arc<Semaphore>) {
            let gate = Arc::new(Semaphore::new(0));
            let (other, held) = (fake(Arc::default()), gate.clone());
            let app = router(Service::new(Arc::new(move |url: Url| {
                if url.host_str() != Some(slow) {
                    return other(url);
                }
                let held = held.clone();
                Box::pin(async move {
                    held.acquire().await.unwrap().forget();
                    None
                })
            })));
            let started = tokio::time::Instant::now();
            let (_, body) = get_now(&app, "localhost").await;
            assert_eq!(body["refreshing"], true);
            assert_eq!(body["zones"][3]["price"]["points"][0]["value"], 42.0);
            (body, started.elapsed(), app, gate)
        }
        // Not on the map: not waited for at all.
        let (body, waited, ..) = first("statistikdatabasen.scb.se").await;
        assert_eq!(body["monthly_status"], "pending");
        assert!(waited < FIRST_WAIT);

        // On the map: waited for, but not longer than the limit.
        let (body, waited, app, gate) = first("publicationtool.jao.eu").await;
        assert_eq!(body["capacity_status"], "pending");
        assert!(waited >= FIRST_WAIT);
        let again = tokio::time::Instant::now();
        let (_, body) = get_now(&app, "localhost").await;
        assert_eq!(body["capacity_status"], "pending");
        assert!(again.elapsed() < FIRST_WAIT);
        gate.add_permits(1);
        let (_, done) = get(&app, "localhost").await;
        assert_eq!(done["capacity_status"], "unavailable");
    }

    #[tokio::test]
    async fn foreign_host_is_refused_without_upstream_calls() {
        let calls = Arc::new(AtomicUsize::new(0));
        let app = router(Service::new(fake(calls.clone())));
        for host in ["attacker.example", "127.0.0.1.attacker.example:8080"] {
            assert_eq!(get(&app, host).await.0, StatusCode::FORBIDDEN);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_disconnected_client_does_not_restart_the_refresh() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let app = router(Service::new(Arc::new(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
            Box::pin(async {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                None
            })
        })));
        let abandoned = std::time::Duration::from_millis(20);
        assert!(
            tokio::time::timeout(abandoned, get(&app, "localhost"))
                .await
                .is_err()
        );
        get(&app, "localhost").await;
        let after_two = calls.load(Ordering::SeqCst);
        get(&app, "localhost").await;
        assert_eq!(calls.load(Ordering::SeqCst), after_two);
        // The second request reused the first refresh instead of repeating it.
        let fresh = Arc::new(AtomicUsize::new(0));
        let counted = fresh.clone();
        let once = router(Service::new(Arc::new(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { None })
        })));
        get(&once, "localhost").await;
        assert_eq!(after_two, fresh.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn fingrid_is_only_read_with_a_key_and_the_newer_flow_wins() {
        let fetch: Fetch = Arc::new(|url: Url| {
            let body = match url.host_str() {
                Some("data.svk.se") => Some(json!({"success":true,"result":{"records":[
                    {"from_bidding_zone":"SE1","to_bidding_zone":"FI","start_time_utc":"2025-01-01T00:00:00","power_unit":"MW","power":1.0},
                    {"from_bidding_zone":"SE3","to_bidding_zone":"FI","start_time_utc":"2025-01-01T01:00:00","power_unit":"MW","power":2.0},
                ]}})),
                Some("data.fingrid.fi") => Some(json!({"data":[
                    {"datasetId":60,"startTime":"2025-01-01T00:30:00.000Z","value":-30.0},
                    {"datasetId":61,"startTime":"2025-01-01T00:30:00.000Z","value":-40.0},
                ]})),
                _ => None,
            };
            Box::pin(async move { body.map(|b| serde_json::to_vec(&b).unwrap()) })
        });
        let without = router(Service::new(fetch.clone()));
        let (_, body) = get(&without, "localhost").await;
        assert!(body["fingrid_status"].is_null());

        let with = router(Service::new(fetch).with_fingrid());
        let (_, body) = get(&with, "localhost").await;
        assert_eq!(body["fingrid_status"], "ok");
        let border = |b: &str| {
            body["borders"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["b"] == "FI" && x["a"] == b)
                .unwrap()
                .clone()
        };
        assert_eq!(border("SE1")["flow_source"], "fingrid");
        assert_eq!(border("SE1")["flow"]["mw"], 30.0);
        assert_eq!(border("SE3")["flow_source"], "svk");
        assert_eq!(border("SE3")["flow"]["mw"], 2.0);
    }

    #[tokio::test]
    async fn outdated_rebase_prices_do_not_hide_the_fallback() {
        let other = fake(Arc::new(AtomicUsize::new(0)));
        let app = router(Service::new(Arc::new(move |url: Url| {
            if url.host_str() != Some("grid.rebase.energy") || !url.path().contains(PRICE) {
                return other(url);
            }
            let entity = url.path().split('/').nth(4).unwrap().to_owned();
            let body = json!({"entity":entity,"name":PRICE,"provider":"entsoe",
                "unit":"EUR/MWh","resolution":"PT15M",
                "points":[{"valid_time":iso(Utc::now() - Duration::days(1)),"value":1.0}]});
            Box::pin(async move { Some(serde_json::to_vec(&body).unwrap()) })
        })));
        let (_, body) = get(&app, "localhost").await;
        let price = &body["zones"][0]["price"];
        assert_eq!(price["points"][0]["value"], 1.0);
        assert_eq!(price["points"][1]["value"], 42.0);
        assert_eq!(price["fallback_starts"][0], price["points"][1]["start"]);
        assert_eq!(price["points"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn merged_prices_keep_primary_intervals_and_fill_only_uncovered_gaps() {
        let start = Utc::now();
        let point = |minute, length, value| Point {
            start: start + Duration::minutes(minute),
            end: start + Duration::minutes(minute + length),
            value,
        };
        let merged = Price::merge(
            vec![point(0, 15, -1.0), point(30, 15, 3.0)],
            vec![point(0, 60, 99.0), point(15, 15, 0.0), point(30, 15, 99.0)],
            start + Duration::minutes(15),
        )
        .unwrap();
        assert_eq!(
            merged.points.iter().map(|p| p.value).collect::<Vec<_>>(),
            [-1.0, 0.0, 3.0]
        );
        assert_eq!(merged.fallback_starts, [start + Duration::minutes(15)]);
    }

    #[test]
    fn capacity_is_matched_to_its_own_interval() {
        let at: DateTime<Utc> = "2025-01-01T00:00:00Z".parse().unwrap();
        let capacity: Capacity = [(at, [("SE1_SE2".to_owned(), 5.0)].into_iter().collect())].into();
        let found = maximum(Some(&capacity), at + Duration::minutes(14), "SE1", "SE2").unwrap();
        assert_eq!((found.a_to_b, found.b_to_a), (Some(5.0), None));
        assert!(maximum(Some(&capacity), at + Duration::minutes(15), "SE1", "SE2").is_none());
    }
}
