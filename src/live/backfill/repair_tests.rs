//! Synthetic regression tests for the automatic gap-repair pass.
use super::gaps::{exact_series, interior_gaps, local_gap, scalar_values, uncovered};
use super::tests::{at, collector, value};
use super::*;
use crate::{
    live::{net, origins::DANISH_CLASSES},
    store::Measure,
};
use serde_json::json;
use std::sync::{Arc, atomic::AtomicUsize};

#[test]
fn bounded_holes_require_real_native_cadence_and_do_not_confuse_dst_or_zero() {
    let range = Range {
        from: at(0),
        to: at(8),
    };
    let regular = vec![
        value(0, 1, 0.),
        value(1, 2, -10.),
        value(4, 5, 0.),
        value(5, 6, 12.),
    ];
    let mut gaps = None;
    interior_gaps(&regular, range, &mut gaps);
    assert_eq!(
        gaps,
        Some(Range {
            from: at(2),
            to: at(4)
        })
    );
    assert_eq!(
        uncovered(&regular, range),
        Some(Range {
            from: at(2),
            to: at(8)
        })
    );
    assert_eq!(uncovered(&[], range), Some(range));
    assert_eq!(uncovered(&[value(-1, 9, 0.)], range), None);
    let mut estimated = regular.clone();
    estimated[1].estimated = true;
    let mut gaps = None;
    interior_gaps(&estimated, range, &mut gaps);
    assert_eq!(gaps, None);
    for values in [
        &regular[0..3],
        &[
            value(0, 1, 0.),
            value(1, 2, 0.),
            value(4, 6, 0.),
            value(6, 8, 0.),
        ],
    ] {
        let mut gaps = None;
        interior_gaps(values, range, &mut gaps);
        assert_eq!(gaps, None, "no inferred cadence across uncertain reporting");
    }

    let from = "2026-10-25T00:00:00Z".parse::<DateTime<Utc>>().unwrap();
    let to = from + Duration::hours(5);
    let values: Vec<_> = (0..5)
        .map(|h| Value::new(from + Duration::hours(h), from + Duration::hours(h + 1), 0.))
        .collect();
    let dst = Range { from, to };
    assert_eq!(
        values[0]
            .start
            .with_timezone(&chrono_tz::Europe::Stockholm)
            .format("%H")
            .to_string(),
        "02"
    );
    assert_eq!(
        values[1]
            .start
            .with_timezone(&chrono_tz::Europe::Stockholm)
            .format("%H")
            .to_string(),
        "02"
    );
    assert_eq!(uncovered(&values, dst), None);
    let mut gaps = None;
    interior_gaps(&values, dst, &mut gaps);
    assert_eq!(gaps, None);
}

fn price_task(map: &Collector, range: Range) -> Work {
    let index = map
        .specs
        .iter()
        .position(|s| s.group == Group::Price && s.provider == "entsoe" && s.id.entity == "FR")
        .unwrap();
    work(
        "test/price",
        ReadAt::Grid {
            index,
            direct: false,
        },
        range,
    )
}

fn test_history(fetch: Fetch, store: Store, task: Work) -> Backfill {
    let mut history = Backfill::new(
        Config {
            days: 400,
            flow_days: 30,
        },
        fetch,
        store,
    );
    history.day = Some(Utc::now().date_naive());
    history.jobs = vec![task];
    history
}

