//! Low-priority collection of recent generation, load and frequency. A single worker
//! prioritises initial map collection and yields to selected-zone refreshes.
use super::catalog::CATALOG;
use super::collect::Collector;
use super::origins::{Origin, origins};
use super::power::Power;
use std::sync::{Arc, atomic::AtomicBool};
use std::time::Duration;
use tokio::sync::watch;

const PAUSE: Duration = Duration::from_secs(15);

struct Task<'a> {
    zone: &'a str,
    entity: &'a str,
    origin: &'static Origin,
}

fn tasks() -> Vec<Task<'static>> {
    CATALOG
        .zones
        .iter()
        .filter(|zone| !zone.off_grid)
        .flat_map(|zone| {
            origins(&zone.id)
                .iter()
                .filter(|origin| super::power::unattended(&zone.id, origin.kind))
                .map(move |origin| Task {
                    zone: &zone.id,
                    entity: &zone.entity,
                    origin,
                })
        })
        .collect()
}

pub(super) async fn power(
    collector: Arc<Collector>,
    reader: Power,
    deferred: Arc<AtomicBool>,
    closing: watch::Receiver<bool>,
    recent: bool,
    backfill: Option<super::backfill::Backfill>,
    worker: super::health::Worker,
) {
    run_power(
        collector,
        reader,
        deferred,
        (closing, worker),
        PAUSE,
        recent,
        backfill,
    )
    .await;
}

async fn run_power(
    collector: Arc<Collector>,
    reader: Power,
    deferred: Arc<AtomicBool>,
    (mut closing, worker): (watch::Receiver<bool>, super::health::Worker),
    pause: Duration,
    recent: bool,
    mut backfill: Option<super::backfill::Backfill>,
) {
    let tasks = tasks();
    let collect = async {
        let mut cursor = 0;
        let mut frequency_cursor = 0;
        let mut turn = 0u8;
        loop {
            tokio::time::sleep(pause).await;
            worker.beat();
            if !collector.ready_for_background().await {
                continue;
            }
            // Reserve one of five turns for historical work, below live
            // collection but without starving it behind recurring recent jobs.
            turn = (turn + 1) % 5;
            if let Some(ref mut history) = backfill
                && (!recent || turn == 0)
            {
                match history.step(&collector, &reader, &deferred).await {
                    Ok(true) => {
                        worker.completed(false);
                        continue;
                    }
                    Ok(false) if !deferred.load(std::sync::atomic::Ordering::Relaxed) => {}
                    Ok(false) => continue,
                    Err(error) => {
                        worker.completed(true);
                        eprintln!("Background history: cannot read local state: {error}");
                        continue;
                    }
                }
            }
            if !recent {
                continue;
            }
            // Two opportunities per five turns, each for at most one due
            // synchronous area. Idle opportunities return to power immediately.
            // Historical turns keep their existing reservation above.
            if matches!(turn, 2 | 4) {
                let mut used = false;
                for _ in super::frequency_history::AREAS {
                    let index = frequency_cursor;
                    frequency_cursor =
                        (frequency_cursor + 1) % super::frequency_history::AREAS.len();
                    match reader
                        .background_frequency(index, collector.keyed, &deferred)
                        .await
                    {
                        Ok(true) => {
                            worker.completed(false);
                            used = true;
                            break;
                        }
                        Ok(false) if !deferred.load(std::sync::atomic::Ordering::Relaxed) => {}
                        Ok(false) => {
                            used = true;
                            break;
                        }
                        Err(error) => {
                            worker.completed(true);
                            eprintln!("Background frequency: cannot read local state: {error}");
                            used = true;
                            break;
                        }
                    }
                }
                if used {
                    continue;
                }
            }
            // Skip at most one complete cycle of not-due, ungranted, or
            // busy origins; every origin gets a turn before the first repeats.
            for _ in 0..tasks.len() {
                let task = &tasks[cursor];
                cursor = (cursor + 1) % tasks.len();
                match reader
                    .background_origin(task.entity, task.zone, task.origin, &deferred)
                    .await
                {
                    Ok(true) => {
                        worker.completed(false);
                        break;
                    }
                    Ok(false) if !deferred.load(std::sync::atomic::Ordering::Relaxed) => continue,
                    Ok(false) => break,
                    Err(error) => {
                        worker.completed(true);
                        eprintln!("Background power: cannot read local state: {error}");
                        break;
                    }
                }
            }
        }
    };
    tokio::select! {
        _ = closing.wait_for(|closed| *closed) => {},
        _ = collect => {},
    }
}

