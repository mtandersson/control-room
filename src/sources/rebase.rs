//! Disconnected Rebase Grid API candidate for issue #11.
//!
//! No transport, entitlement, persistence or conversion to Observation. ENTSO-E
//! publication is not proof of eligible upstream ownership or redistribution
//! rights. Values parsed here are unlicensed candidates, never live data.
use crate::domain::{BorderId, Id, Interval, Metric, SeriesKey, ZoneId};
use chrono::{DateTime, TimeDelta, Utc};
use serde::Deserialize;
use std::{collections::BTreeMap, fmt, num::NonZeroU32};
use thiserror::Error;

const NAME: &str = "exchange.physical_flow.physical_flow";
const DEFINITION: &str =
    "realised physical cross-border flow per directed border, net = forward − reverse";
const LICENSE_NAME: &str = "ENTSO-E Transparency Platform Terms of Use";
const LICENSE_URL: &str = "https://eepublicdownloads.entsoe.eu/clean-documents/mc-documents/transparency-platform/ENTSOE_Transparency_Terms_Conditions.pdf";
const MAX_WINDOW_SECONDS: i64 = 7 * 24 * 3600;
const RESOLUTION: u32 = 900;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CandidateBorder {
    BelgiumNetherlands,
    GermanyLuxembourgFrance,
    SpainFrance,
    AustriaItalyNorth,
}

impl CandidateBorder {
    pub const ALL: [Self; 4] = [
        Self::BelgiumNetherlands,
        Self::GermanyLuxembourgFrance,
        Self::SpainFrance,
        Self::AustriaItalyNorth,
    ];

    /// Strict upstream identity and verified source direction, not a URL.
    pub const fn entity(self) -> &'static str {
        match self {
            Self::BelgiumNetherlands => "border:BE~NL",
            Self::GermanyLuxembourgFrance => "border:DE-LU~FR",
            Self::SpainFrance => "border:ES~FR",
            Self::AustriaItalyNorth => "border:AT~IT-NO",
        }
    }

    fn direction(self) -> ([&'static str; 2], [&'static str; 2]) {
        match self {
            Self::BelgiumNetherlands => (["BE", "NL"], ["BE", "NL"]),
            Self::GermanyLuxembourgFrance => (["DE-LU", "FR"], ["DE_LU", "FR"]),
            Self::SpainFrance => (["ES", "FR"], ["ES", "FR"]),
            Self::AustriaItalyNorth => (["AT", "IT-NO"], ["AT", "IT_NORD"]),
        }
    }

    /// The separate aggregator identity must never reuse a direct ENTSO-E grant.
    pub fn key(self) -> SeriesKey {
        let (_, [from, to]) = self.direction();
        SeriesKey {
            provider: Id::new("rebase-entsoe").unwrap(),
            upstream_series: Id::new(NAME).unwrap(),
            metric: Metric::ActualPhysicalFlow(
                BorderId::new(ZoneId::new(from).unwrap(), ZoneId::new(to).unwrap()).unwrap(),
            ),
            resolution_seconds: NonZeroU32::new(RESOLUTION).unwrap(),
        }
    }
}

/// A safe error category: no upstream strings, request URLs, or values.
#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
pub enum CandidateError {
    #[error("invalid candidate response")]
    Response,
    #[error("unexpected candidate identity, direction or metric")]
    Identity,
    #[error("unsupported or unverified candidate metadata")]
    Metadata,
    #[error("invalid candidate window or timestamp")]
    Time,
    #[error("invalid candidate quantity")]
    Quantity,
    #[error("conflicting duplicate candidate timestamp")]
    Duplicate,
    #[error("unsupported candidate annotation")]
    Annotation,
    #[error("candidate response exceeds limits")]
    Limit,
}

/// No legal permission is asserted by successful metadata parsing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RightsStatus {
    UnresolvedPublisherAndReuseRights,
}

/// Distinguish an explicit null from the aggregator's forward-filled estimate.
/// An absent interval remains absent; this parser never invents measurements.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CandidateQuality {
    Unannotated,
    Missing,
    ExcludedForwardFill,
}

#[derive(Clone, Eq, PartialEq)]
pub struct CandidatePoint {
    pub interval: Interval,
    /// Canonical a→b sign, thousandths of MW. Not materialized for excluded values.
    pub power_milli_mw: Option<i64>,
    pub quality: CandidateQuality,
    /// Rebase observed appearance, not an upstream declaration or measurement time.
    pub aggregator_knowledge_time: DateTime<Utc>,
    /// Trusted local fetch completion, independent of the aggregator.
    pub local_first_seen: DateTime<Utc>,
}
impl fmt::Debug for CandidatePoint {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("CandidatePoint").finish_non_exhaustive()
    }
}

