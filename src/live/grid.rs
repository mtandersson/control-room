//! The Rebase Grid API: one strict reader of its pages and one pace that all
//! views share, since the limit counts every request from here.
use super::net::{Fetch, Post, iso, url};
use crate::store::Value;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, de::IgnoredAny};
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
    /// Only presence of a non-null error matters; do not retain its payload.
    error: Option<IgnoredAny>,
}
#[derive(Deserialize)]
struct Row {
    valid_time: DateTime<Utc>,
    value: Option<f64>,
}

/// Keep the provider's declared delivery duration and every slot, including
/// those which explicitly have no value. A missing slot is not evidence that
/// its neighbours were measured at a coarser resolution.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Slot {
    end: DateTime<Utc>,
    value: Option<f64>,
}

#[derive(Default)]
pub(super) struct Slots(BTreeMap<DateTime<Utc>, Slot>);

impl Slots {
    /// Pages or adjacent request windows can repeat their boundary slot.
    /// Identical repetitions are harmless, but a conflicting value (including
    /// null versus measured), or conflicting duration, invalidates the read.
    pub(super) fn extend(&mut self, other: Self) -> Option<()> {
        for (start, slot) in other.0 {
            if let Some(prior) = self.0.get(&start) {
                if *prior != slot {
                    return None;
                }
            } else {
                self.0.insert(start, slot);
            }
        }
        Some(())
    }

    /// The native measured intervals, oldest first. Keep null slots until
    /// validation, so an overlapping declared interval cannot cover a null.
    pub(super) fn values(self) -> Option<Vec<Value>> {
        let mut end = None;
        for (&start, slot) in &self.0 {
            if end.is_some_and(|end| end > start) {
                return None;
            }
            end = Some(slot.end);
        }
        Some(self.measured())
    }

    fn measured(self) -> Vec<Value> {
        self.0
            .into_iter()
            .filter_map(|(start, slot)| Some(Value::new(start, slot.end, slot.value?)))
            .collect()
    }
}

impl Series {
    pub fn failed(&self) -> bool {
        self.error.is_some()
    }
    pub fn is_empty(&self) -> bool {
        self.points.as_ref().is_none_or(Vec::is_empty)
    }

    /// One declared resolution per page. The slots keep nulls, and duplicate
    /// timestamps inside a page are invalid even if one of them is null.
    pub fn slots(&self, unit: &str) -> Option<Slots> {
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
        let mut slots = Slots::default();
        for row in self.points.as_ref()? {
            if row.value.is_some_and(|v| !v.is_finite() || v.abs() >= 1e7) {
                return None;
            }
            let slot = Slot {
                end: row.valid_time.checked_add_signed(step)?,
                value: row.value,
            };
            if slots.0.insert(row.valid_time, slot).is_some() {
                return None;
            }
        }
        Some(slots)
    }
}

/// The page's slots, if it holds exactly the wanted series.
fn page(body: &[u8], wanted: Wanted) -> Option<Slots> {
    let series: Series = serde_json::from_slice(body).ok()?;
    let same = series.entity == wanted.entity
        && series.name == wanted.name
        && series.provider == wanted.provider;
    (same && !series.failed()).then(|| series.slots(wanted.unit))?
}