#[tokio::test]
async fn fully_stored_exact_scalar_skips_bulk_but_other_sources_do_not() {
    let store = Store::in_memory().await.unwrap();
    let map = collector(store.clone(), Keys::default()).await;
    let range = Range {
        from: at(0),
        to: at(2),
    };
    let task = price_task(&map, range);
    let key = task.scalar_key(&map).unwrap();
    let wrong = Key {
        source: "other",
        ..key.clone()
    };
    store
        .save(
            Answer::new("other", vec![(wrong, vec![value(0, 2, 400.)])]),
            Utc::now(),
        )
        .await;
    let seen = Arc::new(AtomicUsize::new(0));
    let calls = seen.clone();
    let fetch: Fetch = Arc::new(move |_| {
        calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { None })
    });
    let owner = Power::new(net::no_fetch(), net::no_post(), store.clone(), false);
    let defer = AtomicBool::new(false);
    let mut history = test_history(fetch.clone(), store.clone(), task);
    assert!(history.step(&map, &owner, &defer).await.unwrap());
    assert_eq!(seen.load(Ordering::SeqCst), 1);

    let task = price_task(&map, range);
    store
        .save(
            Answer::new(
                "live",
                vec![(key, vec![value(0, 1, 0.), value(1, 2, -42.)])],
            ),
            Utc::now(),
        )
        .await;
    let task = work("test/successful-local", task.read, range);
    let job = task.job.clone();
    let mut history = test_history(fetch, store.clone(), task);
    for _ in 0..6 {
        assert!(!history.step(&map, &owner, &defer).await.unwrap());
    }
    assert_eq!(seen.load(Ordering::SeqCst), 1);
    assert!(
        store.fetched(&job).await.unwrap().is_none(),
        "local coverage is not a fetch"
    );
}

#[tokio::test]
async fn automated_audit_repairs_a_previously_complete_scalar_and_resumes() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("repair.sqlite");
    let store = Store::open(&db).await.unwrap();
    let map = collector(store.clone(), Keys::default()).await;
    let range = Range {
        from: at(0),
        to: at(6),
    };
    let task = price_task(&map, range);
    let key = task.scalar_key(&map).unwrap();
    let job = task.job.clone();
    let repair_job = task.repair(range).job;
    let old = Utc::now() - Duration::days(8);
    store
        .fill_gaps(
            Answer {
                covers: Some((range.from, range.to)),
                ..Answer::new(
                    &job,
                    vec![(
                        key.clone(),
                        (0..6).map(|h| value(h, h + 1, h as f64)).collect(),
                    )],
                )
            },
            old,
        )
        .await;
    let before = store.fetched(&job).await.unwrap().unwrap();
    assert_eq!(before.covered, Some((range.from, range.to)));
    // A later authoritative complete read withdrew hour 2. A different
    // source still has that hour and must not hide this source's gap.
    store
        .save(
            Answer {
                complete: true,
                ..Answer::new(
                    "live",
                    vec![(
                        key.clone(),
                        vec![
                            value(0, 1, 0.),
                            value(1, 2, -10.),
                            value(3, 4, 3.),
                            value(4, 5, 4.),
                            value(5, 6, 5.),
                        ],
                    )],
                )
            },
            Utc::now(),
        )
        .await;
    let wrong = Key {
        source: "other",
        ..key.clone()
    };
    store
        .save(
            Answer::new("other", vec![(wrong, vec![value(2, 3, 999.)])]),
            Utc::now(),
        )
        .await;
    let seen = Arc::new(AtomicUsize::new(0));
    let calls = seen.clone();
    let fetch: Fetch = Arc::new(move |url| {
        calls.fetch_add(1, Ordering::SeqCst);
        let query: BTreeMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(query["start"], super::super::net::iso(at(2)));
        assert_eq!(query["end"], super::super::net::iso(at(3)));
        assert_eq!(query["provider"], "entsoe");
        let body = json!({"entity":"FR","name":PRICE,"provider":"entsoe","unit":"EUR/MWh","resolution":"PT1H","points":[
            {"valid_time":at(1),"value":1234},{"valid_time":at(2),"value":0},{"valid_time":at(3),"value":1234}
        ]});
        Box::pin(async move { Some(serde_json::to_vec(&body).unwrap()) })
    });
    let owner = Power::new(net::no_fetch(), net::no_post(), store.clone(), false);
    let defer = AtomicBool::new(false);
    let mut history = test_history(fetch.clone(), store.clone(), task);
    history.states = store.backfill_states().await.unwrap();
    // First two normal slots stay free, third is the bounded audit.
    assert!(!history.step(&map, &owner, &defer).await.unwrap());
    assert!(!history.step(&map, &owner, &defer).await.unwrap());
    assert!(history.step(&map, &owner, &defer).await.unwrap());
    assert_eq!(seen.load(Ordering::SeqCst), 1);
    assert_eq!(store.fetched(&job).await.unwrap(), Some(before));
    assert_eq!(
        store.fetched(&repair_job).await.unwrap().unwrap().covered,
        Some((at(2), at(3)))
    );
    let all = scalar_values(&store, &key, range).await.unwrap();
    assert_eq!(
        exact_series(&all, &key),
        &[
            value(0, 1, 0.),
            value(1, 2, -10.),
            value(2, 3, 0.),
            value(3, 4, 3.),
            value(4, 5, 4.),
            value(5, 6, 5.),
        ]
    );
    drop(history);
    drop(owner);
    drop(map);
    drop(store);
    let reopened = Store::open(&db).await.unwrap();
    let map = collector(reopened.clone(), Keys::default()).await;
    let owner = Power::new(net::no_fetch(), net::no_post(), reopened.clone(), false);
    let mut history = test_history(fetch, reopened.clone(), price_task(&map, range));
    history.states = reopened.backfill_states().await.unwrap();
    for _ in 0..6 {
        assert!(!history.step(&map, &owner, &defer).await.unwrap());
    }
    assert_eq!(seen.load(Ordering::SeqCst), 1, "repair cooldown persisted");
}

