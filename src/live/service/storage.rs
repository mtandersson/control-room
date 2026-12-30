//! One atomic snapshot of the private view's parsed observations.
use super::{BORDERS, Cache, ZONES};
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
};
use std::path::Path;

pub(super) async fn open(path: &Path) -> Result<SqlitePool, sqlx::Error> {
    let mut file = std::fs::OpenOptions::new();
    file.write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut file, 0o600);
    file.open(path)?;
    let options = SqliteConnectOptions::new().filename(path);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS private_live_v1 (
        id INTEGER PRIMARY KEY CHECK(id = 1), payload BLOB NOT NULL
    )",
    )
    .execute(&pool)
    .await?;
    // The Europe view fills series by series, so each has its own row.
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS private_live_europe_v1 (
        entity TEXT NOT NULL, name TEXT NOT NULL, payload BLOB NOT NULL,
        PRIMARY KEY (entity, name)
    )",
    )
    .execute(&pool)
    .await?;
    Ok(pool)
}

pub(super) async fn load(pool: &SqlitePool) -> Result<Cache, sqlx::Error> {
    let bytes: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT payload FROM private_live_v1 WHERE id=1")
            .fetch_optional(pool)
            .await?;
    let Some(bytes) = bytes else {
        return Ok(Cache::default());
    };
    // Slots are positional. Never attach stored readings to a reordered zone or border.
    let (zones, borders, cache): (Vec<&str>, Vec<(&str, &str)>, Cache) =
        serde_json::from_slice(&bytes).map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
    if zones != ZONES || borders != BORDERS {
        return Ok(Cache::default());
    }
    Ok(cache)
}

pub(super) async fn save(pool: &SqlitePool, cache: &Cache) -> Result<(), sqlx::Error> {
    let bytes = serde_json::to_vec(&(ZONES, BORDERS, cache))
        .map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
    sqlx::query("INSERT INTO private_live_v1 VALUES (1, ?) ON CONFLICT(id) DO UPDATE SET payload=excluded.payload")
        .bind(bytes).execute(pool).await?;
    Ok(())
}

pub(in crate::live) async fn load_series(
    pool: &SqlitePool,
) -> Result<Vec<(String, String, Vec<u8>)>, sqlx::Error> {
    sqlx::query_as("SELECT entity, name, payload FROM private_live_europe_v1")
        .fetch_all(pool)
        .await
}

pub(in crate::live) async fn save_series(
    pool: &SqlitePool,
    entity: &str,
    name: &str,
    payload: Vec<u8>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO private_live_europe_v1 VALUES (?, ?, ?)
         ON CONFLICT(entity, name) DO UPDATE SET payload=excluded.payload",
    )
    .bind(entity)
    .bind(name)
    .bind(payload)
    .execute(pool)
    .await?;
    Ok(())
}
