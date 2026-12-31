//! The Rebase Grid API: one strict reader of its pages and one pace that all
//! views share, since the limit counts every request from here.
use super::net::{Fetch, Post, iso, url};
use super::parse::steps;
use crate::store::Value;
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::Arc};
use tokio::{sync::Mutex, time::Instant};

pub(super) const HOST: &str = "grid.rebase.energy";
pub(super) const API: &str = "https://grid.rebase.energy/api/v1";

/// One provider's series of an entity, and the unit it must have.
#[derive(Clone, Copy)]
pub(super) struct Wanted<'a> {
    pub entity: &'a str,
    pub name: &'a str,
    pub provider: &'a str,
    pub unit: &'a str,
}

/// One series as the API sends it, alone or among several.
#[derive(Deserialize)]
pub(super) struct Series {
    pub entity: String,
    pub name: String,
    pub provider: String,
    unit: Option<String>,
    resolution: Option<String>,
    points: Option<Vec<Row>>,
    /// Set instead of values when the API could not read this one series.
    error: Option<serde_json::Value>,
}
#[derive(Deserialize)]
struct Row {
    valid_time: DateTime<Utc>,
    value: Option<f64>,
}

impl Series {
    pub fn failed(&self) -> bool {
        self.error.is_some()
    }
    pub fn is_empty(&self) -> bool {
        self.points.as_ref().is_none_or(Vec::is_empty)
    }

    /// The values by time, each as long as the page is labelled. Null values
    /// are gaps. `None` if it is not what was asked for.
    pub fn values(&self, unit: &str) -> Option<Vec<Value>> {
        let step = match self.resolution.as_deref()? {
            "PT1S" => Duration::seconds(1),
            "PT5S" => Duration::seconds(5),
            "PT10S" => Duration::seconds(10),
            "PT15S" => Duration::seconds(15),
            "PT1M" => Duration::minutes(1),
            "PT5M" => Duration::minutes(5),
            "PT15M" => Duration::minutes(15),
            "PT30M" => Duration::minutes(30),
            "PT60M" | "PT1H" => Duration::hours(1),
            _ => return None,
        };
        if self.unit.as_deref()? != unit {
            return None;
        }
        let mut values = BTreeMap::new();
        for row in self.points.as_ref()? {
            let Some(value) = row.value else { continue };
            if !value.is_finite() || value.abs() >= 1e7 {
                return None;
            }
            let value = Value::new(row.valid_time, row.valid_time + step, value);
            if values.insert(row.valid_time, value).is_some() {
                return None;
            }
        }
        Some(values.into_values().collect())
    }
}

/// The page's values, if it holds exactly the wanted series.
fn page(body: &[u8], wanted: Wanted) -> Option<Vec<Value>> {
    let series: Series = serde_json::from_slice(body).ok()?;
    let same = series.entity == wanted.entity
        && series.name == wanted.name
        && series.provider == wanted.provider;
    (same && !series.failed()).then(|| series.values(wanted.unit))?
}

/// Reads one series over a range, with the lengths that the page is labelled with.
pub(super) async fn labelled(
    fetch: &Fetch,
    wanted: Wanted<'_>,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Option<Vec<Value>> {
    let Wanted { entity, name, .. } = wanted;
    let body = fetch(url(
        &format!("{API}/entities/{entity}/timeseries/{name}/values"),
        &[
            ("provider", wanted.provider),
            ("start", &iso(start)),
            ("end", &iso(end)),
        ],
    ))
    .await?;
    page(&body, wanted)
}

/// Reads one series over a range, with the lengths that the values show.
pub(super) async fn values(
    fetch: &Fetch,
    wanted: Wanted<'_>,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Option<Vec<Value>> {
    labelled(fetch, wanted, start, end).await.map(timed)
}

/// The same values with the lengths that the distances between them show,
/// because a series labelled as quarters can hold hours.
pub(super) fn timed(mut values: Vec<Value>) -> Vec<Value> {
    values.sort_by_key(|v| v.start);
    let starts: Vec<_> = values.iter().map(|v| v.start).collect();
    for (i, value) in values.iter_mut().enumerate() {
        // Its own label stands in where the neighbours do not tell.
        let near = i.saturating_sub(1)..(i + 2).min(starts.len());
        let label = value.end - value.start;
        value.end = value.start + steps(&starts[near.clone()], label)[i - near.start];
    }
    values
}

