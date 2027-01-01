//! A bounded, stored-only auction price chart for the Area view. Zooming
//! never asks a provider for data, and a coarse mean is never an observation.
use super::catalog::{CATALOG, zone_id};
use super::choice::{PRICES, SourcedValue, Used, stored_price_points};
use super::collect::allowed;
use super::europe::credited;
use super::national::{self, Foreign};
use super::net::{Local, midnight, uncached};
use super::rates::{RATE_DAYS, in_euro};
use crate::error::{ApiError, Query};
use crate::rights::{Credit, private_live::can_cache_live};
use crate::store::{Area, Measure, Series, Store};
use axum::{Router, extract::State, response::Response, routing::get};
use chrono::{DateTime, Duration, Utc};
use chrono_tz::Europe::Stockholm;
use serde::{Deserialize, Serialize};

const PRICE: &str = "day-ahead-price";
const RATE: &str = "exchange-rate";
const MAX_DAYS: i64 = 91;
const MAX_NATIVE_POINTS: usize = 1000;

/// What a displayed chart point represents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
#[cfg_attr(test, schema(as = PriceChartResolution))]
enum Resolution {
    /// An actual recorded delivery interval, not an average of other values.
    Interval,
    /// Duration-weighted mean over a UTC hour (clipped at the request edges).
    Hour,
    /// Duration-weighted mean over a Stockholm calendar day, including DST.
    Day,
}
impl Resolution {
    fn for_span(span: Duration, native_points: usize) -> Self {
        if span <= Duration::days(2) && native_points <= MAX_NATIVE_POINTS {
            Self::Interval
        } else if span <= Duration::days(7) {
            Self::Hour
        } else {
            Self::Day
        }
    }

    fn next(self, start: DateTime<Utc>) -> DateTime<Utc> {
        match self {
            Self::Interval => unreachable!("native intervals are not bucketed"),
            Self::Hour => {
                DateTime::from_timestamp((start.timestamp().div_euclid(3600) + 1) * 3600, 0)
                    .expect("bounded chart hour")
            }
            Self::Day => midnight(
                start
                    .with_timezone(&Stockholm)
                    .date_naive()
                    .succ_opt()
                    .expect("bounded chart day"),
            ),
        }
    }
}

/// One recorded delivery interval, weighted aggregate or explicit missing gap.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = PriceChartPoint))]
struct Point {
    /// First instant of the represented interval. Native intervals are uncut
    /// and may meet rather than lie wholly within the requested range.
    start: DateTime<Utc>,
    /// Exclusive end of the represented interval.
    end: DateTime<Utc>,
    /// Auction price in EUR/MWh; for aggregates the duration-weighted mean
    /// of available actual prices only. Null is missing, never zero.
    #[cfg_attr(test, schema(required = true))]
    value: Option<f64>,
    /// One actual publisher, or null if missing or the aggregate mixes publishers.
    #[cfg_attr(test, schema(required = true))]
    source: Option<&'static str>,
    /// Seconds with a known actual price in this represented interval.
    covered_seconds: i64,
    /// The represented interval has some or all of its prices missing.
    partial: bool,
    /// First instant covered by an actual price inside the displayed range.
    /// Selecting a coarse point chooses this instant, never its aggregate
    /// value as if it were the price then. Null for a missing point.
    #[cfg_attr(test, schema(required = true))]
    sample_at: Option<DateTime<Utc>>,
}
impl Point {
    fn missing(start: DateTime<Utc>, end: DateTime<Utc>) -> Self {
        Self {
            start,
            end,
            value: None,
            source: None,
            covered_seconds: 0,
            partial: true,
            sample_at: None,
        }
    }
}

/// A zone's stored auction prices for the chart's exact requested range.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = PriceChartData))]
struct Chart {
    /// Canonical bidding-zone identifier.
    zone: &'static str,
    /// Inclusive requested time.
    from: DateTime<Utc>,
    /// Exclusive requested time.
    to: DateTime<Utc>,
    /// Native intervals, hourly means or daily means.
    resolution: Resolution,
    /// Ordered actual observations, aggregates and explicit missing intervals.
    points: Vec<Point>,
    /// Providers of the values and currency conversion, each credited once.
    sources: Vec<Credit>,
}

/// Match only the source's expected currency and measure variant.
fn matches_series(series: &Series, source: &str, unit: &str) -> bool {
    series.source == source && series.unit == unit && series.variant.is_empty()
}

