//! Disabled direct ENTSO-E request skeleton for A11 physical flows only.
//! No production publisher/series licence has been verified for these routes:
//! the reviewed pilot registry is empty and the executable never calls this module.
//! An account token or selection in configuration cannot grant a data licence.
//!
//! Official references (2026-12-29):
//! - https://transparencyplatform.zendesk.com/hc/en-us/articles/15696677194644-Request-Endpoint
//! - https://transparencyplatform.zendesk.com/hc/en-us/articles/15727773247124-Query-Response
//! - https://transparencyplatform.zendesk.com/hc/en-us/articles/12786889497364-Response-Direction
//! - https://transparencyplatform.zendesk.com/hc/en-us/articles/12783148966036-API-Rate-Limit-Part-1
//! - https://gitlab.entsoe.eu/transparency/xsd/-/blob/main/iec62325-451-1-acknowledgement_v8_1.xsd
//!
//! REST returns one direction at a time; a pair is two independent immutable
//! documents, never a derived net. The actual publisher is not proven by a
//! platform sender EIC alone. A route may be added to the server-owned registry
//! only after both direction-specific upstream identities, licence and expected
//! response sender have been independently reviewed. A future derived output
//! must additionally authorize both inputs for its actual display/export use.

use super::entsoe::{Direction, FlowDocument, PilotBorder, parse_physical_flows};
use super::flow::MAX_PAGE_BYTES;
use crate::domain::{Id, Interval, Metric, SeriesKey};
use crate::rights::{Confidential, Operation, Registry, RightsKey, Viewer, series_scope};
use chrono::{DateTime, Datelike, Utc};
use reqwest::{Client, StatusCode, Url};
use roxmltree::{Document, ParsingOptions};
use std::{
    fmt,
    future::Future,
    num::NonZeroU32,
    time::{Duration, SystemTime},
};
use thiserror::Error;
use tokio::{
    sync::Mutex,
    time::{Instant, sleep_until},
};

const ENDPOINT: &str = "https://web-api.tp.entsoe.eu/api";
/// Runtime only. No token is read until all exact review and rights checks pass.
pub const TOKEN_ENV: &str = "CONTROL_ROOM_ENTSOE_TOKEN";
const MIN_SPACING: Duration = Duration::from_secs(2); // 30 starts/min, below 400/account/min.
const BANNED_RETRY: Duration = Duration::from_secs(600);
// Official platform v7:0 example and v8:0/v8:1 acknowledgement schemas.
const ACK_NAMESPACES: [&str; 3] = [
    "urn:iec62325.351:tc57wg16:451-1:acknowledgementdocument:7:0",
    "urn:iec62325.351:tc57wg16:451-1:acknowledgementdocument:8:0",
    "urn:iec62325.351:tc57wg16:451-1:acknowledgementdocument:8:1",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeResolution {
    QuarterHour,
    HalfHour,
    Hour,
}
impl NativeResolution {
    pub const fn seconds(self) -> u32 {
        match self {
            Self::QuarterHour => 900,
            Self::HalfHour => 1800,
            Self::Hour => 3600,
        }
    }
}
/// Configurable selection is limited to the structurally known EIC pairs and
/// exact native interval sizes. It is not a reviewed publisher or rights grant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PilotSelection {
    pub border: PilotBorder,
    pub resolution: NativeResolution,
}

