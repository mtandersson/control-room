//! Test-only subprocess crash and online-backup regression. The child uses the
//! real Store writer, invented synthetic rows and a unique temporary directory.
//! No application crash hooks, provider requests, deployment or operator data.
use chrono::{DateTime, Utc};
use control_room::{
    domain::{
        BorderId, Id, Interval, Metric, Observation, Origin, Provenance, Quality, Quantity,
        SeriesKey, ZoneId,
    },
    rights::Registry,
    store::{Checkpoint, Store},
};
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
use std::{
    num::NonZeroU32,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use tempfile::tempdir;

const FIXTURE_ENV: &str = "CONTROL_ROOM_TEST_ONLY_WRITER_FIXTURE";
const FIXTURE_GUARD: &[u8] = b"invented-store-crash-test-only";
const BATCH: i64 = 16_384;
const START: i64 = 1_735_689_600; // 2025-01-01T00:00:00Z, invented fixture.
const STEP: i64 = 900;

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn instant(i: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(START + i * STEP, 0).unwrap()
}
fn series() -> SeriesKey {
    SeriesKey {
        provider: id("synthetic:writer-crash-fixture"),
        upstream_series: id("invented-flow"),
        metric: Metric::ActualPhysicalFlow(
            BorderId::new(ZoneId::new("AA").unwrap(), ZoneId::new("BB").unwrap()).unwrap(),
        ),
        resolution_seconds: NonZeroU32::new(STEP as u32).unwrap(),
    }
}
fn observation(i: i64) -> Observation {
    Observation {
        series: series(),
        interval: Interval::new(instant(i), instant(i + 1)).unwrap(),
        quantity: Some(Quantity::PowerMilliMw(1000 + i)),
        quality: Quality::Reported,
        provenance: Provenance {
            origin: Origin::Synthetic,
            adapter_version: id("invented"),
            rights_version: id("test-only"),
            source_revision: None,
            published_at: None,
            first_seen: instant(BATCH + 1),
        },
    }
}
fn checkpoint(next: i64) -> Checkpoint {
    Checkpoint {
        provider: series().provider,
        origin: Origin::Synthetic,
        stream: id("writer-crash"),
        through: instant(next),
    }
}
fn mark(dir: &Path, name: &str) {
    std::fs::write(dir.join(name), FIXTURE_GUARD).unwrap();
}
async fn wait_for_file(dir: &Path, name: &str) {
    let end = Instant::now() + Duration::from_secs(30);
    while !dir.join(name).exists() {
        assert!(Instant::now() < end, "fixture IPC timed out");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}
fn options(path: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(false)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5))
        .pragma("trusted_schema", "OFF")
}

/// The helper is deliberately ignored by ordinary Cargo test discovery.
/// Only its parent test invokes it with a fresh guarded fixture directory.
#[tokio::test]
#[ignore = "subprocess fixture helper, invoked by writer_crash_rolls_back_after_online_snapshot"]
async fn writer_fixture_child() {
    let Some(dir) = std::env::var_os(FIXTURE_ENV).map(PathBuf::from) else {
        return;
    };
    assert_eq!(
        std::fs::read(dir.join("fixture.guard")).unwrap(),
        FIXTURE_GUARD
    );
    let path = dir.join("writer.sqlite");
    assert!(!path.exists());
    let store = Store::open(&path).await.unwrap();
    assert_eq!(
        store
            .ingest(&checkpoint(1), &[observation(0)])
            .await
            .unwrap(),
        1
    );
    mark(&dir, "baseline.ready");
    // Build the bounded batch before starting the write; parent controls only
    // test IPC, not production Store transaction behavior.
    let rows: Vec<_> = (1..=BATCH).map(observation).collect();
    wait_for_file(&dir, "start.batch").await;
    mark(&dir, "batch.started");
    store.ingest(&checkpoint(BATCH + 1), &rows).await.unwrap();
    mark(&dir, "batch.committed");
    // Parent should kill this deliberately unclosed writer process. The
    // watchdog also ensures a bug in the test cannot leave an endless child.
    tokio::time::sleep(Duration::from_secs(30)).await;
    store.close().await;
    panic!("fixture writer was not stopped by parent");
}

struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}
impl ChildGuard {
    fn assert_running(&mut self) {
        assert!(
            self.0.try_wait().unwrap().is_none(),
            "fixture writer exited too early"
        );
    }
}
fn is_writer_busy(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .and_then(|e| e.code())
        .and_then(|c| c.parse::<i32>().ok())
        .is_some_and(|c| matches!(c & 0xff, 5 | 6))
}
async fn assert_integrity_and_baseline(path: &Path) {
    let reader = Store::open_read_only_with_registry(path, Registry::default())
        .await
        .unwrap();
    let key = series();
    assert_eq!(
        reader
            .checkpoint(&key.provider, &checkpoint(1).stream)
            .await
            .unwrap(),
        Some(instant(1))
    );
    assert_eq!(
        reader
            .at(&key, instant(0), None)
            .await
            .unwrap()
            .unwrap()
            .observation
            .quantity,
        Some(Quantity::PowerMilliMw(1000))
    );
    assert!(reader.at(&key, instant(1), None).await.unwrap().is_none());
    reader.close().await;
    let mut conn = SqliteConnection::connect_with(&options(path).read_only(true))
        .await
        .unwrap();
    let integrity: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(integrity, "ok");
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM observations")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(
        count, 1,
        "unfinished batch must never be partially retained"
    );
    conn.close().await.unwrap();
}

