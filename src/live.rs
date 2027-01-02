//! Private real values, kept in a local SQLite database: SE1–SE4 in detail,
//! an overview of Europe, and production and grid frequency. See `docs/private-live.md`.
#[cfg(test)]
mod api;
mod backfill;
mod background;
mod catalog;
mod changes;
mod choice;
mod collect;
mod coverage;
mod elma;
mod energinet_limit;
mod entsoe;
mod epias;
mod europe;
mod explorer;
mod frequency_history;
mod gb;
mod grid;
mod health;
mod historical_usual;
mod history;
mod link_normal;
mod mix;
mod national;
mod net;
mod observed;
mod origins;
mod parse;
mod parts;
mod power;
mod price_chart;
mod rates;
mod reach;
mod series;
mod sources;
mod sweden;
mod trend;
mod usual;

pub use epias::Login;
pub use health::Health;
pub use net::{Fetch, Post};

use crate::{
    error::ApiError,
    rights::{Confidential, private_live::can_cache_live},
    store::{OpenError, Store},
};

use std::{ffi::OsString, net::SocketAddr, path::Path, sync::Arc};
use tokio::sync::watch;

pub const REMOTE_OPT_IN: &str = "CONTROL_ROOM_PRIVATE_LIVE_ALLOW_REMOTE";
/// For tests and development: no source is contacted, so only what the
/// database already holds is shown, and nothing is written to it.
pub const OFFLINE: &str = "CONTROL_ROOM_OFFLINE";
/// Explicitly prepare a selected database and exit without starting the server
/// or contacting providers. Never combines with read-only offline inspection.
pub const MIGRATE_ONLY: &str = "CONTROL_ROOM_MIGRATE_ONLY";
/// Optional Rebase Grid API key. Without it the open tier is enough.
pub const GRID_KEY: &str = "REBASE_GRID";
/// Optional Fingrid open data API key. Without it Fingrid is not contacted.
pub const FINGRID_KEY: &str = "FINGRID";
/// Optional ENTSO-E Transparency Platform token. Without it the Europe view
/// reads ENTSO-E data through the Rebase Grid API only.
pub const ENTSOE_KEY: &str = "ENTSOE";
/// Optional account on EPİAŞ' transparency platform, both or neither. Without
/// it Türkiye has no price.
pub const EPIAS_USERNAME: &str = "EPIAS_USERNAME";
pub const EPIAS_PASSWORD: &str = "EPIAS_PASSWORD";

/// The database file. An empty value keeps everything in memory only.
pub const DATABASE: &str = "CONTROL_ROOM_DATABASE";
const DEFAULT_DATABASE: &str = "data/control-room.sqlite";

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("{error} ({path}, set with {DATABASE})")]
    Database { path: String, error: OpenError },
    #[error("{MIGRATE_ONLY}=1 requires an explicit nonempty {DATABASE}")]
    MigrationPath,
    #[error("the current source permissions do not allow retaining this database")]
    Retention,
    #[error(transparent)]
    Client(#[from] reqwest::Error),
    #[error("{0} is outside the permitted history range")]
    Backfill(&'static str),
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("{0} accepts only the value 1")]
    Value(&'static str),
    #[error(
        "Control Room binds loopback only; set {REMOTE_OPT_IN}=1 if access is otherwise restricted"
    )]
    Bind,
}

/// A deliberate, local-only setup/migration, using the same snapshot and
/// transaction as normal startup, but with no network client or listener.
pub async fn migrate_database(database: Option<OsString>) -> Result<(), StartError> {
    let path = database
        .filter(|value| !value.is_empty())
        .ok_or(StartError::MigrationPath)?;
    if !can_cache_live() {
        return Err(StartError::Retention);
    }
    let store = Store::open(Path::new(&path))
        .await
        .map_err(|error| StartError::Database {
            path: path.to_string_lossy().into_owned(),
            error,
        })?;
    store.close().await;
    Ok(())
}

