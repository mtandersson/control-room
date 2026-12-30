//! Bounded rolling NESO daily named-link jobs. Archive2026 is intentionally
//! manual-only; the current rolling product is preliminary and not live.
use super::{
    Clock, FetchWindow, JobError, JobExecutor, PlanError, Schedule, StopReason, SystemClock,
    WindowPlan, run_job,
};
use crate::{
    domain::Id,
    sources::{
        neso::{Dataset, NesoError},
        neso_pilot::{self, NesoImportError, NesoPilot, PilotLink},
    },
    store::{ProviderPurpose, Store},
};
use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use chrono_tz::Europe::London;
use std::{future::Future, sync::Arc, time::Duration};
use thiserror::Error;
use tokio::{
    sync::{Mutex, MutexGuard, Semaphore, watch},
    time::{Instant, sleep_until},
};

const SPACING: Duration = Duration::from_secs(5);
const MAX_LOOKBACK_DAYS: i64 = 7;
const PUBLICATION_ALLOWANCE: TimeDelta = TimeDelta::hours(9);

#[derive(Debug, Error, PartialEq, Eq)]
pub enum NesoScheduleError {
    #[error("NESO schedule is outside the bounded complete London-day window")]
    Window,
    #[error("NESO scheduled source or local retention unavailable")]
    Unavailable,
}

/// Latest eligible London settlement midnight after the usual 08:30 UTC
/// daily update plus a half-hour allowance. The date comes from UTC, not
/// local wall time: BST midnight can precede the UTC publication day.
/// This is a conservative request horizon, not a publication guarantee.
fn horizon(pilot: NesoPilot, now: DateTime<Utc>) -> Result<DateTime<Utc>, NesoScheduleError> {
    let delay = now
        .checked_sub_signed(PUBLICATION_ALLOWANCE)
        .ok_or(NesoScheduleError::Window)?;
    let date = delay.date_naive();
    Ok(day(pilot, date)?.start())
}
fn day(pilot: NesoPilot, date: NaiveDate) -> Result<crate::domain::Interval, NesoScheduleError> {
    pilot
        .settlement_day(date)
        .map_err(|_| NesoScheduleError::Window)
}
fn date_at_boundary(
    pilot: NesoPilot,
    bound: DateTime<Utc>,
) -> Result<NaiveDate, NesoScheduleError> {
    let date = bound.with_timezone(&London).date_naive();
    if day(pilot, date)?.start() != bound {
        return Err(NesoScheduleError::Window);
    }
    Ok(date)
}

