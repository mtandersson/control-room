//! Unactivated ENTSO-E physical-flow parser candidate. No I/O, access token,
//! persistence, public output or rights grant. Integration must check the
//! reviewed series and border in the rights registry before each operation.
//!
//! Official references (checked 2026-12-29):
//! - https://transparencyplatform.zendesk.com/hc/en-us/articles/17260622859412-Transparency-Platform-Help-page
//! - https://gitlab.entsoe.eu/transparency/xml-examples/-/blob/main/Transmission/Physical%20Flows%20%5B12.1.G%5D.xml
//! - https://transparencyplatform.zendesk.com/hc/en-us/articles/30262342482961-CurveType-A01-vs-CurveType-A03
//! - https://transparencyplatform.zendesk.com/hc/en-us/articles/30195539966865-Migration-of-Transparency-Platform-data-items-to-a-newer-technology
//! - https://transparencyplatform.zendesk.com/hc/en-us/articles/16583889683476-Physical-Flows-12-1-G
//! - https://transparencyplatform.zendesk.com/hc/en-us/articles/15885757676308-Area-List-with-Energy-Identification-Code-EIC
//! - https://transparencyplatform.zendesk.com/hc/en-us/article_attachments/40921869379729
//!
//! Dependency for integration: roxmltree 0.21, chrono 0.4. This candidate is
//! intentionally not wired into the production app. The fixture values below
//! are invented, not copied from the provider. The parser accepts an official
//! XSD 7:0 subset; unsupported schema or data are denied rather than guessed.

pub use crate::domain::Direction;
use crate::domain::{BorderId, Interval, Quantity, ZoneId};
use chrono::{DateTime, Duration, NaiveDateTime, Utc};
use roxmltree::{Document, Node, ParsingOptions};
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fmt,
};

const NS: &str = "urn:iec62325.351:tc57wg16:451-3:publicationdocument:7:0";
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_NODES: u32 = 120_000;
const MAX_ROWS: usize = 50_000;
const SE3: &str = "10Y1001A1001A46L";
const SE4: &str = "10Y1001A1001A47J";
const DK2: &str = "10YDK-2--------M";

