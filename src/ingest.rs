//! Process-local scheduling primitives. No provider is registered by default.
//!
//! A future concrete executor must authorize its exact source/series/scope before
//! each fetch and retention write, then atomically commit data and checkpoint.
//! The scheduler never fetches a network URL or accesses the database itself.
pub mod neso;
pub mod pilot;

use crate::domain::{Id, Interval};
use chrono::{DateTime, Utc};
use std::{future::Future, num::NonZeroU32, sync::Arc, time::Duration};
use thiserror::Error;
use tokio::{
    sync::{Semaphore, watch},
    time::{Instant, MissedTickBehavior},
};

/// Wall time is used for delivery windows, never for elapsed timeout/backoff.
pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

#[derive(Clone, Copy, Default)]
pub struct SystemClock;
impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

/// A bounded fetch window belonging to one provider and checkpoint stream.
/// Positive overlap is deliberate: it rediscovers revisions without moving the
/// durable successful checkpoint backwards.
#[derive(Clone, Debug)]
pub struct FetchWindow {
    provider: Id,
    stream: Id,
    interval: Interval,
}
impl FetchWindow {
    /// Construct a typed window for a provider planner already validating its
    /// native delivery calendar. Provider executors must still check identity
    /// and request boundaries before any I/O.
    pub(crate) fn new(provider: Id, stream: Id, interval: Interval) -> Self {
        Self {
            provider,
            stream,
            interval,
        }
    }
    pub fn provider(&self) -> &Id {
        &self.provider
    }
    pub fn stream(&self) -> &Id {
        &self.stream
    }
    pub fn interval(&self) -> Interval {
        self.interval
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PlanError {
    #[error("invalid window configuration or unaligned checkpoint")]
    Invalid,
    #[error("date outside representable delivery range")]
    DateRange,
}

/// Iterate from an explicit starting boundary at the provider's native resolution.
/// `max_periods` includes the overlapping periods, guaranteeing forward progress
/// whenever there is new data. Separate stream IDs track backfill and polling.
#[derive(Clone, Debug)]
pub struct WindowPlanner {
    provider: Id,
    stream: Id,
    start: DateTime<Utc>,
    resolution: NonZeroU32,
    lookback_periods: u32,
    max_periods: NonZeroU32,
}
impl WindowPlanner {
    pub fn new(
        provider: Id,
        stream: Id,
        start: DateTime<Utc>,
        resolution: NonZeroU32,
        lookback_periods: u32,
        max_periods: NonZeroU32,
    ) -> Result<Self, PlanError> {
        let planner = Self {
            provider,
            stream,
            start,
            resolution,
            lookback_periods,
            max_periods,
        };
        if !planner.is_aligned(start) || lookback_periods >= max_periods.get() {
            return Err(PlanError::Invalid);
        }
        // Reject multiplication overflow before planning.
        planner.span(max_periods.get())?;
        Ok(planner)
    }
    pub fn provider(&self) -> &Id {
        &self.provider
    }
    pub fn stream(&self) -> &Id {
        &self.stream
    }
    pub fn start(&self) -> DateTime<Utc> {
        self.start
    }
    fn span(&self, periods: u32) -> Result<i64, PlanError> {
        i64::from(periods)
            .checked_mul(i64::from(self.resolution.get()))
            .ok_or(PlanError::DateRange)
    }
    fn is_aligned(&self, t: DateTime<Utc>) -> bool {
        t.timestamp_subsec_nanos() == 0
            && t.timestamp().rem_euclid(i64::from(self.resolution.get())) == 0
    }

    /// The caller sets its source-specific requested horizon, e.g. completed
    /// periods minus publication delay, or a published auction horizon. That
    /// horizon is a fetch bound, not an assertion that data exists or may be
    /// retained. A UTC clock rewind never moves a checkpoint backwards.
    pub fn next(
        &self,
        checkpoint: Option<DateTime<Utc>>,
        horizon: DateTime<Utc>,
    ) -> Result<Option<FetchWindow>, PlanError> {
        let resolution = i64::from(self.resolution.get());
        let target = horizon
            .timestamp()
            .div_euclid(resolution)
            .checked_mul(resolution)
            .ok_or(PlanError::DateRange)?;
        let checkpoint = checkpoint.unwrap_or(self.start);
        if checkpoint < self.start || !self.is_aligned(checkpoint) {
            return Err(PlanError::Invalid);
        }
        if target < checkpoint.timestamp() {
            return Ok(None);
        }
        let start = checkpoint
            .timestamp()
            .checked_sub(self.span(self.lookback_periods)?)
            .ok_or(PlanError::DateRange)?
            .max(self.start.timestamp());
        let end = start
            .checked_add(self.span(self.max_periods.get())?)
            .ok_or(PlanError::DateRange)?
            .min(target);
        if end <= start {
            return Ok(None);
        }
        let start = DateTime::from_timestamp(start, 0).ok_or(PlanError::DateRange)?;
        let end = DateTime::from_timestamp(end, 0).ok_or(PlanError::DateRange)?;
        let interval = Interval::new(start, end).map_err(|_| PlanError::Invalid)?;
        Ok(Some(FetchWindow::new(
            self.provider.clone(),
            self.stream.clone(),
            interval,
        )))
    }
}

/// Source-specific delivery-window planning. Fixed UTC periods and local
/// settlement-day calendars can share the same bounded retry/cancellation loop.
pub trait WindowPlan: Send + Sync {
    fn provider(&self) -> &Id;
    fn stream(&self) -> &Id;
    fn next(
        &self,
        checkpoint: Option<DateTime<Utc>>,
        horizon: DateTime<Utc>,
    ) -> Result<Option<FetchWindow>, PlanError>;
}
impl WindowPlan for WindowPlanner {
    fn provider(&self) -> &Id {
        self.provider()
    }
    fn stream(&self) -> &Id {
        self.stream()
    }
    fn next(
        &self,
        checkpoint: Option<DateTime<Utc>>,
        horizon: DateTime<Utc>,
    ) -> Result<Option<FetchWindow>, PlanError> {
        self.next(checkpoint, horizon)
    }
}

/// An opaque, public-safe summary; never transport a provider URL, credential,
/// request body or raw client error through the scheduler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobError {
    Temporary {
        retry_after: Option<Duration>,
    },
    /// Configuration, rights or other failure requiring intervention.
    Permanent,
}

/// Each executor owns the source-specific request horizon and checkpoint read.
/// No real implementation is enabled in the synthetic demo. All futures must be
/// cancellation-safe; on timeout, an in-flight transaction must roll back or have
/// already atomically committed both observations and checkpoint.
pub trait JobExecutor: Send + Sync {
    fn horizon(&self, now: DateTime<Utc>) -> DateTime<Utc>;

