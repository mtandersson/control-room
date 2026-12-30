//! Europe-wide day-ahead prices, physical flows and transfer capacity from the
//! Rebase Grid API and, with a token, directly from ENTSO-E, which is then
//! read first. Great Britain's comes from its own sources (`gb`), and Ukraine,
//! Moldova and Türkiye have prices in their own currency (`national`).
//! Series are read one at a time, paced to the APIs' limits, so
//! the cache fills progressively. Collection runs for as long as the server
//! does, and each series is kept in the private SQLite cache.
use super::entsoe;
use super::gb;
use super::national::{self, National};
use super::service::{
    Fetch, Post, allowed_in, cache_path, iso, loopback_host, open_cache, storage, url,
};
use crate::demo::ZONES as PLACES;
use crate::rights::PRIVATE_LIVE_EUROPE_SCOPE;
use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{DateTime, Duration, NaiveTime, TimeZone, Utc};
use chrono_tz::Europe::Brussels;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use std::{collections::BTreeMap, path::Path, sync::Arc};
use tokio::{sync::Mutex, time::Instant};

/// Request spacing: the keyed tier allows 240 a minute, the open tier 20 per
/// address, of which the SE1–SE4 view takes eight at once every five minutes.
const KEYED_SPACING: std::time::Duration = std::time::Duration::from_millis(300);
const OPEN_SPACING: std::time::Duration = std::time::Duration::from_millis(5500);
/// A series read from ENTSO-E takes at most two requests, so this stays under
/// 200 a minute of the 400 that one token allows.
const ENTSOE_SPACING: std::time::Duration = std::time::Duration::from_millis(600);
/// A stored series: when it was read, its values and whether ENTSO-E gave them.
/// The last flag says that the Grid API, or for GB its own sources, gave some.
type Stored = (DateTime<Utc>, Vec<Value>, bool, bool);
/// How far back values are kept, and can be asked for.
const KEPT_DAYS: i64 = 7;
/// Older flows and capacity are no longer shown as the latest ones.
const SHOWN_HOURS: i64 = 12;
/// How far back the selected zone's flows are served, as production is.
const FLOW_SERIES_HOURS: i64 = 30;
const RETRY: std::time::Duration = std::time::Duration::from_secs(300);
/// The coupled auction's prices for tomorrow are usually out just before 13:00
/// Central European time. A zone without them is asked this often meanwhile.
const AUCTION: std::time::Duration = std::time::Duration::from_secs(600);
/// Minutes after midnight between which that is done.
const AUCTION_MINUTES: (i64, i64) = (12 * 60 + 45, 15 * 60);
pub(super) const PRICE: &str = "price.day_ahead.day_ahead_auction_price";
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
    /// ENTSO-E energy identification code.
    eic: String,
    price: bool,
    /// The Grid API has no such series; read only with an ENTSO-E token.
    #[serde(default)]
    entsoe_only: bool,
}
/// Positive flow and `forward` capacity are `a` → `b`.
#[derive(Deserialize)]
struct CatalogBorder {
    a: String,
    b: String,
    entity: String,
    /// ENTSO-E area `b` reports its flows for here, where it is not the zone:
    /// Austria's with Germany are filed under the country.
    #[serde(default)]
    flow_eic_b: Option<String>,
    capacity: Option<CatalogCapacity>,
}
#[derive(Deserialize)]
struct CatalogCapacity {
    /// May differ from the flow entity: JAO publishes Germany as `DE`.
    entity: String,
    kind: Kind,
    /// Publisher, where it is not the usual one for the kind.
    #[serde(default)]
    provider: Option<Litgrid>,
}
/// The Lithuanian grid operator publishes NTC that ENTSO-E does not have.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Litgrid {
    Litgrid,
}
impl CatalogCapacity {
    fn provider(&self) -> &'static str {
        match (self.provider, self.kind) {
            (Some(Litgrid::Litgrid), _) => "litgrid",
            (None, Kind::Ntc | Kind::Offered) => "entsoe",
            (None, _) => "jao",
        }
    }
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
    /// Capacity offered to the day-ahead auction, published on ENTSO-E only.
    Offered,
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
    /// Publisher as the Grid API names it.
    provider: &'static str,
    unit: &'static str,
    /// How to read it from ENTSO-E itself, where that is possible.
    direct: Option<Direct>,
    /// The Grid API does not have it.
    direct_only: bool,
}
/// ENTSO-E area codes of a series.
#[derive(Clone)]
enum Direct {
    /// Area and the currency its price is set in.
    Price(String, &'static str),
    /// Net of both directions, positive `from` → `to`.
    Flow(String, String),
    Ntc(String, String),
    Offered(String, String),
}

/// `entsoe` adds what only a token can read: zones the Grid API lacks, and
/// NTC on connections it has no capacity measure for. `epias` adds Türkiye.
fn specs(catalog: &Catalog, entsoe: bool, epias: bool) -> Vec<Spec> {
    let spec = |group, entity: &str, name: String, provider, unit, direct| Spec {
        id: SeriesId {
            entity: entity.to_owned(),
            name,
        },
        group,
        provider,
        unit,
        direct,
        direct_only: false,
    };
    let eic = |id: &str| {
        let zone = catalog.zones.iter().find(|z| z.id == id);
        zone.expect("border ends are zones").eic.clone()
    };
    let mut specs = Vec::new();
    for zone in catalog
        .zones
        .iter()
        .filter(|z| z.price && (entsoe || !z.entsoe_only))
    {
        specs.push(Spec {
            direct_only: zone.entsoe_only,
            ..spec(
                Group::Price,
                &zone.entity,
                PRICE.into(),
                "entsoe",
                "EUR/MWh",
                Some(Direct::Price(zone.eic.clone(), "EUR")),
            )
        });
    }
    for (name, provider, unit) in [
        (gb::DAY_AHEAD, "neso", "GBP/MWh"),
        (gb::INDEX, "elexon", "GBP/MWh"),
        (gb::RATE, "ecb", "EUR/GBP"),
    ] {
        specs.push(spec(Group::Price, "GB", name.into(), provider, unit, None));
    }
    for own in national::ZONES.iter().filter(|n| n.readable(entsoe, epias)) {
        let direct = own
            .needs_entsoe()
            .then(|| Direct::Price(eic(own.zone), own.currency));
        let ((price, publisher), (rate, bank)) = (own.price, own.rate);
        specs.push(Spec {
            direct_only: own.needs_entsoe(),
            ..spec(
                Group::Price,
                own.zone,
                price.into(),
                publisher,
                own.price_unit,
                direct,
            )
        });
        specs.push(spec(
            Group::Price,
            own.zone,
            rate.into(),
            bank,
            own.rate_unit,
            None,
        ));
    }
    for border in &catalog.borders {
        if border.a == "GB" || border.b == "GB" {
            specs.push(spec(
                Group::Flow,
                &border.entity,
                gb::FLOW.into(),
                "elexon",
                "MW",
                None,
            ));
        }
        specs.push(spec(
            Group::Flow,
            &border.entity,
            FLOW.into(),
            "entsoe",
            "MW",
            Some(Direct::Flow(
                eic(&border.a),
                border.flow_eic_b.clone().unwrap_or_else(|| eic(&border.b)),
            )),
        ));
    }
    for border in &catalog.borders {
        let (entity, kind, provider, direct_only) = match &border.capacity {
            Some(c) if c.kind == Kind::Offered && !entsoe => continue,
            Some(c) => (&c.entity, c.kind, c.provider(), c.kind == Kind::Offered),
            None if entsoe => (&border.entity, Kind::Ntc, "entsoe", true),
            None => continue,
        };
        for (direction, from, to) in [
            ("forward", &border.a, &border.b),
            ("reverse", &border.b, &border.a),
        ] {
            // The others' values are not on the Transparency Platform.
            let direct = (provider == "entsoe").then(|| {
                let (from, to) = (eic(from), eic(to));
                match kind {
                    Kind::Offered => Direct::Offered(from, to),
                    _ => Direct::Ntc(from, to),
                }
            });
            specs.push(Spec {
                direct_only,
                ..spec(
                    Group::Capacity,
                    entity,
                    capacity_name(kind, direction),
                    provider,
                    "MW",
                    direct,
                )
            });
        }
    }
    specs
}

fn capacity_name(kind: Kind, direction: &str) -> String {
    let base = match kind {
        Kind::Nordic => "flow_based.flow_based_max_exchange.nordic",
        Kind::Core => "flow_based.flow_based_max_exchange.core",
        Kind::Ntc => "ntc_atc.day_ahead_ntc",
        Kind::Offered => "offered.day_ahead_implicit",
    };
    format!("exchange_capacity.{base}.{direction}")
}

/// How long after a successful read at `now` the series is read again.
fn next_read(spec: &Spec, values: &[Value], now: DateTime<Utc>) -> std::time::Duration {
    let usual = spec.group.refresh();
    if spec.id.name != PRICE {
        return usual;
    }
    let local = now.with_timezone(&Brussels);
    let on = |days: i64, minutes: i64| {
        let time = NaiveTime::MIN + Duration::minutes(minutes);
        let at = (local.date_naive() + Duration::days(days)).and_time(time);
        // The clocks change at night, so these times exist once.
        let at = Brussels.from_local_datetime(&at).earliest();
        at.map(|at| at.with_timezone(&Utc))
    };
    let (Some(opens), Some(closes), Some(tomorrow)) = (
        on(0, AUCTION_MINUTES.0),
        on(0, AUCTION_MINUTES.1),
        on(1, 12 * 60),
    ) else {
        return usual;
    };
    if now >= closes || values.iter().any(|v| v.end > tomorrow) {
        return usual;
    }
    if now >= opens {
        return AUCTION;
    }
    usual.min((opens - now).to_std().unwrap_or(usual))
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
    let starts: Vec<_> = values.keys().copied().collect();
    let steps = super::parse::steps(&starts, step);
    let timed = values.into_values().zip(steps);
    Some(
        timed
            .map(|(v, step)| Value {
                end: v.start + step,
                ..v
            })
            .collect(),
    )
}

#[derive(Default)]
struct Entry {
    /// `None` until a read succeeds; a failed read keeps the earlier values.
    values: Option<Vec<Value>>,
    /// When to read again; `None` has never been tried.
    due: Option<Instant>,
    failed: bool,
    /// Some values came from ENTSO-E itself.
    direct: bool,
    /// Some values came from elsewhere: the Grid API, or GB's own sources.
    other: bool,
    /// The latest successful read by this process.
    read_at: Option<DateTime<Utc>>,
}
impl Entry {
    /// How far back the next read reaches: all that is kept on the first one,
    /// which also fills what was missed while the server was stopped, and
    /// after a pause longer than the usual window.
    fn lookback(&self, group: Group, now: DateTime<Utc>) -> Duration {
        let usual = Duration::hours(group.window().0);
        match self.read_at {
            Some(at) if now - at < usual => usual,
            _ => Duration::days(KEPT_DAYS),
        }
    }
    /// Newer values replace what they overlap; the rest is kept for a while.
    fn keep(&mut self, new: Vec<Value>, direct: bool, now: DateTime<Utc>) {
        let oldest = now - Duration::days(KEPT_DAYS) - Duration::hours(1);
        let mut values = self.values.take().unwrap_or_default();
        values.retain(|old| {
            let before = new.partition_point(|v| v.start < old.end);
            old.end > oldest && (before == 0 || new[before - 1].end <= old.start)
        });
        if values.is_empty() {
            (self.direct, self.other) = (false, false);
        }
        self.direct |= direct && !new.is_empty();
        self.other |= !direct && !new.is_empty();
        values.extend(new);
        values.sort_by_key(|v| v.start);
        self.values = Some(values);
    }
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
}

pub struct Europe {
    fetch: Fetch,
    keyed: bool,
    entsoe: bool,
    /// Asks EPİAŞ, logged in; Türkiye has no price without it.
    epias: Option<Post>,
    catalog: Catalog,
    specs: Vec<Spec>,
    /// When the Grid API may be asked next.
    grid_slot: Mutex<Option<Instant>>,
    cache: Mutex<Cache>,
    database: Option<SqlitePool>,
}

fn allowed(provider: &str, series: &str) -> Option<crate::rights::Credit> {
    allowed_in(PRIVATE_LIVE_EUROPE_SCOPE, provider, series)
}
fn rights_provider(provider: &str, direct: bool) -> &'static str {
    match (provider, direct) {
        ("jao", _) => "rebase-jao",
        ("litgrid", _) => "rebase-litgrid",
        ("neso", _) => "neso",
        ("elexon", _) => "elexon",
        ("ecb", _) => "ecb",
        ("opem", _) => "opem",
        ("nbu", _) => "nbu",
        ("bnm", _) => "bnm",
        ("epias", _) => "epias",
        (_, true) => "entsoe",
        (_, false) => "rebase-entsoe",
    }
}

