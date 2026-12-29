use control_room::{
    basemap::Basemap,
    domain::Interval,
    ingest::pilot::{ProviderBudget, ScheduledFlow},
    rights::{
        Registry, neso_named_link_ingest_registry, physical_flow_ingest_registry,
        physical_flow_public_registry,
    },
    runtime::{Application, ReadMode, StartupError},
    sources::{
        neso_pilot::{NesoPilot, import_live_day, validate_import_date},
        pilot::{Pilot, PilotClient, Purpose},
    },
    store::Store,
};
use std::{ffi::OsString, net::SocketAddr, path::Path, sync::Arc};

const USAGE: &str = "usage: control-room [import-flow SOURCE FROM_RFC3339 TO_RFC3339 DATABASE | import-neso NESO_SOURCE YYYY-MM-DD DATABASE | scheduled-flow SOURCE[,SOURCE...] START_RFC3339 DATABASE]; SOURCE = svk-se3-se4 | svk-dk2-se4 | energinet-dk2-se4; NESO_SOURCE = neso-{archive2026|daily}-{nemo-link|britned|north-sea-link|viking-link}";

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.first().and_then(|s| s.to_str()) {
        None if args.is_empty() => {
            let mode = ReadMode::from_environment().map_err(|error| error.to_string())?;
            let application = Application::build_with_basemap(&mode, Basemap::from_environment())
                .await
                .map_err(|error| error.to_string())?;
            serve(application, Vec::new(), None).await
        }
        Some("import-flow") => import_once(&args).await,
        Some("import-neso") => import_neso_once(&args).await,
        Some("scheduled-flow") => scheduled(&args).await,
        _ => Err(USAGE.into()),
    }
}

async fn serve(
    application: Application,
    jobs: Vec<ScheduledFlow>,
    private_store: Option<Store>,
) -> Result<(), Box<dyn std::error::Error>> {
    let bind: SocketAddr = std::env::var("CONTROL_ROOM_BIND")
        .unwrap_or_else(|_| "127.0.0.1:8080".to_owned())
        .parse()?;
    let listener = tokio::net::TcpListener::bind(bind).await?;
    eprintln!(
        "Control Room ({}): http://{}",
        application.startup_label(),
        listener.local_addr()?
    );
    if !jobs.is_empty() {
        eprintln!(
            "Scheduled flow import enabled for {} explicitly selected pilot(s); synthetic demo remains independent.",
            jobs.len()
        );
    }
    let slots = Arc::new(tokio::sync::Semaphore::new(2));
    let (stop, receiver) = tokio::sync::watch::channel(false);
    let mut tasks = Vec::new();
    for job in jobs {
        let slots = slots.clone();
        let receiver = receiver.clone();
        tasks.push(tokio::spawn(async move {
            let reason = job.run(slots, receiver).await;
            eprintln!("Scheduled flow runner stopped: {reason:?}");
        }));
    }
    let signal_stop = stop.clone();
    let result = axum::serve(listener, application.router.clone())
        .with_graceful_shutdown(async move {
            shutdown_signal().await;
            let _ = signal_stop.send(true);
        })
        .await;
    let _ = stop.send(true);
    for task in tasks {
        if task.await.is_err() {
            eprintln!("Scheduled flow runner failed.");
        }
    }
    // The application owns the store in public mode. Private mode retains
    // ownership here because no persisted read routes were mounted.
    application.close().await;
    if let Some(store) = private_store {
        store.close().await;
    }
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

fn pilot_list(input: &str) -> Result<Vec<Pilot>, &'static str> {
    let mut pilots = Vec::new();
    for name in input.split(',') {
        let p = Pilot::from_id(name).ok_or(USAGE)?;
        if pilots.contains(&p) {
            return Err(USAGE);
        }
        pilots.push(p);
    }
    Ok(pilots)
}
async fn open_store(
    path: &Path,
    registry: Registry<'static>,
) -> Result<Store, Box<dyn std::error::Error>> {
    Store::open_with_registry(path, registry)
        .await
        .map_err(|_| "local flow database unavailable".into())
}

