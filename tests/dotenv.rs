//! The binary reads `.env` from its working directory. Invented values only.
use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Command, Stdio},
};

fn command(dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_control-room"));
    command.current_dir(dir).stderr(Stdio::piped());
    // The server reads its sources from the start. Nothing listens here.
    command.env("HTTPS_PROXY", "http://127.0.0.1:9");
    command.env_remove("NO_PROXY").env_remove("no_proxy");
    command.env_remove("https_proxy");
    for (name, _) in std::env::vars_os() {
        let name = name.to_string_lossy().into_owned();
        if name.starts_with("CONTROL_ROOM_") || name == "FINGRID" || name == "ENTSOE" {
            command.env_remove(name);
        }
    }
    command
}

/// Startup messages up to and including the listening line.
fn startup(mut command: Command) -> String {
    let mut child = command.spawn().unwrap();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let mut seen = String::new();
    for line in &mut lines {
        let line = line.unwrap();
        seen.push_str(&line);
        seen.push('\n');
        if line.contains("http://") {
            break;
        }
    }
    child.kill().unwrap();
    child.wait().unwrap();
    seen
}

#[test]
fn env_file_is_read_and_the_environment_wins() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(".env"),
        "CONTROL_ROOM_OFFLINE=1\nCONTROL_ROOM_BIND=127.0.0.1:0\n",
    )
    .unwrap();
    let output = startup(command(dir.path()));
    assert!(output.contains("Loaded settings from .env"), "{output}");
    assert!(output.contains("Offline: no source"), "{output}");

    // An explicit non-loopback bind overrides the file, and is then refused.
    let mut overridden = command(dir.path());
    overridden.env("CONTROL_ROOM_BIND", "0.0.0.0:0");
    let output = overridden.output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("loopback"));
}

#[test]
fn malformed_env_file_stops_without_echoing_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".env"), "FINGRID=\"invented-secret\n").unwrap();
    let output = command(dir.path()).output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(".env could not be read"), "{stderr}");
    assert!(!stderr.contains("invented-secret"));
}

#[test]
fn offline_default_is_ephemeral_and_explicit_missing_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut default = command(dir.path());
    default
        .env("CONTROL_ROOM_OFFLINE", "1")
        .env("CONTROL_ROOM_BIND", "127.0.0.1:0");
    assert!(startup(default).contains("Control Room: http://"));
    assert!(!dir.path().join("data").exists());

    let mut explicit = command(dir.path());
    explicit
        .env("CONTROL_ROOM_OFFLINE", "1")
        .env("CONTROL_ROOM_DATABASE", "missing/fixture.sqlite")
        .env("CONTROL_ROOM_BIND", "127.0.0.1:0");
    let output = explicit.output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("missing/fixture.sqlite"));
    assert!(!dir.path().join("missing").exists());
}

#[test]
fn deliberate_migration_requires_explicit_path_and_never_starts_listener() {
    let dir = tempfile::tempdir().unwrap();
    let mut absent = command(dir.path());
    absent.env("CONTROL_ROOM_MIGRATE_ONLY", "1");
    assert!(!absent.output().unwrap().status.success());
    assert!(!dir.path().join("data").exists());

    let mut conflict = command(dir.path());
    conflict
        .env("CONTROL_ROOM_MIGRATE_ONLY", "1")
        .env("CONTROL_ROOM_OFFLINE", "1")
        .env("CONTROL_ROOM_DATABASE", "fixture.sqlite");
    assert!(!conflict.output().unwrap().status.success());
    assert!(!dir.path().join("fixture.sqlite").exists());

    let mut explicit = command(dir.path());
    explicit
        .env("CONTROL_ROOM_MIGRATE_ONLY", "1")
        .env("CONTROL_ROOM_DATABASE", "fixture.sqlite");
    let output = explicit.output().unwrap();
    assert!(output.status.success(), "{:?}", output);
    let output = String::from_utf8_lossy(&output.stderr);
    assert!(output.contains("Database setup/migration complete"));
    assert!(!output.contains("Control Room: http://"));
    let file = dir.path().join("fixture.sqlite");
    assert!(file.is_file());
    let before = std::fs::read(&file).unwrap();
    let mut offline = command(dir.path());
    offline
        .env("CONTROL_ROOM_OFFLINE", "1")
        .env("CONTROL_ROOM_DATABASE", "fixture.sqlite")
        .env("CONTROL_ROOM_BIND", "127.0.0.1:0");
    assert!(startup(offline).contains("Control Room: http://"));
    assert_eq!(std::fs::read(&file).unwrap(), before);
}

