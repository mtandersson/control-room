//! Which source's value is shown where there are several, the same for every
//! view. Another source fills in only what is missing, and says so.
use super::catalog::{CatalogBorder, CatalogZone, Kind, PRICE};
use super::collect::{Cache, Entry, SHOWN_HOURS, beside, merge};
use super::gb;
use super::national::{self, National};
use super::rates::{GBP, euro, in_euro, rate_at};
use super::series::{FLOW, Group, Keys, capacity_name, own_capacity};
use super::sources::Source;
use crate::store::Value as Interval;
use crate::store::{Series, Status, Value};
use chrono::{DateTime, Duration, Utc};
use chrono_tz::{Europe::London, Tz};
use serde::Serialize;

/// Provider and series, as the rights registry names them.
pub(super) type Used = (&'static str, &'static str);

/// What to credit for values of the entry.
pub(super) fn credits(entry: Option<&Entry>, group: Group) -> Vec<Used> {
    let sources = entry.map_or(&[][..], |e| &e.sources);
    let credit = |&source: &&'static str| match (source, group) {
        ("jao", Group::Capacity) => (source, "nordic-max-exchange"),
        _ => (source, group.rights()),
    };
    sources.iter().map(credit).collect()
}

/// A value in a series, in the unit of the series.
#[derive(Clone, Copy, Debug, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = LivePoint))]
pub(super) struct Point {
    #[serde(flatten)]
    pub value: Interval,
    /// Provider of this value, set only where it is not from the source of the
    /// series.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, schema(value_type = String))]
    pub source: Option<&'static str>,
}
impl From<Value> for Point {
    fn from(value: Value) -> Self {
        Self {
            value,
            source: None,
        }
    }
}

/// A zone's price in EUR.
pub(super) struct Price {
    pub status: Status,
    /// The delivery interval that is running.
    pub current: Option<Value>,
    pub series: Vec<Point>,
    /// Set where the series is not the day-ahead price from ENTSO-E.
    pub series_source: Option<&'static str>,
    /// The same for `current`, which can come from elsewhere.
    pub source: Option<&'static str>,
    /// Which measure it is and how it was converted.
    pub note: Option<String>,
    pub used: Vec<Used>,
}
/// The market index is published after its half hour has ended.
const INDEX_HOURS: i64 = 3;
impl Price {
    /// The zone's price at `now`, and the values around it. `None` where none
    /// of the sources that are read has one.
    pub fn of(zone: &CatalogZone, cache: &Cache, keys: Keys, now: DateTime<Utc>) -> Option<Self> {
        if zone.id == "GB" {
            return Some(Self::british(cache, now));
        }
        let mut national = national::ZONES.iter();
        let readable = |n: &&National| n.zone == zone.id && n.readable(keys.entsoe, keys.epias);
        if let Some(national) = national.find(readable) {
            return Some(Self::national(national, cache, now));
        }
        (zone.price && (keys.entsoe || !zone.entsoe_only))
            .then(|| Self::euro_area(zone, cache, now))
    }

    /// ENTSO-E's price. In Sweden another source fills in what it lacks.
    fn euro_area(zone: &CatalogZone, cache: &Cache, now: DateTime<Utc>) -> Self {
        let usual = cache.get(&zone.entity, PRICE);
        let second = cache.get(&zone.entity, Source::Elpriset.id());
        let values = |e: Option<&Entry>| e.map_or(&[][..], Entry::values).to_vec();
        let first = values(usual);
        let filled = beside(&first, values(second));
        let mut price = Self::new(usual.map_or(Status::Pending, Entry::status));
        if !first.is_empty() {
            price.used = credits(usual, Group::Price);
        }
        if !filled.is_empty() {
            price.used.extend(credits(second, Group::Price));
        }
        price.series = first.into_iter().map(Point::from).collect();
        price.series.extend(filled.into_iter().map(|value| Point {
            value,
            source: Some(Source::Elpriset.id()),
        }));
        price.series.sort_by_key(|p| p.value.start);
        let running = |p: &&Point| p.value.start <= now && now < p.value.end;
        let current = price.series.iter().find(running).copied();
        price.current = current.map(|p| p.value);
        price.source = current.and_then(|p| p.source);
        if price.source.is_some() {
            // The usual source may have failed, but what it lacks is here.
            price.status = second.map_or(Status::Pending, Entry::status);
        }
        if price.current.is_none() && price.status == Status::Ok {
            price.status = Status::Unavailable;
        }
        price
    }

