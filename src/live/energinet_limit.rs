//! Direct supplemental Energinet requests have their own durable host gate.
//! The Rebase Grid API (including Danish historical production) and every
//! other source deliberately keep their independent existing pacing.
use super::{
    net::Fetch,
    reach::{Failure, Reach},
};
use crate::store::{CooldownRecord, Store};
use chrono::{DateTime, Duration, Utc};
use futures_util::future::BoxFuture;
use reqwest::{Url, header::HeaderValue};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use tokio::time::Instant;

pub(super) const HOST: &str = "api.energidataservice.dk";
const JOB: &str = "se/flow/energinet";
const INITIAL: Duration = Duration::minutes(15);

const MAX_STREAK: i64 = 4;
const FALLBACK_MINUTES: [i64; 4] = [15, 30, 60, 120];

/// Transport failures are intentionally opaque aside from the HTTP status
/// category and the two scheduling headers. Never retain or log raw headers.
#[cfg_attr(test, derive(Debug))]
pub(super) struct TransportFailure {
    pub failure: Failure,
    pub retry_after: Option<HeaderValue>,
    pub server_date: Option<HeaderValue>,
}
impl From<Failure> for TransportFailure {
    fn from(failure: Failure) -> Self {
        Self {
            failure,
            retry_after: None,
            server_date: None,
        }
    }
}

pub(super) type Transport =
    Arc<dyn Fn(Url) -> BoxFuture<'static, Result<Vec<u8>, TransportFailure>> + Send + Sync>;
#[derive(Clone)]
struct Clock {
    wall: Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>,
    mono: Arc<dyn Fn() -> Instant + Send + Sync>,
}
impl Clock {
    fn system() -> Self {
        Self {
            wall: Arc::new(Utc::now),
            mono: Arc::new(Instant::now),
        }
    }
}

/// Persist upward-rounded whole seconds so a restart never loses a
/// fractional remainder of the wait.
fn round_up(at: DateTime<Utc>) -> DateTime<Utc> {
    if at.timestamp_subsec_nanos() == 0 {
        return at;
    }
    DateTime::from_timestamp(at.timestamp().saturating_add(1), 0)
        .unwrap_or(DateTime::<Utc>::MAX_UTC)
}

fn after(now: DateTime<Utc>, duration: Duration) -> DateTime<Utc> {
    round_up(
        now.checked_add_signed(duration)
            .unwrap_or(DateTime::<Utc>::MAX_UTC),
    )
}

fn date(header: &HeaderValue) -> Option<DateTime<Utc>> {
    let time = httpdate::parse_http_date(header.to_str().ok()?.trim()).ok()?;
    Some(DateTime::from(time))
}

/// A valid hint is a minimum, not a cap. A huge valid numeric delay saturates
/// to the latest representable deadline rather than wrapping around or
/// retrying early. With HTTP-date and a valid server Date, also honor their
/// relative delay when the local wall clock is ahead of the server.
fn retry_after(
    now: DateTime<Utc>,
    hint: Option<&HeaderValue>,
    server_date: Option<&HeaderValue>,
) -> Option<DateTime<Utc>> {
    let hint = hint?;
    let text = hint.to_str().ok()?.trim();
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        let delay = text.parse::<i64>().ok().and_then(Duration::try_seconds);
        return Some(delay.map_or(DateTime::<Utc>::MAX_UTC, |delay| after(now, delay)));
    }
    let absolute = date(hint)?;
    let relative = server_date.and_then(date).map_or(absolute, |server| {
        after(now, (absolute - server).max(Duration::zero()))
    });
    Some(absolute.max(relative))
}

/// The durable reservation has no automatic expiry. If a valid response deadline
/// was received but not committed before a crash, no finite assumed delay could
/// prove it safe to contact the source again. Only this sentinel is unresolved;
/// ordinary known deadlines (even very long ones) retain their actual time.
fn unresolved() -> DateTime<Utc> {
    DateTime::from_timestamp(DateTime::<Utc>::MAX_UTC.timestamp(), 0)
        .expect("last representable whole second")
}

fn fallback(streak: i64) -> Duration {
    Duration::minutes(FALLBACK_MINUTES[(streak.clamp(1, MAX_STREAK) - 1) as usize])
}

