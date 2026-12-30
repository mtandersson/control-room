//! Türkiye's day-ahead price from the exchange EPİAŞ. Its transparency
//! platform answers registered accounts only: a login gives a ticket, which is
//! sent with each query.
use super::gb::Point;
use super::national::bounds;
use super::reach::{Failure, REACH};
use super::service::{Post, body_of, url};
use crate::rights::Confidential;
use chrono::{DateTime, Days, Duration, NaiveDate, SecondsFormat, Utc};
use chrono_tz::Europe::Istanbul;
use reqwest::{Client, StatusCode, header};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::Arc};
use tokio::{sync::Mutex, time::Instant};

/// User name and password.
pub type Login = (Confidential<String>, Confidential<String>);

const LOGIN: &str = "https://giris.epias.com.tr/cas/v1/tickets";
const PRICES: &str = "https://seffaflik.epias.com.tr/electricity-service/v1/markets/dam/data/mcp";
/// A ticket is valid for two hours.
const TICKET_AGE: std::time::Duration = std::time::Duration::from_secs(90 * 60);

enum Session {
    Out,
    In(Instant, header::HeaderValue),
    /// The account was rejected. Trying again could lock it, and the login
    /// cannot change while the server runs.
    Refused,
}

/// Posts to EPİAŞ with a ticket, logging in when there is none.
pub(super) fn post(client: Client, login: Login) -> Post {
    let login = Arc::new(login);
    let session = Arc::new(Mutex::new(Session::Out));
    Arc::new(move |url, json| {
        let (client, login, session) = (client.clone(), login.clone(), session.clone());
        Box::pin(async move {
            let ticket = {
                let mut session = session.lock().await;
                match &*session {
                    Session::Refused => return None,
                    Session::In(at, ticket) if at.elapsed() < TICKET_AGE => ticket.clone(),
                    _ => {
                        *session = log_in(&client, &login).await;
                        match &*session {
                            Session::In(_, ticket) => ticket.clone(),
                            _ => return None,
                        }
                    }
                }
            };
            let request = client
                .post(url)
                .header("TGT", ticket)
                .header(header::ACCEPT, "application/json")
                .header(header::CONTENT_TYPE, "application/json")
                .body(json);
            let body = body_of(request).await;
            // The ticket may be why, so the next query gets a new one.
            if body.is_none() {
                let mut session = session.lock().await;
                if matches!(*session, Session::In(..)) {
                    *session = Session::Out;
                }
            }
            body
        })
    })
}

async fn log_in(client: &Client, (username, password): &Login) -> Session {
    let form = [
        ("username", username.expose_to_transport()),
        ("password", password.expose_to_transport()),
    ];
    let request = client
        .post(LOGIN)
        .header(header::ACCEPT, "text/plain")
        .form(&form);
    let host = LOGIN.split('/').nth(2).expect("a full address");
    let response = match request.send().await {
        Ok(response) => response,
        Err(error) => {
            REACH.log(host, Err(Failure::of(&error)));
            return Session::Out;
        }
    };
    match response.status() {
        StatusCode::CREATED => REACH.log(host, Ok(())),
        StatusCode::UNAUTHORIZED => {
            // It answers, and is not asked again.
            REACH.log(host, Ok(()));
            eprintln!("EPİAŞ rejected the user name or password. No price for Türkiye.");
            return Session::Refused;
        }
        status => {
            REACH.log(host, Err(Failure::Status(status.as_u16())));
            return Session::Out;
        }
    }
    let text = response.text().await.unwrap_or_default();
    ticket(&text).map_or(Session::Out, |t| Session::In(Instant::now(), t))
}

fn ticket(text: &str) -> Option<header::HeaderValue> {
    let text = text.trim();
    text.starts_with("TGT-").then_some(())?;
    let mut value = header::HeaderValue::from_str(text).ok()?;
    value.set_sensitive(true);
    Some(value)
}

