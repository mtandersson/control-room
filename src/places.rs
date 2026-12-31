//! The zones on the map: their names and where their labels stand.
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// A bidding zone, and where its label stands on the map.
#[derive(Clone, Copy, Deserialize, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = ZoneAnchor))]
pub(crate) struct Zone {
    /// The zone's name in the API, such as `SE3`, `SE_1` or `DE_LU`.
    pub id: &'static str,
    /// The zone's name for people, in English.
    pub label: &'static str,
    /// Degrees east of Greenwich, WGS 84. Where the label stands on the map,
    /// not a measured point.
    pub longitude: f64,
    /// Degrees north of the equator, WGS 84.
    pub latitude: f64,
}

/// Electricity Spot CC BY 4.0 (Natural Earth), approximate label points.
/// The shared catalog also contains the compact display label; that field is
/// for the UI, not part of this public API. The IDs and wire shape stay stable.
pub(crate) static ZONES: LazyLock<Vec<Zone>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../frontend/src/dashboard/zone-catalog.json"))
        .expect("static zone display catalog")
});