#[derive(Clone, Copy)]
struct ReviewedDirection {
    publisher: &'static str,
    upstream_series: &'static str,
    expected_sender_eic: &'static str,
    // Wire mRID is document-local; require an exact agreed identifier for
    // the initial narrow pilot as an extra check, never as publisher proof.
    expected_wire_series_id: &'static str,
}
#[derive(Clone, Copy)]
struct ReviewedPilot {
    selection: PilotSelection,
    a_to_b: ReviewedDirection,
    b_to_a: ReviewedDirection,
}
impl ReviewedPilot {
    fn directional(self, direction: Direction) -> ReviewedDirection {
        match direction {
            Direction::AtoB => self.a_to_b,
            Direction::BtoA => self.b_to_a,
        }
    }
    fn key(self, direction: Direction) -> Result<SeriesKey, FetchError> {
        let source = self.directional(direction);
        // ENTSO-E is the platform, not proof of the underlying licence owner.
        if source.publisher.eq_ignore_ascii_case("entsoe")
            || source.expected_sender_eic.len() != 16
            || !source
                .expected_sender_eic
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
            || source.expected_wire_series_id.is_empty()
            || source.expected_wire_series_id.len() > 128
            || !source
                .expected_wire_series_id
                .bytes()
                .all(|b| b.is_ascii_graphic())
        {
            return Err(FetchError::Unavailable);
        }
        Ok(SeriesKey {
            provider: Id::new(source.publisher).map_err(|_| FetchError::Unavailable)?,
            upstream_series: Id::new(source.upstream_series)
                .map_err(|_| FetchError::Unavailable)?,
            metric: Metric::ActualPhysicalFlow(
                self.selection
                    .border
                    .border_id()
                    .map_err(|_| FetchError::Unavailable)?,
            ),
            resolution_seconds: NonZeroU32::new(self.selection.resolution.seconds())
                .ok_or(FetchError::Unavailable)?,
        })
    }
}
/// Server-owned pilot registry. There is deliberately no constructor accepting
/// runtime EICs, owners, credentials or grants from an untrusted request/config.
/// Future independently reviewed routes are explicit source-controlled entries.
#[derive(Default)]
pub struct EntsoePilotRegistry<'a> {
    entries: &'a [ReviewedPilot],
}
impl EntsoePilotRegistry<'_> {
    pub fn reviewed() -> Self {
        Self::default()
    } // no eligible verified production owner/series yet
    fn resolve(&self, selection: PilotSelection) -> Result<ReviewedPilot, FetchError> {
        let mut matches = self
            .entries
            .iter()
            .copied()
            .filter(|r| r.selection == selection);
        let pilot = matches.next().ok_or(FetchError::Unavailable)?;
        if matches.next().is_some() || pilot.key(Direction::AtoB)? == pilot.key(Direction::BtoA)? {
            return Err(FetchError::Unavailable);
        }
        Ok(pilot)
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum FetchError {
    #[error("provider or series unavailable")]
    Unavailable,
    #[error("credential unavailable")]
    Credential,
    #[error("invalid or incomplete delivery window")]
    Window,
    #[error("upstream data unavailable for one direction")]
    NoData(Direction),
    #[error("upstream response does not match the reviewed pilot")]
    InvalidResponse,
    #[error("upstream request rejected")]
    Rejected,
    #[error("another request is in progress")]
    Busy,
    #[error("upstream temporarily unavailable")]
    Temporary { retry_after: Option<Duration> },
}

/// The two independently sourced directional documents and their receipt times
/// are retained separately in memory. Creation time and source revision remain
/// document metadata; publication time is not inferred. No serialization or
/// automatic net/Observation/persistence conversion is supplied.
pub struct ReceivedDirection {
    pub direction: Direction,
    pub series: SeriesKey,
    pub first_seen: DateTime<Utc>,
    pub document: FlowDocument,
}
impl fmt::Debug for ReceivedDirection {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("ReceivedDirection")
            .finish_non_exhaustive()
    }
}
pub struct PairedDirections {
    pub window: Interval,
    pub a_to_b: ReceivedDirection,
    pub b_to_a: ReceivedDirection,
}
impl fmt::Debug for PairedDirections {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("PairedDirections").finish_non_exhaustive()
    }
}

