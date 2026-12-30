//! NESO reported interconnector outturn parser and fixed request contract (#57).
//! Keep individual named links: a measurement on IFA is not the GB–FR border
//! total. Provisional candidate keys remain denied. The separate exact typed
//! pilot uses the private fixed-day transport under Store rights. No public
//! routes or aggregation here.
use crate::{
    domain::{Interval, Quality, Quantity},
    rights::{Operation, Registry, RightsKey, Viewer},
};
use chrono::{DateTime, Datelike, NaiveDate, TimeDelta, TimeZone, Utc};
use chrono_tz::Europe::London;
use reqwest::{Client, StatusCode, Url};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    fmt,
    future::Future,
    sync::Mutex,
    time::{Duration, SystemTime},
};
use thiserror::Error;
use tokio::time::{Instant, sleep_until};

const API: &str = "https://api.neso.energy/api/3/action/";
const LICENSE: &str = "NESO Open Data Licence";
const LICENSE_URL: &str = "https://www.neso.energy/data-portal/ngeso-open-licence";
const AUTHOR: &str = "National Energy System Operator";
const ATTRIBUTION: &str = "Supported by National Energy SO Open Data";
const SIGN: &str = "-ve signifies export power out from GB; +ve signifies import power into GB.";
const NATIVE_SECONDS: i64 = 1800;
pub const MAX_RESPONSE_BYTES: usize = super::flow::MAX_PAGE_BYTES;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Dataset {
    Archive2026,
    Daily,
}
impl Dataset {
    const fn slug(self) -> &'static str {
        match self {
            Self::Archive2026 => "historic-demand-data",
            Self::Daily => "daily-demand-update",
        }
    }
    const fn package(self) -> &'static str {
        match self {
            Self::Archive2026 => "8f2fe0af-871c-488d-8bad-960426f24601",
            Self::Daily => "7a12172a-939c-404c-b581-a6128b74f588",
        }
    }
    pub const fn resource(self) -> &'static str {
        match self {
            Self::Archive2026 => "8a4a771c-3929-4e56-93ad-cdf13219dea5",
            Self::Daily => "177f6fa4-ae49-4182-81ea-0c6b35f26ca6",
        }
    }
    const fn name(self) -> &'static str {
        match self {
            Self::Archive2026 => "Historic Demand Data 2026",
            Self::Daily => "Demand Data Update",
        }
    }
    const fn quality(self) -> Quality {
        match self {
            Self::Archive2026 => Quality::Reported,
            Self::Daily => Quality::Preliminary,
        }
    }
}