#[tokio::test]
async fn partial_retry_targets_real_hole_then_backs_off_and_allows_bulk_retry() {
    let store = Store::in_memory().await.unwrap();
    let map = collector(store.clone(), Keys::default()).await;
    let range = Range {
        from: at(0),
        to: at(6),
    };
    let task = price_task(&map, range);
    let job = task.job.clone();
    let repair_job = task.repair(range).job;
    let key = task.scalar_key(&map).unwrap();
    store
        .fill_gaps(
            Answer {
                partial: true,
                ..Answer::new(
                    &job,
                    vec![(
                        key.clone(),
                        vec![
                            value(0, 1, 0.),
                            value(1, 2, 1.),
                            value(4, 5, 4.),
                            value(5, 6, 5.),
                        ],
                    )],
                )
            },
            Utc::now() - Duration::days(8),
        )
        .await;
    let seen = Arc::new(AtomicUsize::new(0));
    let calls = seen.clone();
    let fetch: Fetch = Arc::new(move |url| {
        let i = calls.fetch_add(1, Ordering::SeqCst);
        let q: BTreeMap<_, _> = url.query_pairs().into_owned().collect();
        let expected = if i == 0 {
            (at(2), at(4))
        } else {
            (at(0), at(6))
        };
        assert_eq!(q["start"], super::super::net::iso(expected.0));
        assert_eq!(q["end"], super::super::net::iso(expected.1));
        // An empty/failed response cannot manufacture one zero or
        // bypass the existing per-chunk network retry interval.
        Box::pin(async { None })
    });
    let owner = Power::new(net::no_fetch(), net::no_post(), store.clone(), false);
    let defer = AtomicBool::new(false);
    let mut history = test_history(fetch.clone(), store.clone(), task);
    history.states = store.backfill_states().await.unwrap();
    assert!(history.step(&map, &owner, &defer).await.unwrap());
    assert!(store.fetched(&repair_job).await.unwrap().unwrap().failed);
    let mut restarted = test_history(fetch.clone(), store.clone(), price_task(&map, range));
    restarted.states = store.backfill_states().await.unwrap();
    for _ in 0..6 {
        assert!(!restarted.step(&map, &owner, &defer).await.unwrap());
    }
    assert_eq!(seen.load(Ordering::SeqCst), 1);
    store.age(Duration::days(8)).await;
    let mut cooled = test_history(fetch, store.clone(), price_task(&map, range));
    cooled.states = store.backfill_states().await.unwrap();
    assert!(cooled.step(&map, &owner, &defer).await.unwrap());
    assert_eq!(seen.load(Ordering::SeqCst), 2);
    let all = scalar_values(&store, &key, range).await.unwrap();
    assert_eq!(
        exact_series(&all, &key),
        &[
            value(0, 1, 0.),
            value(1, 2, 1.),
            value(4, 5, 4.),
            value(5, 6, 5.),
        ]
    );
}

