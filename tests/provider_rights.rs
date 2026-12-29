use chrono::{DateTime, Utc};
use control_room::{
    domain::*,
    rights::{
        AudiencePolicy, Credit, Permissions, Registry, ReviewedGrant, RightsKey, series_scope,
    },
    store::{Checkpoint, ProviderPurpose, Store, StoreError},
};
use tempfile::tempdir;

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn zone(s: &str) -> ZoneId {
    ZoneId::new(s).unwrap()
}
fn time(s: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(s, 0).unwrap()
}
fn flow() -> Observation {
    Observation {
        series: SeriesKey {
            provider: id("example-operator"),
            upstream_series: id("flow-test"),
            metric: Metric::ActualPhysicalFlow(BorderId::new(zone("AA"), zone("BB")).unwrap()),
            resolution_seconds: 900.try_into().unwrap(),
        },
        interval: Interval::new(time(900), time(1800)).unwrap(),
        quantity: Some(Quantity::PowerMilliMw(-12345)),
        quality: Quality::Reported,
        provenance: Provenance {
            origin: Origin::Provider,
            adapter_version: id("test-v1"),
            rights_version: id("fake-reviewed"),
            source_revision: Some(1),
            published_at: None,
            first_seen: time(1801),
        },
    }
}
fn checkpoint() -> Checkpoint {
    Checkpoint {
        provider: id("example-operator"),
        origin: Origin::Provider,
        stream: id("flow-test"),
        through: time(1800),
    }
}
// A mock reviewed licence for generated numbers, not actual market data.
const fn reg(permissions: Permissions) -> ReviewedGrant {
    ReviewedGrant {
        key: RightsKey {
            provider: "example-operator",
            series: "flow-test",
            scope: "physical-flow|AA|BB|900s",
        },
        audience: AudiencePolicy::Public,
        permissions,
        credit: Credit {
            attribution: "Imaginary Operator (test only)",
            terms: "test-only",
            source: "generated test data",
        },
        evidence: "SYNTHETIC-EVIDENCE",
        reviewed_at: 1,
        review_expires_at: i64::MAX,
    }
}
static RETAIN_ONLY: [ReviewedGrant; 1] = [reg(Permissions {
    ingest: true,
    retain: true,
    display: false,
    export: false,
    derive: false,
})];
static ALLOWED: [ReviewedGrant; 1] = [reg(Permissions {
    ingest: true,
    retain: true,
    display: true,
    export: true,
    derive: false,
})];
static DISPLAY_ONLY: [ReviewedGrant; 1] = [reg(Permissions {
    ingest: true,
    retain: true,
    display: true,
    export: false,
    derive: false,
})];

