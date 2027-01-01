//! Recent and deep lanes share real persisted attempts, not synthetic coverage.
use super::tests::{at, collector};
use super::*;
use crate::live::net;
use std::sync::{Arc, Mutex};

fn configuration() -> Config {
    Config {
        days: 400,
        flow_days: 400,
    }
}
fn task(name: &str, index: usize, end: DateTime<Utc>) -> Work {
    work(
        name,
        ReadAt::Grid {
            index,
            direct: false,
        },
        Range {
            from: end - Duration::days(1),
            to: end,
        },
    )
}

#[test]
fn exact_recent_window_is_half_open_and_absolute_chunks_are_not_rewritten() {
    let today = at(0).date_naive();
    assert!(is_recent(today, today));
    assert!(is_recent(today - Duration::days(6), today));
    assert!(!is_recent(today - Duration::days(7), today));
    assert!(!is_recent(today + Duration::days(1), today));
    for block in [1, 7, 28] {
        let all = ranges(today, 400, block);
        let recent: Vec<_> = all
            .iter()
            .filter(|r| is_recent(r.to.date_naive(), today))
            .collect();
        assert_eq!(recent.last().unwrap().to, at(0));
        assert!(recent.first().unwrap().from <= at(-7 * 24));
        assert!(recent.iter().all(|r| r.to <= at(0)));
        assert!(recent.windows(2).all(|p| p[0].to == p[1].from));
    }
}

#[tokio::test]
async fn persisted_recent_marker_aging_out_does_not_reset_deep_resume() {
    let store = Store::in_memory().await.unwrap();
    let old_deep = task("deep-a", 0, at(-240));
    let recent = task("recent-a", 0, at(-144)); // becomes deep tomorrow
    store.save_failure(&old_deep.job, at(-1)).await;
    store.save_failure(&recent.job, at(1)).await;
    // The boundary chunk could have begun as recent immediately before
    // midnight and completed after; never use its marker as deep progress.
    let boundary = task("boundary", 0, at(-144));
    store.save_failure(&boundary.job, at(25)).await;
    let marker = store.fetched(&boundary.job).await.unwrap().unwrap();
    assert!(!is_recent(
        boundary.range.to.date_naive(),
        at(25).date_naive()
    ));
    assert_eq!(attempt_lane(&boundary.job, marker).unwrap().2, Lane::Recent);
    let current = || {
        let mut jobs = vec![
            task("newest", 0, at(24)),
            task("still-recent", 0, at(0)),
            task("recent-a", 0, at(-144)),
            task("deep-a", 0, at(-240)),
            task("deep-b", 0, at(-264)),
        ];
        jobs.sort_by(order);
        jobs
    };
    let mut restarted = Backfill::new(configuration(), net::no_fetch(), store.clone());
    restarted.states = store.backfill_states().await.unwrap();
    restarted.replace_plan(current(), at(25).date_naive());
    assert_eq!(restarted.recent_len, 2);
    assert_eq!(
        restarted.jobs[restarted.cursor].job,
        task("deep-b", 0, at(-264)).job
    );
    assert_eq!(
        restarted.jobs[restarted.recent_cursor].job,
        task("newest", 0, at(24)).job
    );
    assert_eq!(
        TURNS[restarted.turn],
        Lane::Deep,
        "restart after recent attempt reserves deep turn"
    );
    assert!(
        !due(restarted.states.get(&recent.job).copied(), at(24)),
        "aging out keeps exact retry marker"
    );
}

