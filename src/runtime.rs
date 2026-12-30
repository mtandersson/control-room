//! Runtime selection of the optional public physical-flow history API.
//! Default remains the independent demo; no startup network access.
use crate::{
    basemap::Basemap,
    history, http,
    rights::{neso_named_link_read_registry, physical_flow_public_registry},
    store::Store,
};
use axum::Router;
use std::{
    ffi::{OsStr, OsString},
    fmt,
    path::PathBuf,
};
use thiserror::Error;

const OPT_IN: &str = "CONTROL_ROOM_ENABLE_PUBLIC_FLOWS";
const NESO_OPT_IN: &str = "CONTROL_ROOM_ENABLE_NESO_NAMED_LINK_HISTORY";
const DATABASE: &str = "CONTROL_ROOM_PERSISTED_DB";

#[derive(Clone, PartialEq, Eq)]
pub enum ReadMode {
    Demo,
    /// Operator explicitly selects a local SQLite database. Only the exact
    /// reviewed physical-flow catalog can be read; current rights still apply.
    PublicFlowHistory {
        database: PathBuf,
    },
    /// Separate exact named-link products, existing read-only database only.
    NesoNamedLinkHistory {
        database: PathBuf,
    },
    /// Both independent opt-ins; no aggregations or scheduler in this mode.
    CombinedFlowHistory {
        database: PathBuf,
    },
}

// Keep diagnostics useful without exposing local filesystem layout. The
// configured path remains available to the server's explicitly opted-in code.
impl fmt::Debug for ReadMode {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Demo => out.write_str("Demo"),
            Self::PublicFlowHistory { .. } => out
                .debug_struct("PublicFlowHistory")
                .finish_non_exhaustive(),
            Self::NesoNamedLinkHistory { .. } => out
                .debug_struct("NesoNamedLinkHistory")
                .finish_non_exhaustive(),
            Self::CombinedFlowHistory { .. } => out
                .debug_struct("CombinedFlowHistory")
                .finish_non_exhaustive(),
        }
    }
}

#[derive(Debug, Error)]
pub enum StartupError {
    #[error(
        "set CONTROL_ROOM_ENABLE_PUBLIC_FLOWS=1 and/or CONTROL_ROOM_ENABLE_NESO_NAMED_LINK_HISTORY=1 with CONTROL_ROOM_PERSISTED_DB to an existing absolute SQLite file, or omit all for demo mode"
    )]
    Configuration,
    #[error("configured persisted database is unavailable")]
    Database,
    #[error("persisted series catalog is unavailable")]
    Catalog,
}
impl ReadMode {
    pub fn from_environment() -> Result<Self, StartupError> {
        Self::from_flags(
            std::env::var_os(OPT_IN),
            std::env::var_os(NESO_OPT_IN),
            std::env::var_os(DATABASE),
        )
    }
    /// Pure parsing for tests; an unset pair is the only implicit demo choice.
    /// No request input, token, or external provider metadata is accepted.
    pub fn from_values(
        flag: Option<OsString>,
        path: Option<OsString>,
    ) -> Result<Self, StartupError> {
        Self::from_flags(flag, None, path)
    }
    pub fn from_flags(
        nordic: Option<OsString>,
        neso: Option<OsString>,
        path: Option<OsString>,
    ) -> Result<Self, StartupError> {
        fn enabled(flag: Option<OsString>) -> Result<bool, StartupError> {
            match flag {
                None => Ok(false),
                Some(flag) if flag == OsStr::new("1") => Ok(true),
                _ => Err(StartupError::Configuration),
            }
        }
        let (nordic, neso) = (enabled(nordic)?, enabled(neso)?);
        match (nordic, neso, path) {
            (false, false, None) => Ok(Self::Demo),
            (true, false, Some(path)) if PathBuf::from(&path).is_absolute() => {
                Ok(Self::PublicFlowHistory {
                    database: path.into(),
                })
            }
            (false, true, Some(path)) if PathBuf::from(&path).is_absolute() => {
                Ok(Self::NesoNamedLinkHistory {
                    database: path.into(),
                })
            }
            (true, true, Some(path)) if PathBuf::from(&path).is_absolute() => {
                Ok(Self::CombinedFlowHistory {
                    database: path.into(),
                })
            }
            _ => Err(StartupError::Configuration),
        }
    }
}