#[tokio::test]
async fn default_store_denies_provider_access_even_for_empty_batches() {
    let dir = tempdir().unwrap();
    let db = Store::open(dir.path().join("store.sqlite")).await.unwrap();
    let cp = checkpoint();
    let row = flow();
    let planned = [row.series.clone()];
    assert!(matches!(
        db.authorize_fetch(&cp.provider, &planned),
        Err(StoreError::Unavailable)
    ));
    assert!(matches!(
        db.ingest(&cp, std::slice::from_ref(&row)).await,
        Err(StoreError::Unavailable)
    ));
    assert!(matches!(
        db.ingest_provider_window(
            &cp,
            ProviderPurpose::OneOff,
            &planned,
            Interval::new(time(0), cp.through).unwrap(),
            &[]
        )
        .await,
        Err(StoreError::Unavailable)
    ));
    assert!(matches!(
        db.ingest_provider_window(
            &cp,
            ProviderPurpose::OneOff,
            &planned,
            Interval::new(time(0), cp.through).unwrap(),
            std::slice::from_ref(&row)
        )
        .await,
        Err(StoreError::Unavailable)
    ));
    assert_eq!(db.checkpoint(&cp.provider, &cp.stream).await.unwrap(), None);
    assert!(matches!(
        db.provider_checkpoint(&cp.provider, &cp.stream, ProviderPurpose::OneOff, &planned)
            .await,
        Err(StoreError::Unavailable)
    ));
    assert!(matches!(
        db.map_zone(
            &cp.provider,
            Origin::Provider,
            &id("ALIAS"),
            &zone("AA"),
            row.interval
        )
        .await,
        Err(StoreError::Unavailable)
    ));
    assert!(
        db.resolve_zone(&cp.provider, &id("ALIAS"), time(1000))
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        db.at(&row.series, time(1000), None)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn restricted_rows_hidden_after_retention_only_or_policy_change() {
    let dir = tempdir().unwrap();
    let p = dir.path().join("store.sqlite");
    let row = flow();
    let cp = checkpoint();
    let planned = [row.series.clone()];
    let db = Store::open_with_registry(&p, Registry::new(&RETAIN_ONLY))
        .await
        .unwrap();
    assert_eq!(
        db.ingest_provider_window(
            &cp,
            ProviderPurpose::OneOff,
            &planned,
            Interval::new(time(0), cp.through).unwrap(),
            std::slice::from_ref(&row)
        )
        .await
        .unwrap(),
        1
    );
    assert_eq!(db.checkpoint(&cp.provider, &cp.stream).await.unwrap(), None);
    assert_eq!(
        db.provider_checkpoint(&cp.provider, &cp.stream, ProviderPurpose::OneOff, &planned)
            .await
            .unwrap(),
        Some(cp.through)
    );
    assert!(
        db.at(&row.series, time(1000), None)
            .await
            .unwrap()
            .is_none()
    );
    db.close().await;

    let db = Store::open_with_registry(&p, Registry::new(&DISPLAY_ONLY))
        .await
        .unwrap();
    assert!(
        db.at(&row.series, time(1000), None)
            .await
            .unwrap()
            .is_none()
    );
    db.close().await;

    let db = Store::open_with_registry(&p, Registry::new(&ALLOWED))
        .await
        .unwrap();
    let allowed_row = db.at(&row.series, time(1000), None).await.unwrap().unwrap();
    assert_eq!(allowed_row.observation, row);
    assert_eq!(allowed_row.credit, Some(ALLOWED[0].credit));
    db.close().await;

    let db = Store::open(&p).await.unwrap();
    assert!(
        db.at(&row.series, time(1000), Some(time(1801)))
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(db.checkpoint(&cp.provider, &cp.stream).await.unwrap(), None);
}

#[tokio::test]
async fn a_denied_or_unplanned_series_cannot_advance_a_mixed_batch() {
    let dir = tempdir().unwrap();
    let db = Store::open_with_registry(dir.path().join("store.sqlite"), Registry::new(&ALLOWED))
        .await
        .unwrap();
    let cp = checkpoint();
    let row = flow();
    let mut unplanned = row.clone();
    unplanned.series.metric =
        Metric::ScheduledExchange(BorderId::new(zone("AA"), zone("BB")).unwrap());
    assert!(matches!(
        db.ingest_provider_window(
            &cp,
            ProviderPurpose::OneOff,
            &[row.series.clone(), unplanned.series.clone()],
            Interval::new(time(0), cp.through).unwrap(),
            &[]
        )
        .await,
        Err(StoreError::Unavailable)
    ));
    assert!(matches!(
        db.ingest_provider_window(
            &cp,
            ProviderPurpose::OneOff,
            std::slice::from_ref(&row.series),
            Interval::new(time(0), cp.through).unwrap(),
            &[row.clone(), unplanned]
        )
        .await,
        Err(StoreError::Unavailable)
    ));
    assert_eq!(
        db.provider_checkpoint(
            &cp.provider,
            &cp.stream,
            ProviderPurpose::OneOff,
            std::slice::from_ref(&row.series)
        )
        .await
        .unwrap(),
        None
    );
    assert!(
        db.at(&row.series, time(1000), None)
            .await
            .unwrap()
            .is_none()
    );
}

#[test]
fn scope_is_collision_free_and_includes_metric_and_resolution() {
    let mut a = flow().series;
    a.metric = Metric::ActualPhysicalFlow(BorderId::new(zone("AA"), zone("BB-CC")).unwrap());
    let mut b = a.clone();
    b.metric = Metric::ActualPhysicalFlow(BorderId::new(zone("AA-BB"), zone("CC")).unwrap());
    assert_ne!(series_scope(&a), series_scope(&b));
    b = a.clone();
    b.resolution_seconds = 3600.try_into().unwrap();
    assert_ne!(series_scope(&a), series_scope(&b));
}

#[tokio::test]
async fn relabeling_provider_observations_cannot_use_synthetic_write_path() {
    let dir = tempdir().unwrap();
    let db = Store::open(dir.path().join("store.sqlite")).await.unwrap();
    let mut cp = checkpoint();
    let mut row = flow();
    cp.origin = Origin::Synthetic;
    row.provenance.origin = Origin::Synthetic;
    assert!(matches!(
        db.ingest(&cp, std::slice::from_ref(&row)).await,
        Err(StoreError::Unavailable)
    ));
    assert!(matches!(
        db.map_zone(
            &cp.provider,
            Origin::Synthetic,
            &id("ALIAS"),
            &zone("AA"),
            row.interval
        )
        .await,
        Err(StoreError::Unavailable)
    ));
    assert!(
        db.at(&row.series, time(1000), None)
            .await
            .unwrap()
            .is_none()
    );
}

const FETCH_ONLY: Permissions = Permissions {
    ingest: true,
    retain: true,
    display: false,
    export: false,
    derive: false,
};
static BOTH_ALLOWED: [ReviewedGrant; 2] = [
    reg(FETCH_ONLY),
    ReviewedGrant {
        key: RightsKey {
            scope: "physical-flow|AA|CC|900s",
            ..reg(FETCH_ONLY).key
        },
        ..reg(FETCH_ONLY)
    },
];

#[tokio::test]
async fn cursor_binds_all_planned_series_and_cannot_reveal_or_overwrite_a_different_plan() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("store.sqlite");
    let db = Store::open_with_registry(&path, Registry::new(&BOTH_ALLOWED))
        .await
        .unwrap();
    let mut cp = checkpoint();
    let a = flow().series;
    let mut b = a.clone();
    b.metric = Metric::ActualPhysicalFlow(BorderId::new(zone("AA"), zone("CC")).unwrap());
    cp.through = time(2700);
    db.ingest_provider_window(
        &cp,
        ProviderPurpose::OneOff,
        std::slice::from_ref(&b),
        Interval::new(time(0), cp.through).unwrap(),
        &[],
    )
    .await
    .unwrap();
    cp.through = time(1800);
    db.ingest_provider_window(
        &cp,
        ProviderPurpose::OneOff,
        std::slice::from_ref(&a),
        Interval::new(time(0), cp.through).unwrap(),
        &[],
    )
    .await
    .unwrap();
    assert_eq!(
        db.provider_checkpoint(
            &cp.provider,
            &cp.stream,
            ProviderPurpose::OneOff,
            std::slice::from_ref(&a)
        )
        .await
        .unwrap(),
        Some(time(1800))
    );
    assert_eq!(
        db.provider_checkpoint(
            &cp.provider,
            &cp.stream,
            ProviderPurpose::OneOff,
            std::slice::from_ref(&b)
        )
        .await
        .unwrap(),
        Some(time(2700))
    );
    cp.through = time(3600);
    db.ingest_provider_window(
        &cp,
        ProviderPurpose::OneOff,
        &[a.clone(), b.clone()],
        Interval::new(time(0), cp.through).unwrap(),
        &[],
    )
    .await
    .unwrap();
    assert_eq!(
        db.provider_checkpoint(
            &cp.provider,
            &cp.stream,
            ProviderPurpose::OneOff,
            &[b.clone(), a.clone(), b.clone()]
        )
        .await
        .unwrap(),
        Some(time(3600))
    );
    db.close().await;

    let db = Store::open_with_registry(&path, Registry::new(&RETAIN_ONLY))
        .await
        .unwrap();
    assert!(matches!(
        db.provider_checkpoint(
            &cp.provider,
            &cp.stream,
            ProviderPurpose::OneOff,
            std::slice::from_ref(&b)
        )
        .await,
        Err(StoreError::Unavailable)
    ));
    assert!(matches!(
        db.provider_checkpoint(
            &cp.provider,
            &cp.stream,
            ProviderPurpose::OneOff,
            &[a.clone(), b.clone()]
        )
        .await,
        Err(StoreError::Unavailable)
    ));
    assert_eq!(
        db.provider_checkpoint(
            &cp.provider,
            &cp.stream,
            ProviderPurpose::OneOff,
            std::slice::from_ref(&a)
        )
        .await
        .unwrap(),
        Some(time(1800))
    );
    cp.through = time(4500);
    db.ingest_provider_window(
        &cp,
        ProviderPurpose::OneOff,
        std::slice::from_ref(&a),
        Interval::new(time(0), cp.through).unwrap(),
        &[],
    )
    .await
    .unwrap();
    db.close().await;

    let db = Store::open_with_registry(&path, Registry::new(&BOTH_ALLOWED))
        .await
        .unwrap();
    assert_eq!(
        db.provider_checkpoint(
            &cp.provider,
            &cp.stream,
            ProviderPurpose::OneOff,
            std::slice::from_ref(&a)
        )
        .await
        .unwrap(),
        Some(time(4500))
    );
    assert_eq!(
        db.provider_checkpoint(
            &cp.provider,
            &cp.stream,
            ProviderPurpose::OneOff,
            std::slice::from_ref(&b)
        )
        .await
        .unwrap(),
        Some(time(2700))
    );
    assert_eq!(
        db.provider_checkpoint(&cp.provider, &cp.stream, ProviderPurpose::OneOff, &[a, b])
            .await
            .unwrap(),
        Some(time(3600))
    );
}

#[tokio::test]
async fn scheduled_windows_require_native_grid_complete_periods_and_contiguous_atomic_cursor() {
    let d = tempdir().unwrap();
    let db = Store::open_with_registry(d.path().join("store.sqlite"), Registry::new(&ALLOWED))
        .await
        .unwrap();
    let mut cp = checkpoint();
    let base = flow();
    let key = base.series.clone();
    let planned = std::slice::from_ref(&key);
    let make = |start: i64| {
        let mut o = base.clone();
        o.interval = Interval::new(time(start), time(start + 900)).unwrap();
        o
    };
    let window = |a, b| Interval::new(time(a), time(b)).unwrap();
    assert_eq!(
        db.ingest_provider_window(
            &cp,
            ProviderPurpose::Scheduled,
            planned,
            window(900, 1800),
            &[make(900)]
        )
        .await
        .unwrap(),
        1
    );
    // A perfectly shaped later window cannot silently skip 2 hours.
    cp.through = time(12600);
    let later = vec![make(9900), make(10800), make(11700)];
    assert!(matches!(
        db.ingest_provider_window(
            &cp,
            ProviderPurpose::Scheduled,
            planned,
            window(9900, 12600),
            &later
        )
        .await,
        Err(StoreError::Coverage)
    ));
    assert_eq!(
        db.provider_checkpoint(
            &cp.provider,
            &cp.stream,
            ProviderPurpose::Scheduled,
            planned
        )
        .await
        .unwrap(),
        Some(time(1800))
    );
    assert!(db.at(&key, time(9900), None).await.unwrap().is_none());
    // Manual sparse imports are allowed but never advance the scheduled cursor.
    assert_eq!(
        db.ingest_provider_window(
            &cp,
            ProviderPurpose::OneOff,
            planned,
            window(9900, 12600),
            &later[..1]
        )
        .await
        .unwrap(),
        1
    );
    assert_eq!(
        db.provider_checkpoint(&cp.provider, &cp.stream, ProviderPurpose::OneOff, planned)
            .await
            .unwrap(),
        Some(time(12600))
    );
    assert_eq!(
        db.provider_checkpoint(
            &cp.provider,
            &cp.stream,
            ProviderPurpose::Scheduled,
            planned
        )
        .await
        .unwrap(),
        Some(time(1800))
    );

    cp.through = time(2700);
    assert!(matches!(
        db.ingest_provider_window(
            &cp,
            ProviderPurpose::Scheduled,
            planned,
            window(900, 2700),
            &[make(900)]
        )
        .await,
        Err(StoreError::Coverage)
    ));
    assert_eq!(
        db.provider_checkpoint(
            &cp.provider,
            &cp.stream,
            ProviderPurpose::Scheduled,
            planned
        )
        .await
        .unwrap(),
        Some(time(1800))
    );
    let mut missing = make(1800);
    missing.quantity = None;
    missing.quality = Quality::Missing;
    assert_eq!(
        db.ingest_provider_window(
            &cp,
            ProviderPurpose::Scheduled,
            planned,
            window(900, 2700),
            &[make(900), missing]
        )
        .await
        .unwrap(),
        1
    );
    assert_eq!(
        db.provider_checkpoint(
            &cp.provider,
            &cp.stream,
            ProviderPurpose::Scheduled,
            planned
        )
        .await
        .unwrap(),
        Some(time(2700))
    );
    // Duration-correct off-grid delivery is still invalid.
    cp.through = time(3600);
    assert!(matches!(
        db.ingest_provider_window(
            &cp,
            ProviderPurpose::OneOff,
            planned,
            window(2700, 3600),
            &[make(2701)]
        )
        .await,
        Err(StoreError::Domain(DomainError::Interval))
    ));
    // An unaligned checkpoint/window is invalid even with an empty manual batch.
    cp.through = time(3601);
    assert!(matches!(
        db.ingest_provider_window(
            &cp,
            ProviderPurpose::OneOff,
            planned,
            window(2701, 3601),
            &[]
        )
        .await,
        Err(StoreError::Domain(DomainError::Interval))
    ));
    cp.through = time(4500);
    assert!(matches!(
        db.ingest_provider_window(
            &cp,
            ProviderPurpose::OneOff,
            planned,
            window(2700, 3600),
            &[]
        )
        .await,
        Err(StoreError::Domain(DomainError::Interval))
    ));
}

#[tokio::test]
async fn corrupt_stored_series_identity_cannot_borrow_authorized_id_or_accept_writes() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    for mutation in [
        "UPDATE series SET provider='different-provider'",
        "UPDATE series SET upstream_series='different-series'",
        "UPDATE series SET metric='scheduled_exchange'",
        "UPDATE series SET a='AA', b='CC'",
        "UPDATE series SET resolution_seconds=300",
    ] {
        let d = tempdir().unwrap();
        let path = d.path().join("store.sqlite");
        let row = flow();
        let mut cp = checkpoint();
        let plan = std::slice::from_ref(&row.series);
        let db = Store::open_with_registry(&path, Registry::new(&ALLOWED))
            .await
            .unwrap();
        db.ingest_provider_window(
            &cp,
            ProviderPurpose::OneOff,
            plan,
            row.interval,
            std::slice::from_ref(&row),
        )
        .await
        .unwrap();
        db.close().await;
        let mut c = SqliteConnection::connect_with(
            &SqliteConnectOptions::new()
                .filename(&path)
                .foreign_keys(true),
        )
        .await
        .unwrap();
        sqlx::query("INSERT INTO sources VALUES('different-provider','provider')")
            .execute(&mut c)
            .await
            .unwrap();
        sqlx::query("INSERT INTO zones VALUES('CC')")
            .execute(&mut c)
            .await
            .unwrap();
        sqlx::query("INSERT INTO borders VALUES('AA','CC')")
            .execute(&mut c)
            .await
            .unwrap();
        sqlx::query(mutation).execute(&mut c).await.unwrap();
        c.close().await.unwrap();
        let db = Store::open_with_registry(&path, Registry::new(&ALLOWED))
            .await
            .unwrap();
        assert!(
            db.at(&row.series, time(1000), None)
                .await
                .unwrap()
                .is_none()
        );
        let mut next = row.clone();
        next.interval = Interval::new(time(1800), time(2700)).unwrap();
        cp.through = time(2700);
        assert!(matches!(
            db.ingest_provider_window(&cp, ProviderPurpose::OneOff, plan, next.interval, &[next])
                .await,
            Err(StoreError::Corrupt)
        ));
        db.close().await;
        let mut c = SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&path))
            .await
            .unwrap();
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM observations")
            .fetch_one(&mut c)
            .await
            .unwrap();
        let cursor: i64 = sqlx::query_scalar("SELECT through_s FROM ingest_state")
            .fetch_one(&mut c)
            .await
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(cursor, 1800);
        c.close().await.unwrap();
    }
}

