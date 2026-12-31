//! Iceland's day-ahead price from the exchange Elma, in ISK. There is no public
//! API: the prices of the last days and, once it is out, tomorrow are data
//! inside the market page, and earlier ones come from what the page's button
//! for a spreadsheet asks for. Its terms allow storing the prices for analysis,
//! not republishing them, and no collection that burdens the site, so it is
//! asked a few times a day at most (`series::next_read`).
use super::gb::Point;
use super::net::{Fetch, body_of, url};
use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, Utc};
use futures_util::future::BoxFuture;
use reqwest::{Client, header};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::Arc};

pub(super) const PRICE: &str = "elma.day_ahead";
/// The market's first delivery day.
pub(super) const SINCE: NaiveDate = NaiveDate::from_ymd_opt(2025, 3, 12).expect("a date");

const SITE: &str = "https://elma.is";
const PAGE: &str = "https://elma.is/is/market-data/day-ahead/";
/// The page's own script, which names the function behind the button. The name
/// changes with every release of the site.
const SCRIPT: &str = "market-data/day-ahead/page-";
const FUNCTION: &str = "\"FetchBatchData\"";

/// Calls a function of the market page by its id, with JSON arguments.
pub(super) type Call =
    Arc<dyn Fn(String, Vec<u8>) -> BoxFuture<'static, Option<Vec<u8>>> + Send + Sync>;

pub(super) fn call(client: Client) -> Call {
    Arc::new(move |id, arguments| {
        let request = client
            .post(PAGE)
            .header("Next-Action", id)
            .header(header::ACCEPT, "text/x-component")
            .header(header::CONTENT_TYPE, "text/plain;charset=UTF-8")
            .body(arguments);
        Box::pin(body_of(request))
    })
}

/// Prices from `from` to the last ones published. The flag says that earlier
/// days than the page has were asked for, and could not be read.
pub(super) async fn day_ahead(
    fetch: &Fetch,
    call: Option<&Call>,
    from: DateTime<Utc>,
) -> Option<(Vec<Point>, bool)> {
    let page = String::from_utf8(fetch(url(PAGE, &[])).await?).ok()?;
    let mut prices = hours(&embedded(&page)?)?;
    let first = prices.first_key_value()?.0.date_naive();
    // Days without a single price are a fault, not an answer.
    prices.values().flatten().next()?;
    let from = from.date_naive().max(SINCE);
    let mut partial = false;
    if from < first {
        let mut before = Hours::new();
        partial = earlier(fetch, call, &page, (from, first), &mut before)
            .await
            .is_none();
        if partial {
            eprintln!("Not all of Elma's earlier prices for Iceland could be read.");
        }
        prices.extend(before);
    }
    let hour = Duration::hours(1);
    let points = prices
        .into_iter()
        .filter_map(|(at, price)| Some((at, at + hour, price?)));
    Some((points.collect(), partial))
}

/// Adds the days from `first` until `until`, one request per calendar year.
/// `None` when one fails, which ends it, or lacks a day. What was answered is
/// kept.
async fn earlier(
    fetch: &Fetch,
    call: Option<&Call>,
    page: &str,
    (mut first, until): (NaiveDate, NaiveDate),
    prices: &mut Hours,
) -> Option<()> {
    let script = fetch(url(&script(page)?, &[])).await?;
    let id = function(std::str::from_utf8(&script).ok()?)?;
    let mut whole = Some(());
    while first < until {
        let next = NaiveDate::from_ymd_opt(first.year() + 1, 1, 1)?.min(until);
        let arguments = serde_json::to_vec(&[first, next.pred_opt()?]).ok()?;
        let answer = call?(id.clone(), arguments).await?;
        let mut found = hours(std::str::from_utf8(&answer).ok()?)?;
        // The answer repeats the page, with the latest days.
        found.retain(|at, _| (first..next).contains(&at.date_naive()));
        // Every day has been an auction day so far. When one is missing, the
        // answer has been cut short, or is to something else.
        let days = first.iter_days().take_while(|day| *day < next);
        let all = days
            .map(|day| day.and_time(NaiveTime::MIN).and_utc())
            .all(|day| found.range(day..day + Duration::days(1)).next().is_some());
        prices.extend(found);
        if !all {
            whole = None;
        }
        first = next;
    }
    whole
}

/// Hours by their start, also those without a price.
type Hours = BTreeMap<DateTime<Utc>, Option<f64>>;