/// Private operator command. No upstream values are printed or exposed to the web UI.
async fn import_once(args: &[OsString]) -> Result<(), Box<dyn std::error::Error>> {
    let [_, source, start, end, path] = args else {
        return Err(USAGE.into());
    };
    let pilot = source.to_str().and_then(Pilot::from_id).ok_or(USAGE)?;
    let interval = Interval::new(
        start.to_str().ok_or(USAGE)?.parse()?,
        end.to_str().ok_or(USAGE)?.parse()?,
    )?;
    pilot.validate_window(interval)?;
    let store = open_store(Path::new(path), physical_flow_ingest_registry()).await?;
    let changed = PilotClient::new()?
        .import(&store, pilot, Purpose::OneOff, interval)
        .await?;
    store.close().await;
    println!("Flow import complete: {changed} new or revised observations.");
    Ok(())
}

/// Explicit operator command. Only one reviewed link/product and one elapsed
/// local settlement day, no automatic mode or aggregate. Print counts only.
async fn import_neso_once(args: &[OsString]) -> Result<(), Box<dyn std::error::Error>> {
    let [_, source, date_str, path] = args else {
        return Err(USAGE.into());
    };
    let pilot = source.to_str().and_then(NesoPilot::from_id).ok_or(USAGE)?;
    let raw = date_str.to_str().ok_or(USAGE)?;
    let date: chrono::NaiveDate = raw.parse().map_err(|_| USAGE)?;
    if raw != date.format("%Y-%m-%d").to_string() {
        return Err(USAGE.into());
    }
    validate_import_date(pilot, date)?;
    let store = open_store(Path::new(path), neso_named_link_ingest_registry()).await?;
    let result = import_live_day(&store, pilot, date).await;
    store.close().await;
    let changed = result?;
    println!("NESO import complete: {changed} new or revised observations.");
    Ok(())
}

/// The writer and opt-in reader must refer to the exact same configured path.
/// Reject ambiguity before opening or creating any database.
fn scheduled_registry(mode: &ReadMode, path: &Path) -> Result<Registry<'static>, StartupError> {
    match mode {
        ReadMode::Demo => Ok(physical_flow_ingest_registry()),
        ReadMode::PublicFlowHistory { database } if path.is_absolute() && database == path => {
            Ok(physical_flow_public_registry())
        }
        ReadMode::PublicFlowHistory { .. }
        | ReadMode::NesoNamedLinkHistory { .. }
        | ReadMode::CombinedFlowHistory { .. } => Err(StartupError::Configuration),
    }
}

