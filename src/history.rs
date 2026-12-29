//! Explicitly opted-in HTTP read adapter for persisted provider observations.
//! The existing demo router does not mount these routes and stays synthetic.
//! A caller must supply a trusted catalog and the rights-checked store.
use crate::{
    domain::{Id, Metric, Quality, Quantity, SeriesKey},
    rights::{Credit, series_scope},
    sources::{
        neso::Dataset,
        neso_pilot::{NesoPilot, PilotLink},
        pilot::Pilot,
    },
    store::{Store, StoredDocumentedGap, StoredObservation},
};
use axum::{
    Json, Router,
    extract::{Query, Request, State, rejection::QueryRejection},
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{DateTime, Datelike, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::BTreeMap, sync::Arc};
use tokio::sync::Semaphore;

const MAX_CATALOG: usize = 32;
const MAX_PAGE: u32 = 256;
const MAX_DAYS: i64 = 31;

/// Server-owned configuration. Public request data never constructs a SeriesKey.
/// Delays describe expected data availability, not guaranteed provider service.
#[derive(Clone, Debug)]
pub struct PublishedSeries {
    pub id: Id,
    pub key: SeriesKey,
    pub expected_delay_seconds: u32,
    /// Number of native periods to consult for a separately labeled last-known
    /// value; never substitutes for the requested interval.
    pub last_known_periods: u32,
    /// Presentation metadata only for an explicitly reviewed named-link catalog.
    /// Never constructs a SeriesKey or changes current Store rights.
    pub named_link_presentation: Option<NamedLinkPresentation>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProductKind {
    Archive,
    Rolling,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NamedLinkPresentation {
    pub label: &'static str,
    pub product_id: Id,
    pub product_label: &'static str,
    pub product_kind: ProductKind,
}

/// The verified pilot catalog has three physical series and no price series.
/// The registry still independently authorizes these exact keys at read time.
pub fn pilot_flow_catalog() -> Vec<PublishedSeries> {
    Pilot::ALL
        .into_iter()
        .map(|pilot| {
            let (delay, lookback) = match pilot {
                Pilot::SvkSe3Se4 | Pilot::SvkDk2Se4 => (86_400, 192),
                Pilot::EnerginetDk2Se4 => (300, 12),
            };
            PublishedSeries {
                id: Id::new(pilot.id()).expect("static series identifier"),
                key: pilot.key(),
                expected_delay_seconds: delay,
                last_known_periods: lookback,
                named_link_presentation: None,
            }
        })
        .collect()
}
/// Exact one-to-one links and source products reviewed in issue #70. This is
/// a read catalog, not a provider client, ingestion schedule, or net border.
pub fn neso_named_link_catalog() -> Vec<PublishedSeries> {
    NesoPilot::ALL
        .into_iter()
        .map(|pilot| {
            let key = pilot.key();
            let label = match pilot.link {
                PilotLink::Nemo => "Nemo Link",
                PilotLink::BritNed => "BritNed",
                PilotLink::NorthSeaLink => "North Sea Link",
                PilotLink::Viking => "Viking Link",
            };
            // Daily is released on a rolling preliminary basis, not live. Delay
            // is an informational expectation; actual coverage/receipt remain authoritative.
            let (product_label, kind, expected_delay_seconds, lookback) = match pilot.dataset {
                Dataset::Archive2026 => (
                    "NESO Historic Demand (2026 archive)",
                    ProductKind::Archive,
                    21 * 86_400,
                    336,
                ),
                Dataset::Daily => ("NESO Daily Demand Update", ProductKind::Rolling, 86_400, 48),
            };
            PublishedSeries {
                id: Id::new(pilot.catalog_id()).expect("static catalog id"),
                key,
                expected_delay_seconds,
                last_known_periods: lookback,
                named_link_presentation: Some(NamedLinkPresentation {
                    label,
                    product_id: Id::new(pilot.product_id()).expect("static product id"),
                    product_label,
                    product_kind: kind,
                }),
            }
        })
        .collect()
}
#[derive(Debug, thiserror::Error)]
#[error("invalid persisted series catalog")]
pub struct CatalogError;
#[derive(Clone)]
struct ReadState {
    store: Store,
    catalog: Arc<BTreeMap<String, PublishedSeries>>,
    // Bound accepted concurrent historical/snapshot queries. Never retain a
    // backlog in the app on behalf of unauthenticated callers.
    slots: Arc<Semaphore>,
}

/// Explicit mount point. Existing demo routes are deliberately unchanged.
/// Mount using `http::router().merge(history::router(store, catalog)?)`.
pub fn router(store: Store, catalog: Vec<PublishedSeries>) -> Result<Router, CatalogError> {
    if catalog.len() > MAX_CATALOG {
        return Err(CatalogError);
    }
    let mut keys = BTreeMap::new();
    for series in catalog {
        if series.key.provider.as_str().starts_with("synthetic:")
            || series.key.resolution_seconds.get() > 86_400
            || series.expected_delay_seconds
                > if matches!(&series.key.metric, Metric::ActualNamedLinkFlow(_)) {
                    31 * 86_400
                } else {
                    7 * 86_400
                }
            || series.last_known_periods > 575
            || series.named_link_presentation.as_ref().is_some_and(|p| {
                !matches!(&series.key.metric, Metric::ActualNamedLinkFlow(_))
                    || p.label.trim().is_empty()
                    || p.product_label.trim().is_empty()
            })
            || keys
                .values()
                .any(|other: &PublishedSeries| other.key == series.key)
        {
            return Err(CatalogError);
        }
        if keys.insert(series.id.as_str().to_owned(), series).is_some() {
            return Err(CatalogError);
        }
    }
    let state = ReadState {
        store,
        catalog: Arc::new(keys),
        slots: Arc::new(Semaphore::new(4)),
    };
    Ok(Router::new()
        .route("/api/v1/persisted/snapshot", get(snapshot))
        .route("/api/v1/persisted/series", get(series))
        .route("/api/v1/persisted/capabilities", get(capabilities))
        .layer(middleware::from_fn(no_store))
        .with_state(state))
}

async fn no_store(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
fn json_response(status: StatusCode, body: impl Serialize) -> Response {
    (status, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}
fn unavailable() -> Response {
    json_response(
        StatusCode::NOT_FOUND,
        json!({"error":"Series unavailable."}),
    )
}
fn invalid() -> Response {
    json_response(
        StatusCode::BAD_REQUEST,
        json!({"error":"Invalid or out-of-range time window."}),
    )
}
fn busy() -> Response {
    json_response(
        StatusCode::SERVICE_UNAVAILABLE,
        json!({"error":"Temporarily unavailable."}),
    )
}
fn in_range(t: DateTime<Utc>) -> bool {
    (1970..=2100).contains(&t.year())
}
fn effective_as_of(requested: Option<DateTime<Utc>>, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let t = requested.unwrap_or(now);
    (in_range(t) && t <= now).then_some(t)
}
fn floor(t: DateTime<Utc>, resolution: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(t.timestamp().div_euclid(resolution) * resolution, 0)
        .expect("validated delivery time")
}
fn aligned(t: DateTime<Utc>, resolution: i64) -> bool {
    t.timestamp_subsec_nanos() == 0 && t.timestamp().rem_euclid(resolution) == 0
}

#[derive(Serialize)]
struct Attribution {
    name: &'static str,
    licence: &'static str,
    source_url: &'static str,
}
impl From<Credit> for Attribution {
    fn from(c: Credit) -> Self {
        Self {
            name: c.attribution,
            licence: c.terms,
            source_url: c.source,
        }
    }
}
#[derive(Serialize)]
struct NamedLinkGeometry {
    kind: &'static str,
    link_id: String,
    a: String,
    b: String,
    measurement_end: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<&'static str>,
}
#[derive(Serialize)]
struct ProductDescriptor {
    id: String,
    label: &'static str,
    kind: ProductKind,
}
#[derive(Serialize)]
struct Descriptor {
    id: String,
    provider: String,
    upstream_series: String,
    scope: String,
    resolution_seconds: u32,
    expected_delay_seconds: u32,
    unit: &'static str,
    currency: Option<String>,
    attribution: Attribution,
    #[serde(skip_serializing_if = "Option::is_none")]
    geometry: Option<NamedLinkGeometry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    product: Option<ProductDescriptor>,
}
fn descriptor(series: &PublishedSeries, credit: Credit) -> Descriptor {
    let (unit, currency) = match &series.key.metric {
        Metric::DayAheadPrice { currency, .. } => {
            ("currency/MWh", Some(currency.as_str().to_owned()))
        }
        Metric::DeliveredEnergy(_) => ("MWh", None),
        _ => ("MW", None),
    };
    Descriptor {
        id: series.id.as_str().to_owned(),
        provider: series.key.provider.as_str().to_owned(),
        upstream_series: series.key.upstream_series.as_str().to_owned(),
        scope: series_scope(&series.key),
        resolution_seconds: series.key.resolution_seconds.get(),
        expected_delay_seconds: series.expected_delay_seconds,
        unit,
        currency,
        attribution: credit.into(),
        geometry: match &series.key.metric {
            Metric::ActualNamedLinkFlow(link) => Some(NamedLinkGeometry {
                kind: "named_link",
                link_id: link.id().as_str().to_owned(),
                a: link.border().a().as_str().to_owned(),
                b: link.border().b().as_str().to_owned(),
                measurement_end: link.measurement_end().as_str().to_owned(),
                label: series.named_link_presentation.as_ref().map(|p| p.label),
            }),
            _ => None,
        },
        product: series
            .named_link_presentation
            .as_ref()
            .map(|p| ProductDescriptor {
                id: p.product_id.as_str().to_owned(),
                label: p.product_label,
                kind: p.product_kind,
            }),
    }
}
fn quality(q: Quality) -> &'static str {
    match q {
        Quality::Reported => "reported",
        Quality::Preliminary => "preliminary",
        Quality::Estimated => "estimated",
        Quality::Corrected => "corrected",
        Quality::Missing => "missing",
    }
}
#[derive(Serialize)]
struct GapEvidence {
    notice_id: &'static str,
    evidence_url: &'static str,
    reviewed_on: &'static str,
    recorded_at: DateTime<Utc>,
    description: &'static str,
}
impl From<StoredDocumentedGap> for GapEvidence {
    fn from(gap: StoredDocumentedGap) -> Self {
        let notice = gap.disposition.notice();
        Self {
            notice_id: notice.id(),
            evidence_url: notice.evidence_url(),
            reviewed_on: notice.reviewed_on(),
            recorded_at: gap.recorded_at,
            description: notice.description(),
        }
    }
}

#[derive(Serialize)]
struct Point {
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    /// Signed thousandths of descriptor.unit. No binary-float conversion.
    value_milli: Option<i64>,
    status: &'static str,
    quality: Option<&'static str>,
    published_at: Option<DateTime<Utc>>,
    first_seen: Option<DateTime<Utc>>,
    source_revision: Option<u32>,
    adapter_version: Option<String>,
    rights_version: Option<String>,
    delivery_age_seconds: i64,
    documented_gap: Option<GapEvidence>,
}
fn point(
    series: &PublishedSeries,
    start: DateTime<Utc>,
    known: DateTime<Utc>,
    row: Option<&StoredObservation>,
    gap: Option<StoredDocumentedGap>,
) -> Point {
    let end = start + Duration::seconds(i64::from(series.key.resolution_seconds.get()));
    let age = (known - end).num_seconds().max(0);
    if let Some(row) = row {
        let o = &row.observation;
        let p = &o.provenance;
        return Point {
            start,
            end,
            value_milli: o.quantity.map(Quantity::scaled),
            status: if o.quantity.is_some() {
                "available"
            } else {
                "reported_missing"
            },
            quality: Some(quality(o.quality)),
            published_at: p.published_at,
            first_seen: Some(p.first_seen),
            source_revision: p.source_revision,
            adapter_version: Some(p.adapter_version.as_str().to_owned()),
            rights_version: Some(p.rights_version.as_str().to_owned()),
            delivery_age_seconds: age,
            documented_gap: None,
        };
    }
    Point {
        start,
        end,
        value_milli: None,
        status: if gap.is_some() {
            "documented_gap"
        } else if known < end + Duration::seconds(i64::from(series.expected_delay_seconds)) {
            "not_yet_expected"
        } else {
            "unavailable"
        },
        quality: None,
        published_at: None,
        first_seen: None,
        source_revision: None,
        adapter_version: None,
        rights_version: None,
        delivery_age_seconds: age,
        documented_gap: gap.map(GapEvidence::from),
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryQuery {
    series_id: String,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    as_of: Option<DateTime<Utc>>,
    limit: Option<u32>,
}
#[derive(Serialize)]
struct HistoryPage {
    mode: &'static str,
    series: Descriptor,
    as_of: DateTime<Utc>,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    next_from: Option<DateTime<Utc>>,
    points: Vec<Point>,
}
async fn series(
    State(state): State<ReadState>,
    query: Result<Query<HistoryQuery>, QueryRejection>,
) -> Response {
    let Ok(Query(query)) = query else {
        return invalid();
    };
    let Some(series) = state.catalog.get(&query.series_id) else {
        return unavailable();
    };
    if state.store.public_read_credit(&series.key).is_none() {
        return unavailable();
    }
    let resolution = i64::from(series.key.resolution_seconds.get());
    let limit = query.limit.unwrap_or(MAX_PAGE);
    let Some(known) = effective_as_of(query.as_of, Utc::now()) else {
        return invalid();
    };
    if limit == 0
        || limit > MAX_PAGE
        || !in_range(query.from)
        || !in_range(query.to)
        || query.to <= query.from
        || query.to - query.from > Duration::days(MAX_DAYS)
        || !aligned(query.from, resolution)
        || !aligned(query.to, resolution)
    {
        return invalid();
    }
    let Ok(_permit) = state.slots.try_acquire() else {
        return busy();
    };
    let end = (query.from + Duration::seconds(resolution * i64::from(limit))).min(query.to);
    let rows = match state
        .store
        .public_history(&series.key, query.from, end, known)
        .await
    {
        Ok(Some(rows)) => rows,
        Ok(None) => return unavailable(),
        Err(_) => return busy(),
    };
    let gaps = match state
        .store
        .public_documented_gaps(&series.key, query.from, end, known)
        .await
    {
        Ok(Some(gaps)) => gaps,
        Ok(None) => return unavailable(),
        Err(_) => return busy(),
    };
    let mut documented = gaps.into_iter().peekable();
    let mut values = rows.iter().peekable();
    let mut points = Vec::new();
    let mut at = query.from;
    while at < end {
        let row = if values
            .peek()
            .is_some_and(|r| r.observation.interval.start() == at)
        {
            values.next()
        } else {
            None
        };
        let gap = if documented
            .peek()
            .is_some_and(|g| g.disposition.interval().start() == at)
        {
            documented.next()
        } else {
            None
        };
        points.push(point(series, at, known, row, gap));
        at += Duration::seconds(resolution);
    }
    let Some(credit) = state.store.public_read_credit(&series.key) else {
        return unavailable();
    };
    json_response(
        StatusCode::OK,
        HistoryPage {
            mode: "persisted",
            series: descriptor(series, credit),
            as_of: known,
            from: query.from,
            to: end,
            next_from: (end < query.to).then_some(end),
            points,
        },
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SnapshotQuery {
    at: Option<DateTime<Utc>>,
    as_of: Option<DateTime<Utc>>,
}
#[derive(Serialize)]
struct LastKnown {
    reading: Point,
    age_at_requested_seconds: i64,
    stale: bool,
}
#[derive(Serialize)]
struct SnapshotReading {
    series: Descriptor,
    reading: Point,
    last_known: Option<LastKnown>,
}
#[derive(Serialize)]
struct Snapshot {
    mode: &'static str,
    at: DateTime<Utc>,
    as_of: DateTime<Utc>,
    readings: Vec<SnapshotReading>,
}
async fn snapshot(
    State(state): State<ReadState>,
    query: Result<Query<SnapshotQuery>, QueryRejection>,
) -> Response {
    let Ok(Query(query)) = query else {
        return invalid();
    };
    let now = Utc::now();
    let at = query.at.unwrap_or(now);
    let Some(known) = effective_as_of(query.as_of, now) else {
        return invalid();
    };
    if !in_range(at) {
        return invalid();
    }
    let Ok(_permit) = state.slots.try_acquire() else {
        return busy();
    };
    let mut items = Vec::new();
    for s in state.catalog.values() {
        if state.store.public_read_credit(&s.key).is_none() {
            continue;
        }
        let res = i64::from(s.key.resolution_seconds.get());
        let target = floor(at, res);
        let begin = target - Duration::seconds(res * i64::from(s.last_known_periods));
        let end = target + Duration::seconds(res);
        let rows = match state.store.public_history(&s.key, begin, end, known).await {
            Ok(Some(rows)) => rows,
            Ok(None) => continue,
            Err(_) => return busy(),
        };
        let current = rows
            .last()
            .filter(|r| r.observation.interval.start() == target);
        let gap = if current.is_none() {
            match state
                .store
                .public_documented_gaps(&s.key, target, end, known)
                .await
            {
                Ok(Some(gaps)) => gaps.into_iter().next(),
                Ok(None) => continue,
                Err(_) => return busy(),
            }
        } else {
            None
        };
        let reading = point(s, target, known, current, gap);
        let last_known = if reading.value_milli.is_none() {
            rows.iter()
                .rev()
                .find(|r| {
                    r.observation.interval.end() <= target && r.observation.quantity.is_some()
                })
                .map(|r| {
                    let age = (at - r.observation.interval.end()).num_seconds().max(0);
                    LastKnown {
                        reading: point(s, r.observation.interval.start(), known, Some(r), None),
                        age_at_requested_seconds: age,
                        stale: age > i64::from(s.expected_delay_seconds) + res,
                    }
                })
        } else {
            None
        };
        items.push((s, reading, last_known));
    }
    // A grant can expire during another series query; check every returned row
    // immediately before serializing, including allowed gap metadata.
    let readings = items
        .into_iter()
        .filter_map(|(s, reading, last_known)| {
            state
                .store
                .public_read_credit(&s.key)
                .map(|credit| SnapshotReading {
                    series: descriptor(s, credit),
                    reading,
                    last_known,
                })
        })
        .collect();
    json_response(
        StatusCode::OK,
        Snapshot {
            mode: "persisted",
            at,
            as_of: known,
            readings,
        },
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CapabilitiesQuery {}
#[derive(Serialize)]
struct Coverage {
    series: Descriptor,
    earliest_start: Option<DateTime<Utc>>,
    latest_end: Option<DateTime<Utc>>,
}
#[derive(Serialize)]
struct Capabilities {
    mode: &'static str,
    as_of: DateTime<Utc>,
    series: Vec<Coverage>,
}
async fn capabilities(
    State(state): State<ReadState>,
    query: Result<Query<CapabilitiesQuery>, QueryRejection>,
) -> Response {
    if query.is_err() {
        return invalid();
    }
    let known = Utc::now();
    let Ok(_permit) = state.slots.try_acquire() else {
        return busy();
    };
    let mut coverage = Vec::new();
    for series in state.catalog.values() {
        if state.store.public_read_credit(&series.key).is_none() {
            continue;
        }
        match state.store.public_coverage(&series.key, known).await {
            Ok(Some((start, end))) => coverage.push((series, start, end)),
            Ok(None) => continue,
            Err(_) => return busy(),
        }
    }
    let series = coverage
        .into_iter()
        .filter_map(|(series, earliest_start, latest_end)| {
            state
                .store
                .public_read_credit(&series.key)
                .map(|credit| Coverage {
                    series: descriptor(series, credit),
                    earliest_start,
                    latest_end,
                })
        })
        .collect();
    json_response(
        StatusCode::OK,
        Capabilities {
            mode: "persisted",
            as_of: known,
            series,
        },
    )
}