    pub fn new(status: Status) -> Self {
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

    /// The rate for the shown time, set or kept from before. Without one, the
    /// zone's status says why.
    fn rate(entry: Option<&Entry>, zone: Tz, now: DateTime<Utc>) -> Result<Value, Status> {
        let rates = entry.map_or(&[][..], Entry::values);
        rate_at(rates, zone, now).ok_or(match entry.map_or(Status::Pending, Entry::status) {
            Status::Pending => Status::Pending,
            _ => Status::Unavailable,
        })
    }

    /// A day-ahead price in the zone's own currency, without any fallback.
    fn national(zone: &National, cache: &Cache, now: DateTime<Utc>) -> Self {
        let entry = |name| cache.get(zone.zone, name);
        let price = entry(zone.price.0);
        let mut own = Self::new(price.map_or(Status::Pending, Entry::status));
        let points = price.map_or(&[][..], Entry::values);
        if points.is_empty() {
            return own;
        }
        let rates = entry(zone.currency.series);
        let rate = match Self::rate(rates, zone.time, now) {
            Ok(rate) => rate,
            Err(status) => return Self::new(status),
        };
        own.series = in_euro(points, rates.map_or(&[], Entry::values), zone.time)
            .map(Point::from)
            .collect();
        own.source = Some(zone.price.1);
        own.series_source = own.source;
        own.used = vec![(zone.price.1, Group::Price.rights())];
        if let Some(v) = points.iter().find(|v| v.start <= now && now < v.end) {
            own.current = Some(euro(*v, rate));
            own.note = Some(format!(
                "{} · {:.2} {currency} at {:.4} {currency}/€ ({} {})",
                zone.measure,
                v.value,
                1.0 / rate.value,
                zone.currency.bank,
                rate.start.with_timezone(&zone.time).date_naive(),
                currency = zone.currency.code,
            ));
        }
        own
    }

    /// GB's day-ahead auction, else Elexon's market index.
    fn british(cache: &Cache, now: DateTime<Utc>) -> Self {
        let entry = |name| cache.get("GB", name);
        let values = |name| entry(name).map_or(&[][..], Entry::values).to_vec();
        let state = |name| entry(name).map_or(Status::Pending, Entry::status);
        let mut british = Self::new(state(gb::DAY_AHEAD));
        let rates = entry(GBP.series);
        let rate = match Self::rate(rates, London, now) {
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
        british.status = state(name);
        british.note = Some(format!(
            "{measure} · £{:.2} at {:.4} €/£ (ECB {})",
            current.value,
            rate.value,
            rate.start.date_naive()
        ));
        british.current = Some(euro(current, rate));
        // The fallback covers the running hour only; the chart keeps the
        // auction, with tomorrow's prices, whenever there is one.
        let auction = values(gb::DAY_AHEAD);
        let (chart, from) = if auction.is_empty() {
            (points, provider)
        } else {
            (auction, "neso")
        };
        british.series_source = Some(from);
        british.series = in_euro(&chart, rates.map_or(&[], Entry::values), London)
            .map(Point::from)
            .collect();
        british.source = Some(provider);
        british.used = vec![(provider, "day-ahead-price")];
        // The chart shows the auction even when the price is the index.
        if !values(gb::DAY_AHEAD).is_empty() {
            british.used.push(("neso", "day-ahead-price"));
        }
        british
    }
}

/// The sources of prices set in EUR, the best first.
pub(super) const PRICES: [&str; 3] = ["entsoe", "rebase-entsoe", "elprisetjustnu"];
/// The stored day-ahead prices of a zone in EUR, chosen as in `Price::of`: ENTSO-E
/// itself, then as passed on, and in Sweden a second source for what both lack.
pub(super) type SourcedValue = (Value, &'static str);

/// The same stored prices with the publisher of every selected interval.
pub(super) fn stored_price_points(mut found: Vec<Series>) -> (Vec<SourcedValue>, Vec<Used>) {
    let (mut values, mut points, mut used) = (Vec::new(), Vec::new(), Vec::new());
    for source in PRICES {
        let own = found.iter_mut().find(|s| s.source == source);
        let own = own.map(|s| std::mem::take(&mut s.values));
        let filled = beside(&values, own.unwrap_or_default());
        if !filled.is_empty() {
            used.push((source, Group::Price.rights()));
            points.extend(filled.iter().copied().map(|value| (value, source)));
            values = merge(values, filled);
        }
    }
    points.sort_by_key(|(value, _)| value.start);
    (points, used)
}

pub(super) fn stored_price(found: Vec<Series>) -> (Vec<Value>, Vec<Used>) {
    let (points, used) = stored_price_points(found);
    (points.into_iter().map(|(value, _)| value).collect(), used)
}

/// Grid operators' own measurements, by the name of their series.
const OPERATORS: [(&str, &str); 4] = [
    (gb::FLOW, "elexon"),
    ("svk", "svk"),
    ("fingrid", "fingrid"),
    ("energinet", "energinet"),
];

/// The newest measurement of the flow on a border, whole: the series of
/// different publishers are never mixed.
pub(super) struct Flow<'a> {
    /// Where the reading is from, and the values around it.
    pub entry: Option<&'a Entry>,
    /// Set for an operator's own measurement; the others are from ENTSO-E.
    pub operator: Option<&'static str>,
    pub reading: Option<Value>,
}
impl<'a> Flow<'a> {
    /// With `past`, only a reading that covers `now` counts.
    pub fn of(border: &CatalogBorder, cache: &'a Cache, now: DateTime<Utc>, past: bool) -> Self {
        let usual = cache.get(&border.entity, FLOW);
        let own = OPERATORS.map(|(name, id)| (cache.get(&border.entity, name), Some(id)));
        let latest = |entry: &Entry| {
            let latest = entry.values().iter().rfind(|v| v.start <= now).copied();
            latest
                .filter(|v| now - v.start < Duration::hours(SHOWN_HOURS))
                .filter(|v| !past || now < v.end)
        };
        // Of equals the last: an operator's own before ENTSO-E's, and the
        // neighbour's before Svk's.
        let found = [(usual, None)].into_iter().chain(own);
        let found = found.filter_map(|(entry, operator)| {
            Some(Self {
                entry,
                operator,
                reading: Some(latest(entry?)?),
            })
        });
        let newest = found.max_by_key(|flow| flow.reading.map(|v| v.start));
        newest.unwrap_or(Self {
            entry: usual,
            operator: None,
            reading: None,
        })
    }
}

/// Transfer capacity of a border in both directions.
pub(super) struct Capacity {
    pub kind: Kind,
    pub forward: Vec<Value>,
    pub reverse: Vec<Value>,
    pub used: Vec<Used>,
}
impl Capacity {
    /// `None` where there is no measure of it that can be read.
    pub fn of(border: &CatalogBorder, cache: &Cache, keys: Keys) -> Option<Self> {
        // Without a stated measure there is only what ENTSO-E has.
        let (entity, kind) = match &border.capacity {
            Some(c) if c.kind == Kind::Offered && !keys.entsoe => return None,
            Some(c) => (&c.entity, c.kind),
            None if keys.entsoe => (&border.entity, Kind::Ntc),
            None => return None,
        };
        let mut used = Vec::new();
        let mut read = |from: &str, to: &str, direction| {
            let mut own = Vec::new();
            // JAO's own is there sooner than what others pass on.
            if kind == Kind::Nordic {
                let id = own_capacity(from, to);
                let entry = cache.entries.get(&id);
                own = entry.map_or(&[][..], Entry::values).to_vec();
                used.extend(credits(entry, Group::Capacity));
            }
            let entry = cache.get(entity, &capacity_name(kind, direction));
            used.extend(credits(entry, Group::Capacity));
            merge(own, entry.map_or(&[][..], Entry::values).to_vec())
        };
        let forward = read(&border.a, &border.b, "forward");
        let reverse = read(&border.b, &border.a, "reverse");
        // A connection with no stated measure and no NTC has none.
        if border.capacity.is_none() && forward.is_empty() && reverse.is_empty() {
            return None;
        }
        Some(Self {
            kind,
            forward,
            reverse,
            used,
        })
    }

    /// What applied at the time.
    pub fn at(&self, when: DateTime<Utc>) -> Maximum {
        let at = |values: &[Value]| {
            let mut values = values.iter();
            let covering = values.find(|v| v.start <= when && when < v.end);
            covering.map(|v| v.value)
        };
        Maximum {
            at: when,
            a_to_b: at(&self.forward),
            b_to_a: at(&self.reverse),
        }
    }

    /// Some series lag behind the clock. The newest interval that has begun is
    /// shown, with its time, rather than nothing. With `past`, only what covers
    /// `now` counts.
    pub fn latest(&self, now: DateTime<Utc>, past: bool) -> Option<Maximum> {
        let values = || self.forward.iter().chain(&self.reverse);
        let begun = values().map(|v| v.start).filter(|&start| start <= now);
        let newest = begun.max()?;
        let running = values().any(|v| v.start == newest && now < v.end);
        if running {
            return Some(self.at(now));
        }
        let recent = now - newest < Duration::hours(SHOWN_HOURS);
        (recent && !past).then(|| self.at(newest))
    }
}

/// Maximum exchange in MW per direction. The values of several borders cannot
/// all be reached at once and must not be added together.
#[derive(Clone, Copy, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
pub(super) struct Maximum {
    /// The time the values apply to.
    pub at: DateTime<Utc>,
    /// MW from `a` to `b`. Null is not known, zero is closed.
    #[cfg_attr(test, schema(required = true))]
    pub a_to_b: Option<f64>,
    /// MW from `b` to `a`, also a positive number. Null is not known, zero is
    /// closed.
    #[cfg_attr(test, schema(required = true))]
    pub b_to_a: Option<f64>,
}

#[cfg(test)]
mod tests {
    use super::super::catalog::CATALOG;
    use super::super::rates::RATE_DAYS;
    use super::super::series::SeriesId;
    use super::*;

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
        let own = Price::national(zone, &cache, now);
        assert!(own.current.is_none() && own.series.is_empty());
        assert_eq!(own.status, Status::Pending);
        let old = entry(now - Duration::days(RATE_DAYS + 1), 0.05);
        cache.entries.insert(id(zone.currency.series), old);
        assert_eq!(
            Price::national(zone, &cache, now).status,
            Status::Unavailable
        );
        let fresh = entry(now - Duration::hours(20), 0.05);
        cache.entries.insert(id(zone.currency.series), fresh);
        let own = Price::national(zone, &cache, now);
        assert_eq!(own.current.unwrap().value, 50.0);
    }

    fn at(now: DateTime<Utc>, minutes: i64, length: i64, value: f64) -> Value {
        let start = now + Duration::minutes(minutes);
        Value::new(start, start + Duration::minutes(length), value)
    }
    fn entry(source: &'static str, values: Vec<Value>) -> Entry {
        Entry {
            values: Some(values),
            sources: vec![source],
            ..Entry::default()
        }
    }
    fn put(cache: &mut Cache, entity: &str, name: &str, entry: Entry) {
        let id = SeriesId {
            entity: entity.into(),
            name: name.into(),
        };
        cache.entries.insert(id, entry);
    }
    fn border(a: &str, b: &str) -> &'static CatalogBorder {
        let mut borders = CATALOG.borders.iter();
        borders.find(|x| x.a == a && x.b == b).unwrap()
    }