fn authorize_pair(pilot: ReviewedPilot, rights: &Registry<'_>) -> Result<(), FetchError> {
    for direction in [Direction::AtoB, Direction::BtoA] {
        let k = pilot.key(direction)?;
        let scope = series_scope(&k);
        let key = RightsKey {
            provider: k.provider.as_str(),
            series: k.upstream_series.as_str(),
            scope: &scope,
        };
        // Conservative prerequisite for even this paired acquisition; the
        // parser internally checks reciprocal arithmetic, but this transport
        // does not expose a derived result. Future publication checks remain separate.
        for op in [Operation::Ingest, Operation::Retain, Operation::Derive] {
            rights
                .authorize(key, &Viewer::anonymous(), op, |_| ())
                .map_err(|_| FetchError::Unavailable)?;
        }
    }
    Ok(())
}
fn validate_window(
    selection: PilotSelection,
    window: Interval,
    now: DateTime<Utc>,
) -> Result<(), FetchError> {
    let step = i64::from(selection.resolution.seconds());
    if window.end() > now
        || window.seconds() > 86400
        || [window.start(), window.end()]
            .iter()
            .any(|t| !(1970..=2100).contains(&t.year()))
        || [window.start(), window.end()]
            .iter()
            .any(|t| t.timestamp().rem_euclid(step) != 0)
    {
        return Err(FetchError::Window);
    }
    Ok(())
}
/// A token-bearing URL never escapes the redacting wrapper except within transport.
fn plan(
    selection: PilotSelection,
    direction: Direction,
    window: Interval,
    token: &Confidential<String>,
) -> Result<Confidential<Url>, FetchError> {
    let raw = token.expose_to_transport();
    if raw.is_empty() || raw.len() > 256 || !raw.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(FetchError::Credential);
    }
    let (a, b) = selection.border.eics();
    let (out, incoming) = match direction {
        Direction::AtoB => (a, b),
        Direction::BtoA => (b, a),
    };
    let mut url = Url::parse(ENDPOINT).map_err(|_| FetchError::Unavailable)?;
    url.query_pairs_mut()
        .append_pair("documentType", "A11")
        .append_pair("out_Domain", out)
        .append_pair("in_Domain", incoming)
        .append_pair(
            "periodStart",
            &window.start().format("%Y%m%d%H%M").to_string(),
        )
        .append_pair("periodEnd", &window.end().format("%Y%m%d%H%M").to_string())
        .append_pair("securityToken", raw);
    Ok(Confidential::new(url))
}

