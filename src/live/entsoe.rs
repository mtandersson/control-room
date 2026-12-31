//! ENTSO-E Transparency Platform REST reads for the private Europe view:
//! day-ahead prices (A44), physical flows (A11), day-ahead NTC (A61), the
//! capacity offered to the day-ahead auction (A31) and production (A75).
//! The security token travels in a header, never in the URL.
use super::net::{Fetch, url};
use chrono::{DateTime, Duration, NaiveDateTime, Utc};
use roxmltree::{Document, Node, ParsingOptions};
use std::collections::BTreeMap;

pub(super) const HOST: &str = "web-api.tp.entsoe.eu";
const API: &str = "https://web-api.tp.entsoe.eu/api";

/// An interval start mapped to its end and value.
pub(super) type Points = BTreeMap<DateTime<Utc>, (DateTime<Utc>, f64)>;

#[derive(Clone, Copy)]
pub(super) enum Request<'a> {
    Price {
        zone: &'a str,
        currency: &'a str,
    },
    /// One direction of the measured flow.
    Flow {
        from: &'a str,
        to: &'a str,
    },
    /// Day-ahead net transfer capacity in one direction.
    Ntc {
        from: &'a str,
        to: &'a str,
    },
    /// Measured production of one type, such as B19 for wind on land.
    Generation {
        zone: &'a str,
        kind: &'a str,
    },
    /// Capacity offered to the implicit day-ahead auction in one direction.
    Offered {
        from: &'a str,
        to: &'a str,
    },
}

impl Request<'_> {
    fn areas(self) -> (&'static str, String, String) {
        match self {
            Request::Price { zone, .. } => ("A44", zone.into(), zone.into()),
            Request::Generation { zone, .. } => ("A75", zone.into(), zone.into()),
            Request::Flow { from, to } => ("A11", from.into(), to.into()),
            Request::Ntc { from, to } => ("A61", from.into(), to.into()),
            Request::Offered { from, to } => ("A31", from.into(), to.into()),
        }
    }
    /// The element that holds a point's value.
    fn quantity(self) -> &'static str {
        match self {
            Request::Price { .. } => "price.amount",
            _ => "quantity",
        }
    }
}

/// `Some` with no points means the platform has nothing for the window;
/// `None` is a failed read.
pub(super) async fn read(
    fetch: &Fetch,
    request: Request<'_>,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Option<Points> {
    let (document, from, to) = request.areas();
    let stamp = |at: DateTime<Utc>| at.format("%Y%m%d%H00").to_string();
    let (start, end) = (stamp(start), stamp(end));
    let mut query = vec![
        ("documentType", document),
        ("in_Domain", to.as_str()),
        ("periodStart", start.as_str()),
        ("periodEnd", end.as_str()),
    ];
    if let Request::Generation { kind, .. } = request {
        query.extend([("processType", "A16"), ("psrType", kind)]);
    } else {
        query.push(("out_Domain", from.as_str()));
    }
    // Day-ahead only: A44 also answers with intraday auctions.
    if !matches!(request, Request::Flow { .. } | Request::Generation { .. }) {
        query.push(("contract_MarketAgreement.Type", "A01"));
    }
    if matches!(request, Request::Offered { .. }) {
        query.push(("auction.Type", "A01"));
    }
    let body = fetch(url(API, &query)).await?;
    parse(&body, request)
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|c| c.tag_name().name() == name)
}
fn text<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    Some(child(node, name)?.text()?.trim())
}
fn time(text: &str) -> Option<DateTime<Utc>> {
    let at = NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%MZ").ok()?;
    Some(at.and_utc())
}