#[tokio::test]
async fn orphaned_scheduled_cursor_cannot_skip_deleted_plan() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let d = tempdir().unwrap();
    let path = d.path().join("store.sqlite");
    let row = flow();
    let key = row.series.clone();
    let plan = std::slice::from_ref(&key);
    let mut cp = checkpoint();
    let db = Store::open_with_registry(&path, Registry::new(&ALLOWED))
        .await
        .unwrap();
    db.ingest_provider_window(
        &cp,
        ProviderPurpose::Scheduled,
        plan,
        row.interval,
        std::slice::from_ref(&row),
    )
    .await
    .unwrap();
    db.close().await;
    let mut c = SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(&path)
            .foreign_keys(true),
    )
    .await
    .unwrap();
    sqlx::query("DELETE FROM observations")
        .execute(&mut c)
        .await
        .unwrap();
    sqlx::query("DELETE FROM series")
        .execute(&mut c)
        .await
        .unwrap();
    c.close().await.unwrap();
    let db = Store::open_with_registry(&path, Registry::new(&ALLOWED))
        .await
        .unwrap();
    assert!(matches!(
        db.provider_checkpoint(&cp.provider, &cp.stream, ProviderPurpose::Scheduled, plan)
            .await,
        Err(StoreError::Corrupt)
    ));
    let mut next = row.clone();
    next.interval = Interval::new(time(1800), time(2700)).unwrap();
    cp.through = time(2700);
    assert!(matches!(
        db.ingest_provider_window(
            &cp,
            ProviderPurpose::Scheduled,
            plan,
            next.interval,
            &[next]
        )
        .await,
        Err(StoreError::Corrupt)
    ));
    assert!(db.at(&key, time(1800), None).await.unwrap().is_none());
    db.close().await;
    let mut c = SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&path))
        .await
        .unwrap();
    let through: i64 = sqlx::query_scalar("SELECT through_s FROM ingest_state")
        .fetch_one(&mut c)
        .await
        .unwrap();
    assert_eq!(through, 1800);
    let series: i64 = sqlx::query_scalar("SELECT count(*) FROM series")
        .fetch_one(&mut c)
        .await
        .unwrap();
    assert_eq!(series, 0);
    c.close().await.unwrap();
}