/// Every list of hourly prices in the text.
fn hours(text: &str) -> Option<Hours> {
    #[derive(Deserialize)]
    struct Hour {
        time: DateTime<Utc>,
        /// ISK/MWh. Null when nothing was traded in the hour, but always there.
        #[serde(deserialize_with = "Option::deserialize")]
        price: Option<f64>,
    }
    let mut prices = Hours::new();
    for list in text.split("\"pricePerHour\":").skip(1) {
        let mut list = serde_json::Deserializer::from_str(list);
        for hour in Vec::<Hour>::deserialize(&mut list).ok()? {
            let start = hour.time.date_naive().and_time(NaiveTime::MIN).and_utc();
            let whole = (hour.time - start).num_seconds() % 3600 == 0;
            if !whole || hour.price.is_some_and(|p| !p.is_finite()) {
                return None;
            }
            prices.insert(hour.time, hour.price);
        }
    }
    Some(prices)
}

/// The data that the page hands its own scripts: pieces of one text, each a
/// JSON string, which may be cut anywhere.
fn embedded(page: &str) -> Option<String> {
    let mut data = String::new();
    for piece in page.split("self.__next_f.push([1,").skip(1) {
        let mut piece = serde_json::Deserializer::from_str(piece);
        data.push_str(&String::deserialize(&mut piece).ok()?);
    }
    Some(data)
}

/// The address of the page's own script.
fn script(page: &str) -> Option<String> {
    let mut sources = page.split("src=\"").skip(1);
    let path = sources.find_map(|rest| {
        let path = &rest[..rest.find('"')?];
        // Only on the same site.
        (path.starts_with("/_next/") && path.contains(SCRIPT)).then_some(path)
    })?;
    Some(format!("{SITE}{path}"))
}

/// The id of the function, given first in the reference that names it last.
fn function(script: &str) -> Option<String> {
    let before = &script[..script.find(FUNCTION)?];
    let reference = &before[before.rfind("createServerReference)(\"")?..];
    let id = reference.split('"').nth(1)?;
    let hex = !id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit());
    hex.then(|| id.to_owned())
}

/// Invented answers in the site's own shapes: 3000 ISK for every hour of
/// yesterday and today, and 2000 for the earlier days asked for.
#[cfg(test)]
pub(super) fn fake(url: &reqwest::Url) -> Option<Vec<u8>> {
    if url.host_str() != Some("elma.is") {
        return None;
    }
    if url.path().contains(SCRIPT) {
        let other =
            r#"a=(0,x.createServerReference)("40aa",x.callServer,void 0,x.find,"FetchTableData");"#;
        let own =
            r#"b=(0,x.createServerReference)("70bb",x.callServer,void 0,x.find,"FetchBatchData")"#;
        return Some(format!("{other}{own}").into_bytes());
    }
    let today = Utc::now().date_naive();
    let days = [today.pred_opt().unwrap(), today];
    Some(tests::page(&days.map(|day| tests::day(day, "3000")).concat()).into_bytes())
}

