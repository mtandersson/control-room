use control_room::{
    basemap::Basemap,
    domain::Interval,
    ingest::{
        StopReason,
        neso::{NesoProviderBudget, ScheduledNeso},
        pilot::{ProviderBudget, ScheduledFlow},
    },
    live,
    rights::{
        Confidential, Registry, neso_named_link_ingest_registry, physical_flow_ingest_registry,
        physical_flow_public_registry,
    },
    runtime::{Application, CollectionMode, ReadMode, StartupError},
    sources::{
        neso::Dataset,
        neso_pilot::{NesoPilot, PilotLink, import_live_day, validate_import_date},
        pilot::{Pilot, PilotClient, Purpose},
    },
    store::Store,
};
use std::{ffi::OsString, net::SocketAddr, path::Path, sync::Arc};

const USAGE: &str = "usage: control-room [import-flow SOURCE FROM_RFC3339 TO_RFC3339 DATABASE | import-neso NESO_SOURCE YYYY-MM-DD DATABASE | scheduled-flow SOURCE[,SOURCE...] START_RFC3339 DATABASE | collect [nordic|neso|all] ABSOLUTE_DATABASE]; SOURCE = svk-se3-se4 | svk-dk2-se4 | energinet-dk2-se4; NESO_SOURCE = neso-{archive2026|daily}-{nemo-link|britned|north-sea-link|viking-link}";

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
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.first().and_then(|s| s.to_str()) {
        None if args.is_empty() => {
            let mode = ReadMode::from_environment().map_err(|error| error.to_string())?;
            let private_live = private_live(&mode).await?;
            let mut application =
                Application::build_with_basemap(&mode, Basemap::from_environment())
                    .await
                    .map_err(|error| error.to_string())?;
            if let Some(service) = private_live {
                application.router = application.router.merge(service);
                eprintln!("Private live view enabled: real values for the local owner only.");
            }
            serve(application, Vec::new(), None).await
        }
        Some("import-flow") => import_once(&args).await,
        Some("import-neso") => import_neso_once(&args).await,
        Some("scheduled-flow") => scheduled(&args).await,
        Some("collect") => collect(&args).await,
        _ => Err(USAGE.into()),
    }
}

fn bind_address() -> Result<SocketAddr, std::net::AddrParseError> {
    std::env::var("CONTROL_ROOM_BIND")
        .unwrap_or_else(|_| "127.0.0.1:8080".to_owned())
        .parse()
}

