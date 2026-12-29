//! Elia's Belgian border flow datasets (issue #43), disconnected adapter.
//!
//! Only BE–FR and BE–NL; the validated archive and near-real-time measurements
//! are separate series. No live HTTP client, import command, job or grant is
//! registered. A future client must enforce HTTPS/no redirects, byte bounds
//! while streaming, deadlines and provider rate limits.
use crate::{
    domain::{BorderId, Id, Interval, Metric, Quality, Quantity, SeriesKey, ZoneId},
    rights::{Operation, Registry, RightsKey, Viewer, series_scope},
};
use chrono::{DateTime, TimeDelta, Utc};
use reqwest::Url;
use serde::Deserialize;
use std::{collections::BTreeMap, fmt, future::Future, num::NonZeroU32, time::Duration};
use thiserror::Error;

const BASE: &str = "https://opendata.elia.be/api/explore/v2.1/catalog/datasets/";
const LICENSE: &str = "Elia Open Data Licence";
const ATTRIBUTION: &str = "Elia Transmission Belgium SA";
const NATIVE_SECONDS: u32 = 900;
const MAX_WINDOW_SECONDS: i64 = 86_400;
pub const MAX_RESPONSE_BYTES: usize = super::flow::MAX_PAGE_BYTES;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Dataset {
    NearRealTime,
    Archive,
}
impl Dataset {
    pub const fn id(self) -> &'static str {
        match self {
            Self::NearRealTime => "ods160",
            Self::Archive => "ods026",
        }
    }
    const fn uid(self) -> &'static str {
        match self {
            Self::NearRealTime => "da_wyz77x",
            Self::Archive => "da_60qx1g",
        }
    }
    const fn cadence(self) -> &'static str {
        match self {
            Self::NearRealTime => "Quarter Hour",
            Self::Archive => "Daily",
        }
    }
    const fn quality(self) -> Quality {
        match self {
            Self::NearRealTime => Quality::Preliminary,
            Self::Archive => Quality::Reported,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Border {
    France,
    Netherlands,
}
impl Border {
    const fn area(self) -> &'static str {
        match self {
            Self::France => "France",
            Self::Netherlands => "Netherlands",
        }
    }
    const fn zone(self) -> &'static str {
        match self {
            Self::France => "FR",
            Self::Netherlands => "NL",
        }
    }
}

