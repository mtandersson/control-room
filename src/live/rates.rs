//! Exchange rates, and the one conversion of prices set in another currency.
//! Prices are stored as they were set and converted when they are shown, each
//! with the rate of its own delivery day. No key is needed for any of them.
use super::gb::Point;
use super::national::{bounds, days_back, text};
use super::net::{Fetch, url};
use crate::store::Value;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use chrono_tz::{
    Europe::{Chisinau, Kyiv},
    Tz,
};
use roxmltree::Document;
use serde::Deserialize;
use std::collections::BTreeMap;

const ECB: &str = "https://data-api.ecb.europa.eu/service/data/EXR";
const NBU: &str = "https://bank.gov.ua/NBU_Exchange/exchange_site";
const BNM: &str = "https://www.bnm.md/en/official_exchange_rates";

/// Banks set no rate on weekends and holidays, when the latest one applies. A
/// rate further away than this is not used; the banks pause a few days at most.
pub(super) const RATE_DAYS: i64 = 7;
/// Where the ECB's history starts here: before the oldest price that is read.
pub(super) const ECB_SINCE: NaiveDate = NaiveDate::from_ymd_opt(2025, 1, 1).expect("a date");

pub(super) struct Currency {
    pub code: &'static str,
    /// Name of its series, whose entity is the zone that uses it.
    pub series: &'static str,
    /// Rights provider.
    pub source: &'static str,
    pub unit: &'static str,
    pub bank: &'static str,
}

const ECB_NAME: &str = "European Central Bank";
pub(super) static GBP: Currency = Currency {
    code: "GBP",
    series: "ecb.eur_per_gbp",
    source: "ecb",
    unit: "EUR/GBP",
    bank: ECB_NAME,
};
pub(super) static ISK: Currency = Currency {
    code: "ISK",
    series: "ecb.eur_per_isk",
    source: "ecb",
    unit: "EUR/ISK",
    bank: ECB_NAME,
};
pub(super) static TRY: Currency = Currency {
    code: "TRY",
    series: "ecb.eur_per_try",
    source: "ecb",
    unit: "EUR/TRY",
    bank: ECB_NAME,
};
pub(super) static UAH: Currency = Currency {
    code: "UAH",
    series: "nbu.eur_per_uah",
    source: "nbu",
    unit: "EUR/UAH",
    bank: "National Bank of Ukraine",
};
pub(super) static MDL: Currency = Currency {
    code: "MDL",
    series: "bnm.eur_per_mdl",
    source: "bnm",
    unit: "EUR/MDL",
    bank: "National Bank of Moldova",
};

/// The rate for a time: that of its day in `zone`, or the last one set before.
/// Before the first rate there is, that one, if it is close enough.
pub(super) fn rate_at(rates: &[Value], zone: Tz, at: DateTime<Utc>) -> Option<Value> {
    let day = |at: DateTime<Utc>| at.with_timezone(&zone).date_naive();
    let known = rates.partition_point(|rate| day(rate.start) <= day(at));
    let rate = rates.get(known.saturating_sub(1))?;
    ((day(at) - day(rate.start)).num_days().abs() < RATE_DAYS).then_some(*rate)
}

/// A price in euro, to the cent.
pub(super) fn euro(price: Value, rate: Value) -> Value {
    Value {
        value: (price.value * rate.value * 100.0).round() / 100.0,
        ..price
    }
}

/// Prices in euro. One without a rate is left out.
pub(super) fn in_euro<'a>(
    prices: &'a [Value],
    rates: &'a [Value],
    zone: Tz,
) -> impl Iterator<Item = Value> + 'a {
    let converted = move |price: &Value| Some(euro(*price, rate_at(rates, zone, price.start)?));
    prices.iter().filter_map(converted)
}

