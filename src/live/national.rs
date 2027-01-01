//! Day-ahead prices set in a national currency, outside the euro auctions that
//! the other zones' prices come from:
//!
//! - Ukraine: the hryvnia price ENTSO-E publishes, needs its token
//! - Moldova: the leu price of the exchange OPEM, no key
//! - Iceland: the króna price of the exchange Elma, no key (`elma`)
//! - Türkiye: the lira price of the exchange EPİAŞ, needs an account (`epias`)
//!
//! Each is converted with a central bank rate (`rates`).
use super::catalog::PRICE;
use super::elma;
use super::epias;
use super::gb::{self, Point};
use super::net::{Fetch, Post, url};
use super::rates::{self, Currency};
use chrono::{DateTime, Days, Duration, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::{
    Atlantic::Reykjavik,
    Europe::{Chisinau, Istanbul, Kyiv, London},
    Tz,
};
use roxmltree::{Document, Node};
use std::collections::BTreeMap;

const OPEM: &str = "https://opem.md/tranzactionare-rezultate/RezultatePZU/export/xml";

const OPEM_PRICE: &str = "opem.day_ahead";
const EPIAS_PRICE: &str = "epias.day_ahead";

pub(super) struct National {
    /// Zone id, which is also the entity of its series in the cache.
    pub zone: &'static str,
    pub currency: &'static Currency,
    /// Series name and rights provider of the price.
    pub price: (&'static str, &'static str),
    pub price_unit: &'static str,
    /// Where the price comes from, in words.
    pub measure: &'static str,
    pub time: Tz,
}
impl National {
    /// ENTSO-E is the only source, so a token is needed.
    pub fn needs_entsoe(&self) -> bool {
        self.price.0 == PRICE
    }
    /// Whether the price can be read with the credentials there are.
    pub fn readable(&self, entsoe: bool, epias: bool) -> bool {
        match self.price.0 {
            PRICE => entsoe,
            EPIAS_PRICE => epias,
            _ => true,
        }
    }
}

pub(super) const ZONES: [National; 4] = [
    National {
        zone: "UA",
        currency: &rates::UAH,
        price: (PRICE, "entsoe"),
        price_unit: "UAH/MWh",
        measure: "Ukrainian day-ahead via ENTSO-E",
        time: Kyiv,
    },
    National {
        zone: "MD",
        currency: &rates::MDL,
        price: (OPEM_PRICE, "opem"),
        price_unit: "MDL/MWh",
        measure: "Moldovan day-ahead from OPEM",
        time: Chisinau,
    },
    National {
        zone: "IS",
        currency: &rates::ISK,
        price: (elma::PRICE, "elma"),
        price_unit: "ISK/MWh",
        measure: "Icelandic day-ahead from Elma",
        time: Reykjavik,
    },
    National {
        zone: "TR",
        currency: &rates::TRY,
        price: (EPIAS_PRICE, "epias"),
        price_unit: "TRY/MWh",
        measure: "Turkish day-ahead from EPİAŞ",
        time: Istanbul,
    },
];

/// A day-ahead price set in another currency than the euro.
pub(super) struct Foreign {
    pub zone: &'static str,
    /// Series name and rights provider of the price.
    pub price: (&'static str, &'static str),
    pub currency: &'static Currency,
    pub time: Tz,
}

/// The zone's price, if it is one of those.
pub(super) fn foreign(zone: &str) -> Option<Foreign> {
    if zone == "GB" {
        return Some(Foreign {
            zone: "GB",
            price: (gb::DAY_AHEAD, "neso"),
            currency: &rates::GBP,
            time: London,
        });
    }
    let own = ZONES.iter().find(|n| n.zone == zone)?;
    Some(Foreign {
        zone: own.zone,
        price: own.price,
        currency: own.currency,
        time: own.time,
    })
}

/// The exchanges that take more than a `Fetch` to read.
#[derive(Default)]
pub(super) struct Exchanges {
    /// Asks EPİAŞ, logged in; Türkiye has no price without it.
    pub epias: Option<Post>,
    /// Asks Elma for earlier days than its page has.
    pub elma: Option<elma::Call>,
    /// The one direct rate-limited supplemental border-flow reader.
    pub energinet: Option<super::energinet_limit::Reader>,
}

/// Reads a series that is neither the Grid API's nor ENTSO-E's; the outer
/// `None` says that `name` is not one of these. The flag says that some of the
/// days could not be read.
pub(super) async fn read(
    fetch: &Fetch,
    exchanges: &Exchanges,
    name: &str,
    back: Duration,
    now: DateTime<Utc>,
) -> Option<Option<(Vec<Point>, bool)>> {
    let whole = |points: Option<Vec<Point>>| points.map(|p| (p, false));
    Some(match name {
        OPEM_PRICE => opem(fetch, now - back, now).await,
        elma::PRICE => elma::day_ahead(fetch, exchanges.elma.as_ref(), now - back).await,
        EPIAS_PRICE => match &exchanges.epias {
            Some(post) => whole(epias::day_ahead(post, now - back, now).await),
            None => None,
        },
        _ => return None,
    })
}

pub(super) fn text<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    let child = node.children().find(|c| c.tag_name().name() == name)?;
    Some(child.text()?.trim())
}

