use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use chrono::{DateTime, Utc};
use control_room::{
    domain::*,
    history::{self, PublishedSeries},
    rights::{AudiencePolicy, Credit, Permissions, Registry, ReviewedGrant, RightsKey},
    store::{Checkpoint, ProviderPurpose, Store},
};
use serde_json::Value;
use tempfile::tempdir;
use tower::ServiceExt;
fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn t(s: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(s, 0).unwrap()
}
fn series(b: &str) -> PublishedSeries {
    PublishedSeries {
        id: id(b),
        key: SeriesKey {
            provider: id("fictional"),
            upstream_series: id("flow"),
            metric: Metric::ActualPhysicalFlow(
                BorderId::new(ZoneId::new("AA").unwrap(), ZoneId::new(b).unwrap()).unwrap(),
            ),
            resolution_seconds: 900.try_into().unwrap(),
        },
        expected_delay_seconds: 900,
        last_known_periods: 4,
        named_link_presentation: None,
    }
}
const fn grant(scope: &'static str, export: bool, expiry: i64) -> ReviewedGrant {
    ReviewedGrant {
        key: RightsKey {
            provider: "fictional",
            series: "flow",
            scope,
        },
        audience: AudiencePolicy::Public,
        permissions: Permissions {
            ingest: true,
            retain: true,
            display: true,
            export,
            derive: false,
        },
        credit: Credit {
            attribution: "Invented source (test only)",
            terms: "test-only",
            source: "https://example.invalid/test",
        },
        evidence: "fictional-test",
        reviewed_at: 1,
        review_expires_at: expiry,
    }
}
static FULL: [ReviewedGrant; 2] = [
    grant("physical-flow|AA|BB|900s", true, i64::MAX),
    grant("physical-flow|AA|CC|900s", true, i64::MAX),
];
static RESTRICTED: [ReviewedGrant; 3] = [
    grant("physical-flow|AA|BB|900s", true, i64::MAX),
    grant("physical-flow|AA|CC|900s", false, i64::MAX),
    grant("physical-flow|AA|DD|900s", true, 2),
];
static EXPIRED: [ReviewedGrant; 2] = [
    grant("physical-flow|AA|BB|900s", true, 2),
    grant("physical-flow|AA|CC|900s", true, 2),
];
fn sample(
    s: &PublishedSeries,
    start: i64,
    value: Option<i64>,
    seen: i64,
    revision: u32,
) -> Observation {
    Observation {
        series: s.key.clone(),
        interval: Interval::new(t(start), t(start + 900)).unwrap(),
        quantity: value.map(Quantity::PowerMilliMw),
        quality: if value.is_none() {
            Quality::Missing
        } else if revision > 1 {
            Quality::Corrected
        } else {
            Quality::Reported
        },
        provenance: Provenance {
            origin: Origin::Provider,
            adapter_version: id("v1"),
            rights_version: id("test"),
            source_revision: Some(revision),
            published_at: None,
            first_seen: t(seen),
        },
    }
}
async fn populate(store: &Store) {
    let a = series("BB");
    let b = series("CC");
    let rows = [
        sample(&a, 900, Some(-9000), 1801, 1),
        sample(&a, 900, Some(0), 2000, 2),
        sample(&a, 1800, None, 2701, 1),
        sample(&a, 3600, Some(5000), 4501, 1),
        sample(&b, 900, Some(99999), 1801, 1),
    ];
    store
        .ingest_provider_window(
            &Checkpoint {
                provider: id("fictional"),
                origin: Origin::Provider,
                stream: id("poll"),
                through: t(4500),
            },
            ProviderPurpose::OneOff,
            &[a.key, b.key],
            Interval::new(t(0), t(4500)).unwrap(),
            &rows,
        )
        .await
        .unwrap();
}
async fn request(app: &Router, uri: &str) -> (StatusCode, Value) {
    let r = app
        .clone()
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = r.status();
    assert_eq!(r.headers()["cache-control"], "no-store");
    let data = to_bytes(r.into_body(), 1024 * 1024).await.unwrap();
    (status, serde_json::from_slice(&data).unwrap())
}
fn query(id: &str, from: i64, to: i64, knowledge: i64, limit: u32) -> String {
    format!(
        "/api/v1/persisted/series?series_id={id}&from={}&to={}&as_of={}&limit={limit}",
        t(from).to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        t(to).to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        t(knowledge).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    )
}
#[tokio::test]
async fn bounded_pagination_preserves_zero_missing_gap_and_revision_as_of() {
    let dir = tempdir().unwrap();
    let store = Store::open_with_registry(dir.path().join("store.sqlite"), Registry::new(&FULL))
        .await
        .unwrap();
    populate(&store).await;
    let app = history::router(store, vec![series("BB"), series("CC")]).unwrap();
    let (status, page) = request(&app, &query("BB", 900, 4500, 5000, 2)).await;
    assert_eq!(status, StatusCode::OK);
    let points = page["points"].as_array().unwrap();
    assert_eq!(points.len(), 2);
    assert_eq!(points[0]["value_milli"], 0);
    assert_eq!(points[0]["source_revision"], 2);
    assert_eq!(points[1]["status"], "reported_missing");
    assert!(points[1]["value_milli"].is_null());
    assert_eq!(points[1]["quality"], "missing");
    assert_eq!(
        page["next_from"],
        t(2700).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    );
    assert_eq!(
        page["series"]["attribution"]["name"],
        "Invented source (test only)"
    );
    let (_, next) = request(&app, &query("BB", 2700, 4500, 5000, 2)).await;
    assert_eq!(next["points"][0]["status"], "unavailable");
    assert!(next["points"][0]["quality"].is_null());
    assert_eq!(next["points"][1]["value_milli"], 5000);
    assert!(next["next_from"].is_null());
    let (_, earlier) = request(&app, &query("BB", 900, 1800, 1900, 2)).await;
    assert_eq!(earlier["points"][0]["value_milli"], -9000);
    assert_eq!(earlier["points"][0]["source_revision"], 1);
    let (_, unknown) = request(&app, &query("BB", 900, 1800, 1800, 2)).await;
    assert_eq!(unknown["points"][0]["status"], "not_yet_expected");
    assert!(unknown["points"][0]["value_milli"].is_null());
    assert_eq!(
        request(&app, &query("BB", 901, 4500, 5000, 2)).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        request(&app, &query("BB", 900, 4500, 5000, 257)).await.0,
        StatusCode::BAD_REQUEST
    );
}
#[tokio::test]
async fn current_rights_hide_expired_restricted_and_unconfigured_provider_values() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("store.sqlite");
    let store = Store::open_with_registry(&path, Registry::new(&FULL))
        .await
        .unwrap();
    populate(&store).await;
    store.close().await;
    let store = Store::open_with_registry(&path, Registry::new(&RESTRICTED))
        .await
        .unwrap();
    let app = history::router(store, vec![series("BB"), series("CC"), series("DD")]).unwrap();
    let denied = request(&app, &query("CC", 900, 1800, 1801, 3)).await;
    let absent = request(&app, &query("ZZ", 900, 1800, 1801, 3)).await;
    let expired = request(&app, &query("DD", 900, 1800, 1801, 3)).await;
    assert_eq!(denied, absent);
    assert_eq!(expired, absent);
    assert_eq!(denied.0, StatusCode::NOT_FOUND);
    let (_, snap) = request(
        &app,
        "/api/v1/persisted/snapshot?at=1970-01-01T00:16:00Z&as_of=1970-01-01T00:30:01Z",
    )
    .await;
    assert_eq!(snap["readings"].as_array().unwrap().len(), 1);
    assert_eq!(snap["readings"][0]["reading"]["value_milli"], -9000);
    assert!(!snap.to_string().contains("99999"));
    drop(app);
    let store = Store::open_with_registry(&path, Registry::new(&EXPIRED))
        .await
        .unwrap();
    let expired = history::router(store, vec![series("BB"), series("CC")]).unwrap();
    assert_eq!(
        request(&expired, &query("BB", 900, 1800, 1801, 3)).await.0,
        StatusCode::NOT_FOUND
    );
    let (_, snap) = request(&expired, "/api/v1/persisted/snapshot").await;
    assert!(snap["readings"].as_array().unwrap().is_empty());
}
#[tokio::test]
async fn snapshot_last_known_is_separate_and_never_fill_missing_current() {
    let dir = tempdir().unwrap();
    let store = Store::open_with_registry(dir.path().join("store.sqlite"), Registry::new(&FULL))
        .await
        .unwrap();
    populate(&store).await;
    let app = history::router(store, vec![series("BB")]).unwrap();
    let (_, snap) = request(
        &app,
        "/api/v1/persisted/snapshot?at=1970-01-01T00:45:00Z&as_of=1970-01-01T01:23:20Z",
    )
    .await;
    let item = &snap["readings"][0];
    assert!(item["reading"]["value_milli"].is_null());
    assert_eq!(item["reading"]["status"], "unavailable");
    assert_eq!(item["last_known"]["reading"]["value_milli"], 0);
    assert_eq!(item["last_known"]["age_at_requested_seconds"], 900);
    assert_eq!(item["last_known"]["stale"], false);
    let (_, snap) = request(
        &app,
        "/api/v1/persisted/snapshot?at=1970-01-01T01:55:00Z&as_of=1970-01-01T02:30:00Z",
    )
    .await;
    let item = &snap["readings"][0];
    assert!(item["reading"]["value_milli"].is_null());
    assert_eq!(item["last_known"]["reading"]["value_milli"], 5000);
    assert_eq!(item["last_known"]["stale"], true);
}
#[tokio::test]
async fn no_opt_in_route_in_default_demo() {
    let r = control_room::http::router()
        .oneshot(
            Request::builder()
                .uri("/api/v1/persisted/snapshot")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn published_time_is_a_second_knowledge_gate_and_catalog_is_not_discovery() {
    let dir = tempdir().unwrap();
    let store = Store::open_with_registry(dir.path().join("store.sqlite"), Registry::new(&FULL))
        .await
        .unwrap();
    let a = series("BB");
    let b = series("CC");
    let mut observation = sample(&a, 900, Some(1234), 1801, 1);
    observation.provenance.published_at = Some(t(2000));
    let hidden = sample(&b, 900, Some(777), 1801, 1);
    store
        .ingest_provider_window(
            &Checkpoint {
                provider: id("fictional"),
                origin: Origin::Provider,
                stream: id("poll"),
                through: t(1800),
            },
            ProviderPurpose::OneOff,
            &[a.key.clone(), b.key],
            Interval::new(t(0), t(1800)).unwrap(),
            &[observation, hidden],
        )
        .await
        .unwrap();
    let app = history::router(store, vec![a]).unwrap();
    let (_, early) = request(&app, &query("BB", 900, 1800, 1900, 2)).await;
    assert!(early["points"][0]["value_milli"].is_null());
    let (_, later) = request(&app, &query("BB", 900, 1800, 2000, 2)).await;
    let point = &later["points"][0];
    assert_eq!(point["value_milli"], 1234);
    assert_eq!(
        point["published_at"],
        t(2000).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    );
    assert!(point.get("local_revision").is_none());
    assert_eq!(
        request(&app, &query("CC", 900, 1800, 2000, 2)).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn malformed_queries_use_static_errors_and_no_store() {
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path().join("store.sqlite")).await.unwrap();
    let app = history::router(store, vec![series("BB")]).unwrap();
    let (status, error) = request(
        &app,
        "/api/v1/persisted/series?series_id=BB&from=arbitrary-secret&to=unknown",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(!error.to_string().contains("arbitrary-secret"));
    let (status, error) = request(&app, "/api/v1/persisted/snapshot?at=arbitrary-secret").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(!error.to_string().contains("arbitrary-secret"));
}

#[tokio::test]
async fn corrupt_provider_identity_matching_an_allowed_id_never_reaches_history_or_snapshot() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let d = tempdir().unwrap();
    let path = d.path().join("store.sqlite");
    let store = Store::open_with_registry(&path, Registry::new(&FULL))
        .await
        .unwrap();
    populate(&store).await;
    store.close().await;
    let mut c = SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(&path)
            .foreign_keys(true),
    )
    .await
    .unwrap();
    sqlx::query("INSERT INTO sources VALUES('not-authorized','provider')")
        .execute(&mut c)
        .await
        .unwrap();
    sqlx::query("UPDATE series SET provider='not-authorized' WHERE b='BB'")
        .execute(&mut c)
        .await
        .unwrap();
    c.close().await.unwrap();
    let store = Store::open_with_registry(&path, Registry::new(&RESTRICTED))
        .await
        .unwrap();
    let app = history::router(store, vec![series("BB"), series("CC")]).unwrap();
    let (status, page) = request(&app, &query("BB", 900, 4500, 5000, 10)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        page["points"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["value_milli"].is_null() && p["first_seen"].is_null())
    );
    let (_, snap) = request(
        &app,
        "/api/v1/persisted/snapshot?at=1970-01-01T01:00:00Z&as_of=1970-01-01T01:23:20Z",
    )
    .await;
    assert_eq!(snap["readings"].as_array().unwrap().len(), 1);
    assert!(snap["readings"][0]["reading"]["value_milli"].is_null());
    assert!(snap["readings"][0]["last_known"].is_null());
    // Authorized configured metadata can remain visible, but a corrupted
    // stored identity must not supply bounds (a different scope's history).
    let (_, coverage) = request(&app, "/api/v1/persisted/capabilities").await;
    let entry = &coverage["series"][0];
    assert_eq!(coverage["series"].as_array().unwrap().len(), 1);
    assert_eq!(entry["series"]["id"], "BB");
    assert!(entry["earliest_start"].is_null());
    assert!(entry["latest_end"].is_null());
}

#[tokio::test]
async fn coverage_only_reports_authorized_catalog_bounds_not_raw_or_restricted_values() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("store.sqlite");
    let store = Store::open_with_registry(&path, Registry::new(&FULL))
        .await
        .unwrap();
    populate(&store).await;
    store.close().await;
    let store = Store::open_with_registry(&path, Registry::new(&RESTRICTED))
        .await
        .unwrap();
    let app = history::router(store, vec![series("BB"), series("CC"), series("DD")]).unwrap();
    let (status, body) = request(&app, "/api/v1/persisted/capabilities").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["mode"], "persisted");
    let allowed = body["series"].as_array().unwrap();
    assert_eq!(allowed.len(), 1);
    assert_eq!(allowed[0]["series"]["id"], "BB");
    assert_eq!(
        allowed[0]["earliest_start"],
        t(900).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    );
    assert_eq!(
        allowed[0]["latest_end"],
        t(4500).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    );
    assert!(!body.to_string().contains("99999"));
    assert!(!body.to_string().contains("value_milli"));
    assert_eq!(
        request(&app, "/api/v1/persisted/capabilities?unexpected=sensitive")
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
}
