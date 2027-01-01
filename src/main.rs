use control_room::{basemap::Basemap, http, live, rights::Confidential};
use std::{net::SocketAddr, path::Path};
use tokio::sync::watch;

/// Settings from `.env` in the working directory, if present. Variables already
/// set in the environment win. A parse error never echoes the line, which may
/// hold a key.
fn load_env_file() -> Result<(), &'static str> {
    // `.env` is also a common name for a virtual environment directory.
    if Path::new(".env").is_dir() {
        return Ok(());
    }
    match dotenvy::from_path(".env") {
        Ok(()) => {
            eprintln!("Loaded settings from .env");
            Ok(())
        }
        Err(error) if error.not_found() => Ok(()),
        Err(_) => Err(".env could not be read or parsed; use one KEY=value per line"),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Before the runtime starts: the process must still be single-threaded
    // while the environment changes.
    load_env_file()?;
    run()
}

#[tokio::main]
async fn run() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args_os().len() > 1 {
        return Err("control-room takes no arguments; see .env.example for its settings".into());
    }
    if live::flag(live::MIGRATE_ONLY, std::env::var_os(live::MIGRATE_ONLY))
        .map_err(|error| error.to_string())?
    {
        if live::flag(live::OFFLINE, std::env::var_os(live::OFFLINE))
            .map_err(|error| error.to_string())?
        {
            return Err(
                "CONTROL_ROOM_MIGRATE_ONLY=1 cannot be combined with CONTROL_ROOM_OFFLINE=1".into(),
            );
        }
        live::migrate_database(std::env::var_os(live::DATABASE))
            .await
            .map_err(|error| error.to_string())?;
        eprintln!("Database setup/migration complete; no server or providers started.");
        return Ok(());
    }
    let bind = bind_address()?;
    // Open pages hold a connection each, which the server waits for when it stops.
    let (close, closing) = watch::channel(false);
    let (live, health) = live(bind, closing).await?;
    let router =
        http::secured(http::router_with_health(Basemap::from_environment(), health).merge(live));
    let listener = tokio::net::TcpListener::bind(bind).await?;
    eprintln!("Control Room: http://{}", listener.local_addr()?);
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            shutdown_signal().await;
            close.send_replace(true);
        })
        .await?;
    Ok(())
}

fn bind_address() -> Result<SocketAddr, std::net::AddrParseError> {
    std::env::var("CONTROL_ROOM_BIND")
        .unwrap_or_else(|_| "127.0.0.1:8080".to_owned())
        .parse()
}

/// Owner-only real values.
async fn live(
    bind: SocketAddr,
    closing: watch::Receiver<bool>,
) -> Result<(axum::Router, live::Health), Box<dyn std::error::Error>> {
    // As text, because an error returned from main is printed by its fields.
    let flag = |name| live::flag(name, std::env::var_os(name)).map_err(|error| error.to_string());
    live::check_bind(bind, flag(live::REMOTE_OPT_IN)?).map_err(|error| error.to_string())?;
    let offline = flag(live::OFFLINE)?;
    if offline {
        eprintln!("Offline: no source is contacted.");
    }
    let key = Confidential::from_env(live::GRID_KEY).ok();
    let fingrid = Confidential::from_env(live::FINGRID_KEY).ok();
    let entsoe = Confidential::from_env(live::ENTSOE_KEY).ok();
    let username = Confidential::from_env(live::EPIAS_USERNAME).ok();
    let password = Confidential::from_env(live::EPIAS_PASSWORD).ok();
    if username.is_some() != password.is_some() {
        eprintln!(
            "Türkiye's price needs both {} and {}; only one is set.",
            live::EPIAS_USERNAME,
            live::EPIAS_PASSWORD
        );
    }
    let epias = username.zip(password);
    let database = std::env::var_os(live::DATABASE);
    let router =
        live::router_with_health(offline, key, fingrid, entsoe, epias, database, closing).await;
    Ok(router.map_err(|error| error.to_string())?)
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        if let Ok(mut terminate) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {},
                _ = terminate.recv() => {},
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