/// Deliberately restricted structural allowlist, NOT a licence. The pilot has
/// only these two exact BZN borders. Moldova, Turkey, IFA, Nemo Link, unknown
/// zones, country/area aliases and individual connections cannot enter this
/// candidate through a caller-supplied arbitrary mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PilotBorder {
    Dk2Se4,
    Se3Se4,
}
impl PilotBorder {
    pub const fn zone_ids(self) -> (&'static str, &'static str) {
        match self {
            Self::Dk2Se4 => ("DK2", "SE4"),
            Self::Se3Se4 => ("SE3", "SE4"),
        }
    }
    pub const fn eics(self) -> (&'static str, &'static str) {
        match self {
            Self::Dk2Se4 => (DK2, SE4),
            Self::Se3Se4 => (SE3, SE4),
        }
    }
    pub fn border_id(self) -> Result<BorderId, ParseError> {
        let (a, b) = self.zone_ids();
        let zone = |z| ZoneId::new(z).map_err(|_| ParseError::UnknownOrExcludedBorder);
        BorderId::new(zone(a)?, zone(b)?).map_err(|_| ParseError::UnknownOrExcludedBorder)
    }
    fn direction(self, out: &str, incoming: &str) -> Result<Direction, ParseError> {
        let (a, b) = self.eics();
        match (out, incoming) {
            pair if pair == (a, b) => Ok(Direction::AtoB),
            pair if pair == (b, a) => Ok(Direction::BtoA),
            _ => Err(ParseError::UnknownOrExcludedBorder),
        }
    }
}
#[derive(Clone, PartialEq, Eq)]
pub struct DirectionalFlow {
    pub direction: Direction,
    pub interval: Interval,
    /// Original nonnegative directional MW magnitude, in milli-MW. Null is
    /// unavailable (not zero). Signed quantities are not accepted as directional.
    pub milli_mw: Option<i64>,
    pub series_id: String,
}
#[derive(Clone, PartialEq, Eq)]
pub struct FlowDocument {
    border: PilotBorder,
    document_id: String,
    revision: u32,
    created_at: DateTime<Utc>,
    sender: String,
    rows: Vec<DirectionalFlow>,
}
impl FlowDocument {
    pub fn border(&self) -> PilotBorder {
        self.border
    }
    pub fn document_id(&self) -> &str {
        &self.document_id
    }
    pub fn revision(&self) -> u32 {
        self.revision
    }
    /// Upstream document creation timestamp, not necessarily publication time.
    pub fn created_at(&self) -> DateTime<Utc> {
        self.created_at
    }
    /// Sender may be a platform aggregator, not the underlying data owner.
    pub fn sender(&self) -> &str {
        &self.sender
    }
    pub fn rows(&self) -> &[DirectionalFlow] {
        &self.rows
    }
}
#[derive(Clone, PartialEq, Eq)]
pub struct NetFlow {
    pub interval: Interval,
    /// Positive canonical zone A → B, negative B → A. If only one direction
    /// is known, this is null: a missing reverse is NOT implicitly zero.
    pub milli_mw: Option<i64>,
    pub a_to_b_milli_mw: Option<i64>,
    pub b_to_a_milli_mw: Option<i64>,
}
impl NetFlow {
    pub fn quantity(&self) -> Option<Quantity> {
        self.milli_mw.map(Quantity::PowerMilliMw)
    }
}
impl fmt::Debug for DirectionalFlow {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("DirectionalFlow").finish_non_exhaustive()
    }
}
impl fmt::Debug for FlowDocument {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("FlowDocument").finish_non_exhaustive()
    }
}
impl fmt::Debug for NetFlow {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("NetFlow").finish_non_exhaustive()
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    Oversize,
    InvalidXml,
    WrongDocument,
    InvalidStructure,
    UnsupportedSeries,
    UnknownOrExcludedBorder,
    InvalidTimestamp,
    UnsupportedResolution,
    InvalidPeriod,
    InvalidPosition,
    InvalidQuantity,
    ConflictingRows,
    IncompatiblePeriods,
    MixedBorders,
    IncompatibleProvenance,
}
impl fmt::Display for ParseError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never echo XML, upstream IDs, credentials or numeric observations.
        write!(out, "ENTSO-E physical flow: {self:?}")
    }
}
impl Error for ParseError {}

