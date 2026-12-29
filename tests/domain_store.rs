use chrono::{DateTime, Duration, TimeZone, Utc};
use chrono_tz::Europe::Stockholm;
use control_room::{domain::*, store::*};
use tempfile::tempdir;
fn t(s: i64) -> DateTime<Utc> {
    Utc.timestamp_opt(s, 0).unwrap()
}
fn id(v: &str) -> Id {
    Id::new(v).unwrap()
}
fn z(v: &str) -> ZoneId {
    ZoneId::new(v).unwrap()
}
fn interval(a: i64, b: i64) -> Interval {
    Interval::new(t(a), t(b)).unwrap()
}
fn checkpoint(end: i64) -> Checkpoint {
    Checkpoint {
        provider: id("synthetic:example"),
        origin: Origin::Synthetic,
        stream: id("poll"),
        through: t(end),
    }
}
fn flow(src: &str, dst: &str, v: i64) -> Observation {
    let b = BorderId::new(z(src), z(dst)).unwrap();
    let signed = b.orient(&z(src), v).unwrap();
    Observation {
        series: SeriesKey {
            provider: id("synthetic:example"),
            upstream_series: id("measured"),
            metric: Metric::ActualPhysicalFlow(b),
            resolution_seconds: 900.try_into().unwrap(),
        },
        interval: interval(900, 1800),
        quality: Quality::Reported,
        quantity: Some(Quantity::PowerMilliMw(signed)),
        provenance: Provenance {
            origin: Origin::Synthetic,
            adapter_version: id("v1"),
            rights_version: id("synthetic-v1"),
            source_revision: None,
            published_at: None,
            first_seen: t(1801),
        },
    }
}
#[test]
fn identities_directions_and_units() {
    let b = BorderId::new(z("SE4"), z("DK2")).unwrap();
    assert_eq!(b.a(), &z("DK2"));
    assert_eq!(b.orient(&z("SE4"), 123_456).unwrap(), -123_456);
    assert_eq!(b.orient(&z("SE4"), 0).unwrap(), 0);
    assert!(b.orient(&z("SE4"), i64::MIN).is_err());
    assert!(b.orient(&z("SE2"), 1).is_err());
    assert!(BorderId::new(z("SE4"), z("SE4")).is_err());
    assert!(Id::new("source?token=redacted").is_err());
    let mut o = flow("DK2", "SE4", 345);
    o.quantity = Some(Quantity::EnergyMilliMwh(345));
    assert_eq!(o.validate(), Err(DomainError::Metric));
    o.series.metric = Metric::DeliveredEnergy(z("DK2"));
    o.validate().unwrap();
    o.interval = interval(0, 3600);
    assert_eq!(o.validate(), Err(DomainError::Interval));
}
#[test]
fn dst_days_have_real_utc_quarters() {
    for (m, d, count) in [(3, 29, 92), (6, 2, 96), (10, 25, 100)] {
        let start = Stockholm
            .with_ymd_and_hms(2026, m, d, 0, 0, 0)
            .unwrap()
            .to_utc();
        let end = Stockholm
            .with_ymd_and_hms(2026, m, d + 1, 0, 0, 0)
            .unwrap()
            .to_utc();
        let mut at = start;
        for _ in 0..count {
            let next = at + Duration::minutes(15);
            let w = Interval::new(at, next).unwrap();
            assert!(w.contains(at));
            assert!(!w.contains(next));
            assert_eq!(w.seconds(), 900);
            at = next;
        }
        assert_eq!(at, end);
    }
}
#[tokio::test]
async fn reverse_feeds_duplicates_revisions_and_reopen() {
    let d = tempdir().unwrap();
    let path = d.path().join("store.sqlite");
    let db = Store::open(&path).await.unwrap();
    let mut v1 = flow("DK2", "SE4", 123_456);
    v1.provenance.source_revision = Some(1);
    v1.provenance.published_at = Some(t(1799));
    let mut inverse = flow("SE4", "DK2", -123_456);
    inverse.provenance = v1.provenance.clone();
    inverse.provenance.first_seen = t(1805);
    assert_eq!(
        db.ingest(&checkpoint(1800), &[v1.clone(), inverse.clone()])
            .await
            .unwrap(),
        1
    );
    let mut v2 = v1.clone();
    v2.quantity = Some(Quantity::PowerMilliMw(0));
    v2.quality = Quality::Corrected;
    v2.provenance.source_revision = Some(2);
    v2.provenance.first_seen = t(1900);
    assert_eq!(
        db.ingest(&checkpoint(2000), &[v2.clone(), inverse])
            .await
            .unwrap(),
        1
    );
    db.close().await;
    let db = Store::open(path).await.unwrap();
    let key = &v1.series;
    assert_eq!(
        db.checkpoint(&id("synthetic:example"), &id("poll"))
            .await
            .unwrap(),
        Some(t(2000))
    );
    assert_eq!(
        db.at(key, t(1799), None)
            .await
            .unwrap()
            .unwrap()
            .observation,
        v2
    );
    assert_eq!(
        db.at(key, t(900), Some(t(1805)))
            .await
            .unwrap()
            .unwrap()
            .observation,
        v1
    );
    assert!(db.at(key, t(900), Some(t(1799))).await.unwrap().is_none());
    assert!(db.at(key, t(1800), None).await.unwrap().is_none());
}
#[tokio::test]
async fn latest_revision_with_a_known_publication_time_is_not_yet_public_at_first_seen() {
    let d = tempdir().unwrap();
    let db = Store::open(d.path().join("store.sqlite")).await.unwrap();
    let mut v = flow("DK2", "SE4", 1);
    v.provenance.first_seen = t(800);
    v.provenance.published_at = Some(t(1000));
    db.ingest(&checkpoint(1800), &[v.clone()]).await.unwrap();
    assert!(
        db.at(&v.series, t(950), Some(t(900)))
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        db.at(&v.series, t(950), Some(t(1000)))
            .await
            .unwrap()
            .is_some()
    );
}
#[tokio::test]
async fn negative_price_missing_and_zero_are_distinct_and_versionless_corrections_retained() {
    let d = tempdir().unwrap();
    let db = Store::open(d.path().join("store.sqlite")).await.unwrap();
    let mut v = flow("DK2", "SE4", 1);
    v.series.metric = Metric::DayAheadPrice {
        zone: z("SE4"),
        currency: Currency::new("EUR").unwrap(),
    };
    v.quantity = Some(Quantity::PriceMilliPerMwh(-1251));
    db.ingest(&checkpoint(1800), &[v.clone()]).await.unwrap();
    v.provenance.first_seen = t(1802);
    assert_eq!(db.ingest(&checkpoint(1800), &[v.clone()]).await.unwrap(), 0);
    v.provenance.first_seen = t(1850);
    v.quantity = None;
    v.quality = Quality::Missing;
    db.ingest(&checkpoint(1800), &[v.clone()]).await.unwrap();
    v.provenance.first_seen = t(1900);
    v.quantity = Some(Quantity::PriceMilliPerMwh(0));
    v.quality = Quality::Corrected;
    db.ingest(&checkpoint(1800), &[v.clone()]).await.unwrap();
    for (s, value) in [(1801, Some(-1251)), (1850, None), (1900, Some(0))] {
        let o = db
            .at(&v.series, t(1200), Some(t(s)))
            .await
            .unwrap()
            .unwrap()
            .observation;
        assert_eq!(o.quantity.map(Quantity::scaled), value);
    }
}
#[tokio::test]
async fn rollback_cannot_advance_checkpoint_or_commit_a_partial_batch() {
    let d = tempdir().unwrap();
    let db = Store::open(d.path().join("store.sqlite")).await.unwrap();
    db.ingest(&checkpoint(900), &[]).await.unwrap();
    let mut a = flow("DK2", "SE4", 3);
    a.provenance.source_revision = Some(2);
    let mut conflict = a.clone();
    conflict.quantity = Some(Quantity::PowerMilliMw(4));
    assert!(matches!(
        db.ingest(&checkpoint(1800), &[a.clone(), conflict]).await,
        Err(StoreError::Revision)
    ));
    assert_eq!(
        db.checkpoint(&id("synthetic:example"), &id("poll"))
            .await
            .unwrap(),
        Some(t(900))
    );
    assert!(db.at(&a.series, t(900), None).await.unwrap().is_none());
}
#[tokio::test]
async fn provider_aliases_are_date_effective_and_may_not_overlap() {
    let d = tempdir().unwrap();
    let db = Store::open(d.path().join("store.sqlite")).await.unwrap();
    let p = id("synthetic:example");
    let a = id("source_alias");
    for _ in 0..2 {
        db.map_zone(&p, Origin::Synthetic, &a, &z("OLD"), interval(0, 100))
            .await
            .unwrap();
    }
    db.map_zone(&p, Origin::Synthetic, &a, &z("NEW"), interval(100, 300))
        .await
        .unwrap();
    assert!(
        db.map_zone(&p, Origin::Synthetic, &a, &z("BAD"), interval(50, 101))
            .await
            .is_err()
    );
    for (ti, expected) in [
        (0, Some(z("OLD"))),
        (99, Some(z("OLD"))),
        (100, Some(z("NEW"))),
        (300, None),
    ] {
        assert_eq!(db.resolve_zone(&p, &a, t(ti)).await.unwrap(), expected);
    }
}
#[tokio::test]
async fn physical_scheduled_and_both_capacity_directions_stay_separate() {
    let d = tempdir().unwrap();
    let db = Store::open(d.path().join("store.sqlite")).await.unwrap();
    let mut o = flow("DK2", "SE4", 17);
    let b = BorderId::new(z("DK2"), z("SE4")).unwrap();
    for metric in [
        Metric::ActualPhysicalFlow(b.clone()),
        Metric::ScheduledExchange(b.clone()),
        Metric::TransferCapacity {
            border: b.clone(),
            direction: Direction::AtoB,
        },
        Metric::TransferCapacity {
            border: b,
            direction: Direction::BtoA,
        },
    ] {
        o.series.metric = metric;
        assert_eq!(db.ingest(&checkpoint(1800), &[o.clone()]).await.unwrap(), 1);
        assert_eq!(
            db.at(&o.series, t(900), None)
                .await
                .unwrap()
                .unwrap()
                .observation,
            o
        )
    }
}
#[tokio::test]
async fn wal_is_enabled_and_future_schema_fails_closed() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let d = tempdir().unwrap();
    let path = d.path().join("store.sqlite");
    Store::open(&path).await.unwrap().close().await;
    let mut conn = SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&path))
        .await
        .unwrap();
    let mode: String = sqlx::query_scalar("PRAGMA journal_mode")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(mode, "wal");
    sqlx::query("PRAGMA user_version=4")
        .execute(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    assert!(matches!(
        Store::open(&path).await,
        Err(StoreError::Schema(4))
    ));
}
#[tokio::test]
async fn concurrent_writers_share_cursor_and_deduplicate_the_same_sample() {
    let d = tempdir().unwrap();
    let db = Store::open(d.path().join("store.sqlite")).await.unwrap();
    let a = [flow("DK2", "SE4", 100)];
    let b = [flow("SE4", "DK2", -100)];
    let earlier = checkpoint(1200);
    let later = checkpoint(1800);
    let (x, y) = tokio::join!(db.ingest(&earlier, &a), db.ingest(&later, &b));
    assert_eq!(x.unwrap() + y.unwrap(), 1);
    assert_eq!(
        db.checkpoint(&id("synthetic:example"), &id("poll"))
            .await
            .unwrap(),
        Some(t(1800))
    );
}

