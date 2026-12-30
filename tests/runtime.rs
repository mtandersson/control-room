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
    for version in [0, 1, 2, 3, 4] {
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

#[tokio::test]
async fn shared_writer_and_http_readers_observe_atomic_commit_without_second_store() {
    use chrono::{DateTime, Utc};
    use control_room::{
        domain::{Id, Interval, Observation, Origin, Provenance, Quality, Quantity},
        ingest::{
            Clock, FetchWindow, JobError, JobExecutor, Schedule, StopReason, WindowPlanner, run_job,
        },
        rights::{AudiencePolicy, Credit, Permissions, Registry, ReviewedGrant, RightsKey},
        sources::pilot::{Pilot, Purpose},
        store::Checkpoint,
    };
    use std::{num::NonZeroU32, sync::Arc, time::Duration};
    use tokio::sync::{Notify, Semaphore, watch};

    struct FakeClock(DateTime<Utc>);
    impl Clock for FakeClock {
        fn now(&self) -> DateTime<Utc> {
            self.0
        }
    }
    struct FakeProvider {
        store: Store,
        pilot: Pilot,
        observation: Observation,
        committed: Arc<Notify>,
    }
    impl JobExecutor for FakeProvider {
        fn horizon(&self, now: DateTime<Utc>) -> DateTime<Utc> {
            now
        }
        async fn checkpoint(
            &self,
            provider: &Id,
            stream: &Id,
        ) -> Result<Option<DateTime<Utc>>, JobError> {
            assert_eq!(provider, &self.pilot.key().provider);
            assert_eq!(stream, &self.pilot.stream(Purpose::Scheduled));
            self.pilot
                .checkpoint(&self.store, Purpose::Scheduled)
                .await
                .map_err(|_| JobError::Permanent)
        }
        async fn fetch_and_commit(&self, window: FetchWindow) -> Result<(), JobError> {
            assert_eq!(window.interval(), self.observation.interval);
            self.store
                .ingest_provider_window(
                    &Checkpoint {
                        provider: window.provider().clone(),
                        stream: window.stream().clone(),
                        origin: Origin::Provider,
                        through: window.interval().end(),
                    },
                    Purpose::Scheduled,
                    std::slice::from_ref(&self.observation.series),
                    window.interval(),
                    std::slice::from_ref(&self.observation),
                )
                .await
                .map_err(|_| JobError::Permanent)?;
            self.committed.notify_one();
            Ok(())
        }
    }
    // Invented value and test-only grant, never fetched from a provider.
    static GRANTS: [ReviewedGrant; 1] = [ReviewedGrant {
        key: RightsKey {
            provider: "svk",
            series: "net-cross-border-physical-flows",
            scope: "physical-flow|SE3|SE4|900s",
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
            attribution: "Invented test measurement",
            source: "https://example.invalid/test",
            terms: "test only",
        },
        evidence: "synthetic fixture only",
        reviewed_at: 1,
        review_expires_at: i64::MAX,
    }];
    let dir = tempdir().unwrap();
    let writer = Store::open_with_registry(dir.path().join("store.sqlite"), Registry::new(&GRANTS))
        .await
        .unwrap();
    let app = Application::from_public_flow_store(writer.clone()).unwrap();
    let route = "/api/v1/persisted/snapshot?at=1970-01-01T00:16:00Z&as_of=1970-01-01T00:40:00Z";
    let before = get(&app, route).await;
    let before: Value =
        serde_json::from_slice(&to_bytes(before.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(before["mode"], "persisted");
    assert!(before["readings"][0]["reading"]["value_milli"].is_null());
    let pilot = Pilot::SvkSe3Se4;
    let key = pilot.key();
    let t = |s| DateTime::from_timestamp(s, 0).unwrap();
    let row = Observation {
        series: key.clone(),
        interval: Interval::new(t(900), t(1800)).unwrap(),
        quantity: Some(Quantity::PowerMilliMw(-987654)),
        quality: Quality::Reported,
        provenance: Provenance {
            origin: Origin::Provider,
            adapter_version: Id::new("test").unwrap(),
            rights_version: Id::new("test-only").unwrap(),
            source_revision: None,
            published_at: None,
            first_seen: t(1801),
        },
    };
    let stream = pilot.stream(Purpose::Scheduled);
    let committed = Arc::new(Notify::new());
    let provider = FakeProvider {
        store: writer.clone(),
        pilot,
        observation: row,
        committed: committed.clone(),
    };
    let planner = WindowPlanner::new(
        key.provider,
        stream,
        t(900),
        NonZeroU32::new(900).unwrap(),
        0,
        NonZeroU32::new(1).unwrap(),
    )
    .unwrap();
    let schedule = Schedule::new(
        Duration::from_secs(60),
        Duration::from_secs(5),
        Duration::from_secs(1),
        Duration::from_secs(2),
    )
    .unwrap();
    let (stop, receiver) = watch::channel(false);
    let task = tokio::spawn(async move {
        run_job(
            &provider,
            &FakeClock(t(1800)),
            &planner,
            schedule,
            Arc::new(Semaphore::new(2)),
            receiver,
            1,
        )
        .await
    });
    tokio::time::timeout(Duration::from_secs(5), committed.notified())
        .await
        .unwrap();
    assert_eq!(
        pilot.checkpoint(&writer, Purpose::Scheduled).await.unwrap(),
        Some(t(1800))
    );
    let after = get(&app, route).await;
    assert_eq!(after.status(), StatusCode::OK);
    assert_eq!(after.headers()["cache-control"], "no-store");
    let after: Value =
        serde_json::from_slice(&to_bytes(after.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(after["readings"][0]["reading"]["value_milli"], -987654);
    let demo = get(&app, "/api/v1/snapshot").await;
    let demo: Value =
        serde_json::from_slice(&to_bytes(demo.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(demo["mode"], "demo");
    assert!(!demo.to_string().contains("987654"));
    stop.send(true).unwrap();
    assert_eq!(task.await.unwrap(), StopReason::Shutdown);
    app.close().await;
}

#[test]
fn named_link_read_modes_require_each_explicit_flag_and_absolute_path() {
    let path = "/example/private-sentinel/store.sqlite";
    for (a, b, expected) in [
        (None, None, "Demo"),
        (Some("1"), None, "PublicFlowHistory"),
        (None, Some("1"), "NesoNamedLinkHistory"),
        (Some("1"), Some("1"), "CombinedFlowHistory"),
    ] {
        let p = (a.is_some() || b.is_some()).then_some(path);
        let mode = ReadMode::from_flags(
            a.map(OsString::from),
            b.map(OsString::from),
            p.map(OsString::from),
        )
        .unwrap();
        assert!(format!("{mode:?}").starts_with(expected));
        assert!(!format!("{mode:?}").contains("private-sentinel"));
    }
    for (a, b, p) in [
        (None, Some("1"), None),
        (Some("1"), Some("1"), None),
        (None, None, Some(path)),
        (Some("1"), Some("0"), Some(path)),
        (Some("0"), Some("1"), Some(path)),
        (None, Some("true"), Some(path)),
        (None, Some("1"), Some("relative")),
        (Some("1"), Some(""), Some(path)),
    ] {
        assert!(
            ReadMode::from_flags(
                a.map(OsString::from),
                b.map(OsString::from),
                p.map(OsString::from)
            )
            .is_err()
        );
    }
}

#[tokio::test]
async fn explicit_read_catalogs_remain_separate_or_union_only_with_both_flags() {
    use control_room::{
        history,
        rights::{
            Operation, Registry, RightsKey, Viewer, neso_named_link_read_registry,
            physical_flow_public_registry, series_scope,
        },
        sources::{neso::Dataset, neso_pilot::NesoPilot},
    };
    fn current(registry: Registry<'_>, s: &history::PublishedSeries) -> bool {
        registry
            .authorize(
                RightsKey {
                    provider: s.key.provider.as_str(),
                    series: s.key.upstream_series.as_str(),
                    scope: &series_scope(&s.key),
                },
                &Viewer::anonymous(),
                Operation::ReadApi,
                |_| (),
            )
            .is_ok()
    }
    let neso = history::neso_named_link_catalog();
    assert_eq!(neso.len(), 8);
    for (s, pilot) in neso.iter().zip(NesoPilot::ALL) {
        assert_eq!(s.key, pilot.key());
        assert_eq!(s.id.as_str(), pilot.catalog_id());
        assert_eq!(s.key.resolution_seconds.get(), 1800);
        let p = s.named_link_presentation.as_ref().unwrap();
        assert_eq!(
            p.product_id.as_str(),
            if pilot.dataset == Dataset::Archive2026 {
                "neso-archive2026"
            } else {
                "neso-daily"
            }
        );
        assert_eq!(
            s.expected_delay_seconds,
            if pilot.dataset == Dataset::Archive2026 {
                21 * 86400
            } else {
                86400
            }
        );
        assert!(!current(physical_flow_public_registry(), s));
    }
    let nordic = history::pilot_flow_catalog();
    for s in &nordic {
        assert!(!current(neso_named_link_read_registry(), s));
        assert!(s.named_link_presentation.is_none());
    }
    let dir = tempdir().unwrap();
    let path = dir.path().join("empty-existing.sqlite");
    for mode in [
        ReadMode::NesoNamedLinkHistory {
            database: path.clone(),
        },
        ReadMode::CombinedFlowHistory {
            database: path.clone(),
        },
    ] {
        assert!(Application::build(&mode).await.is_err());
        assert!(!path.exists());
    }
    Store::open(&path).await.unwrap().close().await;
    let before = std::fs::read(&path).unwrap();
    for (mode, allow_nordic, allow_neso) in [
        (
            ReadMode::PublicFlowHistory {
                database: path.clone(),
            },
            true,
            false,
        ),
        (
            ReadMode::NesoNamedLinkHistory {
                database: path.clone(),
            },
            false,
            true,
        ),
        (
            ReadMode::CombinedFlowHistory {
                database: path.clone(),
            },
            true,
            true,
        ),
    ] {
        // Current grants are deliberately time-limited, so the exact test works
        // both during their reviewed period and later once they expire.
        let expected: std::collections::BTreeSet<_> = nordic
            .iter()
            .filter(|s| allow_nordic && current(physical_flow_public_registry(), s))
            .chain(
                neso.iter()
                    .filter(|s| allow_neso && current(neso_named_link_read_registry(), s)),
            )
            .map(|s| s.id.as_str())
            .collect();
        let app = Application::build(&mode).await.unwrap();
        let raw = get(&app, "/api/v1/persisted/capabilities").await;
        assert_eq!(raw.status(), StatusCode::OK);
        assert_eq!(raw.headers()["cache-control"], "no-store");
        let body: Value =
            serde_json::from_slice(&to_bytes(raw.into_body(), 1024 * 1024).await.unwrap()).unwrap();
        let rows = body["series"].as_array().unwrap();
        let ids: std::collections::BTreeSet<_> = rows
            .iter()
            .map(|r| r["series"]["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, expected);
        for row in rows {
            assert!(row["earliest_start"].is_null());
            assert!(row["latest_end"].is_null());
            let d = &row["series"];
            if d["provider"] == "neso" {
                assert_eq!(d["geometry"]["kind"], "named_link");
                assert_eq!(d["geometry"]["measurement_end"], "GB");
                assert!(d["geometry"]["label"].is_string());
                assert!(d["product"]["label"].is_string());
                assert!(
                    d["attribution"]["name"]
                        .as_str()
                        .unwrap()
                        .contains("Supported by National Energy SO Open Data")
                );
            } else {
                assert!(d.get("geometry").is_none());
                assert!(d.get("product").is_none());
            }
        }
        for s in nordic
            .iter()
            .chain(neso.iter())
            .filter(|s| !expected.contains(s.id.as_str()))
        {
            let url = format!(
                "/api/v1/persisted/series?series_id={}&from=2026-12-01T00:00:00Z&to=2026-12-01T00:30:00Z",
                s.id.as_str()
            );
            assert_eq!(get(&app, &url).await.status(), StatusCode::NOT_FOUND);
        }
        let raw = get(&app, "/api/v1/snapshot").await;
        let body: Value =
            serde_json::from_slice(&to_bytes(raw.into_body(), 1024 * 1024).await.unwrap()).unwrap();
        assert_eq!(body["mode"], "demo");
        app.close().await;
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[tokio::test]
async fn collection_modes_share_only_selected_currently_authorized_history() {
    use control_room::{
        basemap::Basemap,
        history,
        rights::{Operation, RightsKey, Viewer, series_scope},
        runtime::CollectionMode,
        sources::{neso::Dataset, neso_pilot::NesoPilot, pilot::Pilot},
    };
    use std::collections::BTreeSet;

    let d = tempdir().unwrap();
    let all = history::pilot_flow_catalog()
        .into_iter()
        .chain(history::neso_named_link_catalog())
        .collect::<Vec<_>>();
    for mode in [
        CollectionMode::Nordic,
        CollectionMode::Neso,
        CollectionMode::All,
    ] {
        let reg = mode.registry().unwrap();
        let rights = |key: &control_room::domain::SeriesKey, operation| {
            let scope = series_scope(key);
            reg.authorize(
                RightsKey {
                    provider: key.provider.as_str(),
                    series: key.upstream_series.as_str(),
                    scope: &scope,
                },
                &Viewer::anonymous(),
                operation,
                |_| (),
            )
            .is_ok()
        };
        let expected = all
            .iter()
            .filter(|s| rights(&s.key, Operation::ReadApi))
            .map(|s| s.id.as_str())
            .collect::<BTreeSet<_>>();
        for pilot in Pilot::ALL {
            let key = pilot.key();
            assert_eq!(
                rights(&key, Operation::Ingest),
                rights(&key, Operation::ReadApi)
            );
            if !mode.nordic() {
                assert!(!rights(&key, Operation::Ingest));
            }
        }
        for pilot in NesoPilot::ALL {
            let key = pilot.key();
            if pilot.dataset == Dataset::Archive2026 || !mode.neso() {
                assert!(!rights(&key, Operation::Ingest));
            } else {
                assert_eq!(
                    rights(&key, Operation::Ingest),
                    rights(&key, Operation::ReadApi)
                );
            }
        }
        assert!(
            all.iter()
                .all(|s| !rights(&s.key, Operation::DerivativeApi))
        );
        let path = d.path().join(format!("{mode:?}.sqlite"));
        let store = Store::open_with_registry(&path, reg).await.unwrap();
        let app = Application::from_collection_store_with_basemap(
            store.clone(),
            mode,
            Basemap::unavailable(),
        )
        .unwrap();
        let response = get(&app, "/api/v1/persisted/capabilities").await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["cache-control"], "no-store");
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        let rows = body["series"].as_array().unwrap();
        let ids = rows
            .iter()
            .map(|r| r["series"]["id"].as_str().unwrap())
            .collect::<BTreeSet<_>>();
        assert_eq!(ids, expected);
        for row in rows {
            assert!(row["earliest_start"].is_null());
            assert!(row["latest_end"].is_null());
        }
        for s in all.iter().filter(|s| !expected.contains(s.id.as_str())) {
            let url = format!(
                "/api/v1/persisted/series?series_id={}&from=2026-12-01T00:00:00Z&to=2026-12-01T00:30:00Z",
                s.id.as_str()
            );
            assert_eq!(get(&app, &url).await.status(), StatusCode::NOT_FOUND);
        }
        let response = get(&app, "/api/v1/snapshot").await;
        let demo: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(demo["mode"], "demo");
        drop(store);
        app.close().await;
    }
}
