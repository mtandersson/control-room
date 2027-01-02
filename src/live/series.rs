//! Every series that is collected: what it is in the database, where it is read
//! and how often.
use super::catalog::{
    Catalog, CatalogBorder, Kind, PRICE, border as border_area, grid_entity, zone_id,
};
use super::collect::RETRY;
use super::rates::{self, Currency};
use super::sources::{self, Source};
use super::{elma, gb, national};
use crate::store::{Area, Key, Measure, Value};
use chrono::{DateTime, Duration, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Europe::Brussels;

/// How far back values are kept in memory and the first read reaches. Earlier
/// ones are read from the database when asked for.
pub(super) const KEPT_DAYS: i64 = 7;
/// The coupled auction's prices for tomorrow are usually out just before 13:00
/// Central European time. A zone without them is asked this often meanwhile.
const AUCTION: Duration = Duration::minutes(10);
/// Minutes after midnight between which that is done.
const AUCTION_MINUTES: (i64, i64) = (12 * 60 + 45, 15 * 60);
/// Elma's prices for tomorrow come once a day. They are asked for this often
/// from the first of these hours (UTC) until they are out, or the last.
const ELMA: Duration = Duration::hours(1);
const ELMA_HOURS: (i64, i64) = (10, 18);
pub(super) const FLOW: &str = "exchange.physical_flow.physical_flow";
pub(super) const LOAD: &str = "consumption.realised_load.total_load";

/// The optional sources that there is a key for.
#[derive(Clone, Copy, Default)]
pub(super) struct Keys {
    pub entsoe: bool,
    pub epias: bool,
    pub fingrid: bool,
}

/// Order is collection priority.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Group {
    Price,
    /// Of the euro, for converting or displaying prices in another currency.
    Rate,
    Flow,
    Capacity,
    /// Of the Swedish zones, as the two below.
    Load,
    Settlement,
    Monthly,
}
impl Group {
    pub fn rights(self) -> &'static str {
        match self {
            Group::Price => "day-ahead-price",
            Group::Rate => "exchange-rate",
            Group::Flow => "physical-flow",
            Group::Capacity => "transfer-capacity",
            Group::Load => "total-load",
            Group::Settlement => "settlement-consumption",
            Group::Monthly => "monthly-use",
        }
    }
    /// How long values are kept in memory.
    pub fn kept(self) -> Duration {
        Duration::days(match self {
            Group::Settlement => sources::SETTLED_DAYS,
            Group::Monthly => 500,
            // The oldest prices may need one from before a holiday.
            Group::Rate => KEPT_DAYS + rates::RATE_DAYS,
            _ => KEPT_DAYS,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct SeriesId {
    pub entity: String,
    pub name: String,
}
pub(super) struct Spec {
    pub id: SeriesId,
    /// Names its reads in the database. Series that one read gives share it.
    pub job: String,
    pub group: Group,
    /// Publisher as the Grid API names it.
    pub provider: &'static str,
    pub unit: &'static str,
    /// Set where it comes from a source of Sweden's own instead.
    pub own: Option<Source>,
    /// How to read it from ENTSO-E itself, where that is possible.
    pub direct: Option<Direct>,
    /// The Grid API does not have it.
    pub direct_only: bool,
    /// What it is in the database.
    pub measure: Measure,
    pub area: Area,
    pub variant: &'static str,
    /// Read before the others when due, for the zones shown in most detail.
    pub first: bool,
    /// Where its history starts, if all of it is to be read.
    pub since: Option<NaiveDate>,
}
impl Spec {
    /// How far back the first read goes, and any later one at most.
    pub fn reach(&self, now: DateTime<Utc>) -> Duration {
        let kept = self.group.kept();
        self.since.map_or(kept, |day| {
            kept.max(now - day.and_time(NaiveTime::MIN).and_utc())
        })
    }
    /// The source of its values, read from ENTSO-E itself or not.
    pub fn source(&self, direct: bool) -> &'static str {
        match self.own {
            Some(own) => own.id(),
            None => rights_provider(self.provider, direct),
        }
    }
    pub fn key(&self, direct: bool) -> Key {
        Key {
            measure: self.measure,
            area: self.area.clone(),
            variant: self.variant.to_owned(),
            source: self.source(direct),
            unit: self.unit,
        }
    }
    /// Read seldom, as its site asks for.
    fn elma(&self) -> bool {
        self.id.name == elma::PRICE
    }
    /// How long after a read at `now` that failed it is tried again.
    pub fn retry(&self, now: DateTime<Utc>) -> Duration {
        if self.elma() {
            elma_wait(false, now)
        } else {
            RETRY
        }
    }
    /// Whether to ask for missing earlier values again at `now`, when a read
    /// at `tried` did not get them all: once a day where that is a burden.
    pub fn history_again(&self, tried: DateTime<Utc>, now: DateTime<Utc>) -> bool {
        !self.elma() || now - tried >= Duration::hours(20)
    }
    pub fn refresh(&self) -> Duration {
        match (self.own, self.group) {
            _ if self.elma() => Duration::days(1),
            (Some(own), _) => own.refresh(),
            (None, Group::Load) => Duration::minutes(5),
            (None, Group::Price | Group::Rate) => Duration::hours(1),
            (None, Group::Flow) => Duration::minutes(30),
            (None, _) => Duration::hours(6),
        }
    }
    /// Hours before and after now that each read spans.
    pub fn window(&self) -> (i64, i64) {
        match (self.own, self.group) {
            (Some(own), _) => (own.again(), 0),
            (None, Group::Price) => (24, 48),
            (None, Group::Rate) => (24, 0),
            (None, Group::Capacity) => (36, 24),
            (None, _) => (36, 0),
        }
    }
}

/// ENTSO-E area codes of a series.
#[derive(Clone)]
pub(super) enum Direct {
    /// Area and the currency its price is set in.
    Price(String, &'static str),
    /// Net of both directions, positive `from` → `to`.
    Flow(String, String),
    Ntc(String, String),
    Offered(String, String),
}

/// Names the reads of a series in the database.
pub(super) fn job(entity: &str, name: &str) -> String {
    format!("europe/{entity}/{name}")
}

/// An ENTSO-E token adds what only it can read: zones the Grid API lacks, and
/// NTC on connections it has no capacity measure for. An EPİAŞ account adds
/// Türkiye, and a Fingrid key its measurements.
pub(super) fn specs(catalog: &Catalog, keys: Keys) -> Vec<Spec> {
    let Keys { entsoe, epias, .. } = keys;
    let spec = |group, entity: &str, name: String, provider, unit, direct, measure, area| Spec {
        job: job(entity, &name),
        id: SeriesId {
            entity: entity.to_owned(),
            name,
        },
        group,
        own: None,
        first: false,
        since: None,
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
    let mut specs = swedish(catalog, keys.fingrid);
    for zone in catalog
        .zones
        .iter()
        .filter(|z| z.price && (entsoe || !z.entsoe_only))
    {
        specs.push(Spec {
            direct_only: zone.entsoe_only,
            first: zone.entity.starts_with("SE-"),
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
        if zone.entity.starts_with("SE-") {
            specs.push(Spec {
                first: true,
                ..spec(
                    Group::Load,
                    &zone.entity,
                    LOAD.into(),
                    "entsoe",
                    "MW",
                    None,
                    Measure::Load,
                    Area::Zone(zone.id.clone()),
                )
            });
        }
    }
    let zone = |id: &str| Area::Zone(id.to_owned());
    let rate = |zone: &str, currency: &Currency| Spec {
        since: (currency.source == "ecb").then_some(rates::ECB_SINCE),
        ..spec(
            Group::Rate,
            zone,
            currency.series.into(),
            currency.source,
            currency.unit,
            None,
            Measure::ExchangeRate,
            Area::Currency(currency.code.to_owned()),
        )
    };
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
    specs.push(rate("GB", &rates::GBP));
    // Independent of the auction's currency or any optional price reader.
    specs.push(rate("SE", &rates::SEK));
    for own in national::ZONES.iter().filter(|n| n.readable(entsoe, epias)) {
        let direct = own
            .needs_entsoe()
            .then(|| Direct::Price(eic(own.zone), own.currency.code));
        let (price, publisher) = own.price;
        specs.push(Spec {
            direct_only: own.needs_entsoe(),
            since: (price == elma::PRICE).then_some(elma::SINCE),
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
        specs.push(rate(own.zone, own.currency));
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

/// What Sweden's own sources have.
fn swedish(catalog: &Catalog, fingrid: bool) -> Vec<Spec> {
    let spec = |own: Source, job: String, entity: &str, name: &str, group, measure, area| Spec {
        id: SeriesId {
            entity: entity.to_owned(),
            name: name.to_owned(),
        },
        job,
        group,
        provider: own.id(),
        unit: match group {
            Group::Price => "EUR/MWh",
            Group::Settlement | Group::Monthly => "GWh",
            _ => "MW",
        },
        own: Some(own),
        direct: None,
        direct_only: false,
        measure,
        area,
        variant: if group == Group::Capacity {
            "nordic"
        } else {
            ""
        },
        first: true,
        since: None,
    };
    let mut specs = Vec::new();
    for own in [Source::Svk, Source::Fingrid, Source::Energinet] {
        if own == Source::Fingrid && !fingrid {
            continue;
        }
        for (a, b) in own.borders() {
            let (area, _) = border_area(a, b).expect("Swedish borders are on the map");
            let mut borders = catalog.borders.iter();
            let same = |x: &&CatalogBorder| area == Area::Border(x.a.clone(), x.b.clone());
            let entity = borders
                .find(same)
                .expect("the area is one of them")
                .entity
                .clone();
            let job = format!("se/flow/{}", own.id());
            let measure = Measure::PhysicalFlow;
            specs.push(spec(
                own,
                job,
                &entity,
                own.id(),
                Group::Flow,
                measure,
                area,
            ));
        }
    }
    let ends = super::parse::BORDERS.into_iter();
    for (a, b) in ends.chain([sources::SOUTHWEST]) {
        for (from, to) in [(a, b), (b, a)] {
            let id = |name| zone_id(name).expect("Swedish borders have ids").to_owned();
            let area = Area::Border(id(from), id(to));
            let id = own_capacity(&id(from), &id(to));
            let (group, measure) = (Group::Capacity, Measure::TransferCapacity);
            let job = "se/capacity".to_owned();
            specs.push(spec(
                Source::Jao,
                job,
                &id.entity,
                &id.name,
                group,
                measure,
                area,
            ));
        }
    }
    for name in sources::ZONES {
        let entity = grid_entity(name).expect("Swedish zones are on the map");
        let area = Area::Zone(zone_id(name).expect("Swedish zones have ids").to_owned());
        specs.push(spec(
            Source::Elpriset,
            format!("se/price/elprisetjustnu/{name}"),
            &entity,
            Source::Elpriset.id(),
            Group::Price,
            Measure::DayAheadPrice,
            area.clone(),
        ));
        specs.push(spec(
            Source::Esett,
            format!("se/settlement/{name}"),
            &entity,
            Source::Esett.id(),
            Group::Settlement,
            Measure::DailyConsumption,
            area.clone(),
        ));
        specs.push(spec(
            Source::Scb,
            "se/monthly".to_owned(),
            &entity,
            Source::Scb.id(),
            Group::Monthly,
            Measure::MonthlyConsumption,
            area,
        ));
    }
    specs
}

/// JAO's own capacity from one zone to another.
pub(super) fn own_capacity(from: &str, to: &str) -> SeriesId {
    SeriesId {
        entity: format!("{from}>{to}"),
        name: Source::Jao.id().to_owned(),
    }
}

pub(super) fn capacity_name(kind: Kind, direction: &str) -> String {
    let base = match kind {
        Kind::Nordic => "flow_based.flow_based_max_exchange.nordic",
        Kind::Core => "flow_based.flow_based_max_exchange.core",
        Kind::Ntc => "ntc_atc.day_ahead_ntc",
        Kind::Offered => "offered.day_ahead_implicit",
    };
    format!("exchange_capacity.{base}.{direction}")
}

/// How long until Elma is asked again, `done` when tomorrow's prices are out.
fn elma_wait(done: bool, now: DateTime<Utc>) -> Duration {
    let midnight = now.date_naive().and_time(NaiveTime::MIN).and_utc();
    let [opens, closes] = [ELMA_HOURS.0, ELMA_HOURS.1].map(|h| midnight + Duration::hours(h));
    if now < opens {
        opens - now
    } else if done || now >= closes {
        opens + Duration::days(1) - now
    } else {
        ELMA
    }
}

/// How long after a successful read at `now` the series is read again.
pub(super) fn next_read(spec: &Spec, values: &[Value], now: DateTime<Utc>) -> Duration {
    let usual = spec.refresh();
    if spec.elma() {
        let tomorrow = now.date_naive().and_time(NaiveTime::MIN).and_utc() + Duration::days(1);
        return elma_wait(values.iter().any(|v| v.end > tomorrow), now);
    }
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
        ("elma", _) => "elma",
        (_, true) => "entsoe",
        (_, false) => "rebase-entsoe",
    }
}

#[cfg(test)]
mod tests {
    use super::super::catalog::CATALOG;
    use super::*;
    use crate::places::ZONES as PLACES;

    fn every() -> Vec<Spec> {
        let keys = Keys {
            entsoe: true,
            epias: true,
            fingrid: true,
        };
        specs(&CATALOG, keys)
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
        let ids: std::collections::BTreeSet<_> = every().into_iter().map(|s| s.id).collect();
        assert_eq!(ids.len(), every().len());
    }

    #[test]
    fn elma_is_asked_a_few_times_a_day_only() {
        let specs = every();
        let price = specs.iter().find(|s| s.id.name == elma::PRICE).unwrap();
        let at = |time: &str| -> DateTime<Utc> { time.parse().unwrap() };
        let wait = |end: &str, now| {
            let last = Value::new(at(end) - Duration::hours(1), at(end), 1.0);
            next_read(price, &[last], at(now)).num_minutes()
        };
        let (today, tomorrow) = ("2030-01-15T00:00:00Z", "2030-01-16T00:00:00Z");
        assert_eq!(wait(today, "2030-01-14T00:30:00Z"), 9 * 60 + 30);
        assert_eq!(wait(today, "2030-01-14T10:00:00Z"), 60);
        assert_eq!(wait(tomorrow, "2030-01-14T12:00:00Z"), 22 * 60);
        assert_eq!(wait(today, "2030-01-14T18:00:00Z"), 16 * 60);
        // Never longer than the clock is trusted for.
        assert!(wait(tomorrow, "2030-01-14T10:00:00Z") <= price.refresh().num_minutes());
        // The same hours when reading fails.
        let retry = |now| price.retry(at(now)).num_minutes();
        assert_eq!(retry("2030-01-14T12:00:00Z"), 60);
        assert_eq!(retry("2030-01-14T19:00:00Z"), 15 * 60);
        assert_eq!(retry("2030-01-14T03:00:00Z"), 7 * 60);
        let tried = at("2030-01-14T10:30:00Z");
        assert!(!price.history_again(tried, at("2030-01-14T18:00:00Z")));
        assert!(price.history_again(tried, at("2030-01-15T10:00:00Z")));
        assert_eq!(price.reach(at("2025-04-11T00:00:00Z")).num_days(), 30);
    }

    #[test]
    fn tomorrows_prices_are_asked_for_more_often_until_they_are_out() {
        let specs = every();
        let find = |group, name| {
            let mut specs = specs.iter();
            specs
                .find(|s| s.group == group && s.id.name == name && s.own.is_none())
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
        let rate = find(Group::Rate, rates::GBP.series);
        assert_eq!(minutes(rate, today, "2026-07-14T10:50:00Z"), 60);
    }
}
