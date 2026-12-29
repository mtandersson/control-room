//! Reviewed, exact source-specific permanent omissions, not observations.
//!
//! Entries require a primary provider notice, matching source/border/native
//! period, and a successfully parsed authorized fetch. Never use this registry
//! to infer a gap from timeout, retry exhaustion or an empty unknown window.
use crate::{
    domain::{Interval, Observation, SeriesKey},
    sources::pilot::Pilot,
};
use chrono::{DateTime, TimeDelta, TimeZone, Utc};
use std::collections::BTreeSet;
use thiserror::Error;

/// Independently reviewed provider notice, not an operator-supplied waiver.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GapNotice {
    EnerginetDstOctober2026,
}
impl GapNotice {
    pub fn id(self) -> &'static str {
        match self {
            Self::EnerginetDstOctober2026 => "energinet-dst-2026-10-25-utc-v1",
        }
    }

    pub fn evidence_url(self) -> &'static str {
        match self {
            Self::EnerginetDstOctober2026 => {
                "https://api.energidataservice.dk/meta/dataset/ElectricityProdex5MinRealtime"
            }
        }
    }

    pub fn reviewed_on(self) -> &'static str {
        match self {
            Self::EnerginetDstOctober2026 => "2026-12-29",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::EnerginetDstOctober2026 => {
                "Provider documents missing records during the UTC hour 2026-10-25 00:00–01:00 and states they will not be backfilled."
            }
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        (id == Self::EnerginetDstOctober2026.id()).then_some(Self::EnerginetDstOctober2026)
    }

    fn key(self) -> SeriesKey {
        match self {
            Self::EnerginetDstOctober2026 => Pilot::EnerginetDk2Se4.key(),
        }
    }

    fn bounds(self) -> Interval {
        match self {
            Self::EnerginetDstOctober2026 => Interval::new(
                Utc.with_ymd_and_hms(2026, 10, 25, 0, 0, 0)
                    .single()
                    .unwrap(),
                Utc.with_ymd_and_hms(2026, 10, 25, 1, 0, 0)
                    .single()
                    .unwrap(),
            )
            .unwrap(),
        }
    }
}

/// A disposition covers exactly one absent native period. It represents
/// documentary evidence of a source omission, not a reported null, zero,
/// estimated quantity or provider measurement. Fields are not publicly forgeable.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DocumentedGap {
    notice: GapNotice,
    interval: Interval,
}
impl DocumentedGap {
    pub fn for_interval(key: &SeriesKey, interval: Interval) -> Option<Self> {
        let notice = GapNotice::EnerginetDstOctober2026;
        let bounds = notice.bounds();
        let step = i64::from(key.resolution_seconds.get());
        if notice.key() != *key
            || interval.seconds() != step
            || interval.start().timestamp().rem_euclid(step) != 0
            || interval.start() < bounds.start()
            || interval.end() > bounds.end()
        {
            return None;
        }
        Some(Self { notice, interval })
    }
    pub fn notice(self) -> GapNotice {
        self.notice
    }
    pub fn interval(self) -> Interval {
        self.interval
    }
    pub fn covers(self, key: &SeriesKey) -> bool {
        Self::for_interval(key, self.interval) == Some(self)
    }
}

#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
#[error("window contains an unknown omission or inconsistent native intervals")]
pub struct UnknownGap;