/// Reads only the zone's price series, and any exchange rates needed. Do not
/// include the GB within-day market index in the day-ahead price chart.
async fn converted(
    store: &Store,
    own: Foreign,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Result<(Vec<SourcedValue>, Vec<Used>), sqlx::Error> {
    let source = own.price.1;
    let currency = own.currency;
    if allowed(source, PRICE).is_none() || allowed(currency.source, RATE).is_none() {
        return Ok((vec![], vec![]));
    }
    let prices = store
        .read(
            Measure::DayAheadPrice,
            &Area::Zone(own.zone.into()),
            from,
            to,
        )
        .await?;
    let rates = store
        .read(
            Measure::ExchangeRate,
            &Area::Currency(currency.code.into()),
            from - Duration::days(RATE_DAYS),
            to,
        )
        .await?;
    let unit = format!("{}/MWh", currency.code);
    let Some(prices) = prices.iter().find(|s| matches_series(s, source, &unit)) else {
        return Ok((vec![], vec![]));
    };
    let Some(rates) = rates
        .iter()
        .find(|s| matches_series(s, currency.source, currency.unit))
    else {
        return Ok((vec![], vec![]));
    };
    let prices: Vec<_> = prices
        .values
        .iter()
        .copied()
        .filter(|v| !v.estimated)
        .collect();
    let rates: Vec<_> = rates
        .values
        .iter()
        .copied()
        .filter(|v| !v.estimated && v.value.is_finite() && v.value > 0.0)
        .collect();
    let values: Vec<_> = in_euro(&prices, &rates, own.time)
        .filter(|v| v.value.is_finite())
        .map(|v| (v, source))
        .collect();
    let used = if values.is_empty() {
        vec![]
    } else {
        vec![(source, PRICE), (currency.source, RATE)]
    };
    Ok((values, used))
}

async fn selected(
    store: &Store,
    zone: &'static str,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Result<(Vec<SourcedValue>, Vec<Used>), sqlx::Error> {
    if let Some(own) = national::foreign(zone) {
        return converted(store, own, from, to).await;
    }
    if !CATALOG.zones.iter().any(|z| z.id == zone && z.price) {
        return Ok((vec![], vec![]));
    }
    let mut found = store
        .read(Measure::DayAheadPrice, &Area::Zone(zone.into()), from, to)
        .await?;
    found.retain(|s| {
        PRICES.into_iter().any(|p| {
            matches_series(s, p, "EUR/MWh")
                && allowed(p, PRICE).is_some()
                && (p != "elprisetjustnu" || matches!(zone, "SE_1" | "SE_2" | "SE3" | "SE4"))
        })
    });
    for series in &mut found {
        series.values.retain(|v| !v.estimated);
    }
    Ok(stored_price_points(found))
}

fn native(values: &[SourcedValue], from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<Point> {
    let mut points = Vec::new();
    let mut covered = from;
    for &(value, source) in values {
        if covered < value.start {
            points.push(Point::missing(covered, value.start));
        }
        points.push(Point {
            start: value.start,
            end: value.end,
            value: Some(value.value),
            source: Some(source),
            covered_seconds: (value.end - value.start).num_seconds(),
            partial: false,
            sample_at: Some(value.start.max(from)),
        });
        covered = covered.max(value.end);
    }
    if covered < to {
        points.push(Point::missing(covered, to));
    }
    points
}

/// Intersect actual half-open intervals with each bucket. Source precedence
/// guarantees the selected intervals do not overlap; zero and negative count.
fn aggregate(
    values: &[SourcedValue],
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    resolution: Resolution,
) -> Vec<Point> {
    let mut points = Vec::new();
    let mut start = from;
    let mut index = 0;
    while start < to {
        let end = resolution.next(start).min(to);
        while index < values.len() && values[index].0.end <= start {
            index += 1;
        }
        let mut seconds = 0;
        let mut weighted = 0.0;
        let mut sample = None;
        let mut source = None;
        let mut mixed = false;
        for &(value, provider) in values[index..].iter().take_while(|(v, _)| v.start < end) {
            let at = start.max(value.start);
            let overlap = (end.min(value.end) - at).num_seconds();
            if overlap <= 0 {
                continue;
            }
            seconds += overlap;
            weighted += value.value * overlap as f64;
            sample.get_or_insert(at);
            mixed |= source.is_some_and(|prior| prior != provider);
            source.get_or_insert(provider);
        }
        points.push(Point {
            start,
            end,
            value: (seconds > 0).then(|| (weighted / seconds as f64 * 100.0).round() / 100.0),
            source: if mixed { None } else { source },
            covered_seconds: seconds,
            partial: seconds < (end - start).num_seconds(),
            sample_at: sample,
        });
        start = end;
    }
    points
}

async fn chart(
    store: &Store,
    zone: &'static str,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Result<Chart, sqlx::Error> {
    let (values, used) = selected(store, zone, from, to).await?;
    let resolution = Resolution::for_span(to - from, values.len());
    let points = match resolution {
        Resolution::Interval => native(&values, from, to),
        _ => aggregate(&values, from, to, resolution),
    };
    Ok(Chart {
        zone,
        from,
        to,
        resolution,
        points,
        sources: credited(used),
    })
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(utoipa::IntoParams))]
#[cfg_attr(test, into_params(parameter_in = Query))]
struct Selection {
    /// Zone name as in `/api/v1/zones`.
    zone: String,
    /// Inclusive start in RFC 3339, on a whole second.
    from: DateTime<Utc>,
    /// Exclusive end in RFC 3339, on a whole second; at most 91 days after
    /// `from` and three days ahead of now (published prices only).
    to: DateTime<Utc>,
}

/// Read a bounded price chart
///
/// Stored day-ahead prices only, without contacting sources or scheduling a
/// read. Windows up to two days use the actual delivery intervals; wider
/// windows up to seven days use hourly means, beyond that daily means.
/// Missing values and partial aggregates are explicit; selecting an aggregate
/// uses its first actual represented timestamp, not its mean.
#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/live/price-chart", operation_id = "getPriceChart", params(Selection),
    responses(
        (status = 200, description = "Stored auction-price chart; no upstream requests", body = Chart, content_type = "application/json", headers(("Cache-Control" = String, description = "no-store"))),
        crate::error::responses::Invalid,
        crate::error::responses::Denied,
        crate::error::responses::UnknownZone,
        crate::error::responses::Database,
    )
))]
async fn read(
    _: Local,
    State(store): State<Store>,
    Query(query): Query<Selection>,
) -> Result<Response, ApiError> {
    if !can_cache_live() {
        return Err(ApiError::NO_RIGHTS);
    }
    let Some(zone) = zone_id(&query.zone).filter(|id| CATALOG.zones.iter().any(|z| z.id == *id))
    else {
        return Err(ApiError::ZONE);
    };
    let (from, to) = (query.from, query.to);
    if from < DateTime::UNIX_EPOCH
        || to <= from
        || to - from > Duration::days(MAX_DAYS)
        || to > Utc::now() + Duration::days(3)
        || from.timestamp_subsec_nanos() != 0
        || to.timestamp_subsec_nanos() != 0
    {
        return Err(ApiError::invalid(
            "Choose a whole-second range of at most 91 days, ending no more than three days ahead.",
        ));
    }
    Ok(uncached(chart(&store, zone, from, to).await?))
}

