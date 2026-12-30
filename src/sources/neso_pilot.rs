//! Exact typed NESO named-link import (#70), also used by the explicitly
//! opted-in rolling-day scheduler. No automatic registration here.
use super::neso::{self, Dataset, Link, NesoError, NesoTransport, Source};
use crate::{
    domain::{
        BorderId, Id, Metric, NamedLink, Observation, Origin, Provenance, Quantity, SeriesKey,
        ZoneId,
    },
    rights::NESO_RIGHTS_VERSION,
    store::{Checkpoint, ProviderPurpose, Store},
};
use chrono::{DateTime, Datelike, Months, NaiveDate, Utc};
use chrono_tz::Europe::London;
use std::num::NonZeroU32;
use thiserror::Error;

/// Only four independently mapped link identities; no other parser-supported
/// connection is eligible for this first pilot. Each product remains separate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PilotLink {
    Nemo,
    BritNed,
    NorthSeaLink,
    Viking,
}
impl PilotLink {
    pub const ALL: [Self; 4] = [Self::Nemo, Self::BritNed, Self::NorthSeaLink, Self::Viking];
    pub const fn source_link(self) -> Link {
        match self {
            Self::Nemo => Link::Nemo,
            Self::BritNed => Link::BritNed,
            Self::NorthSeaLink => Link::NorthSeaLink,
            Self::Viking => Link::Viking,
        }
    }
    pub const fn id(self) -> &'static str {
        match self {
            Self::Nemo => "nemo-link",
            Self::BritNed => "britned",
            Self::NorthSeaLink => "north-sea-link",
            Self::Viking => "viking-link",
        }
    }
    const fn neighbour(self) -> &'static str {
        match self {
            Self::Nemo => "BE",
            Self::BritNed => "NL",
            Self::NorthSeaLink => "NO2",
            Self::Viking => "DK1",
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesoPilot {
    pub dataset: Dataset,
    pub link: PilotLink,
}
impl NesoPilot {
    pub const ALL: [Self; 8] = [
        Self {
            dataset: Dataset::Archive2026,
            link: PilotLink::Nemo,
        },
        Self {
            dataset: Dataset::Archive2026,
            link: PilotLink::BritNed,
        },
        Self {
            dataset: Dataset::Archive2026,
            link: PilotLink::NorthSeaLink,
        },
        Self {
            dataset: Dataset::Archive2026,
            link: PilotLink::Viking,
        },
        Self {
            dataset: Dataset::Daily,
            link: PilotLink::Nemo,
        },
        Self {
            dataset: Dataset::Daily,
            link: PilotLink::BritNed,
        },
        Self {
            dataset: Dataset::Daily,
            link: PilotLink::NorthSeaLink,
        },
        Self {
            dataset: Dataset::Daily,
            link: PilotLink::Viking,
        },
    ];
    pub const fn product_id(self) -> &'static str {
        match self.dataset {
            Dataset::Archive2026 => "neso-archive2026",
            Dataset::Daily => "neso-daily",
        }
    }
    pub fn catalog_id(self) -> String {
        format!("{}-{}", self.product_id(), self.link.id())
    }
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|pilot| pilot.catalog_id() == id)
    }
    pub const fn source(self) -> Source {
        Source {
            dataset: self.dataset,
            link: self.link.source_link(),
        }
    }
    pub fn key(self) -> SeriesKey {
        let gb = ZoneId::new("GB").unwrap();
        let neighbour = ZoneId::new(self.link.neighbour()).unwrap();
        let border = BorderId::new(gb.clone(), neighbour).unwrap();
        let link = NamedLink::new(Id::new(self.link.id()).unwrap(), border, gb).unwrap();
        SeriesKey {
            provider: Id::new("neso").unwrap(),
            upstream_series: Id::new(self.source().series_id()).unwrap(),
            metric: Metric::ActualNamedLinkFlow(link),
            resolution_seconds: NonZeroU32::new(1800).unwrap(),
        }
    }
    pub fn stream(self) -> Id {
        Id::new(format!("neso-oneoff:{}", self.source().series_id())).unwrap()
    }
    pub fn scheduled_stream(self) -> Id {
        Id::new(format!("neso-scheduled:{}", self.source().series_id())).unwrap()
    }
    pub fn stream_for(self, purpose: ProviderPurpose) -> Id {
        match purpose {
            ProviderPurpose::OneOff => self.stream(),
            ProviderPurpose::Scheduled => self.scheduled_stream(),
        }
    }
    pub fn settlement_day(
        self,
        date: NaiveDate,
    ) -> Result<crate::domain::Interval, NesoImportError> {
        Ok(neso::settlement_day(self.source(), date)?.0)
    }
}