#[cfg(test)]
mod tests {
    use super::super::origins::Kind;
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn all_eligible_zones_get_a_load_and_generation_turn() {
        let jobs = tasks();
        let zones: BTreeSet<_> = jobs.iter().map(|job| job.zone).collect();
        assert_eq!(zones.len(), 51);
        assert!(!zones.contains("IS") && !zones.contains("MT"));
        for zone in &zones {
            for kind in [Kind::Generation, Kind::Consumption] {
                assert!(
                    jobs.iter()
                        .any(|job| job.zone == *zone && job.origin.kind == kind),
                    "{zone}"
                );
            }
        }
        let settled: BTreeSet<_> = jobs
            .iter()
            .filter(|job| job.origin.kind == Kind::Settled)
            .map(|job| job.zone)
            .collect();
        assert_eq!(settled, BTreeSet::from(["SE_1", "SE_2", "SE3", "SE4"]));
        assert_eq!(
            jobs.len(),
            jobs.iter()
                .map(|job| job.origin.job(job.zone))
                .collect::<BTreeSet<_>>()
                .len()
        );
    }
    #[tokio::test]
    async fn recurring_map_failures_do_not_keep_power_worker_empty_forever() {
        use super::super::{collect::Entry, grid, net, series};
        use crate::store::Store;
        let store = Store::in_memory().await.unwrap();
        let map = Collector::new(
            net::no_fetch(),
            Default::default(),
            series::Keys::default(),
            false,
            Arc::new(grid::Pace::new(false)),
            store,
        );
        assert!(!map.ready_for_background().await, "initial map first");
        {
            let mut cache = map.cache.lock().await;
            let now = chrono::Utc::now();
            for spec in &map.specs {
                cache.entries.insert(
                    spec.id.clone(),
                    Entry {
                        failed: true,
                        due: Some(now - chrono::Duration::minutes(1)),
                        ..Entry::default()
                    },
                );
            }
            assert!(map.due(&cache, now).is_some());
        }
        assert!(
            map.ready_for_background().await,
            "map retries and background share the same bounded pace"
        );
    }

    #[tokio::test]
    async fn actual_worker_collects_all_four_frequencies_without_visitors() {
        use super::super::{frequency_history, grid, net, series};
        use crate::store::Store;
        let store = Store::in_memory().await.unwrap();
        let mut map = Collector::new(
            net::no_fetch(),
            Default::default(),
            series::Keys::default(),
            true,
            Arc::new(grid::Pace::new(true)),
            store.clone(),
        );
        map.specs.clear();
        let measured = chrono::Utc::now() - chrono::Duration::seconds(70);
        let fetch: net::Fetch = Arc::new(move |url| {
            let entity = url.path().split('/').nth(4).unwrap_or_default();
            let provider = url
                .query_pairs()
                .find(|(k, _)| k == "provider")
                .map(|(_, v)| v.into_owned());
            let data = provider.filter(|_| entity.starts_with("sync:")).map(|provider| serde_json::json!({
                "entity": entity, "name": "frequency.measurement.synchronous_area_frequency",
                "provider": provider, "unit": "Hz", "resolution": "PT1S",
                "points": [{"valid_time": measured, "value": 50.03},
                           {"valid_time": measured + chrono::Duration::seconds(1), "value": null}]
            }));
            Box::pin(async move { data.map(|v| serde_json::to_vec(&v).unwrap()) })
        });
        let reader = Power::new(fetch, net::no_post(), store.clone(), false);
        let (close, closing) = watch::channel(false);
        let worker = tokio::spawn(run_power(
            Arc::new(map),
            reader,
            Arc::default(),
            (
                closing,
                super::super::health::Worker::new(true, Duration::from_secs(30)),
            ),
            Duration::from_millis(1),
            true,
            None,
        ));
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let mut count = 0;
                for (id, _, rights) in frequency_history::AREAS {
                    if store.frequency_at(id, rights, measured).await.unwrap()
                        == Some((measured, 50.03))
                    {
                        count += 1;
                    }
                }
                if count == 4 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("all four areas should be collected with no requests to the router");
        close.send_replace(true);
        worker.await.unwrap();
        for (id, _, rights) in frequency_history::AREAS {
            let attempt = store
                .fetched(&frequency_history::job(id, rights))
                .await
                .unwrap()
                .unwrap();
            assert!(!attempt.failed && attempt.covered.is_none());
            assert!(
                store
                    .frequency_at(id, rights, measured + chrono::Duration::seconds(61))
                    .await
                    .unwrap()
                    .is_none()
            );
        }
    }

