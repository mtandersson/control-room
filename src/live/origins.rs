//! Where each zone's production and consumption are read. Most have both from
//! ENTSO-E. A zone where that lacks much has a source of its own first, and what
//! that source does not know is named.
#[cfg(test)]
use super::grid::Series;
use crate::store::{Area, Value};
use chrono::{DateTime, Duration, Utc};
use std::collections::BTreeMap;

pub(super) const GENERATION: &str = "production.realised_output.actual_generation_per_type.";
pub(super) const REALISED_LOAD: &str = "consumption.realised_load.";
pub(super) const DANISH_GENERATION: &str = "production.realised_output.production_per_plant_class.";
pub(super) const SETTLED: &str = "production.settlement.settlement_net_production.";
pub(super) const DANISH_CLASSES: [&str; 5] = [
    "offshore_wind",
    "onshore_wind",
    "plants_ge_100mw",
    "plants_lt_100mw",
    "solar",
];
/// What the zone uses: its load, which leaves out what storage takes in, and
/// that part. Name in the Grid API, name served here.
pub(super) const CONSUMPTION: [(&str, &str); 3] = [
    ("total_load", "load"),
    ("pumped_storage_pumping_load", "hydro_pumped_storage"),
    (
        "actual_consumption_per_type.energy_storage",
        "energy_storage",
    ),
];

#[derive(Clone, Debug, PartialEq)]
pub(super) struct TypeSeries {
    pub kind: String,
    /// Average power in MW.
    pub points: Vec<Value>,
}
/// One many-series read: what answered, and the types that could not be read.
#[derive(Default)]
pub(super) struct Read {
    pub series: Vec<TypeSeries>,
    pub failed: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    Generation,
    Consumption,
    Settled,
}

/// Who a figure leaves out, and in which types.
#[derive(Clone, Copy, Debug)]
pub(super) struct Lack {
    pub types: &'static [&'static str],
    pub who: &'static str,
}

/// One read of a zone, with how it went stored under `job`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Origin {
    pub kind: Kind,
    job: &'static str,
    /// Its name in the Grid API, or `elexon`, which is read directly.
    pub provider: &'static str,
    /// Its name in the database and the rights.
    pub source: &'static str,
    pub rights: &'static str,
    prefix: &'static str,
    pub unit: &'static str,
    /// Grid entities that are added up, where it is not the zone's own.
    parts: &'static [&'static str],
    /// The area in the database that the figures are for, where it is not the zone.
    area: Option<&'static str>,
    /// Only for the time after the last value of the source before it.
    pub follows: bool,
    pub lack: Option<Lack>,
}

