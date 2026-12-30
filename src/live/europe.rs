//! Europe-wide day-ahead prices, physical flows and transfer capacity from the
//! Rebase Grid API and, with a token, directly from ENTSO-E, which is then
//! read first. Great Britain's comes from its own sources (`gb`), and Ukraine,
//! Moldova and Türkiye have prices in their own currency (`national`).
//! Series are read one at a time, paced to the APIs' limits, so
//! the view fills progressively. Collection runs for as long as the server does.
//! Everything read is kept in the database; the last days of it also in memory.
use super::entsoe;
use super::gb;
use super::national::{self, National};
use super::service::{Fetch, Post, allowed_in, iso, loopback_host, url};
use crate::demo::ZONES as PLACES;
use crate::rights::PRIVATE_LIVE_EUROPE_SCOPE;
use crate::store::{Answer, Area, Key, Measure, Store, Value};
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
use std::{
    collections::BTreeMap,
    sync::{Arc, LazyLock},
};
use tokio::{sync::Mutex, time::Instant};

/// Request spacing: the keyed tier allows 240 a minute, the open tier 20 per
/// address, of which the SE1–SE4 view takes eight at once every five minutes.
const KEYED_SPACING: std::time::Duration = std::time::Duration::from_millis(300);
const OPEN_SPACING: std::time::Duration = std::time::Duration::from_millis(5500);
/// A series read from ENTSO-E takes at most two requests, so this stays under
/// 200 a minute of the 400 that one token allows.
const ENTSOE_SPACING: std::time::Duration = std::time::Duration::from_millis(600);
/// How far back values are kept in memory and the first read reaches. Earlier
/// ones are read from the database when asked for.
const KEPT_DAYS: i64 = 7;
/// Older flows and capacity are no longer shown as the latest ones.
const SHOWN_HOURS: i64 = 12;
/// How far back the selected zone's flows are served, as production is.
const FLOW_SERIES_HOURS: i64 = 30;
const RETRY: Duration = Duration::minutes(5);
/// The coupled auction's prices for tomorrow are usually out just before 13:00
/// Central European time. A zone without them is asked this often meanwhile.
const AUCTION: Duration = Duration::minutes(10);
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
impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Nordic => "nordic",
            Kind::Core => "core",
            Kind::Ntc => "ntc",
            Kind::Offered => "offered",
        }
    }
}

/// Rebase Grid entity of a map zone. Swedish zones are also known by their
/// market names, which differ from the map's ids for SE1 and SE2.
pub(super) fn grid_entity(zone: &str) -> Option<String> {
    CATALOG
        .zones
        .iter()
        .find(|z| z.id == zone || z.entity.strip_prefix("SE-") == Some(zone))
        .map(|z| z.entity.clone())
}

static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    serde_json::from_str(include_str!("europe_catalog.json")).expect("static catalog")
});

/// The id that the database knows a zone by, from any name a source uses.
pub(super) fn zone_id(name: &str) -> Option<&'static str> {
    // The virtual zones at the ends of the SouthWest Link are not on the map.
    let own = match name {
        "SE3SWL" => return Some("SE3SWL"),
        "SE4SWL" => return Some("SE4SWL"),
        "DE" => "DE_LU",
        name => name,
    };
    let mut zones = CATALOG.zones.iter();
    let named = |z: &&CatalogZone| {
        let market = z.entity.rsplit_once('-').map(|(_, name)| name);
        z.id == own || z.entity == own || market == Some(own)
    };
    zones.find(named).map(|z| z.id.as_str())
}