/// Reads a series of rates; the outer `None` says that `name` is not one. The
/// flag says that some of the time asked for could not be read.
pub(super) async fn read(
    fetch: &Fetch,
    name: &str,
    back: Duration,
    now: DateTime<Utc>,
) -> Option<Option<(Vec<Point>, bool)>> {
    let whole = |points: Option<Vec<Point>>| points.map(|p| (p, false));
    let ecb = [&GBP, &ISK, &TRY].into_iter().find(|c| c.series == name);
    if let Some(currency) = ecb {
        return Some(whole(self::ecb(fetch, currency.code, now - back).await));
    }
    Some(if name == UAH.series {
        whole(nbu(fetch, now - back, now).await)
    } else if name == MDL.series {
        bnm(fetch, now - back, now).await
    } else {
        return None;
    })
}

/// The rate of one day, from the bank's units of currency per euro.
fn rate_of(day: NaiveDate, zone: Tz, per_euro: f64) -> Option<Point> {
    let (start, end) = bounds(day, zone)?;
    let usable = per_euro > 0.0 && per_euro.is_finite();
    usable.then_some((start, end, 1.0 / per_euro))
}

/// The ECB's reference rates, one per working day, set in the afternoon.
async fn ecb(fetch: &Fetch, currency: &str, from: DateTime<Utc>) -> Option<Vec<Point>> {
    let body = fetch(url(
        &format!("{ECB}/D.{currency}.EUR.SP00.A"),
        &[
            ("startPeriod", &from.date_naive().to_string()),
            ("detail", "dataonly"),
            ("format", "csvdata"),
        ],
    ))
    .await?;
    ecb_rates(std::str::from_utf8(&body).ok()?, currency)
}

