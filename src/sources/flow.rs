//! Shared normalization for the two electricity-flow sources; deliberately no I/O.
//! Receiving code must check ingestion/retention rights before parsing or storing rows.
use std::{collections::HashMap, fmt, num::NonZeroU32};

use crate::domain::{
    BorderId, Id, Interval, Metric, Observation, Origin, Provenance, Quality, Quantity, SeriesKey,
    ZoneId,
};
use chrono::{DateTime, NaiveDateTime, TimeDelta, Utc};

/// A safe error category only: never copy upstream request URLs or response text to logs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlowError {
    InvalidResponse,
    ProviderRejected,
    InvalidTimestamp,
    InvalidPower,
    InvalidUnit,
    InvalidZone,
    InvalidObservation,
    ConflictingObservation,
    OversizedPage,
}
impl fmt::Display for FlowError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "invalid flow page: {self:?}")
    }
}
impl std::error::Error for FlowError {}

/// Bound decoded input too. The transport must apply the same bound WHILE streaming.
pub const MAX_PAGE_BYTES: usize = 2 * 1024 * 1024;
pub(super) fn page<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, FlowError> {
    if bytes.len() > MAX_PAGE_BYTES {
        return Err(FlowError::OversizedPage);
    }
    serde_json::from_slice(bytes).map_err(|_| FlowError::InvalidResponse)
}

/// Context set by the importer, never derived from delivery time.
/// Rights version is an audit identifier, not a way to grant permission.
pub struct ReadContext {
    pub first_seen: DateTime<Utc>,
    pub rights_version: Id,
    pub origin: Origin,
}

pub(super) struct Source {
    pub provider: &'static str,
    pub series: &'static str,
    pub step: NonZeroU32,
    pub quality: Quality,
}

impl Source {
    pub(super) fn measurement(
        &self,
        ctx: &ReadContext,
        start: &str,
        from: &str,
        to: &str,
        power: Option<f64>,
    ) -> Result<Observation, FlowError> {
        // Both provider UTC columns have a naive ISO timestamp; never use their local-time columns.
        let start = NaiveDateTime::parse_from_str(start, "%Y-%m-%dT%H:%M:%S")
            .map_err(|_| FlowError::InvalidTimestamp)?
            .and_utc();
        if start.timestamp().rem_euclid(i64::from(self.step.get())) != 0 {
            return Err(FlowError::InvalidTimestamp);
        }
        let end = start
            .checked_add_signed(TimeDelta::seconds(self.step.get().into()))
            .ok_or(FlowError::InvalidTimestamp)?;
        let from = ZoneId::new(from).map_err(|_| FlowError::InvalidZone)?;
        let to = ZoneId::new(to).map_err(|_| FlowError::InvalidZone)?;
        let border = BorderId::new(from.clone(), to).map_err(|_| FlowError::InvalidZone)?;
        let value = power
            .map(|mw| {
                // Fixed-point precision is 0.001 MW. Reject impossibly large values rather
                // than saturating a float-to-integer cast or silently recording bad telemetry.
                if !mw.is_finite() || mw.abs() > 10_000_000.0 {
                    return Err(FlowError::InvalidPower);
                }
                border
                    .orient(&from, (mw * 1000.0).round() as i64)
                    .map(Quantity::PowerMilliMw)
                    .map_err(|_| FlowError::InvalidPower)
            })
            .transpose()?;
        let id = |s: &str| Id::new(s).map_err(|_| FlowError::InvalidObservation);
        let observation = Observation {
            series: SeriesKey {
                provider: match ctx.origin {
                    Origin::Provider => id(self.provider)?,
                    Origin::Synthetic => id(&format!("synthetic:{}", self.provider))?,
                },
                upstream_series: id(self.series)?,
                metric: Metric::ActualPhysicalFlow(border),
                resolution_seconds: self.step,
            },
            interval: Interval::new(start, end).map_err(|_| FlowError::InvalidTimestamp)?,
            quality: if value.is_none() {
                Quality::Missing
            } else {
                self.quality
            },
            quantity: value,
            provenance: Provenance {
                origin: ctx.origin,
                rights_version: ctx.rights_version.clone(),
                first_seen: ctx.first_seen,
                published_at: None,
                adapter_version: id("v1")?,
                source_revision: None,
            },
        };
        observation
            .validate()
            .map_err(|_| FlowError::InvalidObservation)?;
        Ok(observation)
    }
}

/// Reconcile a single fetch window before storage, including multiple pages read
/// under the same context. Across later successful fetches, actual corrections
/// are the store's business. Within one unordered payload we cannot infer which
/// conflicting reading is newer. Do not mix providers or observation origins.
pub fn reconcile_window(rows: Vec<Observation>) -> Result<Vec<Observation>, FlowError> {
    let mut seen = HashMap::new();
    let mut unique: Vec<Observation> = Vec::new();
    for row in rows {
        let Metric::ActualPhysicalFlow(border) = &row.series.metric else {
            return Err(FlowError::InvalidObservation);
        };
        let key = (
            row.series.provider.clone(),
            row.series.upstream_series.clone(),
            border.clone(),
            row.series.resolution_seconds,
            row.interval.start(),
        );
        if let Some(&i) = seen.get(&key) {
            if unique[i] != row {
                return Err(FlowError::ConflictingObservation);
            }
        } else {
            seen.insert(key, unique.len());
            unique.push(row);
        }
    }
    Ok(unique)
}
