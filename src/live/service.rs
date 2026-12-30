//! Fetching, storing and the single read route of the private view.
use super::europe::{border, zone_id};
use super::mix::month;
use super::parse::{self, BORDERS, Day, Flow, Flows, Monthly};
use super::reach::{Failure, REACH};
use crate::rights::{
    Confidential, Credit, Operation, PRIVATE_LIVE_EUROPE_SCOPE, PRIVATE_LIVE_SCOPE, RightsKey,
    Viewer, private_live_registry,
};
use crate::store::{Answer, Area, Fetched, Key, Measure, Store, Value as Point};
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
use serde::Serialize;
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
const ELPRISET: &str = "www.elprisetjustnu.se";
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
    async fn read(client: &Client, request: reqwest::Request) -> Result<Vec<u8>, Failure> {
        let failure = |error| Failure::of(&error);
        let mut response = client.execute(request).await.map_err(failure)?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(Failure::Status(response.status().as_u16()));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(failure)? {
            if body.len() + chunk.len() > MAX_BODY {
                return Err(Failure::TooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }
    let (client, request) = request.build_split();
    let request = request.ok()?;
    let host = request.url().host_str()?.to_owned();
    let body = read(&client, request).await;
    REACH.log(&host, reached(&host, &body));
    body.ok()
}

/// What a request says of its source.
fn reached(host: &str, body: &Result<Vec<u8>, Failure>) -> Result<(), Failure> {
    match body {
        // A day whose prices are not out yet has no file.
        Err(Failure::Status(404)) if host == ELPRISET => Ok(()),
        Err(failure) => Err(*failure),
        Ok(_) => Ok(()),
    }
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
    /// `data` counts from the first successful read on.
    fn new(read: Option<Fetched>, data: impl FnOnce() -> Option<T>) -> Self {
        let fetched_at = read.and_then(|r| r.succeeded);
        Self {
            data: fetched_at.and_then(|_| data()),
            fetched_at,
            failed: read.is_some_and(|r| r.failed),
        }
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

struct Price {
    provider: PriceSource,
    fallback_starts: Vec<DateTime<Utc>>,
    points: Vec<Point>,
}

#[derive(Clone, Copy)]
enum PriceSource {
    Rebase,
    Elpriset,
}

impl Price {
    fn merge(mut points: Vec<Point>, fallback: Vec<Point>) -> Option<Self> {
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
        (!points.is_empty()).then_some(Self {
            provider,
            points,
            fallback_starts,
        })
    }
}

type Capacity = BTreeMap<DateTime<Utc>, BTreeMap<String, f64>>;

/// What the view shows, as read from the database.
#[derive(Default)]
struct Cache {
    price: [Slot<Price>; 4],
    load: [Slot<Vec<Point>>; 4],
    flow: Slot<[Option<Flow>; BORDERS.len()]>,
    fingrid: Slot<[Option<Flow>; BORDERS.len()]>,
    energinet: Slot<[Option<Flow>; BORDERS.len()]>,
    /// What the Europe overview has read of the same borders, by source.
    overview: Vec<(&'static str, [Option<Flow>; BORDERS.len()])>,
    settlement: [Slot<Vec<Day>>; 4],
    capacity: Slot<Capacity>,
    monthly: Slot<Monthly>,
}

/// Names of the reads in the database, some with a source or zone added.
const REFRESH: &str = "se/refresh";
const PRICES: &str = "se/price";
const LOADS: &str = "se/load";
const FLOWS: &str = "se/flow";
/// The overview's sources of flows. Of two for the same time the later is shown.
const OVERVIEW: [&str; 2] = ["rebase-entsoe", "entsoe"];
/// Older flows are not shown as the latest. Svenska kraftnät's come hours late.
const FLOW_HOURS: i64 = 24;
const CAPACITY: &str = "se/capacity";
/// The same month last year too.
const MONTHS: usize = 13;
const SETTLEMENT: &str = "se/settlement";
const MONTHLY: &str = "se/monthly";
const CATCH_UP_DAYS: i64 = 7;
/// Settled days shown, and reached on the first read.
const SETTLED_DAYS: i64 = 90;
/// Later reads reach this far, for days settled since and revisions.
const SETTLED_AGAIN_DAYS: i64 = 10;

fn zone(name: &str) -> Area {
    Area::Zone(zone_id(name).expect("Swedish zones are on the map").into())
}
fn key(measure: Measure, area: Area, source: &'static str, unit: &'static str) -> Key {
    Key {
        measure,
        area,
        variant: String::new(),
        source,
        unit,
    }
}

pub struct Service {
    fetch: Fetch,
    fingrid: bool,
    store: Store,
    refreshing: Arc<Mutex<()>>,
    /// How long the first answer may wait.
    first_wait: std::time::Duration,
    /// Set when every source on the map has answered or failed once, or the
    /// first request has waited long enough for them.
    map_read: watch::Sender<bool>,
}

fn allowed(provider: &str, series: &str) -> Option<Credit> {
    allowed_in(PRIVATE_LIVE_SCOPE, provider, series)
}

/// The overview's flows keep the grant that they were read under.
fn overview_credit(source: &str) -> Option<Credit> {
    allowed_in(PRIVATE_LIVE_EUROPE_SCOPE, source, "physical-flow")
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

/// The start of a Swedish market day.
pub(super) fn midnight(date: NaiveDate) -> DateTime<Utc> {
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

impl Service {
    pub(crate) fn new(fetch: Fetch, store: Store) -> Self {
        Self {
            fetch,
            fingrid: false,
            store,
            refreshing: Arc::default(),
            first_wait: FIRST_WAIT,
            map_read: watch::Sender::new(false),
        }
    }
    /// Also read Fingrid. `fetch` must then authenticate to data.fingrid.fi.
    pub fn with_fingrid(mut self) -> Self {
        self.fingrid = true;
        self
    }

    async fn grid(&self, series: &str, zone: &str, name: &str, unit: &str) -> Option<Vec<Point>> {
        allowed("rebase-entsoe", series)?;
        let now = Utc::now();
        let (from, to) = window(now);
        let kind = if series == "total-load" {
            LOADS.to_owned()
        } else {
            format!("{PRICES}/rebase-entsoe")
        };
        let from = self.since(&format!("{kind}/{zone}"), now - from).await;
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

    /// The days that `primary` does not cover; the outer `None` says that it
    /// covers them all.
    async fn elpriset(&self, zone: &str, primary: &[Point]) -> Option<Option<Vec<Point>>> {
        if allowed("elprisetjustnu", "day-ahead-price").is_none() {
            return Some(None);
        }
        let now = Utc::now();
        let today = now.with_timezone(&Stockholm).date_naive();
        let (mut points, mut needed) = (Vec::new(), false);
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
            needed = true;
            let path = format!(
                "https://{ELPRISET}/api/v1/prices/{}_{zone}.json",
                date.format("%Y/%m-%d")
            );
            if let Some(body) = (self.fetch)(url(&path, &[])).await
                && let Ok(day) = parse::elpriset(&body)
            {
                points.extend(day);
            }
        }
        needed.then(|| (!points.is_empty()).then_some(points))
    }

    /// Both sources of a zone's price, the second for what the first lacks.
    async fn price(&self, zone: &str) {
        let read = |answer: Option<Vec<Point>>, source| async move {
            let series = answer.map(|points| {
                let area = self::zone(zone);
                let key = key(Measure::DayAheadPrice, area, source, "EUR/MWh");
                vec![(key, points)]
            });
            self.keep(&format!("{PRICES}/{source}/{zone}"), series)
                .await;
        };
        let primary = self.grid("day-ahead-price", zone, PRICE, "EUR/MWh").await;
        let points = primary.clone().unwrap_or_default();
        read(primary, "rebase-entsoe").await;
        if let Some(fallback) = self.elpriset(zone, &points).await {
            read(fallback, "elprisetjustnu").await;
        }
    }

    async fn load(&self, zone: &str) {
        let points = self.grid("total-load", zone, LOAD, "MW").await;
        let series = points.map(|points| {
            let key = key(Measure::Load, self::zone(zone), "rebase-entsoe", "MW");
            vec![(key, points)]
        });
        self.keep(&format!("{LOADS}/{zone}"), series).await;
    }

    async fn measured(&self, source: &'static str, minutes: i64, flows: Option<Flows>) {
        let series = flows.map(|flows| {
            let of = |((a, b), points): (_, BTreeMap<DateTime<Utc>, f64>)| {
                let (area, sign) = border(a, b).expect("Swedish borders are on the map");
                let step = Duration::minutes(minutes);
                let points = points.into_iter();
                (
                    key(Measure::PhysicalFlow, area, source, "MW"),
                    points
                        .map(|(at, mw)| Point::new(at, at + step, sign * mw))
                        .collect(),
                )
            };
            flows.into_iter().map(of).collect()
        });
        self.keep(&format!("{FLOWS}/{source}"), series).await;
    }

    async fn flows(&self) -> Option<Flows> {
        allowed("svk", "physical-flow")?;
        // Newest first, about 1300 a day, so the fewer reach 18 hours back.
        let since = self.since(&format!("{FLOWS}/svk"), Duration::zero()).await;
        let behind = Utc::now() - since > Duration::hours(16);
        let limit = if behind { "10000" } else { "1000" };
        let body = (self.fetch)(url(
            "https://data.svk.se/api/3/action/datastore_search",
            &[
                ("resource_id", SVK_RESOURCE),
                ("limit", limit),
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
        let since = self
            .since(&format!("{FLOWS}/fingrid"), Duration::hours(12))
            .await;
        let body = (self.fetch)(url(
            "https://data.fingrid.fi/api/data",
            &[
                ("datasets", "60,61"),
                ("startTime", &iso(since)),
                ("endTime", &iso(now)),
                ("format", "json"),
                ("pageSize", "2000"),
            ],
        ))
        .await?;
        parse::fingrid(&body).ok().filter(|f| !f.is_empty())
    }

    /// Fresher preliminary flows on the Danish borders.
    async fn energinet_flows(&self) -> Option<Flows> {
        allowed("energinet", "physical-flow")?;
        let since = self
            .since(&format!("{FLOWS}/energinet"), Duration::hours(6))
            .await;
        let start = since.format("%Y-%m-%dT%H:%M").to_string();
        let body = (self.fetch)(url(
            "https://api.energidataservice.dk/dataset/ElectricityProdex5MinRealtime",
            &[
                ("start", &start),
                ("timezone", "UTC"),
                ("columns", "Minutes5UTC,PriceArea,ExchangeSweden"),
                ("sort", "Minutes5UTC desc"),
                ("limit", "5000"),
            ],
        ))
        .await?;
        parse::energinet(&body).ok().filter(|f| !f.is_empty())
    }

    /// Daily settled consumption. Settlement trails delivery by some days.
    async fn settlement(&self, zone: &str) {
        let job = format!("{SETTLEMENT}/{zone}");
        let read = self.read_of(&job).await;
        if !Fetched::due(read, Utc::now(), Duration::hours(1), Duration::zero()) {
            return;
        }
        let today = Utc::now().with_timezone(&Stockholm).date_naive();
        let from = match read.and_then(|r| r.covered) {
            // Also the days that the server was stopped.
            Some((_, until)) => {
                let until = until.with_timezone(&Stockholm).date_naive();
                until.min(today) - Duration::days(SETTLED_AGAIN_DAYS)
            }
            None => today - Duration::days(SETTLED_DAYS),
        };
        let from = midnight(from.max(today - Duration::days(SETTLED_DAYS)));
        let days = self.settled(zone, from, midnight(today)).await;
        let series = days.map(|days| {
            let next = |day: &Day| midnight(day.date + Duration::days(1));
            let days = days.iter();
            let points = days.map(|d| Point::new(midnight(d.date), next(d), d.gwh));
            let area = self::zone(zone);
            let key = key(Measure::DailyConsumption, area, "esett", "GWh");
            vec![(key, points.collect())]
        });
        let covers = Some((from, midnight(today)));
        self.keep_all(&job, series, covers).await;
    }

    async fn settled(
        &self,
        zone: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Option<Vec<Day>> {
        allowed("esett", "settlement-consumption")?;
        let code = ZONES.iter().position(|z| *z == zone).map(|i| ZONE_EIC[i])?;
        let stamp = |at: DateTime<Utc>| at.format("%Y-%m-%dT%H:%M:%S.000Z").to_string();
        let body = (self.fetch)(url(
            "https://api.opendata.esett.com/EXP15/Consumption",
            &[("start", &stamp(from)), ("end", &stamp(to)), ("mba", code)],
        ))
        .await?;
        parse::esett(&body, zone).ok().filter(|d| !d.is_empty())
    }

    async fn capacity(&self) {
        let rows = self.maxima().await;
        let series = rows.map(|rows| {
            let mut borders: BTreeMap<Area, Vec<Point>> = BTreeMap::new();
            for (at, columns) in rows {
                for (pair, mw) in columns {
                    let ends = pair.split_once('_');
                    let ids = ends.and_then(|(a, b)| zone_id(a).zip(zone_id(b)));
                    if let Some((a, b)) = ids {
                        let point = Point::new(at, at + Duration::minutes(15), mw);
                        let border = Area::Border(a.to_owned(), b.to_owned());
                        borders.entry(border).or_default().push(point);
                    }
                }
            }
            let series = borders.into_iter().map(|(area, points)| {
                let key = Key {
                    variant: "nordic".to_owned(),
                    ..key(Measure::TransferCapacity, area, "jao", "MW")
                };
                (key, points)
            });
            series.collect()
        });
        self.keep(CAPACITY, series).await;
    }

    async fn maxima(&self) -> Option<Capacity> {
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

    async fn monthly(&self) {
        let read = self.read_of(MONTHLY).await;
        if !Fetched::due(read, Utc::now(), Duration::days(1), Duration::zero()) {
            return;
        }
        let series = self.published().await.map(|monthly| {
            let of = |(name, gwh): (&&str, &Vec<Option<f64>>)| {
                let points = monthly.months.iter().zip(gwh).filter_map(|(label, gwh)| {
                    let first = format!("{}-01", label.replace('M', "-"));
                    let (start, end) = month(first.parse().ok()?)?;
                    Some(Point::new(start, end, (*gwh)?))
                });
                let area = self::zone(name);
                let key = key(Measure::MonthlyConsumption, area, "scb", "GWh");
                (key, points.collect())
            };
            ZONES.iter().zip(&monthly.gwh).map(of).collect()
        });
        self.keep(MONTHLY, series).await;
    }

    async fn published(&self) -> Option<Monthly> {
        allowed("scb", "monthly-use")?;
        let body = (self.fetch)(url(
            "https://statistikdatabasen.scb.se/api/v2/tables/TAB78/data",
            &[
                ("lang", "sv"),
                ("outputFormat", "json-stat2"),
                ("valueCodes[ProdAnv]", "Användning"),
                ("valueCodes[Elomrade]", "*"),
                ("valueCodes[ContentsCode]", "00000023"),
                ("valueCodes[Tid]", &format!("top({MONTHS})")),
            ],
        ))
        .await?;
        parse::scb(&body).ok()
    }

    /// Each source's values are stored as soon as it answers, so that a slow one
    /// holds up nothing else.
    async fn keep(&self, job: &str, series: Option<Vec<(Key, Vec<Point>)>>) {
        // Up to the last value, because what came late is still to be read.
        let values = series.iter().flatten().flat_map(|(_, values)| values);
        let start = values.clone().map(|v| v.start).min();
        let covers = start.zip(values.map(|v| v.end).max());
        self.keep_all(job, series, covers).await;
    }

    async fn keep_all(
        &self,
        job: &str,
        series: Option<Vec<(Key, Vec<Point>)>>,
        covers: Option<(DateTime<Utc>, DateTime<Utc>)>,
    ) {
        let now = Utc::now();
        match series {
            Some(series) => {
                let answer = Answer {
                    covers,
                    ..Answer::new(job, series)
                };
                self.store.save(answer, now).await;
            }
            None => self.store.save_failure(job, now).await,
        }
    }

    /// Where to read from: over what was missed since the last read, a week at
    /// most and the first time, and at least the `usual` time back.
    async fn since(&self, job: &str, usual: Duration) -> DateTime<Utc> {
        let now = Utc::now();
        let most = Duration::days(CATCH_UP_DAYS);
        let missed = match self.read_of(job).await.and_then(|r| r.covered) {
            Some((_, until)) => now - until + Duration::hours(1),
            None => most,
        };
        now - missed.max(usual).min(most)
    }

    async fn read_of(&self, job: &str) -> Option<Fetched> {
        self.store.fetched(job).await.unwrap_or_else(|error| {
            eprintln!("Cannot read from the database: {error}");
            // As a failure just now, so that the sources are not asked at once.
            Some(Fetched {
                attempted: Utc::now(),
                succeeded: None,
                failed: true,
                covered: None,
            })
        })
    }

    async fn refresh_map(&self) {
        tokio::join!(
            join_all(ZONES.map(|zone| self.price(zone))),
            join_all(ZONES.map(|zone| self.load(zone))),
            async { self.measured("svk", 15, self.flows().await).await },
            async {
                if self.fingrid {
                    self.measured("fingrid", 15, self.fingrid_flows().await)
                        .await;
                }
            },
            async {
                self.measured("energinet", 5, self.energinet_flows().await)
                    .await;
            },
            self.capacity(),
        );
        self.map_read.send_replace(true);
    }

    async fn refresh_history(&self) {
        let zones = join_all(ZONES.map(|zone| self.settlement(zone)));
        tokio::join!(zones, self.monthly());
    }

    /// `_only` keeps a second refresh from starting until this one is saved.
    async fn refresh(&self, _only: OwnedMutexGuard<()>) {
        tokio::join!(self.refresh_map(), self.refresh_history());
        self.keep(REFRESH, Some(Vec::new())).await;
    }

    /// When the latest refresh was done.
    async fn refreshed(&self) -> Option<DateTime<Utc>> {
        self.read_of(REFRESH).await.map(|r| r.attempted)
    }

    async fn fresh(&self) -> bool {
        let age = self.refreshed().await.map(|at| (Utc::now() - at).to_std());
        age.is_some_and(|age| age.is_ok_and(|age| age < TTL))
    }

    /// The values that the view shows. Intervals keep the time they are for, so
    /// what is missing or late stays so.
    async fn stored(&self, now: DateTime<Utc>) -> Result<Cache, sqlx::Error> {
        let store = &self.store;
        let (from, to) = window(now);
        let mut cache = Cache::default();
        for (i, name) in ZONES.into_iter().enumerate() {
            let area = zone(name);
            let mut prices = store.read(Measure::DayAheadPrice, &area, from, to).await?;
            let mut of = |source: &str| {
                let own = prices.iter_mut().find(|s| s.source == source);
                own.map(|s| std::mem::take(&mut s.values))
                    .unwrap_or_default()
            };
            let price = Price::merge(of("rebase-entsoe"), of("elprisetjustnu"));
            let job = |source| format!("{PRICES}/{source}/{name}");
            let first = store.fetched(&job("rebase-entsoe")).await?;
            let second = store.fetched(&job("elprisetjustnu")).await?;
            cache.price[i] = price_slot(price, first, second, now);

            let read = store.fetched(&format!("{LOADS}/{name}")).await?;
            let load = store.read(Measure::Load, &area, from, to).await?;
            let own = load.into_iter().find(|s| s.source == "rebase-entsoe");
            cache.load[i] = Slot::new(read, || own.map(|s| s.values));

            let read = store.fetched(&format!("{SETTLEMENT}/{name}")).await?;
            let since = now - Duration::days(SETTLED_DAYS);
            let days = store
                .read(Measure::DailyConsumption, &area, since, now)
                .await?;
            let own = days.into_iter().find(|s| s.source == "esett");
            let day = |v: &Point| Day {
                date: v.start.with_timezone(&Stockholm).date_naive(),
                gwh: v.value,
            };
            cache.settlement[i] =
                Slot::new(read, || own.map(|s| s.values.iter().map(day).collect()));
        }

        let mut latest: BTreeMap<String, [Option<Flow>; BORDERS.len()]> = BTreeMap::new();
        for (i, (a, b)) in BORDERS.into_iter().enumerate() {
            let (area, sign) = border(a, b).expect("Swedish borders are on the map");
            let since = now - Duration::hours(FLOW_HOURS);
            for series in store.read(Measure::PhysicalFlow, &area, since, now).await? {
                let flow = series.values.last().map(|v| Flow {
                    at: v.start,
                    mw: sign * v.value,
                });
                latest.entry(series.source).or_default()[i] = flow;
            }
        }
        let mut flows = async |source: &str| {
            let read = store.fetched(&format!("{FLOWS}/{source}")).await?;
            Ok::<_, sqlx::Error>(Slot::new(read, || latest.remove(source)))
        };
        cache.flow = flows("svk").await?;
        if self.fingrid {
            cache.fingrid = flows("fingrid").await?;
        }
        cache.energinet = flows("energinet").await?;
        cache.overview = OVERVIEW
            .into_iter()
            .filter(|source| overview_credit(source).is_some())
            .filter_map(|source| Some((source, latest.remove(source)?)))
            .collect();

        let mut capacity = Capacity::new();
        let ends = BORDERS.into_iter().chain([("SE3SWL", "SE4")]);
        for (a, b) in ends.flat_map(|(a, b)| [(a, b), (b, a)]) {
            let ids = zone_id(a).zip(zone_id(b));
            let (from_id, to_id) = ids.expect("Swedish borders are on the map");
            let area = Area::Border(from_id.to_owned(), to_id.to_owned());
            // Far enough back for the delayed flows.
            let since = now - Duration::days(1);
            let found = store
                .read(Measure::TransferCapacity, &area, since, now)
                .await?;
            let own = found.into_iter().find(|s| s.source == "jao");
            for v in own.into_iter().flat_map(|s| s.values) {
                let columns = capacity.entry(v.start).or_default();
                columns.insert(format!("{a}_{b}"), v.value);
            }
        }
        let read = store.fetched(CAPACITY).await?;
        cache.capacity = Slot::new(read, || Some(capacity));

        let mut months: BTreeMap<String, [Option<f64>; 4]> = BTreeMap::new();
        for (i, name) in ZONES.into_iter().enumerate() {
            let since = now - Duration::days(500);
            let found = store
                .read(Measure::MonthlyConsumption, &zone(name), since, now)
                .await?;
            for v in found.iter().flat_map(|s| &s.values) {
                let label = v.start.with_timezone(&Stockholm).format("%YM%m");
                months.entry(label.to_string()).or_default()[i] = Some(v.value);
            }
        }
        let read = store.fetched(MONTHLY).await?;
        cache.monthly = Slot::new(read, || {
            let mut monthly = Monthly::default();
            let skipped = months.len().saturating_sub(MONTHS);
            for (label, gwh) in months.into_iter().skip(skipped) {
                monthly.months.push(label);
                for (all, value) in monthly.gwh.iter_mut().zip(gwh) {
                    all.push(value);
                }
            }
            (!monthly.months.is_empty()).then_some(monthly)
        });
        Ok(cache)
    }

    /// Keeps the values fresh for as long as the server runs, whether anyone
    /// looks or not. Values saved before a restart are first read again when
    /// their own age says so.
    pub async fn collect(self: Arc<Self>) {
        loop {
            // Waits for a refresh that a request has started.
            let only = self.refreshing.clone().lock_owned().await;
            let reviewed = allowed("svk", "physical-flow").is_some();
            if reviewed && !self.fresh().await {
                self.refresh(only).await;
            } else {
                drop(only);
            }
            let refreshed = self.refreshed().await;
            let age = refreshed.and_then(|at| (Utc::now() - at).to_std().ok());
            // Without a time to go by, a full interval.
            let left = TTL.saturating_sub(age.unwrap_or_default());
            tokio::time::sleep(left.max(std::time::Duration::from_secs(1))).await;
        }
    }

    /// The view of what is stored; nothing once the review has ended.
    async fn shown(&self, refreshing: bool) -> Snapshot {
        let now = Utc::now();
        if allowed("svk", "physical-flow").is_none() {
            return view(&Cache::default(), self.fingrid, false, now);
        }
        let cache = self.stored(now).await.unwrap_or_else(|error| {
            eprintln!("Cannot read from the database: {error}");
            Cache::default()
        });
        view(&cache, self.fingrid, refreshing, now)
    }

    async fn snapshot(self: Arc<Self>) -> Snapshot {
        if allowed("svk", "physical-flow").is_none() {
            return self.shown(false).await;
        }
        if let Ok(only) = self.refreshing.clone().try_lock_owned()
            && !self.fresh().await
        {
            // In the background: what is there already is served meanwhile.
            let service = self.clone();
            tokio::spawn(async move { service.refresh(only).await });
        }
        if self.refreshed().await.is_none() {
            let mut read = self.map_read.subscribe();
            let late = tokio::time::timeout(self.first_wait, read.wait_for(|&read| read))
                .await
                .is_err();
            if late {
                // Late sources hold up only the first request, not the next ones.
                self.map_read.send_replace(true);
            }
        }
        let refreshing = !self.fresh().await;
        self.shown(refreshing).await
    }
}

/// The price of a zone has two sources, so it fails only when neither gives one
/// for now.
fn price_slot(
    price: Option<Price>,
    first: Option<Fetched>,
    second: Option<Fetched>,
    now: DateTime<Utc>,
) -> Slot<Price> {
    let tried: Vec<Fetched> = first.into_iter().chain(second).collect();
    let current = price.as_ref().is_some_and(|price| {
        let mut points = price.points.iter();
        points.any(|p| p.start <= now && now < p.end)
    });
    Slot {
        failed: !tried.is_empty() && (!current || tried.iter().all(|r| r.failed)),
        fetched_at: tried.iter().filter_map(|r| r.succeeded).max(),
        data: price,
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
        // The newest measurement wins, whole: publishers are never mixed.
        let read =
            |slot: &Slot<[Option<Flow>; BORDERS.len()]>| slot.data.as_ref().and_then(|f| f[i]);
        // Ties go to the later entry: an operator's own over ENTSO-E's, and the
        // neighbour's over Svk's.
        let operators = [
            (read(&cache.flow), "svk"),
            (read(&cache.fingrid), "fingrid"),
            (read(&cache.energinet), "energinet"),
        ];
        let overview = cache
            .overview
            .iter()
            .map(|&(source, flows)| (flows[i], source));
        let newest = overview
            .chain(operators)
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
            let credit = match series {
                "physical-flow" if OVERVIEW.contains(&provider) => overview_credit(provider),
                _ => allowed(provider, series),
            };
            credit.map(|credit| SourceView {
                id: match provider {
                    "entsoe" => "entsoe",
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

    async fn service(fetch: Fetch) -> Service {
        Service::new(fetch, Store::in_memory().await.unwrap())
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
        let app = router(service(fake(calls.clone())).await);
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
        let calls = Arc::new(AtomicUsize::new(0));
        let first = service(fake(calls.clone())).await;
        let store = first.store.clone();
        let (_, before) = get(&router(first), "localhost").await;
        let count = calls.load(Ordering::SeqCst);
        let second = router(Service::new(fake(calls.clone()), store.clone()));
        let (_, after) = get(&second, "localhost").await;
        assert_eq!(before["zones"], after["zones"]);
        assert_eq!(calls.load(Ordering::SeqCst), count);

        store.age(Duration::minutes(10)).await;
        let day = midnight(Utc::now().with_timezone(&Stockholm).date_naive());
        let settled = Point::new(day - Duration::days(3), day - Duration::days(2), 42.0);
        let of = key(Measure::DailyConsumption, zone("SE1"), "esett", "GWh");
        let job = format!("{SETTLEMENT}/SE1");
        let answer = Answer::new(&job, vec![(of, vec![settled])]);
        store.save(answer, Utc::now()).await;

        let blocked = Arc::new(Semaphore::new(0));
        let gate = blocked.clone();
        let requests = Arc::new(AtomicUsize::new(0));
        let counter = requests.clone();
        let fetch: Fetch = Arc::new(move |url: Url| {
            if url.path().contains("SE-SE1/timeseries/consumption") {
                counter.fetch_add(1, Ordering::SeqCst);
            }
            let gate = gate.clone();
            Box::pin(async move {
                gate.acquire().await.unwrap().forget();
                None
            })
        });
        let service = Arc::new(Service::new(fetch, store));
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
        assert_eq!(done.settlement[0].days[0].gwh, 42.0);
        // Still when it was last read, not when it was last tried.
        let read = done.zones[0].price.fetched_at.unwrap();
        assert!(Utc::now() - read >= Duration::minutes(10));
    }

    #[tokio::test]
    async fn values_are_read_without_a_request_and_fresh_ones_not_again() {
        let store = Store::in_memory().await.unwrap();
        let start = || {
            let calls = Arc::new(AtomicUsize::new(0));
            let service = Arc::new(Service::new(fake(calls.clone()), store.clone()));
            (calls, service.clone(), tokio::spawn(service.collect()))
        };
        let wait = std::time::Duration::from_millis(5);
        let (calls, service, task) = start();
        while !service.fresh().await {
            tokio::time::sleep(wait).await;
        }
        task.abort();
        assert!(calls.load(Ordering::SeqCst) > 0);

        let (calls, _, task) = start();
        tokio::time::sleep(wait * 20).await;
        task.abort();
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        // Older than the interval: read again, still without a request.
        store.age(Duration::minutes(6)).await;
        let (calls, service, task) = start();
        while !service.fresh().await {
            tokio::time::sleep(wait).await;
        }
        task.abort();
        assert!(calls.load(Ordering::SeqCst) > 0);
    }

    #[tokio::test]
    async fn stored_fingrid_values_are_hidden_without_a_key() {
        let service = service(fake(Arc::default())).await;
        let at = Utc::now() - Duration::hours(1);
        let flows: Flows = [(("SE1", "FI"), [(at, 123.0)].into())].into();
        service.measured("fingrid", 15, Some(flows)).await;
        let store = service.store.clone();
        let read = async |service: Service| Arc::new(service).snapshot().await;
        let snapshot = read(service).await;
        assert!(snapshot.borders[3].flow.is_none());
        assert!(snapshot.fingrid_status.is_none());
        let keyed = Service::new(fake(Arc::default()), store).with_fingrid();
        let shown = keyed.stored(Utc::now()).await.unwrap().fingrid;
        assert_eq!(shown.data.unwrap()[3].unwrap().mw, 123.0);
    }

    #[tokio::test]
    async fn a_request_that_fails_is_counted_until_the_source_answers() {
        use axum::http::StatusCode;
        let answers = Arc::new(AtomicUsize::new(0));
        let app = Router::new().fallback(move || {
            let earlier = answers.fetch_add(1, Ordering::SeqCst);
            async move {
                match earlier {
                    0..3 => (StatusCode::SERVICE_UNAVAILABLE, "busy"),
                    _ => (StatusCode::OK, "values"),
                }
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        let client = Client::builder().no_proxy().build().unwrap();
        for down in [0, 0, 1] {
            assert_eq!(body_of(client.get(&address)).await, None);
            assert_eq!(super::super::failing_sources(), down);
        }
        let body = body_of(client.get(&address)).await;
        assert_eq!(body.unwrap(), b"values");
        assert_eq!(super::super::failing_sources(), 0);
    }

    #[test]
    fn a_day_without_prices_is_not_a_failure() {
        let missing = Err(Failure::Status(404));
        assert_eq!(reached(ELPRISET, &missing), Ok(()));
        assert_eq!(reached("api.example", &missing), Err(Failure::Status(404)));
        let down = Err(Failure::Status(503));
        assert_eq!(reached(ELPRISET, &down), Err(Failure::Status(503)));
    }

    #[tokio::test]
    async fn the_overview_fills_in_where_it_is_newer() {
        let service = service(fake(Arc::default())).await;
        let now = Utc::now();
        let ago = |minutes| now - Duration::minutes(minutes);
        let own: Flows = [
            (("SE2", "SE3"), [(ago(180), 1.0)].into()),
            (("SE3", "SE4"), [(ago(60), 2.0)].into()),
            (("SE1", "FI"), [(ago(60), 3.0)].into()),
        ]
        .into();
        service.measured("svk", 15, Some(own)).await;
        // The catalogue has Finland first, so its sign is the opposite.
        for (source, a, b, minutes, mw) in [
            ("rebase-entsoe", "SE2", "SE3", 120, 10.0),
            ("entsoe", "SE2", "SE3", 120, 11.0),
            ("entsoe", "SE3", "SE4", 60, 12.0),
            ("rebase-entsoe", "FI", "SE1", 30, -13.0),
        ] {
            let (area, sign) = border(a, b).unwrap();
            let point = Point::new(ago(minutes), ago(minutes - 15), sign * mw);
            let of = key(Measure::PhysicalFlow, area, source, "MW");
            let answer = Answer::new("europe/test", vec![(of, vec![point])]);
            service.store.save(answer, now).await;
        }
        let cache = service.stored(now).await.unwrap();
        let shown = view(&cache, false, false, now);
        let of = |a: &str, b: &str| {
            let mut borders = shown.borders.iter().filter(|x| x.link.is_none());
            let border = borders.find(|x| (x.a, x.b) == (a, b)).unwrap();
            (border.flow.unwrap().mw, border.flow_source.unwrap())
        };
        assert_eq!(of("SE2", "SE3"), (11.0, "entsoe"));
        // At the same time the operator's own is shown.
        assert_eq!(of("SE3", "SE4"), (2.0, "svk"));
        assert_eq!(of("SE1", "FI"), (13.0, "rebase-entsoe"));
        let credited: Vec<_> = shown.sources.iter().map(|s| s.id).collect();
        for id in ["svk", "entsoe", "rebase-entsoe"] {
            assert!(credited.contains(&id), "{id}");
        }
    }

    #[tokio::test]
    async fn a_slow_source_does_not_hold_up_the_first_map() {
        async fn first(slow: &'static str, wait: u64) -> (Value, Router, Arc<Semaphore>) {
            let gate = Arc::new(Semaphore::new(0));
            let (other, held) = (fake(Arc::default()), gate.clone());
            let mut service = service(Arc::new(move |url: Url| {
                if url.host_str() != Some(slow) {
                    return other(url);
                }
                let held = held.clone();
                Box::pin(async move {
                    held.acquire().await.unwrap().forget();
                    None
                })
            }))
            .await;
            service.first_wait = std::time::Duration::from_millis(wait);
            let app = router(service);
            let started = tokio::time::Instant::now();
            let (_, body) = get_now(&app, "localhost").await;
            assert_eq!(body["refreshing"], true);
            assert_eq!(started.elapsed().as_millis() >= wait.into(), wait == 1000);
            (body, app, gate)
        }
        // Not on the map: not waited for at all.
        let (body, ..) = first("statistikdatabasen.scb.se", 60_000).await;
        assert_eq!(body["zones"][3]["price"]["points"][0]["value"], 42.0);
        assert_eq!(body["monthly_status"], "pending");

        // On the map: waited for, but not longer than the limit.
        let (body, app, gate) = first("publicationtool.jao.eu", 1000).await;
        assert_eq!(body["zones"][3]["price"]["points"][0]["value"], 42.0);
        assert_eq!(body["capacity_status"], "pending");
        let again = tokio::time::Instant::now();
        let (_, body) = get_now(&app, "localhost").await;
        assert_eq!(body["capacity_status"], "pending");
        assert!(again.elapsed().as_millis() < 1000);
        gate.add_permits(1);
        let (_, done) = get(&app, "localhost").await;
        assert_eq!(done["capacity_status"], "unavailable");
    }

    #[tokio::test]
    async fn foreign_host_is_refused_without_upstream_calls() {
        let calls = Arc::new(AtomicUsize::new(0));
        let app = router(service(fake(calls.clone())).await);
        for host in ["attacker.example", "127.0.0.1.attacker.example:8080"] {
            assert_eq!(get(&app, host).await.0, StatusCode::FORBIDDEN);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn more_is_read_only_after_a_stop() {
        let limits: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let asked = limits.clone();
        let service = service(Arc::new(move |url: Url| {
            let limit = url.query_pairs().find(|(k, _)| k == "limit").unwrap().1;
            asked.lock().unwrap().push(limit.into_owned());
            let at = (Utc::now() - Duration::hours(5)).format("%Y-%m-%dT%H:%M:%S");
            let body = json!({"success":true,"result":{"records":[
                {"from_bidding_zone":"SE1","to_bidding_zone":"FI","start_time_utc":at.to_string(),
                 "power_unit":"MW","power":1.0}]}});
            Box::pin(async move { Some(serde_json::to_vec(&body).unwrap()) })
        }))
        .await;
        for stopped in [0, 0, 24] {
            service.store.age(Duration::hours(stopped)).await;
            service.measured("svk", 15, service.flows().await).await;
        }
        assert_eq!(*limits.lock().unwrap(), ["10000", "1000", "10000"]);
    }

    #[tokio::test]
    async fn a_disconnected_client_does_not_restart_the_refresh() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let app = router(
            service(Arc::new(move |_| {
                counted.fetch_add(1, Ordering::SeqCst);
                Box::pin(async {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    None
                })
            }))
            .await,
        );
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
        let once = router(
            service(Arc::new(move |_| {
                counted.fetch_add(1, Ordering::SeqCst);
                Box::pin(async { None })
            }))
            .await,
        );
        get(&once, "localhost").await;
        assert_eq!(after_two, fresh.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn fingrid_is_only_read_with_a_key_and_the_newer_flow_wins() {
        let fetch: Fetch = Arc::new(|url: Url| {
            let at = |minutes: i64| {
                let at = Utc::now() - Duration::minutes(120 - minutes);
                at.format("%Y-%m-%dT%H:%M:%S").to_string()
            };
            let body = match url.host_str() {
                Some("data.svk.se") => Some(json!({"success":true,"result":{"records":[
                    {"from_bidding_zone":"SE1","to_bidding_zone":"FI","start_time_utc":at(0),"power_unit":"MW","power":1.0},
                    {"from_bidding_zone":"SE4","to_bidding_zone":"LT","start_time_utc":at(-24 * 60),"power_unit":"MW","power":9.0},
                    {"from_bidding_zone":"SE3","to_bidding_zone":"FI","start_time_utc":at(60),"power_unit":"MW","power":2.0},
                ]}})),
                Some("data.fingrid.fi") => Some(json!({"data":[
                    {"datasetId":60,"startTime":format!("{}Z", at(30)),"value":-30.0},
                    {"datasetId":61,"startTime":format!("{}Z", at(30)),"value":-40.0},
                ]})),
                _ => None,
            };
            Box::pin(async move { body.map(|b| serde_json::to_vec(&b).unwrap()) })
        });
        let without = router(service(fetch.clone()).await);
        let (_, body) = get(&without, "localhost").await;
        assert!(body["fingrid_status"].is_null());

        let with = router(service(fetch).await.with_fingrid());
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
        // Too old to be the latest.
        let mut borders = body["borders"].as_array().unwrap().iter();
        assert!(borders.find(|x| x["b"] == "LT").unwrap()["flow"].is_null());
        assert_eq!(border("SE1")["flow_source"], "fingrid");
        assert_eq!(border("SE1")["flow"]["mw"], 30.0);
        assert_eq!(border("SE3")["flow_source"], "svk");
        assert_eq!(border("SE3")["flow"]["mw"], 2.0);
    }

    #[tokio::test]
    async fn outdated_rebase_prices_do_not_hide_the_fallback() {
        let other = fake(Arc::new(AtomicUsize::new(0)));
        let app = router(
            service(Arc::new(move |url: Url| {
                if url.host_str() != Some("grid.rebase.energy") || !url.path().contains(PRICE) {
                    return other(url);
                }
                let entity = url.path().split('/').nth(4).unwrap().to_owned();
                let body = json!({"entity":entity,"name":PRICE,"provider":"entsoe",
                "unit":"EUR/MWh","resolution":"PT15M",
                "points":[{"valid_time":iso(Utc::now() - Duration::days(1)),"value":1.0}]});
                Box::pin(async move { Some(serde_json::to_vec(&body).unwrap()) })
            }))
            .await,
        );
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
        let point = |minute, length, value| {
            let start = start + Duration::minutes(minute);
            Point::new(start, start + Duration::minutes(length), value)
        };
        let merged = Price::merge(
            vec![point(0, 15, -1.0), point(30, 15, 3.0)],
            vec![point(0, 60, 99.0), point(15, 15, 0.0), point(30, 15, 99.0)],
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
