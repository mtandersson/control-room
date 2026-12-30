//! Opt-in private view of real SE1–SE4 values. Nothing is persisted: each source
//! is fetched on demand into memory, at most once per [`TTL`], and fails on its
//! own. The default server never constructs this module's router or client.
//! See `docs/private-live.md`.
mod parse;
mod service;

pub use service::{Fetch, Service, router};

use std::{ffi::OsString, net::SocketAddr};

pub const OPT_IN: &str = "CONTROL_ROOM_ENABLE_PRIVATE_LIVE";
pub const REMOTE_OPT_IN: &str = "CONTROL_ROOM_PRIVATE_LIVE_ALLOW_REMOTE";
/// Optional Rebase Grid API key. Without it the open tier is enough.
pub const GRID_KEY: &str = "CONTROL_ROOM_REBASE_GRID_KEY";
/// Optional Fingrid open data API key. Without it Fingrid is not contacted.
pub const FINGRID_KEY: &str = "FINGRID";

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("private live flags accept only the value 1")]
    Value,
    #[error(
        "private live mode binds loopback only; set CONTROL_ROOM_PRIVATE_LIVE_ALLOW_REMOTE=1 if access is otherwise restricted"
    )]
    Bind,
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
