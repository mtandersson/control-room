use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use chrono::{DateTime, Utc};
use control_room::{
    documented_gaps::dispositions_for_window,
    domain::{Id, Interval, Observation, Origin, Provenance, Quality, Quantity},
    history,
    rights::{AudiencePolicy, Credit, Permissions, Registry, ReviewedGrant, RightsKey},
    sources::pilot::{Pilot, Purpose},
    store::{Checkpoint, Store, StoreError},
};
use serde_json::Value;
use tempfile::tempdir;
use tower::ServiceExt;

static GRANTS: [ReviewedGrant; 1] = [ReviewedGrant {
    key: RightsKey {
        provider: "energinet",
        series: "electricity-prodex-5-min-realtime-exchange-sweden",
        scope: "physical-flow|DK2|SE4|300s",
    },
    permissions: Permissions {
        ingest: true,
        retain: true,
        display: true,
        export: true,
        derive: false,
    },
    audience: AudiencePolicy::Public,
    credit: Credit {
        attribution: "Invented measurements for test only",
        source: "https://example.invalid/test",
        terms: "test only",
    },
    evidence: "synthetic fixture only",
    reviewed_at: 1,
    review_expires_at: i64::MAX,
}];

fn utc(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}
fn interval(start: &str, end: &str) -> Interval {
    Interval::new(utc(start), utc(end)).unwrap()
}
fn checkpoint(pilot: Pilot, window: Interval) -> Checkpoint {
    Checkpoint {
        provider: pilot.key().provider,
        origin: Origin::Provider,
        stream: pilot.stream(Purpose::Scheduled),
        through: window.end(),
    }
}
async fn get(router: &Router, path: &str) -> Value {
    let r = router
        .clone()
        .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let bytes = to_bytes(r.into_body(), 1024 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn acknowledged_gap_persists_atomically_without_observation_and_actual_value_supersedes() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("store.sqlite");
    let store = Store::open_with_registry(&db, Registry::new(&GRANTS))
        .await
        .unwrap();
    let pilot = Pilot::EnerginetDk2Se4;
    let key = pilot.key();
    let known = interval("2026-10-25T00:00:00Z", "2026-10-25T01:00:00Z");
    let unknown_tail = interval("2026-10-25T00:00:00Z", "2026-10-25T01:05:00Z");
    let gaps = dispositions_for_window(&key, known, &[]).unwrap();
    // Even the legitimate twelve dispositions cannot justify a thirteenth gap.
    assert!(matches!(
        store
            .ingest_provider_window_with_gaps(
                &checkpoint(pilot, unknown_tail),
                Purpose::Scheduled,
                std::slice::from_ref(&key),
                unknown_tail,
                &[],
                &gaps
            )
            .await,
        Err(StoreError::Coverage)
    ));
    assert_eq!(
        pilot.checkpoint(&store, Purpose::Scheduled).await.unwrap(),
        None
    );
    assert!(matches!(
        store
            .ingest_provider_window(
                &checkpoint(pilot, known),
                Purpose::Scheduled,
                std::slice::from_ref(&key),
                known,
                &[]
            )
            .await,
        Err(StoreError::Coverage)
    ));
    let before = Utc::now() - chrono::TimeDelta::seconds(1);
    // Explicit, reviewed dispositions advance scheduling but insert no measurement.
    assert_eq!(
        store
            .ingest_provider_window_with_gaps(
                &checkpoint(pilot, known),
                Purpose::Scheduled,
                std::slice::from_ref(&key),
                known,
                &[],
                &gaps
            )
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        pilot.checkpoint(&store, Purpose::Scheduled).await.unwrap(),
        Some(known.end())
    );
    assert!(store.at(&key, known.start(), None).await.unwrap().is_none());
    store.close().await;

    let before_read = std::fs::read(&db).unwrap();
    let reader = Store::open_read_only_with_registry(&db, Registry::new(&GRANTS))
        .await
        .unwrap();
    let app = history::router(reader.clone(), history::pilot_flow_catalog()).unwrap();
    let series = "/api/v1/persisted/series?series_id=energinet-dk2-se4&from=2026-10-25T00:00:00Z&to=2026-10-25T01:00:00Z";
    let view = get(&app, series).await;
    let points = view["points"].as_array().unwrap();
    assert_eq!(points.len(), 12);
    for p in points {
        assert_eq!(p["status"], "documented_gap");
        assert!(p["quality"].is_null());
        assert!(p["value_milli"].is_null());
        assert_eq!(
            p["documented_gap"]["notice_id"],
            "energinet-dst-2026-10-25-utc-v1"
        );
    }
    let old = get(
        &app,
        &format!(
            "{series}&as_of={}",
            before.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        ),
    )
    .await;
    assert!(
        old["points"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["status"] == "unavailable")
    );
    let snap = get(&app, "/api/v1/persisted/snapshot?at=2026-10-25T00:00:00Z").await;
    assert_eq!(snap["readings"][0]["reading"]["status"], "documented_gap");
    let capabilities = get(&app, "/api/v1/persisted/capabilities").await;
    assert!(
        capabilities["series"]
            .as_array()
            .unwrap()
            .iter()
            .all(|series| series["earliest_start"].is_null() && series["latest_end"].is_null())
    );
    drop(app);
    reader.close().await;
    assert_eq!(std::fs::read(&db).unwrap(), before_read);
    // A provider correction after its notice can coexist with the audit rows.
    let store = Store::open_with_registry(&db, Registry::new(&GRANTS))
        .await
        .unwrap();
    let actual = Observation {
        series: key.clone(),
        interval: interval("2026-10-25T00:00:00Z", "2026-10-25T00:05:00Z"),
        quantity: Some(Quantity::PowerMilliMw(-123456)),
        quality: Quality::Preliminary,
        provenance: Provenance {
            origin: Origin::Provider,
            adapter_version: Id::new("test-only").unwrap(),
            rights_version: Id::new("test-only").unwrap(),
            source_revision: None,
            published_at: None,
            first_seen: DateTime::from_timestamp_micros(Utc::now().timestamp_micros()).unwrap(),
        },
    };
    let remaining = dispositions_for_window(&key, known, std::slice::from_ref(&actual)).unwrap();
    assert_eq!(
        store
            .ingest_provider_window_with_gaps(
                &checkpoint(pilot, known),
                Purpose::Scheduled,
                std::slice::from_ref(&key),
                known,
                &[actual],
                &remaining
            )
            .await
            .unwrap(),
        1
    );
    // Later absence does not replace the now genuine observation.
    assert_eq!(
        store
            .ingest_provider_window_with_gaps(
                &checkpoint(pilot, known),
                Purpose::Scheduled,
                std::slice::from_ref(&key),
                known,
                &[],
                &gaps
            )
            .await
            .unwrap(),
        0
    );
    let app = history::router(store.clone(), history::pilot_flow_catalog()).unwrap();
    let after = get(&app, series).await;
    assert_eq!(after["points"][0]["status"], "available");
    assert_eq!(after["points"][0]["value_milli"], -123456);
    assert!(after["points"][0]["documented_gap"].is_null());
    assert_eq!(after["points"][1]["status"], "documented_gap");
    drop(app);
    store.close().await;

    // Unprivileged/expired grants cannot disclose even documentary metadata.
    let denied = Store::open(&db).await.unwrap();
    let denied_app = history::router(denied.clone(), history::pilot_flow_catalog()).unwrap();
    let response = denied_app
        .clone()
        .oneshot(Request::builder().uri(series).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    drop(denied_app);
    denied.close().await;
}

#[tokio::test]
async fn exact_v1_database_migrates_in_place_without_losing_existing_rows() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let d = tempdir().unwrap();
    let path = d.path().join("old.sqlite");
    let options = SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true);
    let mut conn = SqliteConnection::connect_with(&options).await.unwrap();
    sqlx::raw_sql(include_str!("../migrations/0001_domain.sql"))
        .execute(&mut conn)
        .await
        .unwrap();
    sqlx::query("INSERT INTO zones(id) VALUES('OLD')")
        .execute(&mut conn)
        .await
        .unwrap();
    sqlx::query("PRAGMA user_version=1")
        .execute(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    let before = std::fs::read(&path).unwrap();
    let reader = Store::open_read_only_with_registry(&path, Registry::new(&GRANTS))
        .await
        .unwrap();
    let app = history::router(reader.clone(), history::pilot_flow_catalog()).unwrap();
    let view = get(&app,"/api/v1/persisted/series?series_id=energinet-dk2-se4&from=2026-10-25T00:00:00Z&to=2026-10-25T01:00:00Z").await;
    assert_eq!(view["points"].as_array().unwrap().len(), 12);
    assert!(
        view["points"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["status"] == "unavailable" && p["documented_gap"].is_null())
    );
    drop(app);
    reader.close().await;
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(!d.path().join("old.sqlite-wal").exists());
    Store::open(&path).await.unwrap().close().await;
    let mut conn = SqliteConnection::connect_with(&options).await.unwrap();
    let version: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(version, 2);
    let zone: String = sqlx::query_scalar("SELECT id FROM zones")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(zone, "OLD");
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM documented_gaps")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(count, 0);
    conn.close().await.unwrap();
}