/// These are individually named electrical connections, not indistinguishable
/// country/bidding-zone sums. Mapping to a border-total metric requires a
/// separate complete-boundary and aggregation review.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Link {
    Ifa,
    Ifa2,
    BritNed,
    Moyle,
    EastWest,
    Nemo,
    NorthSeaLink,
    ElecLink,
    Viking,
    Greenlink,
}
impl Link {
    pub const ALL: [Self; 10] = [
        Self::Ifa,
        Self::Ifa2,
        Self::BritNed,
        Self::Moyle,
        Self::EastWest,
        Self::Nemo,
        Self::NorthSeaLink,
        Self::ElecLink,
        Self::Viking,
        Self::Greenlink,
    ];
    pub const fn field(self) -> &'static str {
        match self {
            Self::Ifa => "IFA_FLOW",
            Self::Ifa2 => "IFA2_FLOW",
            Self::BritNed => "BRITNED_FLOW",
            Self::Moyle => "MOYLE_FLOW",
            Self::EastWest => "EAST_WEST_FLOW",
            Self::Nemo => "NEMO_FLOW",
            Self::NorthSeaLink => "NSL_FLOW",
            Self::ElecLink => "ELECLINK_FLOW",
            Self::Viking => "VIKING_FLOW",
            Self::Greenlink => "GREENLINK_FLOW",
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Source {
    pub dataset: Dataset,
    pub link: Link,
}
impl Source {
    pub fn series_id(self) -> String {
        format!("{}:{}", self.dataset.resource(), self.link.field())
    }
    pub fn scope(self) -> String {
        format!("gb-named-link:{}:positive-import:1800s", self.link.field())
    }
    fn validate(self) -> Result<(), NesoError> {
        // Daily Greenlink exists but lacks provider unit and sign metadata.
        if self.dataset == Dataset::Daily && self.link == Link::Greenlink {
            return Err(NesoError::Metadata);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Error)]
pub enum NesoError {
    #[error("NESO data access is not authorized")]
    Unavailable,
    #[error("invalid NESO settlement day or period")]
    Time,
    #[error("invalid NESO response schema")]
    Response,
    #[error("NESO source identity, licence or measurement semantics changed")]
    Metadata,
    #[error("NESO response exceeded a bounded window or byte cap")]
    Limit,
    #[error("NESO response was truncated or contains duplicate periods")]
    Coverage,
    #[error("NESO row does not match the requested actual source")]
    Identity,
    #[error("invalid NESO measurement")]
    Quantity,
    #[error("NESO transport temporarily unavailable")]
    Temporary { retry_after: Option<Duration> },
    #[error("NESO transport rejected the request")]
    Rejected,
}
fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, NesoError> {
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err(NesoError::Limit);
    }
    serde_json::from_slice(bytes).map_err(|_| NesoError::Response)
}

/// Start at local London midnight, then advance elapsed time (not wall clock)
/// through 46, 48 or 50 half-hours, including the repeated autumn hour.
pub(super) fn settlement_day(
    source: Source,
    date: NaiveDate,
) -> Result<(Interval, usize), NesoError> {
    source.validate()?;
    if (source.dataset == Dataset::Archive2026 && date.year() != 2026)
        || !(2026..=2100).contains(&date.year())
    {
        return Err(NesoError::Time);
    }
    let next = date.succ_opt().ok_or(NesoError::Time)?;
    let midnight = |d: NaiveDate| {
        London
            .from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap())
            .single()
            .map(|t| t.with_timezone(&Utc))
            .ok_or(NesoError::Time)
    };
    let window = Interval::new(midnight(date)?, midnight(next)?).map_err(|_| NesoError::Time)?;
    let count = usize::try_from(window.seconds() / NATIVE_SECONDS).map_err(|_| NesoError::Time)?;
    if ![46, 48, 50].contains(&count)
        || window.seconds() != i64::try_from(count).unwrap() * NATIVE_SECONDS
    {
        return Err(NesoError::Time);
    }
    Ok((window, count))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Package,
    Schema,
    Records,
}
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
fn request(action: &str, phase: Phase) -> Request {
    Request {
        url: Url::parse(&format!("{API}{action}")).expect("fixed CKAN URL"),
        phase,
    }
}
fn projection(link: Link) -> String {
    format!(
        "_id,SETTLEMENT_DATE,SETTLEMENT_PERIOD,FORECAST_ACTUAL_INDICATOR,{}",
        link.field()
    )
}
/// Fixed resource, typed link and local day; no arbitrary user SQL, URL or
/// query. The `_id` projection is mandatory for CKAN's count implementation.
fn plan(source: Source, date: NaiveDate) -> Result<[Request; 3], NesoError> {
    let (_, count) = settlement_day(source, date)?;
    let mut pkg = request("package_show", Phase::Package);
    pkg.url
        .query_pairs_mut()
        .append_pair("id", source.dataset.slug());
    let mut schema = request("datastore_search", Phase::Schema);
    schema
        .url
        .query_pairs_mut()
        .append_pair("resource_id", source.dataset.resource())
        .append_pair("limit", "0");
    let mut data = request("datastore_search", Phase::Records);
    data.url
        .query_pairs_mut()
        .append_pair("resource_id", source.dataset.resource())
        .append_pair(
            "filters",
            &json!({"SETTLEMENT_DATE":date.to_string(),"FORECAST_ACTUAL_INDICATOR":"A"})
                .to_string(),
        )
        .append_pair("fields", &projection(source.link))
        .append_pair("sort", "SETTLEMENT_PERIOD asc")
        .append_pair("limit", &(count + 1).to_string());
    Ok([pkg, schema, data])
}
/// Transport must enforce no redirects, fixed HTTPS, byte cap while streaming,
/// bounded deadlines/rate budget, and no response bodies/URLs in errors/logs.
/// `ready` may await a rate budget. The acquisition gate is rechecked after
/// that wait and immediately before every actual request.
pub trait NesoTransport {
    fn ready(&self) -> impl Future<Output = Result<(), NesoError>> + Send {
        async { Ok(()) }
    }
    fn get(&self, request: &Request) -> impl Future<Output = Result<Vec<u8>, NesoError>> + Send;
}

const MIN_REQUEST_SPACING: Duration = Duration::from_secs(5);

/// Private, one-day, one-link transport. Exactly three precomputed requests;
/// no caller-supplied URLs, redirect, proxy, credentials, retry or pagination.
/// Each instance is consumed by one exact day/link import (manual or scheduled).
/// The separate scheduled coordinator serializes sequences across links; this
/// client is not a cross-process rate limiter.
pub(super) struct FixedClient {
    http: Client,
    requests: [Request; 3],
    budget: Mutex<RequestBudget>,
}
#[derive(Default)]
struct RequestBudget {
    next: usize,
    last: Option<Instant>,
}
impl RequestBudget {
    fn start(
        &mut self,
        requests: &[Request; 3],
        request: &Request,
        now: Instant,
    ) -> Result<(), NesoError> {
        let expected = requests.get(self.next).ok_or(NesoError::Rejected)?;
        if expected.phase != request.phase || expected.url != request.url {
            return Err(NesoError::Rejected);
        }
        if self
            .last
            .is_some_and(|last| now < last + MIN_REQUEST_SPACING)
        {
            return Err(NesoError::Rejected);
        }
        self.next += 1;
        self.last = Some(now);
        Ok(())
    }
}
impl FixedClient {
    pub(super) fn new(source: Source, date: NaiveDate) -> Result<Self, NesoError> {
        let requests = plan(source, date)?;
        let http = Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|_| NesoError::Rejected)?;
        Ok(Self {
            http,
            requests,
            budget: Mutex::new(RequestBudget::default()),
        })
    }
}
fn retry_after(value: Option<&reqwest::header::HeaderValue>) -> Option<Duration> {
    let raw = value?.to_str().ok()?;
    raw.parse::<u64>()
        .ok()
        .map(Duration::from_secs)
        .or_else(|| {
            httpdate::parse_http_date(raw)
                .ok()
                .map(|t| t.duration_since(SystemTime::now()).unwrap_or_default())
        })
}
impl NesoTransport for FixedClient {
    async fn ready(&self) -> Result<(), NesoError> {
        let deadline = self
            .budget
            .lock()
            .map_err(|_| NesoError::Rejected)?
            .last
            .map(|start| start + MIN_REQUEST_SPACING);
        if let Some(deadline) = deadline {
            sleep_until(deadline).await;
        }
        Ok(())
    }
    async fn get(&self, request: &Request) -> Result<Vec<u8>, NesoError> {
        self.budget.lock().map_err(|_| NesoError::Rejected)?.start(
            &self.requests,
            request,
            Instant::now(),
        )?;
        let temporary = |_| NesoError::Temporary { retry_after: None };
        let mut response = self
            .http
            .get(request.url.clone())
            .send()
            .await
            .map_err(temporary)?;
        let status = response.status();
        if status == StatusCode::TOO_MANY_REQUESTS
            || status == StatusCode::REQUEST_TIMEOUT
            || status.is_server_error()
        {
            return Err(NesoError::Temporary {
                retry_after: retry_after(response.headers().get(reqwest::header::RETRY_AFTER)),
            });
        }
        if status != StatusCode::OK {
            return Err(NesoError::Rejected);
        }
        if response
            .content_length()
            .is_some_and(|n| n > MAX_RESPONSE_BYTES as u64)
        {
            return Err(NesoError::Limit);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(temporary)? {
            if chunk.len() > MAX_RESPONSE_BYTES - body.len() {
                return Err(NesoError::Limit);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }
}

#[derive(Deserialize)]
struct Envelope<T> {
    success: bool,
    result: T,
}
#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    license_id: String,
    license_title: String,
    license_url: String,
    author: String,
    resources: Vec<Resource>,
}
#[derive(Deserialize)]
struct Resource {
    id: String,
    name: String,
    format: String,
    datastore_active: bool,
}
fn validate_package(source: Source, bytes: &[u8]) -> Result<(), NesoError> {
    source.validate()?;
    let env: Envelope<Package> = decode(bytes)?;
    let p = env.result;
    let mut found = p
        .resources
        .iter()
        .filter(|r| r.id == source.dataset.resource());
    let resource = found.next().ok_or(NesoError::Metadata)?;
    if !env.success
        || p.id != source.dataset.package()
        || p.name != source.dataset.slug()
        || p.license_id != "ESO"
        || p.license_title != LICENSE
        || p.license_url != LICENSE_URL
        || p.author != AUTHOR
        || found.next().is_some()
        || resource.name != source.dataset.name()
        || resource.format != "CSV"
        || !resource.datastore_active
    {
        return Err(NesoError::Metadata);
    }
    Ok(())
}
#[derive(Deserialize)]
struct Page {
    resource_id: String,
    fields: Vec<Field>,
    total: usize,
    records: Vec<RawRecord>,
}
// Do not accept duplicate JSON keys by silently retaining the last value.
struct RawRecord(BTreeMap<String, Value>);
impl<'de> Deserialize<'de> for RawRecord {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        struct UniqueRecord;
        impl<'de> serde::de::Visitor<'de> for UniqueRecord {
            type Value = RawRecord;
            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("a record with unique fields")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                mut map: M,
            ) -> Result<Self::Value, M::Error> {
                let mut fields = BTreeMap::new();
                while let Some((key, value)) = map.next_entry::<String, Value>()? {
                    if fields.insert(key, value).is_some() {
                        return Err(serde::de::Error::custom("duplicate row field"));
                    }
                }
                Ok(RawRecord(fields))
            }
        }
        de.deserialize_map(UniqueRecord)
    }
}
#[derive(Deserialize)]
struct Field {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    info: Option<FieldInfo>,
}
#[derive(Deserialize)]
struct FieldInfo {
    description: Option<String>,
    unit: Option<String>,
    comment: Option<String>,
}
fn field<'a>(page: &'a Page, id: &str, kind: &str) -> Result<&'a Field, NesoError> {
    let mut fields = page.fields.iter().filter(|f| f.id == id);
    let f = fields.next().ok_or(NesoError::Metadata)?;
    if fields.next().is_some() || f.kind != kind {
        return Err(NesoError::Metadata);
    }
    Ok(f)
}
fn validate_page(source: Source, bytes: &[u8]) -> Result<Page, NesoError> {
    source.validate()?;
    let env: Envelope<Page> = decode(bytes)?;
    let page = env.result;
    if !env.success || page.resource_id != source.dataset.resource() {
        return Err(NesoError::Metadata);
    }
    field(&page, "_id", "int")?;
    let date_info = field(&page, "SETTLEMENT_DATE", "date")?
        .info
        .as_ref()
        .ok_or(NesoError::Metadata)?;
    let (reviewed_date, reviewed_period) = match source.dataset {
        Dataset::Archive2026 => (
            "The date the historic outturn occurred.",
            "The half hourly period for the historic outturn occurred. Settlement period 1 runs from 00:00-00:30.",
        ),
        Dataset::Daily => (
            "The period from 00:00 hours to 24:00 hours on each day.",
            "The half hourly period at which outurns occurred. Settlement period 1 runs from 00:00-00:30.",
        ),
    };
    if date_info.description.as_deref() != Some(reviewed_date)
        || (source.dataset == Dataset::Archive2026
            && date_info.comment.as_deref() != Some("This follows clock change."))
    {
        return Err(NesoError::Metadata);
    }
    let period = field(&page, "SETTLEMENT_PERIOD", "int4")?
        .info
        .as_ref()
        .and_then(|i| i.description.as_deref())
        .ok_or(NesoError::Metadata)?;
    if period != reviewed_period {
        return Err(NesoError::Metadata);
    }
    let flag = field(&page, "FORECAST_ACTUAL_INDICATOR", "text")?
        .info
        .as_ref()
        .and_then(|i| i.description.as_deref())
        .ok_or(NesoError::Metadata)?;
    let flag = flag.split_whitespace().collect::<Vec<_>>().join(" ");
    let reviewed = match source.dataset {
        Dataset::Archive2026 => {
            "This column will indicate if a given record is 'A' ('Actual') or 'F' ('Forecast')"
        }
        Dataset::Daily => "Indicates weather it's a outurn (A) or Forecast (F).",
    };
    if flag != reviewed {
        return Err(NesoError::Metadata);
    }
    let info = field(&page, source.link.field(), "int4")?
        .info
        .as_ref()
        .ok_or(NesoError::Metadata)?;
    if info.unit.as_deref() != Some("MW")
        || !info
            .description
            .as_deref()
            .is_some_and(|s| s == format!("The flow on the respective interconnector. {SIGN}"))
    {
        return Err(NesoError::Metadata);
    }
    Ok(page)
}