#[tokio::test]
async fn tagged_replays_under_superseded_adapter_and_rights_versions_are_idempotent() {
    let dir = tempdir().unwrap();
    let db = Store::open(dir.path().join("store.sqlite")).await.unwrap();
    for tagged_by_revision in [true, false] {
        let mut v1 = flow("DK2", "SE4", 100);
        v1.interval = if tagged_by_revision {
            interval(900, 1800)
        } else {
            interval(0, 900)
        };
        v1.provenance.source_revision = tagged_by_revision.then_some(1);
        v1.provenance.published_at = Some(t(1799));
        let mut v2 = v1.clone();
        v2.provenance.adapter_version = id("v2");
        v2.provenance.first_seen = t(1900);
        v2.quantity = Some(Quantity::PowerMilliMw(110));
        let mut v3 = v2.clone();
        v3.provenance.rights_version = id("synthetic-v2");
        v3.provenance.first_seen = t(2000);
        assert_eq!(
            db.ingest(&checkpoint(1800), &[v1.clone(), v2.clone(), v3.clone()])
                .await
                .unwrap(),
            3
        );
        v1.provenance.first_seen = t(2100);
        v2.provenance.first_seen = t(2200);
        assert_eq!(
            db.ingest(&checkpoint(1800), &[v1.clone(), v2.clone()])
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            db.at(&v3.series, v3.interval.start(), None)
                .await
                .unwrap()
                .unwrap()
                .observation,
            v3
        );
        if tagged_by_revision {
            v1.quantity = Some(Quantity::PowerMilliMw(99));
            assert!(matches!(
                db.ingest(&checkpoint(1800), &[v1]).await,
                Err(StoreError::Revision)
            ));
        }
    }
}

#[tokio::test]
async fn existing_unrelated_databases_are_rejected_before_any_journal_or_migration_mutation() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let d = tempdir().unwrap();
    for version in [0, 1] {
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
        assert!(Store::open(&path).await.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert!(
            !d.path()
                .join(format!("unrelated-{version}.sqlite-wal"))
                .exists()
        );
        assert!(
            !d.path()
                .join(format!("unrelated-{version}.sqlite-shm"))
                .exists()
        );
    }
    let empty = d.path().join("empty.sqlite");
    std::fs::write(&empty, b"").unwrap();
    assert!(Store::open(&empty).await.is_err());
    assert!(std::fs::read(&empty).unwrap().is_empty());
    let path = d.path().join("app.sqlite");
    assert!(!path.exists());
    Store::open(&path).await.unwrap().close().await;
    Store::open(&path).await.unwrap().close().await;
}