async fn scheduled(args: &[OsString]) -> Result<(), Box<dyn std::error::Error>> {
    let [_, source, start, path] = args else {
        return Err(USAGE.into());
    };
    let pilots = pilot_list(source.to_str().ok_or(USAGE)?)?;
    let start = start.to_str().ok_or(USAGE)?.parse()?;
    let mode = ReadMode::from_environment().map_err(|error| error.to_string())?;
    if matches!(
        &mode,
        ReadMode::NesoNamedLinkHistory { .. } | ReadMode::CombinedFlowHistory { .. }
    ) {
        return Err("scheduled flow cannot be combined with named-link read history".into());
    }
    let registry = scheduled_registry(&mode, Path::new(path)).map_err(|_| {
        "scheduled database must exactly match the absolute public history path when public flows are enabled"
    })?;
    let has_database = Path::new(path).is_file();
    let now = chrono::Utc::now();
    for &pilot in &pilots {
        ScheduledFlow::validate_start_boundary(pilot, start, now, has_database)?;
    }
    let store = open_store(Path::new(path), registry).await?;
    let client = Arc::new(PilotClient::new()?);
    // Two origins, three reviewed pilots. Explicitly share both Svk jobs'
    // budget, and a distinct budget for Energinet.
    let svk = Arc::new(ProviderBudget::new(Pilot::SvkSe3Se4));
    let energinet = Arc::new(ProviderBudget::new(Pilot::EnerginetDk2Se4));
    let mut jobs = Vec::new();
    for pilot in pilots {
        let budget = match pilot {
            Pilot::SvkSe3Se4 | Pilot::SvkDk2Se4 => svk.clone(),
            Pilot::EnerginetDk2Se4 => energinet.clone(),
        };
        // Finish validating every job before starting any I/O.
        jobs.push(
            ScheduledFlow::prepare(store.clone(), pilot, start, budget, client.clone()).await?,
        );
    }
    let basemap = Basemap::from_environment();
    let (application, private_store) = match mode {
        ReadMode::Demo => (
            Application::build_with_basemap(&ReadMode::Demo, basemap).await?,
            Some(store),
        ),
        ReadMode::PublicFlowHistory { .. } => (
            Application::from_public_flow_store_with_basemap(store, basemap)?,
            None,
        ),
        // `scheduled_registry` rejects these before opening the database or
        // constructing any provider client. Named-link read modes are readonly.
        ReadMode::NesoNamedLinkHistory { .. } | ReadMode::CombinedFlowHistory { .. } => {
            return Err(StartupError::Configuration.into());
        }
    };
    serve(application, jobs, private_store).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_scheduler_requires_exact_same_absolute_store_and_explicit_flag() {
        let path = Path::new("/data/flows.sqlite");
        let mode = ReadMode::PublicFlowHistory {
            database: path.to_path_buf(),
        };
        assert!(scheduled_registry(&mode, path).is_ok());
        assert!(scheduled_registry(&mode, Path::new("/data/other.sqlite")).is_err());
        assert!(scheduled_registry(&mode, Path::new("flows.sqlite")).is_err());
        assert!(scheduled_registry(&ReadMode::Demo, Path::new("flows.sqlite")).is_ok());
        for mode in [
            ReadMode::NesoNamedLinkHistory {
                database: path.to_path_buf(),
            },
            ReadMode::CombinedFlowHistory {
                database: path.to_path_buf(),
            },
        ] {
            assert!(scheduled_registry(&mode, path).is_err());
        }
    }
    #[test]
    fn only_explicit_distinct_fixed_sources_allowed() {
        assert_eq!(
            pilot_list("svk-se3-se4,energinet-dk2-se4").unwrap(),
            vec![Pilot::SvkSe3Se4, Pilot::EnerginetDk2Se4]
        );
        for invalid in [
            "",
            "svk-se3-se4,svk-se3-se4",
            "https://example.org",
            "svk-se3-se4,",
            "anything",
        ] {
            assert!(pilot_list(invalid).is_err());
        }
    }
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
    #[tokio::test]
    async fn invalid_neso_commands_do_not_create_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("must-not-be-created.sqlite");
        for (source, date) in [
            ("anything", "2026-02-01"),
            ("neso-archive2026-all-links", "2026-02-01"),
            ("neso-archive2026-nemo-link", "2026-2-1"),
            ("neso-archive2026-nemo-link", "2025-02-01"),
            ("neso-archive2026-nemo-link", "2026-02-30"),
            ("neso-daily-nemo-link", "2026-10-04"),
            ("neso-daily-nemo-link", "2100-01-01"),
        ] {
            let args = [
                OsString::from("import-neso"),
                OsString::from(source),
                OsString::from(date),
                path.as_os_str().to_owned(),
            ];
            assert!(import_neso_once(&args).await.is_err());
            assert!(!path.exists());
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        for pilot in NesoPilot::ALL {
            assert_eq!(NesoPilot::from_id(&pilot.catalog_id()), Some(pilot));
        }
    }
    #[tokio::test]
    async fn neso_command_refuses_unrelated_database_without_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("unrelated.sqlite");
        std::fs::write(&path, b"unrelated sentinel").unwrap();
        let args = [
            OsString::from("import-neso"),
            OsString::from("neso-archive2026-nemo-link"),
            OsString::from("2026-02-01"),
            path.as_os_str().to_owned(),
        ];
        assert!(import_neso_once(&args).await.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"unrelated sentinel");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
    #[tokio::test]
    async fn invalid_scheduled_boundaries_do_not_create_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("must-not-be-created.sqlite");
        for start in [
            "2025-01-03T11:01:00Z",
            "2300-01-03T11:00:00Z",
            "1970-01-01T00:00:00Z",
        ] {
            let args = [
                OsString::from("scheduled-flow"),
                OsString::from("svk-se3-se4"),
                OsString::from(start),
                path.as_os_str().to_owned(),
            ];
            assert!(scheduled(&args).await.is_err());
            assert!(!path.exists());
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
