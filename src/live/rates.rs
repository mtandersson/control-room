//! Exchange rates, and the one conversion of prices set in another currency.
//! Prices are stored as they were set and converted when they are shown, each
//! with the rate of its own delivery day. No key is needed for any of them.
use super::gb::Point;
use super::national::{bounds, days_back, text};
use super::net::{Fetch, url};
use crate::store::Value;
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc, Weekday};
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
/// SEK is collected for future display conversions, not for converting a
/// Swedish auction price into EUR. Keep the ECB's quote without inversion.
pub(super) static SEK: Currency = Currency {
    code: "SEK",
    series: "ecb.sek_per_eur",
    source: "ecb",
    unit: "SEK/EUR",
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

/// A previously published SEK/EUR reference rate, never one from a later day.
/// ECB supplies a bank date, not an actual intraday publication timestamp.
/// Live reads can use today's rate once received; historical instant lookups
/// conservatively use only earlier bank dates rather than hindsight about
/// when today's fixing appeared. Holidays retain the last real rate, bounded
/// by the same freshness limit as the other currencies.
pub(super) fn sek_rate_at(rates: &[Value], at: DateTime<Utc>, historical: bool) -> Option<Value> {
    let day = at.with_timezone(&chrono_tz::Europe::Brussels).date_naive();
    let rate = rates.iter().rfind(|rate| {
        let date = rate.start.date_naive();
        date < day || (!historical && date == day && rate.start <= at)
    })?;
    ((day - rate.start.date_naive()).num_days() < RATE_DAYS).then_some(*rate)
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
    let ecb = [&GBP, &ISK, &TRY, &SEK]
        .into_iter()
        .find(|c| c.series == name);
    if let Some(currency) = ecb {
        let from = now - back;
        let points = self::ecb(fetch, currency.code, from, now).await;
        return Some(points.map(|points| {
            // A missing expected bank day must not certify the full historical
            // read. The collector retains valid returned points and retries
            // missing history using its existing policy. A missing current
            // date is not a gap yet: the ECB has no exact publication time,
            // and the collector only records coverage through received data.
            let partial = currency.code == SEK.code && sek_gap(&points, from.date_naive(), now);
            (points, partial)
        }));
    }
    Some(if name == UAH.series {
        whole(nbu(fetch, now - back, now).await)
    } else if name == MDL.series {
        bnm(fetch, now - back, now).await
    } else {
        return None;
    })
}

/// TARGET EUR settlement calendar (ECB T2 closing days): weekends, New Year's
/// Day, Good Friday, Easter Monday, 1 May and 25/26 December. The calendar is
/// used only to detect missing expected historical data, never to generate a
/// price or replace a real published observation.
fn target_open(day: NaiveDate) -> bool {
    if matches!(day.weekday(), Weekday::Sat | Weekday::Sun)
        || matches!((day.month(), day.day()), (1, 1) | (5, 1) | (12, 25 | 26))
    {
        return false;
    }
    // Gregorian computus for Easter Sunday (the collected history starts in
    // 2025). All subsequent arithmetic is in calendar days, not local hours.
    let year = day.year();
    let a = year % 19;
    let b = year / 100;
    let c = year % 100;
    let d = b / 4;
    let e = b % 4;
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let i = c / 4;
    let k = c % 4;
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let n = h + l - 7 * m + 114;
    let easter = NaiveDate::from_ymd_opt(year, (n / 31) as u32, (n % 31 + 1) as u32)
        .expect("Gregorian Easter date");
    day != easter - Duration::days(2) && day != easter + Duration::days(1)
}

fn sek_gap(points: &[Point], from: NaiveDate, now: DateTime<Utc>) -> bool {
    let today = now.with_timezone(&chrono_tz::Europe::Brussels).date_naive();
    from.iter_days()
        .take_while(|&day| day < today)
        .filter(|&day| target_open(day))
        .any(|day| {
            points
                .binary_search_by_key(&day, |p| p.0.date_naive())
                .is_err()
        })
}

/// The rate of one day, from the bank's units of currency per euro.
fn rate_of(day: NaiveDate, zone: Tz, per_euro: f64) -> Option<Point> {
    let (start, end) = bounds(day, zone)?;
    let usable = per_euro > 0.0 && per_euro.is_finite();
    usable.then_some((start, end, 1.0 / per_euro))
}

/// The ECB's reference rates, one per working day, set in the afternoon.
async fn ecb(
    fetch: &Fetch,
    currency: &str,
    from: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Option<Vec<Point>> {
    let from = from.date_naive();
    let through = now.date_naive();
    let first = from.to_string();
    let last = through.to_string();
    let mut query = vec![
        ("startPeriod", first.as_str()),
        ("detail", "dataonly"),
        ("format", "csvdata"),
    ];
    if currency == SEK.code {
        query.push(("endPeriod", last.as_str()));
    }
    let body = fetch(url(&format!("{ECB}/D.{currency}.EUR.SP00.A"), &query)).await?;
    let points = ecb_rates(std::str::from_utf8(&body).ok()?, currency)?;
    if currency == SEK.code
        && (points.is_empty()
            || points.iter().any(|(start, _, _)| {
                let day = start.date_naive();
                day < from || day > through
            }))
    {
        return None;
    }
    Some(points)
}

fn ecb_rates(csv: &str, currency: &str) -> Option<Vec<Point>> {
    let mut lines = csv.lines();
    let columns: Vec<&str> = lines.next()?.split(',').collect();
    let column = |name: &str| columns.iter().position(|c| *c == name);
    let (code, day) = (column("CURRENCY")?, column("TIME_PERIOD")?);
    let value = column("OBS_VALUE")?;
    // The fixed ECB request names the exact series. Check any additional
    // dimension columns supplied by the SDMX response as well, so an
    // unexpectedly different denominator or frequency cannot invert SEK.
    let dimensions: Vec<_> = [
        ("FREQ", "D"),
        ("CURRENCY_DENOM", "EUR"),
        ("EXR_TYPE", "SP00"),
        ("EXR_SUFFIX", "A"),
    ]
    .into_iter()
    .filter_map(|(name, expected)| column(name).map(|i| (i, expected)))
    .collect();
    let mut points = BTreeMap::new();
    for line in lines {
        let cells: Vec<&str> = line.split(',').collect();
        (*cells.get(code)? == currency).then_some(())?;
        if currency == SEK.code
            && dimensions
                .iter()
                .any(|&(i, expected)| cells.get(i) != Some(&expected))
        {
            return None;
        }
        // A day without a rate can be there with an empty or `NaN` value.
        let value_text = cells.get(value)?;
        let parsed = value_text.parse::<f64>();
        if currency == SEK.code && !value_text.is_empty() && parsed.is_err() {
            return None;
        }
        let Some(per_euro) = parsed.ok().filter(|v| !v.is_nan()) else {
            continue;
        };
        let day = cells.get(day)?.parse().ok()?;
        let (start, end, rate) = if currency == SEK.code {
            let (start, end) = bounds(day, Tz::UTC)?;
            (per_euro.is_finite() && per_euro > 0.0).then_some((start, end, per_euro))?
        } else {
            rate_of(day, Tz::UTC, per_euro)?
        };
        if currency == SEK.code
            && points
                .get(&start)
                .is_some_and(|point| *point != (end, rate))
        {
            return None;
        }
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
                "SEK" => 11.25,
                _ => return None,
            };
            let first: NaiveDate = get("startPeriod")?.parse().ok()?;
            let last =
                get("endPeriod").map_or(Some(Utc::now().date_naive()), |d| d.parse().ok())?;
            let days = first
                .iter_days()
                .take_while(|d| *d <= last)
                .filter(|&day| currency != SEK.code || target_open(day));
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
    fn sek_keeps_the_native_quote_and_never_uses_a_later_bank_date() {
        // The New Year holiday and weekend are represented only by the real
        // published reference dates. No weekend observations are synthesized.
        let csv = "CURRENCY,TIME_PERIOD,OBS_VALUE\nSEK,2026-12-31,11.2275\nSEK,2027-01-01,NaN\nSEK,2027-01-04,11.4567\n";
        let points = ecb_rates(csv, "SEK").unwrap();
        assert_eq!(points.len(), 2);
        assert_eq!(
            points[0],
            (
                at("2026-12-31T00:00:00Z"),
                at("2027-01-01T00:00:00Z"),
                11.2275
            )
        );
        let values: Vec<_> = points
            .into_iter()
            .map(|(start, end, rate)| Value::new(start, end, rate))
            .collect();
        let lookup =
            |time: &str, historical| sek_rate_at(&values, at(time), historical).map(|p| p.value);
        assert_eq!(lookup("2026-12-30T12:00:00Z", false), None);
        assert_eq!(lookup("2026-12-31T12:00:00Z", true), None);
        assert_eq!(lookup("2027-01-01T09:00:00Z", true), Some(11.2275));
        assert_eq!(lookup("2027-01-03T22:59:59Z", true), Some(11.2275));
        // A historical selected Monday before (or after) uncertain publication
        // cannot use the same-day rate. A live answer already received can.
        assert_eq!(lookup("2027-01-04T08:00:00Z", true), Some(11.2275));
        assert_eq!(lookup("2027-01-04T17:00:00Z", false), Some(11.4567));
        assert_eq!(lookup("2027-01-04T23:00:00Z", true), Some(11.4567));
        assert_eq!(lookup("2027-01-11T00:00:00Z", false), None);
        assert_eq!(lookup("2027-01-11T00:00:00Z", true), None);
        assert!(sek_rate_at(&[], at("2027-01-04T00:00:00Z"), false).is_none());
        for bad in ["0", "-1", "inf", "garbage"] {
            let csv = format!("CURRENCY,TIME_PERIOD,OBS_VALUE\nSEK,2027-01-04,{bad}\n");
            assert!(ecb_rates(&csv, "SEK").is_none());
        }
        assert!(ecb_rates("CURRENCY,TIME_PERIOD,OBS_VALUE\nGBP,2027-01-04,11\n", "SEK").is_none());
        assert_eq!(ecb_rates("FREQ,CURRENCY,CURRENCY_DENOM,EXR_TYPE,EXR_SUFFIX,TIME_PERIOD,OBS_VALUE\nD,SEK,EUR,SP00,A,2027-01-04,11.4567\n", "SEK").unwrap()[0].2,11.4567);
        assert!(ecb_rates("FREQ,CURRENCY,CURRENCY_DENOM,EXR_TYPE,EXR_SUFFIX,TIME_PERIOD,OBS_VALUE\nD,SEK,USD,SP00,A,2027-01-04,11.4567\n", "SEK").is_none());
        assert!(
            ecb_rates(
                "CURRENCY,TIME_PERIOD,OBS_VALUE\nSEK,2027-01-04,11\nSEK,2027-01-04,12\n",
                "SEK"
            )
            .is_none()
        );
        let points = ecb_rates(csv, "SEK").unwrap();
        assert!(!sek_gap(
            &points,
            "2026-12-31".parse().unwrap(),
            at("2027-01-04T08:00:00Z")
        ));
        assert!(sek_gap(
            &points,
            "2026-12-24".parse().unwrap(),
            at("2027-01-04T08:00:00Z")
        ));
        assert!(sek_gap(
            &points,
            "2026-12-31".parse().unwrap(),
            at("2027-01-11T08:00:00Z")
        ));
        let hole = ecb_rates(
            "CURRENCY,TIME_PERIOD,OBS_VALUE\nSEK,2026-12-31,11.0\nSEK,2027-01-07,11.0\n",
            "SEK",
        )
        .unwrap();
        assert!(sek_gap(
            &hole,
            "2026-12-31".parse().unwrap(),
            at("2027-01-07T08:00:00Z")
        ));
    }

    #[test]
    fn sek_history_requires_every_elapsed_target_business_day() {
        let day = |s: &str| s.parse::<NaiveDate>().unwrap();
        for closed in [
            "2026-01-01",
            "2026-04-03",
            "2026-04-06",
            "2026-05-01",
            "2026-12-25",
            "2026-12-26",
            "2026-12-27",
            "2027-03-26",
            "2027-03-29",
        ] {
            assert!(!target_open(day(closed)), "{closed} is closed");
        }
        for open in [
            "2026-01-02",
            "2026-04-02",
            "2026-04-07",
            "2026-12-24",
            "2026-12-28",
            "2026-12-29",
            "2026-12-30",
            "2027-03-25",
            "2027-03-30",
        ] {
            assert!(target_open(day(open)), "{open} is open");
        }
        let points = |dates: &[&str]| -> Vec<Point> {
            dates
                .iter()
                .map(|s| {
                    let (start, end) = bounds(day(s), Tz::UTC).unwrap();
                    (start, end, 11.0)
                })
                .collect()
        };
        let christmas = points(&[
            "2026-12-24",
            "2026-12-28",
            "2026-12-29",
            "2026-12-30",
            "2026-12-31",
        ]);
        assert!(!sek_gap(
            &christmas,
            day("2026-12-24"),
            at("2027-01-04T08:00:00Z")
        ));
        assert!(
            sek_gap(
                &christmas[1..],
                day("2026-12-24"),
                at("2027-01-04T08:00:00Z")
            ),
            "one missing initial workday"
        );
        let missing = points(&["2026-12-24", "2026-12-28", "2026-12-30", "2026-12-31"]);
        assert!(
            sek_gap(&missing, day("2026-12-24"), at("2027-01-04T08:00:00Z")),
            "one missing internal workday"
        );
        // Today's missing quote remains unclaimed before and after the usual
        // fixing time (which is approximate). The next hourly collector read
        // can accept it; only once its bank date passes is it a historic gap.
        for instant in ["2027-01-04T08:00:00Z", "2027-01-04T17:00:00Z"] {
            assert!(!sek_gap(&christmas, day("2026-12-24"), at(instant)));
        }
        assert!(sek_gap(
            &christmas,
            day("2026-12-24"),
            at("2027-01-04T23:00:00Z")
        ));
        let easter = points(&["2026-04-02", "2026-04-07"]);
        assert!(!sek_gap(
            &easter,
            day("2026-04-02"),
            at("2026-04-08T08:00:00Z")
        ));
    }

    #[tokio::test]
    async fn sek_reads_the_bounded_official_series_and_rejects_empty_or_future_answers() {
        use std::sync::Arc;
        let now = at("2027-01-04T17:00:00Z");
        let back = Duration::days(4);
        let response = |csv: &'static str| -> Fetch {
            Arc::new(move |url| {
                assert_eq!(url.host_str(), Some("data-api.ecb.europa.eu"));
                assert_eq!(url.path(), "/service/data/EXR/D.SEK.EUR.SP00.A");
                let query: BTreeMap<_, _> = url.query_pairs().collect();
                assert_eq!(query["startPeriod"], "2026-12-31");
                assert_eq!(query["endPeriod"], "2027-01-04");
                assert_eq!(query["format"], "csvdata");
                Box::pin(async move { Some(csv.as_bytes().to_vec()) })
            })
        };
        let good = response(
            "CURRENCY,TIME_PERIOD,OBS_VALUE\nSEK,2026-12-31,11.2275\nSEK,2027-01-04,11.4567\n",
        );
        let (points, partial) = read(&good, SEK.series, back, now).await.unwrap().unwrap();
        assert!(!partial);
        assert_eq!(
            points.iter().map(|p| p.2).collect::<Vec<_>>(),
            [11.2275, 11.4567]
        );
        for bad in [
            "CURRENCY,TIME_PERIOD,OBS_VALUE\n",
            "CURRENCY,TIME_PERIOD,OBS_VALUE\nSEK,2027-01-05,11.0\n",
            "CURRENCY,TIME_PERIOD,OBS_VALUE\nSEK,2026-12-30,11.0\n",
        ] {
            assert!(
                read(&response(bad), SEK.series, back, now)
                    .await
                    .unwrap()
                    .is_none()
            );
        }
    }

    #[test]
    fn leu_rate_respects_the_nominal() {
        let xml = "<ValCurs Date=\"02.01.2030\"><Valute><CharCode>USD</CharCode><Nominal>1</Nominal><Value>18</Value></Valute><Valute><CharCode>EUR</CharCode><Nominal>10</Nominal><Value>200</Value></Valute></ValCurs>";
        let (start, _, value) = bnm_rate(xml).unwrap();
        assert_eq!(iso(start), "2030-01-01T22:00:00Z");
        assert_eq!(value, 0.05);
    }
}