/// Local midnights at the start and the end of a day.
pub(super) fn bounds(day: NaiveDate, zone: Tz) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    let midnight = |day: NaiveDate| {
        let local = zone.from_local_datetime(&day.and_time(NaiveTime::MIN));
        Some(local.single()?.with_timezone(&Utc))
    };
    Some((midnight(day)?, midnight(day + Days::new(1))?))
}

/// Moldova's days from `from` to `now`, today first.
pub(super) fn days_back(
    from: DateTime<Utc>,
    now: DateTime<Utc>,
) -> impl Iterator<Item = NaiveDate> {
    let first = from.with_timezone(&Chisinau).date_naive();
    let today = now.with_timezone(&Chisinau).date_naive();
    (0..)
        .map(move |n| today - Days::new(n))
        .take_while(move |day| *day >= first)
}

/// Delivery days from `from` to tomorrow, one request each. Only today's is
/// required: a day that cannot be read must not take the others with it.
async fn opem(
    fetch: &Fetch,
    from: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Option<(Vec<Point>, bool)> {
    let read = async |day: NaiveDate| {
        let date = day.to_string();
        let body = fetch(url(OPEM, &[("Data", &date), ("lang", "en")])).await?;
        opem_day(std::str::from_utf8(&body).ok()?, day)
    };
    let mut days = days_back(from, now);
    let today = days.next()?;
    let mut points = read(today).await?;
    let mut partial = false;
    for day in days {
        match read(day).await {
            Some(day) => points.extend(day),
            None => partial = true,
        }
    }
    let tomorrow = read(today + Days::new(1)).await;
    points.extend(tomorrow.unwrap_or_default());
    points.sort_by_key(|p| p.0);
    Some((points, partial))
}

/// Hourly intervals counted from local midnight, 23 or 25 of them when the
/// clock changes. Before the results are out the document is empty.
fn opem_day(xml: &str, day: NaiveDate) -> Option<Vec<Point>> {
    let document = Document::parse(xml).ok()?;
    let root = document.root_element();
    if root.tag_name().name() != "PZUData" {
        return None;
    }
    let (start, end) = bounds(day, Chisinau)?;
    let mut points = BTreeMap::new();
    for row in root.children().filter(|c| c.tag_name().name() == "Detail") {
        let number: i64 = text(row, "Interval")?.parse().ok()?;
        let price: f64 = text(row, "Price")?.parse().ok()?;
        let traded: f64 = text(row, "ClearedEnergy")?.parse().ok()?;
        if text(row, "Date")? != day.to_string() || !(1..=25).contains(&number) {
            return None;
        }
        let at = start + Duration::hours(number - 1);
        if at >= end || !price.is_finite() {
            return None;
        }
        // Without a trade the exchange still states a price, set by rule.
        let price = (traded > 0.0).then_some(price);
        if points.insert(at, price).is_some() {
            return None;
        }
    }
    let hour = Duration::hours(1);
    Some(
        points
            .into_iter()
            .filter_map(|(at, price)| Some((at, at + hour, price?)))
            .collect(),
    )
}

/// Invented answers in OPEM's own shape: 1000 MDL.
#[cfg(test)]
pub(super) fn fake(url: &reqwest::Url) -> Option<Vec<u8>> {
    let get = |key: &str| {
        let found = url.query_pairs().find(|(k, _)| k == key);
        found.map(|(_, v)| v.into_owned())
    };
    Some(
        match url.host_str()? {
            "opem.md" => {
                let day: NaiveDate = get("Data")?.parse().ok()?;
                let next = day + Days::new(1);
                let hours = [day, next].map(|d| {
                    let local = Chisinau.from_local_datetime(&d.and_time(NaiveTime::MIN));
                    local.unwrap()
                });
                let rows: String = (1..=(hours[1] - hours[0]).num_hours())
                    .map(|n| tests::row(n, "1000.00", "5.000", &day.to_string()))
                    .collect();
                format!("<PZUData>{rows}</PZUData>")
            }
            _ => return None,
        }
        .into_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::net::iso;

    pub(super) fn row(interval: i64, price: &str, traded: &str, day: &str) -> String {
        format!(
            "<Detail><Interval>{interval}</Interval><Price>{price}</Price><ClearedEnergy>{traded}</ClearedEnergy><Date>{day}</Date></Detail>"
        )
    }
    fn document(day: &str, hours: i64) -> String {
        let rows: String = (1..=hours).map(|n| row(n, "10.50", "1.0", day)).collect();
        format!("<PZUData>{rows}</PZUData>")
    }

    #[test]
    fn opem_hours_count_from_local_midnight_also_when_the_clock_changes() {
        for (day, hours, first, last) in [
            (
                "2030-01-15",
                24,
                "2030-01-14T22:00:00Z",
                "2030-01-15T21:00:00Z",
            ),
            (
                "2030-07-15",
                24,
                "2030-07-14T21:00:00Z",
                "2030-07-15T20:00:00Z",
            ),
            (
                "2030-03-31",
                23,
                "2030-03-30T22:00:00Z",
                "2030-03-31T20:00:00Z",
            ),
            (
                "2030-10-27",
                25,
                "2030-10-26T21:00:00Z",
                "2030-10-27T21:00:00Z",
            ),
        ] {
            let date = day.parse().unwrap();
            let points = opem_day(&document(day, hours), date).unwrap();
            assert_eq!(points.len() as i64, hours);
            assert_eq!(iso(points[0].0), first);
            assert_eq!(iso(points.last().unwrap().0), last);
            // One hour more than the day has.
            assert!(opem_day(&document(day, hours + 1), date).is_none());
        }
    }

    #[test]
    fn opem_hours_without_a_trade_have_no_price() {
        let day = "2030-01-15";
        let xml = format!(
            "<PZUData>{}{}</PZUData>",
            row(1, "19500.00", "0.000", day),
            row(2, "2800.00", "9.926", day)
        );
        let date = day.parse().unwrap();
        let points = opem_day(&xml, date).unwrap();
        assert_eq!(points.len(), 1);
        assert_eq!(points[0].2, 2800.0);
        assert_eq!(opem_day("<PZUData/>", date), Some(vec![]));
        assert!(opem_day(&xml, "2030-01-16".parse().unwrap()).is_none());
        assert!(opem_day("<html/>", date).is_none());
    }

    #[tokio::test]
    async fn a_day_that_fails_leaves_the_others_and_today_is_required() {
        let without = |days_ago: u64| -> Fetch {
            let day = Utc::now().with_timezone(&Chisinau).date_naive() - Days::new(days_ago);
            let missing = [day.to_string(), day.format("%d.%m.%Y").to_string()];
            std::sync::Arc::new(move |url: reqwest::Url| {
                let hit = url
                    .query_pairs()
                    .any(|(_, v)| missing.iter().any(|m| *m == v));
                let body = if hit {
                    None
                } else {
                    fake(&url).or_else(|| rates::fake(&url))
                };
                Box::pin(async move { body })
            })
        };
        let (now, back) = (Utc::now(), Duration::days(7));
        for name in [OPEM_PRICE, rates::MDL.series] {
            let count = async |fetch: Fetch| {
                let read = match rates::read(&fetch, name, back, now).await {
                    Some(rates) => rates,
                    None => read(&fetch, &Exchanges::default(), name, back, now)
                        .await
                        .unwrap(),
                };
                let (points, partial) = read?;
                assert!(points.is_sorted_by_key(|p| p.0));
                Some((points.len(), partial))
            };
            let (all, all_partial) = count(without(100)).await.unwrap();
            assert!(!all_partial);
            let (some, some_partial) = count(without(3)).await.unwrap();
            assert!(some_partial);
            assert!(some < all && some >= all * 3 / 4, "{name}: {some} of {all}");
            assert_eq!(count(without(0)).await, None);
        }
    }
}
