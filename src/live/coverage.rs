//! Read-only audit of interval coverage. A successful fetch is deliberately
//! not evidence of delivery coverage, and zero observations are still data.
use super::{
    backfill::{self, progress::BackfillProgress},
    catalog::CATALOG,
    net::{Local, uncached},
    origins::{self, Kind},
    parts,
    series::{self, Keys, Spec},
};
use crate::{
    error::ApiError,
    rights::{
        Credit, Operation, PRIVATE_LIVE_EUROPE_SCOPE, PRIVATE_LIVE_SCOPE, RightsKey, Viewer,
        private_live::{PRIVATE_LIVE_POWER_SCOPE, can_cache_live},
        private_live_registry,
    },
    store::{Area, Measure, Store},
};
use axum::{Router, extract::State, response::Response, routing::get};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

const DAY: i64 = 86400;
const DAYS: usize = 7;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
/// Distinct measures; an index price or settled generation is never used as
/// a substitute for day-ahead price or the live generation series.
enum CoverageMeasure {
    DayAheadPrice,
    MarketIndexPrice,
    Load,
    Generation,
    StorageLoad,
    SettledGeneration,
    PhysicalFlow,
    TransferCapacity,
}
impl CoverageMeasure {
    fn from_measure(m: Measure) -> Option<Self> {
        Some(match m {
            Measure::DayAheadPrice => Self::DayAheadPrice,
            Measure::MarketIndexPrice => Self::MarketIndexPrice,
            Measure::Load => Self::Load,
            Measure::Generation => Self::Generation,
            Measure::StorageLoad => Self::StorageLoad,
            Measure::SettledGeneration => Self::SettledGeneration,
            Measure::PhysicalFlow => Self::PhysicalFlow,
            Measure::TransferCapacity => Self::TransferCapacity,
            _ => return None,
        })
    }
    fn name(self) -> &'static str {
        match self {
            Self::DayAheadPrice => "day_ahead_price",
            Self::MarketIndexPrice => "market_index_price",
            Self::Load => "load",
            Self::Generation => "generation",
            Self::StorageLoad => "storage_load",
            Self::SettledGeneration => "settled_generation",
            Self::PhysicalFlow => "physical_flow",
            Self::TransferCapacity => "transfer_capacity",
        }
    }
}

/// The actual interval durations in one day of the selected seven-day window.
#[derive(Clone, Serialize, Default)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct CoverageDay {
    /// Seconds covered by non-legacy stored intervals clipped to this block, including estimated and zero.
    covered_seconds: i64,
    /// Subset of covered seconds where the publisher marked the value estimated.
    estimated_seconds: i64,
    /// Seconds covered by retained legacy Grid intervals of unknown native duration; excluded from covered_seconds.
    legacy_unverified_seconds: Option<i64>,
    /// Earliest covered instant in this day, in Unix seconds, or null.
    #[cfg_attr(test, schema(required = true))]
    first: Option<i64>,
    /// Latest covered exclusive end in this day, in Unix seconds, or null.
    #[cfg_attr(test, schema(required = true))]
    last: Option<i64>,
}

/// A single persisted series. Known intervals may overlap the right edge;
/// only the part inside the selected window counts. Legacy Grid intervals are reported separately
/// from covered seconds; even non-legacy coverage is not independently
/// validated upstream completeness. Durations are not added across publishers,
/// types or directions; the calendar window is the denominator of each row.
#[derive(Clone, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct CoverageSeries {
    /// The stored type, or empty for a scalar measure.
    variant: String,
    /// Unit of this series.
    unit: String,
    /// Exactly seven 24-hour buckets, oldest first; no observation means zero covered seconds.
    #[cfg_attr(test, schema(min_items = 7, max_items = 7))]
    days: Vec<CoverageDay>,
    /// Shortest included delivery interval in this window, in seconds.
    #[cfg_attr(test, schema(required = true))]
    min_interval_seconds: Option<i64>,
    /// Longest included delivery interval in this window, in seconds.
    #[cfg_attr(test, schema(required = true))]
    max_interval_seconds: Option<i64>,
    /// End of the latest non-legacy stored interval completed at the window end, even before the window, in Unix seconds.
    #[cfg_attr(test, schema(required = true))]
    latest_end: Option<i64>,
    /// When the latest completed interval was written, in Unix seconds.
    #[cfg_attr(test, schema(required = true))]
    latest_written: Option<i64>,
    /// Length of the latest completed stored interval in seconds, even if too coarse for this window.
    #[cfg_attr(test, schema(required = true))]
    latest_interval_seconds: Option<i64>,
}