/// What somebody waits for is not asked for at all if its turn is further away,
/// which is a failed read like one that the API turns down.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(20);

/// When the API may be asked, counted in series: it charges one request for
/// many series as many. Some can be read at once; after that they are spaced.
pub(super) struct Pace {
    pub spacing: std::time::Duration,
    burst: u32,
    /// When all series so far would have been read, had they been spaced.
    even: Mutex<Option<Instant>>,
    /// Held by the one that waits for the next spare turn.
    next: Mutex<()>,
    /// Held by the one of the less urgent that has come so far as to wait for
    /// `next`; the others queue here, where the urgent pass them.
    later: Mutex<()>,
}

impl Pace {
    /// The keyed tier allows 240 series a minute, the open tier 20 per address.
    pub fn new(keyed: bool) -> Self {
        let (spacing, burst) = if keyed { (300, 40) } else { (5500, 8) };
        Self::of(std::time::Duration::from_millis(spacing), burst)
    }
    pub fn of(spacing: std::time::Duration, burst: u32) -> Self {
        Self {
            spacing,
            burst,
            even: Mutex::default(),
            next: Mutex::default(),
            later: Mutex::default(),
        }
    }

    /// Waits for a turn to read so many series and takes it, unless it is too
    /// far away.
    async fn turn(&self, series: u32) -> bool {
        let wait = {
            let mut even = self.even.lock().await;
            let now = Instant::now();
            let due = even.map_or(now, |even| even.max(now));
            // More than fits at once goes when all of the burst is free.
            let room = self.burst.saturating_sub(series);
            let wait = (due - now).saturating_sub(self.spacing * room);
            if wait > PATIENCE {
                return false;
            }
            *even = Some(due + self.spacing * series);
            wait
        };
        tokio::time::sleep(wait).await;
        true
    }