/// Owner-only real values; never combined with anonymous public history.
async fn private_live(mode: &ReadMode) -> Result<Option<axum::Router>, Box<dyn std::error::Error>> {
    let enabled = live::enabled(
        std::env::var_os(live::OPT_IN),
        std::env::var_os(live::REMOTE_OPT_IN),
        bind_address()?,
    )
    .map_err(|error| error.to_string())?;
    if !enabled {
        return Ok(None);
    }
    if *mode != ReadMode::Demo {
        return Err("private live mode cannot be combined with public history".into());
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
    Ok(Some(live::router(key, fingrid, entsoe, epias).await?))
}

enum CollectionJob {
    Nordic(Pilot, ScheduledFlow),
    Neso(NesoPilot, ScheduledNeso),
}
impl CollectionJob {
    fn id(&self) -> String {
        match self {
            Self::Nordic(pilot, _) => pilot.id().to_owned(),
            Self::Neso(pilot, _) => pilot.catalog_id(),
        }
    }
    async fn run(
        self,
        slots: Arc<tokio::sync::Semaphore>,
        stop: tokio::sync::watch::Receiver<bool>,
    ) -> StopReason {
        match self {
            Self::Nordic(_, job) => job.run(slots, stop).await,
            Self::Neso(_, job) => job.run(slots, stop).await,
        }
    }
}

async fn serve(
    application: Application,
    jobs: Vec<CollectionJob>,
    private_store: Option<Store>,
) -> Result<(), Box<dyn std::error::Error>> {
    let bind = bind_address()?;
    let listener = tokio::net::TcpListener::bind(bind).await?;
    eprintln!(
        "Control Room ({}): http://{}",
        application.startup_label(),
        listener.local_addr()?
    );
    if !jobs.is_empty() {
        eprintln!(
            "Scheduled flow import enabled for {} prepared pilot(s); synthetic demo remains independent.",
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
            let id = job.id();
            let reason = job.run(slots, receiver).await;
            eprintln!("Scheduled flow runner {id} stopped: {reason:?}");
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
        jobs.push(CollectionJob::Nordic(
            pilot,
            ScheduledFlow::prepare(store.clone(), pilot, start, budget, client.clone()).await?,
        ));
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

/// Reject contradictory legacy read flags, relative paths and unreviewed
/// source groups before opening a database or constructing any HTTP clients.
fn collect_config<'a>(
    args: &'a [OsString],
    read_mode: &ReadMode,
) -> Result<(CollectionMode, &'a Path), &'static str> {
    let [_, group, path] = args else {
        return Err(USAGE);
    };
    if read_mode != &ReadMode::Demo {
        return Err(
            "collect selects both collection and eligible public history; omit the separate history environment settings",
        );
    }
    let mode = group
        .to_str()
        .and_then(CollectionMode::from_id)
        .ok_or(USAGE)?;
    let path = Path::new(path);
    if !path.is_absolute() {
        return Err("collect requires an absolute local SQLite file path");
    }
    Ok((mode, path))
}

async fn collect(args: &[OsString]) -> Result<(), Box<dyn std::error::Error>> {
    let read_mode = ReadMode::from_environment().map_err(|error| error.to_string())?;
    let (mode, path) = collect_config(args, &read_mode)?;
    let registry = mode.registry()?;
    // Check eligibility before creating a database. If one provider's grant is
    // expired, it must not block other currently authorized, disjoint sources.
    let mut keys = Vec::new();
    if mode.nordic() {
        keys.extend(Pilot::ALL.into_iter().map(Pilot::key));
    }
    if mode.neso() {
        keys.extend(PilotLink::ALL.into_iter().map(|link| {
            NesoPilot {
                dataset: Dataset::Daily,
                link,
            }
            .key()
        }));
    }
    if !keys.iter().any(|key| {
        use control_room::rights::{Operation, RightsKey, Viewer, series_scope};
        let scope = series_scope(key);
        let right = RightsKey {
            provider: key.provider.as_str(),
            series: key.upstream_series.as_str(),
            scope: &scope,
        };
        let viewer = Viewer::anonymous();
        [Operation::Ingest, Operation::Retain, Operation::ReadApi]
            .into_iter()
            .all(|op| registry.authorize(right, &viewer, op, |_| ()).is_ok())
    }) {
        return Err("no currently authorized collection pilot is available".into());
    }
    let store = open_store(path, registry).await?;
    let mut jobs = Vec::new();
    // Prepare all streams locally before listener startup. A stale/invalid
    // cursor, unavailable rights or broken source disables only that runner,
    // never resets/skips its durable cursor or substitutes other data.
    if mode.nordic() {
        let client = Arc::new(PilotClient::new()?);
        let svk = Arc::new(ProviderBudget::new(Pilot::SvkSe3Se4));
        let energinet = Arc::new(ProviderBudget::new(Pilot::EnerginetDk2Se4));
        for pilot in Pilot::ALL {
            let budget = match pilot {
                Pilot::SvkSe3Se4 | Pilot::SvkDk2Se4 => svk.clone(),
                Pilot::EnerginetDk2Se4 => energinet.clone(),
            };
            match ScheduledFlow::prepare_recent(store.clone(), pilot, budget, client.clone()).await
            {
                Ok(job) => jobs.push(CollectionJob::Nordic(pilot, job)),
                Err(error) => eprintln!("Collection pilot {} unavailable: {error}", pilot.id()),
            }
        }
    }
    if mode.neso() {
        let budget = Arc::new(NesoProviderBudget::new());
        for link in PilotLink::ALL {
            // The archive remains a separate manually imported product. Do
            // not automatically treat the archive as a rolling provider.
            let pilot = NesoPilot {
                dataset: Dataset::Daily,
                link,
            };
            match ScheduledNeso::prepare_recent(store.clone(), pilot, budget.clone()).await {
                Ok(job) => jobs.push(CollectionJob::Neso(pilot, job)),
                Err(error) => eprintln!(
                    "Collection pilot {} unavailable: {error}",
                    pilot.catalog_id()
                ),
            }
        }
    }
    if jobs.is_empty() {
        eprintln!(
            "No collection pilot could start; serving retained history only. Inspect the safe source diagnostics before retrying."
        );
    }
    let application =
        Application::from_collection_store_with_basemap(store, mode, Basemap::from_environment())?;
    serve(application, jobs, None).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn collection_cli_is_explicit_absolute_and_rejects_ambiguous_legacy_flags() {
        let args = ["collect", "all", "/data/control-room.sqlite"].map(OsString::from);
        assert_eq!(
            collect_config(&args, &ReadMode::Demo),
            Ok((CollectionMode::All, Path::new("/data/control-room.sqlite")))
        );
        let read = ReadMode::CombinedFlowHistory {
            database: "/data/control-room.sqlite".into(),
        };
        assert!(collect_config(&args, &read).is_err());
        for group in ["demo", "https://example.invalid", "all,neso", ""] {
            let invalid = ["collect", group, "/data/control-room.sqlite"].map(OsString::from);
            assert!(collect_config(&invalid, &ReadMode::Demo).is_err());
        }
        let relative = ["collect", "nordic", "local.sqlite"].map(OsString::from);
        assert!(collect_config(&relative, &ReadMode::Demo).is_err());
    }
    #[tokio::test]
    async fn invalid_collection_group_does_not_create_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("not-created.sqlite");
        let args = [
            OsString::from("collect"),
            OsString::from("invalid"),
            path.into_os_string(),
        ];
        assert!(collect(&args).await.is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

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