/// One provider and actual reported area. Separate providers and areas are
/// never pooled to make a source appear complete.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct CoverageSource {
    /// Provider ID from the rights register.
    source: String,
    /// Actual single area; an operator or partial area is not the whole bidding zone.
    area: String,
    /// Currently configured reader, not a guarantee of upstream availability.
    configured: bool,
    /// Source terms and attribution.
    credit: Credit,
    /// Scope and collection limitations.
    note: String,
    /// Known stored series, including those with no intervals in this window.
    /// Empty means no known type, not zero output.
    series: Vec<CoverageSeries>,
}

/// An expected measure with its possible, rights-cleared sources.
/// An empty source list means no supported reader for this area and measure.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct CoverageProfile {
    /// What is measured.
    measure: CoverageMeasure,
    /// Possible local readers, even if not configured or not yet observed.
    sources: Vec<CoverageSource>,
}

/// Coverage by zone, without mixing settlement, estimates or market indices.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct CoverageZone {
    /// Canonical catalog bidding-zone ID.
    zone: String,
    /// Price, load, generation, storage and other separately reported measures.
    profiles: Vec<CoverageProfile>,
}

/// Coverage for one catalog connection; physical flow is signed net flow,
/// not two independently measured directions. Capacity is directional.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct CoverageBorder {
    /// Positive physical flow leaves this zone.
    a: String,
    /// Positive physical flow enters this zone.
    b: String,
    /// Signed physical flow (one series per provider).
    flow: CoverageProfile,
    /// Capacity from a to b, grouped by the published measure, not mixed.
    forward_capacity: CoverageProfile,
    /// Capacity from b to a, grouped by the published measure, not mixed.
    reverse_capacity: CoverageProfile,
}

/// Whether background collection is enabled, not whether it has covered its target.
#[derive(Clone, Copy, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
pub(super) struct CoverageCollection {
    /// Offline mode prevents all upstream requests.
    pub offline: bool,
    /// This run has a durable rights-cleared SQLite cache.
    pub durable: bool,
    /// Unattended recent power collection enabled in this run.
    pub recent_power: bool,
    /// Automatic historical backfill enabled in this run.
    pub history: bool,
    /// Configured number of historical days to backfill (when active).
    pub history_days: i64,
    /// Configured number of physical-flow days to backfill (when active).
    pub flow_days: i64,
}

/// Stored coverage over seven consecutive 24-hour blocks ending at the last
/// completed UTC hour. This audit never starts an upstream request.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
struct DataCoverage {
    /// Inclusive start in Unix seconds.
    from: i64,
    /// Exclusive end in Unix seconds at the last completed UTC hour. Stored intervals
    /// extending beyond this boundary contribute only their elapsed intersection.
    to: i64,
    /// When this audit ran, in Unix seconds.
    generated_at: i64,
    /// Collector configuration only; actual results below are measured from SQLite.
    collection: CoverageCollection,
    /// Durable job progress is separate from measured intervals. Older servers may omit it.
    backfill: Option<BackfillProgress>,
    /// All current catalog zones, even if no reader or series is available.
    zones: Vec<CoverageZone>,
    /// All catalog connections, even if no stored flow is available.
    borders: Vec<CoverageBorder>,
}

#[derive(Clone)]
struct Plan {
    measure: CoverageMeasure,
    area: Area,
    source: &'static str,
    unit: &'static str,
    variants: Option<BTreeSet<String>>,
    configured: bool,
    credit: Credit,
    note: String,
}
fn exact(variant: &str) -> Option<BTreeSet<String>> {
    Some(BTreeSet::from([variant.to_owned()]))
}

// Even though the response exposes no measurement values, coverage is a
// derivative of stored observations. Require the registry's derivative API
// permission, not merely permission to read the original series.
fn derivative(scope: &str, provider: &str, series: &str) -> Option<Credit> {
    private_live_registry()
        .authorize(
            RightsKey {
                provider,
                series,
                scope,
            },
            &Viewer::local_owner(),
            Operation::DerivativeApi,
            |credit| credit,
        )
        .ok()
}
fn map_derivative(provider: &str, series: &str) -> Option<Credit> {
    derivative(PRIVATE_LIVE_EUROPE_SCOPE, provider, series)
        .or_else(|| derivative(PRIVATE_LIVE_SCOPE, provider, series))
}
fn map_plans(keys: Keys) -> Vec<Plan> {
    let configured = series::specs(&CATALOG, keys);
    let all = series::specs(
        &CATALOG,
        Keys {
            entsoe: true,
            epias: true,
            fingrid: true,
        },
    );
    let enabled = |spec: &Spec, direct: bool| {
        (!direct || keys.entsoe)
            && configured
                .iter()
                .any(|s| s.id == spec.id && s.source(direct) == spec.source(direct))
    };
    let mut plans = Vec::new();
    for spec in all {
        let Some(measure) = CoverageMeasure::from_measure(spec.measure) else {
            continue;
        };
        for direct in [false, true] {
            if (direct && spec.direct.is_none()) || (!direct && spec.direct_only) {
                continue;
            }
            let source = spec.source(direct);
            // The direct Nordic JAO publication has a distinct registry
            // series name, just as choice::credits uses on the map.
            let rights = match (source, spec.group) {
                ("jao", series::Group::Capacity) => "nordic-max-exchange",
                _ => spec.group.rights(),
            };
            let Some(credit) = map_derivative(source, rights) else {
                continue;
            };
            plans.push(Plan {
                measure,
                area: spec.area.clone(),
                source,
                unit: spec.unit,
                variants: exact(spec.variant),
                configured: enabled(&spec, direct),
                credit,
                note: String::new(),
            });
        }
    }
    plans
}