    #[test]
    fn a_second_price_fills_in_only_what_the_first_lacks() {
        let now = Utc::now();
        let zone = CATALOG.zones.iter().find(|z| z.id == "SE_1").unwrap();
        let mut cache = Cache::default();
        let first = vec![at(now, 0, 15, -1.0), at(now, 30, 15, 3.0)];
        put(&mut cache, "SE-SE1", PRICE, entry("entsoe", first));
        let second = vec![
            at(now, 0, 60, 99.0),
            at(now, 15, 15, 0.0),
            at(now, 30, 15, 99.0),
        ];
        put(
            &mut cache,
            "SE-SE1",
            "elprisetjustnu",
            entry("elprisetjustnu", second),
        );
        let price = |cache: &Cache, minutes| {
            Price::of(
                zone,
                cache,
                Keys::default(),
                now + Duration::minutes(minutes),
            )
            .unwrap()
        };
        let shown = price(&cache, 0);
        let points = shown.series.iter().map(|p| (p.value.value, p.source));
        let filled = Some("elprisetjustnu");
        let expected = [(-1.0, None), (0.0, filled), (3.0, None)];
        assert_eq!(points.collect::<Vec<_>>(), expected);
        assert_eq!((shown.current.unwrap().value, shown.source), (-1.0, None));
        let shown = price(&cache, 20);
        assert_eq!((shown.current.unwrap().value, shown.source), (0.0, filled));
        // Both sources answered, but neither has this time.
        let shown = price(&cache, 90);
        assert_eq!((shown.status, shown.current), (Status::Unavailable, None));

        // The first one fails or is outdated: its state is not the zone's.
        let mut failed = entry("entsoe", vec![at(now, -999, 15, 1.0)]);
        failed.failed = true;
        put(&mut cache, "SE-SE1", PRICE, failed);
        let shown = price(&cache, 0);
        assert_eq!((shown.status, shown.source), (Status::Ok, filled));
        assert_eq!(shown.used.len(), 2);
    }