#[tokio::test]
async fn audit_power_uses_only_exact_observed_components_or_required_full_series() {
    let store = Store::in_memory().await.unwrap();
    let map = collector(store.clone(), Keys::default()).await;
    let range = Range {
        from: at(0),
        to: at(6),
    };
    let state = Fetched {
        attempted: at(7),
        succeeded: Some(at(7)),
        failed: false,
        covered: Some((range.from, range.to)),
    };
    let origin = &origins("FR")[0];
    let task = work(
        "test/generation",
        ReadAt::Power {
            zone: "FR",
            entity: "FR",
            origin,
        },
        range,
    );
    let key = Key {
        measure: Measure::Generation,
        area: origin.area("FR"),
        variant: "wind_onshore".into(),
        source: origin.source,
        unit: "MW",
    };
    // A legitimately absent fuel, sparse fuel, leading/trailing holes,
    // or a gap in an unrelated provider cannot establish this gap.
    let foreign = Key {
        source: "other",
        ..key.clone()
    };
    store
        .save(
            Answer::new(
                "other",
                vec![(
                    foreign,
                    vec![
                        value(0, 1, 0.),
                        value(1, 2, 0.),
                        value(4, 5, 0.),
                        value(5, 6, 0.),
                    ],
                )],
            ),
            Utc::now(),
        )
        .await;
    store
        .save(
            Answer::new(
                "power",
                vec![(key.clone(), vec![value(1, 2, 0.), value(3, 4, 0.)])],
            ),
            Utc::now(),
        )
        .await;
    assert_eq!(local_gap(&store, &map, &task, state).await.unwrap(), None);
    store
        .save(
            Answer::new(
                "power",
                vec![(
                    key,
                    vec![
                        value(0, 1, 0.),
                        value(2, 3, 0.),
                        value(4, 5, 0.),
                        value(5, 6, 0.),
                    ],
                )],
            ),
            Utc::now(),
        )
        .await;
    assert_eq!(local_gap(&store, &map, &task, state).await.unwrap(), None);
    // Use a separate, exact variant with a true bounded interior hole.
    let gas = Key {
        measure: Measure::Generation,
        area: origin.area("FR"),
        variant: "fossil_gas".into(),
        source: origin.source,
        unit: "MW",
    };
    store
        .save(
            Answer::new(
                "power",
                vec![(
                    gas,
                    vec![
                        value(0, 1, 0.),
                        value(1, 2, 0.),
                        value(4, 5, 0.),
                        value(5, 6, 0.),
                    ],
                )],
            ),
            Utc::now(),
        )
        .await;
    assert_eq!(
        local_gap(&store, &map, &task, state).await.unwrap(),
        Some(Range {
            from: at(2),
            to: at(4)
        })
    );

    let dk = &origins("DK2")[0];
    let task = work(
        "test/danish",
        ReadAt::Power {
            zone: "DK2",
            entity: "DK-DK2",
            origin: dk,
        },
        range,
    );
    store
        .save(
            Answer::new(
                "danish",
                DANISH_CLASSES[0..4]
                    .iter()
                    .map(|&name| {
                        (
                            Key {
                                measure: Measure::Generation,
                                area: dk.area("DK2"),
                                variant: name.into(),
                                source: dk.source,
                                unit: "MW",
                            },
                            (0..6).map(|h| value(h, h + 1, 0.)).collect(),
                        )
                    })
                    .collect(),
            ),
            Utc::now(),
        )
        .await;
    assert_eq!(
        local_gap(&store, &map, &task, state).await.unwrap(),
        Some(range),
        "verified full Danish origin requires all five types"
    );
    assert_eq!(
        local_gap(
            &store,
            &map,
            &task,
            Fetched {
                covered: None,
                ..state
            }
        )
        .await
        .unwrap(),
        None,
        "without a prior full answer missing component is not inferred"
    );
}