async fn open_store(
    offline: bool,
    database: Option<OsString>,
) -> Result<(Store, bool), StartError> {
    let explicit = database.is_some();
    let database = database.unwrap_or_else(|| DEFAULT_DATABASE.into());
    let path = Path::new(&database);
    let error = |error| StartError::Database {
        path: database.to_string_lossy().into_owned(),
        error,
    };
    let retention = can_cache_live();
    // No persistent access beyond the source rights policy.
    if offline && explicit && !database.is_empty() && !retention {
        return Err(StartError::Retention);
    }
    let durable = !database.is_empty()
        && retention
        && (!offline
            || explicit
            || match std::fs::symlink_metadata(path) {
                Ok(_) => true,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
                Err(err) => return Err(error(err.into())),
            });
    let store = match (durable, offline) {
        (true, true) => Store::open_read_only(path).await,
        (true, false) => Store::open(path).await,
        (false, _) => Store::in_memory().await,
    }
    .map_err(error)?;
    Ok((if offline { store.only_read() } else { store }, durable))
}

/// All private routes, reading over the network with whichever keys are set.
/// The values on the map are collected from here on, also when nobody looks,
/// unless `offline`, when no source is contacted at all. `closing` turns true
/// when the server is to stop.
pub async fn router(
    offline: bool,
    grid_key: Option<Confidential<String>>,
    fingrid_key: Option<Confidential<String>>,
    entsoe_key: Option<Confidential<String>>,
    epias: Option<Login>,
    database: Option<OsString>,
    closing: watch::Receiver<bool>,
) -> Result<axum::Router, StartError> {
    router_with_health(
        offline,
        grid_key,
        fingrid_key,
        entsoe_key,
        epias,
        database,
        closing,
    )
    .await
    .map(|(router, _)| router)
}

/// The complete live router and the operational probe state it owns.
pub async fn router_with_health(
    offline: bool,
    grid_key: Option<Confidential<String>>,
    fingrid_key: Option<Confidential<String>>,
    entsoe_key: Option<Confidential<String>>,
    epias: Option<Login>,
    database: Option<OsString>,
    closing: watch::Receiver<bool>,
) -> Result<(axum::Router, Health), StartError> {
    let history = backfill::Config::from_values(
        std::env::var_os(backfill::HISTORY_DAYS),
        std::env::var_os(backfill::FLOW_DAYS),
    )
    .map_err(StartError::Backfill)?;
    let (store, durable) = open_store(offline, database).await?;
    let keyed = grid_key.is_some();
    let keys = series::Keys {
        entsoe: entsoe_key.is_some(),
        fingrid: fingrid_key.is_some(),
        ..Default::default()
    };
    // One shared client; each key still goes to its own origin only.
    let (fetch, post, exchanges) = if offline {
        (net::no_fetch(), net::no_post(), Default::default())
    } else {
        net::network(
            store.clone(),
            durable,
            grid_key,
            fingrid_key,
            entsoe_key,
            epias,
        )
        .await?
    };
    let pace = Arc::new(grid::Pace::new(keyed));
    let collect = fetch.clone();
    let usual = usual::Service::new(fetch.clone(), pace.clone(), store.clone());
    let (raw_fetch, raw_post) = (fetch.clone(), post.clone());
    let (fetch, post) = grid::paced(fetch, post, pace.clone());
    let collector =
        collect::Collector::new(collect, exchanges, keys, keyed, pace.clone(), store.clone());
    let collector = Arc::new(collector.restored().await);
    let mix = mix::Mix::new(fetch.clone(), store.clone());
    let trend = trend::Trend::new(fetch.clone(), store.clone());
    let power = Arc::new(power::Power::new(fetch, post, store.clone(), keys.entsoe));
    let recent = std::env::var("CONTROL_ROOM_BACKGROUND_POWER").as_deref() != Ok("0");
    let run_background = recent || durable && history.enabled();
    let health = Health::new(store.clone(), offline, durable, run_background);
    if !offline {
        // Before the first request, whose answer depends on it.
        collector.began.get_or_init(std::time::Instant::now);
        tokio::spawn(health.map.clone().run(
            closing.clone(),
            collector.clone().collect(health.map.clone()),
        ));
        if run_background {
            let deferred = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let (fetch, post) = grid::background(raw_fetch, raw_post, pace, deferred.clone());
            let reader = power.background_reader(fetch.clone(), post, keyed);
            let backfill = (durable && history.enabled())
                .then(|| backfill::Backfill::new(history, fetch, store.clone()));
            tokio::spawn(health.background.clone().run(
                closing.clone(),
                background::power(
                    collector.clone(),
                    reader,
                    deferred,
                    closing.clone(),
                    recent,
                    backfill,
                    health.background.clone(),
                ),
            ));
        }
    }
    Ok((
        europe::router(collector.clone())
            .merge(explorer::router(store.clone()))
            .merge(coverage::router(
                store.clone(),
                collector.keys,
                coverage::CoverageCollection {
                    offline,
                    durable,
                    recent_power: !offline && recent,
                    history: !offline && durable && history.enabled(),
                    history_days: history.days(),
                    flow_days: history.flow_days(),
                },
            ))
            .merge(price_chart::router(store.clone()))
            .merge(link_normal::router(store.clone()))
            .merge(history::router(store))
            .merge(sweden::router(collector.clone()))
            .merge(changes::router(collector, closing))
            .merge(power::router(power))
            .merge(mix::router(mix))
            .merge(trend::router(trend))
            .merge(usual::router(usual))
            .method_not_allowed_fallback(|| async { ApiError::METHOD }),
        health,
    ))
}

