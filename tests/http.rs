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
    assert_eq!(snapshot["zones"].as_array().unwrap().len(), 53);
    for zone in snapshot["zones"].as_array().unwrap() {
        let has_price = zone["demo_price_available"].as_bool().unwrap();
        assert_eq!(
            zone["price"]["quality"],
            if has_price { "synthetic" } else { "missing" }
        );
        assert_eq!(zone["price"]["value"].is_number(), has_price);
        assert_eq!(zone["price"]["source"], "synthetic");
    }
    assert_eq!(snapshot["borders"].as_array().unwrap().len(), 102);
    for border in snapshot["borders"].as_array().unwrap() {
        assert!(border["a"].as_str().unwrap() < border["b"].as_str().unwrap());
        assert_eq!(border["flow"]["unit"], "MW");
        assert_eq!(border["flow"]["quality"], "synthetic");
        assert_eq!(border["flow"]["source"], "synthetic");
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
async fn north_sea_and_viking_pairs_are_distinct_addressable_synthetic_flows() {
    let catalog = json("/api/v1/borders").await;
    let snapshot = json("/api/v1/snapshot").await;
    for (index, id, a, b, expected_value) in [
        (100, "GB-NO_2", "GB", "NO_2", 625.0),
        (101, "DK_1-GB", "DK_1", "GB", -750.0),
    ] {
        // The two new pairs are appended after all previous 100 sample indices.
        assert_eq!(catalog[index]["id"], id);
        assert_eq!(catalog[index]["a"], a);
        assert_eq!(catalog[index]["b"], b);
        let border = &snapshot["borders"][index];
        assert_eq!(border["id"], id);
        assert_eq!(border["flow"]["value"].as_f64(), Some(expected_value));
        assert_eq!(border["flow"]["source"], "synthetic");
        assert_eq!(border["flow"]["quality"], "synthetic");
        assert_eq!(border["flow"]["unit"], "MW");
        let series = json(&format!(
            "/api/v1/series?series_id=flow:{id}&from=2026-01-15T08:00:00Z&to=2026-01-15T12:30:00Z"
        ))
        .await;
        let points = series["points"].as_array().unwrap();
        assert_eq!(points.len(), 18);
        assert!(points[..17].iter().all(|p| p["quality"] == "synthetic"));
        assert!(
            points[..17]
                .iter()
                .any(|p| p["value"].as_f64().unwrap() < 0.0)
        );
        assert!(
            points[..17]
                .iter()
                .any(|p| p["value"].as_f64().unwrap() > 0.0)
        );
        assert!(
            points[..17]
                .iter()
                .any(|p| p["value"].as_f64().unwrap() == 0.0)
        );
        assert_eq!(points[16], border["flow"]);
        assert!(points[17]["value"].is_null());
        assert_eq!(points[17]["quality"], "missing");
    }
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

#[tokio::test]
async fn every_geometry_zone_and_documented_border_has_a_consistent_demo_series() {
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
    let snapshot = json("/api/v1/snapshot").await;
    let zones = snapshot["zones"].as_array().unwrap();
    let ids: BTreeSet<_> = zones.iter().map(|z| z["id"].as_str().unwrap()).collect();
    assert_eq!(ids, expected);
    assert_eq!(ids.len(), zones.len(), "no duplicate zone IDs");
    let missing: BTreeSet<_> = zones
        .iter()
        .filter(|z| z["price"]["value"].is_null())
        .map(|z| z["id"].as_str().unwrap())
        .collect();
    assert_eq!(missing, ["CY", "IS", "MT"].into_iter().collect());
    let catalog = json("/api/v1/zones").await;
    assert_eq!(catalog.as_array().unwrap().len(), zones.len());
    let sample = "&from=2026-01-15T12:00:00Z&to=2026-01-15T12:15:00Z";
    for zone in zones {
        let id = zone["id"].as_str().unwrap();
        let series = json(&format!("/api/v1/series?series_id=price:{id}{sample}")).await;
        assert_eq!(series["mode"], "demo");
        assert_eq!(
            series["points"].as_array().unwrap(),
            &vec![zone["price"].clone()]
        );
        assert!(zone["longitude"].as_f64().unwrap().abs() <= 180.0);
        assert!(zone["latitude"].as_f64().unwrap().abs() <= 90.0);
    }
    let borders = snapshot["borders"].as_array().unwrap();
    let mut keys = BTreeSet::new();
    for border in borders {
        let a = border["a"].as_str().unwrap();
        let b = border["b"].as_str().unwrap();
        let id = border["id"].as_str().unwrap();
        assert!(a < b && ids.contains(a) && ids.contains(b));
        assert_eq!(id, format!("{a}-{b}"));
        assert!(keys.insert(id));
        let series = json(&format!("/api/v1/series?series_id=flow:{id}{sample}")).await;
        assert_eq!(series["mode"], "demo");
        assert_eq!(
            series["points"].as_array().unwrap(),
            &vec![border["flow"].clone()]
        );
    }
    // Expanded history, same upper publication/flow cutoff and explicit gaps.
    let old =
        json("/api/v1/series?series_id=price:FR&from=2026-01-10T00:00:00Z&to=2026-01-10T01:00:00Z")
            .await;
    assert!(
        old["points"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["value"].is_number() && p["quality"] == "synthetic")
    );
}
