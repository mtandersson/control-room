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
    let mode =
        control_room::runtime::ReadMode::from_environment().map_err(|error| error.to_string())?;
    let basemap = control_room::basemap::Basemap::from_environment();
    let application = control_room::runtime::Application::build_with_basemap(&mode, basemap)
        .await
        .map_err(|error| error.to_string())?;
    let listener = tokio::net::TcpListener::bind(bind).await?;
    eprintln!(
        "Control Room ({}): http://{}",
        application.startup_label(),
        listener.local_addr()?
    );
    let result = axum::serve(listener, application.router.clone())
        .with_graceful_shutdown(shutdown_signal())
        .await;
    application.close().await;
    result?;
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
    let pilot = source.to_str().and_then(Pilot::from_id).ok_or(USAGE)?;
    let interval = Interval::new(
        start.to_str().ok_or(USAGE)?.parse()?,
        end.to_str().ok_or(USAGE)?.parse()?,
    )?;
    pilot.validate_window(interval)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[tokio::test]
    async fn invalid_import_windows_do_not_create_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("must-not-be-created.sqlite");
        for (start, end) in [
            ("2025-01-03T11:01:00Z", "2025-01-03T11:15:00Z"), // misaligned start
            ("2025-01-03T11:00:00Z", "2025-01-03T11:16:00Z"), // misaligned end
            ("2025-01-03T11:00:00Z", "2025-01-04T11:15:00Z"), // >24h
            ("2300-01-03T11:00:00Z", "2300-01-03T11:15:00Z"), // future
        ] {
            let args = [
                OsString::from("import-flow"),
                OsString::from("svk-se3-se4"),
                OsString::from(start),
                OsString::from(end),
                path.as_os_str().to_owned(),
            ];
            assert!(import_once(&args).await.is_err());
            assert!(!path.exists());
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