struct Deadline {
    record: CooldownRecord,
    /// None means too distant for a monotonic instant: fail closed.
    mono: Option<Instant>,
}
impl Deadline {
    fn new(record: CooldownRecord, wall: DateTime<Utc>, mono: Instant) -> Self {
        let wait = (record.not_before - wall).max(Duration::zero());
        let mono = if record.uncertain && record.not_before == unresolved() {
            None
        } else {
            wait.to_std().ok().and_then(|wait| mono.checked_add(wait))
        };
        Self { record, mono }
    }
    fn remaining(&self, wall: DateTime<Utc>, mono: Instant) -> Duration {
        let wall_wait = (self.record.not_before - wall).max(Duration::zero());
        let elapsed_wait = self.mono.map_or(Duration::MAX, |until| {
            Duration::from_std(until.saturating_duration_since(mono)).unwrap_or(Duration::MAX)
        });
        wall_wait.max(elapsed_wait)
    }
}

#[derive(Default)]
struct State {
    deadline: Option<Deadline>,
    in_flight: bool,
    /// Count a real rate limit or unresolved durable request as unavailable.
    /// A normal, live preflight reservation is not itself a source failure.
    reported: bool,
}

struct Inner {
    store: Store,
    transport: Transport,
    clock: Clock,
    reach: &'static Reach,
    state: Mutex<State>,
}

#[derive(Clone)]
pub(super) struct Reader(Arc<Inner>);

impl Reader {
    pub(super) async fn restore(
        store: Store,
        durable: bool,
        transport: Transport,
        reach: &'static Reach,
    ) -> Self {
        Self::with_clock(store, durable, transport, Clock::system(), reach).await
    }

    async fn with_clock(
        store: Store,
        durable: bool,
        transport: Transport,
        clock: Clock,
        reach: &'static Reach,
    ) -> Self {
        let reader = Self(Arc::new(Inner {
            store,
            transport,
            clock,
            reach,
            state: Mutex::default(),
        }));
        let now = reader.now();
        // An existing explicit record is authoritative. If the read fails,
        // never overwrite an unknown longer cooldown or contact this source.
        let restored = reader.0.store.source_cooldown().await;
        match restored {
            Ok(Some(record)) => {
                if record.uncertain && record.not_before == unresolved() {
                    eprintln!(
                        "{HOST}: unresolved interrupted direct request; operator verification required before retry."
                    );
                }
                reader.install(Some(record), true);
            }
            Err(_) => {
                eprintln!("{HOST}: cannot read source cooldown; direct reader deferred.");
                reader.install(
                    Some(CooldownRecord {
                        not_before: unresolved(),
                        streak: 0,
                        uncertain: true,
                    }),
                    true,
                );
            }
            Ok(None) => {
                // Older databases did not track Retry-After. A recent failed
                // source read, or no durable storage across process restarts,
                // warrants a conservative initial wait, not a startup burst.
                let previous = reader.0.store.fetched(JOB).await;
                let initial = match previous {
                    Ok(Some(mark)) if mark.failed => Some(after(now.max(mark.attempted), INITIAL)),
                    Ok(_) if !durable => Some(after(now, INITIAL)),
                    Ok(_) => None,
                    Err(_) => Some(unresolved()),
                };
                if let Some(not_before) = initial {
                    let record = CooldownRecord {
                        not_before,
                        streak: 0,
                        uncertain: true,
                    };
                    // A missing durable deadline cannot prove a 429; this
                    // conservative source pause is not a fabricated failure.
                    let reported = durable;
                    reader.install(Some(record), reported);
                    if !reader.0.store.set_source_cooldown(Some(record)).await {
                        reader.install(Some(record), true);
                    }
                }
            }
        }
        reader
    }

    fn now(&self) -> DateTime<Utc> {
        (self.0.clock.wall)()
    }

    fn mono(&self) -> Instant {
        (self.0.clock.mono)()
    }

    fn install(&self, record: Option<CooldownRecord>, reported: bool) {
        self.install_at(record, reported, self.now(), self.mono());
    }

    fn install_at(
        &self,
        record: Option<CooldownRecord>,
        reported: bool,
        wall: DateTime<Utc>,
        mono: Instant,
    ) {
        let mut state = self.0.state.lock().expect("never held across a panic");
        state.deadline = record.map(|r| Deadline::new(r, wall, mono));
        state.reported = reported;
        self.0.reach.cooling(HOST, reported);
    }

    pub(super) fn remaining(&self, now: DateTime<Utc>) -> Duration {
        let state = self.0.state.lock().expect("never held across a panic");
        // The outstanding normal request remains "reading"; its temporary
        // crash reservation is not a displayed cooldown or a reason to
        // postpone an ordinary current-view refresh.
        if state.in_flight {
            return Duration::zero();
        }
        state
            .deadline
            .as_ref()
            .map_or(Duration::zero(), |d| d.remaining(now, self.mono()))
    }

