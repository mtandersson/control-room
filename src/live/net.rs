//! The one way out to the sources, and what every view's route has in common.
use super::national::Exchanges;
use super::reach::{Failure, REACH};
use super::{
    energinet_limit::{self, Reader as EnerginetReader, TransportFailure},
    grid,
};
use crate::error::ApiError;
use crate::rights::{Confidential, Credit, Operation, RightsKey, Viewer, private_live_registry};
use axum::{
    Json,
    extract::FromRequestParts,
    http::{header, request::Parts},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, NaiveDate, NaiveTime, SecondsFormat, TimeZone, Utc};
use chrono_tz::Europe::Stockholm;
use futures_util::future::BoxFuture;
use reqwest::{Client, Url, redirect::Policy};
use serde::Serialize;
use std::sync::Arc;

pub(super) const ELPRISET: &str = "www.elprisetjustnu.se";
const MAX_BODY: usize = 4 * 1024 * 1024;

/// GET one fixed HTTPS URL. Injected so tests never touch the network.
pub type Fetch = Arc<dyn Fn(Url) -> BoxFuture<'static, Option<Vec<u8>>> + Send + Sync>;

/// POST a JSON query to one fixed HTTPS URL. Only the Rebase Grid API's
/// many-series read needs it.
pub type Post = Arc<dyn Fn(Url, Vec<u8>) -> BoxFuture<'static, Option<Vec<u8>>> + Send + Sync>;

/// Sources that never answer, for a server that must contact none.
pub(super) fn no_fetch() -> Fetch {
    Arc::new(|_| Box::pin(async { None }))
}

pub(super) fn no_post() -> Post {
    Arc::new(|_, _| Box::pin(async { None }))
}

