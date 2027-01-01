//! Operational probes say whether this process can serve its retained data.
//! They never contact providers or reveal provider/job identifiers or paths.
use crate::store::{Store, WriteHealth};
use axum::{
    Json, Router,
    extract::State,
    http::{StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::{
    future::Future,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::watch, time::Instant};

const READ_DEADLINE: Duration = Duration::from_secs(2);
// The map dispatcher starts work without awaiting the source. Background
// turns may await several paced source requests or database operations.
const MAP_LAG: Duration = Duration::from_secs(120);
const BACKGROUND_LAG: Duration = Duration::from_secs(15 * 60);
const NO_COMPLETIONS: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum WorkerState {
    Disabled,
    Starting,
    Running,
    Stalled,
    Stopped,
    Failed,
}

struct Activity {
    state: WorkerState,
    tick: Option<(Instant, DateTime<Utc>)>,
    completed_at: Option<DateTime<Utc>>,
    error_at: Option<DateTime<Utc>>,
    last_turn_failed: bool,
    in_flight: usize,
    last_completion: Option<Instant>,
    completed_attempts: u64,
}

#[derive(Serialize)]
struct WorkerReport {
    state: WorkerState,
    last_tick_at: Option<DateTime<Utc>>,
    last_attempt_completed_at: Option<DateTime<Utc>>,
    last_error_at: Option<DateTime<Utc>>,
    last_turn_failed: bool,
    in_flight: usize,
    completed_attempts: u64,
}
impl WorkerReport {
    fn degraded(&self) -> bool {
        matches!(
            self.state,
            WorkerState::Stalled | WorkerState::Failed | WorkerState::Stopped
        ) || self.last_turn_failed
    }
}

#[derive(Clone)]
pub(super) struct Worker {
    activity: Arc<Mutex<Activity>>,
    max_lag: Duration,
}
impl Worker {
    pub(super) fn new(enabled: bool, max_lag: Duration) -> Self {
        Self {
            activity: Arc::new(Mutex::new(Activity {
                state: if enabled {
                    WorkerState::Starting
                } else {
                    WorkerState::Disabled
                },
                tick: enabled.then(|| (Instant::now(), Utc::now())),
                completed_at: None,
                error_at: None,
                last_turn_failed: false,
                in_flight: 0,
                last_completion: None,
                completed_attempts: 0,
            })),
            max_lag,
        }
    }
    pub(super) fn beat(&self) {
        let mut activity = self.activity.lock().expect("never held across a panic");
        activity.tick = Some((Instant::now(), Utc::now()));
    }
    /// A completed attempted read is not proof of complete measurements.
    pub(super) fn completed(&self, failed: bool) {
        let mut activity = self.activity.lock().expect("never held across a panic");
        let now = Utc::now();
        activity.completed_at = Some(now);
        activity.last_completion = Some(Instant::now());
        activity.completed_attempts = activity.completed_attempts.saturating_add(1);
        activity.last_turn_failed = failed;
        if failed {
            activity.error_at = Some(now);
        }
    }
    /// Track concurrent map refreshes as well as dispatcher's own heartbeat.
    /// A dispatcher can still tick while all its spawned reads are blocked.
    pub(super) fn attempt(&self) -> Attempt {
        let mut activity = self.activity.lock().expect("never held across a panic");
        if activity.in_flight == 0 {
            activity.last_completion = Some(Instant::now());
        }
        activity.in_flight += 1;
        Attempt(Some(self.clone()))
    }
    fn attempt_done(&self, failed: bool) {
        {
            let mut activity = self.activity.lock().expect("never held across a panic");
            activity.in_flight -= 1;
        }
        self.completed(failed);
    }
    fn set_state(&self, state: WorkerState) {
        self.activity
            .lock()
            .expect("never held across a panic")
            .state = state;
    }
    fn report(&self) -> WorkerReport {
        let activity = self.activity.lock().expect("never held across a panic");
        let stalled = matches!(activity.state, WorkerState::Running | WorkerState::Starting)
            && (activity
                .tick
                .is_some_and(|(tick, _)| tick.elapsed() > self.max_lag)
                || (activity.in_flight > 0
                    && activity
                        .last_completion
                        .is_some_and(|at| at.elapsed() > NO_COMPLETIONS)));
        WorkerReport {
            state: if stalled {
                WorkerState::Stalled
            } else {
                activity.state
            },
            last_tick_at: activity.tick.map(|(_, at)| at),
            last_attempt_completed_at: activity.completed_at,
            last_error_at: activity.error_at,
            last_turn_failed: activity.last_turn_failed,
            in_flight: activity.in_flight,
            completed_attempts: activity.completed_attempts,
        }
    }
    /// Observe the lifetime of the task, including unwind/cancellation. The
    /// worker's own loops update progress; a timer independent of them would
    /// conceal a hung worker. Normal shutdown is not a failed provider attempt.
    pub(super) async fn run(
        self,
        mut closing: watch::Receiver<bool>,
        work: impl Future<Output = ()>,
    ) {
        struct Guard(Worker, bool);
        impl Drop for Guard {
            fn drop(&mut self) {
                self.0.set_state(if self.1 {
                    WorkerState::Stopped
                } else {
                    WorkerState::Failed
                });
            }
        }
        self.set_state(WorkerState::Running);
        self.beat();
        let mut guard = Guard(self.clone(), false);
        guard.1 = tokio::select! {
            biased;
            _ = closing.wait_for(|closed| *closed) => true,
            _ = work => false,
        };
        // An unexpected return (or task panic) remains visible as a failure.
        drop(guard);
    }
}

/// A panic/aborted refresh is visible, rather than silently leaving a job
/// unaccounted for. No source-failure marker is written by this observer.
pub(super) struct Attempt(Option<Worker>);
impl Attempt {
    pub(super) fn finish(mut self, failed: bool) {
        if let Some(worker) = self.0.take() {
            worker.attempt_done(failed);
        }
    }
}
impl Drop for Attempt {
    fn drop(&mut self) {
        if let Some(worker) = self.0.take() {
            worker.attempt_done(true);
        }
    }
}

#[derive(Clone)]
pub struct Health {
    store: Store,
    offline: bool,
    durable: bool,
    pub(super) map: Worker,
    pub(super) background: Worker,
}
impl Health {
    pub(super) fn new(store: Store, offline: bool, durable: bool, background: bool) -> Self {
        Self {
            store,
            offline,
            durable,
            map: Worker::new(!offline, MAP_LAG),
            background: Worker::new(!offline && background, BACKGROUND_LAG),
        }
    }
    pub(crate) fn router(self) -> Router {
        Router::new()
            .route("/health/ready", get(ready))
            .method_not_allowed_fallback(|| async { crate::error::ApiError::METHOD })
            .with_state(self)
    }
}

#[derive(Serialize)]
struct Readiness {
    status: &'static str,
    mode: &'static str,
    failing_sources: usize,
    degraded: bool,
    offline: bool,
    durable: bool,
    rights_current: bool,
    storage: StorageReport,
    map: WorkerReport,
    background: WorkerReport,
}
#[derive(Serialize)]
struct StorageReport {
    readable: bool,
    write_enabled: bool,
    unpersisted_jobs: usize,
    #[serde(flatten)]
    writes: WriteHealth,
}
async fn ready(State(health): State<Health>) -> impl IntoResponse {
    let readable = health.store.readable(READ_DEADLINE).await;
    let writes = health.store.write_health();
    let unpersisted_jobs = health.store.unpersisted_jobs();
    let write_enabled = !health.store.is_read_only();
    let map = health.map.report();
    let background = health.background.report();
    let rights_current = super::collect::reviewed();
    let failing_sources = super::failing_sources();
    let degraded = !readable
        || (write_enabled && (writes.failed || unpersisted_jobs > 0))
        || failing_sources > 0
        || !rights_current
        || map.degraded()
        || background.degraded();
    let code = if readable {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    let report = Readiness {
        status: if readable { "ok" } else { "unavailable" },
        mode: "private-live",
        failing_sources,
        degraded,
        offline: health.offline,
        durable: health.durable,
        rights_current,
        storage: StorageReport {
            readable,
            write_enabled,
            writes,
            unpersisted_jobs,
        },
        map,
        background,
    };
    (code, [(header::CACHE_CONTROL, "no-store")], Json(report))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn worker_progress_and_stall_are_independent_of_wall_clock() {
        let worker = Worker::new(true, Duration::from_secs(10));
        assert!(worker.report().state == WorkerState::Starting);
        let (close, closing) = watch::channel(false);
        let running = tokio::spawn(worker.clone().run(closing, std::future::pending()));
        tokio::task::yield_now().await;
        assert!(!worker.report().degraded());
        tokio::time::advance(Duration::from_secs(11)).await;
        assert!(worker.report().state == WorkerState::Stalled);
        worker.beat();
        worker.completed(true);
        assert!(worker.report().degraded());
        worker.completed(false);
        assert!(!worker.report().degraded());
        assert!(worker.report().last_error_at.is_some());
        close.send_replace(true);
        running.await.unwrap();
        assert!(worker.report().state == WorkerState::Stopped);
    }
    #[tokio::test]
    async fn unexpected_worker_return_and_panic_are_visible() {
        let worker = Worker::new(true, Duration::from_secs(10));
        let (_close, closing) = watch::channel(false);
        worker.clone().run(closing.clone(), async {}).await;
        assert!(worker.report().state == WorkerState::Failed);
        let failed = tokio::spawn(
            worker
                .clone()
                .run(closing, async { panic!("synthetic failure") }),
        );
        assert!(failed.await.unwrap_err().is_panic());
        assert!(worker.report().state == WorkerState::Failed);
    }

    #[tokio::test(start_paused = true)]
    async fn dispatcher_heartbeat_does_not_hide_blocked_refreshes() {
        let worker = Worker::new(true, MAP_LAG);
        let blocked = worker.attempt();
        tokio::time::advance(NO_COMPLETIONS + Duration::from_secs(1)).await;
        worker.beat();
        assert!(worker.report().state == WorkerState::Stalled);
        drop(blocked); // observes a cancelled/panicked refresh
        let report = worker.report();
        assert_eq!(report.in_flight, 0);
        assert_eq!(report.completed_attempts, 1);
        assert!(report.last_turn_failed);
        worker.attempt().finish(false);
        assert!(!worker.report().degraded());
    }

    async fn probe(app: &Router, path: &str) -> (StatusCode, serde_json::Value) {
        use axum::{
            body::{Body, to_bytes},
            http::Request,
        };
        use tower::ServiceExt;
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .header("host", "localhost")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 65_536).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    #[tokio::test]
    async fn actual_probe_reports_database_failure_separately_from_liveness() {
        use sqlx::{
            Connection,
            sqlite::{SqliteConnectOptions, SqliteConnection},
        };
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("readiness.sqlite");
        drop(Store::open(&file).await.unwrap());
        let (_close, closing) = watch::channel(false);
        let (live, health) = super::super::router_with_health(
            true,
            None,
            None,
            None,
            None,
            Some(file.clone().into()),
            closing,
        )
        .await
        .unwrap();
        let app = crate::http::router_with_health(crate::basemap::Basemap::unavailable(), health)
            .merge(live);
        let (status, body) = probe(&app, "/health/ready").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["status"], "ok");
        assert_eq!(body["offline"], true);
        assert_eq!(body["storage"]["readable"], true);
        assert_eq!(body["storage"]["write_enabled"], false);
        assert_eq!(body["map"]["state"], "disabled");
        assert_eq!(body["background"]["state"], "disabled");
        let mut external =
            SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&file))
                .await
                .unwrap();
        sqlx::query("DROP TABLE observations")
            .execute(&mut external)
            .await
            .unwrap();
        external.close().await.unwrap();
        assert_eq!(
            probe(&app, "/api/v1/live/coverage").await.0,
            StatusCode::SERVICE_UNAVAILABLE
        );
        let (status, body) = probe(&app, "/health/ready").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["status"], "unavailable");
        assert_eq!(body["storage"]["readable"], false);
        assert_eq!(probe(&app, "/health/live").await.0, StatusCode::OK);
        // Startup must now reject the same incomplete current-version DB.
        assert!(Store::open(&file).await.is_err());
    }

    #[tokio::test]
    async fn readiness_is_bounded_even_while_the_only_reader_is_busy() {
        let store = Store::in_memory().await.unwrap();
        let health = Health::new(store.clone(), false, false, false);
        let app = crate::http::router_with_health(crate::basemap::Basemap::unavailable(), health);
        let reader = store.reader_pool().acquire().await.unwrap();
        let (status, _) = tokio::time::timeout(
            READ_DEADLINE + Duration::from_secs(1),
            probe(&app, "/health/ready"),
        )
        .await
        .unwrap();
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(probe(&app, "/health/live").await.0, StatusCode::OK);
        drop(reader);
        assert_eq!(probe(&app, "/health/ready").await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn collector_failure_degrades_but_does_not_make_readable_database_unready() {
        let store = Store::in_memory().await.unwrap();
        let health = Health::new(store, false, false, true);
        let (_close, rx) = watch::channel(false);
        health.map.clone().run(rx, async {}).await;
        let app = crate::http::router_with_health(crate::basemap::Basemap::unavailable(), health);
        let (status, body) = probe(&app, "/health/ready").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["degraded"], true);
        assert_eq!(body["map"]["state"], "failed");
        assert_eq!(body["storage"]["readable"], true);
    }

    #[tokio::test]
    async fn graceful_shutdown_does_not_wait_forever_for_an_open_event_stream() {
        let (close, closing) = watch::channel(false);
        let (live, health) = super::super::router_with_health(
            true,
            None,
            None,
            None,
            None,
            Some(std::ffi::OsString::new()),
            closing,
        )
        .await
        .unwrap();
        let app = crate::http::router_with_health(crate::basemap::Basemap::unavailable(), health)
            .merge(live);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (stop, shutdown) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = shutdown.await;
                    close.send_replace(true);
                })
                .await
                .unwrap();
        });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let mut stream = client
            .get(format!("http://{addr}/api/v1/live/changes"))
            .send()
            .await
            .unwrap();
        assert_eq!(stream.status(), StatusCode::OK);
        assert!(stream.chunk().await.unwrap().is_some());
        stop.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(2), server)
            .await
            .unwrap()
            .unwrap();
        // The stream was not disconnected by the client to make the test pass.
        assert!(stream.chunk().await.unwrap().is_none());
    }
}