#[tokio::test]
async fn direct_entsoe_quarter_hour_gap_uses_existing_hourly_request_bounds() {
    let store = Store::in_memory().await.unwrap();
    let map = collector(
        store.clone(),
        Keys {
            entsoe: true,
            ..Default::default()
        },
    )
    .await;
    let index = map
        .specs
        .iter()
        .position(|s| s.group == Group::Price && s.direct_only)
        .unwrap();
    let range = Range {
        from: at(0),
        to: at(2),
    };
    let task = work(
        "direct",
        ReadAt::Grid {
            index,
            direct: true,
        },
        range,
    );
    let key = task.scalar_key(&map).unwrap();
    let quarter = |i: i64| at(0) + Duration::minutes(15 * i);
    let values = (0..8)
        .filter(|&i| i != 1)
        .map(|i| Value::new(quarter(i), quarter(i + 1), 0.))
        .collect();
    store
        .save(Answer::new("live", vec![(key, values)]), Utc::now())
        .await;
    let state = Fetched {
        attempted: at(3),
        succeeded: Some(at(3)),
        failed: false,
        covered: Some((range.from, range.to)),
    };
    assert_eq!(
        local_gap(&store, &map, &task, state).await.unwrap(),
        Some(Range {
            from: at(0),
            to: at(1)
        })
    );
}

#[tokio::test]
async fn audit_budget_and_publication_grace_are_bounded_and_resume_cursors_separate() {
    let store = Store::in_memory().await.unwrap();
    let map = collector(store.clone(), Keys::default()).await;
    let range = Range {
        from: at(0),
        to: at(1),
    };
    let key = price_task(&map, range).scalar_key(&map).unwrap();
    let jobs: Vec<_> = (0..12)
        .map(|i| {
            work(
                &format!("test/budget/{i:02}"),
                price_task(&map, range).read,
                range,
            )
        })
        .collect();
    for task in &jobs {
        store
            .fill_gaps(
                Answer {
                    covers: Some((range.from, range.to)),
                    ..Answer::new(&task.job, vec![(key.clone(), vec![value(0, 1, 0.)])])
                },
                Utc::now() - Duration::days(8),
            )
            .await;
    }
    let no_call: Fetch = Arc::new(|_| panic!("no actual hole to request"));
    let owner = Power::new(net::no_fetch(), net::no_post(), store.clone(), false);
    let mut history = test_history(no_call, store.clone(), price_task(&map, range));
    history.states = store.backfill_states().await.unwrap();
    history.jobs = jobs;
    let defer = AtomicBool::new(false);
    assert!(
        !history
            .audit(&map, &owner, &defer, Utc::now(), &mut Budget::default())
            .await
            .unwrap()
    );
    assert_eq!(history.audit_cursor, LOCAL_CHECKS);
    assert_eq!(history.cursor, 0);

    let end = Utc::now()
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .unwrap()
        .and_utc();
    let recent = Range {
        from: end - Duration::days(1),
        to: end,
    };
    let task = price_task(&map, recent);
    history.states.insert(
        task.job.clone(),
        Fetched {
            attempted: end - Duration::days(8),
            succeeded: Some(end - Duration::days(8)),
            failed: false,
            covered: Some((recent.from, recent.to)),
        },
    );
    history.jobs = vec![task];
    history.audit_cursor = 0;
    assert!(
        !history
            .audit(&map, &owner, &defer, Utc::now(), &mut Budget::default())
            .await
            .unwrap(),
        "even a proven local hole in a recent delivery window is left to ordinary collection"
    );

    let now = at(72);
    assert!(old_enough(
        Range {
            from: at(0),
            to: at(24)
        },
        now
    ));
    assert!(!old_enough(
        Range {
            from: at(24),
            to: at(48)
        },
        now
    ));
    let make = |name| work(name, price_task(&map, range).read, range);
    let sorted = vec![make("a"), make("b"), make("c"), make("d")];
    store.save_failure(&sorted[0].job, at(10)).await;
    store
        .save_failure(&sorted[2].repair(range).job, at(11))
        .await;
    let all = store.backfill_states().await.unwrap();
    // Restrict test to this new plan, excluding unrelated older fixtures.
    let all = all
        .into_iter()
        .filter(|(k, _)| k == &sorted[0].job || k == &sorted[2].repair(range).job)
        .collect();
    assert_eq!(resume_cursor(&sorted, None, &all, Lane::Recent), 1);
    assert_eq!(resume_cursor(&sorted, None, &all, Lane::Audit), 3);
}
