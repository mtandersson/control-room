//! Private real values with an optional local SQLite cache: SE1–SE4 in detail,
//! an overview of Europe, and production and grid frequency. The default demo never constructs these routers
//! or their client.
//! See `docs/private-live.md`.
mod entsoe;
mod epias;
mod europe;
mod gb;
mod mix;
mod national;
mod parse;
mod power;
mod service;
mod trend;

pub use epias::Login;
pub use service::{Fetch, Post, Service};

use crate::rights::Confidential;

use std::{ffi::OsString, net::SocketAddr, sync::Arc};

pub const OPT_IN: &str = "CONTROL_ROOM_ENABLE_PRIVATE_LIVE";
pub const REMOTE_OPT_IN: &str = "CONTROL_ROOM_PRIVATE_LIVE_ALLOW_REMOTE";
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

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("private live flags accept only the value 1")]
    Value,
    #[error(
        "private live mode binds loopback only; set CONTROL_ROOM_PRIVATE_LIVE_ALLOW_REMOTE=1 if access is otherwise restricted"
    )]
    Bind,
}

/// All private routes, reading over the network with whichever keys are set.
/// The values on the map are collected from here on, also when nobody looks.
pub async fn router(
    grid_key: Option<Confidential<String>>,
    fingrid_key: Option<Confidential<String>>,
    entsoe_key: Option<Confidential<String>>,
    epias: Option<Login>,
) -> Result<axum::Router, reqwest::Error> {
    let (keyed, fingrid) = (grid_key.is_some(), fingrid_key.is_some());
    let entsoe = entsoe_key.is_some();
    // One shared client; each key still goes to its own origin only.
    let (fetch, post, epias) = service::network(grid_key, fingrid_key, entsoe_key, epias)?;
    let mut se = Service::new(fetch.clone());
    if fingrid {
        se = se.with_fingrid();
    }
    let mut europe = europe::Europe::new(fetch.clone(), keyed);
    if entsoe {
        europe = europe.with_entsoe();
    }
    if let Some(post) = epias {
        europe = europe.with_epias(post);
    }
    let europe = Arc::new(europe.with_local_cache().await);
    let mix = mix::Mix::new(fetch.clone()).with_local_cache().await;
    let trend = trend::Trend::new(fetch.clone()).with_local_cache().await;
    let power = power::Power::new(fetch, post).with_local_cache().await;
    let se = Arc::new(se.with_local_cache().await);
    tokio::spawn(se.clone().collect());
    tokio::spawn(europe.clone().collect());
    Ok(service::router(se)
        .merge(europe::router(europe))
        .merge(power::router(power))
        .merge(mix::router(mix))
        .merge(trend::router(trend)))
}

/// Whether the mode is on. `remote` allows a non-loopback bind, for container
/// port mapping. The route still answers loopback `Host` names only.
pub fn enabled(
    enable: Option<OsString>,
    remote: Option<OsString>,
    bind: SocketAddr,
) -> Result<bool, ConfigError> {
    fn flag(value: Option<OsString>) -> Result<bool, ConfigError> {
        match value {
            None => Ok(false),
            Some(v) if v == "1" => Ok(true),
            _ => Err(ConfigError::Value),
        }
    }
    if !flag(enable)? {
        return Ok(false);
    }
    if !flag(remote)? && !bind.ip().is_loopback() {
        return Err(ConfigError::Bind);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_by_default_and_loopback_unless_explicit() {
        let local: SocketAddr = "127.0.0.1:8080".parse().unwrap();
        let open: SocketAddr = "0.0.0.0:8080".parse().unwrap();
        let one = || Some(OsString::from("1"));
        assert_eq!(enabled(None, None, open), Ok(false));
        assert_eq!(enabled(one(), None, local), Ok(true));
        assert_eq!(enabled(one(), None, open), Err(ConfigError::Bind));
        assert_eq!(enabled(one(), one(), open), Ok(true));
        assert_eq!(
            enabled(Some("true".into()), None, local),
            Err(ConfigError::Value)
        );
    }
}
