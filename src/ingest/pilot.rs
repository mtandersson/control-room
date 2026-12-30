//! Explicit per-pilot scheduled ingestion bridge with shared provider budgets.
//!
//! Only the reviewed fixed-source client can retrieve data. The demo remains
//! independently synthetic; public persisted read routes need a separate opt-in.
use super::{
    Clock, FetchWindow, JobError, JobExecutor, Schedule, StopReason, SystemClock, WindowPlanner,
    run_job,
};
use crate::{
    domain::Id,
    sources::pilot::{ImportError, Pilot, PilotClient, Purpose},
    store::Store,
};
use chrono::{DateTime, TimeDelta, Utc};
use std::{num::NonZeroU32, sync::Arc, time::Duration};
use thiserror::Error;
use tokio::{
    sync::{Mutex, Semaphore, watch},
    time::Instant,
};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ScheduledError {
    #[error("invalid scheduler start or historical gap exceeds the seven-day pilot limit")]
    Window,
    #[error("scheduled source or local retention not authorised or available")]
    Unavailable,
}

#[derive(Clone, Copy)]
struct Cadence {
    interval: Duration,
    timeout: Duration,
    retry_min: Duration,
    retry_cap: Duration,
    publication_lag: TimeDelta,
    lookback_periods: u32,
    max_periods: NonZeroU32,
}
impl Cadence {
    fn for_pilot(pilot: Pilot) -> Self {
        match pilot {
            Pilot::SvkSe3Se4 | Pilot::SvkDk2Se4 => Self {
                interval: Duration::from_secs(43_200),
                timeout: Duration::from_secs(30),
                retry_min: Duration::from_secs(3_600),
                retry_cap: Duration::from_secs(86_400),
                publication_lag: TimeDelta::days(1),
                lookback_periods: 4, // one hour of corrections
                max_periods: NonZeroU32::new(96).unwrap(),
            },
            Pilot::EnerginetDk2Se4 => Self {
                interval: Duration::from_secs(300),
                timeout: Duration::from_secs(30),
                retry_min: Duration::from_secs(300),
                retry_cap: Duration::from_secs(3_600),
                publication_lag: TimeDelta::minutes(15),
                lookback_periods: 3,
                max_periods: NonZeroU32::new(12).unwrap(),
            },
        }
    }
    fn horizon(self, now: DateTime<Utc>) -> DateTime<Utc> {
        now.checked_sub_signed(self.publication_lag).unwrap_or(now)
    }
    fn schedule(self) -> Schedule {
        Schedule::new(self.interval, self.timeout, self.retry_min, self.retry_cap)
            .expect("static valid cadence")
    }
    fn planner(self, pilot: Pilot, start: DateTime<Utc>) -> Result<WindowPlanner, ScheduledError> {
        let key = pilot.key();
        WindowPlanner::new(
            key.provider,
            pilot.stream(Purpose::Scheduled),
            start,
            key.resolution_seconds,
            self.lookback_periods,
            self.max_periods,
        )
        .map_err(|_| ScheduledError::Window)
    }
    /// Initial collection is recent and bounded. For daily-published Svk,
    /// start with the previous complete UTC day before the publication horizon;
    /// do not deliberately ask for a partially published delivery day first.
    /// For five-minute Energinet, begin with a small recent complete window.
    /// A persisted cursor is always authoritative, even when it is old.
    fn recent_start(
        self,
        pilot: Pilot,
        checkpoint: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Result<DateTime<Utc>, ScheduledError> {
        let grid = i64::from(pilot.key().resolution_seconds.get());
        let horizon = self.horizon(now).timestamp();
        let fresh = match pilot {
            Pilot::SvkSe3Se4 | Pilot::SvkDk2Se4 => horizon.div_euclid(86_400) * 86_400 - 86_400,
            Pilot::EnerginetDk2Se4 => horizon.div_euclid(grid) * grid - 45 * 60,
        };
        let start = if let Some(cursor) = checkpoint {
            // Preserve correction overlap without replacing an old cursor with
            // a new default. WindowPlanner never moves it backwards.
            fresh.min(
                cursor
                    .timestamp()
                    .checked_sub(i64::from(self.lookback_periods) * grid)
                    .ok_or(ScheduledError::Window)?,
            )
        } else {
            fresh
        };
        let start = DateTime::from_timestamp(start, 0).ok_or(ScheduledError::Window)?;
        self.validate_start(start, checkpoint, now)?;
        self.planner(pilot, start)?;
        Ok(start)
    }
    fn validate_start(
        self,
        start: DateTime<Utc>,
        checkpoint: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Result<(), ScheduledError> {
        let horizon = self.horizon(now);
        let cursor = checkpoint.unwrap_or(start);
        if cursor < start || start > horizon || horizon - cursor > TimeDelta::days(7) {
            return Err(ScheduledError::Window);
        }
        Ok(())
    }
}

/// Shared per-provider budget. A single held guard serializes requests on the
/// same account; a retry-after blocks every stream without holding the global
/// slot while sleeping. Conservative spacing is not an asserted provider quota.
pub struct ProviderBudget {
    provider: Id,
    minimum_spacing: Duration,
    next: Mutex<Option<Instant>>,
}
impl ProviderBudget {
    pub fn new(pilot: Pilot) -> Self {
        Self {
            provider: pilot.key().provider,
            minimum_spacing: Duration::from_secs(5),
            next: Mutex::new(Some(Instant::now())),
        }
    }

    async fn run<T>(
        &self,
        request: impl std::future::Future<Output = Result<T, ImportError>>,
    ) -> Result<T, JobError> {
        let mut next = self.next.lock().await;
        let allowed = next.ok_or(JobError::Permanent)?;
        let now = Instant::now();
        if allowed > now {
            let delay = allowed - now;
            if delay > self.minimum_spacing {
                return Err(JobError::Temporary {
                    retry_after: Some(delay),
                });
            }
            // Brief spacing between successful requests sharing one provider.
            // Longer Retry-After waits are handed to the scheduler instead.
            tokio::time::sleep_until(allowed).await;
        }
        // Record spacing before network I/O; cancellation cannot erase it.
        *next = Instant::now().checked_add(self.minimum_spacing);
        let result = request.await;
        if let Err(ImportError::Temporary {
            retry_after: Some(delay),
        }) = &result
        {
            let from_response = Instant::now().checked_add(*delay);
            *next = match (*next, from_response) {
                (Some(a), Some(b)) => Some(a.max(b)),
                _ => None,
            };
        }
        result.map_err(classify)
    }
}

/// One explicitly configured pilot per runner, with shared storage and
/// provider-account budget across the runners in the same process.
pub struct ScheduledFlow {
    store: Store,
    client: Arc<PilotClient>,
    budget: Arc<ProviderBudget>,
    pilot: Pilot,
    cadence: Cadence,
    planner: WindowPlanner,
}
impl ScheduledFlow {
    /// Validate static start constraints before the CLI touches a database.
    /// An existing cursor may resume from an older initial boundary; the
    /// seven-day gap limit is checked against that cursor in `prepare`.
    pub fn validate_start_boundary(
        pilot: Pilot,
        start: DateTime<Utc>,
        now: DateTime<Utc>,
        has_database: bool,
    ) -> Result<(), ScheduledError> {
        let cadence = Cadence::for_pilot(pilot);
        cadence.planner(pilot, start)?;
        if start > cadence.horizon(now) {
            return Err(ScheduledError::Window);
        }
        if !has_database {
            cadence.validate_start(start, None, now)?;
        }
        Ok(())
    }

    /// Explicit standard collector bootstrap/resume. Existing cursor identity
    /// and seven-day gap guards are never bypassed. All checks are local.
    pub async fn prepare_recent(
        store: Store,
        pilot: Pilot,
        budget: Arc<ProviderBudget>,
        client: Arc<PilotClient>,
    ) -> Result<Self, ScheduledError> {
        let key = pilot.key();
        store
            .authorize_import(&key.provider, std::slice::from_ref(&key))
            .map_err(|_| ScheduledError::Unavailable)?;
        let checkpoint = pilot
            .checkpoint(&store, Purpose::Scheduled)
            .await
            .map_err(|_| ScheduledError::Unavailable)?;
        let start = Cadence::for_pilot(pilot).recent_start(pilot, checkpoint, SystemClock.now())?;
        Self::prepare(store, pilot, start, budget, client).await
    }

    /// This performs local rights/cursor checks only, not a network request.
    pub async fn prepare(
        store: Store,
        pilot: Pilot,
        start: DateTime<Utc>,
        budget: Arc<ProviderBudget>,
        client: Arc<PilotClient>,
    ) -> Result<Self, ScheduledError> {
        let key = pilot.key();
        store
            .authorize_import(&key.provider, std::slice::from_ref(&key))
            .map_err(|_| ScheduledError::Unavailable)?;
        if budget.provider != key.provider {
            return Err(ScheduledError::Unavailable);
        }
        let cadence = Cadence::for_pilot(pilot);
        let planner = cadence.planner(pilot, start)?;
        let checkpoint = pilot
            .checkpoint(&store, Purpose::Scheduled)
            .await
            .map_err(|_| ScheduledError::Unavailable)?;
        cadence.validate_start(start, checkpoint, SystemClock.now())?;
        Ok(Self {
            store,
            client,
            budget,
            pilot,
            cadence,
            planner,
        })
    }

    /// Shutdown aborts a pending fetch or wait. The supervisor closes shared
    /// SQLite only after all runners stop. Commit/cursor writes remain atomic.
    pub async fn run(self, slots: Arc<Semaphore>, stop: watch::Receiver<bool>) -> StopReason {
        let seed = match self.pilot {
            Pilot::SvkSe3Se4 => 41,
            Pilot::SvkDk2Se4 => 42,
            Pilot::EnerginetDk2Se4 => 43,
        };
        run_job(
            &self,
            &SystemClock,
            &self.planner,
            self.cadence.schedule(),
            slots,
            stop,
            seed,
        )
        .await
    }

    fn accepts(&self, provider: &Id, stream: &Id) -> bool {
        provider == &self.pilot.key().provider && stream == &self.pilot.stream(Purpose::Scheduled)
    }
}
fn classify(failure: ImportError) -> JobError {
    match failure {
        ImportError::Temporary { retry_after } => JobError::Temporary { retry_after },
        ImportError::Incomplete | ImportError::Empty => JobError::Temporary { retry_after: None },
        ImportError::Window
        | ImportError::InvalidPage
        | ImportError::Rejected
        | ImportError::Unavailable => JobError::Permanent,
    }
}
impl JobExecutor for ScheduledFlow {
    fn horizon(&self, now: DateTime<Utc>) -> DateTime<Utc> {
        self.cadence.horizon(now)
    }
    async fn checkpoint(
        &self,
        provider: &Id,
        stream: &Id,
    ) -> Result<Option<DateTime<Utc>>, JobError> {
        if !self.accepts(provider, stream) {
            return Err(JobError::Permanent);
        }
        let checkpoint = self
            .pilot
            .checkpoint(&self.store, Purpose::Scheduled)
            .await
            .map_err(classify)?;
        // Re-evaluate the startup gap bound on every attempt. A stalled cursor
        // does not silently leap forward when the upstream becomes unavailable.
        self.cadence
            .validate_start(self.planner_start(), checkpoint, SystemClock.now())
            .map_err(|_| JobError::Permanent)?;
        Ok(checkpoint)
    }
    async fn fetch_and_commit(&self, window: FetchWindow) -> Result<(), JobError> {
        if !self.accepts(window.provider(), window.stream()) {
            return Err(JobError::Permanent);
        }
        self.budget
            .run(self.client.import(
                &self.store,
                self.pilot,
                Purpose::Scheduled,
                window.interval(),
            ))
            .await
            .map(|_| ())
    }
}
impl ScheduledFlow {
    fn planner_start(&self) -> DateTime<Utc> {
        self.planner.start()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn utc(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    #[test]
    fn native_windows_respect_provider_cadence_horizon_and_budget() {
        let now = utc("2026-12-29T12:00:00Z");
        for (pilot, lag, periods, step) in [
            (Pilot::SvkSe3Se4, TimeDelta::days(1), 96, 900),
            (Pilot::SvkDk2Se4, TimeDelta::days(1), 96, 900),
            (Pilot::EnerginetDk2Se4, TimeDelta::minutes(15), 12, 300),
        ] {
            let cadence = Cadence::for_pilot(pilot);
            let start = utc("2026-12-25T00:00:00Z");
            let planner = cadence.planner(pilot, start).unwrap();
            assert_eq!(cadence.horizon(now), now - lag);
            let w = planner.next(None, cadence.horizon(now)).unwrap().unwrap();
            assert_eq!(w.interval().seconds(), periods * step);
            assert!(w.interval().seconds() <= 86_400);
            assert_eq!(w.stream(), &pilot.stream(Purpose::Scheduled));
            assert_ne!(w.stream(), &pilot.stream(Purpose::OneOff));
        }
    }

    #[test]
    fn bounded_overlap_can_catch_up_and_keep_pace_with_each_native_horizon() {
        let now = utc("2026-12-29T12:00:00Z");
        for pilot in [Pilot::SvkSe3Se4, Pilot::SvkDk2Se4, Pilot::EnerginetDk2Se4] {
            let cadence = Cadence::for_pilot(pilot);
            let start = cadence.horizon(now) - TimeDelta::hours(24);
            let planner = cadence.planner(pilot, start).unwrap();
            let step = i64::from(pilot.key().resolution_seconds.get());
            let forward_capacity =
                i64::from(cadence.max_periods.get() - cadence.lookback_periods) * step;
            assert!(forward_capacity > cadence.interval.as_secs() as i64);
            let mut cursor = Some(start);
            let elapsed = TimeDelta::from_std(cadence.interval).unwrap();
            for tick in 0..=48 {
                let horizon = cadence.horizon(now + elapsed * tick);
                if let Some(window) = planner.next(cursor, horizon).unwrap() {
                    cursor = Some(window.interval().end());
                }
            }
            let horizon = cadence.horizon(now + elapsed * 48);
            assert!(horizon - cursor.unwrap() < TimeDelta::seconds(step));
        }
    }

    #[test]
    fn standard_collector_bootstrap_is_recent_native_and_resumes_without_skipping() {
        let now = utc("2026-12-29T12:07:45Z");
        for (pilot, expected) in [
            (Pilot::SvkSe3Se4, "2026-12-27T00:00:00Z"),
            (Pilot::SvkDk2Se4, "2026-12-27T00:00:00Z"),
            (Pilot::EnerginetDk2Se4, "2026-12-29T11:05:00Z"),
        ] {
            let cadence = Cadence::for_pilot(pilot);
            let fresh = cadence.recent_start(pilot, None, now).unwrap();
            assert_eq!(fresh, utc(expected));
            let first = cadence
                .planner(pilot, fresh)
                .unwrap()
                .next(None, cadence.horizon(now))
                .unwrap()
                .unwrap()
                .interval();
            assert_eq!(first.start(), fresh);
            assert!(first.seconds() <= 86_400);
            let checkpoint = fresh - TimeDelta::hours(6);
            let start = cadence.recent_start(pilot, Some(checkpoint), now).unwrap();
            let next = cadence
                .planner(pilot, start)
                .unwrap()
                .next(Some(checkpoint), cadence.horizon(now))
                .unwrap()
                .unwrap()
                .interval();
            let step = i64::from(pilot.key().resolution_seconds.get());
            assert_eq!(
                next.start(),
                checkpoint - TimeDelta::seconds(i64::from(cadence.lookback_periods) * step)
            );
            assert!(next.end() > checkpoint);
            assert!(
                cadence
                    .recent_start(pilot, Some(fresh - TimeDelta::days(8)), now)
                    .is_err()
            );
        }
    }

    #[test]
    fn startup_bounds_prevent_unbounded_backfill_and_skipped_restart() {
        let now = utc("2026-12-29T12:00:00Z");
        let old = utc("2026-11-01T00:00:00Z");
        let recent = utc("2026-12-28T00:00:00Z");
        let cadence = Cadence::for_pilot(Pilot::EnerginetDk2Se4);
        assert!(cadence.validate_start(old, None, now).is_err());
        assert!(cadence.validate_start(old, Some(recent), now).is_ok());
        assert!(cadence.validate_start(recent, Some(old), now).is_err());
        assert!(cadence.validate_start(now, None, now).is_err());
    }

    #[test]
    fn opaque_failures_preserve_retry_after_and_fail_closed() {
        let after = Some(Duration::from_secs(1200));
        assert_eq!(
            classify(ImportError::Temporary { retry_after: after }),
            JobError::Temporary { retry_after: after }
        );
        assert_eq!(
            classify(ImportError::Incomplete),
            JobError::Temporary { retry_after: None }
        );
        assert_eq!(
            classify(ImportError::Empty),
            JobError::Temporary { retry_after: None }
        );
        for error in [
            ImportError::Unavailable,
            ImportError::Rejected,
            ImportError::Window,
            ImportError::InvalidPage,
        ] {
            assert_eq!(classify(error), JobError::Permanent);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn shared_provider_budget_enforces_spacing_and_cross_stream_retry_after() {
        let budget = ProviderBudget::new(Pilot::SvkSe3Se4);
        let first = budget
            .run(async {
                Err::<(), _>(ImportError::Temporary {
                    retry_after: Some(Duration::from_secs(120)),
                })
            })
            .await;
        assert_eq!(
            first,
            Err(JobError::Temporary {
                retry_after: Some(Duration::from_secs(120))
            })
        );
        let called = std::sync::atomic::AtomicBool::new(false);
        assert_eq!(
            budget
                .run(async {
                    called.store(true, std::sync::atomic::Ordering::Relaxed);
                    Ok::<(), ImportError>(())
                })
                .await,
            Err(JobError::Temporary {
                retry_after: Some(Duration::from_secs(120))
            })
        );
        assert!(!called.load(std::sync::atomic::Ordering::Relaxed));
        tokio::time::advance(Duration::from_secs(120)).await;
        assert_eq!(
            budget.run(async { Ok::<(), ImportError>(()) }).await,
            Ok(())
        );
        let before = Instant::now();
        assert_eq!(
            budget.run(async { Ok::<(), ImportError>(()) }).await,
            Ok(())
        );
        assert_eq!(before.elapsed(), Duration::from_secs(5));
    }

    #[tokio::test]
    async fn default_denied_before_any_client_request_and_opt_in_can_prepare_offline() {
        let dir = tempfile::tempdir().unwrap();
        let now = SystemClock.now();
        let start =
            DateTime::from_timestamp(now.timestamp().div_euclid(900) * 900 - 172800, 0).unwrap();
        let denied = Store::open(dir.path().join("denied.sqlite")).await.unwrap();
        let budget = Arc::new(ProviderBudget::new(Pilot::SvkSe3Se4));
        let client = Arc::new(PilotClient::new().unwrap());
        assert!(matches!(
            ScheduledFlow::prepare(
                denied,
                Pilot::SvkSe3Se4,
                start,
                budget.clone(),
                client.clone()
            )
            .await,
            Err(ScheduledError::Unavailable)
        ));
        use crate::rights::{
            AudiencePolicy, Credit, Permissions, Registry, ReviewedGrant, RightsKey,
        };
        static GRANTS: [ReviewedGrant; 1] = [ReviewedGrant {
            key: RightsKey {
                provider: "svk",
                series: "net-cross-border-physical-flows",
                scope: "physical-flow|SE3|SE4|900s",
            },
            permissions: Permissions {
                ingest: true,
                retain: true,
                display: false,
                export: false,
                derive: false,
            },
            audience: AudiencePolicy::Public,
            credit: Credit {
                attribution: "Synthetic test grant",
                source: "https://example.org/source",
                terms: "https://example.org/terms",
            },
            evidence: "https://example.org/evidence",
            reviewed_at: 0,
            review_expires_at: 4_102_444_800,
        }];
        let allowed =
            Store::open_with_registry(dir.path().join("allowed.sqlite"), Registry::new(&GRANTS))
                .await
                .unwrap();
        let job = ScheduledFlow::prepare(allowed, Pilot::SvkSe3Se4, start, budget, client)
            .await
            .unwrap();
        // Pre-cancel: even opt-in preparation and shutdown perform no fetch.
        let (_tx, rx) = watch::channel(true);
        assert_eq!(
            job.run(Arc::new(Semaphore::new(2)), rx).await,
            StopReason::Shutdown
        );
    }
}