pub(super) fn router(store: Store) -> Router {
    Router::new()
        .route("/api/v1/live/price-chart", get(read))
        .with_state(store)
}

#[cfg(test)]
pub(super) fn openapi() -> utoipa::openapi::OpenApi {
    #[derive(utoipa::OpenApi)]
    #[openapi(paths(read))]
    struct Api;
    <Api as utoipa::OpenApi>::openapi()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Answer, Key, Value};
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode, header},
    };
    use chrono::NaiveDate;
    use tower::ServiceExt;

    fn at(minutes: i64) -> DateTime<Utc> {
        "2026-01-05T00:00:00Z".parse::<DateTime<Utc>>().unwrap() + Duration::minutes(minutes)
    }
    fn value(a: i64, b: i64, number: f64) -> Value {
        Value::new(at(a), at(b), number)
    }
    fn price(zone: &str, source: &'static str, unit: &'static str) -> Key {
        Key {
            measure: Measure::DayAheadPrice,
            area: Area::Zone(zone.into()),
            variant: String::new(),
            source,
            unit,
        }
    }
    async fn save(store: &Store, series: Vec<(Key, Vec<Value>)>) {
        store
            .save(Answer::new("synthetic/chart", series), Utc::now())
            .await;
    }

    #[tokio::test]
    async fn native_prices_use_source_precedence_and_exact_actual_intervals() {
        let store = Store::in_memory().await.unwrap();
        let mut estimate = value(30, 45, 999.);
        estimate.estimated = true;
        save(
            &store,
            vec![
                (
                    price("SE4", "entsoe", "EUR/MWh"),
                    vec![value(0, 15, -3.), estimate],
                ),
                (
                    price("SE4", "rebase-entsoe", "EUR/MWh"),
                    vec![value(0, 60, 88.), value(60, 75, 0.)],
                ),
                (
                    price("SE4", "elprisetjustnu", "EUR/MWh"),
                    vec![value(15, 30, 4.), value(30, 45, 0.), value(90, 105, -2.)],
                ),
                (price("SE4", "entsoe", "USD/MWh"), vec![value(45, 60, 777.)]),
                (
                    price("SE4", "synthetic", "EUR/MWh"),
                    vec![value(75, 90, 888.)],
                ),
            ],
        )
        .await;
        let result = chart(&store, "SE4", at(0), at(120)).await.unwrap();
        assert_eq!(result.resolution, Resolution::Interval);
        let got: Vec<_> = result
            .points
            .iter()
            .map(|p| {
                (
                    (p.start - at(0)).num_minutes(),
                    (p.end - at(0)).num_minutes(),
                    p.value,
                    p.source,
                    p.sample_at,
                    p.partial,
                )
            })
            .collect();
        assert_eq!(
            got,
            vec![
                (0, 15, Some(-3.), Some("entsoe"), Some(at(0)), false),
                (
                    15,
                    30,
                    Some(4.),
                    Some("elprisetjustnu"),
                    Some(at(15)),
                    false
                ),
                (
                    30,
                    45,
                    Some(0.),
                    Some("elprisetjustnu"),
                    Some(at(30)),
                    false
                ),
                (45, 60, None, None, None, true),
                (60, 75, Some(0.), Some("rebase-entsoe"), Some(at(60)), false),
                (75, 90, None, None, None, true),
                (
                    90,
                    105,
                    Some(-2.),
                    Some("elprisetjustnu"),
                    Some(at(90)),
                    false
                ),
                (105, 120, None, None, None, true),
            ]
        );
        assert_eq!(result.points[0].covered_seconds, 900);
        assert_eq!(result.points[3].covered_seconds, 0);
        // Dragging a window through a native interval never invents a
        // shortened measurement. The representative instant is covered.
        let clipped = chart(&store, "SE4", at(5), at(12)).await.unwrap();
        assert_eq!(clipped.points[0].start, at(0));
        assert_eq!(clipped.points[0].end, at(15));
        assert_eq!(clipped.points[0].sample_at, Some(at(5)));
    }

    #[test]
    fn hourly_means_use_covered_duration_with_an_actual_click_time() {
        let values = vec![
            (value(15, 30, 0.), "entsoe"),
            (value(30, 60, -10.), "elprisetjustnu"),
            (value(90, 120, 12.), "entsoe"),
        ];
        let points = aggregate(&values, at(0), at(180), Resolution::Hour);
        assert_eq!(
            points[0],
            Point {
                start: at(0),
                end: at(60),
                value: Some(-6.67),
                source: None,
                covered_seconds: 2700,
                partial: true,
                sample_at: Some(at(15))
            }
        );
        assert_eq!(points[1].source, Some("entsoe"));
        assert_eq!(points[1].value, Some(12.));
        assert_eq!(points[1].sample_at, Some(at(90)));
        assert_eq!(points[2], Point::missing(at(120), at(180)));
        let edge = aggregate(&values, at(35), at(45), Resolution::Hour);
        assert_eq!(edge[0].covered_seconds, 600);
        assert_eq!(edge[0].value, Some(-10.));
        assert_eq!(edge[0].sample_at, Some(at(35)));
        assert!(!edge[0].partial);
    }

    #[test]
    fn daily_buckets_respect_real_stockholm_dst_lengths() {
        for (day, hours) in [
            (NaiveDate::from_ymd_opt(2026, 3, 29).unwrap(), 23),
            (NaiveDate::from_ymd_opt(2026, 10, 25).unwrap(), 25),
        ] {
            let from = midnight(day);
            let to = midnight(day.succ_opt().unwrap());
            let values: Vec<_> = (0..hours)
                .map(|h| {
                    (
                        Value::new(
                            from + Duration::hours(h),
                            from + Duration::hours(h + 1),
                            h as f64,
                        ),
                        "entsoe",
                    )
                })
                .collect();
            let points = aggregate(&values, from, to, Resolution::Day);
            assert_eq!(points.len(), 1);
            assert_eq!(points[0].covered_seconds, 3600 * hours);
            assert_eq!(points[0].value, Some((hours - 1) as f64 / 2.0));
            assert_eq!(points[0].sample_at, Some(from));
            assert!(!points[0].partial);
        }
        assert_eq!(
            Resolution::for_span(Duration::days(1), 100),
            Resolution::Interval
        );
        assert_eq!(
            Resolution::for_span(Duration::days(2), MAX_NATIVE_POINTS + 1),
            Resolution::Hour
        );
        assert_eq!(
            Resolution::for_span(Duration::days(7), 1000),
            Resolution::Hour
        );
        assert_eq!(
            Resolution::for_span(Duration::days(30), 3000),
            Resolution::Day
        );
    }

    #[tokio::test]
    async fn gb_uses_each_delivery_days_existing_rate_and_never_the_index() {
        let store = Store::in_memory().await.unwrap();
        let rate = Key {
            measure: Measure::ExchangeRate,
            area: Area::Currency("GBP".into()),
            variant: String::new(),
            source: "ecb",
            unit: "EUR/GBP",
        };
        let index = Key {
            measure: Measure::MarketIndexPrice,
            ..price("GB", "elexon", "GBP/MWh")
        };
        save(
            &store,
            vec![
                (
                    price("GB", "neso", "GBP/MWh"),
                    vec![
                        value(0, 60, 10.),
                        value(1440, 1500, 10.),
                        value(14400, 14460, 10.),
                    ],
                ),
                (index, vec![value(60, 90, 123.)]),
                (rate, vec![value(0, 1440, 1.2), value(1440, 2880, 1.3)]),
            ],
        )
        .await;
        let (values, used) = selected(&store, "GB", at(0), at(15000)).await.unwrap();
        assert_eq!(
            values,
            vec![
                (value(0, 60, 12.), "neso"),
                (value(1440, 1500, 13.), "neso")
            ]
        );
        assert_eq!(used, vec![("neso", PRICE), ("ecb", RATE)]);
    }

    async fn get(app: Router, host: &str, path: String) -> (StatusCode, serde_json::Value) {
        let response = app
            .oneshot(
                Request::builder()
                    .uri(path)
                    .header(header::HOST, host)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let body =
            serde_json::from_slice(&to_bytes(response.into_body(), 1_000_000).await.unwrap())
                .unwrap();
        (status, body)
    }
    fn path(zone: &str, from: DateTime<Utc>, to: DateTime<Utc>) -> String {
        format!(
            "/api/v1/live/price-chart?zone={zone}&from={}&to={}",
            super::super::net::iso(from),
            super::super::net::iso(to)
        )
    }

    #[tokio::test]
    async fn route_is_private_bounded_and_stored_only_with_published_future_data() {
        let store = Store::in_memory().await.unwrap();
        let now = DateTime::from_timestamp(Utc::now().timestamp(), 0).unwrap();
        let future = now + Duration::hours(1);
        let end = future + Duration::hours(1);
        save(
            &store,
            vec![(
                price("SE4", "entsoe", "EUR/MWh"),
                vec![Value::new(future, end, 0.)],
            )],
        )
        .await;
        let app = router(store.clone().only_read());
        let (status, body) = get(app.clone(), "localhost", path("SE4", now, end)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["resolution"], "interval");
        assert!(body["points"][0]["value"].is_null());
        assert_eq!(body["points"][1]["value"], 0.);
        assert_eq!(
            body["points"][1]["sample_at"],
            future.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        );
        let (_, body) = get(app.clone(), "localhost", path("SE1", at(0), at(60))).await;
        assert_eq!(body["zone"], "SE_1");
        assert_eq!(body["points"][0]["value"], serde_json::Value::Null);
        let invalid = [
            (path("SE4", at(60), at(0)), StatusCode::BAD_REQUEST),
            (
                path("SE4", at(0), at(0) + Duration::days(92)),
                StatusCode::BAD_REQUEST,
            ),
            (
                path("SE4", now, now + Duration::days(4)),
                StatusCode::BAD_REQUEST,
            ),
            (path("XX", at(0), at(60)), StatusCode::NOT_FOUND),
        ];
        for (uri, expected) in invalid {
            assert_eq!(get(app.clone(), "localhost", uri).await.0, expected);
        }
        assert_eq!(
            get(app, "example.net", path("SE4", at(0), at(60))).await.0,
            StatusCode::FORBIDDEN
        );
        assert!(store.fetched("synthetic/chart").await.unwrap().is_some());
    }
}