    pub(super) fn blocked(&self, now: DateTime<Utc>) -> bool {
        let state = self.0.state.lock().expect("never held across a panic");
        state.in_flight
            || state
                .deadline
                .as_ref()
                .is_some_and(|d| d.remaining(now, self.mono()) > Duration::zero())
    }

    /// Reserve one actual request before handing the collector its one-use
    /// Fetch. A denied/blocked reservation returns None before any attempt
    /// marker is saved. The durable uncertain deadline protects an ordinary
    /// crash/restart between initiating and recording the response.
    pub(super) async fn reserve(&self) -> Option<Reservation> {
        let now = self.now();
        let (previous, reported) = {
            let mut state = self.0.state.lock().expect("never held across a panic");
            if state.in_flight
                || state
                    .deadline
                    .as_ref()
                    .is_some_and(|d| d.remaining(now, self.mono()) > Duration::zero())
            {
                return None;
            }
            state.in_flight = true;
            (state.deadline.as_ref().map(|d| d.record), state.reported)
        };
        let reservation = CooldownRecord {
            not_before: unresolved(),
            streak: previous.map_or(0, |p| p.streak),
            uncertain: true,
        };
        let permit = Arc::new(Permit {
            reader: self.clone(),
            previous,
            reported,
            reservation,
            used: AtomicBool::new(false),
            finished: AtomicBool::new(false),
        });
        self.install(Some(reservation), reported);
        if !self.0.store.set_source_cooldown(Some(reservation)).await {
            // Do not issue an unprotected request when durable storage
            // cannot record its reservation. Other hosts are unaffected.
            // The request has not contacted the provider. Retry the local
            // reservation later without pretending an uncertain HTTP outcome.
            self.install(
                Some(CooldownRecord {
                    not_before: after(now, INITIAL),
                    ..reservation
                }),
                true,
            );
            return None;
        }
        let guard = permit.clone();
        let fetch: Fetch = Arc::new(move |url| {
            let permit = guard.clone();
            Box::pin(async move {
                if url.scheme() != "https"
                    || url.host_str() != Some(HOST)
                    || url.port_or_known_default() != Some(443)
                    || permit.used.swap(true, Ordering::SeqCst)
                {
                    return None;
                }
                let result = (permit.reader.0.transport)(url).await;
                permit.finish(result).await
            })
        });
        Some(Reservation { fetch, permit })
    }
}

pub(super) struct Reservation {
    fetch: Fetch,
    permit: Arc<Permit>,
}
impl std::ops::Deref for Reservation {
    type Target = Fetch;
    fn deref(&self) -> &Fetch {
        &self.fetch
    }
}
impl Reservation {
    /// A normal read can decide not to contact the source (e.g. rights expired
    /// after preflight). Unlike an interrupted request, this proves there was
    /// no network attempt, so restore the previous confirmed state.
    pub(super) async fn cancel_unused(&self) -> bool {
        let permit = &self.permit;
        if permit.used.swap(true, Ordering::SeqCst) {
            return false;
        }
        if permit
            .reader
            .0
            .store
            .set_source_cooldown(permit.previous)
            .await
        {
            permit.reader.install(permit.previous, permit.reported);
            permit.finished.store(true, Ordering::Release);
        }
        true
    }
}

struct Permit {
    reader: Reader,
    previous: Option<CooldownRecord>,
    reported: bool,
    reservation: CooldownRecord,
    used: AtomicBool,
    finished: AtomicBool,
}