/// Positive values mean import into GB for this particular link, not a
/// canonical border direction or an aggregate. Never log the raw quantity.
#[derive(Clone, Eq, PartialEq)]
pub struct LinkReading {
    pub source: Source,
    pub interval: Interval,
    pub quantity: Option<Quantity>,
    pub quality: Quality,
}
impl fmt::Debug for LinkReading {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("LinkReading").finish_non_exhaustive()
    }
}
/// Partial days can occur in the rolling update. Missing rows remain absent;
/// explicit null rows are distinct. A future importer must NOT advance a
/// day-completion checkpoint when `complete()` is false.
pub struct DayReadings {
    pub source: Source,
    pub day: Interval,
    pub first_seen: DateTime<Utc>,
    rows: Vec<LinkReading>,
    expected: usize,
}
impl DayReadings {
    pub fn rows(&self) -> &[LinkReading] {
        &self.rows
    }
    pub fn into_rows(self) -> Vec<LinkReading> {
        self.rows
    }
    pub fn complete(&self) -> bool {
        self.rows.len() == self.expected
    }
}
impl fmt::Debug for DayReadings {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("DayReadings").finish_non_exhaustive()
    }
}
fn readings(
    source: Source,
    date: NaiveDate,
    receipt: DateTime<Utc>,
    page: Page,
) -> Result<DayReadings, NesoError> {
    let (day, expected) = settlement_day(source, date)?;
    if page.total > expected || page.records.len() > expected {
        return Err(NesoError::Limit);
    }
    if page.total != page.records.len() {
        return Err(NesoError::Coverage);
    }
    let date_string = date.to_string();
    let mut rows = BTreeMap::new();
    let mut ids = HashSet::new();
    for item in page.records {
        let obj = &item.0;
        if obj.len() != 5
            || obj.get("SETTLEMENT_DATE").and_then(Value::as_str) != Some(date_string.as_str())
            || obj.get("FORECAST_ACTUAL_INDICATOR").and_then(Value::as_str) != Some("A")
        {
            return Err(NesoError::Identity);
        }
        let id = obj
            .get("_id")
            .and_then(Value::as_i64)
            .filter(|v| *v > 0)
            .ok_or(NesoError::Identity)?;
        if !ids.insert(id) {
            return Err(NesoError::Coverage);
        }
        let period = obj
            .get("SETTLEMENT_PERIOD")
            .and_then(Value::as_u64)
            .filter(|n| *n > 0 && *n <= expected as u64)
            .ok_or(NesoError::Time)?;
        let start = day.start() + TimeDelta::seconds((period as i64 - 1) * NATIVE_SECONDS);
        let end = start + TimeDelta::seconds(NATIVE_SECONDS);
        if end > receipt || end > day.end() {
            return Err(NesoError::Time);
        }
        let value = obj.get(source.link.field()).ok_or(NesoError::Identity)?;
        let quantity = if value.is_null() {
            None
        } else {
            Some(Quantity::PowerMilliMw(
                value
                    .as_i64()
                    .filter(|v| i32::try_from(*v).is_ok() && v.abs() <= 10_000_000)
                    .and_then(|v| v.checked_mul(1000))
                    .ok_or(NesoError::Quantity)?,
            ))
        };
        let row = LinkReading {
            source,
            interval: Interval::new(start, end).map_err(|_| NesoError::Time)?,
            quantity,
            quality: if quantity.is_some() {
                source.dataset.quality()
            } else {
                Quality::Missing
            },
        };
        if rows.insert(period, row).is_some() {
            return Err(NesoError::Coverage);
        }
    }
    Ok(DayReadings {
        source,
        day,
        first_seen: receipt,
        rows: rows.into_values().collect(),
        expected,
    })
}
/// Pure parser for synthetic/offline tests. Source publication time and revision
/// are unknown: receipt is separate local knowledge, never fabricated upstream.
pub fn parse_day(
    source: Source,
    date: NaiveDate,
    receipt: DateTime<Utc>,
    package: &[u8],
    records: &[u8],
) -> Result<DayReadings, NesoError> {
    validate_package(source, package)?;
    readings(source, date, receipt, validate_page(source, records)?)
}
fn authorize(registry: &Registry<'_>, source: Source) -> Result<(), NesoError> {
    let series = source.series_id();
    let scope = source.scope();
    for op in [Operation::Ingest, Operation::Retain] {
        registry
            .authorize(
                RightsKey {
                    provider: "neso",
                    series: &series,
                    scope: &scope,
                },
                &Viewer::anonymous(),
                op,
                |credit| {
                    credit.attribution == ATTRIBUTION
                        && credit.terms == "https://www.neso.energy/data-portal/neso-open-licence"
                },
            )
            .map_err(|_| NesoError::Unavailable)?
            .then_some(())
            .ok_or(NesoError::Unavailable)?;
    }
    Ok(())
}
/// Disconnected contract boundary for candidate-specific mock transports.
/// Its provisional named-link key is not the canonical Store entitlement.
/// The trusted pilot integration below uses only the Store's typed authority.
pub async fn fetch_day(
    transport: &impl NesoTransport,
    registry: &Registry<'_>,
    source: Source,
    date: NaiveDate,
) -> Result<DayReadings, NesoError> {
    fetch_day_with_gate(transport, source, date, || authorize(registry, source)).await
}

