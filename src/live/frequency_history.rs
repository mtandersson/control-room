//! Real stored point measurements, independent of production delivery hours.
use crate::{
    rights::{
        Credit, Operation, RightsKey, Viewer, private_live::PRIVATE_LIVE_POWER_SCOPE,
        private_live_registry,
    },
    store::{Store, Value},
};
use chrono::{DateTime, Utc};
use serde::Serialize;

/// Synchronous area, Grid provider, rights provider.
pub(super) const AREAS: [(&str, &str, &str); 4] = [
    ("NSA", "svk", "rebase-svk"),
    ("CESA", "mavir", "rebase-mavir"),
    ("GBSA", "bmrs", "rebase-bmrs"),
    ("ISA", "smartgriddashboard", "rebase-eirgrid"),
];

fn permitted(source: &str, operation: Operation) -> Option<Credit> {
    private_live_registry()
        .authorize(
            RightsKey {
                provider: source,
                series: "frequency",
                scope: PRIVATE_LIVE_POWER_SCOPE,
            },
            &Viewer::local_owner(),
            operation,
            |credit| credit,
        )
        .ok()
}

/// The same persisted attempt key is used by interactive and unattended reads.
/// A successful read, even an empty one, is not a claim of continuous coverage.
pub(super) fn job(area: &str, source: &str) -> String {
    format!("frequency/{area}/{source}")
}

/// The unattended collector must have permission to ingest, retain and serve
/// this source, including after an in-flight read completes.
pub(super) fn can_collect(source: &str) -> bool {
    [Operation::Ingest, Operation::Retain, Operation::ReadApi]
        .into_iter()
        .all(|operation| permitted(source, operation).is_some())
}

/// Retain only the source already selected for this synchronous area, only
/// where our reviewed permission allows retention.
pub(super) async fn save(
    store: &Store,
    area: &str,
    source: &str,
    samples: &[Value],
    now: DateTime<Utc>,
) -> bool {
    if !AREAS
        .iter()
        .any(|&(id, _, provider)| area == id && source == provider)
        || store.is_read_only()
        || !can_collect(source)
    {
        return false;
    }
    if store
        .save_frequency(area, source, &job(area, source), samples, now)
        .await
        .is_err()
    {
        eprintln!("Cannot retain frequency measurements.");
        return false;
    }
    true
}

/// One actual frequency measurement, not an interpolation or hourly mean.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct HistoricalFrequencySample {
    /// Actual measurement timestamp, at or before the requested map instant.
    at: DateTime<Utc>,
    /// Measured frequency in Hz.
    hz: f64,
    /// Credit of the source of this measurement.
    source: Credit,
}
/// One of the synchronous areas at the selected instant.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct HistoricalFrequencyArea {
    /// Synchronous area identifier (NSA, CESA, GBSA or ISA).
    id: &'static str,
    /// Null when no permitted stored sample within the preceding minute.
    #[cfg_attr(test, schema(required = true))]
    sample: Option<HistoricalFrequencySample>,
}
/// Stored frequency at one historical instant, with every area represented.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
pub(super) struct HistoricalFrequency {
    /// The selected map instant.
    at: DateTime<Utc>,
    /// The four supported synchronous areas, never filled from another area.
    areas: Vec<HistoricalFrequencyArea>,
}

pub(super) async fn at(store: &Store, at: DateTime<Utc>) -> (HistoricalFrequency, Vec<Credit>) {
    let mut areas = Vec::new();
    let mut credits = Vec::new();
    for (id, _, source) in AREAS {
        let mut sample = None;
        if let Some(credit) = permitted(source, Operation::ReadApi)
            && let Ok(Some((measured, hz))) = store.frequency_at(id, source, at).await
        {
            sample = Some(HistoricalFrequencySample {
                at: measured,
                hz,
                source: credit,
            });
            credits.push(credit);
        }
        areas.push(HistoricalFrequencyArea { id, sample });
    }
    (HistoricalFrequency { at, areas }, credits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    fn value(at: DateTime<Utc>, hz: f64) -> Value {
        Value::new(at, at + Duration::seconds(1), hz)
    }
    #[tokio::test]
    async fn stored_samples_keep_measurement_time_and_never_fill_from_future_or_other_area() {
        let store = Store::in_memory().await.unwrap();
        let instant = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let first = instant - Duration::seconds(20);
        let last = instant - Duration::seconds(5);
        let future = instant + Duration::nanoseconds(1);
        save(
            &store,
            "NSA",
            "rebase-svk",
            &[value(first, 49.8), value(last, 50.04), value(future, 50.9)],
            instant,
        )
        .await;
        save(&store, "NSA", "rebase-svk", &[value(first, 49.8)], instant).await;
        save(&store, "CESA", "rebase-svk", &[value(last, 49.9)], instant).await; // wrong area/source
        save(
            &store,
            "CESA",
            "rebase-mavir",
            &[value(instant - Duration::seconds(61), 49.9)],
            instant,
        )
        .await;
        save(
            &store,
            "GBSA",
            "rebase-bmrs",
            &[value(future, 50.2)],
            instant + Duration::seconds(1),
        )
        .await;
        save(
            &store,
            "NSA",
            "rebase-svk",
            &[Value::new(instant, instant + Duration::hours(1), 60.0)],
            instant,
        )
        .await;
        let (history, credits) = at(&store, instant).await;
        let actual = history.areas[0].sample.as_ref().unwrap();
        assert_eq!(actual.at, last);
        assert_eq!(actual.hz, 50.04);
        assert!(history.areas[1..].iter().all(|a| a.sample.is_none()));
        assert_eq!(credits.len(), 1);
        assert!(
            at(&store, instant + Duration::seconds(61)).await.0.areas[0]
                .sample
                .is_none()
        );
        let read_only = store.clone().only_read();
        save(
            &read_only,
            "NSA",
            "rebase-svk",
            &[value(instant, 50.5)],
            instant,
        )
        .await;
        assert_eq!(
            at(&store, instant).await.0.areas[0]
                .sample
                .as_ref()
                .unwrap()
                .at,
            last
        );
    }
}