impl Europe {
    /// `keyed` says that `fetch` authenticates to the Grid API.
    pub fn new(fetch: Fetch, keyed: bool) -> Self {
        let catalog = catalog();
        let specs = specs(&catalog, false, false);
        Self {
            fetch,
            keyed,
            entsoe: false,
            epias: None,
            catalog,
            specs,
            grid_slot: Mutex::default(),
            cache: Mutex::default(),
            database: None,
        }
    }

    /// Read ENTSO-E's series from ENTSO-E first. `fetch` must then
    /// authenticate to the Transparency Platform.
    pub fn with_entsoe(mut self) -> Self {
        self.entsoe = true;
        self.specs = specs(&self.catalog, true, self.epias.is_some());
        self
    }

    /// Read Türkiye's price. `post` must log in to EPİAŞ.
    pub fn with_epias(mut self, post: Post) -> Self {
        self.epias = Some(post);
        self.specs = specs(&self.catalog, self.entsoe, true);
        self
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
                    // Older rows have two or three fields.
                    let stored = serde_json::from_slice::<Stored>(&payload)
                        .or_else(|_| {
                            serde_json::from_slice::<(DateTime<Utc>, Vec<Value>, bool)>(&payload)
                                .map(|(at, values, direct)| (at, values, direct, !direct))
                        })
                        .or_else(|_| {
                            serde_json::from_slice::<(DateTime<Utc>, Vec<Value>)>(&payload)
                                .map(|(at, values)| (at, values, false, true))
                        });
                    let Ok((read_at, values, direct, other)) = stored else {
                        continue;
                    };
                    let age = (wall - read_at).to_std().unwrap_or_default();
                    // Rows from before history was kept are read at once.
                    let wait = match serde_json::from_slice::<Stored>(&payload) {
                        Ok(_) => next_read(spec, &values, read_at).saturating_sub(age),
                        Err(_) => std::time::Duration::ZERO,
                    };
                    let entry = Entry {
                        values: Some(values),
                        due: Some(now + wait),
                        failed: false,
                        direct,
                        other,
                        read_at: None,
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

    /// Values and whether they came from ENTSO-E itself. The Grid API is the
    /// fallback when ENTSO-E fails, has nothing or has only outdated flows.
    async fn read(&self, spec: &Spec, back: Duration) -> Option<(Vec<Value>, bool)> {
        let now = Utc::now();
        if !matches!(spec.provider, "entsoe" | "jao" | "litgrid") {
            allowed(rights_provider(spec.provider, false), spec.group.rights())?;
        }
        let own = match spec.id.name.as_str() {
            gb::DAY_AHEAD => Some(gb::day_ahead(&self.fetch).await),
            gb::INDEX => Some(gb::market_index(&self.fetch, now).await),
            gb::RATE => Some(gb::rate(&self.fetch, "GBP", now).await),
            gb::FLOW => Some(gb::flow(&self.fetch, &spec.id.entity, now).await),
            name => national::read(&self.fetch, self.epias.as_ref(), name, back, now).await,
        };
        if let Some(points) = own {
            let value = |(start, end, value)| Value { start, end, value };
            return points.map(|p| (p.into_iter().map(value).collect(), false));
        }
        let ahead = spec.group.window().1;
        let (start, end) = (now - back, now + Duration::hours(ahead));
        let mut direct = None;
        if let Some(route) = spec.direct.as_ref().filter(|_| self.entsoe) {
            direct = self.read_entsoe(spec, route, start, end).await;
        }
        let shown = |values: &Vec<Value>| match spec.group {
            Group::Flow => values
                .last()
                .is_some_and(|v| now - v.start < Duration::hours(SHOWN_HOURS)),
            _ => !values.is_empty(),
        };
        if spec.direct_only || direct.as_ref().is_some_and(shown) {
            return direct.map(|values| (values, true));
        }
        let grid = self.read_grid(spec, start, end).await;
        match (grid, direct) {
            (Some(grid), _) if !grid.is_empty() => Some((grid, false)),
            (_, Some(direct)) if !direct.is_empty() => Some((direct, true)),
            // An answer without values, unless the fallback failed: then the
            // read is retried and earlier values are kept.
            (grid, _) => grid.map(|values| (values, false)),
        }
    }

    async fn read_entsoe(
        &self,
        spec: &Spec,
        route: &Direct,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Option<Vec<Value>> {
        use entsoe::Request;
        allowed("entsoe", spec.group.rights())?;
        let get = |request| entsoe::read(&self.fetch, request, start, end);
        let points = match route {
            Direct::Price(zone, currency) => get(Request::Price { zone, currency }).await?,
            Direct::Ntc(from, to) => get(Request::Ntc { from, to }).await?,
            Direct::Offered(from, to) => get(Request::Offered { from, to }).await?,
            Direct::Flow(from, to) => {
                let (forward, reverse) = tokio::join!(
                    get(Request::Flow { from, to }),
                    get(Request::Flow { from: to, to: from })
                );
                entsoe::net(&forward?, &reverse?)
            }
        };
        Some(
            points
                .into_iter()
                .filter(|&(at, (until, _))| until > start && at < end)
                .map(|(start, (end, value))| Value { start, end, value })
                .collect(),
        )
    }

    fn grid_spacing(&self) -> std::time::Duration {
        if self.keyed {
            KEYED_SPACING
        } else {
            OPEN_SPACING
        }
    }

    /// Waits for the Grid API's turn, whatever pace the collection keeps.
    async fn grid_turn(&self) {
        let spacing = self.grid_spacing();
        let at = {
            let mut slot = self.grid_slot.lock().await;
            let now = Instant::now();
            let at = slot.map_or(now, |next| next.max(now));
            *slot = Some(at + spacing);
            at
        };
        tokio::time::sleep_until(at).await;
    }

    async fn read_grid(
        &self,
        spec: &Spec,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Option<Vec<Value>> {
        allowed(rights_provider(spec.provider, false), spec.group.rights())?;
        self.grid_turn().await;
        let body = (self.fetch)(url(
            &format!(
                "https://grid.rebase.energy/api/v1/entities/{}/timeseries/{}/values",
                spec.id.entity, spec.id.name
            ),
            &[
                ("provider", spec.provider),
                ("start", &iso(start)),
                ("end", &iso(end)),
            ],
        ))
        .await?;
        parse(&body, spec)
    }

    /// Reads each series when it is due, for as long as the server runs.
    pub async fn collect(self: Arc<Self>) {
        let grid_spacing = self.grid_spacing();
        loop {
            let mut spacing = grid_spacing;
            let next = {
                let mut cache = self.cache.lock().await;
                let now = Instant::now();
                let next = self.due(&cache, now);
                // Claimed until the read answers, so it is not picked again.
                if let Some(spec) = next {
                    // Long enough to cover the wait for a Grid API turn.
                    cache.entries.entry(spec.id.clone()).or_default().due =
                        Some(now + spec.group.refresh());
                }
                // Series only the Grid API has keep its pace, so none queue.
                if self.entsoe && next.is_some_and(|spec| spec.direct.is_some()) {
                    spacing = ENTSOE_SPACING;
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
                    let back = {
                        let cache = this.cache.lock().await;
                        let entry = cache.entries.get(&id);
                        entry.map_or(Duration::days(KEPT_DAYS), |e| {
                            e.lookback(spec.group, Utc::now())
                        })
                    };
                    let result = this.read(spec, back).await;
                    let stored = {
                        let mut cache = this.cache.lock().await;
                        let entry = cache.entries.entry(id.clone()).or_default();
                        entry.failed = result.is_none();
                        let succeeded = result.is_some();
                        if let Some((values, direct)) = result {
                            let now = Utc::now();
                            entry.keep(values, direct, now);
                            // A fallback answer may be partial: reach far
                            // back again until ENTSO-E itself has answered.
                            if direct || !(this.entsoe && spec.direct.is_some()) {
                                entry.read_at = Some(now);
                            }
                            let wait =
                                next_read(spec, entry.values.as_deref().unwrap_or_default(), now);
                            entry.due = Some(Instant::now() + wait);
                        } else {
                            entry.due = Some(Instant::now() + RETRY);
                        }
                        succeeded.then_some(()).and_then(|()| {
                            let stored = (Utc::now(), &entry.values, entry.direct, entry.other);
                            serde_json::to_vec(&stored).ok()
                        })
                    };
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

    async fn snapshot(&self, zone: Option<&str>, at: Option<DateTime<Utc>>) -> Snapshot {
        let mut cache = self.cache.lock().await;
        // All grants share one review period. After it, earlier values go too.
        if allowed("rebase-entsoe", "physical-flow").is_none() {
            cache.entries.clear();
        }
        self.view(&cache, zone, Utc::now(), at)
    }

    /// The values now, or those that applied `at` an earlier time. An earlier
    /// time shows only what covers it: a gap stays a gap.
    fn view(
        &self,
        cache: &Cache,
        selected: Option<&str>,
        generated_at: DateTime<Utc>,
        at_time: Option<DateTime<Utc>>,
    ) -> Snapshot {
        let now = at_time.unwrap_or(generated_at);
        let past = at_time.is_some();
        // The part of a price series around the shown time.
        let around =
            |v: &Value| now - Duration::hours(48) < v.start && v.start < now + Duration::hours(48);
        let entry = |entity: &str, name: String| {
            cache.entries.get(&SeriesId {
                entity: entity.to_owned(),
                name,
            })
        };
        let origins = |e: Option<&Entry>| {
            let flags = e.map_or((false, false), |e| (e.direct, e.other));
            // An entry without either flag counts as the Grid API's.
            let other = flags.1 || !flags.0;
            [flags.0.then_some(true), other.then_some(false)]
                .into_iter()
                .flatten()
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
        let mut flow_series = Vec::new();
        let mut series_source = None;
        let zones = self
            .catalog
            .zones
            .iter()
            .filter_map(|zone| {
                let place = PLACES.iter().find(|p| p.id == zone.id)?;
                let price = (zone.price && (self.entsoe || !zone.entsoe_only))
                    .then(|| entry(&zone.entity, PRICE.into()));
                let points = values(price.flatten());
                if !points.is_empty() {
                    for direct in origins(price.flatten()) {
                        used.push((rights_provider("entsoe", direct), "day-ahead-price"));
                    }
                }
                let current = points
                    .iter()
                    .find(|v| v.start <= now && now < v.end)
                    .copied();
                if selected == Some(zone.id.as_str()) {
                    series = points.into_iter().filter(around).collect();
                }
                // These publish no price in EUR to the source of the others.
                let own = match zone.id.as_str() {
                    "GB" => Some(OwnPrice::british(cache, now)),
                    id => national::ZONES
                        .iter()
                        .find(|n| n.zone == id && n.readable(self.entsoe, self.epias.is_some()))
                        .map(|n| OwnPrice::national(n, cache, now)),
                };
                let (mut status, mut current) = (price.map_or("none", status), current);
                let (mut source, mut note) = (None, None);
                if let Some(own) = own {
                    status = own.status;
                    current = own.current;
                    source = own.source;
                    note = own.note;
                    used.extend(own.used);
                    if selected == Some(zone.id.as_str()) {
                        series = own.series.into_iter().filter(around).collect();
                        series_source = own.series_source;
                    }
                }
                Some(ZoneView {
                    id: zone.id.clone(),
                    label: place.label,
                    longitude: place.longitude,
                    latitude: place.latitude,
                    status,
                    price: current,
                    source,
                    note,
                })
            })
            .collect();
        let borders = self
            .catalog
            .borders
            .iter()
            .map(|border| {
                let latest = |e: Option<&Entry>, source: Option<&'static str>| {
                    values(e)
                        .iter()
                        .rfind(|v| v.start <= now)
                        .filter(|v| now - v.start < Duration::hours(SHOWN_HOURS))
                        .filter(|v| !past || now < v.end)
                        .map(|v| Flow {
                            at: v.start,
                            mw: v.value,
                            source,
                        })
                };
                // GB's own five-minute readings are hours ahead of the others.
                let own = entry(&border.entity, gb::FLOW.into());
                let other = entry(&border.entity, FLOW.into());
                let (mine, theirs) = (latest(own, Some("elexon")), latest(other, None));
                let (flow_entry, flow) = match (mine, theirs) {
                    (Some(m), Some(t)) if t.at > m.at => (other, Some(t)),
                    (Some(m), _) => (own, Some(m)),
                    (None, t) => (other, t),
                };
                let mut served = flow.is_some();
                if selected.is_some_and(|zone| zone == border.a || zone == border.b) {
                    let from = now - Duration::hours(FLOW_SERIES_HOURS);
                    let mut points = values(flow_entry);
                    points.retain(|v| from <= v.start && v.end <= now);
                    served |= !points.is_empty();
                    flow_series.push(FlowSeries {
                        a: border.a.clone(),
                        b: border.b.clone(),
                        points,
                    });
                }
                if served {
                    let publisher = flow.and_then(|f| f.source).unwrap_or("entsoe");
                    for direct in origins(flow_entry) {
                        used.push((rights_provider(publisher, direct), "physical-flow"));
                    }
                }
                // Without a stated measure there is only what ENTSO-E has.
                let measure = match &border.capacity {
                    Some(c) if c.kind == Kind::Offered && !self.entsoe => None,
                    Some(c) => Some((&c.entity, c.kind, c.provider())),
                    None => self.entsoe.then_some((&border.entity, Kind::Ntc, "entsoe")),
                };
                let capacity = measure.and_then(|(entity, kind, publisher)| {
                    let mut read = |direction| {
                        let e = entry(entity, capacity_name(kind, direction));
                        let values = values(e);
                        if !values.is_empty() {
                            for direct in origins(e) {
                                let provider = rights_provider(publisher, direct);
                                used.push((provider, "transfer-capacity"));
                            }
                        }
                        values
                    };
                    let (forward, reverse) = (read("forward"), read("reverse"));
                    // A connection with no stated measure and no NTC has none.
                    if border.capacity.is_none() && forward.is_empty() && reverse.is_empty() {
                        return None;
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
                        // An earlier time shows only what covers it.
                        .filter(|&start| {
                            !past
                                || forward
                                    .iter()
                                    .chain(&reverse)
                                    .any(|v| v.start == start && now < v.end)
                        })
                        .map(|start| {
                            let running = forward
                                .iter()
                                .chain(&reverse)
                                .any(|v| v.start == start && now < v.end);
                            both(if running { now } else { start })
                        });
                    Some((kind, newest, flow.map(|f| both(f.at))))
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
            generated_at,
            at: at_time,
            progress: Progress {
                keyed: self.keyed,
                read: cache.entries.values().filter(answered).count(),
                failed: cache.entries.values().filter(|e| e.failed).count(),
                total: self.specs.len(),
            },
            zones,
            borders,
            series_zone: selected.map(str::to_owned),
            series_source,
            series,
            flow_series,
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
    /// Set where the price is not the Grid API's day-ahead price.
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<&'static str>,
    /// Which measure it is and how it was converted to EUR.
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}
/// A price converted to EUR from the zone's own currency.
struct OwnPrice {
    status: &'static str,
    current: Option<Value>,
    series: Vec<Value>,
    series_source: Option<&'static str>,
    source: Option<&'static str>,
    note: Option<String>,
    used: Vec<(&'static str, &'static str)>,
}
/// The market index is published after its half hour has ended.
const INDEX_HOURS: i64 = 3;
impl OwnPrice {
    fn new(status: &'static str) -> Self {
        Self {
            status,
            current: None,
            series: Vec::new(),
            series_source: None,
            source: None,
            note: None,
            used: Vec::new(),
        }
    }

    /// The rate of the shown time, or the earliest one kept after it; the
    /// note states its date. A cached rate outlives a failing source, so its
    /// age counts here too. Without one, the zone's status says why.
    fn rate(entry: Option<&Entry>, now: DateTime<Utc>) -> Result<Value, &'static str> {
        let rates = entry.and_then(|e| e.values.as_deref()).unwrap_or_default();
        let rate = rates.iter().rfind(|v| v.start <= now).or(rates.first());
        rate.copied()
            .filter(|v| now - v.start < Duration::days(gb::RATE_DAYS))
            .ok_or(match entry.map_or("pending", Entry::status) {
                "pending" => "pending",
                _ => "unavailable",
            })
    }

    fn euro(v: Value, rate: Value) -> Value {
        Value {
            value: (v.value * rate.value * 100.0).round() / 100.0,
            ..v
        }
    }

    /// A day-ahead price, without any fallback.
    fn national(zone: &National, cache: &Cache, now: DateTime<Utc>) -> Self {
        let entry = |name: &str| {
            cache.entries.get(&SeriesId {
                entity: zone.zone.into(),
                name: name.into(),
            })
        };
        let price = entry(zone.price.0);
        let mut own = Self::new(price.map_or("pending", Entry::status));
        let points = price.and_then(|e| e.values.as_deref()).unwrap_or_default();
        if points.is_empty() {
            return own;
        }
        let rate = match Self::rate(entry(zone.rate.0), now) {
            Ok(rate) => rate,
            Err(status) => return Self::new(status),
        };
        own.series = points.iter().map(|v| Self::euro(*v, rate)).collect();
        own.source = Some(zone.price.1);
        own.series_source = own.source;
        own.used = [zone.price.1, zone.rate.1]
            .map(|provider| (provider, "day-ahead-price"))
            .to_vec();
        if let Some(v) = points.iter().find(|v| v.start <= now && now < v.end) {
            own.current = Some(Self::euro(*v, rate));
            own.note = Some(format!(
                "{} · {:.2} {currency} at {:.4} {currency}/€ ({} {})",
                zone.measure,
                v.value,
                1.0 / rate.value,
                zone.bank,
                rate.start.with_timezone(&zone.time).date_naive(),
                currency = zone.currency,
            ));
        }
        own
    }

    /// GB's day-ahead auction, else Elexon's market index.
    fn british(cache: &Cache, now: DateTime<Utc>) -> Self {
        let entry = |name: &str| {
            cache.entries.get(&SeriesId {
                entity: "GB".into(),
                name: name.into(),
            })
        };
        let values = |name| {
            entry(name)
                .and_then(|e| e.values.clone())
                .unwrap_or_default()
        };
        let state = |name| entry(name).map_or("pending", Entry::status);
        let mut british = Self::new(state(gb::DAY_AHEAD));
        let rate = match Self::rate(entry(gb::RATE), now) {
            Ok(rate) => rate,
            Err(status) => return Self::new(status),
        };
        let auction = values(gb::DAY_AHEAD);
        let running = auction
            .iter()
            .find(|v| v.start <= now && now < v.end)
            .copied();
        let (points, current, provider, name, measure) = match running {
            Some(v) => (
                auction.clone(),
                v,
                "neso",
                gb::DAY_AHEAD,
                "Nord Pool N2EX day-ahead via NESO",
            ),
            None => {
                let index = values(gb::INDEX);
                let newest = index
                    .iter()
                    .rfind(|v| v.start <= now && now - v.start < Duration::hours(INDEX_HOURS))
                    .copied();
                let Some(v) = newest else {
                    return british;
                };
                (
                    index,
                    v,
                    "elexon",
                    gb::INDEX,
                    "Elexon market index, not a day-ahead price",
                )
            }
        };
        let euro = |v: Value| Self::euro(v, rate);
        british.status = state(name);
        british.note = Some(format!(
            "{measure} · £{:.2} at {:.4} €/£ (ECB {})",
            current.value,
            rate.value,
            rate.start.date_naive()
        ));
        british.current = Some(euro(current));
        // The fallback covers the running hour only; the chart keeps the
        // auction, with tomorrow's prices, whenever there is one.
        let auction = values(gb::DAY_AHEAD);
        let (chart, from) = if auction.is_empty() {
            (points, provider)
        } else {
            (auction, "neso")
        };
        british.series_source = Some(from);
        british.series = chart.into_iter().map(euro).collect();
        british.source = Some(provider);
        british.used = vec![(provider, "day-ahead-price"), ("ecb", "day-ahead-price")];
        // The chart shows the auction even when the price is the index.
        if !values(gb::DAY_AHEAD).is_empty() {
            british.used.push(("neso", "day-ahead-price"));
        }
        british
    }
}
#[derive(Clone, Copy, Serialize)]
struct Flow {
    at: DateTime<Utc>,
    mw: f64,
    /// Set for readings from Elexon.
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<&'static str>,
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
    /// The earlier time that was asked for.
    at: Option<DateTime<Utc>>,
    progress: Progress,
    zones: Vec<ZoneView>,
    borders: Vec<BorderView>,
    /// Day-ahead prices of the zone named in the request.
    series_zone: Option<String>,
    /// Set where the series is not the day-ahead price from ENTSO-E. It can
    /// differ from the zone's `source`, which is that of the shown price.
    #[serde(skip_serializing_if = "Option::is_none")]
    series_source: Option<&'static str>,
    series: Vec<Value>,
    /// Flows on every border of that zone, also those without values.
    flow_series: Vec<FlowSeries>,
    sources: Vec<SourceView>,
}
/// Positive is `a` → `b`.
#[derive(Serialize)]
struct FlowSeries {
    a: String,
    b: String,
    points: Vec<Value>,
}

#[derive(Deserialize)]
struct Selection {
    zone: Option<String>,
    at: Option<DateTime<Utc>>,
}

async fn europe(
    State(service): State<Arc<Europe>>,
    Query(selection): Query<Selection>,
    headers: HeaderMap,
) -> Response {
    if !loopback_host(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let zone = selection.zone.as_deref();
    // Nothing is kept from before this, and nothing has happened after now.
    let now = Utc::now();
    let oldest = now - Duration::days(KEPT_DAYS) - Duration::hours(1);
    let at = selection.at.map(|at| at.clamp(oldest, now));
    let snapshot = service.snapshot(zone, at).await;
    ([(header::CACHE_CONTROL, "no-store")], Json(snapshot)).into_response()
}

pub fn router(service: Arc<Europe>) -> Router {
    Router::new()
        .route("/api/v1/live/europe", get(europe))
        .with_state(service)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use serde_json::{Value as Json_, json};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    /// The routes with collection running, as the server has them.
    fn router(service: Europe) -> Router {
        let service = Arc::new(service);
        tokio::spawn(service.clone().collect());
        super::router(service)
    }

    /// Invented values only: 10 forward, 20 reverse, 30 for anything else.
    fn fake(calls: Arc<AtomicUsize>) -> Fetch {
        Arc::new(move |url: reqwest::Url| {
            calls.fetch_add(1, Ordering::SeqCst);
            if url.host_str() != Some("grid.rebase.energy") {
                let body = national::fake(&url).or_else(|| gb::fake(&url));
                return Box::pin(async move { body });
            }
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
        let ids: std::collections::BTreeSet<_> = specs(&catalog, true, true)
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(ids.len(), specs(&catalog, true, true).len());
    }

    #[tokio::test(start_paused = true)]
    async fn fills_at_the_open_tier_pace_and_goes_on_when_nobody_looks() {
        let calls = Arc::new(AtomicUsize::new(0));
        let app = router(Europe::new(fake(calls.clone()), false));
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        let started = calls.load(Ordering::SeqCst);
        assert!((1..=12).contains(&started), "{started}");
        let hours = std::time::Duration::from_secs(12 * 3600);
        tokio::time::sleep(hours).await;
        let later = calls.load(Ordering::SeqCst);
        tokio::time::sleep(hours).await;
        assert!(calls.load(Ordering::SeqCst) > later);
        let (_, body) = request(&app, "localhost").await;
        assert_eq!(body["progress"]["read"], body["progress"]["total"]);
    }

    #[test]
    fn tomorrows_prices_are_asked_for_more_often_until_they_are_out() {
        let specs = specs(&catalog(), true, true);
        let find = |group, name| {
            let mut specs = specs.iter();
            specs
                .find(|s| s.group == group && s.id.name == name)
                .unwrap()
        };
        let price = find(Group::Price, PRICE);
        let at = |time: &str| -> DateTime<Utc> { time.parse().unwrap() };
        let until = |end: &str| {
            [Value {
                start: at(end) - Duration::hours(1),
                end: at(end),
                value: 1.0,
            }]
        };
        let minutes = |spec, end, now| next_read(spec, &until(end), at(now)).as_secs() / 60;
        // Winter: 12:45 is 11:45 UTC. The day ends at 23:00 UTC.
        let (today, tomorrow) = ("2026-01-14T23:00:00Z", "2026-01-15T23:00:00Z");
        assert_eq!(minutes(price, today, "2026-01-14T08:00:00Z"), 60);
        assert_eq!(minutes(price, today, "2026-01-14T11:15:00Z"), 30);
        assert_eq!(minutes(price, today, "2026-01-14T11:45:00Z"), 10);
        assert_eq!(minutes(price, today, "2026-01-14T13:59:00Z"), 10);
        assert_eq!(minutes(price, today, "2026-01-14T14:00:00Z"), 60);
        assert_eq!(minutes(price, tomorrow, "2026-01-14T12:00:00Z"), 60);
        // Summer: an hour earlier in UTC.
        let today = "2026-07-14T22:00:00Z";
        assert_eq!(minutes(price, today, "2026-07-14T10:15:00Z"), 30);
        // Not flows, nor the series of zones with sources of their own.
        let flow = find(Group::Flow, FLOW);
        assert_eq!(minutes(flow, today, "2026-07-14T10:50:00Z"), 30);
        let rate = find(Group::Price, gb::RATE);
        assert_eq!(minutes(rate, today, "2026-07-14T10:50:00Z"), 60);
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

    #[tokio::test(start_paused = true)]
    async fn britain_comes_from_its_own_sources_in_euro() {
        let app = router(Europe::new(fake(Arc::default()), true));
        request(&app, "localhost").await;
        tokio::time::sleep(std::time::Duration::from_secs(200)).await;
        let (_, body) = request(&app, "localhost").await;
        let gb = body["zones"]
            .as_array()
            .unwrap()
            .iter()
            .find(|z| z["id"] == "GB")
            .unwrap();
        // £80 at 0.8 pounds per euro.
        assert_eq!(gb["price"]["value"], 100.0);
        assert_eq!(gb["source"], "neso");
        assert!(gb["note"].as_str().unwrap().contains("day-ahead"));
        let border = |a: &str, b: &str| {
            body["borders"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["a"] == a && x["b"] == b)
                .unwrap()
                .clone()
        };
        // Three links into GB, and one out of GB to the Netherlands.
        assert_eq!(border("FR", "GB")["flow"]["mw"], 300.0);
        assert_eq!(border("GB", "NL")["flow"]["mw"], -100.0);
        assert_eq!(border("GB", "NL")["flow"]["source"], "elexon");
    }

    #[tokio::test(start_paused = true)]
    async fn moldova_is_converted_with_its_own_central_bank_rate() {
        let app = router(Europe::new(fake(Arc::default()), true));
        request(&app, "localhost").await;
        tokio::time::sleep(std::time::Duration::from_secs(200)).await;
        let (_, body) = request(&app, "localhost").await;
        let zones = body["zones"].as_array().unwrap();
        let zone = |id: &str| zones.iter().find(|z| z["id"] == id).unwrap();
        // 1000 MDL at 20 per euro.
        assert_eq!(zone("MD")["price"]["value"], 50.0);
        assert_eq!(zone("MD")["source"], "opem");
        let note = zone("MD")["note"].as_str().unwrap();
        assert!(note.contains("1000.00 MDL at 20.0000 MDL/€"), "{note}");
        // Ukraine's price takes an ENTSO-E token.
        assert_eq!(zone("UA")["status"], "none");
        let sources = body["sources"].to_string();
        assert!(sources.contains("OPEM") && sources.contains("National Bank of Moldova"));
        assert!(!sources.contains("National Bank of Ukraine"));
    }

    #[tokio::test(start_paused = true)]
    async fn turkiye_has_a_price_only_with_an_account() {
        let read = async |europe: Europe| {
            let app = router(europe);
            request(&app, "localhost").await;
            tokio::time::sleep(std::time::Duration::from_secs(200)).await;
            let (_, body) = request(&app, "localhost").await;
            let zones = body["zones"].as_array().unwrap();
            let zone = zones.iter().find(|z| z["id"] == "TR").unwrap().clone();
            (zone, body["sources"].to_string())
        };
        let europe = || Europe::new(fake(Arc::default()), true);
        let (zone, sources) = read(europe()).await;
        assert_eq!(zone["status"], "none");
        assert!(!sources.contains("EPİAŞ"));
        let (zone, sources) = read(europe().with_epias(super::super::epias::fake())).await;
        // 2500 TRY at 50 per euro.
        assert_eq!(zone["price"]["value"], 50.0);
        assert_eq!(zone["source"], "epias");
        let note = zone["note"].as_str().unwrap();
        assert!(note.contains("2500.00 TRY at 50.0000 TRY/€"), "{note}");
        assert!(sources.contains("EPİAŞ"));
    }

    #[test]
    fn a_national_price_without_a_rate_is_not_shown() {
        let now = Utc::now();
        let zone = &national::ZONES[1];
        let entry = |start: DateTime<Utc>, value| Entry {
            values: Some(vec![Value {
                start,
                end: start + Duration::hours(1),
                value,
            }]),
            ..Entry::default()
        };
        let id = |name: &str| SeriesId {
            entity: "MD".into(),
            name: name.into(),
        };
        let mut cache = Cache::default();
        let price = entry(now - Duration::minutes(5), 1000.0);
        cache.entries.insert(id(zone.price.0), price);
        let own = OwnPrice::national(zone, &cache, now);
        assert!(own.current.is_none() && own.series.is_empty());
        assert_eq!(own.status, "pending");
        let old = entry(now - Duration::days(gb::RATE_DAYS + 1), 0.05);
        cache.entries.insert(id(zone.rate.0), old);
        assert_eq!(OwnPrice::national(zone, &cache, now).status, "unavailable");
        let fresh = entry(now - Duration::hours(20), 0.05);
        cache.entries.insert(id(zone.rate.0), fresh);
        let own = OwnPrice::national(zone, &cache, now);
        assert_eq!(own.current.unwrap().value, 50.0);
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
        let view = europe.view(&cache, Some("FR"), now, None);
        assert!(view.borders.iter().all(|b| b.flow.is_none()));
        // Each of the zone's borders once, also without values in the window.
        let borders = view.borders.iter();
        let own = borders.filter(|b| b.a == "FR" || b.b == "FR").count();
        assert_eq!(view.flow_series.len(), own);
        assert!(view.flow_series.iter().all(|f| f.points.is_empty()));
    }

    #[test]
    fn earlier_values_are_kept_and_shown_only_for_their_own_time() {
        let now = Utc::now();
        let hour = |back: i64, value| Value {
            start: now - Duration::hours(back),
            end: now - Duration::hours(back - 1),
            value,
        };
        let mut entry = Entry::default();
        assert_eq!(entry.lookback(Group::Flow, now), Duration::days(KEPT_DAYS));
        let old = vec![hour(300, 1.0), hour(30, 2.0), hour(3, 3.0)];
        entry.keep(old, false, now);
        entry.keep(vec![hour(3, 4.0), hour(2, 5.0)], true, now);
        let kept: Vec<f64> = entry.values.iter().flatten().map(|v| v.value).collect();
        // Older than what is kept is dropped, the revised hour replaced.
        assert_eq!(kept, [2.0, 4.0, 5.0]);
        assert!(entry.direct && entry.other);
        entry.read_at = Some(now);
        assert_eq!(entry.lookback(Group::Flow, now), Duration::hours(36));

        let europe = Europe::new(fake(Arc::default()), true);
        let mut cache = Cache::default();
        let id = SeriesId {
            entity: "border:DE-LU~FR".into(),
            name: FLOW.into(),
        };
        cache.entries.insert(id, entry);
        let flow = |at| {
            let view = europe.view(&cache, None, now, Some(at));
            view.borders.iter().find_map(|b| b.flow.map(|f| f.mw))
        };
        assert_eq!(flow(now - Duration::minutes(150)), Some(4.0));
        assert_eq!(flow(now - Duration::minutes(29 * 60 + 30)), Some(2.0));
        // Nothing covers this hour, so nothing is shown.
        assert_eq!(flow(now - Duration::hours(10)), None);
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
        let back = Duration::days(1);
        let (values, _) = first.read(spec, back).await.unwrap();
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

    /// ENTSO-E answers prices and flows for France only; anything else it has
    /// nothing for. The Grid API answers as `fake` does.
    fn with_platform(calls: Arc<AtomicUsize>) -> Fetch {
        use crate::live::entsoe::tests::{MW, document, period, point};
        let grid = fake(calls);
        Arc::new(move |url: reqwest::Url| {
            if url.host_str() != Some(entsoe::HOST) {
                return grid(url);
            }
            let get = |key: &str| {
                let found = url.query_pairs().find(|(k, _)| k == key);
                found.map(|(_, v)| v.into_owned()).unwrap_or_default()
            };
            let (from, to) = (get("out_Domain"), get("in_Domain"));
            let stamp = |h: i64| {
                (Utc::now() + Duration::hours(h))
                    .format("%Y-%m-%dT%H:00Z")
                    .to_string()
            };
            let france = "10YFR-RTE------C";
            let one = |unit: &str, element: &str, value| {
                let p = period(&stamp(-3), &stamp(2), "PT60M", &point(1, element, value));
                document(&from, &to, unit, &p)
            };
            let body = match get("documentType").as_str() {
                "A44" if from == france => one(
                    "<contract_MarketAgreement.type>A01</contract_MarketAgreement.type><currency_Unit.name>EUR</currency_Unit.name><price_Measure_Unit.name>MWH</price_Measure_Unit.name>",
                    "price.amount",
                    77.0,
                ),
                "A44" if from == "10Y1001C--000182" => one(
                    "<contract_MarketAgreement.type>A01</contract_MarketAgreement.type><currency_Unit.name>UAH</currency_Unit.name><price_Measure_Unit.name>MWH</price_Measure_Unit.name>",
                    "price.amount",
                    5000.0,
                ),
                "A11" if to == "10Y1001A1001A83F" => one(MW, "quantity", 300.0),
                "A11" if from == "10Y1001A1001A83F" => one(MW, "quantity", 0.0),
                "A11" if from == france => one(MW, "quantity", 500.0),
                "A11" if to == france => one(MW, "quantity", 100.0),
                "A31" if get("auction.Type") == "A01" && from == "10Y1001A1001A39I" => {
                    one(MW, "quantity", 900.0)
                }
                _ => "<Acknowledgement_MarketDocument><Reason><code>999</code></Reason></Acknowledgement_MarketDocument>".into(),
            };
            Box::pin(async move { Some(body.into_bytes()) })
        })
    }

    #[tokio::test(start_paused = true)]
    async fn entsoe_is_read_first_and_the_grid_api_fills_in() {
        let service = Europe::new(with_platform(Arc::default()), true).with_entsoe();
        let app = router(service);
        request(&app, "localhost").await;
        tokio::time::sleep(std::time::Duration::from_secs(450)).await;
        let (_, body) = request(&app, "localhost").await;
        assert_eq!(body["progress"]["read"], body["progress"]["total"]);
        assert_eq!(body["progress"]["failed"], 0);
        let find = |list: &str, keys: &[(&str, &str)]| {
            let list = body[list].as_array().unwrap();
            list.iter()
                .find(|x| keys.iter().all(|(k, v)| x[k] == *v))
                .unwrap()
                .clone()
        };
        // Direct where ENTSO-E has it, the Grid API where it has nothing.
        assert_eq!(find("zones", &[("id", "FR")])["price"]["value"], 77.0);
        assert_eq!(find("zones", &[("id", "ES")])["price"]["value"], 30.0);
        // 5000 UAH at 50 per euro.
        assert_eq!(find("zones", &[("id", "UA")])["price"]["value"], 100.0);
        // Austria's flows with Germany are filed under the country.
        assert_eq!(
            find("borders", &[("a", "AT"), ("b", "DE_LU")])["flow"]["mw"],
            300.0
        );
        // Litgrid's NTC, through the Grid API.
        let baltic = find("borders", &[("a", "LT"), ("b", "PL")]);
        assert_eq!(baltic["capacity_kind"], "ntc");
        assert_eq!(baltic["capacity_now"]["a_to_b"], 10.0);
        assert!(body["sources"].to_string().contains("Litgrid"));
        // Only ENTSO-E has Cyprus, and it has nothing here.
        assert_eq!(find("zones", &[("id", "CY")])["status"], "unavailable");
        // France is `b`: 100 MW towards it, 500 MW out of it.
        let flow = find("borders", &[("a", "DE_LU"), ("b", "FR")]);
        assert_eq!(flow["flow"]["mw"], -400.0);
        // Estonia to Latvia has no NTC, only what the auction is offered.
        let baltic = find("borders", &[("a", "EE"), ("b", "LV")]);
        assert_eq!(baltic["capacity_kind"], "offered");
        assert_eq!(baltic["capacity_now"]["a_to_b"], 900.0);
        assert!(baltic["capacity_now"]["b_to_a"].is_null());
        let sources = body["sources"].to_string();
        assert!(sources.contains("ENTSO-E Transparency Platform. Private"));
        assert!(sources.contains("via Rebase Grid API"));
    }

    #[tokio::test]
    async fn nothing_direct_and_a_failed_fallback_is_retried() {
        let platform = with_platform(Arc::default());
        let fetch: Fetch = Arc::new(move |url: reqwest::Url| {
            if url.host_str() == Some(entsoe::HOST) {
                platform(url)
            } else {
                Box::pin(async { None })
            }
        });
        let service = Europe::new(fetch, true).with_entsoe();
        let spain = service.specs.iter().find(|s| s.id.entity == "ES").unwrap();
        assert!(service.read(spain, Duration::days(1)).await.is_none());
    }

    #[tokio::test]
    async fn without_a_token_entsoe_is_never_asked() {
        let service = Europe::new(with_platform(Arc::default()), true);
        assert!(service.specs.iter().all(|s| !s.direct_only));
        let price = |zone: &str| {
            service
                .specs
                .iter()
                .find(|s| s.id.entity == zone && s.group == Group::Price)
        };
        assert!(price("CY").is_none());
        let (values, direct) = service
            .read(price("FR").unwrap(), Duration::days(1))
            .await
            .unwrap();
        assert!(!direct);
        assert_eq!(values[0].value, 30.0);
    }

    #[tokio::test]
    async fn foreign_host_is_refused_without_upstream_calls() {
        let calls = Arc::new(AtomicUsize::new(0));
        let app = super::router(Arc::new(Europe::new(fake(calls.clone()), false)));
        let (status, _) = request(&app, "attacker.example").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }
}
