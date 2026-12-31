//! Great Britain, read from its own open sources, because it left the day-ahead
//! coupling that the Rebase Grid series come from:
//!
//! - day-ahead price: Nord Pool N2EX auction as published by NESO, in GBP
//! - fallback price: Elexon's APX market index, a within-day measure, in GBP
//! - flows and generation per fuel: Elexon Insights `FUELINST`
//! - demand: Elexon's initial demand outturn
//!
//! None of them needs a key. Pounds are converted to euro in `rates`.
use super::net::{Fetch, iso, url};
use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use chrono_tz::Europe::London;
use serde::Deserialize;
use std::collections::BTreeMap;

const ELEXON: &str = "https://data.elexon.co.uk/bmrs/api/v1";
const NESO: &str = "https://api.neso.energy/api/3/action/datastore_search";
/// "N2EX GB Day-Ahead Price" in NESO's data portal.
const N2EX: &str = "4f27eea5-7038-4f73-9740-e3e4ad47c26a";

/// Series names in the cache. Entity is `GB`, or the border for flows.
pub(super) const DAY_AHEAD: &str = "neso.n2ex_day_ahead";
pub(super) const INDEX: &str = "elexon.market_index";
pub(super) const FLOW: &str = "elexon.fuelinst_flow";

pub(super) type Point = (DateTime<Utc>, DateTime<Utc>, f64);

fn ordered(points: BTreeMap<DateTime<Utc>, (DateTime<Utc>, f64)>) -> Vec<Point> {
    points
        .into_iter()
        .map(|(start, (end, value))| (start, end, value))
        .collect()
}

/// `FUELINST` codes of GB's links to one neighbouring zone, and whether the
/// Grid border runs out of GB. `FUELINST` counts power into GB as positive.
fn links(border: &str) -> Option<(&'static [&'static str], f64)> {
    Some(match border {
        // Nemo
        "border:BE~GB" => (&["INTNEM"], 1.0),
        // Viking
        "border:DK-DK1~GB" => (&["INTVKL"], 1.0),
        // IFA, IFA2 and ElecLink
        "border:FR~GB" => (&["INTFR", "INTIFA2", "INTELEC"], 1.0),
        // East-West, Greenlink and Moyle
        "border:GB~IE" => (&["INTEW", "INTGRNL", "INTIRL"], -1.0),
        // BritNed
        "border:GB~NL" => (&["INTNED"], -1.0),
        // North Sea Link
        "border:GB~NO-NO2" => (&["INTNSL"], -1.0),
        _ => return None,
    })
}

#[derive(Deserialize)]
struct Fuel {
    #[serde(rename = "publishTime")]
    published: DateTime<Utc>,
    #[serde(rename = "startTime")]
    start: DateTime<Utc>,
    #[serde(rename = "fuelType")]
    kind: String,
    generation: f64,
}

/// Five-minute rows, the latest publication of each winning.
async fn fuelinst(
    fetch: &Fetch,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    only: &[&str],
) -> Option<BTreeMap<(String, DateTime<Utc>), f64>> {
    #[derive(Deserialize)]
    struct Page {
        data: Vec<Fuel>,
    }
    let (from, to) = (iso(from), iso(to));
    let mut query = vec![
        ("publishDateTimeFrom", from.as_str()),
        ("publishDateTimeTo", to.as_str()),
    ];
    query.extend(only.iter().map(|&code| ("fuelType", code)));
    let body = fetch(url(&format!("{ELEXON}/datasets/FUELINST"), &query)).await?;
    let mut page: Page = serde_json::from_slice(&body).ok()?;
    page.data.sort_by_key(|row| row.published);
    Some(
        page.data
            .into_iter()
            .map(|row| ((row.kind, row.start), row.generation))
            .collect(),
    )
}

/// Net flow over all links of a border, `back` from now. An interval missing any link is left
/// out rather than shown as a smaller flow.
pub(super) async fn flow(
    fetch: &Fetch,
    border: &str,
    back: Duration,
    now: DateTime<Utc>,
) -> Option<Vec<Point>> {
    let (links, sign) = links(border)?;
    let rows = fuelinst(fetch, now - back, now, links).await?;
    let mut sums: BTreeMap<DateTime<Utc>, (usize, f64)> = BTreeMap::new();
    for ((kind, start), value) in rows {
        if links.contains(&kind.as_str()) {
            let sum = sums.entry(start).or_default();
            sum.0 += 1;
            sum.1 += value;
        }
    }
    Some(
        sums.into_iter()
            .filter(|(_, (count, _))| *count == links.len())
            .map(|(start, (_, value))| (start, start + Duration::minutes(5), sign * value))
            .collect(),
    )
}

