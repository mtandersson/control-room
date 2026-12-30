//! Opt-in browser regression harness. The real UI requires the exact pilot
//! series IDs, so invented observations use those structural identities only
//! with TEST-ONLY grants and explicit invented provenance. No real source I/O,
//! production permissions, arbitrary file paths, or reusable database outputs.
use axum::{Router, http::StatusCode, routing::post};
use chrono::{DateTime, TimeDelta, Utc};
use control_room::{
    documented_gaps::{DocumentedGap, GapNotice},
    domain::{
        BorderId, Id, Interval, Metric, NamedLink, Observation, Origin, Provenance, Quality,
        Quantity, SeriesKey, ZoneId,
    },
    history::{self, NamedLinkPresentation, ProductKind, PublishedSeries},
    rights::{AudiencePolicy, Credit, Permissions, Registry, ReviewedGrant, RightsKey},
    runtime::{Application, ReadMode},
    sources::pilot::Pilot,
    store::{Checkpoint, ProviderPurpose, Store},
};
use std::{
    num::NonZeroU32,
    path::Path,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
};
use tokio::{net::TcpListener, task::JoinHandle};

const fn grant(provider: &'static str, series: &'static str, scope: &'static str) -> ReviewedGrant {
    ReviewedGrant {
        key: RightsKey {
            provider,
            series,
            scope,
        },
        audience: AudiencePolicy::Public,
        permissions: Permissions {
            ingest: true,
            retain: true,
            display: true,
            export: true,
            derive: false,
        },
        credit: Credit {
            attribution: "Invented browser fixture (TEST ONLY; not provider readings)",
            terms: "test-only",
            source: "https://example.invalid/invented-browser-fixture",
        },
        evidence: "test-only",
        reviewed_at: 1,
        review_expires_at: i64::MAX,
    }
}
const SVK: &str = "net-cross-border-physical-flows";
static GRANTS: [ReviewedGrant; 11] = [
    grant("svk", SVK, "physical-flow|DK2|SE4|900s"),
    grant("svk", SVK, "physical-flow|SE3|SE4|900s"),
    grant(
        "energinet",
        "electricity-prodex-5-min-realtime-exchange-sweden",
        "physical-flow|DK2|SE4|300s",
    ),
    // Structural named-product IDs only. All link labels, upstream keys,
    // rights and observed values are invented test fixtures; never public.
    grant(
        "neso",
        "fixture-archive-one",
        "physical-named-link|fixture-one|BE|GB|GB|1800s",
    ),
    grant(
        "neso",
        "fixture-archive-two",
        "physical-named-link|fixture-two|BE|GB|GB|1800s",
    ),
    grant(
        "neso",
        "fixture-archive-dk",
        "physical-named-link|fixture-dk|DK1|GB|GB|1800s",
    ),
    grant(
        "neso",
        "fixture-archive-no",
        "physical-named-link|fixture-no|GB|NO2|GB|1800s",
    ),
    grant(
        "neso",
        "fixture-archive-nl",
        "physical-named-link|fixture-nl|GB|NL|GB|1800s",
    ),
    grant(
        "neso",
        "fixture-daily-one",
        "physical-named-link|fixture-one|BE|GB|GB|1800s",
    ),
    // Authorized but genuinely empty daily series: archive values must
    // never fill these products after the first partial import.
    grant(
        "neso",
        "fixture-daily-two",
        "physical-named-link|fixture-two|BE|GB|GB|1800s",
    ),
    grant(
        "neso",
        "fixture-daily-dk",
        "physical-named-link|fixture-dk|DK1|GB|GB|1800s",
    ),
];
fn named_fixture_catalog() -> Vec<PublishedSeries> {
    [
        (
            "fixture-one",
            "Invented Link A",
            "BE",
            "GB",
            "fixture-archive-one",
            true,
        ),
        (
            "fixture-two",
            "Invented Link B",
            "BE",
            "GB",
            "fixture-archive-two",
            true,
        ),
        (
            "fixture-dk",
            "Invented Denmark Link",
            "DK1",
            "GB",
            "fixture-archive-dk",
            true,
        ),
        (
            "fixture-no",
            "Invented Norway Link",
            "GB",
            "NO2",
            "fixture-archive-no",
            true,
        ),
        (
            "fixture-nl",
            "Invented Netherlands Link",
            "GB",
            "NL",
            "fixture-archive-nl",
            true,
        ),
        (
            "fixture-one",
            "Invented Link A",
            "BE",
            "GB",
            "fixture-daily-one",
            false,
        ),
        (
            "fixture-two",
            "Invented Link B",
            "BE",
            "GB",
            "fixture-daily-two",
            false,
        ),
        (
            "fixture-dk",
            "Invented Denmark Link",
            "DK1",
            "GB",
            "fixture-daily-dk",
            false,
        ),
    ]
    .into_iter()
    .map(|(link, label, a, b, upstream, archive)| {
        let product_id = if archive {
            "neso-archive2026"
        } else {
            "neso-daily"
        };
        PublishedSeries {
            id: id(&format!("{product_id}-{link}")),
            key: SeriesKey {
                provider: id("neso"),
                upstream_series: id(upstream),
                metric: Metric::ActualNamedLinkFlow(
                    NamedLink::new(
                        id(link),
                        BorderId::new(ZoneId::new(a).unwrap(), ZoneId::new(b).unwrap()).unwrap(),
                        ZoneId::new("GB").unwrap(),
                    )
                    .unwrap(),
                ),
                resolution_seconds: NonZeroU32::new(1800).unwrap(),
            },
            expected_delay_seconds: if archive { 21 * 86400 } else { 86400 },
            last_known_periods: 48,
            named_link_presentation: Some(NamedLinkPresentation {
                label,
                product_id: id(product_id),
                product_label: if archive {
                    "NESO Historic Demand (2026 archive)"
                } else {
                    "NESO Daily Demand Update"
                },
                product_kind: if archive {
                    ProductKind::Archive
                } else {
                    ProductKind::Rolling
                },
            }),
        }
    })
    .collect()
}
async fn populate_named(store: &Store) {
    let period = window("2026-09-10T00:00:00Z", "2026-09-10T12:30:00Z");
    for series in named_fixture_catalog() {
        if matches!(
            series.key.upstream_series.as_str(),
            "fixture-daily-two" | "fixture-daily-dk"
        ) {
            continue;
        }
        let is_daily = series.id.as_str().starts_with("neso-daily-");
        let value = match series.key.upstream_series.as_str() {
            "fixture-archive-one" => Some(-1001),
            "fixture-archive-two" => Some(0),
            "fixture-archive-dk" => None,
            "fixture-archive-no" => Some(123456),
            "fixture-archive-nl" => Some(-98765),
            "fixture-daily-one" => Some(5000),
            _ => unreachable!(),
        };
        let row = |start: &str, value: Option<i64>| {
            let at = t(start);
            Observation {
                series: series.key.clone(),
                interval: Interval::new(at, at + TimeDelta::minutes(30)).unwrap(),
                quantity: value.map(Quantity::PowerMilliMw),
                quality: if value.is_none() {
                    Quality::Missing
                } else if is_daily {
                    Quality::Preliminary
                } else {
                    Quality::Reported
                },
                provenance: Provenance {
                    origin: Origin::Provider,
                    adapter_version: id("invented-named-ui-fixture"),
                    rights_version: id("test-only"),
                    source_revision: None,
                    published_at: None,
                    first_seen: t("2026-10-25T01:00:00Z"),
                },
            }
        };
        let rows = [
            row("2026-09-10T11:00:00Z", Some(0)),
            row("2026-09-10T11:30:00Z", None),
            row("2026-09-10T12:00:00Z", value),
        ];
        store
            .ingest_provider_window(
                &Checkpoint {
                    provider: series.key.provider.clone(),
                    origin: Origin::Provider,
                    stream: id("named-fixture-oneoff"),
                    through: period.end(),
                },
                ProviderPurpose::OneOff,
                std::slice::from_ref(&series.key),
                period,
                &rows,
            )
            .await
            .unwrap();
    }
}
fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn t(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}
fn window(start: &str, end: &str) -> Interval {
    Interval::new(t(start), t(end)).unwrap()
}
fn sample(pilot: Pilot, start: &str, quantity: Option<i64>) -> Observation {
    let key = pilot.key();
    let start = t(start);
    let end = start + TimeDelta::seconds(i64::from(key.resolution_seconds.get()));
    Observation {
        series: key,
        interval: Interval::new(start, end).unwrap(),
        quantity: quantity.map(Quantity::PowerMilliMw),
        quality: match quantity {
            None => Quality::Missing,
            Some(_) if pilot == Pilot::EnerginetDk2Se4 => Quality::Preliminary,
            Some(_) => Quality::Reported,
        },
        provenance: Provenance {
            origin: Origin::Provider, // required for testing the actual provider history gate
            adapter_version: id("invented-ui-fixture"),
            rights_version: id("test-only"),
            source_revision: None,
            published_at: None,
            first_seen: t("2026-10-26T01:00:00Z"),
        },
    }
}
async fn populate(store: &Store) {
    for pilot in Pilot::ALL {
        let key = pilot.key();
        let (window, rows) = if pilot == Pilot::EnerginetDk2Se4 {
            // Sparse deliberate observations around the documented fall-DST gap.
            (
                window("2026-10-24T23:55:00Z", "2026-10-26T00:05:00Z"),
                vec![
                    sample(pilot, "2026-10-24T23:55:00Z", Some(125_000)),
                    sample(pilot, "2026-10-25T01:00:00Z", Some(-200_500)),
                    sample(pilot, "2026-10-25T01:05:00Z", Some(0)),
                    sample(pilot, "2026-10-25T01:10:00Z", None),
                    sample(pilot, "2026-10-26T00:00:00Z", Some(500_125)),
                ],
            )
        } else {
            (
                window("2026-10-25T00:00:00Z", "2026-10-26T00:00:00Z"),
                vec![
                    sample(pilot, "2026-10-25T00:00:00Z", Some(10_000)),
                    sample(pilot, "2026-10-25T00:15:00Z", Some(0)),
                    sample(pilot, "2026-10-25T00:30:00Z", None),
                    sample(pilot, "2026-10-25T23:45:00Z", Some(-321_123)),
                ],
            )
        };
        let cp = Checkpoint {
            provider: key.provider.clone(),
            origin: Origin::Provider,
            stream: id("fixture-oneoff"),
            through: window.end(),
        };
        store
            .ingest_provider_window(
                &cp,
                ProviderPurpose::OneOff,
                std::slice::from_ref(&key),
                window,
                &rows,
            )
            .await
            .unwrap();
    }
    let key = Pilot::EnerginetDk2Se4.key();
    let gap_window = window("2026-10-25T00:00:00Z", "2026-10-25T01:00:00Z");
    let gaps: Vec<_> = (0..12)
        .map(|i| {
            let start = gap_window.start() + TimeDelta::minutes(i * 5);
            let disposition = DocumentedGap::for_interval(
                &key,
                Interval::new(start, start + TimeDelta::minutes(5)).unwrap(),
            )
            .unwrap();
            assert_eq!(disposition.notice(), GapNotice::EnerginetDstOctober2026);
            disposition
        })
        .collect();
    store
        .ingest_provider_window_with_gaps(
            &Checkpoint {
                provider: key.provider.clone(),
                origin: Origin::Provider,
                stream: id("fixture-gap"),
                through: gap_window.end(),
            },
            ProviderPurpose::Scheduled,
            std::slice::from_ref(&key),
            gap_window,
            &[],
            &gaps,
        )
        .await
        .unwrap();
}
// Only the integration test has this mutation route. It stages two batches
// of invented observations through the actual Store, like a collecting process
// obtaining its first data and a later revision. No provider transport exists.
fn refresh_fixture_router(store: Store) -> Router {
    let mutator = store.clone();
    let stage = Arc::new(AtomicU8::new(0));
    let history = history::router(store, history::pilot_flow_catalog()).unwrap();
    control_room::http::router().merge(history).route(
        "/__fixture/retain",
        post(move || {
            let store = mutator.clone();
            let stage = stage.clone();
            async move {
                let batch = stage.fetch_add(1, Ordering::SeqCst);
                assert!(batch <= 1, "fixture accepts exactly two invented batches");
                let pilot = Pilot::SvkSe3Se4;
                let key = pilot.key();
                let period = window("2026-10-25T00:00:00Z", "2026-10-25T02:15:00Z");
                let mut rows = vec![sample(
                    pilot,
                    "2026-10-25T00:00:00Z",
                    Some(if batch == 0 { 10_000 } else { 25_000 }),
                )];
                if batch == 1 {
                    rows.push(sample(pilot, "2026-10-25T02:00:00Z", Some(80_000)));
                    rows[0].quality = Quality::Corrected;
                }
                for row in &mut rows {
                    row.provenance.first_seen =
                        DateTime::from_timestamp_micros(Utc::now().timestamp_micros()).unwrap();
                }
                store
                    .ingest_provider_window(
                        &Checkpoint {
                            provider: key.provider.clone(),
                            origin: Origin::Provider,
                            stream: id("invented-refresh-oneoff"),
                            through: period.end(),
                        },
                        ProviderPurpose::OneOff,
                        std::slice::from_ref(&key),
                        period,
                        &rows,
                    )
                    .await
                    .unwrap();
                StatusCode::NO_CONTENT
            }
        }),
    )
}
async fn loopback(router: Router) -> (String, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (url, task)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires built frontend assets, Node 24, and local Chromium/Chrome"]
async fn reproducible_history_browser() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("invented-only.sqlite");
    let writer = Store::open_with_registry(&path, Registry::new(&GRANTS))
        .await
        .unwrap();
    populate(&writer).await;
    populate_named(&writer).await;
    writer.close().await;
    // Same database, distinct authorized and denied read-only pools. No fake
    // grant or fixture is accepted by the executable, Docker, or actual CLI.
    let allowed = Application::from_public_flow_store(
        Store::open_read_only_with_registry(&path, Registry::new(&GRANTS))
            .await
            .unwrap(),
    )
    .unwrap();
    let denied = Application::from_public_flow_store(
        Store::open_read_only_with_registry(&path, Registry::default())
            .await
            .unwrap(),
    )
    .unwrap();
    // Invented named and union catalogs, composed through the actual history
    // API metadata contract. They use the same test-only read-only registry,
    // never the production NESO catalog or provider transport.
    let named_reader = Store::open_read_only_with_registry(&path, Registry::new(&GRANTS))
        .await
        .unwrap();
    let mut union_catalog = history::pilot_flow_catalog();
    union_catalog.extend(named_fixture_catalog());
    let union = control_room::http::router()
        .merge(history::router(named_reader.clone(), union_catalog).unwrap());
    let named_only = control_room::http::router()
        .merge(history::router(named_reader.clone(), named_fixture_catalog()).unwrap());
    let demo = Application::build(&ReadMode::Demo).await.unwrap();
    let refresh_store = Store::open_with_registry(
        &dir.path().join("invented-refresh-only.sqlite"),
        Registry::new(&GRANTS),
    )
    .await
    .unwrap();
    let refresh_router = refresh_fixture_router(refresh_store.clone());
    let empty_store = Store::open_with_registry(
        &dir.path().join("invented-empty-only.sqlite"),
        Registry::new(&GRANTS),
    )
    .await
    .unwrap();
    let empty_router = control_room::http::router()
        .merge(history::router(empty_store.clone(), history::pilot_flow_catalog()).unwrap());
    let (a, a_task) = loopback(allowed.router.clone()).await;
    let (b, b_task) = loopback(demo.router.clone()).await;
    let (c, c_task) = loopback(denied.router.clone()).await;
    let (d, d_task) = loopback(union).await;
    let (e, e_task) = loopback(named_only).await;
    let (f, f_task) = loopback(refresh_router).await;
    let (g, g_task) = loopback(empty_router).await;
    let result = tokio::task::spawn_blocking(move || {
        Command::new("node")
            .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")))
            .args([
                "frontend/tests/history.browser.mjs",
                &a,
                &b,
                &c,
                &d,
                &e,
                &f,
                &g,
            ])
            .output()
    })
    .await
    .unwrap();
    for task in [a_task, b_task, c_task, d_task, e_task, f_task, g_task] {
        task.abort();
        let _ = task.await;
    }
    allowed.close().await;
    denied.close().await;
    demo.close().await;
    named_reader.close().await;
    refresh_store.close().await;
    empty_store.close().await;
    let output = result.expect("start Node browser runner");
    println!("{}", String::from_utf8_lossy(&output.stdout));
    assert!(
        output.status.success(),
        "Browser regression failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
