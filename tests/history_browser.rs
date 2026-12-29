//! Opt-in browser regression harness. The real UI requires the exact pilot
//! series IDs, so invented observations use those structural identities only
//! with TEST-ONLY grants and explicit invented provenance. No real source I/O,
//! production permissions, arbitrary file paths, or reusable database outputs.
use axum::Router;
use chrono::{DateTime, TimeDelta, Utc};
use control_room::{
    documented_gaps::{DocumentedGap, GapNotice},
    domain::{Id, Interval, Observation, Origin, Provenance, Quality, Quantity},
    rights::{AudiencePolicy, Credit, Permissions, Registry, ReviewedGrant, RightsKey},
    runtime::{Application, ReadMode},
    sources::pilot::Pilot,
    store::{Checkpoint, ProviderPurpose, Store},
};
use std::{path::Path, process::Command};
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
static GRANTS: [ReviewedGrant; 3] = [
    grant("svk", SVK, "physical-flow|DK2|SE4|900s"),
    grant("svk", SVK, "physical-flow|SE3|SE4|900s"),
    grant(
        "energinet",
        "electricity-prodex-5-min-realtime-exchange-sweden",
        "physical-flow|DK2|SE4|300s",
    ),
];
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
    let demo = Application::build(&ReadMode::Demo).await.unwrap();
    let (a, a_task) = loopback(allowed.router.clone()).await;
    let (b, b_task) = loopback(demo.router.clone()).await;
    let (c, c_task) = loopback(denied.router.clone()).await;
    let result = tokio::task::spawn_blocking(move || {
        Command::new("node")
            .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")))
            .args(["frontend/tests/history.browser.mjs", &a, &b, &c])
            .output()
    })
    .await
    .unwrap();
    for task in [a_task, b_task, c_task] {
        task.abort();
        let _ = task.await;
    }
    allowed.close().await;
    denied.close().await;
    demo.close().await;
    let output = result.expect("start Node browser runner");
    println!("{}", String::from_utf8_lossy(&output.stdout));
    assert!(
        output.status.success(),
        "Browser regression failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