/// Shared internal retrieval path. The caller must enforce exact current
/// rights using its own authority before every request and after receipt.
/// The NESO pilot supplies the Store's canonical typed key, not the
/// provisional candidate scope; no second registry participates in its gate.
pub(super) async fn fetch_day_with_gate(
    transport: &impl NesoTransport,
    source: Source,
    date: NaiveDate,
    check: impl Fn() -> Result<(), NesoError>,
) -> Result<DayReadings, NesoError> {
    check()?;
    let (day, _) = settlement_day(source, date)?;
    if day.start() >= Utc::now() {
        return Err(NesoError::Time);
    }
    let [package, schema, records] = plan(source, date)?;
    transport.ready().await?;
    check()?;
    validate_package(source, &transport.get(&package).await?)?;
    check()?;
    transport.ready().await?;
    check()?;
    if !validate_page(source, &transport.get(&schema).await?)?
        .records
        .is_empty()
    {
        return Err(NesoError::Response);
    }
    check()?;
    transport.ready().await?;
    check()?;
    let bytes = transport.get(&records).await?;
    let receipt =
        DateTime::from_timestamp_micros(Utc::now().timestamp_micros()).ok_or(NesoError::Time)?;
    let parsed = readings(source, date, receipt, validate_page(source, &bytes)?)?;
    check()?;
    Ok(parsed)
}