/// A new rolling source starts two eligible settlement days back. When a
/// scheduled cursor exists, resume there (never reset to a more recent day).
/// One-day overlap is applied only once caught up, to discover corrections.
#[derive(Clone)]
struct CalendarPlan {
    pilot: NesoPilot,
    provider: Id,
    stream: Id,
    start: DateTime<Utc>,
}
impl CalendarPlan {
    fn prepare(
        pilot: NesoPilot,
        checkpoint: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Result<Self, NesoScheduleError> {
        if pilot.dataset != Dataset::Daily {
            return Err(NesoScheduleError::Window);
        }
        let horizon = horizon(pilot, now)?;
        let horizon_date = date_at_boundary(pilot, horizon)?;
        let cursor = match checkpoint {
            Some(through) => date_at_boundary(pilot, through)?,
            None => horizon_date
                .checked_sub_signed(TimeDelta::days(2))
                .ok_or(NesoScheduleError::Window)?,
        };
        let lag = (horizon_date - cursor).num_days();
        // Explicit failure rather than skip an unavailable historical gap.
        if !(0..=MAX_LOOKBACK_DAYS).contains(&lag) {
            return Err(NesoScheduleError::Window);
        }
        let start = if checkpoint.is_some() && lag == 0 {
            cursor.pred_opt().ok_or(NesoScheduleError::Window)?
        } else {
            cursor
        };
        let window =
            neso_pilot::validated_day(pilot, start, now).map_err(|_| NesoScheduleError::Window)?;
        Ok(Self {
            pilot,
            provider: pilot.key().provider,
            stream: pilot.scheduled_stream(),
            start: window.start(),
        })
    }
    fn validate_checkpoint(
        &self,
        checkpoint: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Result<(), NesoScheduleError> {
        let horizon_date = date_at_boundary(self.pilot, horizon(self.pilot, now)?)?;
        let cursor = date_at_boundary(self.pilot, checkpoint.unwrap_or(self.start))?;
        if (horizon_date - cursor).num_days() > MAX_LOOKBACK_DAYS
            || checkpoint.is_some_and(|c| c < self.start)
        {
            return Err(NesoScheduleError::Window);
        }
        Ok(())
    }
}
impl WindowPlan for CalendarPlan {
    fn provider(&self) -> &Id {
        &self.provider
    }
    fn stream(&self) -> &Id {
        &self.stream
    }
    fn next(
        &self,
        checkpoint: Option<DateTime<Utc>>,
        horizon: DateTime<Utc>,
    ) -> Result<Option<FetchWindow>, PlanError> {
        let cursor = checkpoint.unwrap_or(self.start);
        if cursor < self.start {
            return Err(PlanError::Invalid);
        }
        let date = date_at_boundary(self.pilot, cursor).map_err(|_| PlanError::Invalid)?;
        date_at_boundary(self.pilot, horizon).map_err(|_| PlanError::Invalid)?;
        if cursor > horizon {
            return Ok(None);
        } // clock rewind
        let requested = if cursor == horizon {
            if checkpoint.is_none() || cursor == self.start {
                return Ok(None);
            }
            date.pred_opt().ok_or(PlanError::DateRange)?
        } else {
            date
        };
        let window = day(self.pilot, requested).map_err(|_| PlanError::DateRange)?;
        if window.start() < self.start || window.end() > horizon {
            return Ok(None);
        }
        Ok(Some(FetchWindow::new(
            self.provider.clone(),
            self.stream.clone(),
            window,
        )))
    }
}

/// Serializes all rolling NESO link sequences in this process. FixedClient
/// already enforces per-request spacing inside a sequence; this guard adds
/// spacing between sequences (including cancellation) and shared Retry-After.
pub struct NesoProviderBudget {
    next: Mutex<Option<Instant>>,
}
impl Default for NesoProviderBudget {
    fn default() -> Self {
        Self::new()
    }
}
impl NesoProviderBudget {
    pub fn new() -> Self {
        Self {
            next: Mutex::new(Some(Instant::now())),
        }
    }
    async fn run<T>(
        &self,
        request: impl Future<Output = Result<T, NesoImportError>>,
    ) -> Result<T, JobError> {
        let mut next = self.next.lock().await;
        let allowed = next.ok_or(JobError::Permanent)?;
        let now = Instant::now();
        if allowed > now {
            let delay = allowed - now;
            if delay > SPACING {
                return Err(JobError::Temporary {
                    retry_after: Some(delay),
                });
            }
            sleep_until(allowed).await;
        }
        // On cancellation, record completion-relative spacing before releasing
        // the mutex; never start the next sequence immediately after abort.
        let mut guard = SequenceGuard(&mut next);
        let result = request.await.map_err(classify);
        if let Err(JobError::Temporary {
            retry_after: Some(delay),
        }) = result.as_ref()
        {
            guard.extend(*delay);
        }
        result
    }
}
struct SequenceGuard<'a, 'b>(&'a mut MutexGuard<'b, Option<Instant>>);
impl SequenceGuard<'_, '_> {
    fn extend(&mut self, delay: Duration) {
        let from_now = Instant::now().checked_add(delay);
        **self.0 = match (**self.0, from_now) {
            (Some(a), Some(b)) => Some(a.max(b)),
            _ => None,
        };
    }
}
impl Drop for SequenceGuard<'_, '_> {
    fn drop(&mut self) {
        self.extend(SPACING);
    }
}
fn classify(error: NesoImportError) -> JobError {
    match error {
        NesoImportError::Incomplete | NesoImportError::Source(NesoError::Coverage) => {
            JobError::Temporary { retry_after: None }
        }
        NesoImportError::Source(NesoError::Temporary { retry_after }) => {
            JobError::Temporary { retry_after }
        }
        _ => JobError::Permanent,
    }
}

pub struct ScheduledNeso {
    store: Store,
    plan: CalendarPlan,
    budget: Arc<NesoProviderBudget>,
}
impl ScheduledNeso {
    /// No network calls. Requires reviewed writer access, exact source and a
    /// bounded durable cursor before the runner can be started.
    pub async fn prepare_recent(
        store: Store,
        pilot: NesoPilot,
        budget: Arc<NesoProviderBudget>,
    ) -> Result<Self, NesoScheduleError> {
        if pilot.dataset != Dataset::Daily {
            return Err(NesoScheduleError::Window);
        }
        let key = pilot.key();
        store
            .authorize_import(&key.provider, std::slice::from_ref(&key))
            .map_err(|_| NesoScheduleError::Unavailable)?;
        let checkpoint = store
            .provider_checkpoint(
                &key.provider,
                &pilot.scheduled_stream(),
                ProviderPurpose::Scheduled,
                std::slice::from_ref(&key),
            )
            .await
            .map_err(|_| NesoScheduleError::Unavailable)?;
        let plan = CalendarPlan::prepare(pilot, checkpoint, SystemClock.now())?;
        Ok(Self {
            store,
            plan,
            budget,
        })
    }
    pub async fn run(self, slots: Arc<Semaphore>, stop: watch::Receiver<bool>) -> StopReason {
        let seed = match self.plan.pilot.link {
            PilotLink::Nemo => 56,
            PilotLink::BritNed => 57,
            PilotLink::NorthSeaLink => 58,
            PilotLink::Viking => 59,
        };
        let schedule = Schedule::new(
            Duration::from_secs(6 * 3600),
            Duration::from_secs(180),
            Duration::from_secs(3600),
            Duration::from_secs(24 * 3600),
        )
        .expect("static NESO schedule");
        run_job(&self, &SystemClock, &self.plan, schedule, slots, stop, seed).await
    }
    fn accepts(&self, provider: &Id, stream: &Id) -> bool {
        provider == self.plan.provider() && stream == self.plan.stream()
    }
}
impl JobExecutor for ScheduledNeso {
    fn horizon(&self, now: DateTime<Utc>) -> DateTime<Utc> {
        horizon(self.plan.pilot, now).unwrap_or(now)
    }
    async fn checkpoint(
        &self,
        provider: &Id,
        stream: &Id,
    ) -> Result<Option<DateTime<Utc>>, JobError> {
        if !self.accepts(provider, stream) {
            return Err(JobError::Permanent);
        }
        let key = self.plan.pilot.key();
        let checkpoint = self
            .store
            .provider_checkpoint(
                provider,
                stream,
                ProviderPurpose::Scheduled,
                std::slice::from_ref(&key),
            )
            .await
            .map_err(|_| JobError::Permanent)?;
        self.plan
            .validate_checkpoint(checkpoint, SystemClock.now())
            .map_err(|_| JobError::Permanent)?;
        Ok(checkpoint)
    }
    async fn fetch_and_commit(&self, window: FetchWindow) -> Result<(), JobError> {
        if !self.accepts(window.provider(), window.stream()) {
            return Err(JobError::Permanent);
        }
        let pilot = self.plan.pilot;
        let date =
            date_at_boundary(pilot, window.interval().start()).map_err(|_| JobError::Permanent)?;
        if day(pilot, date).map_err(|_| JobError::Permanent)? != window.interval()
            || window.interval().end() > self.horizon(SystemClock.now())
        {
            return Err(JobError::Permanent);
        }
        self.budget
            .run(neso_pilot::import_live_day_for(
                &self.store,
                pilot,
                date,
                ProviderPurpose::Scheduled,
            ))
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn utc(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }
    fn pilot() -> NesoPilot {
        NesoPilot {
            dataset: Dataset::Daily,
            link: PilotLink::Nemo,
        }
    }
    #[test]
    fn correct_dst_and_contiguous_restarts() {
        let p = pilot();
        for (now, start, periods) in [
            ("2026-03-30T10:00:00Z", "2026-03-29T00:00:00Z", 46),
            ("2026-10-26T10:00:00Z", "2026-10-24T23:00:00Z", 50),
        ] {
            let now = utc(now);
            let start = utc(start);
            let h = horizon(p, now).unwrap();
            let plan = CalendarPlan::prepare(p, Some(start), now).unwrap();
            let w = plan.next(Some(start), h).unwrap().unwrap();
            assert_eq!(w.interval().start(), start);
            assert_eq!(w.interval().end(), h);
            assert_eq!(w.interval().seconds(), periods * 1800);
            let overlap = plan.next(Some(h), h).unwrap().unwrap();
            assert_eq!(overlap.interval(), w.interval());
            let restarted = CalendarPlan::prepare(p, Some(h), now).unwrap();
            assert_eq!(
                restarted.next(Some(h), h).unwrap().unwrap().interval(),
                overlap.interval()
            );
            assert!(plan.next(Some(h), start).unwrap().is_none());
        }
    }
    #[test]
    fn bounded_fresh_and_resume_horizon() {
        let p = pilot();
        let now = utc("2026-12-29T02:00:00Z");
        let h = horizon(p, now).unwrap();
        assert_eq!(h, utc("2026-12-28T00:00:00Z"));
        // Daily update remains UTC in summer. The next local midnight must
        // not become eligible just because the date already rolled in BST.
        for (now, boundary) in [
            ("2026-07-14T08:59:59Z", "2026-07-12T23:00:00Z"),
            ("2026-07-14T09:00:00Z", "2026-07-13T23:00:00Z"),
            ("2026-07-14T23:30:00Z", "2026-07-13T23:00:00Z"),
        ] {
            assert_eq!(horizon(p, utc(now)).unwrap(), utc(boundary));
        }
        let plan = CalendarPlan::prepare(p, None, now).unwrap();
        let first = plan.next(None, h).unwrap().unwrap();
        assert_eq!(first.interval().start(), utc("2026-12-26T00:00:00Z"));
        let cp = first.interval().end();
        let second = plan.next(Some(cp), h).unwrap().unwrap();
        assert_eq!(second.interval().start(), cp);
        assert_eq!(second.interval().end(), h);
        assert!(CalendarPlan::prepare(p, Some(utc("2026-12-19T00:00:00Z")), now).is_err());
        assert!(CalendarPlan::prepare(p, Some(utc("2026-12-27T00:30:00Z")), now).is_err());
        assert!(
            CalendarPlan::prepare(
                NesoPilot {
                    dataset: Dataset::Archive2026,
                    ..p
                },
                None,
                now
            )
            .is_err()
        );
    }
    #[tokio::test(start_paused = true)]
    async fn shared_budget_and_retry_after() {
        let b = NesoProviderBudget::new();
        assert_eq!(
            b.run(async {
                Err::<(), _>(
                    NesoError::Temporary {
                        retry_after: Some(Duration::from_secs(120)),
                    }
                    .into(),
                )
            })
            .await,
            Err(JobError::Temporary {
                retry_after: Some(Duration::from_secs(120))
            })
        );
        assert_eq!(
            b.run(async {
                panic!("must not fetch");
                #[allow(unreachable_code)]
                Ok::<(), NesoImportError>(())
            })
            .await,
            Err(JobError::Temporary {
                retry_after: Some(Duration::from_secs(120))
            })
        );
        tokio::time::advance(Duration::from_secs(120)).await;
        assert_eq!(b.run(async { Ok::<(), NesoImportError>(()) }).await, Ok(()));
        let before = Instant::now();
        assert_eq!(b.run(async { Ok::<(), NesoImportError>(()) }).await, Ok(()));
        assert_eq!(before.elapsed(), SPACING);
    }
    #[tokio::test]
    async fn prepare_is_offline_and_requires_actual_writer_rights() {
        use crate::rights::{
            AudiencePolicy, Credit, Permissions, Registry, ReviewedGrant, RightsKey,
        };
        static GRANTS: [ReviewedGrant; 1] = [ReviewedGrant {
            key: RightsKey {
                provider: "neso",
                series: "177f6fa4-ae49-4182-81ea-0c6b35f26ca6:NEMO_FLOW",
                scope: "physical-named-link|nemo-link|BE|GB|GB|1800s",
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
                attribution: "Invented tests only",
                source: "https://example.test/source",
                terms: "https://example.test/terms",
            },
            evidence: "test fixture",
            reviewed_at: 0,
            review_expires_at: i64::MAX,
        }];
        let db = tempfile::tempdir().unwrap();
        let denied = Store::open(db.path().join("denied.sqlite")).await.unwrap();
        let budget = Arc::new(NesoProviderBudget::new());
        assert!(matches!(
            ScheduledNeso::prepare_recent(denied.clone(), pilot(), budget.clone()).await,
            Err(NesoScheduleError::Unavailable)
        ));
        denied.close().await;
        let allowed =
            Store::open_with_registry(db.path().join("allowed.sqlite"), Registry::new(&GRANTS))
                .await
                .unwrap();
        let job = ScheduledNeso::prepare_recent(allowed.clone(), pilot(), budget)
            .await
            .unwrap();
        let (_tx, rx) = watch::channel(true);
        assert_eq!(
            job.run(Arc::new(Semaphore::new(1)), rx).await,
            StopReason::Shutdown
        );
        let key = pilot().key();
        assert_eq!(
            allowed
                .provider_checkpoint(
                    &key.provider,
                    &pilot().scheduled_stream(),
                    ProviderPurpose::Scheduled,
                    std::slice::from_ref(&key)
                )
                .await
                .unwrap(),
            None
        );
        allowed.close().await;
    }

    #[tokio::test(start_paused = true)]
    async fn cancellation_preserves_cross_sequence_spacing() {
        let b = NesoProviderBudget::new();
        let started = Instant::now();
        let r = tokio::time::timeout(
            Duration::from_secs(10),
            b.run(async { std::future::pending::<Result<(), NesoImportError>>().await }),
        )
        .await;
        assert!(r.is_err());
        let before = Instant::now();
        assert!(before >= started + Duration::from_secs(10));
        assert_eq!(b.run(async { Ok::<(), NesoImportError>(()) }).await, Ok(()));
        assert_eq!(before.elapsed(), SPACING);
    }
}
