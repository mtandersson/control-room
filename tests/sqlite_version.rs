//! Verify the actual linked SQLite library, not just the lockfile. The minimum
//! protects against RUSTSEC-2026-0459 (CVE-2026-119375).
use sqlx::{Connection, SqliteConnection};

#[tokio::test]
async fn bundled_sqlite_contains_the_wal_page_size_fix() {
    let mut connection = SqliteConnection::connect("sqlite::memory:").await.unwrap();
    let version: String = sqlx::query_scalar("SELECT sqlite_version()")
        .fetch_one(&mut connection)
        .await
        .unwrap();
    let parts: Vec<u32> = version
        .split('.')
        .map(|part| part.parse().unwrap())
        .collect();
    assert!(
        parts.as_slice() >= [3, 54, 0].as_slice(),
        "SQLite {version} predates the fix"
    );
    eprintln!("Linked SQLite {version}");
}