#[cfg(test)]
pub(in crate::sources) mod tests {
    use super::*;
    use crate::rights::{
        AudiencePolicy, Credit, Permissions, ReviewedGrant, physical_flow_ingest_registry,
        physical_flow_public_registry,
    };
    use std::sync::Mutex;
    fn source(dataset: Dataset, link: Link) -> Source {
        Source { dataset, link }
    }
    fn date(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }
    fn receipt() -> DateTime<Utc> {
        "2027-01-03T00:00:00Z".parse().unwrap()
    }
    // Machine metadata structure and invented measurements, never market captures.
    pub(in crate::sources) fn package(s: Source) -> Value {
        json!({"success":true,"result":{"id":s.dataset.package(),"name":s.dataset.slug(),"license_id":"ESO","license_title":LICENSE,"license_url":LICENSE_URL,"author":AUTHOR,"resources":[{"id":s.dataset.resource(),"name":s.dataset.name(),"format":"CSV","datastore_active":true}]}})
    }
    pub(in crate::sources) fn record(s: Source, d: NaiveDate, p: usize, mw: Value) -> Value {
        let mut r = json!({"_id":p,"SETTLEMENT_DATE":d.to_string(),"SETTLEMENT_PERIOD":p,"FORECAST_ACTUAL_INDICATOR":"A"});
        r[s.link.field()] = mw;
        r
    }
    pub(in crate::sources) fn page(s: Source, records: Vec<Value>) -> Value {
        json!({"success":true,"result":{"resource_id":s.dataset.resource(),"fields":[
        {"id":"_id","type":"int"},{"id":"SETTLEMENT_DATE","type":"date","info":{"description":match s.dataset {Dataset::Archive2026 => "The date the historic outturn occurred.",Dataset::Daily => "The period from 00:00 hours to 24:00 hours on each day."},"comment":if s.dataset==Dataset::Archive2026 {"This follows clock change."}else{""}}},
        {"id":"SETTLEMENT_PERIOD","type":"int4","info":{"description":match s.dataset {Dataset::Archive2026 => "The half hourly period for the historic outturn occurred. Settlement period 1 runs from 00:00-00:30.",Dataset::Daily => "The half hourly period at which outurns occurred. Settlement period 1 runs from 00:00-00:30."}}},
        {"id":"FORECAST_ACTUAL_INDICATOR","type":"text","info":{"description":match s.dataset {Dataset::Archive2026 => "This column will indicate if a given record is  'A' ('Actual') or  'F' ('Forecast')",Dataset::Daily => "Indicates weather it's a outurn (A) or Forecast (F)."}}},
        {"id":s.link.field(),"type":"int4","info":{"unit":"MW","description":format!("The flow on the respective interconnector. {SIGN}")}}
    ],"total":records.len(),"records":records}})
    }
    pub(in crate::sources) fn bytes(v: Value) -> Vec<u8> {
        serde_json::to_vec(&v).unwrap()
    }
    fn parse(s: Source, d: NaiveDate, r: Value) -> Result<DayReadings, NesoError> {
        parse_day(s, d, receipt(), &bytes(package(s)), &bytes(r))
    }
    #[test]
    fn complete_46_48_50_periods_at_exact_utc_boundaries() {
        let s = source(Dataset::Archive2026, Link::Nemo);
        for (d, count, start, end) in [
            (
                "2026-03-29",
                46,
                "2026-03-29T00:00:00Z",
                "2026-03-29T23:00:00Z",
            ),
            (
                "2026-07-12",
                48,
                "2026-07-11T23:00:00Z",
                "2026-07-12T23:00:00Z",
            ),
            (
                "2026-10-25",
                50,
                "2026-10-24T23:00:00Z",
                "2026-10-26T00:00:00Z",
            ),
        ] {
            let d = date(d);
            let parsed = parse(
                s,
                d,
                page(
                    s,
                    (1..=count)
                        .map(|p| record(s, d, p, json!(p as i32)))
                        .collect(),
                ),
            )
            .unwrap();
            assert!(parsed.complete());
            assert_eq!(parsed.rows.len(), count);
            assert_eq!(parsed.day.start(), start.parse::<DateTime<Utc>>().unwrap());
            assert_eq!(parsed.day.end(), end.parse::<DateTime<Utc>>().unwrap());
            for w in parsed.rows.windows(2) {
                assert_eq!(w[0].interval.end(), w[1].interval.start());
            }
        }
        assert_eq!(settlement_day(s, date("2025-12-31")), Err(NesoError::Time));
    }
    #[test]
    fn every_link_separate_positive_import_and_daily_greenlink_denied() {
        let d = date("2026-02-01");
        let mut ids = HashSet::new();
        for dataset in [Dataset::Archive2026, Dataset::Daily] {
            for link in Link::ALL {
                let s = source(dataset, link);
                assert!(ids.insert(s.series_id()));
                let res = parse(
                    s,
                    d,
                    page(
                        s,
                        vec![
                            record(s, d, 1, json!(987654)),
                            record(s, d, 2, json!(-5)),
                            record(s, d, 3, json!(0)),
                            record(s, d, 4, Value::Null),
                        ],
                    ),
                );
                if dataset == Dataset::Daily && link == Link::Greenlink {
                    assert_eq!(res.unwrap_err(), NesoError::Metadata);
                    continue;
                }
                let rows = res.unwrap();
                assert!(!rows.complete());
                assert_eq!(rows.rows[0].source, s);
                assert_eq!(
                    rows.rows[0].quantity,
                    Some(Quantity::PowerMilliMw(987654000))
                );
                assert_eq!(rows.rows[1].quantity, Some(Quantity::PowerMilliMw(-5000)));
                assert_eq!(rows.rows[2].quantity, Some(Quantity::PowerMilliMw(0)));
                assert_eq!(rows.rows[3].quantity, None);
                assert_eq!(rows.rows[0].quality, dataset.quality());
                assert_eq!(rows.rows[3].quality, Quality::Missing);
                assert!(!format!("{rows:?} {:?}", rows.rows[0]).contains("987654"));
            }
        }
    }
    #[test]
    fn reject_schema_rights_sign_and_wrong_resource() {
        let s = source(Dataset::Archive2026, Link::Ifa);
        let d = date("2026-02-01");
        let good = page(s, vec![record(s, d, 1, json!(5))]);
        for (key, value) in [
            ("license_title", json!("other")),
            ("author", json!("Other")),
            ("license_url", json!("https://example.test/")),
            ("name", json!("other")),
        ] {
            let mut p = package(s);
            p["result"][key] = value;
            assert_eq!(
                parse_day(s, d, receipt(), &bytes(p), &bytes(good.clone())).unwrap_err(),
                NesoError::Metadata
            );
        }
        for i in 0..4 {
            let mut p = good.clone();
            match i {
                0 => p["result"]["resource_id"] = json!(Dataset::Daily.resource()),
                1 => p["result"]["fields"][4]["info"]["unit"] = json!("MWh"),
                2 => p["result"]["fields"][4]["info"]["description"] = json!("Schedule"),
                _ => p["result"]["fields"][2]["info"]["description"] = json!("hourly"),
            };
            assert_eq!(parse(s, d, p).unwrap_err(), NesoError::Metadata);
        }
    }
    #[test]
    fn reject_forecast_wrong_day_wrong_field_dangling_row_and_future() {
        let s = source(Dataset::Daily, Link::Nemo);
        let d = date("2026-02-01");
        let good = record(s, d, 1, json!(4));
        for (key, val, error) in [
            ("FORECAST_ACTUAL_INDICATOR", json!("F"), NesoError::Identity),
            ("SETTLEMENT_DATE", json!("2026-02-02"), NesoError::Identity),
            ("SETTLEMENT_PERIOD", json!(49), NesoError::Time),
            ("NEMO_FLOW", json!("4"), NesoError::Quantity),
        ] {
            let mut r = good.clone();
            r[key] = val;
            assert_eq!(parse(s, d, page(s, vec![r])).unwrap_err(), error);
        }
        let other = record(source(Dataset::Daily, Link::Viking), d, 1, json!(4));
        assert_eq!(
            parse(s, d, page(s, vec![other])).unwrap_err(),
            NesoError::Identity
        );
        assert_eq!(
            parse(s, d, page(s, vec![good.clone(), good.clone()])).unwrap_err(),
            NesoError::Coverage
        );
        let mut cut = page(s, vec![good.clone()]);
        cut["result"]["total"] = json!(2);
        assert_eq!(parse(s, d, cut).unwrap_err(), NesoError::Coverage);
        let mut extra = page(s, vec![good.clone()]);
        extra["result"]["total"] = json!(51);
        assert_eq!(parse(s, d, extra).unwrap_err(), NesoError::Limit);
        assert_eq!(
            parse_day(
                s,
                d,
                "2026-02-01T00:25:00Z".parse().unwrap(),
                &bytes(package(s)),
                &bytes(page(s, vec![good]))
            )
            .unwrap_err(),
            NesoError::Time
        );
        assert!(parse(s, d, page(s, vec![])).unwrap().rows.is_empty());
    }
    #[test]
    fn duplicate_json_row_key_rejected_before_interpretation() {
        let s = source(Dataset::Archive2026, Link::Nemo);
        let d = date("2026-02-01");
        let text = serde_json::to_string(&page(s, vec![record(s, d, 1, json!(42))])).unwrap();
        let ambiguous = text.replace("\"NEMO_FLOW\":42", "\"NEMO_FLOW\":42,\"NEMO_FLOW\":43");
        assert_ne!(text, ambiguous);
        assert_eq!(
            parse_day(s, d, receipt(), &bytes(package(s)), ambiguous.as_bytes()).unwrap_err(),
            NesoError::Response
        );
    }
    #[test]
    fn fixed_query_exact_projection_and_bounded_sentinel() {
        let s = source(Dataset::Archive2026, Link::Nemo);
        let d = date("2026-10-25");
        let r = plan(s, d).unwrap();
        for item in &r {
            assert_eq!(item.url().scheme(), "https");
            assert_eq!(item.url().host_str(), Some("api.neso.energy"));
            assert_eq!(item.url().username(), "");
        }
        let q: BTreeMap<_, _> = r[2].url().query_pairs().into_owned().collect();
        assert_eq!(q["limit"], "51");
        assert_eq!(q["fields"], projection(Link::Nemo));
        assert_eq!(
            serde_json::from_str::<Value>(&q["filters"]).unwrap(),
            json!({"SETTLEMENT_DATE":"2026-10-25","FORECAST_ACTUAL_INDICATOR":"A"})
        );
        assert!(!r[2].url().path().contains("sql"));
    }
    #[test]
    fn real_request_budget_binds_exact_plan_order_spacing_and_cap() {
        let source = source(Dataset::Archive2026, Link::Nemo);
        let day = date("2026-02-01");
        let exact = plan(source, day).unwrap();
        let other = plan(source, date("2026-02-02")).unwrap();
        let mut budget = RequestBudget::default();
        let start = Instant::now();
        assert_eq!(
            budget.start(&exact, &exact[2], start),
            Err(NesoError::Rejected)
        );
        assert_eq!(budget.start(&exact, &exact[0], start), Ok(()));
        assert_eq!(
            budget.start(&exact, &exact[1], start),
            Err(NesoError::Rejected)
        );
        assert_eq!(
            budget.start(&exact, &exact[1], start + MIN_REQUEST_SPACING),
            Ok(())
        );
        assert_eq!(
            budget.start(&exact, &other[2], start + 2 * MIN_REQUEST_SPACING),
            Err(NesoError::Rejected)
        );
        assert_eq!(
            budget.start(&exact, &exact[2], start + 2 * MIN_REQUEST_SPACING),
            Ok(())
        );
        assert_eq!(
            budget.start(&exact, &exact[2], start + 3 * MIN_REQUEST_SPACING),
            Err(NesoError::Rejected)
        );
        // Retry-After is only surfaced as an opaque duration; never retried.
        assert_eq!(
            retry_after(Some(&reqwest::header::HeaderValue::from_static("120"))),
            Some(Duration::from_secs(120))
        );
    }
    #[tokio::test]
    async fn revoked_during_rate_wait_never_starts_next_request() {
        use std::sync::atomic::{AtomicBool, Ordering};
        struct WaitMock {
            revoked: AtomicBool,
            calls: Mutex<Vec<Phase>>,
            package: Vec<u8>,
        }
        impl NesoTransport for WaitMock {
            async fn ready(&self) -> Result<(), NesoError> {
                if !self.calls.lock().unwrap().is_empty() {
                    self.revoked.store(true, Ordering::SeqCst);
                }
                Ok(())
            }
            async fn get(&self, req: &Request) -> Result<Vec<u8>, NesoError> {
                self.calls.lock().unwrap().push(req.phase());
                Ok(self.package.clone())
            }
        }
        let s = source(Dataset::Archive2026, Link::Nemo);
        let mock = WaitMock {
            revoked: AtomicBool::new(false),
            calls: Mutex::new(vec![]),
            package: bytes(package(s)),
        };
        let gate = || {
            if mock.revoked.load(Ordering::SeqCst) {
                Err(NesoError::Unavailable)
            } else {
                Ok(())
            }
        };
        let err = fetch_day_with_gate(&mock, s, date("2026-02-01"), gate)
            .await
            .unwrap_err();
        assert_eq!(err, NesoError::Unavailable);
        assert_eq!(*mock.calls.lock().unwrap(), [Phase::Package]);
    }
    struct Mock {
        calls: Mutex<Vec<Phase>>,
        replies: [Vec<u8>; 3],
    }
    impl NesoTransport for Mock {
        async fn get(&self, request: &Request) -> Result<Vec<u8>, NesoError> {
            let mut c = self.calls.lock().unwrap();
            let reply = self
                .replies
                .get(c.len())
                .ok_or(NesoError::Response)?
                .clone();
            c.push(request.phase());
            Ok(reply)
        }
    }
    fn mock(s: Source, d: NaiveDate) -> Mock {
        Mock {
            calls: Mutex::new(vec![]),
            replies: [
                bytes(package(s)),
                bytes(page(s, vec![])),
                bytes(page(s, vec![record(s, d, 1, json!(42))])),
            ],
        }
    }
    #[tokio::test]
    async fn all_shipped_grants_denied_before_any_request() {
        let s = source(Dataset::Archive2026, Link::Nemo);
        let d = date("2026-02-01");
        let m = mock(s, d);
        for reg in [
            Registry::default(),
            physical_flow_ingest_registry(),
            physical_flow_public_registry(),
        ] {
            assert_eq!(
                fetch_day(&m, &reg, s, d).await.unwrap_err(),
                NesoError::Unavailable
            );
        }
        assert!(m.calls.lock().unwrap().is_empty());
    }
    #[tokio::test]
    async fn exact_mock_grant_requires_preflight_and_denies_another_link() {
        const GRANT: ReviewedGrant = ReviewedGrant {
            key: RightsKey {
                provider: "neso",
                series: "8a4a771c-3929-4e56-93ad-cdf13219dea5:NEMO_FLOW",
                scope: "gb-named-link:NEMO_FLOW:positive-import:1800s",
            },
            audience: AudiencePolicy::Public,
            permissions: Permissions {
                ingest: true,
                retain: true,
                display: false,
                export: false,
                derive: false,
            },
            credit: Credit {
                attribution: ATTRIBUTION,
                terms: "https://www.neso.energy/data-portal/neso-open-licence",
                source: "synthetic test",
            },
            evidence: "invented-test",
            reviewed_at: 0,
            review_expires_at: i64::MAX,
        };
        let grants = [GRANT];
        let registry = Registry::new(&grants);
        let s = source(Dataset::Archive2026, Link::Nemo);
        let d = date("2026-02-01");
        let m = mock(s, d);
        let other = source(Dataset::Archive2026, Link::Viking);
        assert_eq!(
            fetch_day(&m, &registry, other, d).await.unwrap_err(),
            NesoError::Unavailable
        );
        assert!(m.calls.lock().unwrap().is_empty());
        let rows = fetch_day(&m, &registry, s, d).await.unwrap();
        assert_eq!(rows.rows.len(), 1);
        assert_eq!(
            *m.calls.lock().unwrap(),
            [Phase::Package, Phase::Schema, Phase::Records]
        );
        let mut bad = mock(s, d);
        let mut p = page(s, vec![]);
        p["result"]["fields"][4]["info"]["unit"] = json!("MWh");
        bad.replies[1] = bytes(p);
        assert_eq!(
            fetch_day(&bad, &registry, s, d).await.unwrap_err(),
            NesoError::Metadata
        );
        assert_eq!(*bad.calls.lock().unwrap(), [Phase::Package, Phase::Schema]);
    }
}