/// The border as stored, and the sign of a flow that is positive `a` → `b`.
pub(super) fn border(a: &str, b: &str) -> Option<(Area, f64)> {
    let (a, b) = (zone_id(a)?, zone_id(b)?);
    CATALOG.borders.iter().find_map(|border| {
        let area = || Area::Border(border.a.clone(), border.b.clone());
        if border.a == a && border.b == b {
            Some((area(), 1.0))
        } else {
            (border.a == b && border.b == a).then(|| (area(), -1.0))
        }
    })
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
    fn refresh(self) -> Duration {
        match self {
            Group::Price => Duration::hours(1),
            Group::Flow => Duration::minutes(30),
            Group::Capacity => Duration::hours(6),
        }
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
    /// What it is in the database.
    measure: Measure,
    area: Area,
    variant: &'static str,
}
impl Spec {
    /// Names its reads in the database.
    fn job(&self) -> String {
        format!("europe/{}/{}", self.id.entity, self.id.name)
    }
    fn key(&self, direct: bool) -> Key {
        Key {
            measure: self.measure,
            area: self.area.clone(),
            variant: self.variant.to_owned(),
            source: rights_provider(self.provider, direct),
            unit: self.unit,
        }
    }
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
    let spec = |group, entity: &str, name: String, provider, unit, direct, measure, area| Spec {
        id: SeriesId {
            entity: entity.to_owned(),
            name,
        },
        group,
        provider,
        unit,
        direct,
        direct_only: false,
        measure,
        area,
        variant: "",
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
                Measure::DayAheadPrice,
                Area::Zone(zone.id.clone()),
            )
        });
    }
    let zone = |id: &str| Area::Zone(id.to_owned());
    let currency = |code: &str| Area::Currency(code.to_owned());
    for (name, provider, unit, measure, area) in [
        (
            gb::DAY_AHEAD,
            "neso",
            "GBP/MWh",
            Measure::DayAheadPrice,
            zone("GB"),
        ),
        (
            gb::INDEX,
            "elexon",
            "GBP/MWh",
            Measure::MarketIndexPrice,
            zone("GB"),
        ),
        (
            gb::RATE,
            "ecb",
            "EUR/GBP",
            Measure::ExchangeRate,
            currency("GBP"),
        ),
    ] {
        let name = name.into();
        specs.push(spec(
            Group::Price,
            "GB",
            name,
            provider,
            unit,
            None,
            measure,
            area,
        ));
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
                Measure::DayAheadPrice,
                zone(own.zone),
            )
        });
        specs.push(spec(
            Group::Price,
            own.zone,
            rate.into(),
            bank,
            own.rate_unit,
            None,
            Measure::ExchangeRate,
            currency(own.currency),
        ));
    }
    for border in &catalog.borders {
        let area = Area::Border(border.a.clone(), border.b.clone());
        if border.a == "GB" || border.b == "GB" {
            specs.push(spec(
                Group::Flow,
                &border.entity,
                gb::FLOW.into(),
                "elexon",
                "MW",
                None,
                Measure::PhysicalFlow,
                area.clone(),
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
            Measure::PhysicalFlow,
            area,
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
            let area = Area::Border(from.clone(), to.clone());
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
                variant: kind.name(),
                ..spec(
                    Group::Capacity,
                    entity,
                    capacity_name(kind, direction),
                    provider,
                    "MW",
                    direct,
                    Measure::TransferCapacity,
                    area,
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
fn next_read(spec: &Spec, values: &[Value], now: DateTime<Utc>) -> Duration {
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
    usual.min(opens - now)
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
            let value = value.is_finite().then_some(value)?;
            let value = Value::new(row.valid_time, row.valid_time + step, value);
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
    due: Option<DateTime<Utc>>,
    failed: bool,
    /// Some values came from ENTSO-E itself.
    direct: bool,
    /// Some values came from elsewhere: the Grid API, or GB's own sources.
    other: bool,
    /// Everything there was until then has been read.
    covered: Option<DateTime<Utc>>,
}
impl Entry {
    /// How far back the next read reaches: over what was missed, such as while
    /// the server was stopped, and as far as is kept on the first one.
    fn lookback(&self, group: Group, now: DateTime<Utc>) -> Duration {
        let kept = Duration::days(KEPT_DAYS);
        self.covered.map_or(kept, |until| {
            let missed = (now - until).max(Duration::zero());
            (missed + Duration::hours(group.window().0)).min(kept)
        })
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
    /// Between two requests to the Grid API.
    spacing: std::time::Duration,
    entsoe: bool,
    /// Asks EPİAŞ, logged in; Türkiye has no price without it.
    epias: Option<Post>,
    catalog: &'static Catalog,
    specs: Vec<Spec>,
    /// When the Grid API may be asked next.
    grid_slot: Mutex<Option<Instant>>,
    cache: Mutex<Cache>,
    store: Store,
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

/// What a source answered.
struct Reply {
    values: Vec<Value>,
    /// ENTSO-E itself gave them.
    direct: bool,
    /// Some of the time asked for may be missing.
    partial: bool,
}

/// The Grid API's values where ENTSO-E itself has given none, in order of time,
/// and whether there are any of each.
fn merge(direct: Vec<Value>, other: Vec<Value>) -> (Vec<Value>, bool, bool) {
    let mut values = other;
    values.retain(|v| {
        let before = direct.partition_point(|d| d.start < v.end);
        before == 0 || direct[before - 1].end <= v.start
    });
    let used = (!direct.is_empty(), !values.is_empty());
    values.extend(direct);
    values.sort_by_key(|v| v.start);
    (values, used.0, used.1)
}

impl Europe {
    /// `keyed` says that `fetch` authenticates to the Grid API.
    pub fn new(fetch: Fetch, keyed: bool, store: Store) -> Self {
        let catalog = &*CATALOG;
        let specs = specs(catalog, false, false);
        Self {
            fetch,
            keyed,
            spacing: if keyed { KEYED_SPACING } else { OPEN_SPACING },
            entsoe: false,
            epias: None,
            catalog,
            specs,
            grid_slot: Mutex::default(),
            cache: Mutex::default(),
            store,
        }
    }

    /// Read ENTSO-E's series from ENTSO-E first. `fetch` must then
    /// authenticate to the Transparency Platform.
    pub fn with_entsoe(mut self) -> Self {
        self.entsoe = true;
        self.specs = specs(self.catalog, true, self.epias.is_some());
        self
    }

    /// Read Türkiye's price. `post` must log in to EPİAŞ.
    pub fn with_epias(mut self, post: Post) -> Self {
        self.epias = Some(post);
        self.specs = specs(self.catalog, self.entsoe, true);
        self
    }

    /// Restores stored series; each is read again when its own age says so.
    pub async fn restored(mut self) -> Self {
        let now = Utc::now();
        for spec in &self.specs {
            match self.stored(spec, now).await {
                Ok(entry) => {
                    let entries = &mut self.cache.get_mut().entries;
                    entries.insert(spec.id.clone(), entry);
                }
                Err(error) => {
                    eprintln!("Cannot read from the database: {error}");
                    break;
                }
            }
        }
        self
    }

    /// What the database has of the series in the days that are kept in memory.
    async fn stored(&self, spec: &Spec, now: DateTime<Utc>) -> Result<Entry, sqlx::Error> {
        let Some(read) = self.store.fetched(&spec.job()).await? else {
            return Ok(Entry::default());
        };
        let from = now - Duration::days(KEPT_DAYS) - Duration::hours(1);
        let to = now + Duration::days(KEPT_DAYS);
        let mut entry = self.within(spec, from, to).await?;
        let values = entry.values.as_deref().unwrap_or_default();
        entry.due = Some(match read.succeeded {
            Some(at) if !read.failed => at + next_read(spec, values, at),
            _ => read.attempted + RETRY,
        });
        if read.succeeded.is_none() {
            entry.values = None;
        }
        entry.failed = read.failed;
        entry.covered = read.covered.map(|(_, until)| until);
        Ok(entry)
    }

    /// The stored values that touch the range.
    async fn within(
        &self,
        spec: &Spec,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Entry, sqlx::Error> {
        let mut found = self.store.read(spec.measure, &spec.area, from, to).await?;
        let mut of = |direct| {
            let key = spec.key(direct);
            let mut found = found.iter_mut();
            let own = found.find(|s| {
                (s.source.as_str(), s.unit.as_str()) == (key.source, key.unit)
                    && s.variant == key.variant
            });
            own.map(|s| std::mem::take(&mut s.values))
                .unwrap_or_default()
        };
        // Taken first, so what only one source has is never taken twice.
        let other = of(false);
        let (values, direct, other) = merge(of(true), other);
        Ok(Entry {
            values: Some(values),
            direct,
            other,
            ..Entry::default()
        })
    }

    /// Everything around an earlier time than is kept in memory.
    async fn past(&self, at: DateTime<Utc>) -> Result<Cache, sqlx::Error> {
        let mut cache = Cache::default();
        for spec in &self.specs {
            let days = match spec.measure {
                Measure::ExchangeRate => gb::RATE_DAYS,
                _ => 2,
            };
            let (from, to) = (at - Duration::days(days), at + Duration::days(2));
            let entry = self.within(spec, from, to).await?;
            cache.entries.insert(spec.id.clone(), entry);
        }
        Ok(cache)
    }

    /// The next series to read: untried ones in priority order, then the one
    /// that has been due longest. The clock on the wall decides, because it goes
    /// on while a computer sleeps.
    fn due(&self, cache: &Cache, now: DateTime<Utc>) -> Option<&Spec> {
        let mut overdue: Option<(DateTime<Utc>, &Spec)> = None;
        for spec in &self.specs {
            let Some(due) = cache.entries.get(&spec.id).and_then(|e| e.due) else {
                return Some(spec);
            };
            // Further ahead than any wait: the clock has been set back.
            let passed = due <= now || due > now + spec.group.refresh();
            if passed && overdue.is_none_or(|(oldest, _)| due < oldest) {
                overdue = Some((due, spec));
            }
        }
        overdue.map(|(_, spec)| spec)
    }

    /// Reads the series `back` from now. The Grid API is the
    /// fallback when ENTSO-E fails, has nothing or has only outdated flows.
    async fn read(&self, spec: &Spec, back: Duration) -> Option<Reply> {
        let now = Utc::now();
        if !matches!(spec.provider, "entsoe" | "jao" | "litgrid") {
            allowed(rights_provider(spec.provider, false), spec.group.rights())?;
        }
        let whole = |points: Option<Vec<gb::Point>>| points.map(|p| (p, false));
        let own = match spec.id.name.as_str() {
            gb::DAY_AHEAD => Some(whole(gb::day_ahead(&self.fetch).await)),
            gb::INDEX => Some(whole(gb::market_index(&self.fetch, back, now).await)),
            gb::RATE => Some(whole(gb::rate(&self.fetch, "GBP", now).await)),
            gb::FLOW => Some(whole(
                gb::flow(&self.fetch, &spec.id.entity, back, now).await,
            )),
            name => national::read(&self.fetch, self.epias.as_ref(), name, back, now).await,
        };
        if let Some(points) = own {
            let value = |(start, end, value)| Value::new(start, end, value);
            return points.map(|(points, partial)| Reply {
                values: points.into_iter().map(value).collect(),
                direct: false,
                partial,
            });
        }
        let ahead = spec.group.window().1;
        let (start, end) = (now - back, now + Duration::hours(ahead));
        // The Grid API may lack some of what ENTSO-E itself would have given.
        let fallback = self.entsoe && spec.direct.is_some();
        let from = |values, direct| Reply {
            values,
            direct,
            partial: fallback && !direct,
        };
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
            return direct.map(|values| from(values, true));
        }
        let grid = self.read_grid(spec, start, end).await;
        match (grid, direct) {
            (Some(grid), _) if !grid.is_empty() => Some(from(grid, false)),
            (_, Some(direct)) if !direct.is_empty() => Some(from(direct, true)),
            // An answer without values, unless the fallback failed: then the
            // read is retried and earlier values are kept.
            (grid, _) => grid.map(|values| from(values, false)),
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
                .map(|(start, (end, value))| Value::new(start, end, value))
                .collect(),
        )
    }

    /// Waits for the Grid API's turn, whatever pace the collection keeps.
    async fn grid_turn(&self) {
        let at = {
            let mut slot = self.grid_slot.lock().await;
            let now = Instant::now();
            let at = slot.map_or(now, |next| next.max(now));
            *slot = Some(at + self.spacing);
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

    /// Reads the series and stores what it answers.
    async fn refresh(&self, spec: &Spec) {
        let asked = Utc::now();
        let back = {
            let cache = self.cache.lock().await;
            let entry = cache.entries.get(&spec.id);
            entry.map_or(Duration::days(KEPT_DAYS), |e| e.lookback(spec.group, asked))
        };
        let result = self.read(spec, back).await;
        let (now, job) = (Utc::now(), spec.job());
        match result {
            Some(reply) => {
                // Up to the last value, because what came late is still to be
                // read. A partial answer is read again from the start, and the
                // ECB gives only the latest rate.
                let whole = !reply.partial && spec.provider != "ecb";
                let until = reply.values.last().map(|v| v.end.min(asked));
                let until = until.filter(|&until| whole && until > asked - back);
                let answer = Answer {
                    covers: until.map(|until| (asked - back, until)),
                    ..Answer::new(&job, vec![(spec.key(reply.direct), reply.values)])
                };
                self.store.save(answer, now).await;
            }
            None => self.store.save_failure(&job, now).await,
        }
        let stored = self.stored(spec, now).await;
        let mut cache = self.cache.lock().await;
        let entry = cache.entries.entry(spec.id.clone()).or_default();
        match stored {
            Ok(stored) => *entry = stored,
            Err(error) => {
                eprintln!("Cannot read from the database: {error}");
                entry.failed = true;
                entry.due = Some(now + RETRY);
            }
        }
    }

    /// Reads each series when it is due, for as long as the server runs.
    pub async fn collect(self: Arc<Self>) {
        loop {
            let mut spacing = self.spacing;
            let next = {
                let mut cache = self.cache.lock().await;
                let now = Utc::now();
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
                    if let Some(spec) = this.specs.iter().find(|s| s.id == id) {
                        this.refresh(spec).await;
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
        let now = Utc::now();
        let kept = now - Duration::days(KEPT_DAYS - 2);
        let Some(at) = at.filter(|&at| at < kept) else {
            return self.view(&cache, zone, now, at);
        };
        let progress = self.progress(&cache);
        drop(cache);
        // Without the grant, nothing stored is shown either.
        let past = match allowed("rebase-entsoe", "physical-flow") {
            Some(_) => self.past(at).await.unwrap_or_else(|error| {
                eprintln!("Cannot read from the database: {error}");
                Cache::default()
            }),
            None => Cache::default(),
        };
        Snapshot {
            progress,
            ..self.view(&past, zone, now, Some(at))
        }
    }

    fn progress(&self, cache: &Cache) -> Progress {
        let answered = |e: &&Entry| e.values.is_some() || e.failed;
        Progress {
            keyed: self.keyed,
            read: cache.entries.values().filter(answered).count(),
            failed: cache.entries.values().filter(|e| e.failed).count(),
            total: self.specs.len(),
        }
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
        Snapshot {
            mode: "private-live-europe",
            generated_at,
            at: at_time,
            progress: self.progress(cache),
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
    // Nothing has happened after now.
    let at = selection
        .at
        .map(|at| at.clamp(DateTime::UNIX_EPOCH, Utc::now()));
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

    async fn service(fetch: Fetch) -> Europe {
        let mut service = Europe::new(fetch, true, Store::in_memory().await.unwrap());
        service.spacing = std::time::Duration::ZERO;
        service
    }

    /// The routes once everything has been read.
    async fn router(service: Europe) -> Router {
        for spec in &service.specs {
            service.refresh(spec).await;
        }
        super::router(Arc::new(service))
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
        let catalog = &*CATALOG;
        for zone in &catalog.zones {
            assert!(PLACES.iter().any(|p| p.id == zone.id), "{}", zone.id);
        }
        for border in &catalog.borders {
            for end in [&border.a, &border.b] {
                assert!(catalog.zones.iter().any(|z| &z.id == end), "{end}");
            }
        }
        let ids: std::collections::BTreeSet<_> = specs(&CATALOG, true, true)
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(ids.len(), specs(&CATALOG, true, true).len());
    }

    #[tokio::test]
    async fn collection_keeps_its_pace_and_goes_on_when_nobody_looks() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut service = service(fake(calls.clone())).await;
        service.spacing = std::time::Duration::from_millis(20);
        let service = Arc::new(service);
        let started = Instant::now();
        let task = tokio::spawn(service.clone().collect());
        while calls.load(Ordering::SeqCst) < 10 {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
        task.abort();
        assert!(started.elapsed() >= service.spacing * 9);

        for spec in &service.specs {
            service.refresh(spec).await;
        }
        let cache = service.cache.lock().await;
        assert!(service.due(&cache, Utc::now()).is_none());
        let later = Utc::now() + Duration::hours(1);
        assert!(service.due(&cache, later).is_some());
        // The clock has been set back by a day.
        let earlier = Utc::now() - Duration::days(1);
        assert!(service.due(&cache, earlier).is_some());
    }

    #[test]
    fn tomorrows_prices_are_asked_for_more_often_until_they_are_out() {
        let specs = specs(&CATALOG, true, true);
        let find = |group, name| {
            let mut specs = specs.iter();
            specs
                .find(|s| s.group == group && s.id.name == name)
                .unwrap()
        };
        let price = find(Group::Price, PRICE);
        let at = |time: &str| -> DateTime<Utc> { time.parse().unwrap() };
        let until = |end: &str| [Value::new(at(end) - Duration::hours(1), at(end), 1.0)];
        let minutes = |spec, end, now| next_read(spec, &until(end), at(now)).num_minutes();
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

    #[tokio::test]
    async fn values_keep_their_direction_and_measure() {
        let app = router(service(fake(Arc::default())).await).await;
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
    async fn britain_comes_from_its_own_sources_in_euro() {
        let app = router(service(fake(Arc::default())).await).await;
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

    #[tokio::test]
    async fn moldova_is_converted_with_its_own_central_bank_rate() {
        let app = router(service(fake(Arc::default())).await).await;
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

    #[tokio::test]
    async fn turkiye_has_a_price_only_with_an_account() {
        let read = async |europe: Europe| {
            let app = router(europe).await;
            let (_, body) = request(&app, "localhost").await;
            let zones = body["zones"].as_array().unwrap();
            let zone = zones.iter().find(|z| z["id"] == "TR").unwrap().clone();
            (zone, body["sources"].to_string())
        };
        let europe = || service(fake(Arc::default()));
        let (zone, sources) = read(europe().await).await;
        assert_eq!(zone["status"], "none");
        assert!(!sources.contains("EPİAŞ"));
        let (zone, sources) = read(europe().await.with_epias(super::super::epias::fake())).await;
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
            values: Some(vec![Value::new(start, start + Duration::hours(1), value)]),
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
        let europe = service(fake(Arc::default())).await;
        let now = Utc::now();
        let mut cache = Cache::default();
        let start = now - Duration::days(2);
        cache.entries.insert(
            SeriesId {
                entity: "border:DE-LU~FR".into(),
                name: FLOW.into(),
            },
            Entry {
                values: Some(vec![Value::new(start, start + Duration::hours(1), 1.0)]),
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

    #[tokio::test]
    async fn earlier_values_are_kept_and_shown_only_for_their_own_time() {
        // To the second, as they are stored.
        let now = DateTime::from_timestamp(Utc::now().timestamp(), 0).unwrap();
        let hour = |back: i64, value| {
            let start = now - Duration::hours(back);
            Value::new(start, start + Duration::hours(1), value)
        };
        let europe = service(fake(Arc::default())).await.with_entsoe();
        let mut specs = europe.specs.iter();
        let id = "border:DE-LU~FR";
        let spec = specs
            .find(|s| s.id.entity == id && s.id.name == FLOW)
            .unwrap();
        let save = async |values, direct| {
            let job = spec.job();
            let answer = Answer {
                covers: Some((now - Duration::hours(36), now)),
                ..Answer::new(&job, vec![(spec.key(direct), values)])
            };
            europe.store.save(answer, now).await;
        };
        save(vec![hour(300, 1.0), hour(30, 2.0), hour(3, 3.0)], false).await;
        save(vec![hour(3, 4.0), hour(2, 5.0)], true).await;
        let entry = europe.stored(spec, now).await.unwrap();
        let kept: Vec<f64> = entry.values.iter().flatten().map(|v| v.value).collect();
        // ENTSO-E's own come before the Grid API's for the same hour.
        assert_eq!(kept, [2.0, 4.0, 5.0]);
        assert!(entry.direct && entry.other);
        assert_eq!(entry.lookback(Group::Flow, now), Duration::hours(36));
        let later = now + Duration::hours(10);
        assert_eq!(entry.lookback(Group::Flow, later), Duration::hours(46));
        let first = Entry::default().lookback(Group::Flow, now);
        assert_eq!(first, Duration::days(KEPT_DAYS));

        let mut cache = europe.cache.lock().await;
        cache.entries.insert(spec.id.clone(), entry);
        drop(cache);
        let flow = async |at| {
            let view = europe.snapshot(None, Some(at)).await;
            view.borders.iter().find_map(|b| b.flow.map(|f| f.mw))
        };
        assert_eq!(flow(now - Duration::minutes(150)).await, Some(4.0));
        let at = now - Duration::minutes(29 * 60 + 30);
        assert_eq!(flow(at).await, Some(2.0));
        // Nothing covers this hour, so nothing is shown.
        assert_eq!(flow(now - Duration::hours(10)).await, None);
        // Longer ago than what is in memory.
        let at = now - Duration::minutes(299 * 60 + 30);
        assert_eq!(flow(at).await, Some(1.0));
        assert_eq!(flow(now - Duration::hours(298)).await, None);
    }

    #[tokio::test]
    async fn stored_series_survive_a_restart_and_are_not_read_again() {
        let first = service(fake(Arc::default())).await;
        let spec = &first.specs[0];
        first.refresh(spec).await;
        let before = first.cache.lock().await.entries[&spec.id].values.clone();
        assert!(before.as_ref().is_some_and(|v| !v.is_empty()));

        let start = || Europe::new(fake(Arc::default()), true, first.store.clone()).restored();
        let second = start().await;
        let cache = second.cache.lock().await;
        assert_eq!(cache.entries[&spec.id].values, before);
        // Fresh enough: the next read is for something else.
        assert_ne!(second.due(&cache, Utc::now()).unwrap().id, spec.id);
        // Not after a while, and then from where the last one ended.
        first.store.age(Duration::days(2)).await;
        let entry = &start().await.cache.into_inner().entries[&spec.id];
        assert!(entry.due.unwrap() < Utc::now());
        assert_eq!(entry.lookback(Group::Price, Utc::now()).num_hours(), 72);
    }

    #[tokio::test]
    async fn what_was_not_read_is_asked_for_again() {
        // Moldova's exchange fails for all days but today, and flows are empty.
        let other = fake(Arc::default());
        let fetch: Fetch = Arc::new(move |url: reqwest::Url| {
            let today = Utc::now().with_timezone(&chrono_tz::Europe::Chisinau);
            let today = format!("Data={}", today.date_naive());
            let old = url.host_str() == Some("opem.md") && !url.as_str().contains(&today);
            let flow = url.path().contains(FLOW);
            let answer = other(url);
            Box::pin(async move {
                let mut body: Vec<u8> = answer.await.filter(|_| !old)?;
                if flow {
                    let mut page: Json_ = serde_json::from_slice(&body).ok()?;
                    page["points"] = json!([]);
                    body = serde_json::to_vec(&page).ok()?;
                }
                Some(body)
            })
        });
        let service = service(fetch).await;
        let find = |test: &dyn Fn(&Spec) -> bool| service.specs.iter().find(|s| test(s)).unwrap();
        let moldova = find(&|s| s.provider == "opem");
        let flow = find(&|s| s.id.name == FLOW);
        let france = find(&|s| s.id.entity == "FR" && s.id.name == PRICE);
        for (spec, days) in [(moldova, KEPT_DAYS), (flow, KEPT_DAYS), (france, 1)] {
            service.refresh(spec).await;
            let entry = &service.cache.lock().await.entries[&spec.id];
            assert!(!entry.failed);
            let back = entry.lookback(spec.group, Utc::now()).num_hours();
            assert_eq!(back, 24 * days, "{}", spec.id.entity);
        }
    }

    #[test]
    fn a_zone_is_known_by_the_names_that_sources_use() {
        for (name, id) in [
            ("SE1", "SE_1"),
            ("SE-SE1", "SE_1"),
            ("SE_1", "SE_1"),
            ("SE3", "SE3"),
            ("DK1", "DK_1"),
            ("DK2", "DK2"),
            ("NO4", "NO_4"),
            ("DE", "DE_LU"),
            ("SEM", "IE_SEM"),
            ("SE3SWL", "SE3SWL"),
        ] {
            assert_eq!(zone_id(name), Some(id));
        }
        assert_eq!(zone_id("XX"), None);
        // Stored the way the map has it, whichever way the source counts.
        let stored = Area::Border("FI".into(), "SE_1".into());
        assert_eq!(border("SE1", "FI"), Some((stored.clone(), -1.0)));
        assert_eq!(border("FI", "SE1"), Some((stored, 1.0)));
        assert_eq!(border("SE1", "DE"), None);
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

    #[tokio::test]
    async fn entsoe_is_read_first_and_the_grid_api_fills_in() {
        let service = service(with_platform(Arc::default())).await.with_entsoe();
        let app = router(service).await;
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
        let service = service(fetch).await.with_entsoe();
        let spain = service.specs.iter().find(|s| s.id.entity == "ES").unwrap();
        assert!(service.read(spain, Duration::days(1)).await.is_none());
    }

    #[tokio::test]
    async fn without_a_token_entsoe_is_never_asked() {
        let service = service(with_platform(Arc::default())).await;
        assert!(service.specs.iter().all(|s| !s.direct_only));
        let price = |zone: &str| {
            service
                .specs
                .iter()
                .find(|s| s.id.entity == zone && s.group == Group::Price)
        };
        assert!(price("CY").is_none());
        let reply = service
            .read(price("FR").unwrap(), Duration::days(1))
            .await
            .unwrap();
        assert!(!reply.direct);
        assert_eq!(reply.values[0].value, 30.0);
    }

    #[tokio::test]
    async fn foreign_host_is_refused_without_upstream_calls() {
        let calls = Arc::new(AtomicUsize::new(0));
        let app = super::router(Arc::new(service(fake(calls.clone())).await));
        let (status, _) = request(&app, "attacker.example").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }
}