fn ecb_rates(csv: &str, currency: &str) -> Option<Vec<Point>> {
    let mut lines = csv.lines();
    let columns: Vec<&str> = lines.next()?.split(',').collect();
    let column = |name: &str| columns.iter().position(|c| *c == name);
    let (code, day) = (column("CURRENCY")?, column("TIME_PERIOD")?);
    let value = column("OBS_VALUE")?;
    let mut points = BTreeMap::new();
    for line in lines {
        let cells: Vec<&str> = line.split(',').collect();
        (*cells.get(code)? == currency).then_some(())?;
        // A day without a rate can be there with an empty or `NaN` value.
        let Some(per_euro) = cells.get(value)?.parse().ok().filter(|v: &f64| !v.is_nan()) else {
            continue;
        };
        let (start, end, rate) = rate_of(cells.get(day)?.parse().ok()?, Tz::UTC, per_euro)?;
        points.insert(start, (end, rate));
    }
    let points = points.into_iter().map(|(start, (end, v))| (start, end, v));
    Some(points.collect())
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

/// Invented answers in the banks' own shapes, with a rate for every day asked
/// for: 0.8 GBP, 100 ISK, 50 TRY, 50 UAH and 20 MDL per euro.
#[cfg(test)]
pub(super) fn fake(url: &reqwest::Url) -> Option<Vec<u8>> {
    let get = |key: &str| {
        let found = url.query_pairs().find(|(k, _)| k == key);
        found.map(|(_, v)| v.into_owned())
    };
    let today = Utc::now().with_timezone(&Kyiv).format("%d.%m.%Y");
    let body = match url.host_str()? {
        "data-api.ecb.europa.eu" => {
            let currency = url.path().split('.').nth_back(3)?;
            let per_euro = match currency {
                "GBP" => 0.8,
                "ISK" => 100.0,
                "TRY" => 50.0,
                _ => return None,
            };
            let first: NaiveDate = get("startPeriod")?.parse().ok()?;
            let days = first
                .iter_days()
                .take_while(|d| *d <= Utc::now().date_naive());
            let rows = days.map(|day| format!("{currency},{day},{per_euro}\n"));
            format!(
                "CURRENCY,TIME_PERIOD,OBS_VALUE\n{}",
                rows.collect::<String>()
            )
        }
        "www.bnm.md" => format!(
            "<ValCurs Date=\"{}\"><Valute><CharCode>EUR</CharCode><Nominal>1</Nominal><Value>20</Value></Valute></ValCurs>",
            get("date")?
        ),
        "bank.gov.ua" => {
            format!(r#"[{{"exchangedate":"{today}","cc":"EUR","rate_per_unit":50}}]"#)
        }
        _ => return None,
    };
    Some(body.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::net::iso;
    use chrono_tz::Europe::Istanbul;

    fn at(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }
    fn hour(start: &str, value: f64) -> Value {
        let start = at(start);
        Value::new(start, start + Duration::hours(1), value)
    }

    #[test]
    fn each_price_has_the_rate_of_its_own_day() {
        // A Thursday, a Friday and the Monday after.
        let csv = "KEY,CURRENCY,TIME_PERIOD,OBS_VALUE\n\
            x,TRY,2030-01-10,40\nx,TRY,2030-01-11,50\nx,TRY,2030-01-14,80\n";
        let rates: Vec<Value> = ecb_rates(csv, "TRY")
            .unwrap()
            .into_iter()
            .map(|(start, end, rate)| Value::new(start, end, rate))
            .collect();
        let rate = |time: &str, zone| {
            let found = rate_at(&rates, zone, at(time))?;
            Some((1.0 / found.value).round())
        };
        assert_eq!(rate("2030-01-10T23:00:00Z", Tz::UTC), Some(40.0));
        // The same hour is Friday in Türkiye.
        assert_eq!(rate("2030-01-10T23:00:00Z", Istanbul), Some(50.0));
        // The weekend has Friday's.
        assert_eq!(rate("2030-01-13T12:00:00Z", Tz::UTC), Some(50.0));
        assert_eq!(rate("2030-01-14T00:00:00Z", Tz::UTC), Some(80.0));
        // Not set yet, or before the first one.
        assert_eq!(rate("2030-01-15T12:00:00Z", Tz::UTC), Some(80.0));
        assert_eq!(rate("2030-01-09T12:00:00Z", Tz::UTC), Some(40.0));
        for far in ["2030-01-21T00:00:00Z", "2030-01-03T00:00:00Z"] {
            assert_eq!(rate(far, Tz::UTC), None);
        }
        assert!(rate_at(&[], Tz::UTC, at("2030-01-10T00:00:00Z")).is_none());

        let prices = [
            hour("2030-01-10T12:00:00Z", 400.0),
            hour("2030-01-14T12:00:00Z", 400.0),
            hour("2030-02-14T12:00:00Z", 400.0),
        ];
        let euro: Vec<f64> = in_euro(&prices, &rates, Tz::UTC).map(|v| v.value).collect();
        assert_eq!(euro, [10.0, 5.0]);
    }

    #[test]
    fn ecb_days_without_a_rate_are_left_out() {
        let csv = "CURRENCY,TIME_PERIOD,OBS_VALUE\nGBP,2030-01-01,NaN\nGBP,2030-01-02,0.8\nGBP,2030-01-03,\n";
        let rates = ecb_rates(csv, "GBP").unwrap();
        assert_eq!(rates.len(), 1);
        assert_eq!(iso(rates[0].0), "2030-01-02T00:00:00Z");
        assert_eq!(
            (iso(rates[0].1).as_str(), rates[0].2),
            ("2030-01-03T00:00:00Z", 1.25)
        );
        assert!(ecb_rates(csv, "TRY").is_none());
        assert!(ecb_rates("<html>", "GBP").is_none());
        assert!(ecb_rates("CURRENCY,TIME_PERIOD,OBS_VALUE\nGBP,2030-01-02,0\n", "GBP").is_none());
    }

    #[test]
    fn leu_rate_respects_the_nominal() {
        let xml = "<ValCurs Date=\"02.01.2030\"><Valute><CharCode>USD</CharCode><Nominal>1</Nominal><Value>18</Value></Valute><Valute><CharCode>EUR</CharCode><Nominal>10</Nominal><Value>200</Value></Valute></ValCurs>";
        let (start, _, value) = bnm_rate(xml).unwrap();
        assert_eq!(iso(start), "2030-01-01T22:00:00Z");
        assert_eq!(value, 0.05);
    }
}
