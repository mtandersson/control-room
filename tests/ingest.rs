use chrono::{DateTime, Utc};
use control_room::{
    domain::Id,
    ingest::{
        Clock, FetchWindow, JobError, JobExecutor, Schedule, StopReason, WindowPlanner, run_job,
    },
};
use std::{
    collections::VecDeque,
    num::NonZeroU32,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{Semaphore, watch},
    time::{Instant, advance},
};

fn t(s: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(s, 0).unwrap()
}
fn planner() -> WindowPlanner {
    WindowPlanner::new(
        Id::new("synthetic").unwrap(),
        Id::new("backfill").unwrap(),
        t(0),
        NonZeroU32::new(900).unwrap(),
        1,
        NonZeroU32::new(4).unwrap(),
    )
    .unwrap()
}
fn schedule(cadence: u64, timeout: u64) -> Schedule {
    Schedule::new(
        Duration::from_secs(cadence),
        Duration::from_secs(timeout),
        Duration::from_secs(2),
        Duration::from_secs(8),
    )
    .unwrap()
}

#[test]
fn bounded_windows_overlap_and_progress_no_rewind() {
    let p = planner();
    let first = p.next(None, t(20_000)).unwrap().unwrap();
    assert_eq!(first.interval().start(), t(0));
    assert_eq!(first.interval().end(), t(3600));
    assert_eq!(first.provider().as_str(), "synthetic");
    assert_eq!(first.stream().as_str(), "backfill");
    let next = p.next(Some(t(3600)), t(20_000)).unwrap().unwrap();
    assert_eq!(next.interval().start(), t(2700));
    assert_eq!(next.interval().end(), t(6300));
    let catchup = p.next(Some(t(19_800)), t(20_000)).unwrap().unwrap();
    assert_eq!(catchup.interval().end(), t(19_800));
    assert!(p.next(Some(t(19_800)), t(18_000)).unwrap().is_none());
    assert!(p.next(Some(t(19_801)), t(20_000)).is_err());
    assert!(p.next(None, t(1)).unwrap().is_none());
}

#[test]
fn rejects_stalling_overlap_and_spinning_timers() {
    assert!(
        WindowPlanner::new(
            Id::new("synthetic").unwrap(),
            Id::new("poll").unwrap(),
            t(0),
            NonZeroU32::new(900).unwrap(),
            4,
            NonZeroU32::new(4).unwrap()
        )
        .is_err()
    );
    assert!(
        Schedule::new(
            Duration::ZERO,
            Duration::from_secs(1),
            Duration::from_secs(1),
            Duration::from_secs(2)
        )
        .is_err()
    );
    assert!(
        Schedule::new(
            Duration::from_secs(1),
            Duration::from_secs(1),
            Duration::from_secs(2),
            Duration::from_secs(1)
        )
        .is_err()
    );
}
struct FakeClock;
impl Clock for FakeClock {
    fn now(&self) -> DateTime<Utc> {
        t(20_000)
    }
}

#[derive(Clone, Copy)]
enum Outcome {
    Commit,
    Delay(Duration),
    Error(JobError),
}
struct Fake {
    durable: Mutex<Option<DateTime<Utc>>>,
    outcomes: Mutex<VecDeque<Outcome>>,
    starts: Mutex<Vec<(Instant, IntervalPair)>>,
}
type IntervalPair = (DateTime<Utc>, DateTime<Utc>);
impl Fake {
    fn new(outcomes: impl IntoIterator<Item = Outcome>) -> Self {
        Self {
            durable: Mutex::new(None),
            outcomes: Mutex::new(outcomes.into_iter().collect()),
            starts: Mutex::new(Vec::new()),
        }
    }
    fn count(&self) -> usize {
        self.starts.lock().unwrap().len()
    }
    fn time(&self, n: usize) -> Instant {
        self.starts.lock().unwrap()[n].0
    }
    fn window(&self, n: usize) -> IntervalPair {
        self.starts.lock().unwrap()[n].1
    }
}
impl JobExecutor for Fake {
    fn horizon(&self, now: DateTime<Utc>) -> DateTime<Utc> {
        now
    }
    async fn checkpoint(
        &self,
        _provider: &Id,
        _stream: &Id,
    ) -> Result<Option<DateTime<Utc>>, JobError> {
        Ok(*self.durable.lock().unwrap())
    }
    async fn fetch_and_commit(&self, window: FetchWindow) -> Result<(), JobError> {
        let w = window.interval();
        self.starts
            .lock()
            .unwrap()
            .push((Instant::now(), (w.start(), w.end())));
        let outcome = self
            .outcomes
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Outcome::Commit);
        match outcome {
            Outcome::Error(e) => return Err(e),
            Outcome::Delay(d) => tokio::time::sleep(d).await,
            Outcome::Commit => (),
        }
        let mut checkpoint = self.durable.lock().unwrap();
        *checkpoint = Some(checkpoint.map_or(w.end(), |old| old.max(w.end())));
        Ok(())
    }
}
async fn step(seconds: u64) {
    advance(Duration::from_secs(seconds)).await;
    tokio::task::yield_now().await;
    tokio::task::yield_now().await;
}
fn start(
    fake: Arc<Fake>,
    schedule: Schedule,
    slots: Arc<Semaphore>,
    stop: watch::Receiver<bool>,
    seed: u64,
) -> tokio::task::JoinHandle<StopReason> {
    tokio::spawn(async move {
        run_job(&*fake, &FakeClock, &planner(), schedule, slots, stop, seed).await
    })
}