/// How many sources have failed several times in a row and not answered since.
pub fn failing_sources() -> usize {
    reach::REACH.down(std::time::Instant::now())
}

/// Whether a flag from the environment is set. Only the value 1 sets it.
pub fn flag(name: &'static str, value: Option<OsString>) -> Result<bool, ConfigError> {
    match value {
        None => Ok(false),
        Some(value) if value == "1" => Ok(true),
        Some(_) => Err(ConfigError::Value(name)),
    }
}

/// The values are for the owner only, so listening on anything but loopback
/// takes `remote`, for container port mapping. The routes still answer loopback
/// `Host` names only.
pub fn check_bind(bind: SocketAddr, remote: bool) -> Result<(), ConfigError> {
    if remote || bind.ip().is_loopback() {
        Ok(())
    } else {
        Err(ConfigError::Bind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_unless_explicit() {
        let local: SocketAddr = "127.0.0.1:8080".parse().unwrap();
        let open: SocketAddr = "0.0.0.0:8080".parse().unwrap();
        assert_eq!(check_bind(local, false), Ok(()));
        assert_eq!(check_bind(open, false), Err(ConfigError::Bind));
        assert_eq!(check_bind(open, true), Ok(()));
    }

    #[test]
    fn a_flag_is_set_by_one_only() {
        assert_eq!(flag(OFFLINE, None), Ok(false));
        assert_eq!(flag(OFFLINE, Some("1".into())), Ok(true));
        assert_eq!(
            flag(OFFLINE, Some("true".into())),
            Err(ConfigError::Value(OFFLINE))
        );
    }

    #[tokio::test]
    async fn offline_asks_nobody_and_leaves_the_database_alone() {
        use tower::ServiceExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite");
        migrate_database(Some(path.clone().into())).await.unwrap();
        let (_open, closing) = watch::channel(false);
        let database = || Some(path.clone().into());
        let open = || router(true, None, None, None, None, database(), closing.clone());
        for uri in [
            "/api/v1/live/se",
            "/api/v1/live/changes",
            "/api/v1/live/europe?zone=SE4",
            "/api/v1/live/production?zone=SE4",
            "/api/v1/live/frequency",
            "/api/v1/live/mix?zone=SE4",
            "/api/v1/live/trend?zone=SE4",
            "/api/v1/live/usual?zone=SE4",
            "/api/v1/live/zone-history?zone=SE4&at=2025-01-15T13%3A00%3A00Z",
            "/api/v1/live/coverage",
        ] {
            let request = axum::http::Request::get(uri)
                .header("host", "localhost")
                .body(axum::body::Body::empty())
                .unwrap();
            let answer = open().await.unwrap().oneshot(request).await.unwrap();
            assert_eq!(answer.status(), axum::http::StatusCode::OK, "{uri}");
        }
        // A refresh goes on after its request has been answered.
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let file = format!("sqlite:{}", path.display());
        let file = sqlx::SqlitePool::connect(&file).await.unwrap();
        let noted: i64 = sqlx::query_scalar("SELECT count(*) FROM fetches")
            .fetch_one(&file)
            .await
            .unwrap();
        assert_eq!(noted, 0);
    }
}
