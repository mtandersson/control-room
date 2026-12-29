//! Disconnected raw Elexon FUELINST named-link parser (#62).
//! FUELINST retains negative exports; the opinionated generation chart caps
//! those to zero. Do not mix the two, aggregate named links, or relabel this
//! as an independently measured reciprocal source (NESO operational metering).
use crate::domain::{Interval, Quality, Quantity};
use chrono::{DateTime, Datelike, NaiveDate, TimeDelta, TimeZone, Utc};
use chrono_tz::Europe::London;
use reqwest::Url;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashSet},
    fmt,
};
use thiserror::Error;

const BASE: &str = "https://data.elexon.co.uk/bmrs/api/v1/";
const NATIVE_SECONDS: i64 = 300;
const MAX_PUBLICATION_SECONDS: i64 = 3600;
const MAX_ROWS: usize = 256; // reject a cap-hit, even if superseded reports are present
pub const MAX_RESPONSE_BYTES: usize = super::flow::MAX_PAGE_BYTES;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Link {
    ElecLink,
    EastWest,
    Ifa,
    Greenlink,
    Ifa2,
    Moyle,
    BritNed,
    Nemo,
    NorthSeaLink,
    Viking,
}
impl Link {
    pub const ALL: [Self; 10] = [
        Self::ElecLink,
        Self::EastWest,
        Self::Ifa,
        Self::Greenlink,
        Self::Ifa2,
        Self::Moyle,
        Self::BritNed,
        Self::Nemo,
        Self::NorthSeaLink,
        Self::Viking,
    ];
    pub const fn code(self) -> &'static str {
        match self {
            Self::ElecLink => "INTELEC",
            Self::EastWest => "INTEW",
            Self::Ifa => "INTFR",
            Self::Greenlink => "INTGRNL",
            Self::Ifa2 => "INTIFA2",
            Self::Moyle => "INTIRL",
            Self::BritNed => "INTNED",
            Self::Nemo => "INTNEM",
            Self::NorthSeaLink => "INTNSL",
            Self::Viking => "INTVKL",
        }
    }
    const fn source_name(self) -> &'static str {
        match self {
            Self::ElecLink => "Eleclink (INTELEC)",
            Self::EastWest => "Ireland(East-West)",
            Self::Ifa => "France(IFA)",
            Self::Greenlink => "Ireland (Greenlink)",
            Self::Ifa2 => "IFA2 (INTIFA2)",
            Self::Moyle => "Northern Ireland(Moyle)",
            Self::BritNed => "Netherlands(BritNed)",
            Self::Nemo => "Belgium (Nemolink)",
            Self::NorthSeaLink => "North Sea Link (INTNSL)",
            Self::Viking => "Denmark (Viking link)",
        }
    }
    const fn source_area(self) -> &'static str {
        match self {
            Self::ElecLink | Self::Ifa | Self::Ifa2 => "FRANCE",
            Self::EastWest | Self::Greenlink | Self::Moyle => "IRELAND",
            Self::BritNed => "NETHERLANDS",
            Self::Nemo => "BELGIUM",
            Self::NorthSeaLink => "NORWAY2",
            Self::Viking => "DENMARK1",
        }
    }
    /// A named link to a provider-reported neighbour, never a complete border.
    pub fn series_id(self) -> String {
        format!("FUELINST:{}", self.code())
    }
    pub fn scope(self) -> String {
        format!("gb-named-link:{}:positive-import:300s", self.code())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Error)]
pub enum ElexonError {
    #[error("invalid Elexon request window or report time")]
    Time,
    #[error("invalid Elexon response schema")]
    Response,
    #[error("Elexon named-link reference changed")]
    Reference,
    #[error("Elexon response outside bounded size or range")]
    Limit,
    #[error("duplicate Elexon publication identity")]
    Duplicate,
    #[error("Elexon row has wrong dataset or link identity")]
    Identity,
    #[error("invalid Elexon measurement")]
    Quantity,
}
fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, ElexonError> {
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err(ElexonError::Limit);
    }
    serde_json::from_slice(bytes).map_err(|_| ElexonError::Response)
}
fn validate_window(window: Interval) -> Result<(), ElexonError> {
    if window.seconds() > MAX_PUBLICATION_SECONDS {
        Err(ElexonError::Limit)
    } else {
        Ok(())
    }
}

