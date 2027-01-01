//! Tells the open pages which answers have changed, as Server-Sent Events, so
//! that they need not ask in case something is new.
use super::collect::{Collector, INTERVAL_MS};
use super::net::Local;
use axum::{
    Router,
    extract::State,
    response::{
        IntoResponse, Response,
        sse::{Event, Sse},
    },
    routing::get,
};
use chrono::Utc;
use futures_util::stream;
use serde::Serialize;
use std::{convert::Infallible, sync::Arc};
use tokio::{
    sync::watch,
    time::{Duration, Instant, sleep_until},
};

/// Values that arrive together are told of together, and a page is not made to
/// read again more often than this.
const GATHER: Duration = Duration::from_secs(1);
const SPACING: Duration = Duration::from_secs(5);
/// Something is sent at least this often, so that the page can tell a dead
/// connection from a quiet one. Proxies give up on a silent one after a minute.
const ALIVE: Duration = Duration::from_secs(20);

/// An answer that is worth asking for again.
///
/// - `europe`: `/api/v1/live/europe`
/// - `sweden`: `/api/v1/live/se`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub(super) enum Changed {
    Europe,
    Sweden,
}
const ALL: [Changed; 2] = [Changed::Europe, Changed::Sweden];

/// How many times each answer has changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Counts {
    pub europe: u64,
    pub sweden: u64,
}
impl Counts {
    fn of(self, answer: Changed) -> u64 {
        match answer {
            Changed::Europe => self.europe,
            Changed::Sweden => self.sweden,
        }
    }
}

/// One page's connection.
struct Listener {
    counts: watch::Receiver<Counts>,
    /// Turns true when the server is to stop, which waits for its connections.
    closing: watch::Receiver<bool>,
    /// What the page has been told of.
    told: Counts,
    interval: i64,
    /// When something was last sent, and when a change was.
    sent: Option<Instant>,
    changed: Option<Instant>,
}

/// The delivery interval that is running, by the clock on the wall.
fn interval() -> i64 {
    Utc::now().timestamp_millis().div_euclid(INTERVAL_MS)
}
fn next_interval() -> Instant {
    let gone = Utc::now().timestamp_millis().rem_euclid(INTERVAL_MS);
    Instant::now() + Duration::from_millis((INTERVAL_MS - gone).unsigned_abs())
}

impl Listener {
    fn new(mut counts: watch::Receiver<Counts>, closing: watch::Receiver<bool>) -> Self {
        let told = *counts.borrow_and_update();
        Self {
            counts,
            closing,
            told,
            interval: interval(),
            sent: None,
            changed: None,
        }
    }

    /// Waits for what to send next: the answers that have changed, or none to
    /// show that the connection is alive. `None` ends the connection.
    async fn next(&mut self) -> Option<Vec<Changed>> {
        // At once, so that the page knows that it is connected.
        let Some(sent) = self.sent else {
            self.sent = Some(Instant::now());
            return Some(Vec::new());
        };
        let alive = sent + ALIVE;
        // When to tell of what has changed, once something has.
        let mut tell = None;
        loop {
            let now = Instant::now();
            let interval = interval();
            let counts = *self.counts.borrow_and_update();
            let changed = if interval != self.interval {
                // Other prices apply from now on.
                ALL.to_vec()
            } else if tell.is_some_and(|at| at <= now) {
                let new = |answer: &Changed| counts.of(*answer) != self.told.of(*answer);
                ALL.into_iter().filter(new).collect()
            } else {
                Vec::new()
            };
            if !changed.is_empty() {
                (self.told, self.interval) = (counts, interval);
                (self.sent, self.changed) = (Some(now), Some(now));
                return Some(changed);
            }
            if alive <= now {
                self.sent = Some(now);
                return Some(changed);
            }
            if counts != self.told && tell.is_none() {
                let spaced = self.changed.map_or(now, |at| at + SPACING);
                tell = Some(spaced.max(now + GATHER));
            }
            let wake = tell.unwrap_or(alive).min(alive).min(next_interval());
            tokio::select! {
                _ = self.closing.wait_for(|closing| *closing) => return None,
                more = self.counts.changed() => more.ok()?,
                () = sleep_until(wake) => {}
            }
        }
    }
}