/// Delivery days from `from` to today, and tomorrow's when it is out.
pub(super) async fn day_ahead(
    post: &Post,
    from: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Option<Vec<Point>> {
    let day = |at: DateTime<Utc>| at.with_timezone(&Istanbul).date_naive();
    let (first, today) = (day(from), day(now));
    let tomorrow = today + Days::new(1);
    let mut points = read(post, first, today).await?;
    // An empty answer for the days that are out is a fault, not a price.
    points.last()?;
    points.extend(read(post, tomorrow, tomorrow).await.unwrap_or_default());
    Some(points)
}

async fn read(post: &Post, first: NaiveDate, last: NaiveDate) -> Option<Vec<Point>> {
    let (start, end) = (bounds(first, Istanbul)?.0, bounds(last, Istanbul)?.1);
    let stamp = |at: DateTime<Utc>| {
        at.with_timezone(&Istanbul)
            .to_rfc3339_opts(SecondsFormat::Secs, false)
    };
    // Whole days are answered, up to the one `endDate` lies in. Before 14:00
    // Turkish time EPİAŞ refuses an `endDate` later than the present, so the
    // last day is named by its first moment.
    let query = serde_json::json!({
        "startDate": stamp(start),
        "endDate": stamp(bounds(last, Istanbul)?.0),
    });
    let body = post(url(PRICES, &[]), serde_json::to_vec(&query).ok()?).await?;
    parse(&body, start, end)
}

fn parse(body: &[u8], start: DateTime<Utc>, end: DateTime<Utc>) -> Option<Vec<Point>> {
    #[derive(Deserialize)]
    struct Page {
        items: Vec<Row>,
    }
    #[derive(Deserialize)]
    struct Row {
        date: DateTime<Utc>,
        /// TRY/MWh. EUR and USD are there too, but not the rate they were
        /// converted at.
        price: Option<f64>,
    }
    let page: Page = serde_json::from_slice(body).ok()?;
    let mut prices = BTreeMap::new();
    for row in page.items {
        if row.date < start || row.date >= end || prices.insert(row.date, row.price).is_some() {
            return None;
        }
    }
    let starts: Vec<_> = prices.keys().copied().collect();
    let steps = super::parse::steps(&starts, Duration::hours(1));
    Some(
        prices
            .into_iter()
            .zip(steps)
            .filter_map(|((at, price), step)| Some((at, at + step, price?)))
            .collect(),
    )
}

/// Invented answers in the source's own shape, as before 14:00: 2500 TRY for
/// every hour of the days asked for, and no answer past the present.
#[cfg(test)]
pub(super) fn fake() -> Post {
    Arc::new(|_, request| {
        let asked: serde_json::Value = serde_json::from_slice(&request).unwrap();
        let time = |key: &str| -> DateTime<Utc> { asked[key].as_str().unwrap().parse().unwrap() };
        let (start, until) = (time("startDate"), time("endDate"));
        let last = until.with_timezone(&Istanbul).date_naive();
        let end = bounds(last, Istanbul).unwrap().1;
        let items: Vec<_> = (0..)
            .map(|n| start + Duration::hours(n))
            .take_while(|at| *at < end)
            .map(|at| {
                let local = at.with_timezone(&Istanbul);
                serde_json::json!({"date": local.to_rfc3339(), "hour": local.format("%H:%M").to_string(),
                    "price": 2500.0, "priceUsd": 60.0, "priceEur": 49.0})
            })
            .collect();
        let body = (until <= Utc::now())
            .then(|| serde_json::to_vec(&serde_json::json!({ "items": items })).unwrap());
        Box::pin(async move { body })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::service::iso;

    fn at(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }

    #[tokio::test]
    async fn history_is_read_also_before_tomorrow_is_out() {
        let now = Utc::now();
        let points = day_ahead(&fake(), now - Duration::days(7), now)
            .await
            .unwrap();
        assert_eq!(points.len(), 8 * 24);
        assert!(points.iter().any(|p| p.0 <= now && now < p.1));
        let down: Post = Arc::new(|_, _| Box::pin(async { None }));
        assert!(day_ahead(&down, now, now).await.is_none());
        let empty: Post = Arc::new(|_, _| Box::pin(async { Some(br#"{"items":[]}"#.to_vec()) }));
        assert!(day_ahead(&empty, now, now).await.is_none());
    }

    #[test]
    fn hours_are_local_and_must_lie_in_the_days_asked_for() {
        let (start, end) = (at("2030-01-14T21:00:00Z"), at("2030-01-15T21:00:00Z"));
        let body = br#"{"items":[
            {"date":"2030-01-15T00:00:00+03:00","price":2500.5},
            {"date":"2030-01-15T01:00:00+03:00","price":null},
            {"date":"2030-01-15T02:00:00+03:00","price":0}]}"#;
        let points = parse(body, start, end).unwrap();
        assert_eq!(points.len(), 2);
        assert_eq!(iso(points[0].0), "2030-01-14T21:00:00Z");
        assert_eq!(iso(points[0].1), "2030-01-14T22:00:00Z");
        assert_eq!((points[0].2, points[1].2), (2500.5, 0.0));
        assert!(parse(body, start, start + Duration::hours(1)).is_none());
        assert!(parse(b"<html>", start, end).is_none());
    }

    #[test]
    fn a_ticket_is_recognised_and_kept_out_of_logs() {
        let value = ticket("TGT-1-abc\n").unwrap();
        assert_eq!(value, "TGT-1-abc");
        assert!(!format!("{value:?}").contains("abc"));
        assert!(ticket("<html>").is_none() && ticket("TGT-1\nX: y").is_none());
    }
}
