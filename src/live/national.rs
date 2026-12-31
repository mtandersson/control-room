//! Day-ahead prices set in a national currency, outside the euro auctions that
//! the other zones' prices come from:
//!
//! - Ukraine: the hryvnia price ENTSO-E publishes, needs its token
//! - Moldova: the leu price of the exchange OPEM, no key
//! - Türkiye: the lira price of the exchange EPİAŞ, needs an account (`epias`)
//!
//! Each is converted with a central bank rate.
use super::epias;
use super::europe::PRICE;
use super::gb::{self, Point};
use super::service::{Fetch, Post, url};
use chrono::{DateTime, Days, Duration, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::{
    Europe::{Chisinau, Istanbul, Kyiv},
    Tz,
};
use roxmltree::{Document, Node};
use serde::Deserialize;
use std::collections::BTreeMap;

const OPEM: &str = "https://opem.md/tranzactionare-rezultate/RezultatePZU/export/xml";
const NBU: &str = "https://bank.gov.ua/NBU_Exchange/exchange_site";
const BNM: &str = "https://www.bnm.md/en/official_exchange_rates";

const OPEM_PRICE: &str = "opem.day_ahead";
const NBU_RATE: &str = "nbu.eur_per_uah";
const BNM_RATE: &str = "bnm.eur_per_mdl";
const EPIAS_PRICE: &str = "epias.day_ahead";
const TRY_RATE: &str = "ecb.eur_per_try";

pub(super) struct National {
    /// Zone id, which is also the entity of its series in the cache.
    pub zone: &'static str,
    pub currency: &'static str,
    /// Series name and rights provider of the price.
    pub price: (&'static str, &'static str),
    pub price_unit: &'static str,
    /// Series name and rights provider of the rate.
    pub rate: (&'static str, &'static str),
    pub rate_unit: &'static str,
    /// Where the price comes from, in words.
    pub measure: &'static str,
    pub bank: &'static str,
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

pub(super) const ZONES: [National; 3] = [
    National {
        zone: "UA",
        currency: "UAH",
        price: (PRICE, "entsoe"),
        price_unit: "UAH/MWh",
        rate: (NBU_RATE, "nbu"),
        rate_unit: "EUR/UAH",
        measure: "Ukrainian day-ahead via ENTSO-E",
        bank: "National Bank of Ukraine",
        time: Kyiv,
    },
    National {
        zone: "MD",
        currency: "MDL",
        price: (OPEM_PRICE, "opem"),
        price_unit: "MDL/MWh",
        rate: (BNM_RATE, "bnm"),
        rate_unit: "EUR/MDL",
        measure: "Moldovan day-ahead from OPEM",
        bank: "National Bank of Moldova",
        time: Chisinau,
    },
    National {
        zone: "TR",
        currency: "TRY",
        price: (EPIAS_PRICE, "epias"),
        price_unit: "TRY/MWh",
        rate: (TRY_RATE, "ecb"),
        rate_unit: "EUR/TRY",
        measure: "Turkish day-ahead from EPİAŞ",
        bank: "European Central Bank",
        time: Istanbul,
    },
];

/// Reads a series that is neither the Grid API's nor ENTSO-E's; the outer
/// `None` says that `name` is not one of these. The flag says that some of the
/// days could not be read. The flag says that some of the
/// time asked for could not be read.
pub(super) async fn read(
    fetch: &Fetch,
    epias: Option<&Post>,
    name: &str,
    back: Duration,
    now: DateTime<Utc>,
) -> Option<Option<(Vec<Point>, bool)>> {
    let whole = |points: Option<Vec<Point>>| points.map(|p| (p, false));
    Some(match name {
        OPEM_PRICE => opem(fetch, now - back, now).await,
        NBU_RATE => whole(nbu(fetch, now - back, now).await),
        BNM_RATE => bnm(fetch, now - back, now).await,
        TRY_RATE => whole(gb::rate(fetch, "TRY", now).await),
        EPIAS_PRICE => match epias {
            Some(post) => whole(epias::day_ahead(post, now - back, now).await),
            None => None,
        },
        _ => return None,
    })
}

fn text<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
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

/// The local days from `from` to `now`, today first.
fn days_back(from: DateTime<Utc>, now: DateTime<Utc>) -> impl Iterator<Item = NaiveDate> {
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

/// The rate of one day, from the bank's units of currency per euro.
fn rate_of(day: NaiveDate, zone: Tz, per_euro: f64) -> Option<Point> {
    let (start, end) = bounds(day, zone)?;
    let usable = per_euro > 0.0 && per_euro.is_finite();
    usable.then_some((start, end, 1.0 / per_euro))
}

/// One rate per calendar day.
async fn nbu(fetch: &Fetch, from: DateTime<Utc>, now: DateTime<Utc>) -> Option<Vec<Point>> {
    #[derive(Deserialize)]
    struct Row {
        #[serde(rename = "exchangedate")]
        day: String,
        cc: String,
        rate_per_unit: f64,
    }
    let stamp = |at: DateTime<Utc>| at.with_timezone(&Kyiv).format("%Y%m%d").to_string();
    let (from, to) = (stamp(from), stamp(now));
    let body = fetch(url(
        NBU,
        &[
            ("start", &from),
            ("end", &to),
            ("valcode", "eur"),
            ("sort", "exchangedate"),
            ("order", "asc"),
            ("json", ""),
        ],
    ))
    .await?;
    let rows: Vec<Row> = serde_json::from_slice(&body).ok()?;
    rows.into_iter()
        .map(|row| {
            let day = NaiveDate::parse_from_str(&row.day, "%d.%m.%Y").ok()?;
            (row.cc == "EUR").then_some(())?;
            rate_of(day, Kyiv, row.rate_per_unit)
        })
        .collect()
}

/// One request per day, of which only today's is required.
async fn bnm(fetch: &Fetch, from: DateTime<Utc>, now: DateTime<Utc>) -> Option<(Vec<Point>, bool)> {
    let read = async |day: NaiveDate| {
        let date = day.format("%d.%m.%Y").to_string();
        let body = fetch(url(BNM, &[("get_xml", "1"), ("date", &date)])).await?;
        bnm_rate(std::str::from_utf8(&body).ok()?)
    };
    let mut days = days_back(from, now);
    let mut points = BTreeMap::new();
    let (start, end, value) = read(days.next()?).await?;
    points.insert(start, (end, value));
    let mut partial = false;
    for day in days {
        match read(day).await {
            Some((start, end, value)) => {
                points.insert(start, (end, value));
            }
            None => partial = true,
        }
    }
    let points = points.into_iter().map(|(at, (end, v))| (at, end, v));
    Some((points.collect(), partial))
}

fn bnm_rate(xml: &str) -> Option<Point> {
    let document = Document::parse(xml).ok()?;
    let root = document.root_element();
    let day = NaiveDate::parse_from_str(root.attribute("Date")?, "%d.%m.%Y").ok()?;
    let euro = root
        .children()
        .find(|c| text(*c, "CharCode") == Some("EUR"))?;
    let nominal: f64 = text(euro, "Nominal")?.parse().ok()?;
    let value: f64 = text(euro, "Value")?.parse().ok()?;
    rate_of(day, Chisinau, value / nominal)
}

/// Invented answers in the sources' own shapes: 1000 MDL at 20 per euro.
#[cfg(test)]
pub(super) fn fake(url: &reqwest::Url) -> Option<Vec<u8>> {
    let get = |key: &str| {
        let found = url.query_pairs().find(|(k, _)| k == key);
        found.map(|(_, v)| v.into_owned())
    };
    let today = Utc::now().with_timezone(&Kyiv).format("%d.%m.%Y");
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
            "www.bnm.md" => format!(
                "<ValCurs Date=\"{}\"><Valute><CharCode>EUR</CharCode><Nominal>1</Nominal><Value>20</Value></Valute></ValCurs>",
                get("date")?
            ),
            "bank.gov.ua" => {
                format!(r#"[{{"exchangedate":"{today}","cc":"EUR","rate_per_unit":50}}]"#)
            }
            _ => return None,
        }
        .into_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::service::iso;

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

    #[test]
    fn leu_rate_respects_the_nominal() {
        let xml = "<ValCurs Date=\"02.01.2030\"><Valute><CharCode>USD</CharCode><Nominal>1</Nominal><Value>18</Value></Valute><Valute><CharCode>EUR</CharCode><Nominal>10</Nominal><Value>200</Value></Valute></ValCurs>";
        let (start, _, value) = bnm_rate(xml).unwrap();
        assert_eq!(iso(start), "2030-01-01T22:00:00Z");
        assert_eq!(value, 0.05);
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
                let body = if hit { None } else { fake(&url) };
                Box::pin(async move { body })
            })
        };
        let (now, back) = (Utc::now(), Duration::days(7));
        for name in [OPEM_PRICE, BNM_RATE] {
            let count = async |fetch: Fetch| {
                let (points, partial) = read(&fetch, None, name, back, now).await.unwrap()?;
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
