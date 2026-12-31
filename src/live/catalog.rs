//! The zones and connections of the map, and the names that sources have for them.
use crate::store::Area;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// What the Grid API calls the day-ahead price.
pub(super) const PRICE: &str = "price.day_ahead.day_ahead_auction_price";

#[derive(Deserialize)]
pub(super) struct Catalog {
    pub(super) zones: Vec<CatalogZone>,
    pub(super) borders: Vec<CatalogBorder>,
}
#[derive(Deserialize)]
pub(super) struct CatalogZone {
    /// Map geometry id.
    pub(super) id: String,
    /// Rebase Grid entity id.
    pub(super) entity: String,
    /// ENTSO-E energy identification code.
    pub(super) eic: String,
    pub(super) price: bool,
    /// The Grid API has no such series; read only with an ENTSO-E token.
    #[serde(default)]
    pub(super) entsoe_only: bool,
    /// The Grid API does not know the zone at all.
    #[serde(default)]
    pub(super) off_grid: bool,
}
/// Positive flow and `forward` capacity are `a` → `b`.
#[derive(Deserialize)]
pub(super) struct CatalogBorder {
    pub(super) a: String,
    pub(super) b: String,
    pub(super) entity: String,
    /// ENTSO-E area `b` reports its flows for here, where it is not the zone:
    /// Austria's with Germany are filed under the country.
    #[serde(default)]
    pub(super) flow_eic_b: Option<String>,
    pub(super) capacity: Option<CatalogCapacity>,
}
#[derive(Deserialize)]
pub(super) struct CatalogCapacity {
    /// May differ from the flow entity: JAO publishes Germany as `DE`.
    pub(super) entity: String,
    pub(super) kind: Kind,
    /// Publisher, where it is not the usual one for the kind.
    #[serde(default)]
    pub(super) provider: Option<Litgrid>,
}
/// The Lithuanian grid operator publishes NTC that ENTSO-E does not have.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Litgrid {
    Litgrid,
}
impl CatalogCapacity {
    pub(super) fn provider(&self) -> &'static str {
        match (self.provider, self.kind) {
            (Some(Litgrid::Litgrid), _) => "litgrid",
            (None, Kind::Ntc | Kind::Offered) => "entsoe",
            (None, _) => "jao",
        }
    }
}
/// Which capacity measure a border has. They are not comparable.
///
/// - `nordic`: JAO flow-based maximum bilateral exchange, Nordic region.
/// - `core`: the same for the Core region.
/// - `ntc`: day-ahead net transfer capacity, from ENTSO-E or, on Lithuania's
///   borders with Latvia and Poland, from Litgrid.
/// - `offered`: capacity offered to the day-ahead auction, published on ENTSO-E
///   only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
#[cfg_attr(test, schema(as = CapacityKind))]
pub(super) enum Kind {
    Nordic,
    Core,
    Ntc,
    Offered,
}
impl Kind {
    pub(super) fn name(self) -> &'static str {
        match self {
            Kind::Nordic => "nordic",
            Kind::Core => "core",
            Kind::Ntc => "ntc",
            Kind::Offered => "offered",
        }
    }
}

/// Rebase Grid entity of a map zone, if it has one. Swedish zones are also known by their
/// market names, which differ from the map's ids for SE1 and SE2.
pub(super) fn grid_entity(zone: &str) -> Option<String> {
    CATALOG
        .zones
        .iter()
        .filter(|z| !z.off_grid)
        .find(|z| z.id == zone || z.entity.strip_prefix("SE-") == Some(zone))
        .map(|z| z.entity.clone())
}

pub(super) static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    serde_json::from_str(include_str!("europe_catalog.json")).expect("static catalog")
});

/// The id that the database knows a zone by, from any name a source uses.
pub(super) fn zone_id(name: &str) -> Option<&'static str> {
    // The virtual zones at the ends of the SouthWest Link are not on the map.
    let own = match name {
        "SE3SWL" => return Some("SE3SWL"),
        "SE4SWL" => return Some("SE4SWL"),
        "DE" => "DE_LU",
        name => name,
    };
    let mut zones = CATALOG.zones.iter();
    let named = |z: &&CatalogZone| {
        let market = z.entity.rsplit_once('-').map(|(_, name)| name);
        z.id == own || z.entity == own || market == Some(own)
    };
    zones.find(named).map(|z| z.id.as_str())
}

/// The border as stored, and the sign of a flow that is positive `a` → `b`.
pub(super) fn border(a: &str, b: &str) -> Option<(Area, f64)> {
    let (a, b) = (zone_id(a)?, zone_id(b)?);
    CATALOG.borders.iter().find_map(|border| {
        let area = || Area::Border(border.a.clone(), border.b.clone());
        if border.a == a && border.b == b {
            Some((area(), 1.0))
        } else {
            (border.a == b && border.b == a).then(|| (area(), -1.0))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zone_is_known_by_the_names_that_sources_use() {
        for (name, id) in [
            ("SE1", "SE_1"),
            ("SE-SE1", "SE_1"),
            ("SE_1", "SE_1"),
            ("SE3", "SE3"),
            ("DK1", "DK_1"),
            ("DK2", "DK2"),
            ("NO4", "NO_4"),
            ("DE", "DE_LU"),
            ("SEM", "IE_SEM"),
            ("SE3SWL", "SE3SWL"),
        ] {
            assert_eq!(zone_id(name), Some(id));
        }
        assert_eq!(zone_id("XX"), None);
        assert_eq!((zone_id("IS"), grid_entity("IS")), (Some("IS"), None));
        // Stored the way the map has it, whichever way the source counts.
        let stored = Area::Border("FI".into(), "SE_1".into());
        assert_eq!(border("SE1", "FI"), Some((stored.clone(), -1.0)));
        assert_eq!(border("FI", "SE1"), Some((stored, 1.0)));
        assert_eq!(border("SE1", "DE"), None);
    }
}
