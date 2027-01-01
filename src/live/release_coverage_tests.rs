//! Seven-day synthetic release acceptance matrix. No provider is contacted and
//! no deployed data is sampled. Exercise every currently eligible coverage
//! plan, including readers whose optional credentials are not configured.
use super::*;
use crate::store::{Answer, Key, Value};

fn measure(m: CoverageMeasure) -> Measure {
    match m {
        CoverageMeasure::DayAheadPrice => Measure::DayAheadPrice,
        CoverageMeasure::MarketIndexPrice => Measure::MarketIndexPrice,
        CoverageMeasure::Load => Measure::Load,
        CoverageMeasure::Generation => Measure::Generation,
        CoverageMeasure::StorageLoad => Measure::StorageLoad,
        CoverageMeasure::SettledGeneration => Measure::SettledGeneration,
        CoverageMeasure::PhysicalFlow => Measure::PhysicalFlow,
        CoverageMeasure::TransferCapacity => Measure::TransferCapacity,
    }
}

fn report_id(m: CoverageMeasure, area: Area, source: &str, variant: &str, unit: &str) -> String {
    format!("{} {area:?} {source} {variant} {unit}", m.name())
}

#[tokio::test]
async fn seven_day_matrix_per_eligible_measure_zone_direction_and_source() {
    let store = Store::in_memory().await.unwrap();
    let now = DateTime::from_timestamp(1798732800, 0).unwrap();
    let to = now.timestamp().div_euclid(3600) * 3600;
    let from = to - DAYS as i64 * DAY;
    let t = |s| DateTime::from_timestamp(s, 0).unwrap();
    let keys = Keys::default();
    let maps = map_plans(keys);
    let plans: Vec<_> = maps
        .iter()
        .cloned()
        .chain(
            CATALOG
                .zones
                .iter()
                .flat_map(|z| zone_plans(&z.id, z.off_grid, keys, &maps)),
        )
        .collect();
    let mut fixtures = BTreeMap::<Key, Vec<Value>>::new();
    let mut expected = BTreeSet::new();
    for plan in &plans {
        // SouthWest Link is a sub-connection of SE3–SE4, not a catalog
        // bidding-zone border. Its separate capacity remains in Swedish data,
        // not an extra row in the signed physical-flow Coverage denominator.
        if let Area::Border(a, b) = &plan.area {
            let (left, right) = crate::live::sources::SOUTHWEST;
            if (a.as_str(), b.as_str()) == (left, right)
                || (a.as_str(), b.as_str()) == (right, left)
            {
                assert_eq!(plan.measure.name(), "transfer_capacity");
                continue;
            }
        }
        let variants = plan.variants.clone().unwrap_or_else(|| {
            BTreeSet::from([match plan.measure {
                CoverageMeasure::Generation | CoverageMeasure::SettledGeneration => "solar".into(),
                CoverageMeasure::StorageLoad => "pumped_storage".into(),
                _ => String::new(),
            }])
        });
        for variant in variants {
            let key = Key {
                measure: measure(plan.measure),
                area: plan.area.clone(),
                variant: variant.clone(),
                source: plan.source,
                unit: plan.unit,
            };
            expected.insert(report_id(
                plan.measure,
                plan.area.clone(),
                plan.source,
                &variant,
                plan.unit,
            ));
            let point = |start, end, value| Value::new(t(start), t(end), value);
            let mut estimate = point(from + 2 * DAY, from + 2 * DAY + 900, 2.0);
            estimate.estimated = true;
            fixtures.entry(key).or_insert_with(|| {
                vec![
                    point(from, from + 900, 0.0), // genuine zero
                    // day 1 is deliberately missing
                    estimate,
                    point(from + 4 * DAY - 900, from + 4 * DAY + 900, 3.0), // across day 3/4
                    point(from + 4 * DAY + 1800, from + 4 * DAY + 2700, 4.0),
                    // days 5 and 6 have no readings; recent write != fresh delivery
                    point(to + 900, to + 1800, 9.0), // future excluded
                ]
            });
        }
    }
    assert!(expected.len() > CATALOG.zones.len() + CATALOG.borders.len());
    let revisions = fixtures
        .keys()
        .cloned()
        .map(|key| {
            (
                key,
                vec![Value::new(
                    t(from + 4 * DAY + 1800),
                    t(from + 4 * DAY + 2700),
                    0.0,
                )],
            )
        })
        .collect::<Vec<_>>();
    let hidden = Key {
        measure: Measure::Generation,
        area: Area::Zone("SE4".into()),
        variant: "hidden".into(),
        source: "unreviewed",
        unit: "MW",
    };
    fixtures.insert(hidden, vec![Value::new(t(from), t(from + 3600), 100.0)]);
    // Existing retained records from newly withheld direct sources remain raw
    // private storage, never eligible Coverage observations. An account/key
    // cannot grant derivative permission. Mediated rebase-* sources remain
    // separately evaluated by their own exact registry grants.
    let denied = [
        Key {
            measure: Measure::DayAheadPrice,
            area: Area::Zone("MD".into()),
            variant: String::new(),
            source: "opem",
            unit: "MDL/MWh",
        },
        Key {
            measure: Measure::DayAheadPrice,
            area: Area::Zone("TR".into()),
            variant: String::new(),
            source: "epias",
            unit: "TRY/MWh",
        },
        Key {
            measure: Measure::TransferCapacity,
            area: Area::Border("SE3".into(), "SE4".into()),
            variant: "nordic".into(),
            source: "jao",
            unit: "MW",
        },
        Key {
            measure: Measure::TransferCapacity,
            area: Area::Border("SE4".into(), "SE3".into()),
            variant: "nordic".into(),
            source: "jao",
            unit: "MW",
        },
    ];
    let denied_source = |id: &str| matches!(id, "opem" | "epias" | "jao");
    for (provider, rights) in [
        ("opem", "day-ahead-price"),
        ("epias", "day-ahead-price"),
        ("jao", "nordic-max-exchange"),
    ] {
        assert!(map_derivative(provider, rights).is_none());
    }
    let all_keys = Keys {
        entsoe: true,
        epias: true,
        fingrid: true,
    };
    assert!(
        map_plans(all_keys)
            .iter()
            .all(|plan| !denied_source(plan.source))
    );
    for key in &denied {
        assert!(
            fixtures
                .insert(
                    key.clone(),
                    vec![Value::new(t(from), t(from + 3600), 123.0)]
                )
                .is_none()
        );
    }
    store
        .save(
            Answer::new("release-fixture", fixtures.into_iter().collect()),
            now,
        )
        .await;
    store
        .save(Answer::new("release-revision", revisions), t(to + 1))
        .await;
    store.save(Answer::new("empty-success", vec![]), now).await;
    for key in &denied {
        let raw = store
            .read(key.measure, &key.area, t(from), t(from + 3600))
            .await
            .unwrap();
        assert!(
            raw.iter().any(|series| series.source == key.source
                && series.variant == key.variant
                && series.unit == key.unit
                && series.values.iter().any(|value| value.value == 123.0)),
            "legacy synthetic row must remain in the private scratch store: {key:?}"
        );
    }
    let collection = CoverageCollection {
        offline: true,
        durable: false,
        history: false,
        recent_power: false,
        history_days: 400,
        flow_days: 400,
    };
    let audit = audit(&store, keys, collection, now).await.unwrap();
    assert_eq!(audit.to - audit.from, 7 * DAY);
    assert_eq!(audit.zones.len(), CATALOG.zones.len());
    assert_eq!(audit.borders.len(), CATALOG.borders.len());
    assert!(audit.collection.offline);
    assert!(!audit.collection.history);
    let mut found = BTreeSet::new();
    let mut not_configured = false;
    let mut unsupported = false;
    let mut partial_area = false;
    let mut check = |profile: &CoverageProfile, area: &Area| {
        unsupported |= profile.sources.is_empty();
        for source in &profile.sources {
            not_configured |= !source.configured;
            partial_area |= source.note.contains("not the whole bidding zone")
                || source.note.contains("not a whole-zone reading");
            assert_ne!(source.source, "unreviewed");
            assert!(
                !denied_source(&source.source),
                "withheld direct source must not count"
            );
            let actual_area = match area {
                Area::Zone(_) => Area::Zone(source.area.clone()),
                _ => area.clone(),
            };
            assert!(
                !source.series.is_empty(),
                "eligible synthetic series missing: {} {actual_area:?} {}",
                profile.measure.name(),
                source.source
            );
            for series in &source.series {
                let id = report_id(
                    profile.measure,
                    actual_area.clone(),
                    &source.source,
                    &series.variant,
                    &series.unit,
                );
                found.insert(id.clone());
                assert_eq!(
                    series
                        .days
                        .iter()
                        .map(|d| d.covered_seconds)
                        .collect::<Vec<_>>(),
                    [900, 0, 900, 900, 1800, 0, 0],
                    "{id}"
                );
                assert_eq!(
                    series
                        .days
                        .iter()
                        .map(|d| d.estimated_seconds)
                        .collect::<Vec<_>>(),
                    [0, 0, 900, 0, 0, 0, 0],
                    "{id}"
                );
                for day in [1, 5, 6] {
                    assert_eq!(
                        (series.days[day].first, series.days[day].last),
                        (None, None),
                        "{id}"
                    );
                }
                assert_eq!(series.latest_end, Some(from + 4 * DAY + 2700), "{id}");
                assert_eq!(series.latest_written, Some(to + 1), "{id}");
                assert!(
                    to - series.latest_end.unwrap() > DAY,
                    "{id}: stale by delivery, not write time"
                );
                assert_eq!(series.min_interval_seconds, Some(900), "{id}");
                assert_eq!(series.max_interval_seconds, Some(1800), "{id}");
            }
        }
    };
    for zone in &audit.zones {
        for profile in &zone.profiles {
            check(profile, &Area::Zone(zone.zone.clone()));
        }
    }
    for border in &audit.borders {
        let forward = Area::Border(border.a.clone(), border.b.clone());
        let reverse = Area::Border(border.b.clone(), border.a.clone());
        check(&border.flow, &forward);
        check(&border.forward_capacity, &forward);
        check(&border.reverse_capacity, &reverse);
    }
    assert!(
        found == expected,
        "missing: {:?}; unexpected: {:?}",
        expected.difference(&found).collect::<Vec<_>>(),
        found.difference(&expected).collect::<Vec<_>>()
    );
    assert!(not_configured && unsupported && partial_area);
    eprintln!(
        "{} eligible synthetic measure/area/provider/type/unit rows, {} zones, {} connections, seven completed UTC day buckets",
        found.len(),
        audit.zones.len(),
        audit.borders.len()
    );
}