#[tokio::test(start_paused = true)]
async fn timeout_never_advances_checkpoint_and_retries_same_window() {
    let fake = Arc::new(Fake::new([
        Outcome::Delay(Duration::from_secs(15)),
        Outcome::Commit,
    ]));
    let slots = Arc::new(Semaphore::new(1));
    let (tx, rx) = watch::channel(false);
    let task = start(fake.clone(), schedule(30, 5), slots.clone(), rx, 1);
    step(0).await;
    assert_eq!(fake.count(), 1);
    step(5).await; // attempt canceled at timeout
    assert_eq!(*fake.durable.lock().unwrap(), None);
    assert_eq!(slots.available_permits(), 1);
    step(1).await;
    assert_eq!(fake.count(), 1);
    step(1).await; // first retry exactly minimum
    assert_eq!(fake.count(), 2);
    assert_eq!(fake.window(0), fake.window(1));
    assert_eq!(*fake.durable.lock().unwrap(), Some(t(3600)));
    tx.send(true).unwrap();
    assert_eq!(task.await.unwrap(), StopReason::Shutdown);
}

#[tokio::test(start_paused = true)]
async fn server_retry_after_overrides_cap_and_no_early_advance() {
    let fake = Arc::new(Fake::new([
        Outcome::Error(JobError::Temporary {
            retry_after: Some(Duration::from_secs(60)),
        }),
        Outcome::Commit,
        Outcome::Error(JobError::Permanent),
    ]));
    let (tx, rx) = watch::channel(false);
    let task = start(
        fake.clone(),
        schedule(10, 5),
        Arc::new(Semaphore::new(1)),
        rx,
        9,
    );
    step(0).await;
    step(59).await;
    assert_eq!(fake.count(), 1);
    assert_eq!(*fake.durable.lock().unwrap(), None);
    step(1).await;
    assert_eq!(fake.count(), 2);
    assert_eq!(fake.time(1) - fake.time(0), Duration::from_secs(60));
    step(10).await;
    assert_eq!(task.await.unwrap(), StopReason::Permanent);
    drop(tx);
}

#[tokio::test(start_paused = true)]
async fn long_success_skips_missed_ticks_and_global_slots_are_bounded() {
    let fake = Arc::new(Fake::new([
        Outcome::Delay(Duration::from_secs(35)),
        Outcome::Commit,
    ]));
    let slots = Arc::new(Semaphore::new(1));
    let (tx, rx) = watch::channel(false);
    let task = start(fake.clone(), schedule(10, 60), slots.clone(), rx.clone(), 1);
    step(0).await;
    let second = Arc::new(Fake::new([Outcome::Commit]));
    let other = start(second.clone(), schedule(10, 60), slots.clone(), rx, 2);
    step(0).await;
    assert_eq!(slots.available_permits(), 0);
    assert_eq!(second.count(), 0);
    step(35).await;
    // At most one delayed tick per runner, not three catch-up requests.
    assert!(fake.count() <= 2);
    assert!(second.count() <= 2);
    assert_eq!(slots.available_permits(), 1);
    step(5).await;
    assert!(fake.count() <= 3);
    tx.send(true).unwrap();
    assert_eq!(task.await.unwrap(), StopReason::Shutdown);
    assert_eq!(other.await.unwrap(), StopReason::Shutdown);
}

#[tokio::test(start_paused = true)]
async fn shutdown_cancels_pending_fetch_and_releases_permit() {
    let fake = Arc::new(Fake::new([Outcome::Delay(Duration::from_secs(15))]));
    let slots = Arc::new(Semaphore::new(1));
    let (tx, rx) = watch::channel(false);
    let task = start(fake.clone(), schedule(30, 30), slots.clone(), rx, 1);
    step(0).await;
    assert_eq!(slots.available_permits(), 0);
    tx.send(true).unwrap();
    assert_eq!(task.await.unwrap(), StopReason::Shutdown);
    assert_eq!(slots.available_permits(), 1);
    assert_eq!(*fake.durable.lock().unwrap(), None);
}