fn zone_plans(zone: &str, off_grid: bool, keys: Keys, maps: &[Plan]) -> Vec<Plan> {
    let mut plans: Vec<_> = maps
        .iter()
        .filter(|p| p.area == Area::Zone(zone.into()))
        .cloned()
        .collect();
    if off_grid {
        return plans;
    }
    for origin in origins::origins(zone) {
        let Some(credit) = derivative(PRIVATE_LIVE_POWER_SCOPE, origin.source, origin.rights)
        else {
            continue;
        };
        let measures: &[CoverageMeasure] = match origin.kind {
            Kind::Generation => &[CoverageMeasure::Generation],
            Kind::Consumption => &[CoverageMeasure::Load, CoverageMeasure::StorageLoad],
            Kind::Settled => &[CoverageMeasure::SettledGeneration],
        };
        for &measure in measures {
            if measure == CoverageMeasure::StorageLoad && !origin.supports_storage() {
                continue;
            }
            let area = origin.area(zone);
            let note =
                if origin.kind == Kind::Settled && !super::power::unattended(zone, origin.kind) {
                    "On-demand settlement reader; publication for this zone is not confirmed."
                        .to_owned()
                } else if area != Area::Zone(zone.into()) {
                    "Partial area, not the whole bidding zone.".to_owned()
                } else if let Some(lack) = origin.lack {
                    format!("Some types exclude {}.", lack.who)
                } else if zone == "GB" {
                    "Transmission-grid figures exclude small plants on local grids.".to_owned()
                } else {
                    String::new()
                };
            plans.push(Plan {
                measure,
                area,
                source: origin.source,
                unit: "MW",
                variants: (measure == CoverageMeasure::Load)
                    .then(|| BTreeSet::from([String::new()])),
                configured: true,
                credit,
                note,
            });
        }
    }
    if zone == parts::ZONE
        && let Some(credit) = derivative(PRIVATE_LIVE_POWER_SCOPE, "entsoe", "generation")
    {
        for (kind, _, operators) in parts::TYPES {
            for (name, area, _) in operators {
                plans.push(Plan {
                    measure: CoverageMeasure::Generation,
                    area: Area::Zone((*area).into()),
                    source: "entsoe",
                    unit: "MW",
                    variants: exact(kind),
                    configured: keys.entsoe,
                    credit,
                    note: format!("{name} control area only; not a whole-zone reading."),
                });
            }
        }
    }
    plans
}

type Metadata = (i64, String, String, String, String, String, String, String);
fn columns(area: &Area) -> (&str, &str, &str) {
    match area {
        Area::Zone(z) => ("zone", z, ""),
        Area::Border(a, b) => ("border", a, b),
        Area::Country(c) => ("country", c, ""),
        Area::Currency(c) => ("currency", c, ""),
    }
}
impl Plan {
    fn matches(&self, row: &Metadata) -> bool {
        let (kind, area, to) = columns(&self.area);
        self.measure.name() == row.1
            && kind == row.2
            && area == row.3
            && to == row.4
            && self.variants.as_ref().is_none_or(|v| v.contains(&row.5))
            && self.source == row.6
            && self.unit == row.7
    }
}

