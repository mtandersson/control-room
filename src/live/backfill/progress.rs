//! An audit of persisted fetch attempts, not an audit of observations.
//! Use the same canonical planned chunks and rights decisions as the worker;
//! do not call the worker or a provider when an operator opens Coverage.
use super::{Config, Fetched, Kind, REPAIR_RETRY, ReadAt, Work, due, is_recent, plan_specs};
use crate::live::series::{self, Group, Keys, Spec};
use crate::store::Store;
use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use std::collections::BTreeMap;

/// Priority lane of the canonical chunk, relative to the plan day.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub(crate) enum BackfillWindow {
    Recent,
    Deep,
}

/// Actual range-addressable reader kind, not a count of individual measured series.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub(crate) enum BackfillKind {
    Price,
    Consumption,
    Generation,
    Flow,
}

/// Configured availability of persisted progress, independent of worker health.
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub(crate) enum BackfillAvailability {
    Enabled,
    Disabled,
    Offline,
    Unavailable,
}

/// Progress of canonical fetch jobs, not of individual observations.
#[derive(Serialize, Default)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
pub(crate) struct BackfillCounts {
    /// Eligible planned chunks. The four exclusive states below sum to this.
    pub total: usize,
    /// Successful durable completion markers. Local observation coverage is separate.
    pub completed: usize,
    /// No persisted bulk attempt marker; may already be locally complete.
    pub pending: usize,
    /// Incomplete attempted chunks whose normal and repair cooldowns have expired.
    pub retry_due: usize,
    /// Incomplete attempted chunks held by an existing cooldown.
    pub retry_waiting: usize,
    /// Incomplete chunks with a successful empty latest bulk answer. Subset of retries.
    pub empty: usize,
    /// Incomplete chunks with a partially successful latest bulk answer. Subset of retries.
    pub partial: usize,
    /// Incomplete chunks whose latest bulk attempt failed without a new successful answer. Subset of retries.
    pub failed: usize,
    /// Canonical chunks with a persisted separate repair attempt. Not part of the denominator.
    pub repair_attempts: usize,
    /// Latest persisted bulk or repair attempt, Unix seconds, or null.
    #[cfg_attr(test, schema(required = true))]
    pub last_attempt: Option<i64>,
    /// Earliest eligible retry after cooldown, Unix seconds, or null; not a scheduled execution time.
    #[cfg_attr(test, schema(required = true))]
    pub next_retry: Option<i64>,
}

/// Non-overlapping group of eligible canonical jobs from one reader and lane.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
pub(crate) struct BackfillSourceProgress {
    /// Rights-cleared source ID from the same reader plan as the worker.
    pub source: &'static str,
    /// One actual reader's job kind; consumption may include storage.
    pub kind: BackfillKind,
    /// Recent seven completed UTC days or deeper work.
    pub window: BackfillWindow,
    /// Earliest planned canonical delivery start, Unix seconds.
    pub from: i64,
    /// Latest planned canonical delivery exclusive end, Unix seconds.
    pub to: i64,
    /// Persisted job counts for this source, reader kind and priority lane.
    pub counts: BackfillCounts,
}

/// Owner-only read-only view of the current configured plan and durable markers.
/// An empty source result is not interval coverage. Disabled and unavailable
/// workers have no active denominator.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
pub(crate) struct BackfillProgress {
    /// Configured availability; offline can still report retained durable markers.
    pub availability: BackfillAvailability,
    /// Audit timestamp after reading persisted markers, Unix seconds. The plan day remains fixed at the start.
    pub generated_at: i64,
    /// Recent cutoff (UTC midnight seven days ago), Unix seconds.
    pub recent_from: i64,
    /// End of the last completed UTC delivery day at the start of the audit, Unix seconds.
    pub to: i64,
    /// Present only if durable storage and an eligible configured plan exist,
    /// including when offline. An absent denominator is not zero jobs.
    #[cfg_attr(test, schema(required = true))]
    pub counts: Option<BackfillCounts>,
    /// Groups of eligible canonical jobs, without raw request identifiers.
    pub sources: Vec<BackfillSourceProgress>,
}

