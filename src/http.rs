//! The page itself and the routes that need no source: health, zones and the
//! background map.
use axum::{
    Json, Router,
    extract::Request,
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use rust_embed::Embed;
use serde::Serialize;

use crate::basemap::Basemap;
use crate::error::ApiError;
use crate::live;
use crate::places::ZONES;

#[derive(Embed)]
#[folder = "frontend/dist/"]
struct FrontendAssets;

pub fn router() -> Router {
    router_with_basemap(Basemap::unavailable())
}

pub fn router_with_basemap(basemap: Basemap) -> Router {
    base_router(basemap).route("/health/ready", get(health))
}

/// The executable serves readiness from its actual live store and workers.
pub fn router_with_health(basemap: Basemap, health: live::Health) -> Router {
    base_router(basemap).merge(health.router())
}

fn base_router(basemap: Basemap) -> Router {
    Router::new()
        .route("/health/live", get(health))
        .route("/api/v1/zones", get(zones))
        .merge(crate::basemap::router(basemap))
        .method_not_allowed_fallback(|| async { ApiError::METHOD })
        .fallback(static_asset)
}

/// Apply after all routes are composed so native entry points, errors, static
/// files and streaming responses inherit the same browser boundary. The app
/// deliberately sends no permissive CORS headers. Public, content-addressed
/// frontend code retains its cache policy; private data and health do not.
pub fn secured(router: Router) -> Router {
    router.layer(middleware::from_fn(protect_response))
}

async fn protect_response(request: Request, next: Next) -> Response {
    let path = request.uri().path();
    let private = path.starts_with("/api/v1/live/") || path.starts_with("/health/");
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    for (name, value) in [
        ("referrer-policy", "no-referrer"),
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("content-security-policy", "frame-ancestors 'none'"),
        ("cross-origin-resource-policy", "same-origin"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    if private {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

/// List the bidding zones
///
/// Every zone on the map with its name and where its label stands. The list is
/// fixed in the program, and the first zone of a country can stand for all of
/// it.
#[cfg_attr(test, utoipa::path(
    get,
    path = "/api/v1/zones",
    operation_id = "getZones",
    responses(
        (status = 200, description = "Approximate bidding zone label points", body = Vec<crate::places::Zone>),
    )
))]
async fn zones() -> Json<&'static [crate::places::Zone]> {
    Json(&ZONES[..])
}

#[cfg(test)]
pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    #[derive(utoipa::OpenApi)]
    #[openapi(paths(zones), components(schemas(ApiError)))]
    struct Api;
    <Api as utoipa::OpenApi>::openapi()
}

/// The unversioned health probe contract, separate from the dashboard API.
#[derive(Serialize)]
struct HealthResponse {
    failing_sources: usize,
    mode: &'static str,
    status: &'static str,
}

/// Process liveness. A source outage is not a reason to restart.
async fn health() -> impl IntoResponse {
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(HealthResponse {
            failing_sources: live::failing_sources(),
            mode: "private-live",
            status: "ok",
        }),
    )
}

async fn static_asset(method: Method, uri: Uri, headers: HeaderMap) -> Response {
    if uri.path().starts_with("/api/") {
        return ApiError::NOT_FOUND.into_response();
    }
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let Some(mut asset) = FrontendAssets::get(path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let content_type = mime_guess::from_path(path)
        .first_or_octet_stream()
        .to_string();
    // Vite puts a content hash in every name under assets/, so those never
    // change. Anything else must be revalidated to pick up a new release.
    let cache_control = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    // The frontend build stores .br and .gz variants next to text assets.
    let mut encoding = None;
    for (name, extension) in [("br", "br"), ("gzip", "gz")] {
        if accepts(&headers, name)
            && let Some(compressed) = FrontendAssets::get(&format!("{path}.{extension}"))
        {
            asset = compressed;
            encoding = Some(name);
            break;
        }
    }
    // The hash is of the bytes sent, so each encoding gets its own tag.
    let hash: String = asset
        .metadata
        .sha256_hash()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let etag = format!("\"{hash}\"");
    let unchanged = headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|tag| {
            let tag = tag.trim();
            tag == "*" || tag.strip_prefix("W/").unwrap_or(tag) == etag
        });
    let mut response = if unchanged {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        let mut response = asset.data.into_owned().into_response();
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, header_value(&content_type));
        if let Some(encoding) = encoding {
            headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static(encoding));
        }
        response
    };
    let headers = response.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control),
    );
    headers.insert(header::ETAG, header_value(&etag));
    headers.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
    response
}

fn header_value(value: &str) -> HeaderValue {
    HeaderValue::from_str(value).expect("MIME types and hex tags are valid header values")
}

/// Whether `Accept-Encoding` names this coding with a non-zero weight.
fn accepts(headers: &HeaderMap, coding: &str) -> bool {
    headers
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|item| {
            let mut parts = item.split(';').map(str::trim);
            parts
                .next()
                .is_some_and(|name| name.eq_ignore_ascii_case(coding))
                && parts
                    .filter_map(|parameter| parameter.strip_prefix("q="))
                    .all(|weight| weight.parse::<f32>().is_ok_and(|weight| weight > 0.0))
        })
}