/// Reads one series over a range, preserving the resolution and null slots
/// for joining adjacent windows before any measured values are extracted.
pub(super) async fn slots(
    fetch: &Fetch,
    wanted: Wanted<'_>,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Option<Slots> {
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

/// Reads measured values at their declared native resolution. Repeated
/// spacing between observations cannot establish a different resolution:
/// for example, hourly timestamps in a quarter-hour series may mean three
/// of every four quarters are missing. Never extend them speculatively.
pub(super) async fn values(
    fetch: &Fetch,
    wanted: Wanted<'_>,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Option<Vec<Value>> {
    slots(fetch, wanted, start, end).await?.values()
}

/// Instantaneous frequency samples are bucketed by timestamp, not delivery
/// duration. Preserve their existing sampling semantics even if the labels of
/// adjacent samples overlap; nulls are still absent and duplicates rejected.
pub(super) async fn samples(
    fetch: &Fetch,
    wanted: Wanted<'_>,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Option<Vec<Value>> {
    Some(slots(fetch, wanted, start, end).await?.measured())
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
        let read = |field: &str, value| page(&body(field, value), WANTED)?.values();
        let values = read("unit", json!("MW")).unwrap();
        assert_eq!((values.len(), values[0].value), (1, 1.5));
        assert_eq!(read("error", json!(null)).unwrap(), values);
        // Any non-null error, irrespective of its shape or truthiness, means
        // this series failed, not merely a missing interval in a good series.
        for error in [
            json!(false),
            json!(0),
            json!(""),
            json!([]),
            json!({"message":"unavailable"}),
        ] {
            assert!(read("error", error).is_none());
        }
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
    fn nulls_and_sparse_quarters_never_become_measured_half_hours() {
        let at = |minutes| DateTime::UNIX_EPOCH + Duration::minutes(minutes);
        let page_of = |rows: &[(i64, Option<f64>)]| {
            let points: Vec<_> = rows
                .iter()
                .map(|(minutes, value)| {
                    json!({
                        "valid_time": iso(at(*minutes)), "value":value,
                    })
                })
                .collect();
            let body = json!({"entity":WANTED.entity,"name":WANTED.name,"provider":WANTED.provider,
                "unit":WANTED.unit,"resolution":"PT15M","points":points});
            page(&serde_json::to_vec(&body).unwrap(), WANTED)
        };
        for rows in [
            vec![(0, Some(100.)), (15, None), (30, Some(200.)), (45, None)],
            vec![(0, Some(100.)), (30, Some(200.))],
            // Even repeated hourly spacing does not prove a different cadence.
            vec![(0, Some(100.)), (60, Some(200.)), (120, Some(0.))],
        ] {
            let values = page_of(&rows).unwrap().values().unwrap();
            assert!(
                values
                    .iter()
                    .all(|v| v.end - v.start == Duration::minutes(15))
            );
            assert_eq!(
                values.len(),
                rows.iter().filter(|(_, v)| v.is_some()).count()
            );
        }
        let values = page_of(&[(0, Some(100.)), (15, None), (30, Some(200.)), (45, None)])
            .unwrap()
            .values()
            .unwrap();
        assert_eq!(
            values
                .iter()
                .map(|v| (v.end - v.start).num_seconds())
                .sum::<i64>(),
            1800
        );
        let zero = page_of(&[(0, Some(0.)), (15, None)])
            .unwrap()
            .values()
            .unwrap();
        assert_eq!((zero.len(), zero[0].value), (1, 0.));
        for rows in [
            vec![(0, None), (0, Some(1.))],
            vec![(0, Some(1.)), (0, None)],
            vec![(0, None), (0, None)],
        ] {
            assert!(page_of(&rows).is_none());
        }
    }

    #[test]
    fn pages_keep_native_durations_nulls_and_validate_boundary_duplicates() {
        let at = |minutes| DateTime::UNIX_EPOCH + Duration::minutes(minutes);
        let page_of = |resolution, rows: &[(i64, Option<f64>)]| {
            let points: Vec<_> = rows
                .iter()
                .map(|(minutes, value)| {
                    json!({
                        "valid_time": iso(at(*minutes)), "value":value,
                    })
                })
                .collect();
            let body = json!({"entity":WANTED.entity,"name":WANTED.name,"provider":WANTED.provider,
                "unit":WANTED.unit,"resolution":resolution,"points":points});
            page(&serde_json::to_vec(&body).unwrap(), WANTED).unwrap()
        };
        let mut slots = page_of("PT1H", &[(0, Some(10.)), (60, Some(20.))]);
        // A genuine cadence transition: each page declares its own duration.
        slots
            .extend(page_of("PT15M", &[(120, Some(0.)), (135, None)]))
            .unwrap();
        slots
            .extend(page_of("PT15M", &[(135, None), (150, Some(30.))]))
            .unwrap();
        let values = slots.values().unwrap();
        assert_eq!(
            values
                .iter()
                .map(|v| (v.end - v.start).num_minutes())
                .collect::<Vec<_>>(),
            [60, 60, 15, 15]
        );
        assert_eq!(values[2].value, 0.);
        assert_eq!(values[3].start, at(150));
        let mut slots = page_of("PT15M", &[(0, Some(100.)), (15, None)]);
        assert!(
            slots
                .extend(page_of("PT15M", &[(15, Some(200.))]))
                .is_none()
        );
        let mut slots = page_of("PT1H", &[(0, Some(100.))]);
        assert!(slots.extend(page_of("PT15M", &[(0, Some(100.))])).is_none());
        let mut slots = page_of("PT1H", &[(0, Some(100.))]);
        slots.extend(page_of("PT15M", &[(15, None)])).unwrap();
        assert!(
            slots.values().is_none(),
            "a declared hour may not cover an explicit null"
        );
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