fn children<'a, 'input>(
    node: Node<'a, 'input>,
    name: &str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    let name = name.to_owned();
    node.children()
        .filter(move |child| child.has_tag_name((NS, name.as_str())))
}
fn optional<'a, 'input>(
    node: Node<'a, 'input>,
    name: &str,
) -> Result<Option<Node<'a, 'input>>, ParseError> {
    let mut found = children(node, name);
    let first = found.next();
    if found.next().is_some() {
        return Err(ParseError::InvalidStructure);
    }
    Ok(first)
}
fn required<'a, 'input>(
    node: Node<'a, 'input>,
    name: &str,
) -> Result<Node<'a, 'input>, ParseError> {
    optional(node, name)?.ok_or(ParseError::InvalidStructure)
}
fn text<'a, 'input>(node: Node<'a, 'input>) -> Result<&'a str, ParseError> {
    if node.children().any(|child| child.is_element()) {
        return Err(ParseError::InvalidStructure);
    }
    let mut values = node.children().filter_map(|child| {
        child
            .is_text()
            .then(|| child.text())
            .flatten()
            .map(str::trim)
            .filter(|v| !v.is_empty())
    });
    let value = values.next().ok_or(ParseError::InvalidStructure)?;
    if values.next().is_some() {
        return Err(ParseError::InvalidStructure);
    }
    Ok(value)
}
fn field<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Result<&'a str, ParseError> {
    text(required(node, name)?)
}
fn id<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Result<&'a str, ParseError> {
    let v = field(node, name)?;
    if v.len() > 128 || v.bytes().any(|byte| !byte.is_ascii_graphic()) {
        return Err(ParseError::InvalidStructure);
    }
    Ok(v)
}
fn eic<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Result<&'a str, ParseError> {
    let n = required(node, name)?;
    if n.attribute("codingScheme") != Some("A01") {
        return Err(ParseError::InvalidStructure);
    }
    let code = text(n)?;
    if code.len() != 16
        || !code
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(ParseError::InvalidStructure);
    }
    Ok(code)
}
fn only_children(node: Node<'_, '_>, names: &[&str]) -> Result<(), ParseError> {
    if node
        .children()
        .filter(Node::is_element)
        .any(|n| !names.contains(&n.tag_name().name()))
    {
        return Err(ParseError::UnsupportedSeries);
    }
    Ok(())
}
fn ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}
fn timestamp(s: &str) -> Result<DateTime<Utc>, ParseError> {
    // Official examples use UTC Z timestamps with and without seconds.
    let fmt = match s.len() {
        17 => "%Y-%m-%dT%H:%MZ",
        20 => "%Y-%m-%dT%H:%M:%SZ",
        _ => return Err(ParseError::InvalidTimestamp),
    };
    let parsed = NaiveDateTime::parse_from_str(s, fmt).map_err(|_| ParseError::InvalidTimestamp)?;
    // Chrono's leap-second representation is not a native whole-second market interval.
    if parsed.and_utc().timestamp_subsec_nanos() != 0 {
        return Err(ParseError::InvalidTimestamp);
    }
    Ok(parsed.and_utc())
}
fn bounds(node: Node<'_, '_>) -> Result<Interval, ParseError> {
    only_children(node, &["start", "end"])?;
    let start = timestamp(field(node, "start")?)?;
    let end = timestamp(field(node, "end")?)?;
    if end <= start {
        return Err(ParseError::InvalidPeriod);
    }
    Interval::new(start, end).map_err(|_| ParseError::InvalidPeriod)
}
fn resolution(s: &str) -> Result<u32, ParseError> {
    match s {
        "PT15M" => Ok(900),
        "PT30M" => Ok(1800),
        "PT60M" | "PT1H" => Ok(3600),
        _ => Err(ParseError::UnsupportedResolution),
    }
}
fn quantity(s: &str) -> Result<i64, ParseError> {
    let (a, b) = s.split_once('.').unwrap_or((s, ""));
    if !ascii_digits(a)
        || a.len() > 12
        || b.len() > 3
        || (!b.is_empty() && !ascii_digits(b))
        || s.ends_with('.')
    {
        return Err(ParseError::InvalidQuantity);
    }
    let integer = a.parse::<i64>().map_err(|_| ParseError::InvalidQuantity)?;
    let frac = if b.is_empty() {
        0
    } else {
        b.parse::<i64>().map_err(|_| ParseError::InvalidQuantity)? * 10i64.pow(3 - b.len() as u32)
    };
    integer
        .checked_mul(1000)
        .and_then(|v| v.checked_add(frac))
        .ok_or(ParseError::InvalidQuantity)
}

