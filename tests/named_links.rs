//! Invented named-link data only. No production provider grants or requests.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use chrono::{DateTime, Utc};
use control_room::{
    domain::{
        BorderId, Id, Interval, Metric, NamedLink, Observation, Origin, Provenance, Quality,
        Quantity, SeriesKey, ZoneId,
    },
    history::{self, PublishedSeries},
    rights::{
        AudiencePolicy, Credit, Permissions, Registry, ReviewedGrant, RightsKey, series_scope,
    },
    store::{Checkpoint, ProviderPurpose, Store, StoreError},
};
use serde_json::Value;
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
use std::num::NonZeroU32;
use tower::ServiceExt;

const fn grant(series: &'static str, scope: &'static str) -> ReviewedGrant {
    ReviewedGrant {
        key: RightsKey {
            provider: "fixture-provider",
            series,
            scope,
        },
        audience: AudiencePolicy::Public,
        permissions: Permissions {
            ingest: true,
            retain: true,
            display: true,
            export: true,
            derive: false,
        },
        credit: Credit {
            attribution: "Invented fixture, never provider readings",
            terms: "test-only",
            source: "https://example.invalid/invented",
        },
        evidence: "test-only",
        reviewed_at: 1,
        review_expires_at: i64::MAX,
    }
}
// Deliberately SAME provider/upstream/border for a pair and separate links:
// only the typed target and measurement end distinguish them.
static GRANTS: [ReviewedGrant; 5] = [
    grant("fixture-resource", "physical-flow|AA|BB|1800s"),
    grant(
        "fixture-resource",
        "physical-named-link|link-one|AA|BB|BB|1800s",
    ),
    grant(
        "fixture-resource",
        "physical-named-link|link-two|AA|BB|BB|1800s",
    ),
    grant(
        "fixture-resource",
        "physical-named-link|link-one|AA|BB|AA|1800s",
    ),
    grant(
        "fixture-archive",
        "physical-named-link|link-one|AA|BB|BB|1800s",
    ),
];
fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn zone(s: &str) -> ZoneId {
    ZoneId::new(s).unwrap()
}
fn border() -> BorderId {
    BorderId::new(zone("BB"), zone("AA")).unwrap()
}
fn series(link: Option<(&str, &str)>, resource: &str) -> SeriesKey {
    SeriesKey {
        provider: id("fixture-provider"),
        upstream_series: id(resource),
        metric: link.map_or_else(
            || Metric::ActualPhysicalFlow(border()),
            |(name, end)| {
                Metric::ActualNamedLinkFlow(NamedLink::new(id(name), border(), zone(end)).unwrap())
            },
        ),
        resolution_seconds: NonZeroU32::new(1800).unwrap(),
    }
}
fn t(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}
fn interval() -> Interval {
    Interval::new(t("2025-01-03T00:00:00Z"), t("2025-01-03T00:30:00Z")).unwrap()
}
fn observation(series: SeriesKey, value: Option<i64>) -> Observation {
    Observation {
        series,
        interval: interval(),
        quantity: value.map(Quantity::PowerMilliMw),
        quality: if value.is_some() {
            Quality::Reported
        } else {
            Quality::Missing
        },
        provenance: Provenance {
            origin: Origin::Provider,
            adapter_version: id("invented"),
            rights_version: id("test-only"),
            source_revision: None,
            published_at: None,
            first_seen: t("2025-01-04T00:00:00Z"),
        },
    }
}
fn checkpoint() -> Checkpoint {
    Checkpoint {
        provider: id("fixture-provider"),
        stream: id("fixture-stream"),
        origin: Origin::Provider,
        through: interval().end(),
    }
}
async fn ingest(store: &Store, o: &Observation) -> Result<usize, StoreError> {
    store
        .ingest_provider_window(
            &checkpoint(),
            ProviderPurpose::Scheduled,
            std::slice::from_ref(&o.series),
            interval(),
            std::slice::from_ref(o),
        )
        .await
}
fn published(id_text: &str, key: SeriesKey, days: u32) -> PublishedSeries {
    PublishedSeries {
        id: id(id_text),
        key,
        expected_delay_seconds: days * 86400,
        last_known_periods: 48,
        named_link_presentation: None,
    }
}
async fn json(router: &Router, url: &str, status: StatusCode) -> Value {
    let res = router
        .clone()
        .oneshot(Request::builder().uri(url).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), status);
    assert_eq!(res.headers()["cache-control"], "no-store");
    serde_json::from_slice(&to_bytes(res.into_body(), 1_000_000).await.unwrap()).unwrap()
}