/// Generation per fuel in MW, without the interconnectors. Only plants on the
/// transmission grid are counted.
pub(super) async fn generation(
    fetch: &Fetch,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Option<BTreeMap<String, Vec<Point>>> {
    let mut kinds: BTreeMap<String, Vec<Point>> = BTreeMap::new();
    for ((code, start), value) in fuelinst(fetch, from, to, &[]).await? {
        let kind = match code.as_str() {
            "BIOMASS" => "biomass",
            "CCGT" => "fossil_gas_ccgt",
            "OCGT" => "fossil_gas_ocgt",
            "COAL" => "fossil_hard_coal",
            "OIL" => "fossil_oil",
            "NUCLEAR" => "nuclear",
            "NPSHYD" => "hydro_run_of_river",
            "PS" => "hydro_pumped_storage",
            "WIND" => "wind",
            "OTHER" => "other",
            _ => continue,
        };
        kinds.entry(kind.to_owned()).or_default().push((
            start,
            start + Duration::minutes(5),
            value,
        ));
    }
    Some(kinds)
}

/// Half-hourly demand on the transmission grid in MW, without what power stations
/// and pumped storage use and what is exported. Small plants on the local grids
/// are not in it: they are seen as lower demand.
pub(super) async fn demand(
    fetch: &Fetch,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Option<Vec<Point>> {
    #[derive(Deserialize)]
    struct Page {
        data: Vec<Row>,
    }
    #[derive(Deserialize)]
    struct Row {
        #[serde(rename = "publishTime")]
        published: DateTime<Utc>,
        #[serde(rename = "startTime")]
        start: DateTime<Utc>,
        #[serde(rename = "initialDemandOutturn")]
        demand: Option<f64>,
    }
    // Asked for by British days.
    let day = |at: DateTime<Utc>| at.with_timezone(&London).date_naive().to_string();
    let query = [
        ("settlementDateFrom", &*day(from)),
        ("settlementDateTo", &day(to)),
    ];
    let body = fetch(url(&format!("{ELEXON}/demand/outturn"), &query)).await?;
    let mut page: Page = serde_json::from_slice(&body).ok()?;
    page.data.sort_by_key(|row| row.published);
    let rows = page.data.into_iter().filter(|row| row.start >= from);
    let points = rows.filter_map(|row| {
        let end = row.start + Duration::minutes(30);
        Some((row.start, (end, row.demand?)))
    });
    Some(ordered(points.collect()))
}

/// The N2EX day-ahead auction, hourly in GMT, GBP/MWh.
pub(super) async fn day_ahead(fetch: &Fetch) -> Option<Vec<Point>> {
    #[derive(Deserialize)]
    struct Reply {
        success: bool,
        result: Records,
    }
    #[derive(Deserialize)]
    struct Records {
        records: Vec<Record>,
    }
    #[derive(Deserialize)]
    struct Record {
        #[serde(rename = "Date")]
        date: NaiveDate,
        #[serde(rename = "Delivery Period")]
        period: String,
        #[serde(rename = "Price")]
        price: Option<Price>,
    }
    // The portal has served numeric columns both as numbers and as text.
    // Null/missing is handled by Option; other JSON shapes are invalid.
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Price {
        Number(f64),
        Text(String),
    }
    let body = fetch(url(
        NESO,
        &[
            ("resource_id", N2EX),
            ("sort", "Date desc,_id desc"),
            // A week back and tomorrow, hourly.
            ("limit", "240"),
        ],
    ))
    .await?;
    let reply: Reply = serde_json::from_slice(&body).ok()?;
    if !reply.success {
        return None;
    }
    let mut points = BTreeMap::new();
    for record in reply.result.records {
        // No price set for the hour.
        let Some(price) = record.price else { continue };
        let price = match price {
            Price::Number(value) => value,
            Price::Text(value) => value.parse().ok()?,
        };
        // Text parsing also accepts NaN and infinity; neither is a price.
        if !price.is_finite() {
            return None;
        }
        let time = NaiveTime::parse_from_str(record.period.get(..5)?, "%H:%M").ok()?;
        let start = record.date.and_time(time).and_utc();
        points.insert(start, (start + Duration::hours(1), price));
    }
    Some(ordered(points))
}

/// Elexon's APX market index, half-hourly, GBP/MWh. One request may span
/// seven days at most.
pub(super) async fn market_index(
    fetch: &Fetch,
    back: Duration,
    now: DateTime<Utc>,
) -> Option<Vec<Point>> {
    #[derive(Deserialize)]
    struct Page {
        data: Vec<Row>,
    }
    #[derive(Deserialize)]
    struct Row {
        #[serde(rename = "startTime")]
        start: DateTime<Utc>,
        #[serde(rename = "dataProvider")]
        provider: String,
        price: f64,
        volume: f64,
    }
    let body = fetch(url(
        &format!("{ELEXON}/balancing/pricing/market-index"),
        &[
            ("from", &iso(now - back)),
            ("to", &iso(now)),
            ("dataProviders", "APXMIDP"),
        ],
    ))
    .await?;
    let page: Page = serde_json::from_slice(&body).ok()?;
    Some(ordered(
        page.data
            .into_iter()
            // Zero volume means that no index was formed.
            .filter(|row| row.provider == "APXMIDP" && row.volume > 0.0)
            .map(|row| (row.start, (row.start + Duration::minutes(30), row.price)))
            .collect(),
    ))
}

/// Invented answers in the sources' own shapes.
#[cfg(test)]
pub(super) fn fake(url: &reqwest::Url) -> Option<Vec<u8>> {
    use serde_json::json;
    let now = Utc::now();
    let recent = now - Duration::seconds(30);
    let body = match url.host_str()? {
        "api.neso.energy" => {
            let records: Vec<_> = (-3..=3)
                .map(|h| {
                    let at = now + Duration::hours(h);
                    json!({"Date": at.date_naive(), "Delivery Period": at.format("%H:00 - ").to_string(), "Price": 80})
                })
                .collect();
            json!({"success": true, "result": {"records": records}})
        }
        _ if url.path().ends_with("FUELINST") => {
            let mut codes: Vec<String> = url
                .query_pairs()
                .filter(|(k, _)| k == "fuelType")
                .map(|(_, v)| v.into_owned())
                .collect();
            if codes.is_empty() {
                codes = vec!["WIND".into(), "INTFR".into()];
            }
            let data: Vec<_> = codes
                .iter()
                .map(|code| json!({"publishTime": now, "startTime": recent, "fuelType": code, "generation": 100}))
                .collect();
            json!({ "data": data })
        }
        _ if url.path().ends_with("demand/outturn") => {
            json!({"data": [{"publishTime": now, "startTime": recent, "initialDemandOutturn": 100}]})
        }
        _ => {
            json!({"data": [{"startTime": recent, "dataProvider": "APXMIDP", "price": 50, "volume": 1}]})
        }
    };
    serde_json::to_vec(&body).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;

    fn serve(body: serde_json::Value) -> Fetch {
        Arc::new(move |_| {
            let bytes = serde_json::to_vec(&body).unwrap();
            Box::pin(async move { Some(bytes) })
        })
    }

    #[test]
    fn every_british_border_has_its_own_links() {
        let expected: [(&str, &[&str], f64); 6] = [
            ("border:BE~GB", &["INTNEM"], 1.0),
            ("border:DK-DK1~GB", &["INTVKL"], 1.0),
            ("border:FR~GB", &["INTFR", "INTIFA2", "INTELEC"], 1.0),
            ("border:GB~IE", &["INTEW", "INTGRNL", "INTIRL"], -1.0),
            ("border:GB~NL", &["INTNED"], -1.0),
            ("border:GB~NO-NO2", &["INTNSL"], -1.0),
        ];
        for (border, codes, sign) in expected {
            assert_eq!(links(border), Some((codes, sign)), "{border}");
        }
        assert_eq!(links("border:DE-LU~FR"), None);
    }

    #[tokio::test]
    async fn border_flow_needs_every_link_and_follows_the_grid_direction() {
        let row = |start: &str, published: &str, kind: &str, mw: i32| json!({"publishTime": published, "startTime": start, "fuelType": kind, "generation": mw});
        let (early, late) = ("2030-01-01T10:00:00Z", "2030-01-01T10:05:00Z");
        let fetch = serve(json!({"data": [
            row(early, late, "INTEW", 100),
            row(early, early, "INTEW", 999),
            row(early, early, "INTGRNL", -30),
            row(early, early, "INTIRL", 10),
            row(late, late, "INTEW", 100),
        ]}));
        let points = flow(&fetch, "border:GB~IE", Duration::hours(12), Utc::now())
            .await
            .unwrap();
        assert_eq!(points.len(), 1);
        // 80 MW into GB is -80 MW on the GB → IE border.
        assert_eq!(points[0].2, -80.0);
        assert!(
            flow(&fetch, "border:DE-LU~FR", Duration::hours(12), Utc::now())
                .await
                .is_none()
        );
    }

    #[tokio::test]
    async fn the_latest_figure_for_a_half_hour_of_demand_counts() {
        let row = |start: &str, published: &str, mw: Option<i32>| json!({"publishTime": published, "startTime": start, "initialDemandOutturn": mw});
        let (first, second) = ("2030-01-01T10:00:00Z", "2030-01-01T10:30:00Z");
        let fetch = serve(json!({"data": [
            row(first, second, Some(300)),
            row(first, first, Some(200)),
            row(second, second, None),
            row("2030-01-01T09:30:00Z", second, Some(100)),
        ]}));
        let from: DateTime<Utc> = first.parse().unwrap();
        let points = demand(&fetch, from, from + Duration::hours(1)).await;
        assert_eq!(
            points,
            Some(vec![(from, from + Duration::minutes(30), 300.0)])
        );
    }

    #[tokio::test]
    async fn day_ahead_hours_are_read_as_gmt() {
        let fetch = serve(json!({"success": true, "result": {"records": [
            {"Date": "2030-07-01", "Delivery Period": "23:00 - 00:00", "Price": 90.5},
            {"Date": "2030-07-01", "Delivery Period": "22:00 - 23:00", "Price": null},
        ]}}));
        let points = day_ahead(&fetch).await.unwrap();
        assert_eq!(points.len(), 1);
        assert_eq!(iso(points[0].0), "2030-07-01T23:00:00Z");
        assert_eq!(iso(points[0].1), "2030-07-02T00:00:00Z");
    }

    #[tokio::test]
    async fn day_ahead_accepts_finite_numbers_and_text_but_not_missing_prices_as_zero() {
        let fetch = serve(json!({"success": true, "result": {"records": [
            {"Date": "2030-07-01", "Delivery Period": "03:00 - 04:00", "Price": "-12.5", "extra": {"anything": true}},
            {"Date": "2030-07-01", "Delivery Period": "02:00 - 03:00", "Price": 0},
            {"Date": "2030-07-01", "Delivery Period": "01:00 - 02:00", "Price": "0.00"},
            {"Date": "2030-07-01", "Delivery Period": "04:00 - 05:00", "Price": 12.5},
            {"Date": "2030-07-01", "Delivery Period": "05:00 - 06:00", "Price": null},
            {"Date": "2030-07-01", "Delivery Period": "06:00 - 07:00"},
        ]}}));
        let points = day_ahead(&fetch).await.unwrap();
        assert_eq!(
            points
                .iter()
                .map(|(start, _, value)| (iso(*start), *value))
                .collect::<Vec<_>>(),
            [
                ("2030-07-01T01:00:00Z".to_owned(), 0.0),
                ("2030-07-01T02:00:00Z".to_owned(), 0.0),
                ("2030-07-01T03:00:00Z".to_owned(), -12.5),
                ("2030-07-01T04:00:00Z".to_owned(), 12.5),
            ]
        );
    }

    #[tokio::test]
    async fn a_bad_day_ahead_price_invalidates_the_source_not_only_its_hour() {
        for bad in [
            json!(true),
            json!([]),
            json!({"number": 1}),
            json!("missing"),
            json!(""),
            json!("NaN"),
            json!("inf"),
            json!("1e999"),
        ] {
            let fetch = serve(json!({"success": true, "result": {"records": [
                {"Date": "2030-07-01", "Delivery Period": "01:00 - 02:00", "Price": 0},
                {"Date": "2030-07-01", "Delivery Period": "02:00 - 03:00", "Price": bad},
            ]}}));
            assert!(day_ahead(&fetch).await.is_none(), "{bad}");
        }
    }
}
