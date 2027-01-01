//! The private browser boundary uses only invented credentials and a memory DB.
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
    response::Response,
};
use futures_util::StreamExt;
use tokio::sync::watch;
use tower::ServiceExt;

async fn request(app: &axum::Router, path: &str, headers: &[(&str, &str)]) -> Response {
    let mut request = Request::builder().uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    app.clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

fn protected_headers(response: &Response) {
    let headers = response.headers();
    for (name, value) in [
        ("referrer-policy", "no-referrer"),
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("content-security-policy", "frame-ancestors 'none'"),
        ("cross-origin-resource-policy", "same-origin"),
    ] {
        assert_eq!(headers[name], value, "{name}");
    }
    assert!(!headers.contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
    assert!(!headers.contains_key(header::ACCESS_CONTROL_ALLOW_CREDENTIALS));
}

#[tokio::test]
async fn only_valid_local_authorities_and_same_origin_browser_context_reach_private_handlers() {
    let (_close, closing) = watch::channel(false);
    let (live, health) = control_room::live::router_with_health(
        true,
        None,
        None,
        None,
        None,
        Some("".into()),
        closing,
    )
    .await
    .unwrap();
    let app = control_room::http::secured(
        control_room::http::router_with_health(
            control_room::basemap::Basemap::unavailable(),
            health,
        )
        .merge(live),
    );
    let path = "/api/v1/live/coverage";
    for host in [
        "localhost",
        "LOCALHOST:8080",
        "127.0.0.1:8080",
        "[::1]",
        "[::1]:8080",
    ] {
        let response = request(&app, path, &[("host", host)]).await;
        assert_eq!(response.status(), StatusCode::OK, "{host}");
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        protected_headers(&response);
    }
    // Forged headers do not turn an external Host into a local destination.
    for host in [
        "localhost.evil.invalid",
        "127.0.0.1.evil.invalid",
        "localhost:bad",
        "localhost:",
        "localhost:65536",
        "localhost:0:22",
        "[::1",
        "[::1]evil",
        "[::1]:x",
        "localhost@evil.invalid",
        "evil.invalid",
    ] {
        let response = request(
            &app,
            path,
            &[
                ("host", host),
                ("forwarded", "host=localhost;for=127.0.0.1"),
                ("x-forwarded-host", "localhost"),
                ("x-forwarded-for", "127.0.0.1"),
                ("x-forwarded-user", "owner"),
            ],
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{host}");
        protected_headers(&response);
    }
    for headers in [
        vec![],
        vec![("host", "localhost"), ("host", "evil.invalid")],
        vec![("host", "localhost"), ("sec-fetch-site", "cross-site")],
        vec![("host", "localhost"), ("sec-fetch-site", "same-site")],
        vec![
            ("host", "localhost"),
            ("sec-fetch-site", "same-origin"),
            ("sec-fetch-site", "cross-site"),
        ],
        vec![("host", "localhost"), ("origin", "https://evil.invalid")],
        vec![
            ("host", "localhost"),
            ("origin", "null"),
            ("sec-fetch-site", "same-origin"),
        ],
        vec![
            ("host", "localhost"),
            ("origin", "http://localhost/file"),
            ("sec-fetch-site", "same-origin"),
        ],
        vec![
            ("host", "localhost"),
            ("origin", "http://localhost"),
            ("origin", "https://evil.invalid"),
        ],
    ] {
        let response = request(&app, path, &headers).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{headers:?}");
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        protected_headers(&response);
        let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
        let error: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(error["code"], "access_denied");
    }
    for headers in [
        vec![
            ("host", "localhost:8080"),
            ("origin", "http://localhost:8080"),
        ],
        // A modern same-origin browser can use an operator-controlled proxy
        // that rewrites Host; its external Origin is checked by that proxy.
        vec![
            ("host", "localhost"),
            ("origin", "https://control-room.example.test"),
            ("sec-fetch-site", "same-origin"),
        ],
        vec![("host", "localhost"), ("sec-fetch-site", "none")],
    ] {
        assert_eq!(
            request(&app, path, &headers).await.status(),
            StatusCode::OK,
            "{headers:?}"
        );
    }
    // A real SSE response remains streaming and never becomes cacheable.
    let response = request(&app, "/api/v1/live/changes", &[("host", "localhost")]).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/event-stream"
    );
    assert_eq!(response.headers()["x-accel-buffering"], "no");
    protected_headers(&response);
    let mut body = response.into_body().into_data_stream();
    let first = tokio::time::timeout(std::time::Duration::from_secs(2), body.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(String::from_utf8_lossy(&first).contains("data: []"));

    for path in ["/health/live", "/health/ready", "/api/v1/live/not-a-route"] {
        let response = request(&app, path, &[("host", "localhost")]).await;
        protected_headers(&response);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    }
    let response = request(&app, "/health/ready", &[("host", "localhost")]).await;
    assert_eq!(response.status(), StatusCode::OK);
    let report: serde_json::Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 100_000).await.unwrap()).unwrap();
    assert_eq!(report["offline"], true);
    assert_eq!(report["durable"], false);
    assert_eq!(report["storage"]["readable"], true);
    assert_eq!(report["storage"]["write_enabled"], false);
    assert_eq!(report["failing_sources"], 0);
    let page = request(&app, "/", &[("host", "localhost")]).await;
    assert_eq!(page.status(), StatusCode::OK);
    assert_eq!(page.headers()[header::CACHE_CONTROL], "no-cache");
    protected_headers(&page);
    let body = to_bytes(page.into_body(), 100_000).await.unwrap();
    let page = String::from_utf8(body.to_vec()).unwrap();
    let asset = page
        .split('"')
        .find(|s| s.starts_with("/assets/") && s.ends_with(".js"))
        .unwrap();
    let response = request(&app, asset, &[("host", "localhost")]).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "public, max-age=31536000, immutable"
    );
    protected_headers(&response);
}