#[tokio::test]
async fn parallel_links_measurement_ends_products_and_pair_are_independent() {
    assert!(NamedLink::new(id("link"), border(), zone("CC")).is_err());
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("invented.sqlite");
    let store = Store::open_with_registry(&path, Registry::new(&GRANTS))
        .await
        .unwrap();
    let keys = [
        series(None, "fixture-resource"),
        series(Some(("link-one", "BB")), "fixture-resource"),
        series(Some(("link-two", "BB")), "fixture-resource"),
        series(Some(("link-one", "AA")), "fixture-resource"),
        series(Some(("link-one", "BB")), "fixture-archive"),
    ];
    let values = [Some(1000), Some(-2000), Some(0), None, Some(3000)];
    assert_eq!(series_scope(&keys[0]), "physical-flow|AA|BB|1800s");
    assert_eq!(
        series_scope(&keys[1]),
        "physical-named-link|link-one|AA|BB|BB|1800s"
    );
    for (key, value) in keys.iter().zip(values) {
        let row = observation(key.clone(), value);
        assert_eq!(ingest(&store, &row).await.unwrap(), 1);
        assert_eq!(ingest(&store, &row).await.unwrap(), 0);
        assert_eq!(
            store
                .provider_checkpoint(
                    &key.provider,
                    &checkpoint().stream,
                    ProviderPurpose::Scheduled,
                    std::slice::from_ref(key)
                )
                .await
                .unwrap(),
            Some(interval().end())
        );
    }
    let denied_key = series(Some(("link-three", "BB")), "fixture-resource");
    assert!(matches!(
        ingest(&store, &observation(denied_key.clone(), Some(777))).await,
        Err(StoreError::Unavailable)
    ));
    assert!(
        store
            .at(&denied_key, interval().start(), None)
            .await
            .unwrap()
            .is_none()
    );
    let catalog: Vec<_> = keys
        .iter()
        .enumerate()
        .map(|(i, k)| {
            published(
                &format!("fixture-{i}"),
                k.clone(),
                if i == 4 { 21 } else { 1 },
            )
        })
        .chain(std::iter::once(published("denied", denied_key, 1)))
        .collect();
    let app = history::router(store.clone(), catalog).unwrap();
    let cap = json(&app, "/api/v1/persisted/capabilities", StatusCode::OK).await;
    assert_eq!(cap["series"].as_array().unwrap().len(), 5);
    let snap = json(
        &app,
        "/api/v1/persisted/snapshot?at=2025-01-03T00:00:00Z",
        StatusCode::OK,
    )
    .await;
    for (i, (key, value)) in keys.iter().zip(values).enumerate() {
        let loaded = store
            .at(key, interval().start(), None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(loaded.observation.quantity.map(Quantity::scaled), value);
        let row = &snap["readings"][i];
        assert_eq!(row["reading"]["value_milli"], serde_json::json!(value));
        if i == 0 {
            assert!(row["series"].get("geometry").is_none());
        } else {
            let Metric::ActualNamedLinkFlow(link) = &key.metric else {
                panic!()
            };
            assert_eq!(
                row["series"]["geometry"],
                serde_json::json!({"kind":"named_link","link_id":link.id().as_str(),"a":"AA","b":"BB","measurement_end":link.measurement_end().as_str()})
            );
        }
        let page=json(&app,&format!("/api/v1/persisted/series?series_id=fixture-{i}&from=2025-01-03T00:00:00Z&to=2025-01-03T00:30:00Z"),StatusCode::OK).await;
        assert_eq!(page["points"][0]["value_milli"], serde_json::json!(value));
    }
    assert_eq!(
        snap["readings"][4]["series"]["expected_delay_seconds"],
        21 * 86400
    );
    json(&app,"/api/v1/persisted/series?series_id=denied&from=2025-01-03T00:00:00Z&to=2025-01-03T00:30:00Z",StatusCode::NOT_FOUND).await;
    assert!(
        history::router(
            store.clone(),
            vec![published("too-late", keys[4].clone(), 32)]
        )
        .is_err()
    );
    assert!(
        history::router(
            store.clone(),
            vec![published("old-bound", keys[0].clone(), 21)]
        )
        .is_err()
    );
    drop(app);
    store.close().await;
    let reader = Store::open_read_only_with_registry(&path, Registry::new(&GRANTS))
        .await
        .unwrap();
    let named_key = &keys[1];
    assert!(
        reader
            .authorize_fetch(&named_key.provider, std::slice::from_ref(named_key))
            .is_ok()
    );
    assert!(matches!(
        reader.authorize_import(&named_key.provider, std::slice::from_ref(named_key)),
        Err(StoreError::ReadOnly)
    ));
    assert_eq!(
        reader
            .provider_checkpoint(
                &named_key.provider,
                &checkpoint().stream,
                ProviderPurpose::Scheduled,
                std::slice::from_ref(named_key)
            )
            .await
            .unwrap(),
        Some(interval().end())
    );
    reader.close().await;
}

#[tokio::test]
async fn corrupt_link_metadata_denies_reads_and_cannot_be_repaired_by_ingest() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("invented.sqlite");
    let store = Store::open_with_registry(&path, Registry::new(&GRANTS))
        .await
        .unwrap();
    let key = series(Some(("link-one", "BB")), "fixture-resource");
    let row = observation(key.clone(), Some(1000));
    ingest(&store, &row).await.unwrap();
    // Constraints reject a half-defined identity or a non-endpoint meter.
    let mut db = SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(&path)
            .foreign_keys(true),
    )
    .await
    .unwrap();
    assert!(
        sqlx::query("UPDATE series SET measurement_end=NULL")
            .execute(&mut db)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("UPDATE series SET measurement_end='CC'")
            .execute(&mut db)
            .await
            .is_err()
    );
    // A plausible but wrong link name still passes SQL shape constraints. The
    // exact typed identity check must catch it on every read/write/cursor.
    sqlx::query("UPDATE series SET named_link='link-two'")
        .execute(&mut db)
        .await
        .unwrap();
    db.close().await.unwrap();
    assert!(
        store
            .at(&key, interval().start(), None)
            .await
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        ingest(&store, &row).await,
        Err(StoreError::Corrupt)
    ));
    assert!(matches!(
        store
            .provider_checkpoint(
                &key.provider,
                &checkpoint().stream,
                ProviderPurpose::Scheduled,
                std::slice::from_ref(&key)
            )
            .await,
        Err(StoreError::Corrupt)
    ));
    let app = history::router(store.clone(), vec![published("fixture", key, 1)]).unwrap();
    let cap = json(&app, "/api/v1/persisted/capabilities", StatusCode::OK).await;
    assert!(cap["series"][0]["earliest_start"].is_null());
    let page=json(&app,"/api/v1/persisted/series?series_id=fixture&from=2025-01-03T00:00:00Z&to=2025-01-03T00:30:00Z",StatusCode::OK).await;
    assert!(page["points"][0]["value_milli"].is_null());
    drop(app);
    store.close().await;
}