#[tokio::test]
async fn continuous_recent_gaps_keep_deep_progress_and_at_most_one_request_per_turn() {
    let store = Store::in_memory().await.unwrap();
    let map = collector(store.clone(), Keys::default()).await;
    let index = map
        .specs
        .iter()
        .position(|spec| {
            spec.id.entity == "FR" && spec.id.name == PRICE && spec.provider == "entsoe"
        })
        .unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let calls = seen.clone();
    let fetch: Fetch = Arc::new(move |url| {
        let query: BTreeMap<_, _> = url.query_pairs().into_owned().collect();
        calls
            .lock()
            .unwrap()
            .push(query["end"].parse::<DateTime<Utc>>().unwrap());
        Box::pin(async { None })
    });
    let owner = Power::new(net::no_fetch(), net::no_post(), store.clone(), false);
    let mut history = Backfill::new(configuration(), fetch.clone(), store.clone());
    // Inject a scheduling clock slightly ahead of the actual save completion
    // clock so slow test runners cannot turn a fresh marker into future time.
    let now = Utc::now() + Duration::minutes(10);
    let day = now.date_naive();
    let end = day.and_hms_opt(0, 0, 0).unwrap().and_utc();
    let jobs = || {
        // Multiple recent/deep tasks, each with disjoint end days and original
        // job IDs. Repeated failed source results still keep per-job cooldown.
        let mut jobs = (0..7)
            .map(|d| task(&format!("recent-{d}"), index, end - Duration::days(d)))
            .collect::<Vec<_>>();
        jobs.extend((8..12).map(|d| task(&format!("deep-{d}"), index, end - Duration::days(d))));
        jobs.sort_by(order);
        jobs
    };
    history.replace_plan(jobs(), day);
    let deferred = AtomicBool::new(false);
    for _ in 0..6 {
        let before = seen.lock().unwrap().len();
        assert!(history.step_at(&map, &owner, &deferred, now).await.unwrap());
        assert_eq!(seen.lock().unwrap().len(), before + 1);
    }
    let first = seen.lock().unwrap().clone();
    assert!(first[0] > end - Duration::days(7));
    assert!(first[1] <= end - Duration::days(7));
    assert_eq!(
        first
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        6
    );
    assert_eq!(
        first
            .iter()
            .filter(|&&at| at > end - Duration::days(7))
            .count(),
        5,
        "idle audit slots may serve recent, deep still reserved"
    );
    let states = store.backfill_states().await.unwrap();
    assert_eq!(states.len(), 6, "no synthetic lane markers or duplicates");
    assert!(
        states
            .values()
            .all(|state| state.failed && !due(Some(*state), now))
    );
    let mut restarted = Backfill::new(configuration(), fetch, store.clone());
    restarted.states = states;
    restarted.replace_plan(jobs(), day);
    let before = seen.lock().unwrap().len();
    let _ = restarted
        .step_at(&map, &owner, &deferred, now)
        .await
        .unwrap();
    let observed = seen.lock().unwrap().clone();
    assert!(observed.len() <= before + 1);
    assert_eq!(
        observed
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        observed.len(),
        "restart never repeats attempted chunk during cooldown"
    );
}

#[tokio::test]
async fn recent_empty_partial_failure_and_full_marks_obey_same_cooldown_and_yield_idle_turn() {
    let store = Store::in_memory().await.unwrap();
    let map = collector(store.clone(), Keys::default()).await;
    let index = map
        .specs
        .iter()
        .position(|spec| {
            spec.id.entity == "FR" && spec.id.name == PRICE && spec.provider == "entsoe"
        })
        .unwrap();
    let now = Utc::now() + Duration::minutes(10);
    let day = now.date_naive();
    let end = day.and_hms_opt(0, 0, 0).unwrap().and_utc();
    let mut jobs = vec![
        task("empty", index, end),
        task("partial", index, end - Duration::days(1)),
        task("failed", index, end - Duration::days(2)),
        task("full", index, end - Duration::days(3)),
        task("deep", index, end - Duration::days(8)),
    ];
    jobs.sort_by(order);
    let key = jobs[0].scalar_key(&map).unwrap();
    store
        .fill_gaps(
            Answer::new(&jobs[0].job, vec![(key.clone(), vec![])]),
            now - Duration::hours(1),
        )
        .await;
    store
        .fill_gaps(
            Answer {
                partial: true,
                ..Answer::new(
                    &jobs[1].job,
                    vec![(
                        key.clone(),
                        vec![Value::new(
                            jobs[1].range.from,
                            jobs[1].range.from + Duration::hours(1),
                            0.,
                        )],
                    )],
                )
            },
            now - Duration::hours(1),
        )
        .await;
    store
        .save_failure(&jobs[2].job, now - Duration::hours(1))
        .await;
    store
        .fill_gaps(
            Answer {
                covers: Some((jobs[3].range.from, jobs[3].range.to)),
                ..Answer::new(
                    &jobs[3].job,
                    vec![(
                        key.clone(),
                        vec![Value::new(jobs[3].range.from, jobs[3].range.to, 0.)],
                    )],
                )
            },
            now - Duration::hours(1),
        )
        .await;
    let initial = store.backfill_states().await.unwrap();
    for job in &jobs[..4] {
        assert!(!due(initial.get(&job.job).copied(), now));
    }
    let deep = jobs[4].job.clone();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let calls = seen.clone();
    let fetch: Fetch = Arc::new(move |url| {
        let query: BTreeMap<_, _> = url.query_pairs().into_owned().collect();
        calls
            .lock()
            .unwrap()
            .push(query["end"].parse::<DateTime<Utc>>().unwrap());
        Box::pin(async { None })
    });
    let owner = Power::new(net::no_fetch(), net::no_post(), store.clone(), false);
    let mut history = Backfill::new(configuration(), fetch, store.clone());
    history.states = initial.clone();
    history.replace_plan(jobs, day);
    history.turn = 0;
    let defer = AtomicBool::new(false);
    assert!(history.step_at(&map, &owner, &defer, now).await.unwrap());
    assert_eq!(*seen.lock().unwrap(), vec![end - Duration::days(8)]);
    let after = store.backfill_states().await.unwrap();
    assert_eq!(after.len(), initial.len() + 1);
    assert!(after[&deep].failed);
    for (job, state) in initial {
        assert_eq!(after[&job], state, "cooldown marker unchanged");
    }
}