const ENTSOE: Origin = Origin {
    kind: Kind::Generation,
    job: "generation",
    provider: "entsoe",
    source: "rebase-entsoe",
    rights: "generation",
    prefix: GENERATION,
    unit: "MW",
    parts: &[],
    area: None,
    follows: false,
    lack: None,
};
const ENTSOE_LOAD: Origin = Origin {
    kind: Kind::Consumption,
    job: "consumption",
    rights: "total-load",
    prefix: REALISED_LOAD,
    ..ENTSOE
};
const ESETT: Origin = Origin {
    kind: Kind::Settled,
    job: "settled",
    provider: "esett",
    source: "rebase-esett",
    rights: "settled-production",
    prefix: SETTLED,
    ..ENTSOE
};
const ENERGINET: Origin = Origin {
    job: "generation-energinet",
    provider: "energinet",
    source: "rebase-energinet",
    prefix: DANISH_GENERATION,
    ..ENTSOE
};
const ELEXON: Origin = Origin {
    provider: "elexon",
    source: "elexon",
    ..ENTSOE
};
const ELEXON_LOAD: Origin = Origin {
    provider: "elexon",
    source: "elexon",
    ..ENTSOE_LOAD
};
/// Ireland and Northern Ireland are one price zone, reported separately.
const EIRGRID_LOAD: Origin = Origin {
    job: "consumption-eirgrid",
    provider: "smartgriddashboard",
    source: "rebase-eirgrid",
    parts: &["IE", "GB-NIR"],
    ..ENTSOE_LOAD
};
const REPUBLIC_LOAD: Origin = Origin {
    job: "consumption-republic",
    parts: &["IE"],
    area: Some("IE"),
    follows: true,
    lack: Some(Lack {
        types: &["load"],
        who: "Northern Ireland",
    }),
    ..ENTSOE_LOAD
};
/// NED estimates all of the country and is up to a day late. ENTSO-E is current,
/// but lacks most of what small plants produce, and as much consumption.
const NED: Origin = Origin {
    job: "generation-ned",
    provider: "ned",
    source: "rebase-ned",
    unit: "kWh",
    ..ENTSOE
};
const NED_LOAD: Origin = Origin {
    job: "consumption-ned",
    provider: "ned",
    source: "rebase-ned",
    unit: "kWh",
    ..ENTSOE_LOAD
};
const DUTCH: Origin = Origin {
    follows: true,
    lack: Some(Lack {
        types: &["wind_onshore", "solar", "waste"],
        who: "most small plants",
    }),
    ..ENTSOE
};
const DUTCH_LOAD: Origin = Origin {
    follows: true,
    lack: Some(Lack {
        types: &["load"],
        who: "what most small plants supply",
    }),
    ..ENTSOE_LOAD
};
/// Consumption counts the plants without a licence, mostly solar; production
/// does not.
const EPIAS: Origin = Origin {
    job: "generation-epias",
    provider: "epias",
    source: "rebase-epias",
    unit: "MWh",
    lack: Some(Lack {
        types: &["solar"],
        who: "unlicensed plants",
    }),
    ..ENTSOE
};
const EPIAS_LOAD: Origin = Origin {
    job: "consumption-epias",
    provider: "epias",
    source: "rebase-epias",
    unit: "MWh",
    ..ENTSOE_LOAD
};

/// The first of a kind that does not follow another is the zone's own source.
pub(super) fn origins(zone: &str) -> &'static [Origin] {
    match zone {
        "DK_1" | "DK2" => &[ENERGINET, ENTSOE_LOAD, ESETT],
        // eSett does not cover the others.
        "GB" => &[ELEXON, ELEXON_LOAD],
        "IE_SEM" => &[ENTSOE, EIRGRID_LOAD, ENTSOE_LOAD, REPUBLIC_LOAD],
        "NL" => &[NED, NED_LOAD, DUTCH, DUTCH_LOAD],
        "TR" => &[EPIAS, EPIAS_LOAD],
        _ => &[ENTSOE, ENTSOE_LOAD, ESETT],
    }
}

/// Those that the zone's load is taken from, the best first. Others of the kind
/// are only there for what storage takes in.
pub(super) fn loads(zone: &str) -> impl Iterator<Item = &'static Origin> {
    let mut own = false;
    let of_load = origins(zone).iter().filter(|o| o.kind == Kind::Consumption);
    of_load.filter(move |o| o.follows || !std::mem::replace(&mut own, true))
}

/// What to call the sources of a zone's production, and what to know of them.
pub(super) fn described(zone: &str) -> (&'static str, Option<&'static str>) {
    match zone {
        "DK_1" | "DK2" => ("Energinet via Rebase (preliminary)", None),
        "GB" => (
            "Elexon",
            Some(
                "Production and consumption are for the transmission grid. What small plants \
                 on the local grids deliver is in neither.",
            ),
        ),
        "NL" => (
            "NED and ENTSO-E via Rebase",
            Some(
                "NED counts small plants too, but is hours late. Newer figures are from \
                 ENTSO-E, which lacks most of them.",
            ),
        ),
        "TR" => ("EPİAŞ via Rebase", None),
        _ => ("ENTSO-E via Rebase", None),
    }
}