    fn checkpoint(
        &self,
        provider: &Id,
        stream: &Id,
    ) -> impl Future<Output = Result<Option<DateTime<Utc>>, JobError>> + Send;

    /// Fetch at most this window; re-check source-specific ingest and retain
    /// authorization, normalize, and commit in one write transaction. Do not
    /// advance beyond a successful covered or explicitly confirmed-empty fetch.
    fn fetch_and_commit(
        &self,
        window: FetchWindow,
    ) -> impl Future<Output = Result<(), JobError>> + Send;
}

#[derive(Debug, Error, PartialEq, Eq)]
#[error("invalid schedule: durations must be positive, retry cap >= minimum and all <= 24h")]
pub struct ScheduleError;

/// Restrict configuration to a practical range to avoid timer overflow or spin.
/// An explicit server Retry-After can exceed the local backoff cap.
#[derive(Clone, Copy, Debug)]
pub struct Schedule {
    cadence: Duration,
    timeout: Duration,
    retry_min: Duration,
    retry_cap: Duration,
}
impl Schedule {
    pub fn new(
        cadence: Duration,
        timeout: Duration,
        retry_min: Duration,
        retry_cap: Duration,
    ) -> Result<Self, ScheduleError> {
        let day = Duration::from_secs(86_400);
        if [cadence, timeout, retry_min, retry_cap]
            .iter()
            .any(|d| *d < Duration::from_millis(1) || *d > day)
            || retry_cap < retry_min
        {
            return Err(ScheduleError);
        }
        Ok(Self {
            cadence,
            timeout,
            retry_min,
            retry_cap,
        })
    }