async fn read_response(
    client: &Client,
    request: reqwest::Request,
) -> Result<Vec<u8>, TransportFailure> {
    let failure = |error| TransportFailure::from(Failure::of(&error));
    let mut response = client.execute(request).await.map_err(failure)?;
    if response.status() != reqwest::StatusCode::OK {
        let status = response.status().as_u16();
        // Keep only transient scheduling headers and only for the exact
        // 429 outcome; no header is logged or stored as received.
        return Err(TransportFailure {
            failure: Failure::Status(status),
            retry_after: (status == 429)
                .then(|| response.headers().get(header::RETRY_AFTER).cloned())
                .flatten(),
            server_date: (status == 429)
                .then(|| response.headers().get(header::DATE).cloned())
                .flatten(),
        });
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(failure)? {
        if body.len() + chunk.len() > MAX_BODY {
            return Err(Failure::TooLarge.into());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub(super) async fn body_of(request: reqwest::RequestBuilder) -> Option<Vec<u8>> {
    let (client, request) = request.build_split();
    let request = request.ok()?;
    let host = request.url().host_str()?.to_owned();
    let body = read_response(&client, request).await.map_err(|e| e.failure);
    REACH.log(&host, reached(&host, &body));
    body.ok()
}

/// What a request says of its source.
fn reached(host: &str, body: &Result<Vec<u8>, Failure>) -> Result<(), Failure> {
    match body {
        // A day whose prices are not out yet has no file.
        Err(Failure::Status(404)) if host == ELPRISET => Ok(()),
        Err(failure) => Err(*failure),
        Ok(_) => Ok(()),
    }
}

pub(super) async fn network(
    store: crate::store::Store,
    durable: bool,
    grid_key: Option<Confidential<String>>,
    fingrid_key: Option<Confidential<String>>,
    entsoe_key: Option<Confidential<String>>,
    epias: Option<super::epias::Login>,
) -> Result<(Fetch, Post, Exchanges), reqwest::Error> {
    let client = Client::builder()
        .https_only(true)
        .redirect(Policy::none())
        .timeout(std::time::Duration::from_secs(30))
        .user_agent("control-room")
        .build()?;
    let client_for_energinet = client.clone();
    let transport: energinet_limit::Transport = Arc::new(move |url| {
        let client = client_for_energinet.clone();
        Box::pin(async move {
            let request = client
                .get(url)
                .build()
                .map_err(|error| TransportFailure::from(Failure::of(&error)))?;
            read_response(&client, request).await
        })
    });
    let energinet = if super::collect::allowed("energinet", "physical-flow").is_some() {
        Some(EnerginetReader::restore(store, durable, transport, &REACH).await)
    } else {
        None
    };
    let exchanges = Exchanges {
        epias: epias.map(|login| super::epias::post(client.clone(), login)),
        elma: Some(super::elma::call(client.clone())),
        energinet,
    };
    let key = grid_key.map(Arc::new);
    let fingrid_key = fingrid_key.map(Arc::new);
    let entsoe_key = entsoe_key.map(Arc::new);
    let (poster, post_key) = (client.clone(), key.clone());
    let post: Post = Arc::new(move |url: Url, json: Vec<u8>| {
        let mut request = poster
            .post(url.clone())
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(json);
        if let (Some(grid::HOST), Some(key)) = (url.host_str(), post_key.as_ref()) {
            request = request.header("X-API-Key", key.expose_to_transport());
        }
        Box::pin(body_of(request))
    });
    let fetch: Fetch = Arc::new(move |url: Url| {
        // Direct Energinet is only contacted through its reserved source
        // reader below. The generic transport must not bypass that gate.
        if url.host_str() == Some(energinet_limit::HOST) {
            return Box::pin(async { None });
        }
        let mut request = client.get(url.clone());
        // Each key goes to its own origin only.
        if let (Some(grid::HOST), Some(key)) = (url.host_str(), key.as_ref()) {
            request = request.header("X-API-Key", key.expose_to_transport());
        }
        if let (Some("data.fingrid.fi"), Some(key)) = (url.host_str(), fingrid_key.as_ref()) {
            request = request.header("x-api-key", key.expose_to_transport());
        }
        if let (Some(super::entsoe::HOST), Some(key)) = (url.host_str(), entsoe_key.as_ref()) {
            request = request
                .header("SECURITY_TOKEN", key.expose_to_transport())
                // The platform often takes tens of seconds.
                .timeout(std::time::Duration::from_secs(90));
        }
        Box::pin(body_of(request))
    });
    Ok((fetch, post, exchanges))
}

pub(super) fn allowed_in(scope: &str, provider: &str, series: &str) -> Option<Credit> {
    // Current pipelines ingest, retain, derive and serve through the same
    // private view. Require all applicable permissions rather than treating
    // permission to view as permission to collect or transform data.
    let key = RightsKey {
        provider,
        series,
        scope,
    };
    let registry = private_live_registry();
    let owner = Viewer::local_owner();
    for op in [
        Operation::Ingest,
        Operation::Retain,
        Operation::DerivativeApi,
    ] {
        registry.authorize(key, &owner, op, |_| ()).ok()?;
    }
    registry
        .authorize(key, &owner, Operation::ReadApi, |credit| credit)
        .ok()
}

/// Exact persisted-key eligibility. Production always consults the live
/// registry and wall clock; tests may additionally narrow that decision
/// for one isolated service instance to simulate separately expiring grants.
#[cfg(test)]
type Narrower = std::sync::Arc<dyn Fn(&crate::store::Key) -> bool + Send + Sync>;

#[derive(Default)]
pub(super) struct Access {
    #[cfg(test)]
    narrower: Option<Narrower>,
}

impl Access {
    pub fn allows(&self, key: &crate::store::Key) -> bool {
        let allowed = stored_allowed(key.measure.name(), key.source, &key.area);
        #[cfg(test)]
        let allowed = allowed && self.narrower.as_ref().is_none_or(|check| check(key));
        allowed
    }

    #[cfg(test)]
    pub fn narrowed(check: impl Fn(&crate::store::Key) -> bool + Send + Sync + 'static) -> Self {
        Self {
            narrower: Some(std::sync::Arc::new(check)),
        }
    }
}

/// Independent artificial expiry times for exact price-source grants, only
/// available to tests. The real production registry remains an outer guard.
#[cfg(test)]
pub(super) fn test_price_access(
    expiries: &[(&'static str, i64)],
    clock: std::sync::Arc<std::sync::atomic::AtomicI64>,
) -> Access {
    use crate::rights::{
        AudiencePolicy, PRIVATE_LIVE_EUROPE_SCOPE, Permissions, Registry, ReviewedGrant,
    };
    let rows: Vec<_> = expiries
        .iter()
        .map(|&(provider, expires)| ReviewedGrant {
            key: RightsKey {
                provider,
                series: "day-ahead-price",
                scope: PRIVATE_LIVE_EUROPE_SCOPE,
            },
            audience: AudiencePolicy::Public,
            permissions: Permissions {
                ingest: true,
                retain: true,
                display: true,
                export: true,
                derive: true,
            },
            credit: Credit {
                attribution: "Synthetic fixture",
                terms: "https://example.invalid/terms",
                source: "https://example.invalid/data",
            },
            evidence: "synthetic fixture only",
            reviewed_at: 0,
            review_expires_at: expires,
        })
        .collect();
    Access::narrowed(move |key| {
        if key.measure != crate::store::Measure::DayAheadPrice {
            return true;
        }
        let viewer = Viewer::local_owner();
        let rights = RightsKey {
            provider: key.source,
            series: "day-ahead-price",
            scope: PRIVATE_LIVE_EUROPE_SCOPE,
        };
        let now = clock.load(std::sync::atomic::Ordering::SeqCst);
        [
            Operation::Ingest,
            Operation::Retain,
            Operation::ReadApi,
            Operation::DerivativeApi,
        ]
        .into_iter()
        .all(|op| Registry::new(&rows).test_authorize_at(rights, &viewer, op, now))
    })
}

/// Resolve persisted series using its publisher, measure and scope. No rights
/// are inferred from the presence of a row, nor from an unknown source name.
pub(super) fn stored_allowed(measure: &str, source: &str, area: &crate::store::Area) -> bool {
    let (kind, area, to) = area.columns();
    metadata_allowed(measure, source, kind, area, to)
}

pub(super) fn metadata_allowed(
    measure: &str,
    source: &str,
    kind: &str,
    area: &str,
    to: &str,
) -> bool {
    use crate::rights::{
        PRIVATE_LIVE_EUROPE_SCOPE as EUROPE, PRIVATE_LIVE_SCOPE as SWEDEN,
        private_live::PRIVATE_LIVE_POWER_SCOPE as POWER,
    };
    let (series, scopes): (&str, &[&str]) = match (measure, source) {
        ("market_index_price", "elexon") => ("day-ahead-price", &[EUROPE]),
        ("day_ahead_price", source) if source != "elexon" => ("day-ahead-price", &[EUROPE, SWEDEN]),
        ("exchange_rate", _) => ("exchange-rate", &[EUROPE]),
        ("physical_flow", _) => ("physical-flow", &[EUROPE, SWEDEN]),
        ("transfer_capacity", "jao") => ("nordic-max-exchange", &[SWEDEN]),
        ("transfer_capacity", _) => ("transfer-capacity", &[EUROPE]),
        ("load", _) => ("total-load", &[POWER, SWEDEN]),
        ("storage_load", _) => ("total-load", &[POWER]),
        ("generation", _) => ("generation", &[POWER]),
        ("settled_generation", _) => ("settled-production", &[POWER]),
        ("daily_consumption", _) => ("settlement-consumption", &[SWEDEN]),
        ("monthly_consumption", _) => ("monthly-use", &[SWEDEN]),
        ("monthly_production", _) => ("monthly-production", &[POWER]),
        _ => return false,
    };
    let swedish = |id: &str| ["SE_1", "SE_2", "SE3", "SE4"].contains(&id);
    scopes.iter().any(|scope| {
        (*scope != SWEDEN
            || (matches!(kind, "zone" | "country" | "border")
                && (swedish(area) || swedish(to) || (kind == "country" && area == "SE"))))
            && allowed_in(scope, source, series).is_some()
    })
}

pub(super) fn url(base: &str, query: &[(&str, &str)]) -> Url {
    let mut url = Url::parse(base).expect("static public URL");
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    url
}
pub(super) fn iso(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// The start of a Swedish market day.
pub(super) fn midnight(date: NaiveDate) -> DateTime<Utc> {
    Stockholm
        .from_local_datetime(&date.and_time(NaiveTime::MIN))
        .earliest()
        .expect("Stockholm midnight exists")
        .with_timezone(&Utc)
}

/// Guards against another website reaching a loopback server by DNS rebinding.
/// The first argument of every private route, so that nothing else of a request
/// is looked at before it.
pub(super) struct Local;
impl<S: Sync> FromRequestParts<S> for Local {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, ApiError> {
        // Host is a DNS-rebinding guard, NOT an authenticated peer identity.
        // Forwarded and X-Forwarded-* are deliberately never trusted here.
        let mut hosts = parts.headers.get_all(header::HOST).iter();
        let host = hosts.next().and_then(|h| h.to_str().ok());
        if hosts.next().is_some() || !host.is_some_and(loopback) {
            return Err(ApiError::REMOTE);
        }
        if !local_browser_context(&parts.headers, host.expect("validated above")) {
            return Err(ApiError::CROSS_ORIGIN);
        }
        Ok(Self)
    }
}

/// The exact allowed HTTP authorities, optionally with a decimal port. Do not
/// accept a prefix, a userinfo suffix, missing bracket, duplicate or invalid port.
fn loopback(host: &str) -> bool {
    let (name, suffix) = if let Some(suffix) = host.strip_prefix("[::1]") {
        ("[::1]", suffix)
    } else if let Some((name, port)) = host.split_once(':') {
        (name, &host[host.len() - port.len() - 1..])
    } else {
        (host, "")
    };
    (name.eq_ignore_ascii_case("localhost") || matches!(name, "127.0.0.1" | "[::1]"))
        && (suffix.is_empty()
            || suffix.strip_prefix(':').is_some_and(|port| {
                !port.is_empty()
                    && port.bytes().all(|byte| byte.is_ascii_digit())
                    && port.parse::<u16>().is_ok()
            }))
}

/// Block explicit cross-origin browser contexts before looking at private data.
/// Fetch Metadata cannot authenticate non-browser clients. An authenticated
/// external proxy must validate its own public origin before rewriting Host;
/// absent Fetch Metadata we only accept an Origin matching the local authority.
fn local_browser_context(headers: &axum::http::HeaderMap, host: &str) -> bool {
    let mut sites = headers.get_all("sec-fetch-site").iter();
    let site = sites.next();
    if sites.next().is_some()
        || site.is_some_and(|value| !matches!(value.to_str(), Ok("same-origin" | "none")))
    {
        return false;
    }
    let mut origins = headers.get_all(header::ORIGIN).iter();
    let Some(origin) = origins.next() else {
        return true;
    };
    if origins.next().is_some() {
        return false;
    }
    let Some(origin) = origin.to_str().ok().and_then(|origin| {
        origin
            .strip_prefix("http://")
            .or_else(|| origin.strip_prefix("https://"))
    }) else {
        return false;
    };
    // An opaque/null origin, arbitrary URL path, userinfo, multiple values or
    // control characters cannot name the origin of a private browser request.
    if origin.is_empty()
        || origin.contains(['/', '?', '#', '@', ',', ' '])
        || origin.parse::<axum::http::uri::Authority>().is_err()
    {
        return false;
    }
    // Modern same-origin browsers also work through a proxy that rewrites
    // Host to localhost; it owns the externally visible scheme and authority.
    matches!(
        site.and_then(|value| value.to_str().ok()),
        Some("same-origin")
    ) || (loopback(origin) && origin.eq_ignore_ascii_case(host))
}

/// An answer that no one is to keep.
pub(super) fn uncached(body: impl Serialize) -> Response {
    ([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{http::StatusCode, routing::get};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_day_without_prices_is_not_a_failure() {
        let missing = Err(Failure::Status(404));
        assert_eq!(reached(ELPRISET, &missing), Ok(()));
        assert_eq!(reached("api.example", &missing), Err(Failure::Status(404)));
        let down = Err(Failure::Status(503));
        assert_eq!(reached(ELPRISET, &down), Err(Failure::Status(503)));
    }

    #[tokio::test]
    async fn real_http_transport_preserves_429_scheduling_headers_only() {
        let app = axum::Router::new()
            .route(
                "/limited",
                get(|| async {
                    (
                        StatusCode::TOO_MANY_REQUESTS,
                        [
                            (header::RETRY_AFTER, "7200"),
                            (header::DATE, "Fri, 01 Jan 2027 12:00:00 GMT"),
                        ],
                        "synthetic",
                    )
                }),
            )
            .route(
                "/busy",
                get(|| async {
                    (
                        StatusCode::SERVICE_UNAVAILABLE,
                        [(header::RETRY_AFTER, "9000")],
                        "synthetic",
                    )
                }),
            )
            .route("/ok", get(|| async { "synthetic body" }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = Client::builder().no_proxy().build().unwrap();
        let request = |path: &str| client.get(format!("{address}{path}")).build().unwrap();
        let error = read_response(&client, request("/limited"))
            .await
            .unwrap_err();
        assert_eq!(error.failure, Failure::Status(429));
        assert_eq!(error.retry_after.unwrap(), "7200");
        assert_eq!(error.server_date.unwrap(), "Fri, 01 Jan 2027 12:00:00 GMT");
        let error = read_response(&client, request("/busy")).await.unwrap_err();
        assert_eq!(error.failure, Failure::Status(503));
        assert!(error.retry_after.is_none() && error.server_date.is_none());
        assert_eq!(
            read_response(&client, request("/ok")).await.unwrap(),
            b"synthetic body"
        );
    }

    #[tokio::test]
    async fn a_request_that_fails_is_counted_until_the_source_answers() {
        let answers = Arc::new(AtomicUsize::new(0));
        let store = crate::store::Store::in_memory().await.unwrap();
        let health = super::super::health::Health::new(store, true, false, false);
        let app = crate::http::router_with_health(crate::basemap::Basemap::unavailable(), health)
            .route(
                "/synthetic-source",
                get(move || {
                    let earlier = answers.fetch_add(1, Ordering::SeqCst);
                    async move {
                        match earlier {
                            0..3 => (StatusCode::SERVICE_UNAVAILABLE, "busy"),
                            _ => (StatusCode::OK, "values"),
                        }
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        let client = Client::builder().no_proxy().build().unwrap();
        let source = format!("{address}/synthetic-source");

        // Exercise the real network handlers through both probe URLs, not a
        // separate serializer/fixture. Probes must not reset source failures.
        async fn probes(client: &Client, address: &str, down: usize) {
            for path in ["/health/live", "/health/ready"] {
                let response = client.get(format!("{address}{path}")).send().await.unwrap();
                assert_eq!(response.status(), StatusCode::OK);
                assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
                let body: serde_json::Value =
                    serde_json::from_slice(&response.bytes().await.unwrap()).unwrap();
                let base = serde_json::json!({"failing_sources": down, "mode": "private-live", "status": "ok"});
                if path == "/health/live" {
                    assert_eq!(body, base);
                } else {
                    for key in ["failing_sources", "mode", "status"] {
                        assert_eq!(body[key], base[key]);
                    }
                    assert_eq!(body["storage"]["readable"], true);
                    if down > 0 {
                        assert_eq!(body["degraded"], true);
                    }
                }
            }
        }

        probes(&client, &address, 0).await;
        for down in [0, 0, 1] {
            assert_eq!(body_of(client.get(&source)).await, None);
            assert_eq!(super::super::failing_sources(), down);
            probes(&client, &address, down).await;
        }
        let body = body_of(client.get(&source)).await;
        assert_eq!(body.unwrap(), b"values");
        assert_eq!(super::super::failing_sources(), 0);
        probes(&client, &address, 0).await;

        for path in ["/health/live", "/health/ready"] {
            let response = client
                .head(format!("{address}{path}"))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
            assert!(response.bytes().await.unwrap().is_empty());
            let response = client
                .post(format!("{address}{path}"))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
            let body: serde_json::Value =
                serde_json::from_slice(&response.bytes().await.unwrap()).unwrap();
            assert_eq!(body["code"], "method_not_allowed");
        }
    }
}