/// Whether ENTSO-E's figure for the type is far too low in the zone.
pub(super) fn entsoe_lacks(zone: &str, kind: &str) -> bool {
    origins(zone)
        .iter()
        .filter(|o| o.kind == Kind::Generation && o.source == ENTSOE.source)
        .any(|o| o.without(kind).is_some())
}

/// EPİAŞ's types by ours. Its `import_export` is trade, not production.
const TURKISH: [(&str, &[&str]); 11] = [
    ("biomass", &["biomass"]),
    ("fossil_brown_coal_lignite", &["lignite"]),
    ("fossil_gas", &["natural_gas", "lng"]),
    (
        "fossil_hard_coal",
        &["asphaltite_coal", "black_coal", "import_coal"],
    ),
    ("fossil_oil", &["fuel_oil", "naphta"]),
    ("geothermal", &["geothermal"]),
    ("hydro_run_of_river_and_poundage", &["river"]),
    ("hydro_water_reservoir", &["dammed_hydro"]),
    ("solar", &["solar"]),
    ("waste_heat", &["waste_heat"]),
    ("wind_onshore", &["wind"]),
];

impl Origin {
    pub(super) fn job(&self, zone: &str) -> String {
        format!("production/{}/{zone}", self.job)
    }
    pub(super) fn area(&self, zone: &str) -> Area {
        Area::Zone(self.area.unwrap_or(zone).to_owned())
    }
    pub(super) fn entities<'a>(&self, own: &'a str) -> Vec<&'a str> {
        match self.parts {
            [] => vec![own],
            parts => parts.to_vec(),
        }
    }
    /// The Danish reader requires these simultaneous classes before it can
    /// return a shaped production interval. Other origins do not promise a
    /// fixed set of fuel types.
    pub(super) fn required_generation_types(&self) -> &'static [&'static str] {
        if self.prefix == DANISH_GENERATION {
            &DANISH_CLASSES
        } else {
            &[]
        }
    }
    /// Only readers that retain storage components support a storage audit.
    /// Elexon reads total demand only; combined multi-entity reads retain
    /// only the aligned total load.
    pub(super) fn supports_storage(&self) -> bool {
        self.kind == Kind::Consumption && self.provider != "elexon" && self.parts.len() <= 1
    }
    /// The type that a series of the Grid API holds, if it is one to read here.
    pub(super) fn kind_of<'a>(&self, name: &'a str, provider: &str) -> Option<&'a str> {
        let kind = name.strip_prefix(self.prefix)?;
        let known = match self.kind {
            _ if provider != self.provider => false,
            Kind::Consumption => CONSUMPTION.iter().any(|(grid, _)| *grid == kind),
            _ if self.prefix == DANISH_GENERATION => DANISH_CLASSES.contains(&kind),
            _ => true,
        };
        known.then_some(kind)
    }
    /// The page's values in MW, or `None` if it is not what was asked for.
    #[cfg(test)]
    pub(super) fn values(&self, series: &Series) -> Option<Vec<Value>> {
        Some(self.in_mw(series.slots(self.unit)?.values()?))
    }
    pub(super) fn in_mw(&self, mut values: Vec<Value>) -> Vec<Value> {
        let mwh = match self.unit {
            "kWh" => 0.001,
            "MWh" => 1.0,
            _ => return values,
        };
        // Energy over the length that it is labelled with.
        for v in &mut values {
            v.value *= mwh * 3600.0 / (v.end - v.start).num_seconds() as f64;
        }
        values
    }
    /// What was read of all pages, as it is to be stored. `parts` holds one read
    /// per entity.
    pub(super) fn shaped(&self, mut parts: Vec<Read>) -> Option<Read> {
        if !self.parts.is_empty() && parts.len() != self.parts.len() {
            return None;
        }
        if parts.len() > 1 {
            // The Irish single market needs each part's actual total load.
            // A surviving storage-only series is never a substitute.
            let load = CONSUMPTION[0].0;
            let points = parts.iter().map(|p| {
                if p.failed.iter().any(|kind| kind == load) {
                    return None;
                }
                let s = p.series.iter().find(|s| s.kind == load)?;
                (!s.points.is_empty()).then_some(&s.points)
            });
            let points: Option<Vec<_>> = points.collect();
            return Some(Read {
                series: vec![TypeSeries {
                    kind: CONSUMPTION[0].0.into(),
                    points: added(&points?),
                }],
                failed: Vec::new(),
            });
        }
        let mut read = parts.pop()?;
        if self.prefix == DANISH_GENERATION {
            return complete_danish_intervals(read);
        }
        if self.provider == EPIAS.provider && self.kind == Kind::Generation {
            let ours = TURKISH.iter().filter_map(|(kind, theirs)| {
                let own = |name: &str| theirs.contains(&name);
                // One that could not be read is not one that is not reported.
                if read.failed.iter().any(|name| own(name)) {
                    return None;
                }
                let points = read.series.iter().filter(|s| own(&s.kind));
                let points: Vec<_> = points.map(|s| &s.points).collect();
                (!points.is_empty()).then(|| TypeSeries {
                    kind: (*kind).into(),
                    points: added(&points),
                })
            });
            read.series = ours.collect();
            return Some(read);
        }
        Some(read)
    }
    /// Who the type lacks here.
    pub(super) fn without(&self, kind: &str) -> Option<&'static str> {
        let lack = self.lack.filter(|lack| lack.types.contains(&kind))?;
        Some(lack.who)
    }
}