fn parse(body: &[u8], request: Request<'_>) -> Option<Points> {
    let options = ParsingOptions {
        nodes_limit: 200_000,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(std::str::from_utf8(body).ok()?, options).ok()?;
    let root = document.root_element();
    match root.tag_name().name() {
        "Publication_MarketDocument" => {}
        "GL_MarketDocument" if matches!(request, Request::Generation { .. }) => {}
        // Reason 999 is "no matching data"; any other reason is a refusal.
        "Acknowledgement_MarketDocument" => {
            let code = text(child(root, "Reason")?, "code")?;
            return (code == "999").then(Points::new);
        }
        _ => return None,
    }
    let (_, from, to) = request.areas();
    // Finest resolution first, so that it wins where series overlap.
    let mut periods = Vec::new();
    for series in root
        .children()
        .filter(|c| c.tag_name().name() == "TimeSeries")
    {
        if let Request::Generation { zone, kind } = request {
            // What plants use themselves is a series of its own.
            if child(series, "outBiddingZone_Domain.mRID").is_some() {
                continue;
            }
            let answered = text(child(series, "MktPSRType")?, "psrType")?;
            if text(series, "inBiddingZone_Domain.mRID")? != zone || answered != kind {
                return None;
            }
        } else if text(series, "out_Domain.mRID")? != from || text(series, "in_Domain.mRID")? != to
        {
            return None;
        }
        if let Request::Price { currency, .. } = request {
            // Intraday auctions (A07) and a second sequence are other prices.
            if text(series, "contract_MarketAgreement.type")? != "A01" {
                continue;
            }
            let sequence = text(
                series,
                "classificationSequence_AttributeInstanceComponent.position",
            );
            if sequence.is_some_and(|s| s != "1") {
                continue;
            }
            if text(series, "currency_Unit.name")? != currency
                || text(series, "price_Measure_Unit.name")? != "MWH"
            {
                continue;
            }
        } else if text(series, "quantity_Measure_Unit.name")? != "MAW" {
            return None;
        }
        // A01 lists every position; A03 leaves out repeats of the previous one.
        let repeats = text(series, "curveType")? == "A03";
        for period in series
            .children()
            .filter(|c| c.tag_name().name() == "Period")
        {
            let step = match text(period, "resolution")? {
                "PT15M" => Duration::minutes(15),
                "PT30M" => Duration::minutes(30),
                "PT60M" | "PT1H" => Duration::hours(1),
                _ => return None,
            };
            periods.push((step, repeats, period));
        }
    }
    periods.sort_by_key(|p| p.0);
    let mut points = Points::new();
    for (step, repeats, period) in periods {
        let interval = child(period, "timeInterval")?;
        let start = time(text(interval, "start")?)?;
        let end = time(text(interval, "end")?)?;
        // A request spans days, not months: a week back and two days ahead.
        let length = end - start;
        if length <= Duration::zero() || length > Duration::days(12) {
            return None;
        }
        let slots = usize::try_from(length.num_minutes() / step.num_minutes()).ok()?;
        let mut given = vec![None; slots];
        for point in period.children().filter(|c| c.tag_name().name() == "Point") {
            let position: usize = text(point, "position")?.parse().ok()?;
            let value: f64 = text(point, request.quantity())?.parse().ok()?;
            let slot = given.get_mut(position.checked_sub(1)?)?;
            if !value.is_finite() || slot.replace(value).is_some() {
                return None;
            }
        }
        let mut last = None;
        let mut at = start;
        for value in given {
            last = value.or(if repeats { last } else { None });
            let next = at + step;
            let covered = points
                .range(..next)
                .next_back()
                .is_some_and(|(_, &(until, _))| until > at);
            if let Some(value) = last.filter(|_| !covered) {
                points.insert(at, (next, value));
            }
            at = next;
        }
    }
    Some(points)
}

/// Net flow, positive along `forward`, where both directions are reported.
/// Intervals follow the finer of the two.
pub(super) fn net(forward: &Points, reverse: &Points) -> Points {
    let covering = |points: &Points, at: DateTime<Utc>| {
        points
            .range(..=at)
            .next_back()
            .filter(|&(_, &(end, _))| at < end)
            .map(|(_, &point)| point)
    };
    forward
        .keys()
        .chain(reverse.keys())
        .filter_map(|&at| {
            let (end_a, a) = covering(forward, at)?;
            let (end_b, b) = covering(reverse, at)?;
            Some((at, (end_a.min(end_b), a - b)))
        })
        .collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// An invented document in the platform's shape.
    pub(in crate::live) fn document(from: &str, to: &str, unit: &str, periods: &str) -> String {
        format!(
            r#"<?xml version="1.0"?><Publication_MarketDocument xmlns="urn:example:7:3"><TimeSeries>
            <in_Domain.mRID>{to}</in_Domain.mRID><out_Domain.mRID>{from}</out_Domain.mRID>
            {unit}<curveType>A03</curveType>{periods}</TimeSeries></Publication_MarketDocument>"#
        )
    }
    pub(in crate::live) fn period(start: &str, end: &str, res: &str, points: &str) -> String {
        format!(
            "<Period><timeInterval><start>{start}</start><end>{end}</end></timeInterval><resolution>{res}</resolution>{points}</Period>"
        )
    }
    pub(in crate::live) fn point(position: usize, element: &str, value: f64) -> String {
        format!("<Point><position>{position}</position><{element}>{value}</{element}></Point>")
    }
    pub(in crate::live) const MW: &str =
        "<quantity_Measure_Unit.name>MAW</quantity_Measure_Unit.name>";

    fn at(text: &str) -> DateTime<Utc> {
        time(text).unwrap()
    }
    fn values(points: &Points) -> Vec<f64> {
        points.values().map(|p| p.1).collect()
    }
    const FLOW: Request<'static> = Request::Flow { from: "A", to: "B" };

    #[test]
    fn omitted_positions_repeat_within_their_period_only() {
        let first = period(
            "2026-01-01T00:00Z",
            "2026-01-01T03:00Z",
            "PT60M",
            &point(1, "quantity", 5.0),
        );
        let second = period(
            "2026-01-01T04:00Z",
            "2026-01-01T06:00Z",
            "PT60M",
            &point(2, "quantity", 7.0),
        );
        let body = document("A", "B", MW, &(first + &second));
        let points = parse(body.as_bytes(), FLOW).unwrap();
        assert_eq!(values(&points), [5.0, 5.0, 5.0, 7.0]);
        assert!(!points.contains_key(&at("2026-01-01T03:00Z")));
        assert!(!points.contains_key(&at("2026-01-01T04:00Z")));
    }

    #[test]
    fn only_the_day_ahead_auction_in_euros_is_a_price() {
        let series = |kind: &str, sequence: u8, value: f64| {
            let unit = format!(
                "<currency_Unit.name>EUR</currency_Unit.name><price_Measure_Unit.name>MWH</price_Measure_Unit.name><classificationSequence_AttributeInstanceComponent.position>{sequence}</classificationSequence_AttributeInstanceComponent.position>"
            );
            let p = period(
                "2026-01-01T00:00Z",
                "2026-01-01T01:00Z",
                "PT60M",
                &point(1, "price.amount", value),
            );
            format!(
                "<TimeSeries><contract_MarketAgreement.type>{kind}</contract_MarketAgreement.type><in_Domain.mRID>Z</in_Domain.mRID><out_Domain.mRID>Z</out_Domain.mRID>{unit}<curveType>A03</curveType>{p}</TimeSeries>"
            )
        };
        let body = format!(
            "<Publication_MarketDocument>{}{}</Publication_MarketDocument>",
            series("A07", 1, 55.0) + &series("A01", 2, 99.0),
            series("A01", 1, -3.5)
        );
        let points = parse(
            body.as_bytes(),
            Request::Price {
                zone: "Z",
                currency: "EUR",
            },
        )
        .unwrap();
        assert_eq!(values(&points), [-3.5]);
    }

    #[test]
    fn no_data_is_empty_and_everything_else_unexpected_fails() {
        let ack = |code: u32| {
            format!(
                "<Acknowledgement_MarketDocument><Reason><code>{code}</code></Reason></Acknowledgement_MarketDocument>"
            )
        };
        assert_eq!(parse(ack(999).as_bytes(), FLOW), Some(Points::new()));
        assert_eq!(parse(ack(401).as_bytes(), FLOW), None);
        assert_eq!(parse(b"<html/>", FLOW), None);
        // The other direction than the one asked for.
        let p = period(
            "2026-01-01T00:00Z",
            "2026-01-01T01:00Z",
            "PT60M",
            &point(1, "quantity", 1.0),
        );
        assert_eq!(parse(document("B", "A", MW, &p).as_bytes(), FLOW), None);
    }

    #[test]
    fn net_needs_both_directions_and_follows_the_finer_interval() {
        let flow = |res: &str, points: &str| {
            let p = period("2026-01-01T00:00Z", "2026-01-01T01:00Z", res, points);
            parse(document("A", "B", MW, &p).as_bytes(), FLOW).unwrap()
        };
        let hour = flow("PT60M", &point(1, "quantity", 100.0));
        let quarters = flow(
            "PT15M",
            &(point(1, "quantity", 10.0) + &point(3, "quantity", 30.0)),
        );
        let net_flow = net(&hour, &quarters);
        assert_eq!(values(&net_flow), [90.0, 90.0, 70.0, 70.0]);
        assert_eq!(
            net_flow[&at("2026-01-01T00:00Z")].0,
            at("2026-01-01T00:15Z")
        );
        assert!(net(&hour, &Points::new()).is_empty());
    }
}
