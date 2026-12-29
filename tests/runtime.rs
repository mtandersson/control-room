use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use control_room::{
    runtime::{Application, ReadMode},
    store::Store,
};
use serde_json::Value;
use std::ffi::OsString;
use tempfile::tempdir;
use tower::ServiceExt;

#[test]
fn read_configuration_debug_does_not_expose_local_path() {
    let private = "/example/private-config-sentinel/secret-file.sqlite";
    let mode = ReadMode::from_values(Some("1".into()), Some(private.into())).unwrap();
    assert!(
        matches!(&mode,ReadMode::PublicFlowHistory {database} if database == std::path::Path::new(private))
    );
    for rendered in [
        format!("{mode:?}"),
        format!("{mode:#?}"),
        format!("{:?}", Some(&mode)),
    ] {
        assert!(rendered.contains("PublicFlowHistory"));
        assert!(!rendered.contains("private-config-sentinel"));
        assert!(!rendered.contains("secret-file.sqlite"));
        assert!(!rendered.contains(private));
    }
    assert_eq!(format!("{:?}", ReadMode::Demo), "Demo");
    let bad = ReadMode::from_values(
        Some("1".into()),
        Some("private-config-sentinel/relative".into()),
    )
    .unwrap_err();
    assert!(!format!("{bad:?} {bad}").contains("private-config-sentinel"));
}

#[test]
fn explicit_paired_configuration_never_silently_exposes() {
    assert_eq!(ReadMode::from_values(None, None).unwrap(), ReadMode::Demo);
    let absolute = "/tmp/example.sqlite";
    assert!(matches!(
        ReadMode::from_values(Some("1".into()), Some(absolute.into())),
        Ok(ReadMode::PublicFlowHistory { .. })
    ));
    for (flag, path) in [
        (Some("1"), None),
        (None, Some(absolute)),
        (Some("0"), Some(absolute)),
        (Some("true"), Some(absolute)),
        (Some("1"), Some("relative.sqlite")),
        (Some("1"), Some("")),
        (Some(""), None),
    ] {
        assert!(ReadMode::from_values(flag.map(OsString::from), path.map(OsString::from)).is_err());
    }
}

async fn get(application: &Application, path: &str) -> axum::response::Response {
    application
        .router
        .clone()
        .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
        .await
        .unwrap()
}
#[tokio::test]
async fn demo_does_not_mount_persisted_routes_and_opt_in_preserves_demo() {
    let demo = Application::build(&ReadMode::Demo).await.unwrap();
    assert_eq!(
        get(&demo, "/api/v1/persisted/snapshot").await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&demo, "/api/v1/snapshot").await.status(),
        StatusCode::OK
    );
    demo.close().await;
    let dir = tempdir().unwrap();
    let database = dir.path().join("store.sqlite");
    Store::open(&database).await.unwrap().close().await;
    let opt = Application::build(&ReadMode::PublicFlowHistory { database })
        .await
        .unwrap();
    // Rights may have expired by the date these tests run. Either way, an
    // empty DB has no invented real values and the demo remains independent.
    let response = get(&opt, "/api/v1/persisted/snapshot").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["mode"], "persisted");
    for row in body["readings"].as_array().unwrap() {
        assert!(row["reading"]["value_milli"].is_null());
        assert!(row["last_known"].is_null());
        assert!(
            row["series"]["scope"]
                .as_str()
                .unwrap()
                .starts_with("physical-flow|")
        );
    }
    let raw = get(&opt, "/api/v1/snapshot").await;
    let body: Value =
        serde_json::from_slice(&to_bytes(raw.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(body["mode"], "demo");
    opt.close().await;
}

#[tokio::test]
async fn invalid_or_missing_database_is_generic_and_never_created() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("misspelled.sqlite");
    let result = Application::build(&ReadMode::PublicFlowHistory {
        database: path.clone(),
    })
    .await;
    assert_eq!(
        result.err().unwrap().to_string(),
        "configured persisted database is unavailable"
    );
    assert!(!path.exists());
    std::fs::write(&path, b"not sqlite").unwrap();
    let result = Application::build(&ReadMode::PublicFlowHistory {
        database: path.clone(),
    })
    .await;
    assert_eq!(
        result.err().unwrap().to_string(),
        "configured persisted database is unavailable"
    );
    assert_eq!(std::fs::read(path).unwrap(), b"not sqlite");
}

#[tokio::test]
async fn shared_store_constructor_preserves_default_denial() {
    let dir = tempdir().unwrap();
    // An explicitly composed router cannot turn an ingest-only or empty
    // registry into a public display grant.
    let store = Store::open(dir.path().join("store.sqlite")).await.unwrap();
    let app = Application::from_public_flow_store(store).unwrap();
    let response = get(&app, "/api/v1/persisted/capabilities").await;
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let value: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(value["series"].as_array().unwrap().is_empty());
    app.close().await;
}