/// A successful, already bounded and schema-validated fetch can acknowledge
/// each explicitly documented absent native period. Return no partial disposition
/// list if *any* other period is missing. Keep genuine rows, including explicit
/// provider nulls, in the observations list; never replace one with a disposition.
pub fn dispositions_for_window(
    key: &SeriesKey,
    window: Interval,
    rows: &[Observation],
) -> Result<Vec<DocumentedGap>, UnknownGap> {
    let step = i64::from(key.resolution_seconds.get());
    if window.seconds() > 86_400
        || window.start().timestamp().rem_euclid(step) != 0
        || window.seconds().rem_euclid(step) != 0
    {
        return Err(UnknownGap);
    }
    let mut present: BTreeSet<DateTime<Utc>> = BTreeSet::new();
    for row in rows {
        if row.series != *key
            || row.validate().is_err()
            || row.interval.start().timestamp().rem_euclid(step) != 0
            || row.interval.start() < window.start()
            || row.interval.end() > window.end()
            || !present.insert(row.interval.start())
        {
            return Err(UnknownGap);
        }
    }
    let mut dispositions = Vec::new();
    let mut start = window.start();
    while start < window.end() {
        let end = start
            .checked_add_signed(TimeDelta::seconds(step))
            .ok_or(UnknownGap)?;
        if !present.contains(&start) {
            let interval = Interval::new(start, end).map_err(|_| UnknownGap)?;
            dispositions.push(DocumentedGap::for_interval(key, interval).ok_or(UnknownGap)?);
        }
        start = end;
    }
    Ok(dispositions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Id, Origin, Provenance, Quality, Quantity};
    fn utc(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }
    fn interval(a: &str, b: &str) -> Interval {
        Interval::new(utc(a), utc(b)).unwrap()
    }
    fn key() -> SeriesKey {
        Pilot::EnerginetDk2Se4.key()
    }
    fn row(key: SeriesKey, interval: Interval, value: Option<i64>) -> Observation {
        Observation {
            series: key,
            interval,
            quantity: value.map(Quantity::PowerMilliMw),
            quality: if value.is_some() {
                Quality::Preliminary
            } else {
                Quality::Missing
            },
            provenance: Provenance {
                origin: Origin::Provider,
                adapter_version: Id::new("test-only").unwrap(),
                rights_version: Id::new("test-only").unwrap(),
                source_revision: None,
                published_at: None,
                first_seen: utc("2026-12-29T00:00:00Z"),
            },
        }
    }
    #[test]
    fn exact_provider_notice_covers_twelve_native_periods_and_nothing_else() {
        let key = key();
        let hour = interval("2026-10-25T00:00:00Z", "2026-10-25T01:00:00Z");
        let gaps = dispositions_for_window(&key, hour, &[]).unwrap();
        assert_eq!(gaps.len(), 12);
        assert!(gaps.iter().all(|gap| gap.covers(&key)));
        assert_eq!(gaps[0].interval().start(), hour.start());
        assert_eq!(gaps[11].interval().end(), hour.end());
        assert!(dispositions_for_window(&Pilot::SvkDk2Se4.key(), hour, &[]).is_err());
        assert!(
            dispositions_for_window(
                &key,
                interval("2026-10-25T00:00:00Z", "2026-10-25T01:05:00Z"),
                &[]
            )
            .is_err()
        );
        assert!(
            dispositions_for_window(
                &key,
                interval("2026-10-24T23:55:00Z", "2026-10-25T01:00:00Z"),
                &[]
            )
            .is_err()
        );
        assert!(
            DocumentedGap::for_interval(
                &key,
                interval("2026-10-25T00:01:00Z", "2026-10-25T00:06:00Z")
            )
            .is_none()
        );
    }
    #[test]
    fn real_rows_and_provider_nulls_take_precedence_and_unknown_tail_aborts() {
        let key = key();
        let mixed = interval("2026-10-25T00:00:00Z", "2026-10-25T01:05:00Z");
        let actual = row(
            key.clone(),
            interval("2026-10-25T00:05:00Z", "2026-10-25T00:10:00Z"),
            Some(121_000),
        );
        let provider_null = row(
            key.clone(),
            interval("2026-10-25T00:10:00Z", "2026-10-25T00:15:00Z"),
            None,
        );
        let final_period = row(
            key.clone(),
            interval("2026-10-25T01:00:00Z", "2026-10-25T01:05:00Z"),
            Some(0),
        );
        assert!(
            dispositions_for_window(&key, mixed, &[actual.clone(), provider_null.clone()]).is_err()
        );
        let gaps = dispositions_for_window(
            &key,
            mixed,
            &[actual.clone(), provider_null.clone(), final_period],
        )
        .unwrap();
        assert_eq!(gaps.len(), 10);
        assert!(
            !gaps
                .iter()
                .any(|g| g.interval() == actual.interval || g.interval() == provider_null.interval)
        );
    }
}
