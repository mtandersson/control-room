use std::net::SocketAddr;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if !args.is_empty() {
        return import_once(&args).await;
    }
    let bind: SocketAddr = std::env::var("CONTROL_ROOM_BIND")
        .unwrap_or_else(|_| "127.0.0.1:8080".to_owned())
        .parse()?;
    let listener = tokio::net::TcpListener::bind(bind).await?;
    eprintln!(
        "Control Room (synthetic demo): http://{}",
        listener.local_addr()?
    );
    let basemap = control_room::basemap::Basemap::from_environment();
    axum::serve(listener, control_room::http::router_with_basemap(basemap))
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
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

/// Private operator command. No upstream values are printed or exposed to the web UI.
async fn import_once(args: &[std::ffi::OsString]) -> Result<(), Box<dyn std::error::Error>> {
    use control_room::{
        domain::Interval,
        rights::physical_flow_ingest_registry,
        sources::pilot::{Pilot, PilotClient, Purpose},
        store::Store,
    };
    const USAGE: &str = "usage: control-room import-flow SOURCE FROM_RFC3339 TO_RFC3339 DATABASE; SOURCE = svk-se3-se4 | svk-dk2-se4 | energinet-dk2-se4";
    let [cmd, source, start, end, path] = args else {
        return Err(USAGE.into());
    };
    if cmd != "import-flow" {
        return Err(USAGE.into());
    }
    let pilot = match source.to_str() {
        Some("svk-se3-se4") => Pilot::SvkSe3Se4,
        Some("svk-dk2-se4") => Pilot::SvkDk2Se4,
        Some("energinet-dk2-se4") => Pilot::EnerginetDk2Se4,
        _ => return Err(USAGE.into()),
    };
    let interval = Interval::new(
        start.to_str().ok_or(USAGE)?.parse()?,
        end.to_str().ok_or(USAGE)?.parse()?,
    )?;
    let store =
        Store::open_with_registry(std::path::Path::new(path), physical_flow_ingest_registry())
            .await
            .map_err(|_| "local flow database unavailable")?;
    let changed = PilotClient::new()?
        .import(&store, pilot, Purpose::OneOff, interval)
        .await?;
    store.close().await;
    println!("Flow import complete: {changed} new or revised observations.");
    Ok(())
}