#[derive(Debug, Error)]
pub enum NesoImportError {
    #[error("NESO import is unavailable")]
    Unavailable,
    #[error("NESO import date is outside reviewed complete-day scope")]
    Day,
    #[error("NESO import requires a complete reported native day")]
    Incomplete,
    #[error("NESO returned an invalid named-link observation")]
    Observation,
    #[error(transparent)]
    Source(#[from] NesoError),
}

/// Pure date policy, using the current London calendar rather than UTC date
/// or a fixed day-count approximation. The rolling product has only a
/// documented previous-month/current-month range. The unresolved October
/// notice is a conservative pilot exclusion, not proof of missing values.
pub(crate) fn validated_day(
    pilot: NesoPilot,
    date: NaiveDate,
    now: DateTime<Utc>,
) -> Result<crate::domain::Interval, NesoImportError> {
    let (day, _) = neso::settlement_day(pilot.source(), date)?;
    if day.end() > now {
        return Err(NesoImportError::Day);
    }
    if pilot.dataset == Dataset::Daily {
        let today = now.with_timezone(&London).date_naive();
        let earliest = today
            .with_day(1)
            .and_then(|first| first.checked_sub_months(Months::new(1)))
            .ok_or(NesoImportError::Day)?;
        let unresolved_start = NaiveDate::from_ymd_opt(2026, 10, 3).unwrap();
        let unresolved_end = NaiveDate::from_ymd_opt(2026, 10, 13).unwrap();
        if date < earliest || (unresolved_start..=unresolved_end).contains(&date) {
            return Err(NesoImportError::Day);
        }
    }
    Ok(day)
}

/// Validate the explicit CLI selection before any local file creation or
/// network access. Current time is not a user-provided parameter.
pub fn validate_import_date(pilot: NesoPilot, date: NaiveDate) -> Result<(), NesoImportError> {
    validated_day(pilot, date, Utc::now()).map(|_| ())
}

/// Explicit manual network importer. Constructs a fresh private transport only
/// after the actual SQLite writer and current typed ingest/retain policy check.
/// The same authority and date policy are rechecked after each rate wait and
/// before retention. No automatic request occurs at startup or in tests.
pub async fn import_live_day(
    store: &Store,
    pilot: NesoPilot,
    date: NaiveDate,
) -> Result<usize, NesoImportError> {
    import_live_day_for(store, pilot, date, ProviderPurpose::OneOff).await
}

/// The rolling-day scheduler uses the same fixed transport and exact gate,
/// with a separate durable scheduled cursor. Archive remains manual-only.
pub(crate) async fn import_live_day_for(
    store: &Store,
    pilot: NesoPilot,
    date: NaiveDate,
    purpose: ProviderPurpose,
) -> Result<usize, NesoImportError> {
    if purpose == ProviderPurpose::Scheduled && pilot.dataset != Dataset::Daily {
        return Err(NesoImportError::Day);
    }
    let key = pilot.key();
    store
        .authorize_import(&key.provider, std::slice::from_ref(&key))
        .map_err(|_| NesoImportError::Unavailable)?;
    validate_import_date(pilot, date)?;
    let transport = neso::FixedClient::new(pilot.source(), date)?;
    import_day_for(&transport, store, pilot, date, purpose, Utc::now).await
}

/// One exact complete London settlement day. The Store's canonical typed
/// rights and retention authority is the only acquisition gate: no registry
/// argument or separate entitlement supplied by a caller. The transport is
/// injectable for invented fixtures. The manual real client above is separate.
/// Nothing here activates a scheduler or exposes a public API.
pub async fn import_day(
    transport: &impl NesoTransport,
    store: &Store,
    pilot: NesoPilot,
    date: NaiveDate,
) -> Result<usize, NesoImportError> {
    import_day_with_clock(transport, store, pilot, date, Utc::now).await
}

// Private clock injection for deterministic policy-only tests; the public
// import entrypoint always supplies real current UTC, never an operator's
// historic knowledge timestamp or a trusted provider payload timestamp.
async fn import_day_with_clock(
    transport: &impl NesoTransport,
    store: &Store,
    pilot: NesoPilot,
    date: NaiveDate,
    now: impl Fn() -> DateTime<Utc>,
) -> Result<usize, NesoImportError> {
    import_day_for(transport, store, pilot, date, ProviderPurpose::OneOff, now).await
}

async fn import_day_for(
    transport: &impl NesoTransport,
    store: &Store,
    pilot: NesoPilot,
    date: NaiveDate,
    purpose: ProviderPurpose,
    now: impl Fn() -> DateTime<Utc>,
) -> Result<usize, NesoImportError> {
    let key = pilot.key();
    let keys = std::slice::from_ref(&key);
    let authorize = || {
        store
            .authorize_import(&key.provider, keys)
            .map_err(|_| NesoError::Unavailable)
    };
    authorize().map_err(|_| NesoImportError::Unavailable)?;
    let source = pilot.source();
    if purpose == ProviderPurpose::Scheduled && pilot.dataset != Dataset::Daily {
        return Err(NesoImportError::Day);
    }
    let day = validated_day(pilot, date, now())?;
    if purpose == ProviderPurpose::Scheduled {
        let checkpoint = store
            .provider_checkpoint(&key.provider, &pilot.scheduled_stream(), purpose, keys)
            .await
            .map_err(|_| NesoImportError::Unavailable)?;
        if checkpoint.is_some_and(|through| day.start() > through) {
            return Err(NesoImportError::Day);
        }
    }
    let gate = || {
        authorize()?;
        validated_day(pilot, date, now()).map_err(|_| NesoError::Time)?;
        Ok(())
    };
    let parsed = neso::fetch_day_with_gate(transport, source, date, &gate).await?;
    if parsed.source != source || parsed.day != day || !parsed.complete() {
        return Err(NesoImportError::Incomplete);
    }
    let Metric::ActualNamedLinkFlow(link) = &key.metric else {
        unreachable!()
    };
    let from = ZoneId::new(pilot.link.neighbour()).unwrap();
    let mut rows = Vec::with_capacity(parsed.rows().len());
    for r in parsed.rows() {
        if r.source != source {
            return Err(NesoImportError::Observation);
        }
        let quantity = match r.quantity {
            None => None,
            Some(Quantity::PowerMilliMw(mw)) => Some(Quantity::PowerMilliMw(
                link.border()
                    .orient(&from, mw)
                    .map_err(|_| NesoImportError::Observation)?,
            )),
            _ => return Err(NesoImportError::Observation),
        };
        let o = Observation {
            series: key.clone(),
            interval: r.interval,
            quantity,
            quality: r.quality,
            provenance: Provenance {
                origin: Origin::Provider,
                adapter_version: Id::new("neso-named-link-v1").unwrap(),
                rights_version: Id::new(NESO_RIGHTS_VERSION).unwrap(),
                source_revision: None,
                published_at: None,
                first_seen: parsed.first_seen,
            },
        };
        o.validate().map_err(|_| NesoImportError::Observation)?;
        rows.push(o);
    }
    // Complete actual reports (including explicit nulls) and the matching
    // purpose-specific checkpoint commit together. The Store rejects skipped
    // intervals atomically for scheduled writes.
    gate()?;
    store
        .ingest_provider_window(
            &Checkpoint {
                provider: key.provider.clone(),
                origin: Origin::Provider,
                stream: pilot.stream_for(purpose),
                through: day.end(),
            },
            purpose,
            keys,
            day,
            &rows,
        )
        .await
        .map_err(|_| NesoImportError::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::super::neso::tests::{bytes, package, page, record};
    use super::*;
    use crate::{
        domain::Quality,
        rights::{
            AudiencePolicy, Credit, Permissions, Registry, ReviewedGrant, RightsKey, series_scope,
        },
        sources::neso::{Phase, Request},
        store::ProviderPurpose,
    };
    use serde_json::{Value, json};
    use std::{path::Path, sync::Mutex};
    fn date(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }
    fn pilot(dataset: Dataset, link: PilotLink) -> NesoPilot {
        NesoPilot { dataset, link }
    }
    // Test-only, non-expiring invented-fixture grants; not the production
    // reviewed policy. No real data or license activation in tests.
    fn registry(pilots: &[NesoPilot], permissions: Permissions) -> Registry<'static> {
        let grants = pilots
            .iter()
            .map(|p| {
                let key = p.key();
                let series = Box::leak(key.upstream_series.as_str().to_owned().into_boxed_str());
                let scope = Box::leak(series_scope(&key).into_boxed_str());
                ReviewedGrant {
                    key: RightsKey {
                        provider: "neso",
                        series,
                        scope,
                    },
                    audience: AudiencePolicy::Public,
                    permissions,
                    credit: Credit {
                        attribution: "Invented integration test only",
                        source: "https://example.test/fixture",
                        terms: "https://example.test/test-only",
                    },
                    evidence: "fixture",
                    reviewed_at: 0,
                    review_expires_at: i64::MAX,
                }
            })
            .collect::<Vec<_>>();
        Registry::new(Box::leak(grants.into_boxed_slice()))
    }
    const TEST: Permissions = Permissions {
        ingest: true,
        retain: true,
        display: true,
        export: true,
        derive: false,
    };
    struct Mock {
        calls: Mutex<Vec<Phase>>,
        replies: [Vec<u8>; 3],
    }
    impl NesoTransport for Mock {
        async fn get(&self, request: &Request) -> Result<Vec<u8>, NesoError> {
            let mut c = self.calls.lock().unwrap();
            let reply = self
                .replies
                .get(c.len())
                .ok_or(NesoError::Response)?
                .clone();
            c.push(request.phase());
            Ok(reply)
        }
    }
    fn mock(p: NesoPilot, d: NaiveDate, complete: bool) -> Mock {
        let s = p.source();
        let (_, count) = neso::settlement_day(s, d).unwrap();
        let n = if complete { count } else { count - 1 };
        let records = (1..=n)
            .map(|p| {
                record(
                    s,
                    d,
                    p,
                    match p {
                        1 => json!(543),
                        2 => json!(-321),
                        3 => json!(0),
                        4 => Value::Null,
                        _ => json!(5),
                    },
                )
            })
            .collect();
        Mock {
            calls: Mutex::new(vec![]),
            replies: [
                bytes(package(s)),
                bytes(page(s, vec![])),
                bytes(page(s, records)),
            ],
        }
    }
    async fn assert_no_data(store: &Store, p: NesoPilot, d: NaiveDate) {
        let k = p.key();
        let (day, _) = neso::settlement_day(p.source(), d).unwrap();
        assert!(store.at(&k, day.start(), None).await.unwrap().is_none());
        assert!(
            store
                .provider_checkpoint(
                    &k.provider,
                    &p.stream(),
                    ProviderPurpose::OneOff,
                    std::slice::from_ref(&k)
                )
                .await
                .unwrap()
                .is_none()
        );
    }
    #[tokio::test]
    async fn all_pilot_days_commit_exact_canonical_signed_link_and_distinct_receipt() {
        let db = tempfile::tempdir().unwrap();
        let path = db.path().join("fixture.sqlite");
        let store = Store::open_with_registry(&path, registry(&NesoPilot::ALL, TEST))
            .await
            .unwrap();
        for p in NesoPilot::ALL {
            // Exercise both DST bounds (46/50 elapsed periods); products remain separate.
            let d = if p.dataset == Dataset::Archive2026 {
                date("2026-03-29")
            } else {
                date("2026-10-25")
            };
            let (day, count) = neso::settlement_day(p.source(), d).unwrap();
            let m = mock(p, d, true);
            let before = Utc::now();
            assert_eq!(
                import_day_with_clock(&m, &store, p, d, || day.end() + chrono::TimeDelta::days(5))
                    .await
                    .unwrap(),
                count
            );
            assert_eq!(
                *m.calls.lock().unwrap(),
                [Phase::Package, Phase::Schema, Phase::Records]
            );
            let k = p.key();
            let sign = if matches!(p.link, PilotLink::Nemo | PilotLink::Viking) {
                1
            } else {
                -1
            };
            for i in 0..4 {
                let at = day.start() + chrono::TimeDelta::minutes(i * 30);
                let stored = store.at(&k, at, None).await.unwrap().unwrap();
                let o = stored.observation;
                let expected = [
                    Some(543 * 1000 * sign),
                    Some(-321 * 1000 * sign),
                    Some(0),
                    None,
                ][i as usize];
                assert_eq!(o.series, k);
                assert_eq!(o.quantity.map(Quantity::scaled), expected);
                assert_eq!(
                    o.quality,
                    if i == 3 {
                        Quality::Missing
                    } else if p.dataset == Dataset::Archive2026 {
                        Quality::Reported
                    } else {
                        Quality::Preliminary
                    }
                );
                assert!(o.provenance.first_seen >= before - chrono::TimeDelta::microseconds(1));
                assert_eq!(o.provenance.published_at, None);
                assert_eq!(o.provenance.source_revision, None);
            }
            assert_eq!(
                store
                    .provider_checkpoint(
                        &k.provider,
                        &p.stream(),
                        ProviderPurpose::OneOff,
                        std::slice::from_ref(&k)
                    )
                    .await
                    .unwrap(),
                Some(day.end())
            );
            assert!(
                store
                    .provider_checkpoint(
                        &k.provider,
                        &p.stream(),
                        ProviderPurpose::Scheduled,
                        std::slice::from_ref(&k)
                    )
                    .await
                    .unwrap()
                    .is_none()
            );
        }
        store.close().await;
    }
    #[tokio::test]
    async fn scheduled_complete_day_atomic_and_manual_cursor_separate() {
        let p = pilot(Dataset::Daily, PilotLink::Nemo);
        let first = date("2026-12-24");
        let second = first.succ_opt().unwrap();
        let third = second.succ_opt().unwrap();
        let (first_day, count) = neso::settlement_day(p.source(), first).unwrap();
        let (second_day, _) = neso::settlement_day(p.source(), second).unwrap();
        let now = || second_day.end() + chrono::TimeDelta::days(5);
        let db = tempfile::tempdir().unwrap();
        let store =
            Store::open_with_registry(db.path().join("fixture.sqlite"), registry(&[p], TEST))
                .await
                .unwrap();
        let k = p.key();
        let keys = std::slice::from_ref(&k);
        let stream = p.scheduled_stream();
        let cp =
            || store.provider_checkpoint(&k.provider, &stream, ProviderPurpose::Scheduled, keys);
        let manual = mock(p, third, true);
        import_day_with_clock(&manual, &store, p, third, now)
            .await
            .unwrap();
        assert_eq!(cp().await.unwrap(), None);
        let incomplete = mock(p, first, false);
        assert!(matches!(
            import_day_for(
                &incomplete,
                &store,
                p,
                first,
                ProviderPurpose::Scheduled,
                now
            )
            .await,
            Err(NesoImportError::Incomplete)
        ));
        assert_eq!(cp().await.unwrap(), None);
        let m = mock(p, first, true);
        assert_eq!(
            import_day_for(&m, &store, p, first, ProviderPurpose::Scheduled, now)
                .await
                .unwrap(),
            count
        );
        assert_eq!(cp().await.unwrap(), Some(first_day.end()));
        // Cannot leap over an unpublished day, even if a later manual import exists.
        let skip = mock(p, third, true);
        assert!(matches!(
            import_day_for(&skip, &store, p, third, ProviderPurpose::Scheduled, now).await,
            Err(NesoImportError::Day)
        ));
        assert!(skip.calls.lock().unwrap().is_empty());
        assert_eq!(cp().await.unwrap(), Some(first_day.end()));
        let missing = mock(p, second, false);
        assert!(matches!(
            import_day_for(&missing, &store, p, second, ProviderPurpose::Scheduled, now).await,
            Err(NesoImportError::Incomplete)
        ));
        assert_eq!(cp().await.unwrap(), Some(first_day.end()));
        let second_complete = mock(p, second, true);
        import_day_for(
            &second_complete,
            &store,
            p,
            second,
            ProviderPurpose::Scheduled,
            now,
        )
        .await
        .unwrap();
        assert_eq!(cp().await.unwrap(), Some(second_day.end()));
        let replay = mock(p, second, true);
        assert_eq!(
            import_day_for(&replay, &store, p, second, ProviderPurpose::Scheduled, now)
                .await
                .unwrap(),
            0
        );
        assert_eq!(cp().await.unwrap(), Some(second_day.end()));
        assert_eq!(
            store
                .provider_checkpoint(&k.provider, &p.stream(), ProviderPurpose::OneOff, keys)
                .await
                .unwrap(),
            Some(neso::settlement_day(p.source(), third).unwrap().0.end())
        );
        store.close().await;
    }

    #[tokio::test]
    async fn overlapping_products_stay_separate_and_require_explicit_read_policy() {
        let archive = pilot(Dataset::Archive2026, PilotLink::Nemo);
        let daily = pilot(Dataset::Daily, PilotLink::Nemo);
        let d = date("2026-03-29");
        let (day, count) = neso::settlement_day(archive.source(), d).unwrap();
        let db = tempfile::tempdir().unwrap();
        let path = db.path().join("fixture.sqlite");
        let ingest = Permissions {
            display: false,
            export: false,
            ..TEST
        };
        let store = Store::open_with_registry(&path, registry(&[archive, daily], ingest))
            .await
            .unwrap();
        let m = mock(archive, d, true);
        assert_eq!(
            import_day_with_clock(&m, &store, archive, d, || day.end()
                + chrono::TimeDelta::days(5))
            .await
            .unwrap(),
            count
        );
        let mut m = mock(daily, d, true);
        let mut response: Value = serde_json::from_slice(&m.replies[2]).unwrap();
        response["result"]["records"][0][daily.source().link.field()] = json!(-432);
        m.replies[2] = bytes(response);
        assert_eq!(
            import_day_with_clock(&m, &store, daily, d, || day.end()
                + chrono::TimeDelta::days(5))
            .await
            .unwrap(),
            count
        );
        assert!(
            store
                .at(&archive.key(), day.start(), None)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            store
                .at(&daily.key(), day.start(), None)
                .await
                .unwrap()
                .is_none()
        );
        store.close().await;
        let read = Permissions {
            ingest: false,
            ..TEST
        };
        let reader = Store::open_read_only_with_registry(&path, registry(&[archive, daily], read))
            .await
            .unwrap();
        for (p, value) in [(archive, 543_000), (daily, -432_000)] {
            let row = reader
                .at(&p.key(), day.start(), None)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                row.observation.quantity,
                Some(Quantity::PowerMilliMw(value))
            );
            let m = mock(p, d, true);
            assert!(matches!(
                import_day(&m, &reader, p, d).await,
                Err(NesoImportError::Unavailable)
            ));
            assert!(m.calls.lock().unwrap().is_empty());
        }
        reader.close().await;
    }
    #[tokio::test]
    async fn denied_product_and_readonly_with_grant_never_request() {
        let p = pilot(Dataset::Archive2026, PilotLink::Nemo);
        let d = date("2026-03-29");
        let db = tempfile::tempdir().unwrap();
        let path = db.path().join("fixture.sqlite");
        let matching = registry(&[p], TEST);
        let writer = Store::open_with_registry(&path, matching).await.unwrap();
        let other = pilot(Dataset::Daily, PilotLink::Nemo);
        let m = mock(other, d, true);
        assert!(matches!(
            import_day(&m, &writer, other, d).await,
            Err(NesoImportError::Unavailable)
        ));
        assert!(m.calls.lock().unwrap().is_empty());
        writer.close().await;
        let reader = Store::open_read_only_with_registry(&path, matching)
            .await
            .unwrap();
        let m = mock(p, d, true);
        assert!(matches!(
            import_day(&m, &reader, p, d).await,
            Err(NesoImportError::Unavailable)
        ));
        assert!(m.calls.lock().unwrap().is_empty());
        assert_no_data(&reader, p, d).await;
        reader.close().await;
    }
    #[tokio::test]
    async fn incomplete_and_metadata_mismatch_leave_no_rows_or_cursor() {
        let p = pilot(Dataset::Archive2026, PilotLink::Nemo);
        let d = date("2026-03-29");
        let db = tempfile::tempdir().unwrap();
        let store =
            Store::open_with_registry(db.path().join("fixture.sqlite"), registry(&[p], TEST))
                .await
                .unwrap();
        let partial = mock(p, d, false);
        assert!(matches!(
            import_day(&partial, &store, p, d).await,
            Err(NesoImportError::Incomplete)
        ));
        assert_no_data(&store, p, d).await;
        let mut bad = mock(p, d, true);
        let mut meta = package(p.source());
        meta["result"]["license_id"] = json!("other");
        bad.replies[0] = bytes(meta);
        assert!(matches!(
            import_day(&bad, &store, p, d).await,
            Err(NesoImportError::Source(NesoError::Metadata))
        ));
        assert_eq!(*bad.calls.lock().unwrap(), [Phase::Package]);
        assert_no_data(&store, p, d).await;
        let mut bad = mock(p, d, true);
        let mut schema = page(p.source(), vec![]);
        schema["result"]["fields"][4]["info"]["unit"] = json!("MWh");
        bad.replies[1] = bytes(schema);
        assert!(matches!(
            import_day(&bad, &store, p, d).await,
            Err(NesoImportError::Source(NesoError::Metadata))
        ));
        assert_eq!(*bad.calls.lock().unwrap(), [Phase::Package, Phase::Schema]);
        assert_no_data(&store, p, d).await;
        store.close().await;
    }
    #[tokio::test]
    async fn current_local_day_denied_before_transport() {
        let p = pilot(Dataset::Daily, PilotLink::Nemo);
        let d = Utc::now()
            .with_timezone(&chrono_tz::Europe::London)
            .date_naive();
        let db = tempfile::tempdir().unwrap();
        let store =
            Store::open_with_registry(db.path().join("fixture.sqlite"), registry(&[p], TEST))
                .await
                .unwrap();
        let m = mock(p, d, true);
        assert!(matches!(
            import_day(&m, &store, p, d).await,
            Err(NesoImportError::Day)
        ));
        assert!(m.calls.lock().unwrap().is_empty());
        store.close().await;
    }
    #[tokio::test]
    async fn rolling_month_and_unresolved_notice_rejected_before_mock() {
        let p = pilot(Dataset::Daily, PilotLink::Nemo);
        let db = tempfile::tempdir().unwrap();
        let store =
            Store::open_with_registry(db.path().join("fixture.sqlite"), registry(&[p], TEST))
                .await
                .unwrap();
        for (requested, reference) in [
            ("2026-09-30", "2026-11-02T00:00:00Z"),
            ("2026-10-03", "2026-10-20T00:00:00Z"),
            ("2026-10-13", "2026-11-01T00:00:00Z"),
            ("2026-11-02", "2026-11-02T12:00:00Z"),
            ("2026-11-04", "2026-11-02T12:00:00Z"),
        ] {
            let d = date(requested);
            let now: DateTime<Utc> = reference.parse().unwrap();
            let m = mock(p, d, true);
            assert!(matches!(
                import_day_with_clock(&m, &store, p, d, || now).await,
                Err(NesoImportError::Day)
            ));
            assert!(m.calls.lock().unwrap().is_empty());
            assert_no_data(&store, p, d).await;
        }
        // Calendar-based earliest and exclusive notice bounds, including
        // London month turnover one hour before UTC in BST.
        for (d, reference) in [
            ("2026-10-01", "2026-11-02T00:00:00Z"),
            ("2026-10-02", "2026-10-20T00:00:00Z"),
            ("2026-10-14", "2026-11-01T00:00:00Z"),
            ("2026-07-01", "2026-08-01T00:00:00Z"),
            ("2026-12-01", "2027-01-03T00:00:00Z"),
        ] {
            assert!(validated_day(p, date(d), reference.parse().unwrap()).is_ok());
        }
        assert!(
            validated_day(
                p,
                date("2026-06-30"),
                "2026-07-31T23:15:00Z".parse().unwrap()
            )
            .is_err()
        );
        store.close().await;
    }
    #[tokio::test]
    async fn unrelated_sqlite_file_refused_before_any_mock_call() {
        use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
        let p = pilot(Dataset::Archive2026, PilotLink::Nemo);
        let d = date("2026-03-29");
        let db = tempfile::tempdir().unwrap();
        let path = db.path().join("unrelated.sqlite");
        let mut conn = SqliteConnection::connect_with(
            &SqliteConnectOptions::new()
                .filename(&path)
                .create_if_missing(true),
        )
        .await
        .unwrap();
        sqlx::query("CREATE TABLE unrelated(a INTEGER)")
            .execute(&mut conn)
            .await
            .unwrap();
        sqlx::query("PRAGMA user_version=3")
            .execute(&mut conn)
            .await
            .unwrap();
        conn.close().await.unwrap();
        let before = std::fs::read(&path).unwrap();
        let m = mock(p, d, true);
        async fn attempt(
            path: &Path,
            p: NesoPilot,
            d: NaiveDate,
            m: &Mock,
        ) -> Result<(), NesoImportError> {
            let store = Store::open_with_registry(path, registry(&[p], TEST))
                .await
                .map_err(|_| NesoImportError::Unavailable)?;
            let result = import_day(m, &store, p, d).await;
            store.close().await;
            result.map(|_| ())
        }
        assert!(matches!(
            attempt(&path, p, d, &m).await,
            Err(NesoImportError::Unavailable)
        ));
        assert!(m.calls.lock().unwrap().is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert!(!path.with_extension("sqlite-wal").exists());
        assert!(!path.with_extension("sqlite-shm").exists());
    }
}