#[tokio::test]
async fn read_only_mode_rejects_uninitialized_unrelated_and_mislabeled_databases_without_mutation()
{
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let d = tempdir().unwrap();
    let empty = d.path().join("empty.sqlite");
    std::fs::write(&empty, b"").unwrap();
    assert!(
        Application::build(&ReadMode::PublicFlowHistory {
            database: empty.clone()
        })
        .await
        .is_err()
    );
    assert_eq!(std::fs::read(&empty).unwrap(), b"");
    for version in [0, 1, 2, 3] {
        let path = d.path().join(format!("unrelated-{version}.sqlite"));
        let mut c = SqliteConnection::connect_with(
            &SqliteConnectOptions::new()
                .filename(&path)
                .create_if_missing(true),
        )
        .await
        .unwrap();
        sqlx::query("CREATE TABLE unrelated(secret TEXT)")
            .execute(&mut c)
            .await
            .unwrap();
        sqlx::query("INSERT INTO unrelated VALUES('invented data')")
            .execute(&mut c)
            .await
            .unwrap();
        sqlx::query(&format!("PRAGMA user_version={version}"))
            .execute(&mut c)
            .await
            .unwrap();
        c.close().await.unwrap();
        let before = std::fs::read(&path).unwrap();
        let r = Application::build(&ReadMode::PublicFlowHistory {
            database: path.clone(),
        })
        .await;
        assert_eq!(
            r.err().unwrap().to_string(),
            "configured persisted database is unavailable"
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[tokio::test]
async fn dedicated_reader_cannot_write_or_change_initialized_file() {
    use control_room::{
        domain::{Id, Origin},
        rights::Registry,
        store::{Checkpoint, StoreError},
    };
    let d = tempdir().unwrap();
    let path = d.path().join("valid.sqlite");
    Store::open(&path).await.unwrap().close().await;
    let before = std::fs::read(&path).unwrap();
    let reader = Store::open_read_only_with_registry(&path, Registry::default())
        .await
        .unwrap();
    let checkpoint = Checkpoint {
        provider: Id::new("synthetic:fixture").unwrap(),
        origin: Origin::Synthetic,
        stream: Id::new("poll").unwrap(),
        through: chrono::DateTime::from_timestamp(0, 0).unwrap(),
    };
    assert!(matches!(
        reader.ingest(&checkpoint, &[]).await,
        Err(StoreError::ReadOnly)
    ));
    reader.close().await;
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[tokio::test]
async fn read_only_mode_reuses_exact_schema_signature_and_rejects_extra_schema() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let d = tempdir().unwrap();
    let path = d.path().join("altered.sqlite");
    Store::open(&path).await.unwrap().close().await;
    let mut c = SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&path))
        .await
        .unwrap();
    sqlx::query("CREATE TABLE unrelated(secret TEXT)")
        .execute(&mut c)
        .await
        .unwrap();
    c.close().await.unwrap();
    let before = std::fs::read(&path).unwrap();
    let result = Application::build(&ReadMode::PublicFlowHistory {
        database: path.clone(),
    })
    .await;
    assert_eq!(
        result.err().unwrap().to_string(),
        "configured persisted database is unavailable"
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[tokio::test]
async fn optional_basemap_and_explicit_history_cohabit_without_activating_default_history() {
    use control_room::basemap::Basemap;
    let d = tempdir().unwrap();
    let archive = d.path().join("context.pmtiles");
    let fixture = include_bytes!("fixtures/synthetic-context.pmtiles");
    std::fs::write(&archive, fixture).unwrap();
    let database = d.path().join("app.sqlite");
    Store::open(&database).await.unwrap().close().await;
    for (mode, history_status) in [
        (ReadMode::Demo, StatusCode::NOT_FOUND),
        (
            ReadMode::PublicFlowHistory {
                database: database.clone(),
            },
            StatusCode::OK,
        ),
    ] {
        let app = Application::build_with_basemap(&mode, Basemap::open(&archive).unwrap())
            .await
            .unwrap();
        let r = get(&app, "/api/v1/basemap").await;
        assert_eq!(r.status(), StatusCode::OK);
        let bytes = to_bytes(r.into_body(), 1024).await.unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&bytes).unwrap()["available"],
            true
        );
        let r = app
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/assets/basemap.pmtiles")
                    .header("range", "bytes=0-6")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(to_bytes(r.into_body(), 1024).await.unwrap(), &fixture[..7]);
        assert_eq!(
            get(&app, "/api/v1/persisted/capabilities").await.status(),
            history_status
        );
        assert_eq!(get(&app, "/api/v1/snapshot").await.status(), StatusCode::OK);
        app.close().await;
    }
}