#[tokio::test]
async fn malformed_old_schema_rolls_back_before_exiting_migrate_only() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("malformed-v2.sqlite");
    let opts = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&file)
        .create_if_missing(true);
    use sqlx::Connection;
    let mut db = sqlx::SqliteConnection::connect_with(&opts).await.unwrap();
    for migration in [
        include_str!("../src/migrations/0001_initial.sql"),
        include_str!("../src/migrations/0002_schema_migrations.sql"),
    ] {
        sqlx::raw_sql(migration).execute(&mut db).await.unwrap();
    }
    sqlx::raw_sql(
        "PRAGMA application_id=1131703378; PRAGMA user_version=2;
         INSERT INTO schema_migrations VALUES(2, 1799996400, '0.8.0');
         INSERT INTO series VALUES(1,'physical_flow','border','SE3','SE4','','synthetic','MW');
         INSERT INTO observations VALUES(1,1799996400,1800000000,0.0,0,1800000001);
         INSERT INTO observations VALUES(1,1800000000,1800003600,-7.5,1,1800003601);
         DROP TRIGGER observations_do_not_overlap;",
    )
    .execute(&mut db)
    .await
    .unwrap();
    db.close().await.unwrap();
    let original = std::fs::read(&file).unwrap();

    let mut migrate = command(dir.path());
    migrate
        .env("CONTROL_ROOM_MIGRATE_ONLY", "1")
        .env("CONTROL_ROOM_DATABASE", &file);
    let output = migrate.output().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("database schema is incomplete or inconsistent"),
        "{stderr}"
    );
    assert!(!stderr.contains("Database setup/migration complete"));
    assert!(!stderr.contains("Control Room: http://"));
    assert_eq!(std::fs::read(&file).unwrap(), original);
    // The pre-migration snapshot is of schema 2, not a partially upgraded
    // file. The unchanged original and backup retain the same logical rows.
    let backup = dir.path().join("malformed-v2.sqlite.v2.bak");
    for path in [&file, &backup] {
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(path)
            .read_only(true);
        let mut db = sqlx::SqliteConnection::connect_with(&options)
            .await
            .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>("PRAGMA application_id")
                .fetch_one(&mut db)
                .await
                .unwrap(),
            1131703378
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("PRAGMA user_version")
                .fetch_one(&mut db)
                .await
                .unwrap(),
            2
        );
        assert_eq!(
            sqlx::query_scalar::<_, String>("PRAGMA integrity_check")
                .fetch_one(&mut db)
                .await
                .unwrap(),
            "ok"
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT version FROM schema_migrations ORDER BY version")
                .fetch_all(&mut db)
                .await
                .unwrap(),
            [1, 2]
        );
        assert_eq!(
            sqlx::query_as::<_, (i64, i64, f64, bool, i64)>(
                "SELECT start_s,end_s,value,estimated,written_s FROM observations ORDER BY start_s"
            )
            .fetch_all(&mut db)
            .await
            .unwrap(),
            [
                (1799996400, 1800000000, 0.0, false, 1800000001),
                (1800000000, 1800003600, -7.5, true, 1800003601)
            ]
        );
        let added_objects: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM sqlite_schema WHERE name IN ('observations_reported_extrema','frequency_samples')",
        ).fetch_one(&mut db).await.unwrap();
        assert_eq!(added_objects, 0);
        db.close().await.unwrap();
    }
}