    #[test]
    fn the_newest_flow_wins_and_of_equals_the_operators() {
        let now = Utc::now();
        let finland = border("FI", "SE_1");
        let mut cache = Cache::default();
        let mut put = |name, minutes, value| {
            let entry = entry("x", vec![at(now, minutes, 15, value)]);
            super::tests::put(&mut cache, &finland.entity, name, entry);
            let flow = Flow::of(finland, &cache, now, false);
            (flow.operator, flow.reading.map(|v| v.value))
        };
        // Too old to be the latest.
        assert_eq!(put("svk", -24 * 60, 9.0), (None, None));
        assert_eq!(put(FLOW, -60, 1.0), (None, Some(1.0)));
        assert_eq!(put("svk", -120, 2.0), (None, Some(1.0)));
        assert_eq!(put("svk", -60, 2.0), (Some("svk"), Some(2.0)));
        assert_eq!(put("fingrid", -60, 3.0), (Some("fingrid"), Some(3.0)));
        assert_eq!(put("svk", -30, 4.0), (Some("svk"), Some(4.0)));
        // At an earlier time, the one that covers it.
        let then = now - Duration::minutes(50);
        let flow = Flow::of(finland, &cache, then, true);
        assert_eq!(flow.operator, Some("fingrid"));
        assert!(Flow::of(finland, &cache, now, true).reading.is_none());
    }