impl Permit {
    async fn finish(&self, result: Result<Vec<u8>, TransportFailure>) -> Option<Vec<u8>> {
        let reader = &self.reader;
        let now = reader.now();
        let mono = reader.mono();
        let earlier = self.previous.map_or(0, |p| p.streak);
        let next = match &result {
            Ok(_) => None,
            Err(error) if error.failure == Failure::Status(429) => {
                let streak = (earlier + 1).min(MAX_STREAK);
                let fallback = after(now, fallback(streak));
                let deadline =
                    retry_after(now, error.retry_after.as_ref(), error.server_date.as_ref())
                        .map_or(fallback, |hint| hint.max(fallback));
                eprintln!("{HOST}: HTTP 429; direct source cooldown until {deadline}.");
                Some(CooldownRecord {
                    not_before: deadline,
                    streak,
                    uncertain: false,
                })
            }
            Err(_) if self.reported => {
                // A failed probe after rate limiting is not recovery. Keep
                // this host conservatively paused until another real attempt.
                Some(CooldownRecord {
                    not_before: after(now, fallback(earlier)),
                    streak: earlier,
                    uncertain: earlier == 0,
                })
            }
            Err(_) => None, // existing ordinary retry behavior before any 429
        };
        let actual = result.as_ref().map(|_| ()).map_err(|error| error.failure);
        reader.0.reach.log(HOST, actual);
        // Anchor a received hint to the response clock before any database
        // wait or possible wall-clock jump. The in-flight guard still holds.
        if next.is_some() {
            reader.install_at(next, true, now, mono);
        }
        if reader.0.store.set_source_cooldown(next).await {
            if next.is_none() {
                reader.install(None, false);
            }
        } else {
            // The previous durable preflight row has no expiry. A restart
            // cannot guess a safe deadline if this result never committed.
            // Here, the response is known: retain its full actual wait (or
            // a conservative local-write retry after a clear failed to save).
            let record = next.unwrap_or(CooldownRecord {
                not_before: after(now, INITIAL),
                streak: self.reservation.streak,
                uncertain: true,
            });
            reader.install_at(Some(record), true, now, mono);
        }
        self.finished.store(true, Ordering::Release);
        result.ok()
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut state = self
            .reader
            .0
            .state
            .lock()
            .expect("never held across a panic");
        state.in_flight = false;
        if !self.finished.load(Ordering::Acquire) {
            // A cancelled or abandoned reservation is unresolved; retain the
            // conservative deadline rather than allowing immediate retry.
            state.reported = true;
            self.reader.0.reach.cooling(HOST, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Answer;
    use std::{
        collections::VecDeque,
        sync::atomic::{AtomicI64, AtomicUsize},
    };

    fn start() -> DateTime<Utc> {
        "2027-01-01T12:00:00.500Z".parse().unwrap()
    }
    fn header(s: &'static str) -> HeaderValue {
        HeaderValue::from_static(s)
    }
    fn too_many(
        hint: Option<&'static str>,
        date: Option<&'static str>,
    ) -> Result<Vec<u8>, TransportFailure> {
        Err(TransportFailure {
            failure: Failure::Status(429),
            retry_after: hint.map(header),
            server_date: date.map(header),
        })
    }

    #[test]
    fn delta_and_http_date_are_lower_bounds_with_invalid_and_huge_safety() {
        let now = start();
        assert_eq!(
            retry_after(now, Some(&header("18000")), None),
            Some(after(now, Duration::hours(5)))
        );
        assert_eq!(
            retry_after(now, Some(&header("Fri, 01 Jan 2027 20:00:00 GMT")), None),
            Some("2027-01-01T20:00:00Z".parse().unwrap())
        );
        // Server date is behind the local clock: use the longer relative
        // wait rather than interpreting the date as already expired.
        assert_eq!(
            retry_after(
                now,
                Some(&header("Fri, 01 Jan 2027 10:30:00 GMT")),
                Some(&header("Fri, 01 Jan 2027 10:00:00 GMT"))
            ),
            Some(after(now, Duration::minutes(30)))
        );
        assert_eq!(
            retry_after(now, Some(&header("99999999999999999999999999")), None),
            Some(DateTime::<Utc>::MAX_UTC)
        );
        for h in ["", "-1", "3.5", "later", "invalid date"] {
            assert!(retry_after(now, Some(&HeaderValue::from_str(h).unwrap()), None).is_none());
        }
        assert!(retry_after(now, None, None).is_none());
        assert_eq!(
            (1..=6)
                .map(fallback)
                .map(|d| d.num_minutes())
                .collect::<Vec<_>>(),
            vec![15, 30, 60, 120, 120, 120]
        );
        assert_eq!(unresolved().timestamp(), 8210266876799);
        assert_eq!(after(now, Duration::seconds(1)).timestamp_subsec_nanos(), 0);
        assert!(after(now, Duration::seconds(1)) > now + Duration::seconds(1));
    }

    type Replies = Arc<Mutex<VecDeque<Result<Vec<u8>, TransportFailure>>>>;

    struct Fixture {
        wall: Arc<AtomicI64>,
        elapsed: Arc<AtomicI64>,
        calls: Arc<AtomicUsize>,
        responses: Replies,
        reach: &'static Reach,
    }

    impl Fixture {
        fn new() -> Self {
            Self {
                wall: Arc::new(AtomicI64::new(start().timestamp_millis())),
                elapsed: Arc::new(AtomicI64::new(0)),
                calls: Arc::new(AtomicUsize::new(0)),
                responses: Arc::default(),
                // An isolated Reach, never the application's shared static.
                reach: Box::leak(Box::new(Reach::new())),
            }
        }
        fn now(&self) -> DateTime<Utc> {
            DateTime::from_timestamp_millis(self.wall.load(Ordering::SeqCst)).unwrap()
        }
        fn clock(&self) -> Clock {
            let wall = self.wall.clone();
            let elapsed = self.elapsed.clone();
            let start = Instant::now();
            Clock {
                wall: Arc::new(move || {
                    DateTime::from_timestamp_millis(wall.load(Ordering::SeqCst)).unwrap()
                }),
                mono: Arc::new(move || {
                    start + std::time::Duration::from_millis(elapsed.load(Ordering::SeqCst) as u64)
                }),
            }
        }
        fn transport(&self) -> Transport {
            let calls = self.calls.clone();
            let responses = self.responses.clone();
            Arc::new(move |url| {
                assert_eq!(url.host_str(), Some(HOST));
                calls.fetch_add(1, Ordering::SeqCst);
                let result = responses
                    .lock()
                    .unwrap()
                    .pop_front()
                    .expect("only expected invented requests");
                Box::pin(async move { result })
            })
        }
        fn push(&self, reply: Result<Vec<u8>, TransportFailure>) {
            self.responses.lock().unwrap().push_back(reply);
        }
        async fn reader(&self, store: Store, durable: bool) -> Reader {
            Reader::with_clock(store, durable, self.transport(), self.clock(), self.reach).await
        }
        async fn advance(&self, duration: Duration) {
            self.wall
                .fetch_add(duration.num_milliseconds(), Ordering::SeqCst);
            self.elapsed
                .fetch_add(duration.num_milliseconds(), Ordering::SeqCst);
        }
        async fn request(
            &self,
            reader: &Reader,
            reply: Result<Vec<u8>, TransportFailure>,
        ) -> Option<Vec<u8>> {
            self.push(reply);
            let fetch = reader.reserve().await.expect("due request");
            let body =
                fetch(reqwest::Url::parse(&format!("https://{HOST}/synthetic")).unwrap()).await;
            drop(fetch);
            body
        }
    }

    #[tokio::test]
    async fn repeated_rate_limits_respect_header_and_escalate_without_early_network_calls() {
        let fixture = Fixture::new();
        let store = Store::in_memory().await.unwrap();
        let reader = fixture.reader(store.clone(), true).await;
        // A 5h hint is longer than every fallback; never shorten it.
        assert!(
            fixture
                .request(&reader, too_many(Some("18000"), None))
                .await
                .is_none()
        );
        let first = store.source_cooldown().await.unwrap().unwrap();
        assert_eq!(first.streak, 1);
        assert!(!first.uncertain);
        assert_eq!(first.not_before, after(fixture.now(), Duration::hours(5)));
        assert_eq!(fixture.reach.down(std::time::Instant::now()), 1);
        // Wall-clock jumping forward must not shorten elapsed delay.
        fixture
            .wall
            .fetch_add(Duration::hours(10).num_milliseconds(), Ordering::SeqCst);
        assert!(reader.reserve().await.is_none());
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
        // Elapsed wait alone also must not shorten a future wall deadline.
        fixture
            .wall
            .fetch_sub(Duration::hours(10).num_milliseconds(), Ordering::SeqCst);
        fixture
            .advance(Duration::hours(5) - Duration::seconds(1))
            .await;
        assert!(reader.reserve().await.is_none());
        fixture.advance(Duration::seconds(2)).await;
        // Invalid/missing hints increase on repeated real 429 responses.
        for (streak, delay) in [(2, 30), (3, 60), (4, 120), (4, 120)] {
            let until = after(fixture.now(), Duration::minutes(delay));
            assert!(
                fixture
                    .request(&reader, too_many(Some("not a date"), None))
                    .await
                    .is_none()
            );
            let state = store.source_cooldown().await.unwrap().unwrap();
            assert_eq!(state.streak, streak);
            assert_eq!(state.not_before, until);
            assert!(reader.reserve().await.is_none());
            fixture
                .advance(Duration::minutes(delay) + Duration::seconds(1))
                .await;
        }
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 5);
        // A different transport failure after a rate limit is not recovery.
        assert!(
            fixture
                .request(&reader, Err(Failure::Status(503).into()))
                .await
                .is_none()
        );
        assert_eq!(fixture.reach.down(std::time::Instant::now()), 1);
        fixture
            .advance(Duration::hours(2) + Duration::seconds(1))
            .await;
        assert_eq!(
            fixture
                .request(&reader, Ok(b"synthetic response".to_vec()))
                .await
                .unwrap(),
            b"synthetic response"
        );
        assert!(store.source_cooldown().await.unwrap().is_none());
        assert_eq!(fixture.reach.down(std::time::Instant::now()), 0);
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 7);
        // The gate itself never fabricates a fetch marker or observations.
        assert!(store.fetched(JOB).await.unwrap().is_none());
        assert!(store.persisted_backfill_states().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn durable_deadline_and_abandoned_reservation_survive_restart_and_clock_rollback() {
        let fixture = Fixture::new();
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("cooldown.sqlite");
        let store = Store::open(&db).await.unwrap();
        let reader = fixture.reader(store.clone(), true).await;
        assert!(
            fixture
                .request(
                    &reader,
                    too_many(Some("Fri, 01 Jan 2027 18:00:00 GMT"), None)
                )
                .await
                .is_none()
        );
        let saved = store.source_cooldown().await.unwrap().unwrap();
        assert_eq!(
            saved.not_before,
            "2027-01-01T18:00:00Z".parse::<DateTime<Utc>>().unwrap()
        );
        drop(reader);
        store.close().await;
        let store = Store::open(&db).await.unwrap();
        let restarted = fixture.reader(store.clone(), true).await;
        assert!(restarted.reserve().await.is_none());
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
        // Advance monotonic but roll the wall backwards, still blocked.
        fixture
            .elapsed
            .fetch_add(Duration::hours(8).num_milliseconds(), Ordering::SeqCst);
        fixture
            .wall
            .fetch_sub(Duration::hours(2).num_milliseconds(), Ordering::SeqCst);
        assert!(restarted.reserve().await.is_none());
        fixture
            .advance(Duration::hours(8) + Duration::seconds(1))
            .await;
        // Abandon an actual reservation before response (simulated shutdown).
        let reserved = restarted.reserve().await.unwrap();
        let uncertain = store.source_cooldown().await.unwrap().unwrap();
        assert!(uncertain.uncertain);
        assert_eq!(uncertain.not_before, unresolved());
        drop(reserved);
        drop(restarted);
        store.close().await;
        let store = Store::open(&db).await.unwrap();
        let restarted = fixture.reader(store.clone(), true).await;
        assert_eq!(store.source_cooldown().await.unwrap(), Some(uncertain));
        assert!(restarted.reserve().await.is_none());
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
        fixture.advance(Duration::days(365)).await;
        assert!(restarted.reserve().await.is_none());
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
        // Deliberate operator recovery, using an independently verified safe
        // deadline while the process is stopped; no automatic sentinel reset.
        drop(restarted);
        let safe = after(fixture.now(), Duration::hours(1));
        assert!(
            store
                .set_source_cooldown(Some(CooldownRecord {
                    not_before: safe,
                    ..uncertain
                }))
                .await
        );
        let restarted = fixture.reader(store.clone(), true).await;
        assert!(restarted.reserve().await.is_none());
        fixture
            .advance(Duration::hours(1) + Duration::seconds(1))
            .await;
        assert!(fixture.request(&restarted, Ok(vec![])).await.is_some());
        assert!(store.source_cooldown().await.unwrap().is_none());
        assert_eq!(fixture.reach.down(std::time::Instant::now()), 0);
    }

    #[tokio::test]
    async fn observed_long_hint_with_failed_commit_is_fail_closed_across_restart() {
        use sqlx::{
            Connection,
            sqlite::{SqliteConnectOptions, SqliteConnection},
        };
        let fixture = Fixture::new();
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("failed-result.sqlite");
        let store = Store::open(&db).await.unwrap();
        let reader = fixture.reader(store.clone(), true).await;
        let fetch = reader.reserve().await.unwrap();
        let reserved = store.source_cooldown().await.unwrap().unwrap();
        assert!(reserved.uncertain);
        assert_eq!(reserved.not_before, unresolved());
        // A real database write error only after the durable reservation.
        let options = SqliteConnectOptions::new().filename(&db);
        let mut external = SqliteConnection::connect_with(&options).await.unwrap();
        sqlx::raw_sql("CREATE TRIGGER synthetic_write_failure BEFORE UPDATE ON source_cooldowns WHEN NEW.streak > 0 BEGIN SELECT raise(ABORT,'synthetic write failure'); END;")
            .execute(&mut external).await.unwrap();
        fixture.push(too_many(Some("18000"), None));
        let url = Url::parse(&format!("https://{HOST}/synthetic")).unwrap();
        assert!(fetch(url).await.is_none());
        drop(fetch);
        assert!(store.write_health().failed);
        assert_eq!(store.source_cooldown().await.unwrap(), Some(reserved));
        assert!(reader.blocked(fixture.now()));
        fixture.advance(Duration::hours(4)).await;
        assert!(reader.blocked(fixture.now()));
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
        sqlx::raw_sql("DROP TRIGGER synthetic_write_failure")
            .execute(&mut external)
            .await
            .unwrap();
        external.close().await.unwrap();
        drop(reader);
        store.close().await;
        let store = Store::open(&db).await.unwrap();
        let restarted = fixture.reader(store.clone(), true).await;
        fixture.advance(Duration::days(30)).await;
        assert!(restarted.reserve().await.is_none());
        assert_eq!(store.source_cooldown().await.unwrap(), Some(reserved));
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn reservation_is_one_use_exclusive_and_never_targets_another_host() {
        let fixture = Fixture::new();
        let store = Store::in_memory().await.unwrap();
        let reader = fixture.reader(store.clone(), true).await;
        // Both readers may become due together, but only one can reserve.
        let (one, two) = tokio::join!(reader.reserve(), reader.reserve());
        assert_eq!(usize::from(one.is_some()) + usize::from(two.is_some()), 1);
        let fetch = one.or(two).expect("one reservation");
        assert!(reader.reserve().await.is_none());
        assert!(
            fetch(Url::parse("https://example.invalid/synthetic").unwrap())
                .await
                .is_none()
        );
        assert!(
            fetch(Url::parse(&format!("https://{HOST}:8443/synthetic")).unwrap())
                .await
                .is_none()
        );
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 0);
        fixture.push(Ok(b"body".to_vec()));
        let target = Url::parse(&format!("https://{HOST}/synthetic")).unwrap();
        let (one, two) = tokio::join!(fetch(target.clone()), fetch(target));
        assert_eq!(usize::from(one.is_some()) + usize::from(two.is_some()), 1);
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
        assert!(
            reader.reserve().await.is_none(),
            "until the whole reservation is dropped"
        );
        drop(fetch);
        assert!(store.source_cooldown().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn cancellation_during_real_mock_transport_retains_unresolved_reservation() {
        let fixture = Fixture::new();
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("cancelled.sqlite");
        let store = Store::open(&db).await.unwrap();
        let started = Arc::new(tokio::sync::Notify::new());
        let signal = started.clone();
        let transport: Transport = Arc::new(move |_| {
            signal.notify_one();
            Box::pin(std::future::pending())
        });
        let reader = Reader::with_clock(
            store.clone(),
            true,
            transport,
            fixture.clock(),
            fixture.reach,
        )
        .await;
        let fetch = reader.reserve().await.unwrap();
        let url = Url::parse(&format!("https://{HOST}/synthetic")).unwrap();
        let task = tokio::spawn(async move { fetch(url).await });
        started.notified().await;
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        let saved = store.source_cooldown().await.unwrap().unwrap();
        assert!(saved.uncertain);
        assert_eq!(saved.not_before, unresolved());
        assert!(reader.blocked(fixture.now()));
        assert!(store.fetched(JOB).await.unwrap().is_none());
        drop(reader);
        store.close().await;
        let reopened = Store::open(&db).await.unwrap();
        let restarted = fixture.reader(reopened.clone(), true).await;
        fixture.advance(Duration::days(365)).await;
        assert!(restarted.reserve().await.is_none());
        assert_eq!(reopened.source_cooldown().await.unwrap(), Some(saved));
    }

    #[tokio::test]
    async fn unused_normal_reservation_does_not_leave_an_unresolved_gate() {
        let fixture = Fixture::new();
        let store = Store::in_memory().await.unwrap();
        let reader = fixture.reader(store.clone(), true).await;
        let fetch = reader.reserve().await.unwrap();
        assert!(fetch.cancel_unused().await);
        assert!(!fetch.cancel_unused().await);
        drop(fetch);
        assert!(store.source_cooldown().await.unwrap().is_none());
        assert!(!reader.blocked(fixture.now()));
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 0);
        assert!(fixture.request(&reader, Ok(vec![])).await.is_some());
    }

    #[tokio::test]
    async fn known_huge_hint_is_not_an_unresolved_reservation() {
        let fixture = Fixture::new();
        let store = Store::in_memory().await.unwrap();
        let reader = fixture.reader(store.clone(), true).await;
        assert!(
            fixture
                .request(&reader, too_many(Some("9999999999999999999999999"), None))
                .await
                .is_none()
        );
        let known = store.source_cooldown().await.unwrap().unwrap();
        assert_eq!(known.not_before, unresolved());
        assert!(!known.uncertain);
        let restarted = fixture.reader(store, true).await;
        assert!(restarted.reserve().await.is_none());
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn old_failed_marker_and_no_durable_store_have_conservative_startup() {
        let fixture = Fixture::new();
        let store = Store::in_memory().await.unwrap();
        store
            .save_failure(JOB, fixture.now() - Duration::minutes(1))
            .await;
        let reader = fixture.reader(store.clone(), true).await;
        assert!(reader.reserve().await.is_none());
        assert_eq!(
            store.source_cooldown().await.unwrap().unwrap().not_before,
            after(fixture.now(), INITIAL)
        );
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 0);
        let another = Fixture::new();
        let memory = Store::in_memory().await.unwrap();
        let reader = another.reader(memory, false).await;
        assert!(reader.reserve().await.is_none());
        another.advance(INITIAL + Duration::seconds(1)).await;
        assert!(another.request(&reader, Ok(vec![])).await.is_some());
        assert_eq!(another.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn failed_reservation_write_never_contacts_source_or_fakes_attempt() {
        let fixture = Fixture::new();
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("read-only.sqlite");
        Store::open(&db).await.unwrap().close().await;
        let store = Store::open_read_only(&db).await.unwrap();
        let reader = fixture.reader(store.clone(), true).await;
        assert!(reader.reserve().await.is_none());
        assert!(reader.blocked(fixture.now()));
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 0);
        assert!(store.fetched(JOB).await.unwrap().is_none());
        assert!(store.source_cooldown().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn collector_uses_shared_gate_and_keeps_stored_values_without_fake_retry_attempts() {
        use super::super::{
            collect::Collector, grid::Pace, national::Exchanges, series::Keys, sources::Source,
        };
        let fixture = Fixture::new();
        // Keep these fixture timestamps aligned with Collector's real wall clock.
        fixture
            .wall
            .store(Utc::now().timestamp_millis(), Ordering::SeqCst);
        let store = Store::in_memory().await.unwrap();
        let reader = fixture.reader(store.clone(), true).await;
        let other_calls = Arc::new(AtomicUsize::new(0));
        let counted = other_calls.clone();
        let fake: Fetch = Arc::new(move |url| {
            assert_ne!(
                url.host_str(),
                Some(HOST),
                "generic path must not issue Energinet"
            );
            counted.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { None })
        });
        let collector = Collector::new(
            fake,
            Exchanges {
                energinet: Some(reader.clone()),
                ..Default::default()
            },
            Keys::default(),
            false,
            Arc::new(Pace::new(false)),
            store.clone(),
        );
        let spec = collector
            .specs
            .iter()
            .find(|s| s.own == Some(Source::Energinet))
            .unwrap();
        let other = collector
            .specs
            .iter()
            .find(|s| s.own == Some(Source::Svk))
            .unwrap();
        // Actual old stored sample (invented zero is real data). A failed
        // source must not delete it or create newer coverage.
        let key = spec.key(false);
        let end =
            DateTime::from_timestamp((Utc::now() - Duration::hours(1)).timestamp(), 0).unwrap();
        let from = end - Duration::minutes(5);
        let sample = crate::store::Value::new(from, end, 0.);
        store
            .save(
                Answer::new(&spec.job, vec![(key.clone(), vec![sample])]),
                end,
            )
            .await;
        fixture.push(too_many(Some("1200"), None));
        assert!(collector.refresh(spec).await);
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
        let failed = store.fetched(&spec.job).await.unwrap().unwrap();
        assert!(failed.failed);
        // Both specs sharing the job are held, even with direct explicit refresh.
        for own in collector
            .specs
            .iter()
            .filter(|s| s.own == Some(Source::Energinet))
        {
            assert!(!collector.refresh(own).await);
        }
        assert_eq!(store.fetched(&spec.job).await.unwrap(), Some(failed));
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
        assert!(reader.blocked(fixture.now()));
        let stored = store.read(key.measure, &key.area, from, end).await.unwrap();
        assert_eq!(stored[0].values[0].value, 0.);
        assert_eq!(stored[0].values[0].end, end);
        // Unrelated reader still actually uses its own transport path.
        assert!(collector.refresh(other).await);
        assert_eq!(other_calls.load(Ordering::SeqCst), 1);
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
    }
}