    /// Waits for a turn that nobody else wants, for what is read unasked. What
    /// somebody waits for goes before it, however much there is to collect, and
    /// what is `urgent` before the rest of that.
    pub async fn spare(&self, urgent: bool) {
        let _later = match urgent {
            true => None,
            false => Some(self.later.lock().await),
        };
        let _next = self.next.lock().await;
        loop {
            let busy = {
                let mut even = self.even.lock().await;
                let now = Instant::now();
                match *even {
                    Some(until) if until > now => until,
                    _ => {
                        *even = Some(now + self.spacing);
                        return;
                    }
                }
            };
            tokio::time::sleep_until(busy).await;
        }
    }
    /// Take an idle turn first. Under sustained live failures one bounded turn
    /// may be reserved after waiting 25 seconds; this prevents starvation
    /// without bypassing the shared budget or borrowing against its burst.
    async fn background_turn(&self, series: u32) -> bool {
        let until = Instant::now() + std::time::Duration::from_secs(25);
        loop {
            if let (Ok(_later), Ok(_next)) = (self.later.try_lock(), self.next.try_lock()) {
                let mut even = self.even.lock().await;
                let now = Instant::now();
                if even.is_none_or(|due| due <= now) {
                    *even = Some(now + self.spacing * series);
                    return true;
                }
            }
            if Instant::now() >= until {
                // The ordinary collector reserves only one series at a time.
                // Claim a small fair share after other reservations, no burst.
                let due = {
                    let mut even = self.even.lock().await;
                    let now = Instant::now();
                    let due = even.map_or(now, |at| at.max(now));
                    if due - now > PATIENCE {
                        return false;
                    }
                    *even = Some(due + self.spacing * series);
                    due
                };
                tokio::time::sleep_until(due).await;
                return true;
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    }
}

/// The same requests, with those to the Grid API at its pace.
pub(super) fn paced(fetch: Fetch, post: Post, pace: Arc<Pace>) -> (Fetch, Post) {
    let post_pace = pace.clone();
    let paced_fetch: Fetch = Arc::new(move |url| {
        let (fetch, pace) = (fetch.clone(), pace.clone());
        Box::pin(async move {
            if url.host_str() == Some(HOST) && !pace.turn(1).await {
                return None;
            }
            fetch(url).await
        })
    });
    let paced_post: Post = Arc::new(move |url, json| {
        let (post, pace) = (post.clone(), post_pace.clone());
        Box::pin(async move {
            if url.host_str() == Some(HOST) && !pace.turn(series_in(&json)).await {
                return None;
            }
            post(url, json).await
        })
    });
    (paced_fetch, paced_post)
}

/// A separate reader for unattended work only. A refusal here is deferral,
/// not a failed source. Direct sources still use their ordinary fixed routes.
pub(super) fn background(
    fetch: Fetch,
    post: Post,
    pace: Arc<Pace>,
    deferred: Arc<std::sync::atomic::AtomicBool>,
) -> (Fetch, Post) {
    use std::sync::atomic::Ordering;
    let (post_pace, post_deferred) = (pace.clone(), deferred.clone());
    let get: Fetch = Arc::new(move |url| {
        let (fetch, pace, deferred) = (fetch.clone(), pace.clone(), deferred.clone());
        Box::pin(async move {
            if url.host_str() == Some(HOST) && !pace.background_turn(1).await {
                deferred.store(true, Ordering::Relaxed);
                return None;
            }
            fetch(url).await
        })
    });
    let put: Post = Arc::new(move |url, json| {
        let (post, pace, deferred) = (post.clone(), post_pace.clone(), post_deferred.clone());
        Box::pin(async move {
            if url.host_str() == Some(HOST) && !pace.background_turn(series_in(&json)).await {
                deferred.store(true, Ordering::Relaxed);
                return None;
            }
            post(url, json).await
        })
    });
    (get, put)
}

/// How many series a many-series query asks for.
fn series_in(query: &[u8]) -> u32 {
    #[derive(Deserialize)]
    struct Query {
        series: Vec<serde::de::IgnoredAny>,
    }
    let count = serde_json::from_slice(query).map_or(1, |q: Query| q.series.len());
    count.clamp(1, 1000) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const WANTED: Wanted = Wanted {
        entity: "SE-SE1",
        name: "n",
        provider: "entsoe",
        unit: "MW",
    };

    #[tokio::test(start_paused = true)]
    async fn background_uses_only_spare_budget_and_counts_all_requested_series() {
        let spacing = std::time::Duration::from_secs(2);
        let pace = Pace::of(spacing, 4);
        let start = Instant::now();
        assert!(pace.background_turn(2).await);
        assert_eq!(*pace.even.lock().await, Some(start + spacing * 2));
        // A live request can enter the normal burst without waiting for the
        // low-priority worker; do not let background reserve a future turn.
        assert!(pace.turn(1).await);
        let next = pace.next.lock().await;
        assert!(pace.background_turn(1).await);
        assert!(
            Instant::now() >= start + std::time::Duration::from_secs(25),
            "waits for ordinary work first but does not starve under recurring pressure"
        );
        assert_eq!(*pace.even.lock().await, Some(Instant::now() + spacing));
        drop(next);
        assert!(pace.background_turn(1).await);
    }

    #[test]
    fn a_page_must_hold_the_exact_series_and_keeps_its_gaps() {
        let body = |field: &str, value: serde_json::Value| {
            let mut page = json!({"entity":"SE-SE1","name":"n","provider":"entsoe","unit":"MW",
                "resolution":"PT15M","points":[{"valid_time":"2025-01-01T00:00:00Z","value":1.5},
                {"valid_time":"2025-01-01T00:15:00Z","value":null}]});
            page[field] = value;
            serde_json::to_vec(&page).unwrap()
        };
        let read = |field: &str, value| page(&body(field, value), WANTED);
        let values = read("unit", json!("MW")).unwrap();
        assert_eq!((values.len(), values[0].value), (1, 1.5));
        for (field, wrong) in [
            ("unit", json!("GW")),
            ("entity", json!("SE-SE2")),
            ("name", json!("m")),
            ("provider", json!("jao")),
            ("resolution", json!("P1D")),
            ("error", json!("no")),
            ("points", json!(null)),
        ] {
            assert!(read(field, wrong).is_none(), "{field}");
        }
        let at = "2025-01-01T00:00:00Z";
        let twice = json!([{"valid_time": at, "value": 1}, {"valid_time": at, "value": 2}]);
        assert!(read("points", twice).is_none());
        assert!(read("points", json!([{"valid_time": at, "value": 1e8}])).is_none());
    }

    #[test]
    fn a_series_labelled_as_quarters_can_hold_hours() {
        let at = |minutes| DateTime::UNIX_EPOCH + Duration::minutes(minutes);
        let value = |minutes| Value::new(at(minutes), at(minutes + 15), 1.0);
        let ends: Vec<_> = timed([0, 60, 120, 135].map(value).to_vec())
            .iter()
            .map(|v| (v.end - v.start).num_minutes())
            .collect();
        assert_eq!(ends, [60, 60, 15, 15]);
        let alone = timed(vec![value(0)]);
        assert_eq!(alone[0].end, at(15));
    }

    #[tokio::test(start_paused = true)]
    async fn all_requests_to_the_api_share_one_pace() {
        let calls = Arc::new(AtomicUsize::new(0));
        let (seen, posted) = (calls.clone(), calls.clone());
        let fetch: Fetch = Arc::new(move |_| {
            seen.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { None })
        });
        let post: Post = Arc::new(move |_, _| {
            posted.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { None })
        });
        let second = std::time::Duration::from_secs(1);
        let pace = Arc::new(Pace::of(second, 3));
        let (fetch, post) = paced(fetch, post, pace.clone());
        let started = Instant::now();
        // Three at once, then one a second, whichever way they are made.
        for _ in 0..3 {
            fetch(url(API, &[])).await;
        }
        assert_eq!(started.elapsed(), std::time::Duration::ZERO);
        let many = |n| serde_json::to_vec(&json!({"series": vec![json!({}); n]})).unwrap();
        post(url(API, &[]), many(1)).await;
        assert_eq!(started.elapsed(), second);
        fetch(url(API, &[])).await;
        assert_eq!(started.elapsed(), second * 2);
        // Another host does not wait.
        fetch(url("https://example.org", &[])).await;
        assert_eq!(started.elapsed(), second * 2);
        assert_eq!(calls.load(Ordering::SeqCst), 6);
        // Collecting waits until the five requests are evened out, and then
        // keeps the pace. A request that somebody makes goes before it.
        pace.spare(false).await;
        assert_eq!(started.elapsed(), second * 5);
        // Many series in one request count as many.
        post(url(API, &[]), many(3)).await;
        assert_eq!(started.elapsed(), second * 6);
        let collected = async {
            tokio::join!(pace.spare(false), pace.spare(true));
            started.elapsed()
        };
        let asked = async {
            fetch(url(API, &[])).await;
            started.elapsed()
        };
        let (collected, asked) = tokio::join!(collected, asked);
        assert_eq!((asked, collected), (second * 7, second * 11));
        // Nobody waits for a turn that is far away.
        post(url(API, &[]), many(30)).await;
        let (made, since) = (calls.load(Ordering::SeqCst), started.elapsed());
        assert!(fetch(url(API, &[])).await.is_none());
        assert_eq!(
            (calls.load(Ordering::SeqCst), started.elapsed()),
            (made, since)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn what_is_urgent_passes_a_long_queue() {
        let second = std::time::Duration::from_secs(1);
        let pace = Pace::of(second, 1);
        let started = Instant::now();
        let turn = async |urgent| {
            pace.spare(urgent).await;
            started.elapsed()
        };
        let many = futures_util::future::join_all((0..20).map(|_| turn(false)));
        let (others, urgent) = tokio::join!(many, async {
            tokio::time::sleep(second * 3 / 2).await;
            turn(true).await
        });
        // Only the one whose turn was next goes before it.
        assert_eq!(urgent, second * 3);
        assert_eq!(others.last(), Some(&(second * 20)));
    }
}