    #[test]
    fn british_flow_uses_the_newest_measurement_just_after_the_hour() {
        let hour = "2027-01-01T10:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let now = hour + Duration::seconds(5);
        let border = border("FR", "GB");
        let mut cache = Cache::default();
        put(
            &mut cache,
            &border.entity,
            FLOW,
            entry("rebase-grid", vec![at(hour, 0, 60, 30.0)]),
        );
        let recent = now - Duration::seconds(30);
        put(
            &mut cache,
            &border.entity,
            gb::FLOW,
            entry("elexon", vec![at(recent, 0, 5, 300.0)]),
        );
        // At five seconds past the hour the rounded Grid measurement is newer.
        let chosen = Flow::of(border, &cache, now, false);
        assert_eq!(
            (chosen.operator, chosen.reading.unwrap().value),
            (None, 30.0)
        );
        // A newly published operator measurement now wins for the same border.
        put(
            &mut cache,
            &border.entity,
            gb::FLOW,
            entry("elexon", vec![at(hour + Duration::seconds(1), 0, 5, 300.0)]),
        );
        let chosen = Flow::of(border, &cache, now, false);
        assert_eq!(
            (chosen.operator, chosen.reading.unwrap().value),
            (Some("elexon"), 300.0)
        );
    }

    #[test]
    fn capacity_is_matched_to_its_own_interval() {
        let now = Utc::now();
        let border = border("SE_1", "SE_2");
        let mut cache = Cache::default();
        let id = own_capacity("SE_1", "SE_2");
        let own = entry("jao", vec![at(now, 0, 15, 5.0)]);
        cache.entries.insert(id, own);
        let name = capacity_name(Kind::Nordic, "forward");
        let passed_on = entry(
            "rebase-jao",
            vec![at(now, 0, 15, 6.0), at(now, 15, 15, 7.0)],
        );
        let entity = &border.capacity.as_ref().unwrap().entity;
        put(&mut cache, entity, &name, passed_on);
        let capacity = Capacity::of(border, &cache, Keys::default()).unwrap();
        let then = |minutes| {
            let found = capacity.at(now + Duration::minutes(minutes));
            (found.a_to_b, found.b_to_a)
        };
        assert_eq!(then(14), (Some(5.0), None));
        assert_eq!(then(15), (Some(7.0), None));
        assert_eq!(then(30), (None, None));
        let later = now + Duration::minutes(40);
        let latest = capacity.latest(later, false).unwrap();
        assert_eq!(
            (latest.at, latest.a_to_b),
            (now + Duration::minutes(15), Some(7.0))
        );
        assert!(capacity.latest(later, true).is_none());
        let credited = [
            ("jao", "nordic-max-exchange"),
            ("rebase-jao", "transfer-capacity"),
        ];
        assert_eq!(capacity.used, credited);
    }
}
