//! Receipt-order and opaque diagnostic regressions: independently invented values only.
use chrono::{DateTime, Utc};
use control_room::{domain::*, store::*};
use std::error::Error;

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}
fn t(seconds: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(seconds, 0).unwrap()
}
fn observation(
    revision: Option<u32>,
    publication: Option<i64>,
    seen: i64,
    value: i64,
) -> Observation {
    Observation {
        series: SeriesKey {
            provider: id("synthetic:receipt-test"),
            upstream_series: id("invented-series"),
            metric: Metric::ActualPhysicalFlow(
                BorderId::new(ZoneId::new("AA").unwrap(), ZoneId::new("BB").unwrap()).unwrap(),
            ),
            resolution_seconds: 900.try_into().unwrap(),
        },
        interval: Interval::new(t(900), t(1800)).unwrap(),
        quantity: Some(Quantity::PowerMilliMw(value)),
        quality: Quality::Reported,
        provenance: Provenance {
            origin: Origin::Synthetic,
            adapter_version: id("invented-adapter"),
            rights_version: id("invented-rights"),
            source_revision: revision,
            published_at: publication.map(t),
            first_seen: t(seen),
        },
    }
}
fn checkpoint() -> Checkpoint {
    Checkpoint {
        provider: id("synthetic:receipt-test"),
        origin: Origin::Synthetic,
        stream: id("poll"),
        through: t(1800),
    }
}

#[tokio::test]
async fn earliest_receipt_of_same_tag_survives_out_of_order_writes_and_reopen() {
    for (revision, publication) in [(Some(1), None), (Some(1), Some(1850)), (None, Some(1850))] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("readings.sqlite");
        let db = Store::open(&path).await.unwrap();
        let late = observation(revision, publication, 2100, 1234567);
        assert_eq!(
            db.ingest(&checkpoint(), std::slice::from_ref(&late))
                .await
                .unwrap(),
            1
        );
        assert!(
            db.at(&late.series, t(1000), Some(t(1950)))
                .await
                .unwrap()
                .is_none()
        );
        let mut early = late.clone();
        early.provenance.first_seen = t(1801);
        assert_eq!(
            db.ingest(&checkpoint(), std::slice::from_ref(&early))
                .await
                .unwrap(),
            0
        );
        // A later duplicate cannot move the true first receipt forward again.
        assert_eq!(
            db.ingest(&checkpoint(), std::slice::from_ref(&late))
                .await
                .unwrap(),
            0
        );
        db.close().await;
        let db = Store::open(&path).await.unwrap();
        let cutoff = publication.unwrap_or(1801).max(1801);
        assert!(
            db.at(&late.series, t(1000), Some(t(cutoff - 1)))
                .await
                .unwrap()
                .is_none()
        );
        let actual = db
            .at(&late.series, t(1000), Some(t(cutoff)))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(actual.observation, early);
        assert_eq!(actual.local_revision, 1);
        // Same upstream revision and policy with different data is still a conflict.
        if revision.is_some() {
            let mut conflict = late.clone();
            conflict.quantity = Some(Quantity::PowerMilliMw(5));
            assert!(matches!(
                db.ingest(&checkpoint(), &[conflict]).await,
                Err(StoreError::Revision)
            ));
        }
        db.close().await;
    }
}

#[tokio::test]
async fn tagged_version_without_revision_can_match_an_old_value_without_collapsing_correction() {
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path().join("readings.sqlite"))
        .await
        .unwrap();
    let late = observation(None, Some(1850), 2100, 7);
    let changed = observation(None, Some(1850), 2200, 8);
    assert_eq!(
        db.ingest(&checkpoint(), &[late.clone(), changed.clone()])
            .await
            .unwrap(),
        2
    );
    let mut early = late.clone();
    early.provenance.first_seen = t(1801);
    assert_eq!(
        db.ingest(&checkpoint(), std::slice::from_ref(&early))
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        db.at(&late.series, t(1000), Some(t(1850)))
            .await
            .unwrap()
            .unwrap()
            .observation,
        early
    );
    assert_eq!(
        db.at(&late.series, t(1000), None)
            .await
            .unwrap()
            .unwrap()
            .observation,
        changed
    );
}

#[tokio::test]
async fn untagged_a_b_a_is_three_content_revisions_not_a_duplicate() {
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path().join("readings.sqlite"))
        .await
        .unwrap();
    let a = observation(None, None, 1801, 7);
    let b = observation(None, None, 1900, 8);
    let later_a = observation(None, None, 2000, 7);
    assert_eq!(
        db.ingest(&checkpoint(), &[a.clone(), b.clone(), later_a.clone()])
            .await
            .unwrap(),
        3
    );
    for (seen, expected) in [(1801, a), (1900, b), (2000, later_a)] {
        assert_eq!(
            db.at(&expected.series, t(1000), Some(t(seen)))
                .await
                .unwrap()
                .unwrap()
                .observation,
            expected
        );
    }
}

#[tokio::test]
async fn diagnostic_formatters_do_not_expose_values_or_driver_payloads() {
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path().join("readings.sqlite"))
        .await
        .unwrap();
    let row = observation(Some(1), Some(1850), 1900, 1234567);
    db.ingest(&checkpoint(), std::slice::from_ref(&row))
        .await
        .unwrap();
    let fetched = db.at(&row.series, t(1000), None).await.unwrap().unwrap();
    assert_eq!(format!("{row:?}"), "Observation { .. }");
    assert_eq!(format!("{fetched:?}"), "StoredObservation { .. }");
    assert_eq!(format!("{:?}", row.provenance), "Provenance { .. }");
    for q in [
        Quantity::PowerMilliMw(1234567),
        Quantity::EnergyMilliMwh(1234567),
        Quantity::PriceMilliPerMwh(1234567),
    ] {
        assert!(!format!("{q:?}").contains("1234567"));
    }
    let sql = StoreError::from(sqlx::Error::Protocol("invented-private-payload".to_owned()));
    assert_eq!(sql.to_string(), "local database error");
    assert_eq!(format!("{sql:?}"), "Sql");
    assert!(sql.source().is_none());
}