/// The explicit collection CLI selects one of three server-owned, reviewed
/// no-key catalogs. It is not a request-driven permission or arbitrary source
/// selection. Archive products remain independently readable, not scheduled.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CollectionMode {
    Nordic,
    Neso,
    All,
}
impl CollectionMode {
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "nordic" => Some(Self::Nordic),
            "neso" => Some(Self::Neso),
            "all" => Some(Self::All),
            _ => None,
        }
    }
    pub const fn nordic(self) -> bool {
        matches!(self, Self::Nordic | Self::All)
    }
    pub const fn neso(self) -> bool {
        matches!(self, Self::Neso | Self::All)
    }
    pub fn registry(self) -> Result<crate::rights::Registry<'static>, StartupError> {
        use crate::rights::neso_named_link_collect_registry;
        match self {
            Self::Nordic => Ok(physical_flow_public_registry()),
            Self::Neso => Ok(neso_named_link_collect_registry()),
            Self::All => physical_flow_public_registry()
                .pair(neso_named_link_collect_registry())
                .map_err(|_| StartupError::Catalog),
        }
    }
    fn catalog(self) -> Vec<history::PublishedSeries> {
        let mut catalog = Vec::new();
        if self.nordic() {
            catalog.extend(history::pilot_flow_catalog());
        }
        if self.neso() {
            catalog.extend(history::neso_named_link_catalog());
        }
        catalog
    }
}

/// Keep one shared Store instance for the explicit read adapter. Future
/// in-process ingestion may share this handle; no such job is enabled here.
pub struct Application {
    pub router: Router,
    // Preserve ownership for graceful shutdown; never read raw SQLite via HTTP.
    store: Option<Store>,
}
impl Application {
    pub async fn build(mode: &ReadMode) -> Result<Self, StartupError> {
        Self::build_with_basemap(mode, Basemap::unavailable()).await
    }
    pub async fn build_with_basemap(
        mode: &ReadMode,
        basemap: Basemap,
    ) -> Result<Self, StartupError> {
        match mode {
            ReadMode::Demo => Ok(Self {
                router: http::router_with_basemap(basemap),
                store: None,
            }),
            ReadMode::PublicFlowHistory { database }
            | ReadMode::NesoNamedLinkHistory { database }
            | ReadMode::CombinedFlowHistory { database } => {
                // Existing local file only: don't silently create an empty
                // database when the operator misspells the import path.
                if !database.is_file() {
                    return Err(StartupError::Database);
                }
                let (registry, catalog) = match mode {
                    ReadMode::PublicFlowHistory { .. } => (
                        physical_flow_public_registry(),
                        history::pilot_flow_catalog(),
                    ),
                    ReadMode::NesoNamedLinkHistory { .. } => (
                        neso_named_link_read_registry(),
                        history::neso_named_link_catalog(),
                    ),
                    ReadMode::CombinedFlowHistory { .. } => {
                        let registry = physical_flow_public_registry()
                            .pair(neso_named_link_read_registry())
                            .map_err(|_| StartupError::Catalog)?;
                        let mut catalog = history::pilot_flow_catalog();
                        catalog.extend(history::neso_named_link_catalog());
                        (registry, catalog)
                    }
                    ReadMode::Demo => unreachable!(),
                };
                let store = Store::open_read_only_with_registry(database, registry)
                    .await
                    .map_err(|_| StartupError::Database)?;
                Self::with_history_catalog(store, basemap, catalog)
            }
        }
    }
    /// Compose an explicitly requested public read adapter with an already
    /// configured in-process Store. This does not grant permissions: the
    /// shared Store's current registry remains the sole rights authority.
    /// Stop all shared scheduler jobs before calling Application::close.
    pub fn from_public_flow_store(store: Store) -> Result<Self, StartupError> {
        Self::from_public_flow_store_with_basemap(store, Basemap::unavailable())
    }
    pub fn from_public_flow_store_with_basemap(
        store: Store,
        basemap: Basemap,
    ) -> Result<Self, StartupError> {
        Self::with_history_catalog(store, basemap, history::pilot_flow_catalog())
    }
    /// One already opened collection store, shared by every selected bounded
    /// job and the exact corresponding history catalog. No permission is added
    /// here; the current Store registry remains the authority for each read.
    pub fn from_collection_store_with_basemap(
        store: Store,
        mode: CollectionMode,
        basemap: Basemap,
    ) -> Result<Self, StartupError> {
        Self::with_history_catalog(store, basemap, mode.catalog())
    }
    fn with_history_catalog(
        store: Store,
        basemap: Basemap,
        catalog: Vec<history::PublishedSeries>,
    ) -> Result<Self, StartupError> {
        let persisted =
            history::router(store.clone(), catalog).map_err(|_| StartupError::Catalog)?;
        Ok(Self {
            router: http::router_with_basemap(basemap).merge(persisted),
            store: Some(store),
        })
    }

    pub fn startup_label(&self) -> &'static str {
        if self.store.is_some() {
            "synthetic demo + opt-in public physical-flow history"
        } else {
            "synthetic demo"
        }
    }
    pub async fn close(self) {
        // Drop the router's store references before closing the same pool.
        drop(self.router);
        if let Some(store) = self.store {
            store.close().await
        }
    }
}