fn profile(
    measure: CoverageMeasure,
    plans: &[Plan],
    data: &[(Metadata, CoverageSeries)],
) -> CoverageProfile {
    // Merge duplicate plans for one source/area (e.g. Swedish load has two
    // readers sharing one stored key). Keep distinct capacity variants.
    let mut groups: BTreeMap<(&str, &str), CoverageSource> = BTreeMap::new();
    for plan in plans.iter().filter(|p| p.measure == measure) {
        let (_, area, _) = columns(&plan.area);
        let source = groups
            .entry((plan.source, area))
            .or_insert_with(|| CoverageSource {
                source: plan.source.into(),
                area: area.into(),
                configured: false,
                credit: plan.credit,
                note: String::new(),
                series: Vec::new(),
            });
        source.configured |= plan.configured;
        if !plan.note.is_empty() && !source.note.contains(&plan.note) {
            if !source.note.is_empty() {
                source.note.push(' ');
            }
            source.note.push_str(&plan.note);
        }
        for (row, report) in data.iter().filter(|(row, _)| plan.matches(row)) {
            if !source
                .series
                .iter()
                .any(|s| s.variant == row.5 && s.unit == row.7)
            {
                source.series.push(report.clone());
            }
        }
    }
    for source in groups
        .values_mut()
        .filter(|s| s.source.starts_with("rebase-"))
    {
        if !source.note.is_empty() {
            source.note.push(' ');
        }
        source.note.push_str("Legacy imports without native-duration provenance are counted separately from confirmed intervals.");
    }
    CoverageProfile {
        measure,
        sources: groups.into_values().collect(),
    }
}

// Only the indexed range for each known, rights-cleared series is read.
// The one predecessor can overlap a day boundary. Long averages never
// masquerade as slider-resolution coverage, except the separately labelled
// settlement and transfer capacity measures.
const DAILY: &str = "
WITH RECURSIVE days(n,lo,hi) AS (
 SELECT 0,?2,?2+86400 UNION ALL SELECT n+1,hi,hi+86400 FROM days WHERE n<6
),
selected AS (SELECT id,measure FROM series WHERE id IN (SELECT value FROM json_each(?1)))
SELECT s.id,d.n,
 coalesce(sum(CASE WHEN o.grid_interval_unverified=0 THEN min(o.end_s,d.hi)-max(o.start_s,d.lo) ELSE 0 END),0),
 coalesce(sum(CASE WHEN o.grid_interval_unverified=0 AND o.estimated=1 THEN min(o.end_s,d.hi)-max(o.start_s,d.lo) ELSE 0 END),0),
 coalesce(sum(CASE WHEN o.grid_interval_unverified=1 THEN min(o.end_s,d.hi)-max(o.start_s,d.lo) ELSE 0 END),0),
 min(CASE WHEN o.grid_interval_unverified=0 THEN max(o.start_s,d.lo) END),max(CASE WHEN o.grid_interval_unverified=0 THEN min(o.end_s,d.hi) END),
 min(CASE WHEN o.grid_interval_unverified=0 THEN o.end_s-o.start_s END),max(CASE WHEN o.grid_interval_unverified=0 THEN o.end_s-o.start_s END)
FROM selected s CROSS JOIN days d
LEFT JOIN observations o ON o.series_id=s.id
 AND o.start_s>=coalesce((SELECT max(start_s) FROM observations WHERE series_id=s.id AND start_s<d.lo),d.lo)
 AND o.start_s<d.hi AND o.end_s>d.lo
 AND (o.grid_interval_unverified=1 OR s.measure IN ('settled_generation','transfer_capacity') OR o.end_s-o.start_s<=3600)
GROUP BY s.id,d.n ORDER BY s.id,d.n";
const LATEST: &str = "
SELECT s.id,o.end_s,o.written_s,o.end_s-o.start_s
FROM series s LEFT JOIN observations o ON o.series_id=s.id
 AND o.start_s=(SELECT max(start_s) FROM observations WHERE series_id=s.id AND start_s<?2 AND end_s<=?2 AND grid_interval_unverified=0)
WHERE s.id IN (SELECT value FROM json_each(?1))";