async fn assert_resume(path: &Path) {
    let writer = Store::open(path).await.unwrap();
    assert_eq!(
        writer
            .ingest(&checkpoint(2), &[observation(1)])
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        writer
            .checkpoint(&series().provider, &checkpoint(2).stream)
            .await
            .unwrap(),
        Some(instant(2))
    );
    assert_eq!(
        writer
            .at(&series(), instant(1), None)
            .await
            .unwrap()
            .unwrap()
            .observation
            .quantity,
        Some(Quantity::PowerMilliMw(1001))
    );
    writer.close().await;
}

#[tokio::test]
async fn writer_crash_rolls_back_after_online_snapshot() {
    let d = tempdir().unwrap();
    let dir = d.path();
    mark(dir, "fixture.guard");
    let mut child = ChildGuard(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "writer_fixture_child",
                "--ignored",
                "--nocapture",
            ])
            .env(FIXTURE_ENV, dir)
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    wait_for_file(dir, "baseline.ready").await;
    child.assert_running();
    let path = dir.join("writer.sqlite");
    let backup = dir.join("online-backup.sqlite");
    assert!(!backup.exists());
    let mut read_conn = SqliteConnection::connect_with(&options(&path).read_only(true))
        .await
        .unwrap();
    let mode: String = sqlx::query_scalar("PRAGMA journal_mode")
        .fetch_one(&mut read_conn)
        .await
        .unwrap();
    assert_eq!(mode, "wal");

    // Test-only lock probe, zero timeout. A SQLITE_BUSY from BEGIN IMMEDIATE
    // proves the actual Store writer holds the SQLite write lock at this
    // instant. Any successful probe rolls back without mutating row contents.
    let mut probe = SqliteConnection::connect_with(&options(&path).busy_timeout(Duration::ZERO))
        .await
        .unwrap();
    mark(dir, "start.batch");
    wait_for_file(dir, "batch.started").await;
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        child.assert_running();
        assert!(
            !dir.join("batch.committed").exists(),
            "batch completed before active-write proof"
        );
        match sqlx::query("BEGIN IMMEDIATE").execute(&mut probe).await {
            Err(ref err) if is_writer_busy(err) => break,
            Ok(_) => {
                sqlx::query("ROLLBACK").execute(&mut probe).await.unwrap();
                assert!(Instant::now() < deadline, "no active writer lock observed");
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            Err(err) => panic!("unexpected fixture lock probe: {err}"),
        }
    }
    // VACUUM INTO is SQLite's supported snapshot of a live DB. A read-only
    // source connection copies the last committed state into a new private
    // test file even with the Store writer's transaction underway.
    // https://sqlite.org/lang_vacuum.html#vacuum_with_an_into_clause
    tokio::time::timeout(
        Duration::from_secs(10),
        sqlx::query("VACUUM INTO ?")
            .bind(backup.to_str().unwrap())
            .execute(&mut read_conn),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(
        !dir.join("batch.committed").exists(),
        "batch completed before snapshot proof"
    );
    // A second BUSY confirms that the backup finished while the Store writer
    // still held its write lock, not after a fast batch happened to commit.
    match sqlx::query("BEGIN IMMEDIATE").execute(&mut probe).await {
        Err(ref err) if is_writer_busy(err) => {}
        Ok(_) => {
            sqlx::query("ROLLBACK").execute(&mut probe).await.unwrap();
            panic!("writer lock not held after online snapshot");
        }
        Err(err) => panic!("unexpected post-snapshot fixture lock probe: {err}"),
    }
    println!(
        "PASS: consistent online snapshot completed while actual Store writer held its write lock"
    );
    // Force termination without any async Store::close or graceful process
    // hook. Verify the app's already committed row+cursor survives and that
    // none of the active batch can escape after restart.
    child.0.kill().unwrap();
    assert!(!child.0.wait().unwrap().success());
    assert!(!dir.join("batch.committed").exists());
    probe.close().await.unwrap();
    read_conn.close().await.unwrap();
    assert_integrity_and_baseline(&backup).await;
    assert_integrity_and_baseline(&path).await;
    // Both the recovered live database and its completed snapshot can be
    // reopened and advanced normally using the actual Store writer again.
    assert_resume(&path).await;
    assert_resume(&backup).await;
    println!(
        "PASS: forced Store writer shutdown rolled back active batch; committed row/cursor and online snapshot recovered and resumed with integrity"
    );
}