/// Parse a bounded XSD 7:0 physical-flow document for exactly one pilot border.
/// Pass the actual requested border, never a guess inferred from provider XML.
/// Both directions within that border are accepted: official examples include
/// two directions in one document. Out domain is origin; in domain destination.
/// The parser rejects unsupported series and wrong borders as a whole; no
/// partial records are published or persisted. An acknowledgement/no-data XML
/// is an error here; a future network layer must interpret it without logging
/// the source payload. No DTD/external entity expansion is allowed.
pub fn parse_physical_flows(xml: &[u8], border: PilotBorder) -> Result<FlowDocument, ParseError> {
    if xml.len() > MAX_BYTES {
        return Err(ParseError::Oversize);
    }
    let source = std::str::from_utf8(xml).map_err(|_| ParseError::InvalidXml)?;
    let doc = Document::parse_with_options(
        source,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: MAX_NODES,
            ..ParsingOptions::default()
        },
    )
    .map_err(|_| ParseError::InvalidXml)?;
    let root = doc.root_element();
    if !root.has_tag_name((NS, "Publication_MarketDocument"))
        || root
            .descendants()
            .filter(Node::is_element)
            .any(|n| n.tag_name().namespace() != Some(NS))
    {
        return Err(ParseError::WrongDocument);
    }
    if field(root, "type")? != "A11" || optional(root, "docStatus")?.is_some() {
        return Err(ParseError::WrongDocument);
    }
    if let Some(process) = optional(root, "process.processType")?
        && text(process)? != "A16"
    {
        return Err(ParseError::WrongDocument);
    }
    let document_id = id(root, "mRID")?.to_owned();
    let revision = field(root, "revisionNumber")?
        .parse::<u32>()
        .ok()
        .filter(|v| *v > 0)
        .ok_or(ParseError::InvalidStructure)?;
    let created_at = timestamp(field(root, "createdDateTime")?)?;
    let sender = eic(root, "sender_MarketParticipant.mRID")?.to_owned();
    let document_bounds = bounds(required(root, "period.timeInterval")?)?;
    let mut rows = Vec::new();
    let mut series_ids = BTreeSet::new();
    for series in children(root, "TimeSeries") {
        // Refuse unreviewed aggregation, another product or any interconnector/line identifiers.
        only_children(
            series,
            &[
                "mRID",
                "businessType",
                "in_Domain.mRID",
                "out_Domain.mRID",
                "quantity_Measure_Unit.name",
                "curveType",
                "Period",
            ],
        )?;
        if field(series, "businessType")? != "A66"
            || field(series, "quantity_Measure_Unit.name")? != "MAW"
        {
            return Err(ParseError::UnsupportedSeries);
        }
        let direction = border.direction(
            eic(series, "out_Domain.mRID")?,
            eic(series, "in_Domain.mRID")?,
        )?;
        let series_id = id(series, "mRID")?;
        if !series_ids.insert(series_id) {
            return Err(ParseError::ConflictingRows);
        }
        let block = match optional(series, "curveType")?.map(text).transpose()? {
            Some("A03") => true,
            Some("A01") | None => false,
            _ => return Err(ParseError::UnsupportedSeries),
        };
        let mut count = 0;
        for period in children(series, "Period") {
            count += 1;
            only_children(period, &["timeInterval", "resolution", "Point"])?;
            let time = bounds(required(period, "timeInterval")?)?;
            if time.start() < document_bounds.start() || time.end() > document_bounds.end() {
                return Err(ParseError::InvalidPeriod);
            }
            let seconds = i64::from(resolution(field(period, "resolution")?)?);
            let span = (time.end() - time.start()).num_seconds();
            if span % seconds != 0 || time.start().timestamp() % seconds != 0 {
                return Err(ParseError::InvalidPeriod);
            }
            let count = usize::try_from(span / seconds).map_err(|_| ParseError::Oversize)?;
            if count == 0 || count > MAX_ROWS - rows.len() {
                return Err(ParseError::Oversize);
            }
            let mut explicit = BTreeMap::new();
            for point in children(period, "Point") {
                only_children(point, &["position", "quantity"])?;
                let raw = field(point, "position")?;
                let position = raw
                    .parse::<usize>()
                    .ok()
                    .filter(|v| ascii_digits(raw) && (1..=count).contains(v))
                    .ok_or(ParseError::InvalidPosition)?;
                let value = optional(point, "quantity")?
                    .map(text)
                    .transpose()?
                    .map(quantity)
                    .transpose()?;
                if explicit.insert(position, value).is_some() {
                    return Err(ParseError::ConflictingRows);
                }
            }
            // A03 points are block start markers. Position 1 must be explicit.
            // Within a period, omitted positions retain the preceding block's
            // value; separate disjoint Periods represent time with no reading.
            if explicit.is_empty() || block && !explicit.contains_key(&1) {
                return Err(ParseError::InvalidPosition);
            }
            // Mixed explicit null and numeric A03 block values are ambiguous.
            // Accept an all-null period, but never guess a partial depublishing rule.
            if block
                && explicit.values().any(Option::is_none)
                && explicit.values().any(Option::is_some)
            {
                return Err(ParseError::InvalidQuantity);
            }
            let mut last = None;
            for position in 1..=count {
                let value = if block {
                    if let Some(value) = explicit.get(&position) {
                        last = *value;
                    }
                    last
                } else {
                    explicit.get(&position).copied().flatten()
                };
                // A01 should list every point; if malformed with a missing
                // position, preserve a null and never forward-fill it.
                let start = time.start() + Duration::seconds((position as i64 - 1) * seconds);
                let interval = Interval::new(start, start + Duration::seconds(seconds))
                    .map_err(|_| ParseError::InvalidPeriod)?;
                rows.push(DirectionalFlow {
                    direction,
                    interval,
                    milli_mw: value,
                    series_id: series_id.to_owned(),
                });
            }
        }
        if count == 0 {
            return Err(ParseError::InvalidPeriod);
        }
    }
    if rows.is_empty() {
        return Err(ParseError::InvalidStructure);
    }
    let parsed = FlowDocument {
        border,
        document_id,
        revision,
        created_at,
        sender,
        rows,
    };
    // Validate overlap and conflicting duplicate rows even before combining documents.
    canonical_net(std::slice::from_ref(&parsed))?;
    Ok(parsed)
}