/// The sum for the intervals that all have.
fn added(all: &[&Vec<Value>]) -> Vec<Value> {
    let mut sums: BTreeMap<(DateTime<Utc>, DateTime<Utc>), (usize, f64)> = BTreeMap::new();
    for p in all.iter().copied().flatten() {
        let sum = sums.entry((p.start, p.end)).or_default();
        sum.0 += 1;
        sum.1 += p.value;
    }
    sums.into_iter()
        .filter(|(_, (count, _))| *count == all.len())
        .map(|((start, end), (_, value))| Value::new(start, end, value))
        .collect()
}

// These are five simultaneous meter readings, not intermittent fuel types.
// Never let missing classes or a gap between samples count as generation.
fn complete_danish_intervals(mut read: Read) -> Option<Read> {
    let mut counts = BTreeMap::new();
    for class in DANISH_CLASSES {
        let series = read.series.iter().find(|s| s.kind == class)?;
        for p in &series.points {
            if p.end - p.start == Duration::minutes(5) {
                *counts.entry(p.start).or_insert(0usize) += 1;
            }
        }
    }
    for series in &mut read.series {
        series
            .points
            .retain(|p| counts.get(&p.start) == Some(&DANISH_CLASSES.len()));
        if series.points.is_empty() {
            return None;
        }
    }
    Some(read)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hours(range: std::ops::Range<i64>, value: f64) -> Vec<Value> {
        let at = |h| DateTime::UNIX_EPOCH + Duration::hours(h);
        range.map(|h| Value::new(at(h), at(h + 1), value)).collect()
    }
    fn read(series: Vec<TypeSeries>, failed: &[&str]) -> Read {
        let failed = failed.iter().map(|&name| name.into()).collect();
        Read { series, failed }
    }
    fn series(kind: &str, points: Vec<Value>) -> TypeSeries {
        TypeSeries {
            kind: kind.into(),
            points,
        }
    }

    #[test]
    fn every_zone_has_one_own_source_per_kind_and_no_job_twice() {
        for zone in ["DK_1", "GB", "IE_SEM", "NL", "TR", "SE_3"] {
            let all = origins(zone);
            let own = all.iter().find(|o| o.kind == Kind::Generation);
            assert!(own.is_some_and(|o| !o.follows), "{zone}");
            let jobs: std::collections::BTreeSet<_> = all.iter().map(|o| o.job(zone)).collect();
            assert_eq!(jobs.len(), all.len(), "{zone}");
        }
        assert!(entsoe_lacks("NL", "wind_onshore"));
        assert!(!entsoe_lacks("NL", "nuclear") && !entsoe_lacks("SE_3", "wind_onshore"));
    }

    #[test]
    fn a_zone_without_a_source_of_its_own_has_its_load_from_entsoe() {
        let sources = |zone| loads(zone).map(|o| o.source).collect::<Vec<_>>();
        // Also what the Swedish figures are collected from.
        assert_eq!(sources("SE3"), ["rebase-entsoe"]);
        assert_eq!(sources("NL"), ["rebase-ned", "rebase-entsoe"]);
        assert_eq!(sources("IE_SEM"), ["rebase-eirgrid", "rebase-entsoe"]);
        // The other one is only there for storage.
        assert!(loads("IE_SEM").nth(1).unwrap().follows);
    }

    #[test]
    fn energy_becomes_mean_power() {
        let page = |unit: &str, resolution: &str| -> Series {
            serde_json::from_value(json!({
                "entity": "NL", "name": "x", "provider": "ned", "unit": unit, "resolution": resolution,
                "points": [{"valid_time": "2030-01-01T00:00:00Z", "value": 500.0}],
            }))
            .unwrap()
        };
        let value = |origin: Origin, unit, resolution| {
            origin.values(&page(unit, resolution)).map(|v| v[0].value)
        };
        assert_eq!(value(NED, "kWh", "PT15M"), Some(2.0));
        assert_eq!(value(EPIAS, "MWh", "PT1H"), Some(500.0));
        assert_eq!(value(ENTSOE, "MW", "PT15M"), Some(500.0));
        assert_eq!(value(NED, "MW", "PT15M"), None);
    }

    #[test]
    fn both_parts_of_the_irish_zone_are_needed() {
        let part = |range, value| read(vec![series("total_load", hours(range, value))], &[]);
        let sum = EIRGRID_LOAD.shaped(vec![part(0..3, 40.0), part(1..5, 8.0)]);
        assert_eq!(sum.unwrap().series[0].points, hours(1..3, 48.0));
        let silent = EIRGRID_LOAD.shaped(vec![part(0..3, 40.0), Read::default()]);
        assert!(silent.is_none());
        let storage = || series("pumped_storage_pumping_load", hours(0..3, 5.0));
        assert!(
            EIRGRID_LOAD
                .shaped(vec![
                    part(0..3, 40.0),
                    read(vec![storage()], &["total_load"])
                ])
                .is_none()
        );
        assert!(EIRGRID_LOAD.shaped(vec![part(0..3, 40.0)]).is_none());
        // Other series can precede the load in the API response.
        let sum = EIRGRID_LOAD
            .shaped(vec![
                read(vec![storage(), series("total_load", hours(0..3, 40.))], &[]),
                part(1..5, 8.),
            ])
            .unwrap();
        assert_eq!(sum.series[0].points, hours(1..3, 48.));
    }

    #[test]
    fn turkish_types_are_added_up_without_trade() {
        let all = vec![
            series("asphaltite_coal", hours(0..2, 1.0)),
            series("black_coal", hours(0..2, 2.0)),
            series("import_coal", hours(0..1, 4.0)),
            series("import_export", hours(0..2, -9.0)),
            // No liquefied gas is reported.
            series("natural_gas", hours(0..2, 5.0)),
            series("fuel_oil", hours(0..2, 6.0)),
        ];
        let shaped = EPIAS.shaped(vec![read(all, &["naphta"])]).unwrap();
        let expected = [
            series("fossil_gas", hours(0..2, 5.0)),
            series("fossil_hard_coal", hours(0..1, 7.0)),
        ];
        assert_eq!(shaped.series, expected);
    }
}