#[derive(Clone)]
struct Service {
    collector: Arc<Collector>,
    closing: watch::Receiver<bool>,
}

/// Follow what changes
///
/// A stream of Server-Sent Events that tells which answers are worth asking for
/// again; it holds no values itself. An empty list comes at once, and then at
/// least every 20 seconds as a sign of life. What changes while nobody listens
/// is not told afterwards, so read everything again after a break.
#[cfg_attr(test, utoipa::path(
    get,
    path = "/api/v1/live/changes",
    operation_id = "subscribeChanges",
    responses(
        (status = 200, description = "SSE stream; each unnamed data event contains a JSON array, initially and on heartbeat empty. No replay guarantee.", body = Vec<Changed>, content_type = "text/event-stream", headers(("X-Accel-Buffering" = String, description = "no"))),
        crate::error::responses::Denied,
    )
))]
async fn changes(_: Local, State(service): State<Service>) -> Response {
    let listener = Listener::new(service.collector.changes.subscribe(), service.closing);
    let events = stream::unfold(listener, |mut listener| async {
        let changed = listener.next().await?;
        let event = Event::default().json_data(changed);
        let event = event.expect("a list of names is valid JSON");
        Some((Ok::<_, Infallible>(event), listener))
    });
    // nginx would otherwise keep the events until it has a buffer full.
    (
        [("x-accel-buffering", "no"), ("cache-control", "no-store")],
        Sse::new(events),
    )
        .into_response()
}

pub(super) fn router(collector: Arc<Collector>, closing: watch::Receiver<bool>) -> Router {
    let service = Service { collector, closing };
    Router::new()
        .route("/api/v1/live/changes", get(changes))
        .with_state(service)
}

#[cfg(test)]
pub(super) fn openapi() -> utoipa::openapi::OpenApi {
    #[derive(utoipa::OpenApi)]
    #[openapi(paths(changes))]
    struct Api;
    <Api as utoipa::OpenApi>::openapi()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Server {
        counts: watch::Sender<Counts>,
        closing: watch::Sender<bool>,
    }
    fn connected() -> (Server, Listener) {
        let server = Server {
            counts: watch::Sender::default(),
            closing: watch::Sender::default(),
        };
        let mut listener = Listener::new(server.counts.subscribe(), server.closing.subscribe());
        // The time in the tests is not that of the wall.
        listener.interval = interval();
        (server, listener)
    }

    #[tokio::test(start_paused = true)]
    async fn changes_are_told_of_together_and_not_too_often() {
        let (server, mut page) = connected();
        assert_eq!(page.next().await, Some(vec![]));
        let begun = Instant::now();
        server.counts.send_modify(|c| c.europe += 1);
        server.counts.send_modify(|c| c.europe += 1);
        assert_eq!(page.next().await, Some(vec![Changed::Europe]));
        assert_eq!(begun.elapsed(), GATHER);
        server.counts.send_modify(|c| c.sweden += 1);
        assert_eq!(page.next().await, Some(vec![Changed::Sweden]));
        assert_eq!(begun.elapsed(), GATHER + SPACING);
    }

    #[tokio::test(start_paused = true)]
    async fn a_quiet_connection_shows_that_it_is_alive() {
        let (_server, mut page) = connected();
        page.next().await;
        let begun = Instant::now();
        assert_eq!(page.next().await, Some(vec![]));
        assert_eq!(begun.elapsed(), ALIVE);
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_delivery_interval_changes_everything_at_once() {
        let (_server, mut page) = connected();
        page.next().await;
        page.interval -= 1;
        let begun = Instant::now();
        assert_eq!(page.next().await, Some(ALL.to_vec()));
        assert_eq!(begun.elapsed(), Duration::ZERO);
    }

    #[tokio::test(start_paused = true)]
    async fn the_connection_ends_when_the_server_stops() {
        let (server, mut page) = connected();
        page.next().await;
        server.closing.send_replace(true);
        assert_eq!(page.next().await, None);
    }
}