#[derive(Clone, Eq, PartialEq)]
pub struct CandidatePage {
    pub border: CandidateBorder,
    pub points: Vec<CandidatePoint>,
}
impl CandidatePage {
    pub const fn rights_status(&self) -> RightsStatus {
        RightsStatus::UnresolvedPublisherAndReuseRights
    }
}
impl fmt::Debug for CandidatePage {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("CandidatePage").finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct Entity {
    id: String,
    kind: String,
    between: [String; 2],
    positive: String,
    interconnectors: Vec<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
struct EntityRef {
    id: String,
    kind: String,
}

#[derive(Deserialize)]
struct Definition {
    path: String,
    measures: String,
    document: String,
}

#[derive(Deserialize)]
struct Metadata {
    entity: EntityRef,
    name: String,
    definition: Definition,
    unit: String,
    data_type: String,
    columns: BTreeMap<String, Vec<String>>,
    providers: Vec<Provider>,
}

#[derive(Deserialize)]
struct Provider {
    provider: String,
    resolution: String,
    resolution_history: Vec<Resolution>,
    resolution_history_truncated: bool,
    publication_time: String,
    licence: Licence,
}

#[derive(Deserialize)]
struct Resolution {
    valid_from: DateTime<Utc>,
    resolution: String,
}

#[derive(Deserialize)]
struct Licence {
    name: String,
    url: String,
    attribution: String,
}

#[derive(Deserialize)]
struct Response {
    entity: String,
    name: String,
    provider: String,
    unit: String,
    resolution: String,
    publication_time: String,
    columns: Vec<String>,
    as_of: String,
    points: Vec<Point>,
}

// Requiring a present nullable field avoids treating unknown/malformed response
// shape as an explicit published null.
fn required_optional<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(d)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Point {
    valid_time: DateTime<Utc>,
    knowledge_time: DateTime<Utc>,
    #[serde(deserialize_with = "required_optional")]
    value: Option<f64>,
    #[serde(deserialize_with = "required_optional")]
    annotation: Option<String>,
}

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, CandidateError> {
    if bytes.len() > super::flow::MAX_PAGE_BYTES {
        return Err(CandidateError::Limit);
    }
    serde_json::from_slice(bytes).map_err(|_| CandidateError::Response)
}

/// Validate the matching entity detail, series metadata and bounded latest
/// values response. A caller must not acquire, retain, display, or export
/// actual provider data until an independently reviewed rights/ownership gate
/// exists. This parser alone confers none of those permissions.
///
/// Require the entire requested window on the current PT15M resolution segment;
/// callers must split older native-resolution windows instead of resampling.
/// End is inclusive upstream but excluded from the returned domain window.
pub fn parse_candidate(
    border: CandidateBorder,
    window: Interval,
    local_first_seen: DateTime<Utc>,
    entity_json: &[u8],
    metadata_json: &[u8],
    values_json: &[u8],
) -> Result<CandidatePage, CandidateError> {
    let key = border.key();
    if !window.is_aligned(key.resolution_seconds)
        || window.seconds() > MAX_WINDOW_SECONDS
        || !local_first_seen
            .timestamp_subsec_nanos()
            .is_multiple_of(1000)
        || window.end() > local_first_seen
    {
        return Err(CandidateError::Time);
    }

    let ([from, to], [canonical_from, _]) = border.direction();
    let entity: Entity = decode(entity_json)?;
    if entity.id != border.entity()
        || entity.kind != "border"
        || entity.between != [from, to]
        || entity.positive != format!("{from} → {to}")
        || !entity.interconnectors.is_empty()
    {
        return Err(CandidateError::Identity);
    }
    let metadata: Metadata = decode(metadata_json)?;
    if metadata.entity.id != entity.id
        || metadata.entity.kind != entity.kind
        || metadata.name != NAME
        || metadata.definition.path != NAME
        || metadata.definition.measures != DEFINITION
        || metadata.definition.document != "A11"
        || metadata.unit != "MW"
        || metadata.data_type != "actual"
        || !metadata
            .columns
            .get("entsoe")
            .is_some_and(|c| c == &["value"])
    {
        return Err(CandidateError::Identity);
    }
    let mut providers = metadata.providers.iter().filter(|p| p.provider == "entsoe");
    let provider = providers.next().ok_or(CandidateError::Metadata)?;
    let history = &provider.resolution_history;
    if providers.next().is_some()
        || provider.resolution != "PT15M"
        || provider.publication_time != "measured"
        || provider.licence.name != LICENSE_NAME
        || provider.licence.url != LICENSE_URL
        || provider.licence.attribution.trim().is_empty()
        || provider.resolution_history_truncated
        || history
            .windows(2)
            .any(|p| p[0].valid_from >= p[1].valid_from)
        || !history
            .last()
            .is_some_and(|p| p.resolution == "PT15M" && p.valid_from <= window.start())
    {
        return Err(CandidateError::Metadata);
    }

    let page: Response = decode(values_json)?;
    if page.entity != entity.id
        || page.name != NAME
        || page.provider != "entsoe"
        || page.unit != "MW"
        || page.resolution != "PT15M"
        || page.publication_time != "measured"
        || page.columns != ["value"]
        || page.as_of != "latest"
    {
        return Err(CandidateError::Identity);
    }
    if page.points.len() > (window.seconds() / i64::from(RESOLUTION) + 1) as usize {
        return Err(CandidateError::Limit);
    }

    let Metric::ActualPhysicalFlow(canonical_border) = key.metric else {
        unreachable!("static candidate identities are physical flow");
    };
    let source_from = ZoneId::new(canonical_from).unwrap();
    let mut points = BTreeMap::new();
    for p in page.points {
        if p.valid_time < window.start()
            || p.valid_time > window.end()
            || p.valid_time.timestamp_subsec_nanos() != 0
            || p.valid_time.timestamp().rem_euclid(i64::from(RESOLUTION)) != 0
        {
            return Err(CandidateError::Time);
        }
        // Never import the extra point at the source's inclusive right endpoint.
        if p.valid_time == window.end() {
            continue;
        }
        if p.knowledge_time < p.valid_time
            || p.knowledge_time > local_first_seen
            || !p
                .knowledge_time
                .timestamp_subsec_nanos()
                .is_multiple_of(1000)
        {
            return Err(CandidateError::Time);
        }
        let scaled = p
            .value
            .map(|v| {
                if !v.is_finite() || v.abs() > 10_000_000.0 {
                    return Err(CandidateError::Quantity);
                }
                canonical_border
                    .orient(&source_from, (v * 1000.0).round() as i64)
                    .map_err(|_| CandidateError::Quantity)
            })
            .transpose()?;
        let (quality, power_milli_mw) = match p.annotation.as_deref() {
            Some("a03_forward_fill") => (CandidateQuality::ExcludedForwardFill, None),
            Some(_) => return Err(CandidateError::Annotation),
            None if scaled.is_some() => (CandidateQuality::Unannotated, scaled),
            None => (CandidateQuality::Missing, None),
        };
        let end = p
            .valid_time
            .checked_add_signed(TimeDelta::seconds(i64::from(RESOLUTION)))
            .ok_or(CandidateError::Time)?;
        let point = CandidatePoint {
            interval: Interval::new(p.valid_time, end).map_err(|_| CandidateError::Time)?,
            power_milli_mw,
            quality,
            aggregator_knowledge_time: p.knowledge_time,
            local_first_seen,
        };
        if let Some(old) = points.insert(p.valid_time, point.clone())
            && old != point
        {
            return Err(CandidateError::Duplicate);
        }
    }
    Ok(CandidatePage {
        border,
        points: points.into_values().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn t(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }
    // Invented times, values and tiny metadata fixtures; no upstream sample values.
    fn fixture(border: CandidateBorder) -> (Value, Value, Value) {
        let ([from, to], _) = border.direction();
        (
            json!({"id":border.entity(),"kind":"border","between":[from,to],
                "positive":format!("{from} → {to}"),"interconnectors":[]}),
            json!({"entity":{"id":border.entity(),"kind":"border"},"name":NAME,
                "definition":{"path":NAME,"measures":DEFINITION,"document":"A11"},
                "unit":"MW","data_type":"actual","columns":{"entsoe":["value"]},
                "providers":[{"provider":"entsoe","resolution":"PT15M",
                    "resolution_history":[{"valid_from":"2000-01-01T00:00:00Z","resolution":"PT1H"},
                                         {"valid_from":"2020-01-01T00:00:00Z","resolution":"PT15M"}],
                    "resolution_history_truncated":false,"publication_time":"measured",
                    "licence":{"name":LICENSE_NAME,"url":LICENSE_URL,"attribution":"source credit"}}]}),
            json!({"entity":border.entity(),"name":NAME,"provider":"entsoe","unit":"MW",
            "resolution":"PT15M","publication_time":"measured","columns":["value"],"as_of":"latest",
            "points":[
                {"valid_time":"2020-02-01T00:00:00Z","knowledge_time":"2020-02-01T01:00:00Z","value":-123.456,"annotation":null},
                {"valid_time":"2020-02-01T00:15:00Z","knowledge_time":"2020-02-01T01:15:00Z","value":123456789e-3,"annotation":"a03_forward_fill"},
                {"valid_time":"2020-02-01T00:30:00Z","knowledge_time":"2020-02-01T01:30:00Z","value":null,"annotation":null},
                {"valid_time":"2020-02-01T01:00:00Z","knowledge_time":"2020-02-01T02:00:00Z","value":1.0,"annotation":null}
            ]}),
        )
    }

    fn parse(
        border: CandidateBorder,
        (e, m, p): (Value, Value, Value),
    ) -> Result<CandidatePage, CandidateError> {
        parse_candidate(
            border,
            Interval::new(t("2020-02-01T00:00:00Z"), t("2020-02-01T01:00:00Z")).unwrap(),
            t("2020-02-01T03:00:00Z"),
            &serde_json::to_vec(&e).unwrap(),
            &serde_json::to_vec(&m).unwrap(),
            &serde_json::to_vec(&p).unwrap(),
        )
    }

    #[test]
    fn exact_borders_direction_exclusions_and_clocks() {
        for border in CandidateBorder::ALL {
            let page = parse(border, fixture(border)).unwrap();
            assert_eq!(
                page.rights_status(),
                RightsStatus::UnresolvedPublisherAndReuseRights
            );
            assert_eq!(page.points.len(), 3);
            // All four selected source-positive directions are canonical order.
            assert_eq!(page.points[0].power_milli_mw, Some(-123456));
            assert_eq!(
                page.points[1].quality,
                CandidateQuality::ExcludedForwardFill
            );
            assert_eq!(page.points[1].power_milli_mw, None);
            assert_eq!(page.points[2].quality, CandidateQuality::Missing);
            assert_eq!(page.points[2].power_milli_mw, None);
            assert_eq!(
                page.points[0].aggregator_knowledge_time,
                t("2020-02-01T01:00:00Z")
            );
            assert_eq!(page.points[0].local_first_seen, t("2020-02-01T03:00:00Z"));
            assert!(!format!("{page:?} {:?}", page.points).contains("123456"));
            assert_eq!(border.key().provider.as_str(), "rebase-entsoe");
        }
    }

    #[test]
    fn missing_or_reversed_direction_and_unknown_entity_fail_closed() {
        let border = CandidateBorder::BelgiumNetherlands;
        let (e, m, p) = fixture(border);
        let mut wrong = e.clone();
        wrong["positive"] = json!("NL → BE");
        assert_eq!(
            parse(border, (wrong, m.clone(), p.clone())),
            Err(CandidateError::Identity)
        );
        let mut wrong = e.clone();
        wrong.as_object_mut().unwrap().remove("positive");
        assert_eq!(
            parse(border, (wrong, m.clone(), p.clone())),
            Err(CandidateError::Response)
        );
        let mut wrong = e;
        wrong["interconnectors"] = json!(["interconnector"]);
        assert_eq!(parse(border, (wrong, m, p)), Err(CandidateError::Identity));
        assert_eq!(
            parse(border, fixture(CandidateBorder::SpainFrance)),
            Err(CandidateError::Identity)
        );
    }

    #[test]
    fn wrong_provider_unit_metric_or_publication_semantics_rejected() {
        let border = CandidateBorder::BelgiumNetherlands;
        for (k, v) in [
            ("provider", "rebase"),
            ("unit", "MWh"),
            ("name", "price.day_ahead.x"),
            ("publication_time", "declared"),
            ("resolution", "PT1H"),
            ("as_of", "2020-02-01T01:00:00Z"),
        ] {
            let (e, m, mut p) = fixture(border);
            p[k] = json!(v);
            assert_eq!(parse(border, (e, m, p)), Err(CandidateError::Identity));
        }
    }

    #[test]
    fn unresolved_or_changed_license_and_native_regime_rejected() {
        let border = CandidateBorder::BelgiumNetherlands;
        for (k, v) in [
            (
                "licence",
                json!({"name":"other","url":"https://example.invalid","attribution":"x"}),
            ),
            ("resolution_history_truncated", json!(true)),
            (
                "resolution_history",
                json!([{"valid_from":"2020-02-01T00:15:00Z","resolution":"PT15M"}]),
            ),
        ] {
            let (e, mut m, p) = fixture(border);
            m["providers"][0][k] = v;
            assert_eq!(parse(border, (e, m, p)), Err(CandidateError::Metadata));
        }
    }

    #[test]
    fn no_public_or_ingest_rights_even_after_valid_metadata() {
        use crate::rights::{
            Operation, Registry, RightsKey, Viewer, physical_flow_ingest_registry,
            physical_flow_public_registry, series_scope,
        };
        for border in CandidateBorder::ALL {
            let page = parse(border, fixture(border)).unwrap();
            let key = page.border.key();
            let scope = series_scope(&key);
            let rights_key = RightsKey {
                provider: key.provider.as_str(),
                series: key.upstream_series.as_str(),
                scope: &scope,
            };
            for registry in [
                Registry::default(),
                physical_flow_ingest_registry(),
                physical_flow_public_registry(),
            ] {
                for operation in [
                    Operation::Ingest,
                    Operation::Retain,
                    Operation::ReadApi,
                    Operation::Display,
                    Operation::Export,
                    Operation::Derive,
                    Operation::DerivativeApi,
                    Operation::DerivativeDisplay,
                ] {
                    assert!(
                        registry
                            .authorize(rights_key, &Viewer::anonymous(), operation, |_| panic!(
                                "unexpected grant"
                            ))
                            .is_err()
                    );
                }
            }
        }
    }

    #[test]
    fn bounded_windows_sort_points_and_ignore_the_inclusive_endpoint() {
        let border = CandidateBorder::SpainFrance;
        let (e, m, mut p) = fixture(border);
        p["points"][0]["value"] = json!(53.25);
        p["points"].as_array_mut().unwrap().reverse();
        let page = parse(border, (e, m, p)).unwrap();
        assert_eq!(page.points[0].power_milli_mw, Some(53250));
        assert_eq!(page.points[0].interval.start(), t("2020-02-01T00:00:00Z"));
        assert_eq!(
            page.points.last().unwrap().interval.end(),
            t("2020-02-01T00:45:00Z")
        );
        let (_, m, p) = fixture(border);
        let big = vec![b' '; super::super::flow::MAX_PAGE_BYTES + 1];
        assert_eq!(
            parse_candidate(
                border,
                Interval::new(t("2020-02-01T00:00:00Z"), t("2020-02-01T01:00:00Z")).unwrap(),
                t("2020-02-01T03:00:00Z"),
                &big,
                &serde_json::to_vec(&m).unwrap(),
                &serde_json::to_vec(&p).unwrap()
            ),
            Err(CandidateError::Limit)
        );
    }
    #[test]
    fn bad_time_quantity_unknown_annotation_duplicate_and_missing_fields_rejected() {
        let border = CandidateBorder::BelgiumNetherlands;
        for (k, v, err) in [
            (
                "knowledge_time",
                json!("2020-02-01T04:00:00Z"),
                CandidateError::Time,
            ),
            (
                "valid_time",
                json!("2020-02-01T00:01:00Z"),
                CandidateError::Time,
            ),
            ("value", json!(10000001), CandidateError::Quantity),
            ("annotation", json!("unknown"), CandidateError::Annotation),
        ] {
            let (e, m, mut p) = fixture(border);
            p["points"][0][k] = v;
            assert_eq!(parse(border, (e, m, p)), Err(err));
        }
        let (e, m, mut p) = fixture(border);
        p["points"][0].as_object_mut().unwrap().remove("value");
        assert_eq!(parse(border, (e, m, p)), Err(CandidateError::Response));
        let (e, m, mut p) = fixture(border);
        p["points"][0].as_object_mut().unwrap().remove("annotation");
        assert_eq!(parse(border, (e, m, p)), Err(CandidateError::Response));
        let (e, m, mut p) = fixture(border);
        let mut dupe = p["points"][0].clone();
        dupe["value"] = json!(7);
        p["points"].as_array_mut().unwrap().push(dupe);
        assert_eq!(parse(border, (e, m, p)), Err(CandidateError::Duplicate));
    }
}