async fn audit(
    store: &Store,
    keys: Keys,
    collection: CoverageCollection,
    now: DateTime<Utc>,
) -> Result<DataCoverage, sqlx::Error> {
    let to = now.timestamp().div_euclid(3600) * 3600;
    let from = to - DAYS as i64 * DAY;
    let maps = map_plans(keys);
    let zone_plans: Vec<_> = CATALOG
        .zones
        .iter()
        .map(|z| zone_plans(&z.id, z.off_grid, keys, &maps))
        .collect();
    let mut tx = store.reader_pool().begin().await?;
    let rows: Vec<Metadata> = sqlx::query_as(
        "SELECT id,measure,area_kind,area,to_area,variant,source,unit FROM series ORDER BY id",
    )
    .fetch_all(&mut *tx)
    .await?;
    let rows: Vec<_> = rows
        .into_iter()
        .filter(|r| {
            maps.iter()
                .chain(zone_plans.iter().flatten())
                .any(|p| p.matches(r))
        })
        .collect();
    let ids = serde_json::json!(rows.iter().map(|r| r.0).collect::<Vec<_>>()).to_string();
    type Latest = (i64, Option<i64>, Option<i64>, Option<i64>);
    let latest: Vec<Latest> = sqlx::query_as(LATEST)
        .bind(&ids)
        .bind(to)
        .fetch_all(&mut *tx)
        .await?;
    let mut summaries: BTreeMap<i64, CoverageSeries> = rows
        .iter()
        .map(|r| {
            (
                r.0,
                CoverageSeries {
                    variant: r.5.clone(),
                    unit: r.7.clone(),
                    days: vec![CoverageDay::default(); DAYS],
                    min_interval_seconds: None,
                    max_interval_seconds: None,
                    latest_end: None,
                    latest_written: None,
                    latest_interval_seconds: None,
                },
            )
        })
        .collect();
    for (id, end, written, length) in latest {
        if let Some(s) = summaries.get_mut(&id) {
            s.latest_end = end;
            s.latest_written = written;
            s.latest_interval_seconds = length;
        }
    }
    type Daily = (
        i64,
        i64,
        i64,
        i64,
        i64,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
    );
    let days: Vec<Daily> = sqlx::query_as(DAILY)
        .bind(ids)
        .bind(from)
        .fetch_all(&mut *tx)
        .await?;
    tx.commit().await?;
    for (id, n, covered, estimated, legacy_unverified, first, last, min, max) in days {
        if let Some(s) = summaries.get_mut(&id) {
            s.days[n as usize] = CoverageDay {
                covered_seconds: covered,
                estimated_seconds: estimated,
                legacy_unverified_seconds: Some(legacy_unverified),
                first,
                last,
            };
            s.min_interval_seconds = s.min_interval_seconds.into_iter().chain(min).min();
            s.max_interval_seconds = s.max_interval_seconds.into_iter().chain(max).max();
        }
    }
    let data: Vec<_> = rows
        .into_iter()
        .filter_map(|row| summaries.remove(&row.0).map(|s| (row, s)))
        .collect();
    let zones = CATALOG
        .zones
        .iter()
        .zip(zone_plans)
        .map(|(zone, plans)| CoverageZone {
            zone: zone.id.clone(),
            profiles: [
                CoverageMeasure::DayAheadPrice,
                CoverageMeasure::Load,
                CoverageMeasure::Generation,
                CoverageMeasure::MarketIndexPrice,
                CoverageMeasure::StorageLoad,
                CoverageMeasure::SettledGeneration,
            ]
            .into_iter()
            .map(|m| profile(m, &plans, &data))
            .collect(),
        })
        .collect();
    let borders = CATALOG
        .borders
        .iter()
        .map(|b| {
            let forward: Vec<_> = maps
                .iter()
                .filter(|p| p.area == Area::Border(b.a.clone(), b.b.clone()))
                .cloned()
                .collect();
            let reverse: Vec<_> = maps
                .iter()
                .filter(|p| p.area == Area::Border(b.b.clone(), b.a.clone()))
                .cloned()
                .collect();
            CoverageBorder {
                a: b.a.clone(),
                b: b.b.clone(),
                flow: profile(CoverageMeasure::PhysicalFlow, &forward, &data),
                forward_capacity: profile(CoverageMeasure::TransferCapacity, &forward, &data),
                reverse_capacity: profile(CoverageMeasure::TransferCapacity, &reverse, &data),
            }
        })
        .collect();
    Ok(DataCoverage {
        from,
        to,
        generated_at: now.timestamp(),
        collection,
        backfill: None,
        zones,
        borders,
    })
}

#[derive(Clone)]
struct AuditState {
    store: Store,
    keys: Keys,
    collection: CoverageCollection,
}