    /// Deterministic equal-ish jitter below the exponential cap and no lower than
    /// the configured minimum or provider Retry-After. An unconstrained random
    /// generator is unnecessary: use a distinct, stable seed per job.
    fn retry_delay(
        self,
        failures: u32,
        jitter_seed: u64,
        retry_after: Option<Duration>,
    ) -> Duration {
        let exponential = self
            .retry_min
            .saturating_mul(1_u32 << failures.saturating_sub(1).min(31))
            .min(self.retry_cap);
        let floor = (exponential / 2).max(self.retry_min);
        let span_ns = (exponential - floor).as_nanos() as u64;
        let mut x = jitter_seed.wrapping_add(u64::from(failures).wrapping_mul(0x9e3779b97f4a7c15));
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
        x ^= x >> 31;
        let delay = floor + Duration::from_nanos(x % (span_ns + 1));
        delay.max(retry_after.unwrap_or_default())
    }
}

/// A supervisor can report the termination reason without leaking source data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    Shutdown,
    Permanent,
    ConcurrencyClosed,
    RetryTooFar,
}

async fn shutdown(receiver: &mut watch::Receiver<bool>) {
    if *receiver.borrow_and_update() {
        return;
    }
    loop {
        if receiver.changed().await.is_err() || *receiver.borrow_and_update() {
            return;
        }
    }
}

/// Run one stream, serially, inside the existing Tokio process. Pass the same
/// shared semaphore to other runners to bound aggregate in-flight work. The
/// provider client must additionally enforce its aggregate request quota across
/// streams and retry-after across all jobs sharing its account. This module has
/// no automatic startup, and cannot bypass that client's authorization.
pub async fn run_job<E: JobExecutor, C: Clock>(
    executor: &E,
    clock: &C,
    planner: &impl WindowPlan,
    schedule: Schedule,
    slots: Arc<Semaphore>,
    mut stop: watch::Receiver<bool>,
    jitter_seed: u64,
) -> StopReason {
    let mut ticks = tokio::time::interval(schedule.cadence);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut failures = 0u32;
    loop {
        tokio::select! {
            biased;
            _ = shutdown(&mut stop) => return StopReason::Shutdown,
            _ = ticks.tick() => {},
        }
        let permit = tokio::select! {
            biased;
            _ = shutdown(&mut stop) => return StopReason::Shutdown,
            permit = slots.acquire() => match permit {
                Ok(p) => p,
                Err(_) => return StopReason::ConcurrencyClosed,
            },
        };
        let attempt = async {
            let checkpoint = executor
                .checkpoint(planner.provider(), planner.stream())
                .await?;
            let horizon = executor.horizon(clock.now());
            let window = planner
                .next(checkpoint, horizon)
                .map_err(|_| JobError::Permanent)?;
            if let Some(window) = window {
                executor.fetch_and_commit(window).await?;
            }
            Ok::<(), JobError>(())
        };
        let result = tokio::select! {
            biased;
            _ = shutdown(&mut stop) => return StopReason::Shutdown,
            r = tokio::time::timeout(schedule.timeout, attempt) => r,
        };
        drop(permit); // Failed jobs never monopolize slots while waiting.
        let retry_after = match result {
            Ok(Ok(())) => {
                failures = 0;
                continue;
            }
            Ok(Err(JobError::Permanent)) => return StopReason::Permanent,
            Ok(Err(JobError::Temporary { retry_after })) => retry_after,
            Err(_) => None,
        };
        failures = failures.saturating_add(1);
        let delay = schedule.retry_delay(failures, jitter_seed, retry_after);
        let Some(next) = Instant::now().checked_add(delay) else {
            return StopReason::RetryTooFar;
        };
        if next.checked_add(schedule.cadence).is_none() {
            return StopReason::RetryTooFar;
        }
        ticks.reset_at(next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backoff_is_reproducible_bounded_and_respects_server_delay() {
        let s = Schedule::new(
            Duration::from_secs(30),
            Duration::from_secs(5),
            Duration::from_secs(2),
            Duration::from_secs(8),
        )
        .unwrap();
        assert_eq!(s.retry_delay(1, 0, None), Duration::from_secs(2));
        for n in 2..40 {
            let d = s.retry_delay(n, 12, None);
            assert!(d >= Duration::from_secs(2) && d <= Duration::from_secs(8));
            assert_eq!(d, s.retry_delay(n, 12, None));
        }
        assert_eq!(
            s.retry_delay(40, 12, Some(Duration::from_secs(90))),
            Duration::from_secs(90)
        );
        assert_ne!(s.retry_delay(4, 12, None), s.retry_delay(4, 13, None));
    }
}