#[tokio::test]
async fn actual_plan_has_a_bounded_recent_prefix_and_keeps_same_eligible_catalog() {
    let store = Store::in_memory().await.unwrap();
    let today = at(0).date_naive();
    let map = collector(
        store.clone(),
        Keys {
            entsoe: true,
            ..Default::default()
        },
    )
    .await;
    let jobs = plan(&map, configuration(), today);
    let count = jobs.len();
    let ids: std::collections::BTreeSet<_> = jobs.iter().map(|j| j.job.clone()).collect();
    let mut history = Backfill::new(configuration(), net::no_fetch(), store);
    history.replace_plan(jobs, today);
    assert_eq!(history.jobs.len(), count);
    assert_eq!(
        history
            .jobs
            .iter()
            .map(|j| j.job.clone())
            .collect::<std::collections::BTreeSet<_>>(),
        ids
    );
    assert!(history.recent_len > 0 && history.recent_len < count);
    assert!(
        history.jobs[..history.recent_len]
            .iter()
            .all(|job| is_recent(job.range.to.date_naive(), today))
    );
    assert!(
        history.jobs[history.recent_len..]
            .iter()
            .all(|job| !is_recent(job.range.to.date_naive(), today))
    );
    eprintln!(
        "Range-addressable canonical plans: {count} total, {} recent",
        history.recent_len
    );
}

#[tokio::test]
async fn recent_priority_never_enables_disabled_or_denied_readers() {
    let store = Store::in_memory().await.unwrap();
    let mut map = collector(store.clone(), Keys::default()).await;
    let now = Utc::now();
    let day = now.date_naive();
    assert!(
        plan(
            &map,
            Config {
                days: 0,
                flow_days: 400
            },
            day
        )
        .is_empty()
    );
    let jobs = plan(
        &map,
        Config {
            days: 10,
            flow_days: 0,
        },
        day,
    );
    assert!(!jobs.is_empty());
    assert!(jobs.iter().all(|job| match job.read {
        ReadAt::Grid { index, direct } => !direct && map.specs[index].group == Group::Price,
        ReadAt::BritishFlow { .. } => false,
        ReadAt::Power { .. } => true,
    }));

    let index = jobs
        .iter()
        .find_map(|job| match job.read {
            ReadAt::Grid {
                index,
                direct: false,
            } if job.allowed(&map) => Some(index),
            _ => None,
        })
        .unwrap();
    // Simulate a candidate whose grant no longer permits its exact series.
    map.specs[index].group = Group::Rate;
    let end = day.and_hms_opt(0, 0, 0).unwrap().and_utc();
    let denied = task("denied", index, end);
    assert!(!denied.allowed(&map));
    let fetch: Fetch = Arc::new(|_| panic!("denied read must never reach source"));
    let owner = Power::new(net::no_fetch(), net::no_post(), store.clone(), false);
    let mut history = Backfill::new(configuration(), fetch, store.clone());
    history.replace_plan(vec![denied], day);
    for _ in TURNS {
        assert!(
            !history
                .step_at(&map, &owner, &AtomicBool::new(false), now)
                .await
                .unwrap()
        );
    }
    assert!(store.backfill_states().await.unwrap().is_empty());
}