/// Audit stored data coverage
///
/// Seven days of indexed SQLite interval coverage, including individual source
/// and type availability and directional capacity. No request contacts a
/// provider or changes the database; no stored value is returned.
#[cfg_attr(test, utoipa::path(
    get,path="/api/v1/live/coverage",operation_id="getDataCoverage",
    responses(
        (status=200,description="Stored interval coverage audit",body=DataCoverage,content_type="application/json",headers(("Cache-Control"=String,description="no-store"))),
        crate::error::responses::Denied,crate::error::responses::Database,
    )
))]
async fn read(_: Local, State(state): State<AuditState>) -> Result<Response, ApiError> {
    if !can_cache_live() {
        return Err(ApiError::NO_RIGHTS);
    }
    let mut coverage = audit(&state.store, state.keys, state.collection, Utc::now()).await?;
    // Progress is a separate persisted snapshot with its own clock, so a
    // newer worker attempt cannot look like a clock rollback merely because
    // the observation coverage query took time.
    coverage.backfill = Some(
        backfill::progress::audit(
            &state.store,
            state.keys,
            backfill::Config::from_limits(
                state.collection.history_days,
                state.collection.flow_days,
            ),
            state.collection.offline,
            state.collection.durable,
            Utc::now,
        )
        .await?,
    );
    Ok(uncached(coverage))
}
pub(super) fn router(store: Store, keys: Keys, collection: CoverageCollection) -> Router {
    Router::new()
        .route("/api/v1/live/coverage", get(read))
        .with_state(AuditState {
            store,
            keys,
            collection,
        })
}
#[cfg(test)]
pub(super) fn openapi() -> utoipa::openapi::OpenApi {
    use backfill::progress::{
        BackfillAvailability, BackfillCounts, BackfillKind, BackfillSourceProgress, BackfillWindow,
    };

    #[derive(utoipa::OpenApi)]
    #[openapi(
        paths(read),
        components(schemas(
            DataCoverage,
            CoverageCollection,
            CoverageZone,
            CoverageBorder,
            CoverageProfile,
            CoverageMeasure,
            CoverageSource,
            CoverageSeries,
            CoverageDay,
            BackfillProgress,
            BackfillAvailability,
            BackfillCounts,
            BackfillKind,
            BackfillSourceProgress,
            BackfillWindow
        ))
    )]
    struct Api;
    <Api as utoipa::OpenApi>::openapi()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Answer, Key, Value};

    fn config() -> CoverageCollection {
        CoverageCollection {
            offline: true,
            durable: false,
            recent_power: false,
            history: false,
            history_days: 400,
            flow_days: 30,
        }
    }
    fn zone<'a>(audit: &'a DataCoverage, id: &str, metric: CoverageMeasure) -> &'a CoverageProfile {
        audit
            .zones
            .iter()
            .find(|z| z.zone == id)
            .unwrap()
            .profiles
            .iter()
            .find(|p| p.measure == metric)
            .unwrap()
    }
    fn source<'a>(profile: &'a CoverageProfile, id: &str) -> &'a CoverageSource {
        profile.sources.iter().find(|s| s.source == id).unwrap()
    }
    #[test]
    fn coverage_grants_are_derivative_api_scoped() {
        assert!(derivative(PRIVATE_LIVE_POWER_SCOPE, "rebase-entsoe", "generation").is_some());
        assert!(derivative(PRIVATE_LIVE_POWER_SCOPE, "entsoe", "generation").is_some());
        assert!(map_derivative("rebase-entsoe", "physical-flow").is_some());
        assert!(derivative(PRIVATE_LIVE_POWER_SCOPE, "unreviewed", "generation").is_none());
        assert!(derivative(PRIVATE_LIVE_POWER_SCOPE, "rebase-entsoe", "physical-flow").is_none());
    }
    #[tokio::test]
    async fn stored_coverage_is_duration_not_count_or_successful_fetch() {
        let store = Store::in_memory().await.unwrap();
        let now = DateTime::from_timestamp(1798732800, 0).unwrap();
        let to = now.timestamp().div_euclid(3600) * 3600;
        let from = to - 7 * DAY;
        let t = |s| DateTime::from_timestamp(s, 0).unwrap();
        let p = |a, b, v| Value::new(t(a), t(b), v);
        let key = |measure, area, variant: &str, source, unit| Key {
            measure,
            area,
            variant: variant.into(),
            source,
            unit,
        };
        let area = Area::Zone("SE4".into());
        let mut estimated = p(from + 1800, from + 2700, 3.0);
        estimated.estimated = true;
        let points = vec![
            p(from - 900, from + 900, 0.0),
            estimated,
            p(from + DAY - 900, from + DAY + 900, 2.0),
            p(from + DAY + 3600, from + DAY + 10800, 7.0), // too coarse for live coverage
            p(to - 900, to + 900, 9.0),                    // only elapsed intersection counts
            p(to + 900, to + 1800, 9.0),                   // future-only excluded
        ];
        let loads = key(Measure::Load, area.clone(), "", "rebase-entsoe", "MW");
        let g = key(
            Measure::Generation,
            area.clone(),
            "solar",
            "rebase-entsoe",
            "MW",
        );
        let g2 = key(
            Measure::Generation,
            area.clone(),
            "wind_onshore",
            "rebase-entsoe",
            "MW",
        );
        let forbidden = key(
            Measure::Generation,
            area.clone(),
            "hidden",
            "unreviewed",
            "MW",
        );
        let price = key(
            Measure::DayAheadPrice,
            area.clone(),
            "",
            "entsoe",
            "EUR/MWh",
        );
        store
            .save(
                Answer::new(
                    "fixture",
                    vec![
                        (loads, points),
                        (g, vec![p(from, from + 3600, 0.0)]),
                        (g2, vec![p(from - DAY, from - DAY + 3600, 5.0)]),
                        (forbidden, vec![p(from, from + 3600, 100.0)]),
                        (price, vec![p(from, from + 3600, -10.0)]),
                    ],
                ),
                now,
            )
            .await;
        // A successful empty collection is not observed coverage.
        store
            .save(Answer::new("production/consumption/SE3", vec![]), now)
            .await;
        sqlx::query("UPDATE observations SET grid_interval_unverified=1 WHERE start_s=? AND end_s=? AND value=7.0")
            .bind(from+DAY+3600).bind(from+DAY+10800).execute(store.reader_pool()).await.unwrap();
        let a = audit(&store, Keys::default(), config(), now).await.unwrap();
        let load = &source(zone(&a, "SE4", CoverageMeasure::Load), "rebase-entsoe").series[0];
        assert_eq!(a.to - a.from, 7 * DAY);
        assert_eq!(load.days[0].covered_seconds, 2700);
        assert_eq!(load.days[0].estimated_seconds, 900);
        assert_eq!(load.days[0].first, Some(from));
        assert_eq!(load.days[0].last, Some(from + DAY));
        assert_eq!(load.days[1].covered_seconds, 900);
        assert_eq!(load.days[1].legacy_unverified_seconds, Some(7200));
        assert_eq!(load.days[6].covered_seconds, 900);
        assert_eq!(load.min_interval_seconds, Some(900));
        assert_eq!(load.max_interval_seconds, Some(1800));
        assert_eq!(load.latest_end, Some(from + DAY + 900));
        assert_eq!(load.latest_interval_seconds, Some(1800));
        let generation = source(
            zone(&a, "SE4", CoverageMeasure::Generation),
            "rebase-entsoe",
        );
        assert_eq!(
            generation.series.len(),
            2,
            "unknown source excluded; old known variant retained"
        );
        assert!(
            generation
                .series
                .iter()
                .any(|s| s.variant == "wind_onshore"
                    && s.days.iter().all(|d| d.covered_seconds == 0))
        );
        let direct = source(zone(&a, "SE4", CoverageMeasure::DayAheadPrice), "entsoe");
        assert!(
            !direct.configured && direct.series[0].days[0].covered_seconds == 3600,
            "stored historical data survives unavailable credential"
        );
        assert!(
            source(zone(&a, "SE3", CoverageMeasure::Load), "rebase-entsoe")
                .series
                .is_empty()
        );
        assert!(zone(&a, "IS", CoverageMeasure::Load).sources.is_empty());
        assert!(
            zone(&a, "GB", CoverageMeasure::StorageLoad)
                .sources
                .is_empty()
        );
        assert!(
            zone(&a, "IE_SEM", CoverageMeasure::StorageLoad)
                .sources
                .iter()
                .all(|s| s.source != "rebase-eirgrid")
        );
        assert_eq!(a.zones.len(), CATALOG.zones.len());
        assert_eq!(a.borders.len(), CATALOG.borders.len());
    }

    #[tokio::test]
    async fn physical_net_flow_and_directional_capacity_are_independent() {
        let store = Store::in_memory().await.unwrap();
        let now = DateTime::from_timestamp(1798732800, 0).unwrap();
        let from = now.timestamp().div_euclid(3600) * 3600 - 7 * DAY;
        let t = |s| DateTime::from_timestamp(s, 0).unwrap();
        let plans = map_plans(Keys {
            entsoe: true,
            epias: false,
            fingrid: false,
        });
        let link = CATALOG
            .borders
            .iter()
            .find(|b| b.capacity.is_some())
            .unwrap();
        let forward = Area::Border(link.a.clone(), link.b.clone());
        let reverse = Area::Border(link.b.clone(), link.a.clone());
        let pick = |measure, area: &Area| {
            plans
                .iter()
                .find(|p| p.measure == measure && &p.area == area && p.configured)
                .unwrap()
        };
        let flow = pick(CoverageMeasure::PhysicalFlow, &forward);
        let cap = pick(CoverageMeasure::TransferCapacity, &reverse);
        let keys = vec![
            (
                Key {
                    measure: Measure::PhysicalFlow,
                    area: forward.clone(),
                    variant: String::new(),
                    source: flow.source,
                    unit: flow.unit,
                },
                vec![Value::new(t(from), t(from + 3600), -2.0)],
            ),
            (
                Key {
                    measure: Measure::TransferCapacity,
                    area: reverse,
                    variant: cap.variants.as_ref().unwrap().first().unwrap().clone(),
                    source: cap.source,
                    unit: cap.unit,
                },
                vec![
                    Value::new(t(from), t(from + DAY), 0.0),
                    Value::new(
                        t(from + 7 * DAY - DAY / 2),
                        t(from + 7 * DAY + DAY / 2),
                        0.0,
                    ),
                ],
            ),
        ];
        store.save(Answer::new("fixture", keys), now).await;
        let audit = audit(
            &store,
            Keys {
                entsoe: true,
                epias: false,
                fingrid: false,
            },
            config(),
            now,
        )
        .await
        .unwrap();
        let b = audit
            .borders
            .iter()
            .find(|b| b.a == link.a && b.b == link.b)
            .unwrap();
        assert_eq!(
            source(&b.flow, flow.source).series[0].days[0].covered_seconds,
            3600
        );
        assert!(
            b.forward_capacity
                .sources
                .iter()
                .all(|s| s.series.is_empty())
        );
        assert_eq!(
            source(&b.reverse_capacity, cap.source).series[0].days[0].covered_seconds,
            DAY
        );
        assert_eq!(
            source(&b.reverse_capacity, cap.source).series[0].days[6].covered_seconds,
            DAY / 2
        );
    }

    #[tokio::test]
    async fn nordic_jao_capacity_retained_but_not_counted() {
        let store = Store::in_memory().await.unwrap();
        let now = DateTime::from_timestamp(1798732800, 0).unwrap();
        let from = now.timestamp().div_euclid(3600) * 3600 - 7 * DAY;
        let t = |s| DateTime::from_timestamp(s, 0).unwrap();
        assert!(map_derivative("jao", "nordic-max-exchange").is_none());
        assert!(map_derivative("jao", "transfer-capacity").is_none());
        let keys = [("SE3", "SE4", 3600), ("SE4", "SE3", 1800)]
            .into_iter()
            .map(|(a, b, seconds)| {
                (
                    Key {
                        measure: Measure::TransferCapacity,
                        area: Area::Border(a.into(), b.into()),
                        variant: "nordic".into(),
                        source: "jao",
                        unit: "MW",
                    },
                    vec![Value::new(t(from), t(from + seconds), 0.0)],
                )
            })
            .collect();
        store.save(Answer::new("fixture", keys), now).await;
        let audit = audit(&store, Keys::default(), config(), now).await.unwrap();
        let border = audit
            .borders
            .iter()
            .find(|b| b.a == "SE3" && b.b == "SE4")
            .unwrap();
        for profile in [&border.forward_capacity, &border.reverse_capacity] {
            assert!(profile.sources.iter().all(|s| s.source != "jao"));
            assert!(profile.sources.iter().any(|s| s.source == "rebase-jao"));
        }
        let raw = store
            .read(
                Measure::TransferCapacity,
                &Area::Border("SE3".into(), "SE4".into()),
                t(from),
                t(from + 3600),
            )
            .await
            .unwrap();
        assert_eq!(raw[0].values[0].value, 0.0);
    }

    #[tokio::test]
    async fn coverage_uses_indexed_bounded_time_range() {
        let store = Store::in_memory().await.unwrap();
        let now = DateTime::from_timestamp(1798732800, 0).unwrap();
        let to = now.timestamp().div_euclid(3600) * 3600;
        // Many older observations per series; only the seven-day window may
        // contribute. This also catches an accidental unbounded interval scan.
        sqlx::raw_sql(
            "INSERT INTO series VALUES(1,'load','zone','SE4','','','rebase-entsoe','MW');
            WITH RECURSIVE n(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM n WHERE i<99999)
            INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s) SELECT 1,i*900,i*900+900,0.0,0,i*900 FROM n;",
        )
        .execute(store.reader_pool())
        .await
        .unwrap();
        let start = std::time::Instant::now();
        let a = audit(&store, Keys::default(), config(), now).await.unwrap();
        eprintln!(
            "100,000 old observations bounded audit: {:?}",
            start.elapsed()
        );
        let series = &source(zone(&a, "SE4", CoverageMeasure::Load), "rebase-entsoe").series[0];
        assert!(series.days.iter().all(|d| d.covered_seconds == 0));
        assert!(series.latest_end.unwrap() < to - 7 * DAY);
        // Query plan must use the observations composite primary key.
        let rows: Vec<(i64, i64, i64, String)> =
            sqlx::query_as(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {DAILY}")))
                .bind("[1]")
                .bind(to - 7 * DAY)
                .fetch_all(store.reader_pool())
                .await
                .unwrap();
        let plan = rows.into_iter().map(|r| r.3).collect::<Vec<_>>().join("\n");
        assert!(plan.contains("SEARCH o USING PRIMARY KEY"), "{plan}");
    }
}

#[cfg(test)]
#[path = "release_coverage_tests.rs"]
mod release_coverage_tests;
