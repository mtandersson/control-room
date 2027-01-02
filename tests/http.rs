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
    let body = to_bytes(response.into_body(), 4_000_000).await.unwrap();
    (status, body.to_vec())
}

async fn json(uri: &str) -> Value {
    let (status, body) = get(uri).await;
    assert_eq!(status, StatusCode::OK);
    serde_json::from_slice(&body).unwrap()
}

#[tokio::test]
async fn health_and_static_assets() {
    for path in ["/health/live", "/health/ready"] {
        assert_eq!(
            json(path).await,
            serde_json::json!({"status": "ok", "mode": "private-live", "failing_sources": 0}),
        );
    }
    assert_eq!(get("/api/v1/no-such-route").await.0, StatusCode::NOT_FOUND);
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

#[tokio::test]
async fn favicon_is_a_versioned_embedded_svg() {
    use axum::http::header;

    let (_, page) = get("/").await;
    let page = String::from_utf8(page).unwrap();
    let link = page
        .split("<link")
        .find(|tag| tag.starts_with(" rel=\"icon\""))
        .expect("the index declares a favicon");
    assert!(link.contains("type=\"image/svg+xml\""));
    let path = link
        .split('"')
        .find(|value| value.starts_with("/assets/favicon-") && value.ends_with(".svg"))
        .expect("the favicon must have a content-hashed path");
    let response = control_room::http::secured(control_room::http::router())
        .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "image/svg+xml");
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "public, max-age=31536000, immutable"
    );
    assert_eq!(
        response.headers()["cross-origin-resource-policy"],
        "same-origin"
    );
    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    assert_eq!(
        body.as_ref(),
        include_bytes!("../frontend/src/dashboard/assets/favicon.svg")
    );
}

#[tokio::test]
async fn every_zone_on_the_map_has_a_name_and_a_place() {
    use std::collections::BTreeSet;
    let geometry: Value = serde_json::from_str(include_str!(
        "../frontend/src/dashboard/assets/zones.geojson"
    ))
    .unwrap();
    let expected: BTreeSet<_> = geometry["features"]
        .as_array()
        .unwrap()
        .iter()
        .map(
            |feature| match feature["properties"]["zone"].as_str().unwrap() {
                "SE_3" => "SE3",
                "SE_4" => "SE4",
                "DK_2" => "DK2",
                other => other,
            },
        )
        .collect();
    let catalog = json("/api/v1/zones").await;
    let mut shared: serde_json::Value =
        serde_json::from_str(include_str!("../frontend/src/dashboard/zone-catalog.json")).unwrap();
    // Compact names are for the UI, not an additional field on the v1 wire.
    for record in shared.as_array_mut().unwrap() {
        assert!(
            record
                .as_object_mut()
                .unwrap()
                .remove("shortLabel")
                .is_some()
        );
    }
    assert_eq!(catalog, shared);
    let zones = catalog.as_array().unwrap();
    let ids: BTreeSet<_> = zones.iter().map(|z| z["id"].as_str().unwrap()).collect();
    assert_eq!(ids, expected);
    assert_eq!(ids.len(), zones.len(), "no duplicate zone IDs");
    // Swedish selector labels are consistent without changing their canonical
    // map IDs or the first anchor used as a whole-country representative.
    assert_eq!(zones[0]["id"], "SE3");
    for (id, label) in [
        ("SE_1", "Sweden SE1"),
        ("SE_2", "Sweden SE2"),
        ("SE3", "Sweden SE3"),
        ("SE4", "Sweden SE4"),
    ] {
        let zone = zones.iter().find(|zone| zone["id"] == id).unwrap();
        assert_eq!(zone["label"], label);
    }
    for zone in zones {
        assert!(!zone["label"].as_str().unwrap().is_empty());
        assert!(zone["longitude"].as_f64().unwrap().abs() <= 180.0);
        assert!(zone["latitude"].as_f64().unwrap().abs() <= 90.0);
    }
}

#[tokio::test]
async fn embedded_assets_are_compressed_and_cacheable() {
    use axum::http::{HeaderMap, header};

    async fn fetch(
        uri: &str,
        request_headers: &[(&str, &str)],
    ) -> (StatusCode, HeaderMap, Vec<u8>) {
        let mut request = Request::builder().uri(uri);
        for (name, value) in request_headers {
            request = request.header(*name, *value);
        }
        let response = control_room::http::router()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let (parts, body) = response.into_parts();
        let body = to_bytes(body, 3_000_000).await.unwrap().to_vec();
        (parts.status, parts.headers, body)
    }

    let (_, index, page) = fetch("/", &[]).await;
    assert_eq!(index[header::CACHE_CONTROL], "no-cache");
    let page = String::from_utf8(page).unwrap();
    let asset = page
        .split('"')
        .find(|s| s.starts_with("/assets/") && s.ends_with(".js"))
        .unwrap();

    let (status, plain_headers, plain) = fetch(asset, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!plain_headers.contains_key(header::CONTENT_ENCODING));
    assert_eq!(
        plain_headers[header::CACHE_CONTROL],
        "public, max-age=31536000, immutable"
    );
    assert_eq!(plain_headers[header::VARY], "accept-encoding");

    for (accept, expected) in [
        ("gzip, deflate, br", "br"),
        ("gzip", "gzip"),
        ("br;q=0, gzip", "gzip"),
    ] {
        let (status, headers, body) = fetch(asset, &[("accept-encoding", accept)]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers[header::CONTENT_ENCODING], expected, "{accept}");
        assert_eq!(
            headers[header::CONTENT_TYPE],
            plain_headers[header::CONTENT_TYPE]
        );
        assert!(body.len() < plain.len() / 2);
        assert_ne!(headers[header::ETAG], plain_headers[header::ETAG]);
        if expected == "gzip" {
            assert_eq!(body[..2], [0x1f, 0x8b]);
        }

        let tag = headers[header::ETAG].to_str().unwrap();
        let (status, cached, body) = fetch(
            asset,
            &[("accept-encoding", accept), ("if-none-match", tag)],
        )
        .await;
        assert_eq!(status, StatusCode::NOT_MODIFIED);
        assert_eq!(cached[header::ETAG], tag);
        assert!(body.is_empty());
    }
}