fn identity(task: &Work, specs: &[Spec]) -> Option<(&'static str, BackfillKind)> {
    match task.read {
        ReadAt::Power { origin, .. } => Some((
            origin.source,
            match origin.kind {
                Kind::Generation => BackfillKind::Generation,
                Kind::Consumption => BackfillKind::Consumption,
                Kind::Settled => return None,
            },
        )),
        ReadAt::Grid { index, direct } => {
            let spec = &specs[index];
            Some((
                spec.source(direct),
                match spec.group {
                    Group::Price => BackfillKind::Price,
                    Group::Flow => BackfillKind::Flow,
                    _ => return None,
                },
            ))
        }
        ReadAt::BritishFlow { index } => Some((specs[index].source(false), BackfillKind::Flow)),
    }
}

impl BackfillCounts {
    fn record(&mut self, bulk: Option<Fetched>, repair: Option<Fetched>, now: DateTime<Utc>) {
        self.total += 1;
        for state in [bulk, repair].into_iter().flatten() {
            self.last_attempt = self.last_attempt.max(Some(state.attempted.timestamp()));
        }
        self.repair_attempts += usize::from(repair.is_some());
        let Some(state) = bulk else {
            self.pending += 1;
            return;
        };
        // Same durable completion criterion and cooldowns as the worker.
        // Old complete markers may be separately audited for lost intervals.
        if !state.failed && state.covered.is_some() {
            self.completed += 1;
            return;
        }
        if state.failed {
            if state.succeeded == Some(state.attempted) {
                self.partial += 1;
            } else {
                self.failed += 1;
            }
        } else {
            self.empty += 1;
        }
        if due(Some(state), now) && Fetched::due(repair, now, REPAIR_RETRY, REPAIR_RETRY) {
            self.retry_due += 1;
        } else {
            self.retry_waiting += 1;
            let wait = state
                .left(now, super::EMPTY_RETRY, super::FAILED_RETRY)
                .max(repair.map_or(Duration::zero(), |r| {
                    r.left(now, REPAIR_RETRY, REPAIR_RETRY)
                }));
            let next = (now + wait).timestamp();
            self.next_retry = Some(self.next_retry.map_or(next, |old| old.min(next)));
        }
    }
}