#[cfg(test)]
pub(super) fn fake_call() -> Call {
    Arc::new(|id, arguments| {
        assert_eq!(id, "70bb");
        let [first, last]: [NaiveDate; 2] = serde_json::from_slice(&arguments).unwrap();
        let days = first.iter_days().take_while(|day| *day <= last);
        let days: String = days.map(|day| tests::day(day, "2000")).collect();
        let latest = tests::day(Utc::now().date_naive(), "3000");
        let body = format!("1:{{\"data\":[{days}]}}\n7:[{latest}]\n");
        Box::pin(async move { Some(body.into_bytes()) })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::net::iso;

    pub(super) fn day(day: NaiveDate, price: &str) -> String {
        let hours: Vec<String> = (0..24)
            .map(|h| format!(r#"{{"time":"{day}T{h:02}:00:00+00:00","price":{price}}}"#))
            .collect();
        let hours = hours.join(",");
        format!(r#"{{"date":"{day}","priceMetrics":{{"pricePerHour":[{hours}],"basePrice":1}}}},"#)
    }
    /// The data cut in two, in the middle of a price.
    pub(super) fn page(data: &str) -> String {
        let (one, two) = data.split_at(data.len() / 2);
        let piece = |text| {
            let text = serde_json::to_string(text).unwrap();
            format!("<script>self.__next_f.push([1,{text}])</script>")
        };
        format!(
            "<script src=\"/_next/static/chunks/other.js\"></script>\
             <script src=\"/_next/static/chunks/app/%5Blocale%5D/{SCRIPT}00.js\" async=\"\"></script>\
             <script>(self.__next_f=self.__next_f||[]).push([0])</script>{}{}",
            piece(one),
            piece(two)
        )
    }
    fn serve() -> Fetch {
        Arc::new(|url| {
            let body = fake(&url);
            Box::pin(async move { body })
        })
    }

    #[tokio::test]
    async fn the_page_has_the_last_days_and_the_rest_is_asked_for_by_year() {
        let years = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (asked, answer) = (years.clone(), fake_call());
        let call: Call = Arc::new(move |id, arguments| {
            let days: [NaiveDate; 2] = serde_json::from_slice(&arguments).unwrap();
            asked.lock().unwrap().push(days);
            answer(id, arguments)
        });
        let now = Utc::now();
        let recent = now - Duration::days(1);
        let (points, partial) = day_ahead(&serve(), Some(&call), recent).await.unwrap();
        assert_eq!((points.len(), partial), (48, false));
        assert!(years.lock().unwrap().is_empty());

        let (points, partial) = day_ahead(&serve(), Some(&call), DateTime::UNIX_EPOCH)
            .await
            .unwrap();
        assert!(!partial && points.is_sorted_by_key(|p| p.0));
        assert_eq!(iso(points[0].0), "2025-03-12T00:00:00Z");
        assert!(points.windows(2).all(|p| p[0].1 == p[1].0));
        assert_eq!((points[0].2, points.last().unwrap().2), (2000.0, 3000.0));
        let years = years.lock().unwrap();
        assert!(years.iter().all(|[from, to]| from.year() == to.year()));
        assert_eq!(years[0][1].to_string(), "2025-12-31");
    }

    #[tokio::test]
    async fn the_last_days_are_kept_when_the_earlier_cannot_be_read() {
        let down: Call = Arc::new(|_, _| Box::pin(async { None }));
        let empty: Call = Arc::new(|_, _| Box::pin(async { Some(b"1:{\"data\":[]}".to_vec()) }));
        // Only the last ten days of each year. The next is still asked for.
        let answer = fake_call();
        let cut: Call = Arc::new(move |id, arguments| {
            let [_, last]: [NaiveDate; 2] = serde_json::from_slice(&arguments).unwrap();
            let days = [last - Duration::days(9), last];
            answer(id, serde_json::to_vec(&days).unwrap())
        });
        let (points, partial) = day_ahead(&serve(), Some(&cut), DateTime::UNIX_EPOCH)
            .await
            .unwrap();
        assert!(partial && points.len() > 48 + 240);
        for call in [None, Some(&down), Some(&empty)] {
            let (points, partial) = day_ahead(&serve(), call, DateTime::UNIX_EPOCH)
                .await
                .unwrap();
            assert_eq!((points.len(), partial), (48, true));
        }
        // One year answers and the next does not.
        let answer = fake_call();
        let first: Call = Arc::new(move |id, arguments| {
            if arguments.starts_with(b"[\"2025") {
                return answer(id, arguments);
            }
            Box::pin(async { None })
        });
        let (points, partial) = day_ahead(&serve(), Some(&first), DateTime::UNIX_EPOCH)
            .await
            .unwrap();
        assert!(partial && iso(points[0].0) == "2025-03-12T00:00:00Z");
        let rebuilt: Fetch = Arc::new(|_| Box::pin(async { Some(b"<html>".to_vec()) }));
        assert!(day_ahead(&rebuilt, None, Utc::now()).await.is_none());
    }

    #[test]
    fn hours_without_a_trade_have_no_price_and_zero_is_one() {
        let text = r#"{"pricePerHour":[{"time":"2030-01-01T00:00:00+00:00","price":null},
            {"time":"2030-01-01T01:00:00+00:00","price":0}],"basePrice":2}"#;
        let found = hours(text).unwrap();
        assert_eq!(
            found.values().copied().collect::<Vec<_>>(),
            [None, Some(0.0)]
        );
        // Something other than whole hours is not what this reads.
        assert!(hours(&text.replace("01:00:00", "01:30:00")).is_none());
        assert!(hours(&text.replace("\"price\"", "\"amount\"")).is_none());
        assert!(hours(&text.replace("price\":0", "price\":\"-\"")).is_none());
    }

    #[test]
    fn only_a_script_of_the_site_itself_is_read() {
        let page = page("").replace("/_next/", "https://elsewhere.example/_next/");
        assert_eq!(script(&page), None);
        assert_eq!(
            function("createServerReference)(\"x/y\",\"FetchBatchData\")"),
            None
        );
        assert_eq!(function("nothing"), None);
    }
}
