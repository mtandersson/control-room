//! Runtime selection of the optional public physical-flow history API.
//! Default remains the independent demo; no startup network access.
use crate::{basemap::Basemap, history, http, rights::physical_flow_public_registry, store::Store};
use axum::Router;
use std::{
    ffi::{OsStr, OsString},
    fmt,
    path::PathBuf,
};
use thiserror::Error;

const OPT_IN: &str = "CONTROL_ROOM_ENABLE_PUBLIC_FLOWS";
const DATABASE: &str = "CONTROL_ROOM_PERSISTED_DB";

#[derive(Clone, PartialEq, Eq)]
pub enum ReadMode {
    Demo,
    /// Operator explicitly selects a local SQLite database. Only the exact
    /// reviewed physical-flow catalog can be read; current rights still apply.
    PublicFlowHistory {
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
        }
    }
}

#[derive(Debug, Error)]
pub enum StartupError {
    #[error(
        "set CONTROL_ROOM_ENABLE_PUBLIC_FLOWS=1 and CONTROL_ROOM_PERSISTED_DB to an existing absolute SQLite file, or omit both for demo mode"
    )]
    Configuration,
    #[error("configured persisted database is unavailable")]
    Database,
    #[error("persisted series catalog is unavailable")]
    Catalog,
}
impl ReadMode {
    pub fn from_environment() -> Result<Self, StartupError> {
        Self::from_values(std::env::var_os(OPT_IN), std::env::var_os(DATABASE))
    }
    /// Pure parsing for tests; an unset pair is the only implicit demo choice.
    /// No request input, token, or external provider metadata is accepted.
    pub fn from_values(
        flag: Option<OsString>,
        path: Option<OsString>,
    ) -> Result<Self, StartupError> {
        match (flag, path) {
            (None, None) => Ok(Self::Demo),
            (Some(flag), Some(path)) if flag == OsStr::new("1") => {
                let database = PathBuf::from(path);
                if !database.is_absolute() {
                    return Err(StartupError::Configuration);
                }
                Ok(Self::PublicFlowHistory { database })
            }
            _ => Err(StartupError::Configuration),
        }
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
            ReadMode::PublicFlowHistory { database } => {
                // Existing local file only: don't silently create an empty
                // database when the operator misspells the import path.
                if !database.is_file() {
                    return Err(StartupError::Database);
                }
                let store =
                    Store::open_read_only_with_registry(database, physical_flow_public_registry())
                        .await
                        .map_err(|_| StartupError::Database)?;
                Self::from_public_flow_store_with_basemap(store, basemap)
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
        let persisted = history::router(store.clone(), history::pilot_flow_catalog())
            .map_err(|_| StartupError::Catalog)?;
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
