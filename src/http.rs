//! Read-only HTTP entry point, currently backed exclusively by synthetic data.
use axum::{
    Json, Router,
    extract::Query,
    http::{Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{DateTime, Datelike, Duration, Utc};
use rust_embed::Embed;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::basemap::Basemap;
use crate::demo::{self, BORDERS, INTERVAL_SECONDS, MODE, Metric, Reading, SOURCE, ZONES};

#[derive(Embed)]
#[folder = "frontend/dist/"]
struct FrontendAssets;

pub fn router() -> Router {
    router_with_basemap(Basemap::unavailable())
}

pub fn router_with_basemap(basemap: Basemap) -> Router {
    Router::new()
        .route("/health/live", get(health))
        .route("/health/ready", get(health))
        .route("/api/v1/sources", get(sources))
        .route("/api/v1/zones", get(|| async { Json(&ZONES[..]) }))
        .route("/api/v1/borders", get(|| async { Json(&BORDERS[..]) }))
        .route("/api/v1/snapshot", get(snapshot))
        .route("/api/v1/series", get(series))
        .merge(crate::basemap::router(basemap))
        .fallback(static_asset)
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok", "mode": MODE }))
}

async fn sources() -> Json<Value> {
    Json(json!([{ "id": SOURCE, "label": "Synthetic demo", "status": MODE }]))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SnapshotQuery {
    at: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
struct ZoneSnapshot {
    #[serde(flatten)]
    zone: demo::Zone,
    price: Reading,
}

#[derive(Serialize)]
struct BorderSnapshot {
    #[serde(flatten)]
    border: demo::Border,
    flow: Reading,
}

#[derive(Serialize)]
struct Snapshot {
    mode: &'static str,
    at: DateTime<Utc>,
    zones: Vec<ZoneSnapshot>,
    borders: Vec<BorderSnapshot>,
}

type ApiError = (StatusCode, Json<Value>);
fn bad_request(message: &'static str) -> ApiError {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": message })))
}

fn validate_at(at: DateTime<Utc>) -> Result<DateTime<Utc>, ApiError> {
    if !(1970..=2100).contains(&at.year()) {
        return Err(bad_request("Date must be between 1970 and 2100 UTC."));
    }
    Ok(at)
}

async fn snapshot(Query(query): Query<SnapshotQuery>) -> Result<Json<Snapshot>, ApiError> {
    let at = validate_at(query.at.unwrap_or_else(demo::reference_time))?;
    Ok(Json(Snapshot {
        mode: MODE,
        at,
        zones: ZONES
            .iter()
            .copied()
            .enumerate()
            .map(|(index, zone)| ZoneSnapshot {
                zone,
                price: Metric::Price(index).reading(at),
            })
            .collect(),
        borders: BORDERS
            .iter()
            .copied()
            .enumerate()
            .map(|(index, border)| BorderSnapshot {
                border,
                flow: Metric::PhysicalFlow(index).reading(at),
            })
            .collect(),
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SeriesQuery {
    series_id: String,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
}

#[derive(Serialize)]
struct Series {
    mode: &'static str,
    series_id: String,
    points: Vec<Reading>,
}

async fn series(Query(query): Query<SeriesQuery>) -> Result<Json<Series>, ApiError> {
    let from = validate_at(query.from)?;
    let to = validate_at(query.to)?;
    if to <= from || to - from > Duration::days(7) {
        return Err(bad_request(
            "Use an increasing time window of at most seven days.",
        ));
    }
    let metric = Metric::from_series_id(&query.series_id).ok_or((
        StatusCode::NOT_FOUND,
        Json(json!({"error": "Series not found."})),
    ))?;
    // Return complete native periods which intersect the requested window.
    let mut at = demo::floor_interval(from);
    let mut points = Vec::new();
    while at < to {
        points.push(metric.reading(at));
        at += Duration::seconds(INTERVAL_SECONDS);
    }
    Ok(Json(Series {
        mode: MODE,
        series_id: query.series_id,
        points,
    }))
}

async fn static_asset(method: Method, uri: Uri) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    match FrontendAssets::get(path) {
        Some(asset) => (
            StatusCode::OK,
            [(
                header::CONTENT_TYPE,
                mime_guess::from_path(path)
                    .first_or_octet_stream()
                    .to_string(),
            )],
            asset.data.into_owned(),
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}