/// Produce one canonical net value for each observed native interval. If both
/// directional magnitudes are present they are subtracted, never added or
/// counted as two arrows. Two positive directional magnitudes can coexist;
/// the official example represents both directions. Identical directional
/// duplicates are deduplicated; disagreeing duplicates/revisions require
/// explicit upstream reconciliation and are rejected. No time resampling,
/// zero fill, cross-period carry, or automatic choice of revision/publisher.
/// Missing pairs result in null; intervals absent from both directions are
/// absent from the result. Consumers must display gaps as unavailable.
/// All documents must have identical document ID, sender, creation time and revision as a
/// deliberately conservative preliminary compatibility rule. This is not a
/// publisher proof or a licence. Before deriving, retaining or publishing any
/// real result the adapter must independently reconcile eligible underlying
/// publisher/series and knowledge stamps for both directions and check both
/// directions' rights, including the derived operation.
/// Callers must retain docs/series IDs independently for provenance and use
/// `Quantity::PowerMilliMw` and canonical `BorderId` of the domain contract.
pub fn canonical_net(documents: &[FlowDocument]) -> Result<Vec<NetFlow>, ParseError> {
    let Some(first) = documents.first() else {
        return Ok(Vec::new());
    };
    if documents.iter().any(|d| d.border != first.border) {
        return Err(ParseError::MixedBorders);
    }
    if documents.iter().any(|d| {
        d.document_id != first.document_id
            || d.sender != first.sender
            || d.revision != first.revision
            || d.created_at != first.created_at
    }) {
        return Err(ParseError::IncompatibleProvenance);
    }
    type Reading<'a> = (Option<i64>, &'a str);
    let mut intervals = BTreeMap::<(DateTime<Utc>, DateTime<Utc>), [Option<Reading<'_>>; 2]>::new();
    let mut total = 0usize;
    for doc in documents {
        total = total
            .checked_add(doc.rows.len())
            .filter(|v| *v <= MAX_ROWS * 2)
            .ok_or(ParseError::Oversize)?;
        for row in &doc.rows {
            let values = intervals
                .entry((row.interval.start(), row.interval.end()))
                .or_default();
            let index = match row.direction {
                Direction::AtoB => 0,
                Direction::BtoA => 1,
            };
            let reading = (row.milli_mw, row.series_id.as_str());
            if values[index].is_some_and(|v| v != reading) {
                return Err(ParseError::ConflictingRows);
            }
            values[index] = Some(reading);
        }
    }
    let mut result = Vec::with_capacity(intervals.len());
    let mut previous_end = None;
    for ((start, end), [a, b]) in intervals {
        if previous_end.is_some_and(|last| last > start) {
            return Err(ParseError::IncompatiblePeriods);
        }
        previous_end = Some(end);
        let a = a.and_then(|(v, _)| v);
        let b = b.and_then(|(v, _)| v);
        let milli_mw = a.zip(b).and_then(|(a, b)| a.checked_sub(b));
        result.push(NetFlow {
            interval: Interval::new(start, end).map_err(|_| ParseError::InvalidPeriod)?,
            milli_mw,
            a_to_b_milli_mw: a,
            b_to_a_milli_mw: b,
        });
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    const START: &str = "2026-07-12T10:00Z";
    const END: &str = "2026-07-12T11:00Z";
    fn xml(series: &str) -> String {
        format!(
            r#"<Publication_MarketDocument xmlns="{NS}"><mRID>invented-document</mRID><revisionNumber>2</revisionNumber><type>A11</type><sender_MarketParticipant.mRID codingScheme="A01">10X0000000000000</sender_MarketParticipant.mRID><createdDateTime>2026-07-12T12:00:15Z</createdDateTime><period.timeInterval><start>{START}</start><end>{END}</end></period.timeInterval>{series}</Publication_MarketDocument>"#
        )
    }
    fn series(id: &str, out: &str, in_: &str, curve: &str, periods: &str) -> String {
        format!(
            r#"<TimeSeries><mRID>{id}</mRID><businessType>A66</businessType><in_Domain.mRID codingScheme="A01">{in_}</in_Domain.mRID><out_Domain.mRID codingScheme="A01">{out}</out_Domain.mRID><quantity_Measure_Unit.name>MAW</quantity_Measure_Unit.name><curveType>{curve}</curveType>{periods}</TimeSeries>"#
        )
    }
    fn period(start: &str, end: &str, res: &str, points: &str) -> String {
        format!(
            "<Period><timeInterval><start>{start}</start><end>{end}</end></timeInterval><resolution>{res}</resolution>{points}</Period>"
        )
    }
    fn point(p: usize, v: Option<&str>) -> String {
        format!(
            "<Point><position>{p}</position>{}</Point>",
            v.map(|q| format!("<quantity>{q}</quantity>"))
                .unwrap_or_default()
        )
    }
    fn direction_doc(out: &str, in_: &str, curve: &str, periods: &str) -> FlowDocument {
        parse_physical_flows(
            xml(&series("invented-series", out, in_, curve, periods)).as_bytes(),
            PilotBorder::Dk2Se4,
        )
        .unwrap()
    }
    #[test]
    fn a03_blocks_negative_net_and_reciprocal_dedup() {
        let forward = period(
            START,
            END,
            "PT15M",
            &(point(1, Some("12.345")) + &point(3, Some("0"))),
        );
        let backward = period(
            START,
            END,
            "PT15M",
            &(point(1, Some("3")) + &point(3, Some("40.1"))),
        );
        let f = direction_doc(DK2, SE4, "A03", &forward);
        let b = direction_doc(SE4, DK2, "A03", &backward);
        let result = canonical_net(&[f.clone(), b.clone(), f]).unwrap();
        assert_eq!(
            result.iter().map(|r| r.milli_mw).collect::<Vec<_>>(),
            [Some(9345), Some(9345), Some(-40100), Some(-40100)]
        );
        assert_eq!(result[0].interval.seconds(), 900);
        assert_eq!(b.revision(), 2);
        assert_eq!(b.border().border_id().unwrap().a().as_str(), "DK2");
        assert_eq!(result[0].quantity(), Some(Quantity::PowerMilliMw(9345)));
        assert_eq!(format!("{b:?}"), "FlowDocument { .. }");
        assert_eq!(format!("{:?}", b.rows()[0]), "DirectionalFlow { .. }");
        assert_eq!(format!("{:?}", result[0]), "NetFlow { .. }");
        assert_eq!(b.rows()[0].direction, Direction::BtoA);
    }
    #[test]
    fn a01_sparse_never_forward_fills_and_pair_missing_not_zero() {
        let f = direction_doc(
            DK2,
            SE4,
            "A01",
            &period(
                START,
                END,
                "PT15M",
                &(point(1, Some("7")) + &point(3, None) + &point(4, Some("0"))),
            ),
        );
        let b = direction_doc(
            SE4,
            DK2,
            "A03",
            &period(START, END, "PT15M", &point(1, Some("0"))),
        );
        assert_eq!(
            f.rows().iter().map(|r| r.milli_mw).collect::<Vec<_>>(),
            [Some(7000), None, None, Some(0)]
        );
        assert!(
            canonical_net(std::slice::from_ref(&f))
                .unwrap()
                .iter()
                .all(|r| r.milli_mw.is_none())
        );
        assert_eq!(
            canonical_net(&[f, b])
                .unwrap()
                .iter()
                .map(|r| r.milli_mw)
                .collect::<Vec<_>>(),
            [Some(7000), None, None, Some(0)]
        );
    }
    #[test]
    fn disjoint_periods_and_unpublished_block_are_gaps() {
        let p = period(START, "2026-07-12T10:15Z", "PT15M", &point(1, Some("7")))
            + &period(
                "2026-07-12T10:30Z",
                "2026-07-12T10:45Z",
                "PT15M",
                &point(1, None),
            )
            + &period("2026-07-12T10:45Z", END, "PT15M", &point(1, Some("4")));
        let f = direction_doc(DK2, SE4, "A03", &p);
        assert_eq!(f.rows().len(), 3);
        assert_eq!(
            f.rows()[1].interval.start(),
            timestamp("2026-07-12T10:30Z").unwrap()
        );
        assert_eq!(f.rows()[1].milli_mw, None);
        let mixed = period(
            START,
            END,
            "PT15M",
            &(point(1, None) + &point(2, Some("4"))),
        );
        assert_eq!(
            parse_physical_flows(
                xml(&series("id", DK2, SE4, "A03", &mixed)).as_bytes(),
                PilotBorder::Dk2Se4
            ),
            Err(ParseError::InvalidQuantity)
        );
    }
    #[test]
    fn incompatible_granularity_and_conflicting_revisions_rejected() {
        let f = direction_doc(
            DK2,
            SE4,
            "A03",
            &period(START, END, "PT60M", &point(1, Some("7"))),
        );
        let b = direction_doc(
            SE4,
            DK2,
            "A03",
            &period(START, END, "PT30M", &point(1, Some("4"))),
        );
        assert_eq!(
            canonical_net(&[f.clone(), b]),
            Err(ParseError::IncompatiblePeriods)
        );
        let correction = direction_doc(
            DK2,
            SE4,
            "A03",
            &period(START, END, "PT60M", &point(1, Some("8"))),
        );
        assert_eq!(
            canonical_net(&[f, correction]),
            Err(ParseError::ConflictingRows)
        );
    }
    #[test]
    fn incompatible_directional_provenance_is_not_netted() {
        let p = period(START, END, "PT60M", &point(1, Some("1")));
        let f = direction_doc(DK2, SE4, "A03", &p);
        let b = direction_doc(SE4, DK2, "A03", &p);
        let mut wrong = b.clone();
        wrong.document_id = "other-doc".to_owned();
        assert_eq!(
            canonical_net(&[f.clone(), wrong]),
            Err(ParseError::IncompatibleProvenance)
        );
        let mut wrong = f.clone();
        wrong.rows[0].series_id = "other-stream".to_owned();
        assert_eq!(
            canonical_net(&[f.clone(), wrong]),
            Err(ParseError::ConflictingRows)
        );
        let mut wrong = b.clone();
        wrong.sender = "10X1111111111111".to_owned();
        assert_eq!(
            canonical_net(&[f.clone(), wrong]),
            Err(ParseError::IncompatibleProvenance)
        );
        let mut wrong = b.clone();
        wrong.revision += 1;
        assert_eq!(
            canonical_net(&[f.clone(), wrong]),
            Err(ParseError::IncompatibleProvenance)
        );
        let mut wrong = b;
        wrong.created_at += Duration::seconds(1);
        assert_eq!(
            canonical_net(&[f, wrong]),
            Err(ParseError::IncompatibleProvenance)
        );
    }
    #[test]
    fn allowlist_unknown_excluded_and_wrong_pair() {
        let p = period(START, END, "PT60M", &point(1, Some("1")));
        for out in [
            "10Y1001A1001A990",
            "10YTR-TEIAS----W",
            "10Y1001C--00098F",
            "10YBE----------2",
            SE3,
        ] {
            assert_eq!(
                parse_physical_flows(
                    xml(&series("id", out, SE4, "A03", &p)).as_bytes(),
                    PilotBorder::Dk2Se4
                ),
                Err(ParseError::UnknownOrExcludedBorder)
            );
        }
        let s = series("id", SE3, SE4, "A03", &p);
        assert_eq!(
            parse_physical_flows(xml(&s).as_bytes(), PilotBorder::Se3Se4)
                .unwrap()
                .border()
                .zone_ids(),
            ("SE3", "SE4")
        );
    }
    #[test]
    fn strict_product_namespace_line_ids_and_xml_safety() {
        let p = period(START, END, "PT60M", &point(1, Some("42")));
        let s = series("id", DK2, SE4, "A03", &p);
        let base = xml(&s);
        for (invalid,err) in [(base.replace("A11","A44"),ParseError::WrongDocument),(base.replace("A66","A62"),ParseError::UnsupportedSeries),(base.replace("MAW","MWH"),ParseError::UnsupportedSeries),(base.replace(NS,"urn:untrusted"),ParseError::WrongDocument),(base.replace("</TimeSeries>","<connectingLine_RegisteredResource.mRID>secret</connectingLine_RegisteredResource.mRID></TimeSeries>"),ParseError::UnsupportedSeries),(format!("<!DOCTYPE root [<!ENTITY x SYSTEM 'file:///etc/passwd'>]>{base}"),ParseError::InvalidXml)] {
            assert_eq!(parse_physical_flows(invalid.as_bytes(),PilotBorder::Dk2Se4),Err(err));
        }
        assert_eq!(
            parse_physical_flows(&vec![0; MAX_BYTES + 1], PilotBorder::Dk2Se4),
            Err(ParseError::Oversize)
        );
    }
    #[test]
    fn malformed_time_position_value_and_overlap() {
        let p = period(START, END, "PT15M", &point(1, Some("42")));
        let s = series("id", DK2, SE4, "A03", &p);
        let base = xml(&s);
        for (invalid, err) in [
            (
                base.replace("PT15M", "P1D"),
                ParseError::UnsupportedResolution,
            ),
            (
                base.replace("<position>1", "<position>2"),
                ParseError::InvalidPosition,
            ),
            (
                base.replace("<position>1", "<position>5"),
                ParseError::InvalidPosition,
            ),
            (base.replace("42", "-2"), ParseError::InvalidQuantity),
            (
                base.replace("A11", "A11<!--split-->A44"),
                ParseError::InvalidStructure,
            ),
            (base.replace("42", "0.0001"), ParseError::InvalidQuantity),
            (
                base.replace("10:00Z", "10:00+01:00"),
                ParseError::InvalidTimestamp,
            ),
            (
                base.replace("</Period>", &format!("{}</Period>", point(1, Some("42")))),
                ParseError::ConflictingRows,
            ),
        ] {
            assert_eq!(
                parse_physical_flows(invalid.as_bytes(), PilotBorder::Dk2Se4),
                Err(err)
            );
        }
    }
}
