//! Low-priority collection of recent generation and load. A single worker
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
) {
    run_power(
        collector, reader, deferred, closing, PAUSE, recent, backfill,
    )
    .await;
}

async fn run_power(
    collector: Arc<Collector>,
    reader: Power,
    deferred: Arc<AtomicBool>,
    mut closing: watch::Receiver<bool>,
    pause: Duration,
    recent: bool,
    mut backfill: Option<super::backfill::Backfill>,
) {
    let tasks = tasks();
    let collect = async {
        let mut cursor = 0;
        let mut turn = 0u8;
        loop {
            tokio::time::sleep(pause).await;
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
                    Ok(true) => continue,
                    Ok(false) if !deferred.load(std::sync::atomic::Ordering::Relaxed) => {}
                    Ok(false) => continue,
                    Err(error) => {
                        eprintln!("Background history: cannot read local state: {error}");
                        continue;
                    }
                }
            }
            if !recent {
                continue;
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
                    Ok(true) => break,
                    Ok(false) if !deferred.load(std::sync::atomic::Ordering::Relaxed) => continue,
                    Ok(false) => break,
                    Err(error) => {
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
            closing,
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