trait GetPage {
    fn get(
        &self,
        url: &Confidential<Url>,
    ) -> impl Future<Output = Result<Vec<u8>, FetchError>> + Send;
}
struct Http(Client);
fn retry_after(value: Option<&reqwest::header::HeaderValue>) -> Option<Duration> {
    let s = value?.to_str().ok()?;
    s.parse::<u64>().ok().map(Duration::from_secs).or_else(|| {
        httpdate::parse_http_date(s)
            .ok()
            .map(|d| d.duration_since(SystemTime::now()).unwrap_or_default())
    })
}
impl GetPage for Http {
    async fn get(&self, url: &Confidential<Url>) -> Result<Vec<u8>, FetchError> {
        let mut r = self
            .0
            .get(url.expose_to_transport().clone())
            .send()
            .await
            .map_err(|_| FetchError::Temporary { retry_after: None })?;
        let status = r.status();
        if status == StatusCode::TOO_MANY_REQUESTS {
            let wait = retry_after(r.headers().get(reqwest::header::RETRY_AFTER))
                .unwrap_or(BANNED_RETRY)
                .max(BANNED_RETRY);
            return Err(FetchError::Temporary {
                retry_after: Some(wait),
            });
        }
        if status == StatusCode::REQUEST_TIMEOUT || status.is_server_error() {
            return Err(FetchError::Temporary {
                retry_after: retry_after(r.headers().get(reqwest::header::RETRY_AFTER)),
            });
        }
        if status != StatusCode::OK {
            return Err(FetchError::Rejected);
        }
        if r.content_length()
            .is_some_and(|n| n > MAX_PAGE_BYTES as u64)
        {
            return Err(FetchError::InvalidResponse);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = r
            .chunk()
            .await
            .map_err(|_| FetchError::Temporary { retry_after: None })?
        {
            if chunk.len() > MAX_PAGE_BYTES - bytes.len() {
                return Err(FetchError::InvalidResponse);
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
}

/// A single shared process client is intentionally limited to one outstanding
/// bilateral batch, and 30 requests/min. The account-wide quota includes other
/// applications using the same token; those require independent budgeting.
pub struct EntsoeClient {
    http: Http,
    budget: Mutex<RateBudget>,
}
impl EntsoeClient {
    pub fn new() -> Result<Self, FetchError> {
        let client = Client::builder()
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never()) // every request start must pass our shared budget
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(20))
            .user_agent("Control-Room/0.1 (reviewed energy pilot)")
            .build()
            .map_err(|_| FetchError::Unavailable)?;
        Ok(Self {
            http: Http(client),
            budget: Mutex::new(RateBudget::new()),
        })
    }
    /// No main/runtime route calls this. The production pilot registry is closed,
    /// therefore this currently returns unavailable before reading any token.
    pub async fn fetch_pair(
        &self,
        pilots: &EntsoePilotRegistry<'_>,
        rights: &Registry<'_>,
        selection: PilotSelection,
        window: Interval,
    ) -> Result<PairedDirections, FetchError> {
        run_pair(
            &self.http,
            &self.budget,
            pilots,
            rights,
            PairRequest { selection, window },
            || Confidential::from_env(TOKEN_ENV).map_err(|_| FetchError::Credential),
            Utc::now,
        )
        .await
    }
}
struct RateBudget {
    next: Option<Instant>,
}
impl RateBudget {
    fn new() -> Self {
        Self {
            next: Some(Instant::now()),
        }
    }
    async fn wait(&mut self) -> Result<(), FetchError> {
        let next = self.next.ok_or(FetchError::Unavailable)?;
        let remaining = next.saturating_duration_since(Instant::now());
        if remaining > MIN_SPACING {
            return Err(FetchError::Temporary {
                retry_after: Some(remaining),
            });
        }
        sleep_until(next).await;
        Ok(())
    }
    fn started(&mut self) {
        self.next = Instant::now().checked_add(MIN_SPACING);
    }
    fn backoff(&mut self, wait: Duration) {
        self.next = match (self.next, Instant::now().checked_add(wait)) {
            (Some(a), Some(b)) => Some(a.max(b)),
            _ => None,
        };
    }
}

fn acknowledgement_no_data(bytes: &[u8]) -> bool {
    if bytes.len() > MAX_PAGE_BYTES {
        return false;
    }
    let Ok(s) = std::str::from_utf8(bytes) else {
        return false;
    };
    let Ok(doc) = Document::parse_with_options(
        s,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: 4096,
            ..Default::default()
        },
    ) else {
        return false;
    };
    let root = doc.root_element();
    let Some(ns) = root
        .tag_name()
        .namespace()
        .filter(|ns| ACK_NAMESPACES.contains(ns))
    else {
        return false;
    };
    if !root.has_tag_name((ns, "Acknowledgement_MarketDocument")) {
        return false;
    }
    let mut reasons = root.children().filter(|n| n.has_tag_name((ns, "Reason")));
    let Some(reason) = reasons.next() else {
        return false;
    };
    if reasons.next().is_some() {
        return false;
    }
    let mut codes = reason.children().filter(|n| n.has_tag_name((ns, "code")));
    let Some(code) = codes.next() else {
        return false;
    };
    codes.next().is_none() && code.children().count() == 1 && code.text() == Some("999")
}
fn validate_direction(
    pilot: ReviewedPilot,
    direction: Direction,
    window: Interval,
    body: &[u8],
    first_seen: DateTime<Utc>,
) -> Result<ReceivedDirection, FetchError> {
    if acknowledgement_no_data(body) {
        return Err(FetchError::NoData(direction));
    }
    let doc = parse_physical_flows(body, pilot.selection.border)
        .map_err(|_| FetchError::InvalidResponse)?;
    let source = pilot.directional(direction);
    if doc.sender() != source.expected_sender_eic {
        return Err(FetchError::InvalidResponse);
    }
    let step = i64::from(pilot.selection.resolution.seconds());
    let expected = (window.seconds() / step) as usize;
    let rows = doc.rows();
    let first = rows.first().ok_or(FetchError::InvalidResponse)?;
    if first.series_id != source.expected_wire_series_id {
        return Err(FetchError::InvalidResponse);
    }
    // Strict initial pilot: a single unambiguous series per direction. Exactly
    // matched native periods and no outside-window rows. An explicit null stays
    // unavailable; omitted periods prevent treating the pair as complete.
    if rows.len() != expected
        || rows.iter().any(|r| {
            r.direction != direction
                || r.interval.seconds() != step
                || r.series_id != first.series_id
                || r.interval.start() < window.start()
                || r.interval.end() > window.end()
        })
    {
        return Err(FetchError::InvalidResponse);
    }
    let mut starts: Vec<_> = rows.iter().map(|r| r.interval.start()).collect();
    starts.sort_unstable();
    if starts
        .iter()
        .enumerate()
        .any(|(i, start)| *start != window.start() + chrono::Duration::seconds(i as i64 * step))
    {
        return Err(FetchError::InvalidResponse);
    }
    Ok(ReceivedDirection {
        direction,
        series: pilot.key(direction)?,
        first_seen,
        document: doc,
    })
}
#[derive(Clone, Copy)]
struct PairRequest {
    selection: PilotSelection,
    window: Interval,
}
async fn run_pair(
    transport: &impl GetPage,
    budget: &Mutex<RateBudget>,
    pilots: &EntsoePilotRegistry<'_>,
    rights: &Registry<'_>,
    request: PairRequest,
    credential: impl FnOnce() -> Result<Confidential<String>, FetchError>,
    now: impl Fn() -> DateTime<Utc>,
) -> Result<PairedDirections, FetchError> {
    let PairRequest { selection, window } = request;
    validate_window(selection, window, now())?;
    let pilot = pilots.resolve(selection)?;
    authorize_pair(pilot, rights)?;
    let mut budget = budget.try_lock().map_err(|_| FetchError::Busy)?;
    // Do not load even an authorized credential while a previous account ban
    // is still in effect. Recheck policy after waiting and before access.
    budget.wait().await?;
    authorize_pair(pilot, rights)?;
    let token = credential()?;
    let mut received = Vec::with_capacity(2);
    for direction in [Direction::AtoB, Direction::BtoA] {
        budget.wait().await?;
        authorize_pair(pilot, rights)?;
        let request = plan(selection, direction, window, &token)?;
        budget.started();
        let body = match transport.get(&request).await {
            Ok(body) => body,
            Err(e) => {
                if let FetchError::Temporary {
                    retry_after: Some(wait),
                } = &e
                {
                    budget.backoff(*wait);
                }
                return Err(e);
            }
        };
        authorize_pair(pilot, rights)?;
        let receipt_time = DateTime::from_timestamp_micros(now().timestamp_micros())
            .ok_or(FetchError::InvalidResponse)?;
        received.push(validate_direction(
            pilot,
            direction,
            window,
            &body,
            receipt_time,
        )?);
    }
    authorize_pair(pilot, rights)?;
    // Return independent documents only. Never invoke canonical_net to pair
    // these separate request responses; ownership/revision compatibility is
    // still unverified in a live integration and there is no publish path.
    let [a_to_b, b_to_a]: [ReceivedDirection; 2] = received
        .try_into()
        .map_err(|_| FetchError::InvalidResponse)?;
    Ok(PairedDirections {
        window,
        a_to_b,
        b_to_a,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rights::{AudiencePolicy, Credit, Permissions, ReviewedGrant};
    use std::{
        collections::VecDeque,
        sync::{
            Mutex as StdMutex,
            atomic::{AtomicUsize, Ordering},
        },
    };
    const SELECTION: PilotSelection = PilotSelection {
        border: PilotBorder::Dk2Se4,
        resolution: NativeResolution::QuarterHour,
    };
    const SENDER: &str = "10X0000000000000";
    const ROUTE: ReviewedPilot = ReviewedPilot {
        selection: SELECTION,
        a_to_b: ReviewedDirection {
            publisher: "invented-owner-a",
            upstream_series: "invented-a11-a-to-b",
            expected_sender_eic: SENDER,
            expected_wire_series_id: "invented-series-a",
        },
        b_to_a: ReviewedDirection {
            publisher: "invented-owner-b",
            upstream_series: "invented-a11-b-to-a",
            expected_sender_eic: SENDER,
            expected_wire_series_id: "invented-series-b",
        },
    };
    static PILOTS: [ReviewedPilot; 1] = [ROUTE];
    const fn grant(provider: &'static str, series: &'static str, derive: bool) -> ReviewedGrant {
        ReviewedGrant {
            key: RightsKey {
                provider,
                series,
                scope: "physical-flow|DK2|SE4|900s",
            },
            audience: AudiencePolicy::Public,
            permissions: Permissions {
                ingest: true,
                retain: true,
                derive,
                display: false,
                export: false,
            },
            credit: Credit {
                attribution: "Invented fixture",
                terms: "fixture only",
                source: "https://example.invalid/fixture",
            },
            evidence: "Invented rights fixture",
            reviewed_at: 0,
            review_expires_at: i64::MAX,
        }
    }
    static BOTH: [ReviewedGrant; 2] = [
        grant("invented-owner-a", "invented-a11-a-to-b", true),
        grant("invented-owner-b", "invented-a11-b-to-a", true),
    ];
    static ONE: [ReviewedGrant; 1] = [grant("invented-owner-a", "invented-a11-a-to-b", true)];
    static NO_DERIVE: [ReviewedGrant; 2] = [
        grant("invented-owner-a", "invented-a11-a-to-b", true),
        grant("invented-owner-b", "invented-a11-b-to-a", false),
    ];
    fn t(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }
    fn now() -> DateTime<Utc> {
        t("2026-07-12T12:15:05Z")
    }
    fn pair() -> PairRequest {
        PairRequest {
            selection: SELECTION,
            window: Interval::new(t("2026-07-12T10:00:00Z"), t("2026-07-12T10:30:00Z")).unwrap(),
        }
    }
    fn token() -> Result<Confidential<String>, FetchError> {
        Ok(Confidential::new("invented-test-token&?".to_owned()))
    }
    fn xml(direction: Direction, id: &str) -> Vec<u8> {
        let (a, b) = SELECTION.border.eics();
        let (out, incoming) = match direction {
            Direction::AtoB => (a, b),
            Direction::BtoA => (b, a),
        };
        let wire_id = match direction {
            Direction::AtoB => "invented-series-a",
            Direction::BtoA => "invented-series-b",
        };
        format!(r#"<Publication_MarketDocument xmlns="urn:iec62325.351:tc57wg16:451-3:publicationdocument:7:0"><mRID>{id}</mRID><revisionNumber>1</revisionNumber><type>A11</type><sender_MarketParticipant.mRID codingScheme="A01">{SENDER}</sender_MarketParticipant.mRID><createdDateTime>2026-07-12T12:00Z</createdDateTime><period.timeInterval><start>2026-07-12T10:00Z</start><end>2026-07-12T10:30Z</end></period.timeInterval><TimeSeries><mRID>{wire_id}</mRID><businessType>A66</businessType><in_Domain.mRID codingScheme="A01">{incoming}</in_Domain.mRID><out_Domain.mRID codingScheme="A01">{out}</out_Domain.mRID><quantity_Measure_Unit.name>MAW</quantity_Measure_Unit.name><curveType>A03</curveType><Period><timeInterval><start>2026-07-12T10:00Z</start><end>2026-07-12T10:30Z</end></timeInterval><resolution>PT15M</resolution><Point><position>1</position><quantity>12.345</quantity></Point></Period></TimeSeries></Publication_MarketDocument>"#).into_bytes()
    }
    fn ack(ns: &str, code: &str) -> Vec<u8> {
        format!(r#"<Acknowledgement_MarketDocument xmlns="{ns}"><Reason><code>{code}</code><text>invented sensitive-looking error text</text></Reason></Acknowledgement_MarketDocument>"#).into_bytes()
    }
    struct Fake {
        responses: StdMutex<VecDeque<Result<Vec<u8>, FetchError>>>,
        requests: StdMutex<Vec<(Url, Instant)>>,
    }
    impl Fake {
        fn new(responses: Vec<Result<Vec<u8>, FetchError>>) -> Self {
            Self {
                responses: StdMutex::new(responses.into()),
                requests: StdMutex::new(Vec::new()),
            }
        }
    }
    impl GetPage for Fake {
        async fn get(&self, url: &Confidential<Url>) -> Result<Vec<u8>, FetchError> {
            self.requests
                .lock()
                .unwrap()
                .push((url.expose_to_transport().clone(), Instant::now()));
            self.responses
                .lock()
                .unwrap()
                .pop_front()
                .expect("unexpected mock request")
        }
    }
    #[tokio::test(start_paused = true)]
    async fn default_and_missing_direction_or_derive_grant_deny_before_secret_or_transport() {
        let fake = Fake::new(vec![]);
        let budget = Mutex::new(RateBudget::new());
        let reads = AtomicUsize::new(0);
        let read = || {
            reads.fetch_add(1, Ordering::Relaxed);
            token()
        };
        let reviewed = EntsoePilotRegistry { entries: &PILOTS };
        for (reg, rights) in [
            (&EntsoePilotRegistry::reviewed(), Registry::new(&BOTH)),
            (&reviewed, Registry::default()),
            (&reviewed, Registry::new(&ONE)),
            (&reviewed, Registry::new(&NO_DERIVE)),
        ] {
            assert!(matches!(
                run_pair(&fake, &budget, reg, &rights, pair(), &read, now).await,
                Err(FetchError::Unavailable)
            ));
        }
        assert_eq!(reads.load(Ordering::Relaxed), 0);
        assert!(fake.requests.lock().unwrap().is_empty());
    }
    #[tokio::test(start_paused = true)]
    async fn reciprocal_requests_exact_utc_and_independent_metadata_rate_limited() {
        let reverse = String::from_utf8(xml(Direction::BtoA, "doc-b"))
            .unwrap()
            .replace("<revisionNumber>1", "<revisionNumber>2")
            .replace("12:00Z", "12:01Z");
        let fake = Fake::new(vec![
            Ok(xml(Direction::AtoB, "doc-a")),
            Ok(reverse.into_bytes()),
        ]);
        let ticks = AtomicUsize::new(0);
        let time =
            || now() + chrono::Duration::seconds(ticks.fetch_add(1, Ordering::Relaxed) as i64);
        let budget = Mutex::new(RateBudget::new());
        let result = run_pair(
            &fake,
            &budget,
            &EntsoePilotRegistry { entries: &PILOTS },
            &Registry::new(&BOTH),
            pair(),
            token,
            time,
        )
        .await
        .unwrap();
        assert_eq!(result.a_to_b.document.document_id(), "doc-a");
        assert_eq!(result.b_to_a.document.document_id(), "doc-b");
        assert_eq!(result.a_to_b.series.provider.as_str(), "invented-owner-a");
        assert_eq!(result.b_to_a.series.provider.as_str(), "invented-owner-b");
        assert_eq!(result.a_to_b.document.revision(), 1);
        assert_eq!(result.b_to_a.document.revision(), 2);
        assert_ne!(
            result.a_to_b.document.created_at(),
            result.b_to_a.document.created_at()
        );
        assert_eq!(
            result.a_to_b.first_seen,
            now() + chrono::Duration::seconds(1)
        );
        assert_eq!(
            result.b_to_a.first_seen,
            now() + chrono::Duration::seconds(2)
        );
        assert_eq!(result.a_to_b.document.rows().len(), 2);
        assert_eq!(result.b_to_a.document.rows().len(), 2);
        assert_eq!(format!("{result:?}"), "PairedDirections { .. }");
        let requests = fake.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        let (a, b) = SELECTION.border.eics();
        for ((url, _), (out, incoming)) in requests.iter().zip([(a, b), (b, a)]) {
            assert_eq!(url.scheme(), "https");
            assert_eq!(url.host_str(), Some("web-api.tp.entsoe.eu"));
            assert_eq!(url.path(), "/api");
            let q: std::collections::BTreeMap<_, _> = url.query_pairs().collect();
            assert_eq!(q.len(), 6);
            for (k, v) in [
                ("documentType", "A11"),
                ("out_Domain", out),
                ("in_Domain", incoming),
                ("periodStart", "202607121000"),
                ("periodEnd", "202607121030"),
                ("securityToken", "invented-test-token&?"),
            ] {
                assert_eq!(q.get(k).map(|s| s.as_ref()), Some(v));
            }
        }
        assert!(requests[1].1 - requests[0].1 >= MIN_SPACING);
        let url = plan(SELECTION, Direction::AtoB, pair().window, &token().unwrap()).unwrap();
        assert_eq!(format!("{url:?}"), "[REDACTED]");
        assert_eq!(url.to_string(), "[REDACTED]");
    }
    #[test]
    fn strict_direction_sender_native_resolution_and_window() {
        let good = xml(Direction::AtoB, "doc-a");
        let text = String::from_utf8(good.clone()).unwrap();
        assert!(validate_direction(ROUTE, Direction::AtoB, pair().window, &good, now()).is_ok());
        assert!(matches!(
            validate_direction(ROUTE, Direction::BtoA, pair().window, &good, now()),
            Err(FetchError::InvalidResponse)
        ));
        for bad in [
            text.replace(SENDER, "10X1111111111111"),
            text.replace("invented-series-a", "unreviewed-series"),
            text.replace("PT15M", "PT30M"),
            text.replace("10:30Z", "10:15Z"),
            text.replace("A11", "A44"),
            text.replace(
                "<quantity>12.345</quantity>",
                "<quantity>12.345</quantity><quantity>1</quantity>",
            ),
        ] {
            assert!(matches!(
                validate_direction(ROUTE, Direction::AtoB, pair().window, bad.as_bytes(), now()),
                Err(FetchError::InvalidResponse)
            ));
        }
        for ns in ACK_NAMESPACES {
            assert!(matches!(
                validate_direction(
                    ROUTE,
                    Direction::AtoB,
                    pair().window,
                    &ack(ns, "999"),
                    now()
                ),
                Err(FetchError::NoData(Direction::AtoB))
            ));
        }
        assert!(matches!(
            validate_direction(
                ROUTE,
                Direction::AtoB,
                pair().window,
                &ack(ACK_NAMESPACES[0], "998"),
                now()
            ),
            Err(FetchError::InvalidResponse)
        ));
        assert!(matches!(
            validate_direction(
                ROUTE,
                Direction::AtoB,
                pair().window,
                &vec![0; MAX_PAGE_BYTES + 1],
                now()
            ),
            Err(FetchError::InvalidResponse)
        ));
    }
    #[tokio::test(start_paused = true)]
    async fn missing_reverse_returns_error_not_partial_pair_or_zero() {
        let fake = Fake::new(vec![
            Ok(xml(Direction::AtoB, "doc-a")),
            Ok(ack(ACK_NAMESPACES[0], "999")),
        ]);
        let result = run_pair(
            &fake,
            &Mutex::new(RateBudget::new()),
            &EntsoePilotRegistry { entries: &PILOTS },
            &Registry::new(&BOTH),
            pair(),
            token,
            now,
        )
        .await;
        assert!(matches!(result, Err(FetchError::NoData(Direction::BtoA))));
        assert_eq!(fake.requests.lock().unwrap().len(), 2);
    }
    #[tokio::test(start_paused = true)]
    async fn account_retry_after_prevents_immediate_next_request() {
        let fake = Fake::new(vec![Err(FetchError::Temporary {
            retry_after: Some(BANNED_RETRY),
        })]);
        let budget = Mutex::new(RateBudget::new());
        let routes = EntsoePilotRegistry { entries: &PILOTS };
        let rights = Registry::new(&BOTH);
        let reads = AtomicUsize::new(0);
        let read = || {
            reads.fetch_add(1, Ordering::Relaxed);
            token()
        };
        for _ in 0..2 {
            assert!(matches!(
                run_pair(&fake, &budget, &routes, &rights, pair(), &read, now).await,
                Err(FetchError::Temporary {
                    retry_after: Some(_)
                })
            ));
        }
        assert_eq!(fake.requests.lock().unwrap().len(), 1);
        assert_eq!(reads.load(Ordering::Relaxed), 1);
    }
    #[test]
    fn invalid_native_or_future_window_and_wrong_pilot_rejected() {
        let bad = Interval::new(t("2026-07-12T10:01:00Z"), t("2026-07-12T10:30:00Z")).unwrap();
        assert_eq!(
            validate_window(SELECTION, bad, now()),
            Err(FetchError::Window)
        );
        assert_eq!(
            validate_window(SELECTION, pair().window, t("2026-07-12T10:00:00Z")),
            Err(FetchError::Window)
        );
        assert!(matches!(
            EntsoePilotRegistry { entries: &PILOTS }.resolve(PilotSelection {
                border: PilotBorder::Se3Se4,
                resolution: NativeResolution::QuarterHour
            }),
            Err(FetchError::Unavailable)
        ));
    }
}