    #[tokio::test]
    async fn shutdown_cancels_unattended_frequency_without_attempt() {
        use super::super::{frequency_history, grid, net, series};
        use crate::store::Store;
        let store = Store::in_memory().await.unwrap();
        let pace = Arc::new(grid::Pace::of(Duration::from_millis(1), 8));
        let mut map = Collector::new(
            net::no_fetch(),
            Default::default(),
            series::Keys::default(),
            true,
            pace.clone(),
            store.clone(),
        );
        map.specs.clear();
        let started = Arc::new(tokio::sync::Notify::new());
        let signal = started.clone();
        let fetch: net::Fetch = Arc::new(move |url| {
            let signal = signal.clone();
            Box::pin(async move {
                if url.path().contains("/sync:") {
                    signal.notify_one();
                    std::future::pending().await
                } else {
                    None
                }
            })
        });
        let (live_fetch, live_post) = grid::paced(fetch.clone(), net::no_post(), pace.clone());
        let live = Power::new(live_fetch, live_post, store.clone(), true);
        let deferred = Arc::new(AtomicBool::new(false));
        let (background_fetch, background_post) =
            grid::background(fetch, net::no_post(), pace, deferred.clone());
        let reader = live.background_reader(background_fetch, background_post, true);
        let (close, closing) = watch::channel(false);
        let worker = tokio::spawn(run_power(
            Arc::new(map),
            reader,
            deferred,
            (
                closing,
                super::super::health::Worker::new(true, Duration::from_secs(30)),
            ),
            Duration::from_millis(1),
            true,
            None,
        ));
        tokio::time::timeout(Duration::from_secs(5), started.notified())
            .await
            .unwrap();
        close.send_replace(true);
        worker.await.unwrap();
        for (area, _, source) in frequency_history::AREAS {
            assert!(
                store
                    .fetched(&frequency_history::job(area, source))
                    .await
                    .unwrap()
                    .is_none()
            );
        }
    }

    #[tokio::test]
    async fn shutdown_cancels_an_origin_in_flight_without_recording_a_failure() {
        use super::super::{grid, net, series};
        use crate::store::Store;
        let store = Store::in_memory().await.unwrap();
        let mut map = Collector::new(
            net::no_fetch(),
            Default::default(),
            series::Keys::default(),
            false,
            Arc::new(grid::Pace::new(false)),
            store.clone(),
        );
        map.specs.clear(); // No due live work; the worker may take a spare turn.
        let ready = Arc::new(tokio::sync::Notify::new());
        let observer = ready.clone();
        let fetch: net::Fetch = Arc::new(move |_| {
            let ready = observer.clone();
            Box::pin(async move {
                ready.notify_one();
                std::future::pending().await
            })
        });
        let reader = Power::new(fetch, net::no_post(), store.clone(), false);
        let (close, closing) = watch::channel(false);
        let worker = tokio::spawn(run_power(
            Arc::new(map),
            reader,
            Arc::default(),
            (
                closing,
                super::super::health::Worker::new(true, Duration::from_secs(30)),
            ),
            Duration::from_millis(1),
            true,
            None,
        ));
        ready.notified().await;
        close.send_replace(true);
        worker.await.unwrap();
        let first = &tasks()[0];
        assert!(
            store
                .fetched(&first.origin.job(first.zone))
                .await
                .unwrap()
                .is_none()
        );
    }
}