#[tokio::test]
async fn v1_and_v2_readonly_legacy_rows_and_cursors_survive_additive_v3_upgrade() {
    for version in [1, 2] {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("legacy.sqlite");
        let opts = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .foreign_keys(true);
        let mut db = SqliteConnection::connect_with(&opts).await.unwrap();
        sqlx::raw_sql(include_str!("../migrations/0001_domain.sql"))
            .execute(&mut db)
            .await
            .unwrap();
        if version == 2 {
            sqlx::raw_sql(include_str!("../migrations/0002_documented_gaps.sql"))
                .execute(&mut db)
                .await
                .unwrap();
        }
        // Exact ID/stream as persisted by older versions: not regenerated or rewritten on migration.
        let old = "fixture-provider|fixture-resource|actual_physical_flow||AA|BB|||1800";
        let old_stream = format!("scheduled!fixture-stream!{old}");
        sqlx::query("INSERT INTO zones VALUES('AA'),('BB')")
            .execute(&mut db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO sources VALUES('fixture-provider','provider')")
            .execute(&mut db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO borders VALUES('AA','BB')")
            .execute(&mut db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO series VALUES(?, 'fixture-provider','fixture-resource','actual_physical_flow',NULL,'AA','BB',NULL,NULL,1800)").bind(old).execute(&mut db).await.unwrap();
        sqlx::query("INSERT INTO observations(series_id,start_s,end_s,value_milli,quality,seen_us,adapter_version,rights_version) VALUES(?,?,?,?, 'reported',?, 'invented','test-only')")
            .bind(old).bind(interval().start().timestamp()).bind(interval().end().timestamp()).bind(1234_i64).bind(t("2025-01-04T00:00:00Z").timestamp_micros()).execute(&mut db).await.unwrap();
        sqlx::query("INSERT INTO ingest_state VALUES('fixture-provider',?,?)")
            .bind(&old_stream)
            .bind(interval().end().timestamp())
            .execute(&mut db)
            .await
            .unwrap();
        sqlx::query(&format!("PRAGMA user_version={version}"))
            .execute(&mut db)
            .await
            .unwrap();
        db.close().await.unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let named = series(Some(("link-one", "BB")), "fixture-resource");
        let legacy = series(None, "fixture-resource");
        let reader = Store::open_read_only_with_registry(&path, Registry::new(&GRANTS))
            .await
            .unwrap();
        assert_eq!(
            reader
                .at(&legacy, interval().start(), None)
                .await
                .unwrap()
                .unwrap()
                .observation
                .quantity,
            Some(Quantity::PowerMilliMw(1234))
        );
        assert!(
            reader
                .at(&named, interval().start(), None)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            reader
                .provider_checkpoint(
                    &legacy.provider,
                    &checkpoint().stream,
                    ProviderPurpose::Scheduled,
                    std::slice::from_ref(&legacy)
                )
                .await
                .unwrap(),
            Some(interval().end())
        );
        let app = history::router(
            reader.clone(),
            vec![
                published("legacy", legacy.clone(), 1),
                published("new", named.clone(), 21),
            ],
        )
        .unwrap();
        assert_eq!(
            json(&app, "/api/v1/persisted/capabilities", StatusCode::OK).await["series"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        drop(app);
        reader.close().await;
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let writer = Store::open_with_registry(&path, Registry::new(&GRANTS))
            .await
            .unwrap();
        assert_eq!(
            writer
                .at(&legacy, interval().start(), None)
                .await
                .unwrap()
                .unwrap()
                .observation
                .quantity,
            Some(Quantity::PowerMilliMw(1234))
        );
        assert_eq!(
            writer
                .provider_checkpoint(
                    &legacy.provider,
                    &checkpoint().stream,
                    ProviderPurpose::Scheduled,
                    std::slice::from_ref(&legacy)
                )
                .await
                .unwrap(),
            Some(interval().end())
        );
        assert_eq!(
            ingest(&writer, &observation(named, Some(2000)))
                .await
                .unwrap(),
            1
        );
        writer.close().await;
        let mut db = SqliteConnection::connect_with(&opts).await.unwrap();
        let actual: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&mut db)
            .await
            .unwrap();
        assert_eq!(actual, 3);
        let legacy_identity: (String, Option<String>, Option<String>) =
            sqlx::query_as("SELECT id,named_link,measurement_end FROM series WHERE id=?")
                .bind(old)
                .fetch_one(&mut db)
                .await
                .unwrap();
        assert_eq!(legacy_identity, (old.to_owned(), None, None));
        let old_cursor: String =
            sqlx::query_scalar("SELECT stream FROM ingest_state WHERE stream=?")
                .bind(&old_stream)
                .fetch_one(&mut db)
                .await
                .unwrap();
        assert_eq!(old_cursor, old_stream);
        db.close().await.unwrap();
    }
}

#[tokio::test]
async fn named_link_product_label_is_identical_on_all_rights_checked_routes() {
    use history::{NamedLinkPresentation, ProductKind};
    let dir = tempfile::tempdir().unwrap();
    let store =
        Store::open_with_registry(dir.path().join("invented.sqlite"), Registry::new(&GRANTS))
            .await
            .unwrap();
    let key_rolling = series(Some(("link-one", "BB")), "fixture-resource");
    let key_archive = series(Some(("link-one", "BB")), "fixture-archive");
    let key_pair = series(None, "fixture-resource");
    let key_denied = series(Some(("link-three", "BB")), "fixture-resource");
    let fixture = |name, key: SeriesKey, archive| PublishedSeries {
        named_link_presentation: Some(NamedLinkPresentation {
            label: "Invented Link",
            product_id: id(if archive {
                "fixture-archive"
            } else {
                "fixture-rolling"
            }),
            product_label: if archive {
                "Invented Archive"
            } else {
                "Invented Rolling"
            },
            product_kind: if archive {
                ProductKind::Archive
            } else {
                ProductKind::Rolling
            },
        }),
        ..published(name, key, if archive { 21 } else { 1 })
    };
    for (key, value) in [
        (&key_rolling, Some(1234)),
        (&key_archive, Some(-5678)),
        (&key_pair, Some(0)),
    ] {
        ingest(&store, &observation(key.clone(), value))
            .await
            .unwrap();
    }
    assert!(
        history::router(
            store.clone(),
            vec![fixture("bad-pair", key_pair.clone(), false)]
        )
        .is_err()
    );
    let catalog = vec![
        fixture("rolling", key_rolling, false),
        fixture("archive", key_archive, true),
        published("pair", key_pair, 1),
        fixture("denied", key_denied, false),
    ];
    let app = history::router(store.clone(), catalog).unwrap();
    let cap = json(&app, "/api/v1/persisted/capabilities", StatusCode::OK).await;
    let snap = json(
        &app,
        "/api/v1/persisted/snapshot?at=2025-01-03T00:00:00Z",
        StatusCode::OK,
    )
    .await;
    assert_eq!(cap["series"].as_array().unwrap().len(), 3);
    assert_eq!(snap["readings"].as_array().unwrap().len(), 3);
    for (i, (name, value)) in [("archive", -5678), ("pair", 0), ("rolling", 1234)]
        .into_iter()
        .enumerate()
    {
        let d = &cap["series"][i]["series"];
        assert_eq!(d["id"], name);
        assert_eq!(d, &snap["readings"][i]["series"]);
        let page=json(&app,&format!("/api/v1/persisted/series?series_id={name}&from=2025-01-03T00:00:00Z&to=2025-01-03T00:30:00Z"),StatusCode::OK).await;
        assert_eq!(d, &page["series"]);
        assert_eq!(page["points"][0]["value_milli"], value);
        if name == "pair" {
            assert!(d.get("product").is_none());
            assert!(d.get("geometry").is_none());
        } else {
            assert_eq!(d["geometry"]["label"], "Invented Link");
            assert_eq!(d["geometry"]["measurement_end"], "BB");
            assert_eq!(d["product"]["kind"], name);
            assert_eq!(d["product"]["id"], format!("fixture-{name}"));
        }
    }
    json(&app,"/api/v1/persisted/series?series_id=denied&from=2025-01-03T00:00:00Z&to=2025-01-03T00:30:00Z",StatusCode::NOT_FOUND).await;
    drop(app);
    store.close().await;
}
