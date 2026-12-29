use chrono::{DateTime, Utc};
use control_room::{
    domain::*,
    rights::{
        AudiencePolicy, Credit, Permissions, Registry, ReviewedGrant, RightsKey, series_scope,
    },
    store::{Checkpoint, Store, StoreError},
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
        db.ingest_provider(&cp, &planned, &[]).await,
        Err(StoreError::Unavailable)
    ));
    assert!(matches!(
        db.ingest_provider(&cp, &planned, std::slice::from_ref(&row))
            .await,
        Err(StoreError::Unavailable)
    ));
    assert_eq!(db.checkpoint(&cp.provider, &cp.stream).await.unwrap(), None);
    assert!(matches!(
        db.provider_checkpoint(&cp.provider, &cp.stream, &planned)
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
        db.ingest_provider(&cp, &planned, std::slice::from_ref(&row))
            .await
            .unwrap(),
        1
    );
    assert_eq!(db.checkpoint(&cp.provider, &cp.stream).await.unwrap(), None);
    assert_eq!(
        db.provider_checkpoint(&cp.provider, &cp.stream, &planned)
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
        db.ingest_provider(&cp, &[row.series.clone(), unplanned.series.clone()], &[])
            .await,
        Err(StoreError::Unavailable)
    ));
    assert!(matches!(
        db.ingest_provider(
            &cp,
            std::slice::from_ref(&row.series),
            &[row.clone(), unplanned]
        )
        .await,
        Err(StoreError::Unavailable)
    ));
    assert_eq!(
        db.provider_checkpoint(&cp.provider, &cp.stream, std::slice::from_ref(&row.series))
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