#[test]
fn completed_read_with_expired_grant_consumes_opportunity() {
    use crate::rights::{
        AudiencePolicy, Credit, Operation, Permissions, Registry, ReviewedGrant, RightsKey, Viewer,
    };
    let key = RightsKey {
        provider: "invented-test",
        series: "price",
        scope: "test",
    };
    let grant = ReviewedGrant {
        key,
        audience: AudiencePolicy::Public,
        permissions: Permissions {
            ingest: true,
            retain: true,
            display: true,
            export: true,
            derive: true,
        },
        credit: Credit {
            attribution: "Synthetic fixture",
            terms: "Test-only",
            source: "https://example.invalid",
        },
        evidence: "synthetic",
        reviewed_at: 1,
        review_expires_at: 10,
    };
    let grants = [grant];
    let registry = Registry::new(&grants);
    let allowed_at =
        |now| registry.test_authorize_at(key, &Viewer::anonymous(), Operation::DerivativeApi, now);
    let deferred = AtomicBool::new(false);
    assert!(allowed_at(9));
    assert!(!discard_after_read(&deferred, 0, allowed_at(9)));
    assert!(!allowed_at(10));
    assert!(discard_after_read(&deferred, 0, allowed_at(10)));
    assert!(
        deferred.load(Ordering::Relaxed),
        "expired response cannot fall through to another lane"
    );
    deferred.store(false, Ordering::Relaxed);
    assert!(
        !discard_after_read(&deferred, 0, allowed_at(9)),
        "next eligible turn not globally disabled"
    );
}

#[tokio::test]
async fn foreground_arriving_with_response_consumes_only_this_opportunity_without_writes() {
    let store = Store::in_memory().await.unwrap();
    let map = collector(store.clone(), Keys::default()).await;
    let index = map
        .specs
        .iter()
        .position(|spec| {
            spec.id.entity == "FR" && spec.id.name == PRICE && spec.provider == "entsoe"
        })
        .unwrap();
    let owner = Power::new(net::no_fetch(), net::no_post(), store.clone(), false);
    let foreground = owner.test_foreground_sender();
    let signal = foreground.clone();
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = calls.clone();
    let fetch: Fetch = Arc::new(move |url| {
        // The select polls foreground first, then an immediately ready source.
        // Set interest as the transport returns: this exercises the post-await
        // guard, not just the pre-read/select cancellation check.
        if observed.fetch_add(1, Ordering::SeqCst) == 0 {
            signal.send_replace(1);
        }
        let query: BTreeMap<_, _> = url.query_pairs().into_owned().collect();
        let body = serde_json::json!({"entity":"FR","name":PRICE,"provider":"entsoe","unit":"EUR/MWh","resolution":"PT1H","points":[{"valid_time":query["start"],"value":42}]});
        Box::pin(async move { Some(serde_json::to_vec(&body).unwrap()) })
    });
    let now = Utc::now();
    let day = now.date_naive();
    let end = day.and_hms_opt(0, 0, 0).unwrap().and_utc();
    let mut history = Backfill::new(configuration(), fetch, store.clone());
    history.replace_plan(
        vec![
            task("recent-race", index, end),
            task("deep-next", index, end - Duration::days(8)),
        ],
        day,
    );
    let deferred = AtomicBool::new(false);
    assert!(!history.step_at(&map, &owner, &deferred, now).await.unwrap());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(deferred.load(Ordering::Relaxed));
    assert!(store.backfill_states().await.unwrap().is_empty());
    assert!(
        !store
            .read(
                map.specs[index].measure,
                &map.specs[index].area,
                end - Duration::days(9),
                end
            )
            .await
            .unwrap()
            .iter()
            .any(|series| !series.values.is_empty())
    );
    foreground.send_replace(0);
    assert!(history.step_at(&map, &owner, &deferred, now).await.unwrap());
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert!(!deferred.load(Ordering::Relaxed));
    assert_eq!(store.backfill_states().await.unwrap().len(), 1);
    let next = store
        .read(
            map.specs[index].measure,
            &map.specs[index].area,
            end - Duration::days(9),
            end - Duration::days(8),
        )
        .await
        .unwrap();
    assert_eq!(
        next[0].values,
        vec![Value::new(
            end - Duration::days(9),
            end - Duration::days(9) + Duration::hours(1),
            42.
        )]
    );
}