/// A verified source contract candidate, not an entitlement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Source {
    pub dataset: Dataset,
    pub border: Border,
}
impl Source {
    pub const ALL: [Self; 4] = [
        Self {
            dataset: Dataset::NearRealTime,
            border: Border::France,
        },
        Self {
            dataset: Dataset::NearRealTime,
            border: Border::Netherlands,
        },
        Self {
            dataset: Dataset::Archive,
            border: Border::France,
        },
        Self {
            dataset: Dataset::Archive,
            border: Border::Netherlands,
        },
    ];
    pub fn key(self) -> SeriesKey {
        SeriesKey {
            provider: Id::new("elia").unwrap(),
            upstream_series: Id::new(self.dataset.id()).unwrap(),
            metric: Metric::ActualPhysicalFlow(
                BorderId::new(
                    ZoneId::new("BE").unwrap(),
                    ZoneId::new(self.border.zone()).unwrap(),
                )
                .unwrap(),
            ),
            resolution_seconds: NonZeroU32::new(NATIVE_SECONDS).unwrap(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Error)]
pub enum EliaError {
    #[error("Elia data access is not authorized")]
    Unavailable,
    #[error("invalid Elia window or delivery time")]
    Time,
    #[error("invalid Elia response schema")]
    Response,
    #[error("Elia dataset identity, licence or measurement semantics changed")]
    Metadata,
    #[error("Elia response exceeded its bounded window or byte cap")]
    Limit,
    #[error("Elia response was incomplete or contained duplicate intervals")]
    Coverage,
    #[error("Elia row does not match the requested border or resolution")]
    Identity,
    #[error("invalid Elia measurement")]
    Quantity,
    #[error("Elia transport temporarily unavailable")]
    Temporary { retry_after: Option<Duration> },
    #[error("Elia transport rejected the request")]
    Rejected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Metadata,
    Records,
}

/// Caller cannot inject a destination or arbitrary ODS query.
pub struct Request {
    url: Url,
    phase: Phase,
}
impl Request {
    pub fn url(&self) -> &Url {
        &self.url
    }
    pub const fn phase(&self) -> Phase {
        self.phase
    }
}

/// The candidate intentionally ships only this boundary and mock tests, not
/// an actual network transport. Implementations must not retain response data
/// or diagnostic strings; stream no more than MAX_RESPONSE_BYTES.
pub trait EliaTransport {
    fn get(&self, request: &Request) -> impl Future<Output = Result<Vec<u8>, EliaError>> + Send;
}

fn shape(source: Source, window: Interval) -> Result<usize, EliaError> {
    if !window.is_aligned(source.key().resolution_seconds) || window.seconds() > MAX_WINDOW_SECONDS
    {
        return Err(EliaError::Time);
    }
    Ok((window.seconds() / i64::from(NATIVE_SECONDS)) as usize)
}

fn plan(source: Source, window: Interval) -> Result<(Request, Request), EliaError> {
    let count = shape(source, window)?;
    let base = format!("{BASE}{}", source.dataset.id());
    let metadata = Request {
        url: Url::parse(&base).expect("fixed dataset path"),
        phase: Phase::Metadata,
    };
    let mut url = Url::parse(&format!("{base}/records")).expect("fixed dataset path");
    let iso = |t: DateTime<Utc>| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let query = format!(
        "controlarea='{}' AND datetime >= '{}' AND datetime < '{}'",
        source.border.area(),
        iso(window.start()),
        iso(window.end())
    );
    url.query_pairs_mut()
        .append_pair("where", &query)
        .append_pair(
            "select",
            "datetime,resolutioncode,controlarea,physicalflowatborder",
        )
        .append_pair("order_by", "datetime asc")
        .append_pair("limit", &(count + 1).to_string())
        .append_pair("timezone", "UTC");
    Ok((
        metadata,
        Request {
            url,
            phase: Phase::Records,
        },
    ))
}

#[derive(Deserialize)]
struct Metadata {
    dataset_id: String,
    dataset_uid: String,
    metas: Meta,
    fields: Vec<Field>,
}
#[derive(Deserialize)]
struct Meta {
    default: License,
    dcat: Dcat,
}
#[derive(Deserialize)]
struct License {
    license: String,
    license_url: String,
    attributions: Vec<String>,
}
#[derive(Deserialize)]
struct Dcat {
    accrualperiodicity: String,
    granularity: String,
}
#[derive(Deserialize)]
struct Field {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    description: String,
    annotations: Annotations,
}
#[derive(Deserialize)]
struct Annotations {
    unit: Option<String>,
}

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, EliaError> {
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err(EliaError::Limit);
    }
    serde_json::from_slice(bytes).map_err(|_| EliaError::Response)
}

/// Confirm the fixed dataset and documented MW/sign/cadence before even
/// requesting observations. Metadata alone creates no registry grant.
pub fn validate_metadata(source: Source, bytes: &[u8]) -> Result<(), EliaError> {
    let metadata: Metadata = decode(bytes)?;
    if metadata.dataset_id != source.dataset.id()
        || metadata.dataset_uid != source.dataset.uid()
        || metadata.metas.default.license != LICENSE
        || metadata.metas.default.license_url != "/pages/licence"
        || metadata.metas.default.attributions != [ATTRIBUTION]
        || metadata.metas.dcat.accrualperiodicity != source.dataset.cadence()
        || metadata.metas.dcat.granularity != "15 minutes"
        || metadata.fields.len() != 4
    {
        return Err(EliaError::Metadata);
    }
    for (name, kind) in [
        ("datetime", "datetime"),
        ("resolutioncode", "text"),
        ("controlarea", "text"),
        ("physicalflowatborder", "double"),
    ] {
        let mut matches = metadata.fields.iter().filter(|f| f.name == name);
        let field = matches.next().ok_or(EliaError::Metadata)?;
        if matches.next().is_some() || field.kind != kind {
            return Err(EliaError::Metadata);
        }
        if name == "datetime" && !field.description.contains("interval starts") {
            return Err(EliaError::Metadata);
        }
        if name == "physicalflowatborder"
            && (field.annotations.unit.as_deref() != Some("MW")
                || !field
                    .description
                    .contains("Physical flows between bidding zones")
                || !field.description.contains("positive, Belgium is exporting")
                || !field
                    .description
                    .contains("negative, energy is being imported"))
        {
            return Err(EliaError::Metadata);
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct Page {
    total_count: usize,
    results: Vec<RawRow>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRow {
    datetime: DateTime<Utc>,
    resolutioncode: String,
    controlarea: String,
    // Required nullable value, not silently defaulted for missing field.
    #[serde(deserialize_with = "Option::deserialize")]
    physicalflowatborder: Option<f64>,
}

/// Validated native interval and signed canonical BE→neighbor quantity.
/// No fabricated publication timestamp; raw diagnostics never expose values.
#[derive(Clone, Eq, PartialEq)]
pub struct FlowRow {
    pub interval: Interval,
    pub quantity: Option<Quantity>,
    pub quality: Quality,
}
impl fmt::Debug for FlowRow {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("FlowRow").finish_non_exhaustive()
    }
}

/// Parse complete, bounded response for a single source. Explicit null denotes
/// a missing measurement; a missing interval is not a successful cursor step.
/// No conversion to a persisted Observation or synthetic relabeling.
pub fn parse_window(
    source: Source,
    window: Interval,
    metadata: &[u8],
    records: &[u8],
) -> Result<Vec<FlowRow>, EliaError> {
    validate_metadata(source, metadata)?;
    parse_records(source, window, records)
}
fn parse_records(
    source: Source,
    window: Interval,
    records: &[u8],
) -> Result<Vec<FlowRow>, EliaError> {
    let expected = shape(source, window)?;
    let page: Page = decode(records)?;
    if page.total_count > expected || page.results.len() > expected {
        return Err(EliaError::Limit);
    }
    if page.total_count != expected || page.results.len() != expected {
        return Err(EliaError::Coverage);
    }
    let Metric::ActualPhysicalFlow(border) = source.key().metric else {
        unreachable!()
    };
    let from = ZoneId::new("BE").unwrap();
    let mut rows = BTreeMap::new();
    for row in page.results {
        if row.controlarea != source.border.area() || row.resolutioncode != "PT15M" {
            return Err(EliaError::Identity);
        }
        let start = row.datetime;
        let end = start
            .checked_add_signed(TimeDelta::seconds(i64::from(NATIVE_SECONDS)))
            .ok_or(EliaError::Time)?;
        if !window.contains(start)
            || end > window.end()
            || start.timestamp_subsec_nanos() != 0
            || start.timestamp().rem_euclid(i64::from(NATIVE_SECONDS)) != 0
        {
            return Err(EliaError::Time);
        }
        let quantity = row
            .physicalflowatborder
            .map(|value| {
                if !value.is_finite() || value.abs() > 10_000_000.0 {
                    return Err(EliaError::Quantity);
                }
                border
                    .orient(&from, (value * 1000.0).round() as i64)
                    .map(Quantity::PowerMilliMw)
                    .map_err(|_| EliaError::Quantity)
            })
            .transpose()?;
        let normalized = FlowRow {
            interval: Interval::new(start, end).map_err(|_| EliaError::Time)?,
            quantity,
            quality: if quantity.is_some() {
                source.dataset.quality()
            } else {
                Quality::Missing
            },
        };
        if rows.insert(start, normalized).is_some() {
            return Err(EliaError::Coverage);
        }
    }
    Ok(rows.into_values().collect())
}

/// Trusted local receipt after a completely validated response. It must not be
/// treated as upstream publication time.
pub struct FetchedWindow {
    pub source: Source,
    pub first_seen: DateTime<Utc>,
    pub rows: Vec<FlowRow>,
}
impl fmt::Debug for FetchedWindow {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("FetchedWindow").finish_non_exhaustive()
    }
}

fn authorize(registry: &Registry<'_>, source: Source) -> Result<(), EliaError> {
    let key = source.key();
    let scope = series_scope(&key);
    let rights_key = RightsKey {
        provider: key.provider.as_str(),
        series: key.upstream_series.as_str(),
        scope: &scope,
    };
    for operation in [Operation::Ingest, Operation::Retain] {
        registry
            .authorize(rights_key, &Viewer::anonymous(), operation, |_| ())
            .map_err(|_| EliaError::Unavailable)?;
    }
    Ok(())
}

/// Future transport entrypoint: real fetches are disabled by all shipped
/// registries. A caller must supply server-reviewed permissions, not
/// construct them from provider data or runtime flags. No local persistence
/// occurs here; a future Store commit must recheck rights and window.
pub async fn fetch_window(
    transport: &impl EliaTransport,
    registry: &Registry<'_>,
    source: Source,
    window: Interval,
) -> Result<FetchedWindow, EliaError> {
    authorize(registry, source)?;
    if window.end() > Utc::now() {
        return Err(EliaError::Time);
    }
    let (meta, data) = plan(source, window)?;
    let metadata = transport.get(&meta).await?;
    validate_metadata(source, &metadata)?;
    authorize(registry, source)?;
    let resp = transport.get(&data).await?;
    // The local clock is trusted; truncate to storage-supported microseconds.
    let first_seen =
        DateTime::from_timestamp_micros(Utc::now().timestamp_micros()).ok_or(EliaError::Time)?;
    let rows = parse_records(source, window, &resp)?;
    authorize(registry, source)?;
    Ok(FetchedWindow {
        source,
        first_seen,
        rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rights::{
        AudiencePolicy, Credit, Permissions, ReviewedGrant, physical_flow_ingest_registry,
        physical_flow_public_registry,
    };
    use serde_json::{Value, json};
    use std::sync::Mutex;

    fn t(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }
    fn window() -> Interval {
        Interval::new(t("2025-01-03T02:00:00Z"), t("2025-01-03T02:30:00Z")).unwrap()
    }
    // Invented point values and times; never copied from a provider response.
    fn metadata(source: Source) -> Value {
        json!({
            "dataset_id":source.dataset.id(),"dataset_uid":source.dataset.uid(),
            "metas":{"default":{"license":LICENSE,"license_url":"/pages/licence","attributions":[ATTRIBUTION]},
                "dcat":{"accrualperiodicity":source.dataset.cadence(),"granularity":"15 minutes"}},
            "fields":[{"name":"datetime","type":"datetime","description":"Time at which interval starts","annotations":{}},
                {"name":"resolutioncode","type":"text","description":"Interval length","annotations":{}},
                {"name":"controlarea","type":"text","description":"Neighbour","annotations":{}},
                {"name":"physicalflowatborder","type":"double","description":"Physical flows between bidding zones; positive, Belgium is exporting; negative, energy is being imported","annotations":{"unit":"MW"}}]
        })
    }
    fn records(source: Source) -> Value {
        json!({"total_count":2,"results":[
        {"datetime":"2025-01-03T03:15:00+01:00","resolutioncode":"PT15M","controlarea":source.border.area(),"physicalflowatborder":-2.125},
        {"datetime":"2025-01-03T02:00:00Z","resolutioncode":"PT15M","controlarea":source.border.area(),"physicalflowatborder":6.25}]})
    }
    fn bytes(v: &Value) -> Vec<u8> {
        serde_json::to_vec(v).unwrap()
    }
    fn parse(source: Source, meta: &Value, data: &Value) -> Result<Vec<FlowRow>, EliaError> {
        parse_window(source, window(), &bytes(meta), &bytes(data))
    }

    #[test]
    fn exact_sources_sign_quality_and_offset_normalization() {
        for source in Source::ALL {
            let rows = parse(source, &metadata(source), &records(source)).unwrap();
            assert_eq!(rows[0].interval.start(), window().start());
            assert_eq!(rows[0].quantity, Some(Quantity::PowerMilliMw(6250)));
            assert_eq!(rows[1].quantity, Some(Quantity::PowerMilliMw(-2125)));
            assert_eq!(rows[1].quality, source.dataset.quality());
            assert!(!format!("{rows:?}").contains("2125"));
        }
        assert_ne!(Source::ALL[0].key(), Source::ALL[2].key());
    }

    #[test]
    fn null_zero_missing_field_and_gap_are_distinct() {
        let source = Source::ALL[0];
        let meta = metadata(source);
        let mut data = records(source);
        data["results"][0]["physicalflowatborder"] = Value::Null;
        data["results"][1]["physicalflowatborder"] = json!(0);
        let rows = parse(source, &meta, &data).unwrap();
        assert_eq!(rows[0].quantity, Some(Quantity::PowerMilliMw(0)));
        assert_eq!(rows[1].quality, Quality::Missing);
        assert!(rows[1].quantity.is_none());
        data["results"][1]
            .as_object_mut()
            .unwrap()
            .remove("physicalflowatborder");
        assert_eq!(parse(source, &meta, &data), Err(EliaError::Response));
        data = records(source);
        data["results"].as_array_mut().unwrap().pop();
        assert_eq!(parse(source, &meta, &data), Err(EliaError::Coverage));
    }

    #[test]
    fn changed_dataset_licence_attribution_unit_or_sign_fails_closed() {
        let source = Source::ALL[0];
        let data = records(source);
        let cases = [
            ("/dataset_id", json!("ods026")),
            ("/dataset_uid", json!("other")),
            ("/metas/default/license", json!("unknown")),
            (
                "/metas/default/license_url",
                json!("https://example.invalid"),
            ),
            ("/metas/default/attributions", json!(["Other"])),
            ("/metas/dcat/granularity", json!("1 hour")),
            ("/metas/dcat/accrualperiodicity", json!("Daily")),
            ("/fields/3/annotations/unit", json!("GW")),
            ("/fields/3/description", json!("different sign")),
        ];
        for (ptr, value) in cases {
            let mut meta = metadata(source);
            *meta.pointer_mut(ptr).unwrap() = value;
            assert_eq!(parse(source, &meta, &data), Err(EliaError::Metadata));
        }
    }

    #[test]
    fn reject_bad_rows_and_truncation() {
        let source = Source::ALL[0];
        let meta = metadata(source);
        for (k, v, error) in [
            ("controlarea", json!("Germany"), EliaError::Identity),
            ("resolutioncode", json!("PT1H"), EliaError::Identity),
            ("datetime", json!("2025-01-03T02:30:00Z"), EliaError::Time),
            ("datetime", json!("2025-01-03T02:07:00Z"), EliaError::Time),
            ("datetime", Value::Null, EliaError::Response),
            ("physicalflowatborder", json!(1e80), EliaError::Quantity),
        ] {
            let mut data = records(source);
            data["results"][0][k] = v;
            assert_eq!(parse(source, &meta, &data), Err(error));
        }
        let mut data = records(source);
        data["results"][0] = data["results"][1].clone();
        assert_eq!(parse(source, &meta, &data), Err(EliaError::Coverage));
        data["total_count"] = json!(3);
        assert_eq!(parse(source, &meta, &data), Err(EliaError::Limit));
        let oversized = vec![b' '; MAX_RESPONSE_BYTES + 1];
        assert_eq!(
            parse_window(source, window(), &bytes(&meta), &oversized),
            Err(EliaError::Limit)
        );
    }

    #[test]
    fn fixed_query_native_window_and_no_arbitrary_destinations() {
        for source in Source::ALL {
            let (meta, data) = plan(source, window()).unwrap();
            for req in [&meta, &data] {
                assert_eq!(req.url().scheme(), "https");
                assert_eq!(req.url().host_str(), Some("opendata.elia.be"));
                assert!(req.url().path().contains(source.dataset.id()));
                assert!(req.url().username().is_empty());
                assert!(req.url().password().is_none());
            }
            assert!(meta.url().query().is_none());
            let query = data.url().query_pairs().collect::<BTreeMap<_, _>>();
            assert_eq!(query["limit"], "3");
            assert_eq!(query["timezone"], "UTC");
            assert_eq!(
                query["where"],
                format!(
                    "controlarea='{}' AND datetime >= '2025-01-03T02:00:00Z' AND datetime < '2025-01-03T02:30:00Z'",
                    source.border.area()
                )
            );
            assert!(
                shape(
                    source,
                    Interval::new(window().start(), window().end() + TimeDelta::days(1)).unwrap()
                )
                .is_err()
            );
        }
    }

    struct Mock {
        source: Source,
        calls: Mutex<Vec<Phase>>,
        invalid_meta: bool,
    }
    impl EliaTransport for Mock {
        async fn get(&self, request: &Request) -> Result<Vec<u8>, EliaError> {
            self.calls.lock().unwrap().push(request.phase());
            Ok(match request.phase() {
                Phase::Metadata if self.invalid_meta => b"{}".to_vec(),
                Phase::Metadata => bytes(&metadata(self.source)),
                Phase::Records => bytes(&records(self.source)),
            })
        }
    }

    #[tokio::test]
    async fn all_shipped_policies_deny_fetch_before_transport() {
        for source in Source::ALL {
            let mock = Mock {
                source,
                calls: Mutex::new(vec![]),
                invalid_meta: false,
            };
            for registry in [
                Registry::default(),
                physical_flow_ingest_registry(),
                physical_flow_public_registry(),
            ] {
                assert!(matches!(
                    fetch_window(&mock, &registry, source, window()).await,
                    Err(EliaError::Unavailable)
                ));
            }
            assert!(mock.calls.lock().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn mock_grant_checks_metadata_before_value_request_and_is_exactly_scoped() {
        // Test-only fabricated grant; unavailable in production. No live I/O.
        let grant = ReviewedGrant {
            key: RightsKey {
                provider: "elia",
                series: "ods160",
                scope: "physical-flow|BE|FR|900s",
            },
            audience: AudiencePolicy::Public,
            permissions: Permissions {
                ingest: true,
                retain: true,
                ..Default::default()
            },
            credit: Credit {
                attribution: "test source",
                terms: "test terms",
                source: "test source",
            },
            evidence: "test only",
            reviewed_at: 0,
            review_expires_at: i64::MAX,
        };
        let grants = [grant];
        let registry = Registry::new(&grants);
        let source = Source::ALL[0];
        let mock = Mock {
            source,
            calls: Mutex::new(vec![]),
            invalid_meta: true,
        };
        assert!(
            fetch_window(&mock, &registry, source, window())
                .await
                .is_err()
        );
        assert_eq!(*mock.calls.lock().unwrap(), [Phase::Metadata]);
        let mock = Mock {
            source,
            calls: Mutex::new(vec![]),
            invalid_meta: false,
        };
        assert!(
            fetch_window(&mock, &registry, Source::ALL[1], window())
                .await
                .is_err()
        );
        assert!(mock.calls.lock().unwrap().is_empty());
        let fetched = fetch_window(&mock, &registry, source, window())
            .await
            .unwrap();
        assert_eq!(fetched.rows.len(), 2);
        assert!(fetched.first_seen >= window().end());
        assert_eq!(
            *mock.calls.lock().unwrap(),
            [Phase::Metadata, Phase::Records]
        );
    }
}
