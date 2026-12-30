use control_room::{basemap::Basemap, http, live, rights::Confidential};
use std::{net::SocketAddr, path::Path};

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
    let bind = bind_address()?;
    let private_live = private_live(bind).await?;
    let mut router = http::router_for(Basemap::from_environment(), private_live.is_some());
    if let Some(service) = private_live {
        router = router.merge(service);
        eprintln!("Private live view enabled: real values for the local owner only.");
    }
    let listener = tokio::net::TcpListener::bind(bind).await?;
    eprintln!("Control Room: http://{}", listener.local_addr()?);
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

fn bind_address() -> Result<SocketAddr, std::net::AddrParseError> {
    std::env::var("CONTROL_ROOM_BIND")
        .unwrap_or_else(|_| "127.0.0.1:8080".to_owned())
        .parse()
}

/// Owner-only real values.
async fn private_live(
    bind: SocketAddr,
) -> Result<Option<axum::Router>, Box<dyn std::error::Error>> {
    let enabled = live::enabled(
        std::env::var_os(live::OPT_IN),
        std::env::var_os(live::REMOTE_OPT_IN),
        bind,
    )
    .map_err(|error| error.to_string())?;
    if !enabled {
        return Ok(None);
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
    // As text, because an error returned from main is printed by its fields.
    let router = live::router(key, fingrid, entsoe, epias, database).await;
    Ok(Some(router.map_err(|error| error.to_string())?))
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