pub(in crate::live) async fn audit(
    store: &Store,
    keys: Keys,
    config: Config,
    offline: bool,
    durable: bool,
    clock: impl Fn() -> DateTime<Utc>,
) -> Result<BackfillProgress, sqlx::Error> {
    let started = clock();
    let day = started.date_naive();
    let to = day.and_hms_opt(0, 0, 0).unwrap().and_utc();
    let mut report = BackfillProgress {
        availability: if offline {
            BackfillAvailability::Offline
        } else if !config.enabled() {
            BackfillAvailability::Disabled
        } else if !durable {
            BackfillAvailability::Unavailable
        } else {
            BackfillAvailability::Enabled
        },
        generated_at: started.timestamp(),
        recent_from: (to - Duration::days(super::RECENT_DAYS)).timestamp(),
        to: to.timestamp(),
        counts: None,
        sources: Vec::new(),
    };
    if !durable || !config.enabled() {
        return Ok(report);
    }
    let specs = series::specs(&super::CATALOG, keys);
    let jobs = plan_specs(&specs, keys, config, day);
    let jobs: Vec<_> = jobs
        .into_iter()
        .filter(|task| task.allowed_for(&specs))
        .collect();
    let ids = jobs
        .iter()
        .flat_map(|task| [task.job.clone(), task.repair_job()])
        .collect::<Vec<_>>();
    let states = store.persisted_backfill_states_for(&ids).await?;
    // A worker can commit a marker while this audit reads. Use the clock
    // after that read for cooldowns, not the earlier observation/plan time.
    // Keep the plan day anchored at its start even across UTC midnight;
    // a later refresh obtains the new day's plan. A truly future attempt
    // after this clock reading is still eligible per the scheduler's
    // existing clock-rollback rule.
    let now = clock();
    report.generated_at = now.timestamp();
    let mut totals = BackfillCounts::default();
    let mut sources = BTreeMap::new();
    // Recheck the grant after the asynchronous database read.
    for task in jobs.iter().filter(|task| task.allowed_for(&specs)) {
        let Some((source, kind)) = identity(task, &specs) else {
            continue;
        };
        let window = if is_recent(task.range.to.date_naive(), day) {
            BackfillWindow::Recent
        } else {
            BackfillWindow::Deep
        };
        let from = task.range.from.timestamp();
        let to = task.range.to.timestamp();
        let row = sources
            .entry((source, kind, window))
            .or_insert_with(|| BackfillSourceProgress {
                source,
                kind,
                window,
                from,
                to,
                counts: BackfillCounts::default(),
            });
        row.from = row.from.min(from);
        row.to = row.to.max(to);
        let bulk = states.get(&task.job).copied();
        let repair = states.get(&task.repair_job()).copied();
        row.counts.record(bulk, repair, now);
        totals.record(bulk, repair, now);
    }
    if totals.total == 0 {
        if !offline {
            report.availability = BackfillAvailability::Unavailable;
        }
    } else {
        report.counts = Some(totals);
        report.sources = sources.into_values().collect();
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Answer, Value};

    #[tokio::test]
    async fn stored_markers_survive_restart_and_keep_empty_retry_and_measurements_distinct() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("progress.sqlite");
        let store = Store::open(&db).await.unwrap();
        let now: DateTime<Utc> = "2026-12-30T12:00:00Z".parse().unwrap();
        let config = Config::from_limits(40, 7);
        let keys = Keys::default();
        let specs = series::specs(&super::super::CATALOG, keys);
        let jobs = plan_specs(&specs, keys, config, now.date_naive());
        let recent: Vec<_> = jobs
            .iter()
            .filter(|task| {
                task.allowed_for(&specs)
                    && identity(task, &specs) == Some(("rebase-entsoe", BackfillKind::Price))
                    && is_recent(task.range.to.date_naive(), now.date_naive())
            })
            .collect();
        assert!(recent.len() >= 4);
        let key = |task: &Work| match task.read {
            ReadAt::Grid { index, direct } => specs[index].key(direct),
            _ => panic!("expected price reader"),
        };
        let job = recent[0];
        let full = vec![Value::new(job.range.from, job.range.to, 0.)];
        store
            .fill_gaps(
                Answer {
                    covers: Some((job.range.from, job.range.to)),
                    ..Answer::new(&job.job, vec![(key(job), full)])
                },
                now - Duration::hours(2),
            )
            .await;
        let empty = recent[1];
        store
            .fill_gaps(
                Answer::new(&empty.job, vec![(key(empty), vec![])]),
                now - Duration::days(1),
            )
            .await;
        let part = recent[2];
        store
            .fill_gaps(
                Answer {
                    partial: true,
                    ..Answer::new(
                        &part.job,
                        vec![(
                            key(part),
                            vec![Value::new(
                                part.range.from,
                                part.range.from + Duration::hours(1),
                                0.,
                            )],
                        )],
                    )
                },
                now - Duration::days(8),
            )
            .await;
        store
            .save_failure(&part.repair_job(), now - Duration::days(1))
            .await;
        store
            .save_failure(&recent[3].job, now - Duration::days(8))
            .await;
        // A persisted marker from an unconfigured reader or an obsolete
        // chunk must not contribute to any current eligible denominator.
        let direct_keys = Keys {
            entsoe: true,
            ..keys
        };
        let direct_specs = series::specs(&super::super::CATALOG, direct_keys);
        let direct = plan_specs(&direct_specs, direct_keys, config, now.date_naive())
            .into_iter()
            .find(|job| matches!(job.read, ReadAt::Grid { direct: true, .. }))
            .unwrap();
        store.save_failure(&direct.job, now).await;
        store
            .save_failure(
                "backfill/unreviewed/private-job-id/2026-12-28/2026-12-29",
                now,
            )
            .await;
        let report = audit(&store, keys, config, false, true, || now)
            .await
            .unwrap();
        assert!(report.availability == BackfillAvailability::Enabled);
        let row = report
            .sources
            .iter()
            .find(|row| {
                row.source == "rebase-entsoe"
                    && row.kind == BackfillKind::Price
                    && row.window == BackfillWindow::Recent
            })
            .unwrap();
        let counts = &row.counts;
        assert_eq!(counts.total, recent.len());
        assert_eq!(
            (
                counts.completed,
                counts.pending,
                counts.retry_due,
                counts.retry_waiting
            ),
            (1, recent.len() - 4, 1, 2)
        );
        assert_eq!(
            (
                counts.empty,
                counts.partial,
                counts.failed,
                counts.repair_attempts
            ),
            (1, 1, 1, 1)
        );
        assert_eq!(
            counts.last_attempt,
            Some((now - Duration::hours(2)).timestamp())
        );
        assert_eq!(
            counts.next_retry,
            Some((now + Duration::days(6)).timestamp())
        );
        let total = report.counts.as_ref().unwrap();
        assert_eq!(
            total.total,
            jobs.iter().filter(|j| j.allowed_for(&specs)).count()
        );
        assert_eq!(
            total.total,
            total.completed + total.pending + total.retry_due + total.retry_waiting
        );
        assert_eq!(
            total.failed, 1,
            "unconfigured and obsolete persisted markers excluded"
        );
        assert!(
            report
                .sources
                .iter()
                .all(|row| row.source != "entsoe" || row.kind != BackfillKind::Price)
        );
        let raw = serde_json::to_value(report).unwrap();
        assert!(!raw.to_string().contains("private-job-id"));
        assert!(
            store
                .read(
                    key(empty).measure,
                    &key(empty).area,
                    empty.range.from,
                    empty.range.to
                )
                .await
                .unwrap()
                .is_empty(),
            "empty success adds no observations"
        );
        let markers_before = store.persisted_backfill_states().await.unwrap();
        store.close().await;
        let offline = Store::open_read_only(&db).await.unwrap();
        let mut offline_report = serde_json::to_value(
            audit(&offline, keys, config, true, true, || now)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(offline_report["availability"], "offline");
        offline_report["availability"] = "enabled".into();
        assert_eq!(offline_report, raw);
        assert_eq!(
            offline.persisted_backfill_states().await.unwrap(),
            markers_before
        );
    }

    #[tokio::test]
    async fn disabled_unavailable_and_offline_without_durable_storage_have_no_denominator() {
        let store = Store::in_memory().await.unwrap();
        let now = Utc::now();
        for (offline, durable, days, expected) in [
            (false, true, 0, BackfillAvailability::Disabled),
            (false, false, 40, BackfillAvailability::Unavailable),
            (true, false, 40, BackfillAvailability::Offline),
            (true, true, 0, BackfillAvailability::Offline),
        ] {
            let report = audit(
                &store,
                Keys::default(),
                Config::from_limits(days, 7),
                offline,
                durable,
                || now,
            )
            .await
            .unwrap();
            assert!(report.availability == expected);
            assert!(report.counts.is_none() && report.sources.is_empty());
        }
    }

    #[tokio::test]
    async fn stored_progress_http_has_no_store_and_never_promotes_empty_to_coverage() {
        use crate::live::coverage::{self, CoverageCollection};
        use axum::{
            body::{Body, to_bytes},
            http::{Request, StatusCode, header},
        };
        use tower::ServiceExt;
        let store = Store::in_memory().await.unwrap();
        let now = Utc::now();
        let keys = Keys::default();
        let config = Config::from_limits(40, 7);
        let specs = series::specs(&super::super::CATALOG, keys);
        let jobs = plan_specs(&specs, keys, config, now.date_naive());
        let job = jobs
            .iter()
            .find(|job| {
                job.allowed_for(&specs) && !is_recent(job.range.to.date_naive(), now.date_naive())
            })
            .unwrap();
        store.fill_gaps(Answer::new(&job.job, vec![]), now).await;
        let before = store.persisted_backfill_states().await.unwrap();
        let app = coverage::router(
            store.clone().only_read(),
            keys,
            CoverageCollection {
                offline: true,
                durable: true,
                recent_power: false,
                history: false,
                history_days: config.days(),
                flow_days: config.flow_days(),
            },
        );
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/live/coverage")
                    .header(header::HOST, "localhost")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let body: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(body["backfill"]["availability"], "offline");
        assert_eq!(body["backfill"]["counts"]["empty"], 1);
        assert_eq!(body["backfill"]["counts"]["completed"], 0);
        assert!(body["zones"].as_array().unwrap().iter().all(|zone| {
            zone["profiles"].as_array().unwrap().iter().all(|profile| {
                profile["sources"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|source| source["series"].as_array().unwrap().is_empty())
            })
        }));
        assert_eq!(store.persisted_backfill_states().await.unwrap(), before);
        let denied = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/live/coverage")
                    .header(header::HOST, "example.invalid")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn max_config_counts_only_current_keys_not_obsolete_fetch_history() {
        let store = Store::in_memory().await.unwrap();
        sqlx::raw_sql("WITH RECURSIVE n(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM n WHERE i<49999)
            INSERT INTO fetches(job,attempted_s,succeeded_s,failed) SELECT 'backfill/obsolete/'||i,0,0,0 FROM n")
            .execute(store.reader_pool()).await.unwrap();
        let now: DateTime<Utc> = "2026-12-30T12:00:00Z".parse().unwrap();
        let start = std::time::Instant::now();
        let report = audit(
            &store,
            Keys {
                entsoe: true,
                ..Default::default()
            },
            Config::from_limits(730, 400),
            false,
            true,
            || now,
        )
        .await
        .unwrap();
        let counts = report.counts.unwrap();
        assert!(counts.total > 10_000);
        assert_eq!(counts.total, counts.pending);
        assert_eq!(counts.last_attempt, None);
        assert_eq!(counts.empty, 0);
        eprintln!(
            "{} eligible chunks against 50,000 obsolete markers: {:?}",
            counts.total,
            start.elapsed()
        );
    }

    #[tokio::test]
    async fn concurrent_marker_after_plan_clock_uses_post_read_time_and_keeps_plan_day() {
        let store = Store::in_memory().await.unwrap();
        let start: DateTime<Utc> = "2026-12-30T23:59:59Z".parse().unwrap();
        let end = start + Duration::seconds(2);
        let committed = start + Duration::seconds(1);
        let keys = Keys::default();
        let config = Config::from_limits(40, 7);
        let specs = series::specs(&super::super::CATALOG, keys);
        let jobs = plan_specs(&specs, keys, config, start.date_naive());
        let chosen = jobs
            .iter()
            .filter(|j| j.allowed_for(&specs))
            .take(2)
            .collect::<Vec<_>>();
        let current = chosen[0];
        let future = chosen[1];
        // A marker can commit between the plan timestamp and the later
        // persisted marker snapshot. It must not be spuriously due.
        store
            .fill_gaps(Answer::new(&current.job, vec![]), committed)
            .await;
        let calls = std::cell::Cell::new(0);
        let clock = || {
            let call = calls.get();
            calls.set(call + 1);
            if call == 0 { start } else { end }
        };
        let report = audit(&store, keys, config, false, true, clock)
            .await
            .unwrap();
        assert_eq!(calls.get(), 2);
        assert_eq!(
            report.to,
            start
                .date_naive()
                .and_hms_opt(0, 0, 0)
                .unwrap()
                .and_utc()
                .timestamp()
        );
        assert_eq!(report.generated_at, end.timestamp());
        let counts = report.counts.unwrap();
        assert_eq!(
            (
                counts.empty,
                counts.failed,
                counts.retry_waiting,
                counts.retry_due
            ),
            (1, 0, 1, 0)
        );
        assert_eq!(
            counts.next_retry,
            Some((committed + Duration::days(30)).timestamp())
        );
        assert_eq!(counts.last_attempt, Some(committed.timestamp()));
        assert!(counts.last_attempt.unwrap() <= report.generated_at);

        // A genuinely future stored timestamp still follows the scheduler's
        // clock rollback policy. Do not silently clamp or hide it.
        store
            .save_failure(&future.job, end + Duration::days(1))
            .await;
        calls.set(0);
        let report = audit(&store, keys, config, false, true, clock)
            .await
            .unwrap();
        let counts = report.counts.unwrap();
        assert_eq!(
            (
                counts.empty,
                counts.failed,
                counts.retry_waiting,
                counts.retry_due
            ),
            (1, 1, 1, 1)
        );
        assert_eq!(
            counts.next_retry,
            Some((committed + Duration::days(30)).timestamp())
        );
        assert_eq!(
            counts.last_attempt,
            Some((end + Duration::days(1)).timestamp())
        );
    }

    #[test]
    fn exact_retry_boundary_and_empty_success_are_not_completion() {
        let now: DateTime<Utc> = "2026-12-30T12:00:00Z".parse().unwrap();
        let empty = Fetched {
            attempted: now - Duration::days(30),
            succeeded: Some(now - Duration::days(30)),
            failed: false,
            covered: None,
        };
        let failed = Fetched {
            attempted: now - Duration::days(7),
            succeeded: None,
            failed: true,
            covered: None,
        };
        let mut counts = BackfillCounts::default();
        counts.record(Some(empty), None, now);
        counts.record(Some(failed), None, now);
        assert_eq!(
            (
                counts.total,
                counts.completed,
                counts.retry_due,
                counts.empty,
                counts.failed
            ),
            (2, 0, 2, 1, 1)
        );
        assert_eq!(counts.next_retry, None);
    }
}