/// Fixed source request plan for a future reviewed, gated transport. No code
/// here performs network I/O; no grant is inferred from a URL or metadata.
/// `publication` is a half-open publication-time window (not delivery time).
/// The provider returns the right endpoint inclusively; validate then crop it.
#[derive(Clone, Copy)]
pub struct Query {
    link: Link,
    publication: Interval,
}
impl Query {
    pub const fn link(self) -> Link {
        self.link
    }
    pub const fn publication(self) -> Interval {
        self.publication
    }
    pub fn new(link: Link, publication: Interval) -> Result<Self, ElexonError> {
        validate_window(publication)?;
        Ok(Self { link, publication })
    }
    pub fn reference_url(self) -> Url {
        Url::parse(&format!("{BASE}reference/interconnectors/all")).expect("fixed reference URL")
    }
    pub fn records_url(self) -> Url {
        let mut u = Url::parse(&format!("{BASE}datasets/FUELINST")).expect("fixed FUELINST URL");
        u.query_pairs_mut()
            .append_pair("fuelType", self.link.code())
            .append_pair(
                "publishDateTimeFrom",
                &self
                    .publication
                    .start()
                    .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            )
            .append_pair(
                "publishDateTimeTo",
                &self
                    .publication
                    .end()
                    .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            )
            .append_pair("format", "json");
        u
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Reference {
    interconnector_id: String,
    interconnector_name: String,
    interconnector_bidding_zone: String,
}
/// Require the exact selected link ID, provider name and neighbour; unknown
/// additional reference IDs are not selected, and duplicate IDs fail closed.
pub fn validate_reference(link: Link, bytes: &[u8]) -> Result<(), ElexonError> {
    let rows: Vec<Reference> = decode(bytes)?;
    if rows.len() > 64 {
        return Err(ElexonError::Limit);
    }
    let mut ids = HashSet::new();
    let mut found = false;
    for r in &rows {
        if !ids.insert(&r.interconnector_id) {
            return Err(ElexonError::Reference);
        }
        if r.interconnector_id == link.code() {
            if r.interconnector_name != link.source_name()
                || r.interconnector_bidding_zone != link.source_area()
            {
                return Err(ElexonError::Reference);
            }
            found = true;
        }
    }
    found.then_some(()).ok_or(ElexonError::Reference)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    data: Vec<RawRow>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawRow {
    dataset: String,
    publish_time: DateTime<Utc>,
    start_time: DateTime<Utc>,
    settlement_date: NaiveDate,
    settlement_period: u32,
    fuel_type: String,
    #[serde(deserialize_with = "Option::deserialize")]
    generation: Option<i64>,
}
fn validate_settlement(
    start: DateTime<Utc>,
    date: NaiveDate,
    period: u32,
) -> Result<(), ElexonError> {
    if !(2015..=2100).contains(&start.year()) {
        return Err(ElexonError::Time);
    }
    let day = start.with_timezone(&London).date_naive();
    if date != day {
        return Err(ElexonError::Time);
    }
    let midnight = London
        .from_local_datetime(&day.and_hms_opt(0, 0, 0).unwrap())
        .single()
        .ok_or(ElexonError::Time)?
        .with_timezone(&Utc);
    let elapsed = (start - midnight).num_seconds();
    if elapsed < 0 || u32::try_from(elapsed / 1800 + 1).ok() != Some(period) {
        return Err(ElexonError::Time);
    }
    Ok(())
}
/// A five-minute average MW outturn on the named link, import-positive at GB.
/// Upstream publication timestamp is separate from delivery and local receipt.
/// Same delivery with a later publication can be a correction; never collapse
/// it to the last row in an unordered response. No border-domain Observation.
#[derive(Clone, Eq, PartialEq)]
pub struct Reading {
    pub link: Link,
    pub interval: Interval,
    pub published_at: DateTime<Utc>,
    pub quantity: Option<Quantity>,
    pub quality: Quality,
}
impl fmt::Debug for Reading {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Reading").finish_non_exhaustive()
    }
}
/// Empty/missing publication intervals are not zero and this parser makes no
/// completeness claim about coverage or the absence of future revisions.
pub struct Batch {
    pub link: Link,
    pub publication: Interval,
    pub first_seen: DateTime<Utc>,
    rows: Vec<Reading>,
}
impl Batch {
    pub fn rows(&self) -> &[Reading] {
        &self.rows
    }
    pub fn into_rows(self) -> Vec<Reading> {
        self.rows
    }
}
impl fmt::Debug for Batch {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Batch").finish_non_exhaustive()
    }
}

/// Pure bounded parser. Validate reference identity first; parse only exact raw
/// FUELINST selected rows. Caller-supplied receipt is trusted local knowledge
/// time, not an upstream clock, and a real caller must check rights separately
/// before retrieving, retaining or exposing these data. All production grants
/// remain absent; no source is activated by this function.
pub fn parse_batch(
    query: Query,
    first_seen: DateTime<Utc>,
    reference: &[u8],
    records: &[u8],
) -> Result<Batch, ElexonError> {
    validate_window(query.publication)?;
    if query.publication.end() > first_seen
        || !first_seen.timestamp_subsec_nanos().is_multiple_of(1000)
    {
        return Err(ElexonError::Time);
    }
    validate_reference(query.link, reference)?;
    let page: Page = decode(records)?;
    if page.data.len() >= MAX_ROWS {
        return Err(ElexonError::Limit);
    }
    let mut rows = BTreeMap::new();
    for row in page.data {
        if row.dataset != "FUELINST" || row.fuel_type != query.link.code() {
            return Err(ElexonError::Identity);
        }
        let start = row.start_time;
        let published = row.publish_time;
        let end = start
            .checked_add_signed(TimeDelta::seconds(NATIVE_SECONDS))
            .ok_or(ElexonError::Time)?;
        if start.timestamp_subsec_nanos() != 0
            || start.timestamp().rem_euclid(NATIVE_SECONDS) != 0
            || !published.timestamp_subsec_nanos().is_multiple_of(1000)
            || end > published
            || published > first_seen
            || published < query.publication.start()
            || published > query.publication.end()
        {
            return Err(ElexonError::Time);
        }
        validate_settlement(start, row.settlement_date, row.settlement_period)?;
        let quantity = row
            .generation
            .map(|mw| {
                if i32::try_from(mw).is_err() || mw.abs() > 10_000_000 {
                    return Err(ElexonError::Quantity);
                }
                mw.checked_mul(1000)
                    .map(Quantity::PowerMilliMw)
                    .ok_or(ElexonError::Quantity)
            })
            .transpose()?;
        let parsed = Reading {
            link: query.link,
            interval: Interval::new(start, end).map_err(|_| ElexonError::Time)?,
            published_at: published,
            quantity,
            quality: if quantity.is_some() {
                Quality::Preliminary
            } else {
                Quality::Missing
            },
        };
        if rows.insert((start, published), parsed).is_some() {
            return Err(ElexonError::Duplicate);
        }
    }
    // Include the left endpoint and omit the API's inclusive right endpoint
    // only after validating identity, shape and duplicate constraints there.
    Ok(Batch {
        link: query.link,
        publication: query.publication,
        first_seen,
        rows: rows
            .into_values()
            .filter(|r| r.published_at < query.publication.end())
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rights::{
        Operation, Registry, RightsKey, Viewer, physical_flow_ingest_registry,
        physical_flow_public_registry,
    };
    use serde_json::{Value, json};
    fn t(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }
    fn q(link: Link, start: &str, end: &str) -> Query {
        Query::new(link, Interval::new(t(start), t(end)).unwrap()).unwrap()
    }
    fn query(link: Link) -> Query {
        q(link, "2026-02-02T03:00:00Z", "2026-02-02T03:15:00Z")
    }
    fn ref_data() -> Value {
        json!(Link::ALL.iter().map(|link|json!({"interconnectorId":link.code(),"interconnectorName":link.source_name(),"interconnectorBiddingZone":link.source_area()})).collect::<Vec<_>>())
    }
    // Invented dates and values, no provider captures.
    fn row(link: Link, start: &str, publish: &str, date: &str, period: u32, value: Value) -> Value {
        json!({"dataset":"FUELINST","startTime":start,"publishTime":publish,"settlementDate":date,"settlementPeriod":period,"fuelType":link.code(),"generation":value})
    }
    fn sample(link: Link, value: Value) -> Value {
        row(
            link,
            "2026-02-02T02:55:00Z",
            "2026-02-02T03:00:00Z",
            "2026-02-02",
            6,
            value,
        )
    }
    fn bytes(v: Value) -> Vec<u8> {
        serde_json::to_vec(&v).unwrap()
    }
    fn parse(q: Query, rows: Vec<Value>) -> Result<Batch, ElexonError> {
        parse_batch(
            q,
            t("2026-12-29T23:00:00Z"),
            &bytes(ref_data()),
            &bytes(json!({"data":rows})),
        )
    }
    #[test]
    fn exact_ten_link_identity_values_and_denied_rights() {
        let mut keys = HashSet::new();
        for link in Link::ALL {
            assert!(keys.insert(link.series_id()));
            validate_reference(link, &bytes(ref_data())).unwrap();
            for value in [json!(-987654), json!(0), json!(5), Value::Null] {
                let b = parse(query(link), vec![sample(link, value.clone())]).unwrap();
                let r = &b.rows()[0];
                assert_eq!(r.link, link);
                assert_eq!(
                    r.quantity,
                    value.as_i64().map(|v| Quantity::PowerMilliMw(v * 1000))
                );
                assert_eq!(
                    r.quality,
                    if value.is_null() {
                        Quality::Missing
                    } else {
                        Quality::Preliminary
                    }
                );
                assert!(!format!("{b:?} {r:?}").contains("987654"));
            }
            let id = link.series_id();
            let scope = link.scope();
            let key = RightsKey {
                provider: "elexon",
                series: &id,
                scope: &scope,
            };
            for registry in [
                Registry::default(),
                physical_flow_ingest_registry(),
                physical_flow_public_registry(),
            ] {
                for op in [
                    Operation::Ingest,
                    Operation::Retain,
                    Operation::ReadApi,
                    Operation::Derive,
                ] {
                    assert!(
                        registry
                            .authorize(key, &Viewer::anonymous(), op, |_| ())
                            .is_err()
                    );
                }
            }
        }
    }
    #[test]
    fn fixed_publish_query_and_refuses_oversized_windows() {
        let link = Link::NorthSeaLink;
        let q = query(link);
        let url = q.records_url();
        assert_eq!(url.scheme(), "https");
        assert_eq!(url.host_str(), Some("data.elexon.co.uk"));
        assert_eq!(url.path(), "/bmrs/api/v1/datasets/FUELINST");
        let fields: BTreeMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(fields["fuelType"], "INTNSL");
        assert_eq!(fields["publishDateTimeFrom"], "2026-02-02T03:00:00Z");
        assert_eq!(fields["publishDateTimeTo"], "2026-02-02T03:15:00Z");
        assert_eq!(
            q.reference_url().path(),
            "/bmrs/api/v1/reference/interconnectors/all"
        );
        assert!(
            Query::new(
                link,
                Interval::new(t("2026-02-02T03:00:00Z"), t("2026-02-02T04:00:01Z")).unwrap()
            )
            .is_err()
        );
    }
    #[test]
    fn publication_is_not_delivery_and_revisions_stay_separate_crop_end() {
        let l = Link::Nemo;
        let old = sample(l, json!(11));
        let revised = row(
            l,
            "2026-02-02T02:55:00Z",
            "2026-02-02T03:09:00Z",
            "2026-02-02",
            6,
            json!(12),
        );
        let right = row(
            l,
            "2026-02-02T03:10:00Z",
            "2026-02-02T03:15:00Z",
            "2026-02-02",
            7,
            json!(13),
        );
        let b = parse(query(l), vec![right, revised, old]).unwrap();
        assert_eq!(b.rows().len(), 2);
        assert_eq!(b.rows()[0].interval, b.rows()[1].interval);
        assert!(b.rows()[0].published_at < b.rows()[1].published_at);
        assert_eq!(b.rows()[0].interval.start(), t("2026-02-02T02:55:00Z"));
        assert_eq!(b.rows()[1].published_at, t("2026-02-02T03:09:00Z"));
        assert_eq!(b.first_seen, t("2026-12-29T23:00:00Z"));
        assert!(parse(query(l), vec![]).unwrap().rows().is_empty());
    }
    #[test]
    fn london_repeated_hour_and_summer_midnight() {
        let l = Link::Nemo;
        let b = parse(
            q(l, "2026-10-25T00:00:00Z", "2026-10-25T01:00:00Z"),
            vec![row(
                l,
                "2026-10-25T00:00:00Z",
                "2026-10-25T00:05:00Z",
                "2026-10-25",
                3,
                json!(1),
            )],
        )
        .unwrap();
        assert_eq!(b.rows().len(), 1);
        let b = parse(
            q(l, "2026-10-25T01:00:00Z", "2026-10-25T02:00:00Z"),
            vec![row(
                l,
                "2026-10-25T01:00:00Z",
                "2026-10-25T01:05:00Z",
                "2026-10-25",
                5,
                json!(1),
            )],
        )
        .unwrap();
        assert_eq!(b.rows().len(), 1);
        assert!(
            parse(
                q(l, "2026-10-25T01:00:00Z", "2026-10-25T02:00:00Z"),
                vec![row(
                    l,
                    "2026-10-25T01:00:00Z",
                    "2026-10-25T01:05:00Z",
                    "2026-10-25",
                    3,
                    json!(1)
                )]
            )
            .is_err()
        );
        assert!(
            parse(
                q(l, "2026-06-02T23:00:00Z", "2026-06-02T23:20:00Z"),
                vec![row(
                    l,
                    "2026-06-02T23:00:00Z",
                    "2026-06-02T23:05:00Z",
                    "2026-06-03",
                    1,
                    json!(0)
                )]
            )
            .is_ok()
        );
    }
    #[test]
    fn spring_short_day_and_publication_clock_guard() {
        let l = Link::Nemo;
        let query = q(l, "2026-03-29T22:55:00Z", "2026-03-29T23:10:00Z");
        let final_period = row(
            l,
            "2026-03-29T22:55:00Z",
            "2026-03-29T23:00:00Z",
            "2026-03-29",
            46,
            json!(0),
        );
        assert_eq!(
            parse(query, vec![final_period.clone()])
                .unwrap()
                .rows()
                .len(),
            1
        );
        let mut wrong = final_period.clone();
        wrong["settlementPeriod"] = json!(48);
        assert_eq!(parse(query, vec![wrong]).unwrap_err(), ElexonError::Time);
        assert_eq!(
            parse_batch(
                query,
                t("2026-03-29T23:01:00Z"),
                &bytes(ref_data()),
                &bytes(json!({"data":[final_period]}))
            )
            .unwrap_err(),
            ElexonError::Time
        );
    }
    #[test]
    fn reject_other_link_aggregate_wrong_dataset_time_duplicate_and_missing_value() {
        let l = Link::Nemo;
        let good = sample(l, json!(45));
        for (field, value, error) in [
            ("fuelType", json!("INTFR"), ElexonError::Identity),
            ("dataset", json!("FUELHH"), ElexonError::Identity),
            ("settlementDate", json!("2026-02-01"), ElexonError::Time),
            ("settlementPeriod", json!(7), ElexonError::Time),
            (
                "startTime",
                json!("2026-02-02T02:55:01Z"),
                ElexonError::Time,
            ),
            (
                "publishTime",
                json!("2026-02-02T02:59:59Z"),
                ElexonError::Time,
            ),
            (
                "publishTime",
                json!("2026-02-02T03:15:01Z"),
                ElexonError::Time,
            ),
            ("generation", json!("1"), ElexonError::Response),
            ("generation", json!(i64::MAX), ElexonError::Quantity),
        ] {
            let mut b = good.clone();
            b[field] = value;
            assert_eq!(parse(query(l), vec![b]).unwrap_err(), error);
        }
        let mut missing = good.clone();
        missing.as_object_mut().unwrap().remove("generation");
        assert_eq!(
            parse(query(l), vec![missing]).unwrap_err(),
            ElexonError::Response
        );
        assert_eq!(
            parse(query(l), vec![good.clone(), good.clone()]).unwrap_err(),
            ElexonError::Duplicate
        );
        assert_eq!(
            parse(query(l), vec![good; MAX_ROWS]).unwrap_err(),
            ElexonError::Limit
        );
    }
    #[test]
    fn reference_identity_and_duplicate_validation_before_rows() {
        let l = Link::Nemo;
        let mut r = ref_data();
        let idx = Link::ALL.iter().position(|v| *v == l).unwrap();
        r[idx]["interconnectorBiddingZone"] = json!("OTHER");
        assert_eq!(
            validate_reference(l, &bytes(r)).unwrap_err(),
            ElexonError::Reference
        );
        let mut r = ref_data();
        let copy = r[idx].clone();
        r.as_array_mut().unwrap().push(copy);
        assert_eq!(
            validate_reference(l, &bytes(r)).unwrap_err(),
            ElexonError::Reference
        );
    }
}
