//! The zones on the map: their names and where their labels stand.
use serde::Serialize;

/// A bidding zone, and where its label stands on the map.
#[derive(Clone, Copy, Serialize)]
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

// The arrow editor reads these lines too (frontend/arrow-editor/vite.config.ts).
macro_rules! zone {
    ($id:literal, $label:literal, $lon:literal, $lat:literal) => {
        Zone {
            id: $id,
            label: $label,
            longitude: $lon,
            latitude: $lat,
        }
    };
}

// Electricity Spot CC BY 4.0 (Natural Earth), approximate label points.
pub(crate) const ZONES: [Zone; 53] = [
    zone!("SE3", "Sweden SE3", 15.6, 59.0),
    zone!("SE4", "Sweden SE4", 14.1, 55.8),
    zone!("DK2", "Denmark DK2", 12.0, 55.5),
    zone!("AL", "Albania", 20.044, 41.129),
    zone!("AT", "Austria", 14.107, 47.574),
    zone!("BA", "Bosnia and Herzegovina", 17.774, 44.179),
    zone!("BE", "Belgium", 4.645, 50.631),
    zone!("BG", "Bulgaria", 25.23, 42.778),
    zone!("CH", "Switzerland", 8.194, 46.797),
    zone!("CY", "Cyprus", 32.939, 34.908),
    zone!("CZ", "Czechia", 15.312, 49.721),
    zone!("DE_LU", "Germany and Luxembourg", 10.333, 51.071),
    zone!("DK_1", "Western Denmark (DK1)", 9.378, 56.231),
    zone!("EE", "Estonia", 25.817, 58.692),
    zone!("ES", "Spain", -3.57, 40.384),
    zone!("FI", "Finland", 26.293, 64.503),
    zone!("FR", "France", 2.455, 46.612),
    zone!("GB", "Great Britain", -2.491, 53.937),
    zone!("GR", "Greece", 22.571, 39.475),
    zone!("HR", "Croatia", 16.412, 45.146),
    zone!("HU", "Hungary", 19.38, 47.159),
    zone!("IE_SEM", "Ireland and Northern Ireland", -7.87, 53.432),
    zone!("IS", "Iceland", -18.498, 64.983),
    zone!("IT_CALA", "Calabria (CALA)", 16.365, 39.057),
    zone!("IT_CNOR", "Central-north Italy (CNOR)", 11.89, 43.332),
    zone!("IT_CSUD", "Central-south Italy (CSUD)", 13.802, 41.68),
    zone!("IT_NORD", "Northern Italy (NORD)", 10.204, 45.38),
    zone!("IT_SARD", "Sardinia (SARD)", 9.036, 40.093),
    zone!("IT_SICI", "Sicily (SICI)", 14.177, 37.602),
    zone!("IT_SUD", "Southern Italy (SUD)", 16.445, 40.82),
    zone!("LT", "Lithuania", 23.903, 55.328),
    zone!("LV", "Latvia", 24.891, 56.856),
    zone!("MD", "Moldova", 28.449, 47.185),
    zone!("ME", "Montenegro", 19.227, 42.797),
    zone!("MK", "North Macedonia", 21.701, 41.601),
    zone!("MT", "Malta", 14.432, 35.906),
    zone!("NL", "The Netherlands", 5.629, 52.277),
    zone!("NO_1", "South-east Norway (NO1)", 10.248, 60.988),
    zone!("NO_2", "South-west Norway (NO2)", 7.683, 59.104),
    zone!("NO_3", "Central Norway (NO3)", 10.6234, 63.436),
    zone!("NO_4", "Northern Norway (NO4)", 21.6282, 69.2739),
    zone!("NO_5", "Western Norway (NO5)", 6.55, 60.979),
    zone!("PL", "Poland", 19.41, 52.13),
    zone!("PT", "Portugal", -7.983, 39.672),
    zone!("RO", "Romania", 24.982, 45.862),
    zone!("RS", "Serbia", 20.795, 44.222),
    zone!("SE_1", "Sweden SE1", 20.074, 66.951),
    zone!("SE_2", "Sweden SE2", 16.366, 63.95),
    zone!("SI", "Slovenia", 14.815, 46.112),
    zone!("SK", "Slovakia", 19.479, 48.702),
    zone!("TR", "Turkey", 35.413, 38.99),
    zone!("UA", "Ukraine", 31.258, 49.162),
    zone!("XK", "Kosovo", 20.888, 42.582),
];
