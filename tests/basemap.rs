use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use control_room::{basemap::Basemap, http};
use tempfile::tempdir;
use tower::ServiceExt;

const FIXTURE: &[u8] = include_bytes!("fixtures/synthetic-context.pmtiles");
const ARCHIVE: &str = "/assets/basemap.pmtiles";

fn request(method: &str, path: &str, headers: &[(&str, &str)]) -> Request<Body> {
    let mut request = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request.body(Body::empty()).unwrap()
}

#[tokio::test]
async fn unavailable_is_safe_and_does_not_expose_paths() {
    let app = http::router();
    let response = app
        .clone()
        .oneshot(request("GET", "/api/v1/basemap", &[]))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(
        to_bytes(response.into_body(), 1024).await.unwrap(),
        r#"{"available":false,"url":null}"#
    );
    assert_eq!(
        app.clone()
            .oneshot(request("GET", ARCHIVE, &[]))
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.oneshot(request("GET", "/assets/other.pmtiles", &[]))
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn byte_ranges_cache_and_head_are_consistent() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("context.pmtiles");
    std::fs::write(&path, FIXTURE).unwrap();
    let app = http::router_with_basemap(Basemap::open(&path).unwrap());
    let response = app
        .clone()
        .oneshot(request("GET", "/api/v1/basemap", &[]))
        .await
        .unwrap();
    assert_eq!(
        to_bytes(response.into_body(), 1024).await.unwrap(),
        r#"{"available":true,"url":"/assets/basemap.pmtiles"}"#
    );
    let response = app
        .clone()
        .oneshot(request("HEAD", ARCHIVE, &[]))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let etag = response.headers()[header::ETAG]
        .to_str()
        .unwrap()
        .to_string();
    assert_eq!(
        response.headers()[header::CONTENT_LENGTH].to_str().unwrap(),
        FIXTURE.len().to_string()
    );
    assert_eq!(response.headers()[header::ACCEPT_RANGES], "bytes");
    assert!(
        to_bytes(response.into_body(), 1024)
            .await
            .unwrap()
            .is_empty()
    );
    for (range, start, end) in [
        ("bytes=0-6", 0, 6),
        ("bytes=-12", FIXTURE.len() - 12, FIXTURE.len() - 1),
        ("bytes=120-", 120, FIXTURE.len() - 1),
        ("bytes=0-99999", 0, FIXTURE.len() - 1),
    ] {
        let response = app
            .clone()
            .oneshot(request("GET", ARCHIVE, &[("range", range)]))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT, "{range}");
        assert_eq!(
            response.headers()[header::CONTENT_RANGE].to_str().unwrap(),
            format!("bytes {start}-{end}/{}", FIXTURE.len())
        );
        assert_eq!(response.headers()[header::ETAG], etag.as_str());
        assert!(response.headers().get(header::CONTENT_ENCODING).is_none());
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "public, max-age=300, must-revalidate"
        );
        assert_eq!(
            to_bytes(response.into_body(), 1024).await.unwrap(),
            &FIXTURE[start..=end]
        );
    }
    for range in [
        "bytes=9999-",
        "bytes=12-1",
        "bytes=-0",
        "bytes=0-1,4-5",
        "bytes=+1-4",
        "items=0-3",
        "bytes=18446744073709551616-",
    ] {
        let response = app
            .clone()
            .oneshot(request("GET", ARCHIVE, &[("range", range)]))
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::RANGE_NOT_SATISFIABLE,
            "{range}"
        );
        assert_eq!(
            response.headers()[header::CONTENT_RANGE].to_str().unwrap(),
            format!("bytes */{}", FIXTURE.len())
        );
    }
    let response = app
        .clone()
        .oneshot(request("GET", ARCHIVE, &[("if-none-match", &etag)]))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
    let response = app
        .clone()
        .oneshot(request("GET", ARCHIVE, &[("if-match", "\"wrong\"")]))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PRECONDITION_FAILED);
    let response = app
        .clone()
        .oneshot(request(
            "GET",
            ARCHIVE,
            &[("if-range", "\"wrong\""), ("range", "bytes=0-6")],
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(to_bytes(response.into_body(), 1024).await.unwrap(), FIXTURE);
    let response = app
        .oneshot(request(
            "GET",
            ARCHIVE,
            &[("if-range", &etag), ("range", "bytes=0-6")],
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
}

#[tokio::test]
async fn concurrent_streams_and_changed_file_fallback() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("context.pmtiles");
    // Extra trailing bytes make the local fixture exercise multiple bounded reads.
    let mut extended = FIXTURE.to_vec();
    extended.extend((0..180_000).map(|i| (i % 251) as u8));
    std::fs::write(&path, &extended).unwrap();
    let app = http::router_with_basemap(Basemap::open(&path).unwrap());
    let read = |start, end| {
        let app = app.clone();
        async move {
            let range = format!("bytes={start}-{end}");
            let response = app
                .oneshot(request("GET", ARCHIVE, &[("range", &range)]))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
            to_bytes(response.into_body(), 200_000).await.unwrap()
        }
    };
    let (a, b) = tokio::join!(read(1, 100_000), read(40_000, 150_000));
    assert_eq!(a, &extended[1..=100_000]);
    assert_eq!(b, &extended[40_000..=150_000]);
    std::fs::write(&path, b"changed").unwrap();
    let response = app
        .clone()
        .oneshot(request("GET", "/api/v1/basemap", &[]))
        .await
        .unwrap();
    assert_eq!(
        to_bytes(response.into_body(), 1024).await.unwrap(),
        r#"{"available":false,"url":null}"#
    );
    assert_eq!(
        app.oneshot(request("GET", ARCHIVE, &[]))
            .await
            .unwrap()
            .status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
}

#[test]
fn malformed_headers_are_rejected() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("archive.pmtiles");
    for byte in [0, 7, 99, 101] {
        let mut bad = FIXTURE.to_vec();
        bad[byte] = 255;
        std::fs::write(&path, bad).unwrap();
        assert!(Basemap::open(&path).is_err());
    }
    let mut bad = FIXTURE.to_vec();
    bad[8..16].copy_from_slice(&u64::MAX.to_le_bytes());
    std::fs::write(&path, bad).unwrap();
    assert!(Basemap::open(&path).is_err());
    std::fs::write(&path, &FIXTURE[..127]).unwrap();
    assert!(Basemap::open(&path).is_err());
    assert!(Basemap::open(dir.path()).is_err());
}

#[tokio::test]
async fn online_context_is_explicit_capability_only_and_never_a_server_proxy() {
    let app = http::router_with_basemap(Basemap::unavailable().with_online_context(true));
    let response = app
        .clone()
        .oneshot(request("GET", "/api/v1/basemap", &[]))
        .await
        .unwrap();
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(
        to_bytes(response.into_body(), 1024).await.unwrap(),
        r#"{"available":false,"url":null,"online_available":true}"#
    );
    for path in [
        ARCHIVE,
        "/api/v1/basemap/tiles/0/0/0.pbf",
        "/assets/basemap.pbf",
    ] {
        assert_eq!(
            app.clone()
                .oneshot(request("GET", path, &[]))
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
    }
    let dir = tempdir().unwrap();
    let path = dir.path().join("context.pmtiles");
    std::fs::write(&path, FIXTURE).unwrap();
    let both = http::router_with_basemap(Basemap::open(&path).unwrap().with_online_context(true));
    let response = both
        .oneshot(request("GET", "/api/v1/basemap", &[]))
        .await
        .unwrap();
    assert_eq!(
        to_bytes(response.into_body(), 1024).await.unwrap(),
        r#"{"available":true,"url":"/assets/basemap.pmtiles","online_available":true}"#
    );
}
