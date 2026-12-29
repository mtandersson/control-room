use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use serde_json::Value;
use tower::ServiceExt;

async fn get(uri: &str) -> (StatusCode, Vec<u8>) {
    let response = control_room::http::router()
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 2_000_000).await.unwrap();
    (status, body.to_vec())
}

async fn json(uri: &str) -> Value {
    let (status, body) = get(uri).await;
    assert_eq!(status, StatusCode::OK);
    serde_json::from_slice(&body).unwrap()
}

#[tokio::test]
async fn demo_is_deterministic_and_explicit() {
    let snapshot = json("/api/v1/snapshot").await;
    assert_eq!(snapshot, json("/api/v1/snapshot").await);
    assert_eq!(snapshot["mode"], "demo");
    assert_eq!(snapshot["at"], "2026-01-15T12:00:00Z");
    assert_eq!(snapshot["zones"].as_array().unwrap().len(), 3);
    for zone in snapshot["zones"].as_array().unwrap() {
        assert_eq!(zone["price"]["quality"], "synthetic");
        assert_eq!(zone["price"]["source"], "synthetic");
    }
    for border in snapshot["borders"].as_array().unwrap() {
        assert!(border["a"].as_str().unwrap() < border["b"].as_str().unwrap());
        assert_eq!(border["flow"]["unit"], "MW");
    }
    let missing = json("/api/v1/snapshot?at=2026-01-16T00:00:00Z").await;
    assert!(missing["zones"][0]["price"]["value"].is_null());
    assert_eq!(missing["zones"][0]["price"]["quality"], "missing");
}

#[tokio::test]
async fn series_preserves_zero_negative_and_missing() {
    let flow = json(
        "/api/v1/series?series_id=flow:DK2-SE4&from=2026-01-14T00:00:00Z&to=2026-01-14T05:00:00Z",
    )
    .await;
    let points = flow["points"].as_array().unwrap();
    assert_eq!(points.len(), 20);
    assert!(
        points
            .iter()
            .any(|point| point["value"].as_f64().unwrap() < 0.0)
    );
    assert!(
        points
            .iter()
            .any(|point| point["value"].as_f64().unwrap() == 0.0)
    );
    assert!(
        points
            .iter()
            .any(|point| point["value"].as_f64().unwrap() > 0.0)
    );
    let price = json(
        "/api/v1/series?series_id=price:SE3&from=2026-01-15T23:45:00Z&to=2026-01-16T00:15:00Z",
    )
    .await;
    assert!(price["points"][0]["value"].is_number());
    assert!(price["points"][1]["value"].is_null());
}

#[tokio::test]
async fn request_validation_and_static_assets() {
    assert_eq!(
        get("/api/v1/snapshot?as_of=2026-01-15T00:00:00Z").await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        get("/api/v1/snapshot?at=bad").await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        get("/api/v1/series?series_id=price:SE3&from=2026-01-14T00:00:00Z&to=2026-01-25T00:00:00Z")
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        get(
            "/api/v1/series?series_id=price:bogus&from=2026-01-14T00:00:00Z&to=2026-01-15T00:00:00Z"
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(get("/api/v1/no-such-route").await.0, StatusCode::NOT_FOUND);
    assert_eq!(get("/health/live").await.0, StatusCode::OK);
    assert_eq!(get("/health/ready").await.0, StatusCode::OK);
    let (status, page) = get("/").await;
    assert_eq!(status, StatusCode::OK);
    let page = String::from_utf8(page).unwrap();
    assert!(page.contains("<title>Control Room</title>"));
    let asset = page
        .split('"')
        .find(|s| s.starts_with("/assets/") && s.ends_with(".js"))
        .unwrap();
    assert_eq!(get(asset).await.0, StatusCode::OK);
}
