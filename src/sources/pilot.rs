//! Optional, read-only pilot imports. No scheduler is enabled by default.
//! Every network request is planned for one provider, exact metric, and verified border.
pub use super::pilot_spec::Pilot;
use super::{
    energinet,
    flow::{FlowError, MAX_PAGE_BYTES, ReadContext},
    svk,
};
use crate::domain::{Id, Interval, Origin};
use crate::store::{Checkpoint, Store};
use chrono::{DateTime, LocalResult, NaiveDateTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Europe::Copenhagen;
use reqwest::{Client, StatusCode, Url};
use serde_json::json;
use std::{
    future::Future,
    time::{Duration, SystemTime},
};
use thiserror::Error;

/// Keep the public pilot purpose identical to the store's cursor purpose.
pub use crate::store::ProviderPurpose as Purpose;

/// All upstream errors are opaque, including bodies, source values and URLs.
#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum ImportError {
    #[error("the provider operation is not authorised or local storage is unavailable")]
    Unavailable,
    #[error("the window is invalid, too large or not complete")]
    Window,
    #[error("provider data do not conform to the verified schema or query")]
    InvalidPage,
    #[error("a scheduled window is missing native delivery periods")]
    Incomplete,
    #[error("there are no published readings in this window")]
    Empty,
    #[error("upstream is temporarily unavailable")]
    Temporary { retry_after: Option<Duration> },
    #[error("upstream rejected the request")]
    Rejected,
}
impl From<FlowError> for ImportError {
    fn from(_: FlowError) -> Self {
        Self::InvalidPage
    }
}

impl Pilot {
    /// Checkpoint names are per border, so importing DK2 cannot skip SE3 history.
    pub fn stream(self, purpose: Purpose) -> Id {
        let s = self.spec();
        let prefix = match purpose {
            Purpose::OneOff => "manual",
            Purpose::Scheduled => "scheduled",
        };
        Id::new(format!("{prefix}-{}-{}", s.a, s.b)).unwrap()
    }
    pub async fn checkpoint(
        self,
        store: &Store,
        purpose: Purpose,
    ) -> Result<Option<DateTime<Utc>>, ImportError> {
        let key = self.key();
        store
            .provider_checkpoint(
                &key.provider,
                &self.stream(purpose),
                purpose,
                std::slice::from_ref(&key),
            )
            .await
            .map_err(|_| ImportError::Unavailable)
    }
}

/// Internal to keep URL origins fixed; the application cannot pass a URL or credentials.
struct PageRequest {
    url: Url,
    rows_cap: usize,
    permitted_interval: Interval,
}
fn url(raw: &str) -> Url {
    Url::parse(raw).expect("static public URL")
}

/// On fall-back, `02:xx` can refer to two UTC instants. Widen only ambiguous local
/// bounds to an unambiguous time, then crop on provider UTC fields. A UTC instant
/// never maps to a non-existent civil time; shifts that skip an hour are harmless.
fn unambiguous_local(utc: DateTime<Utc>, step: TimeDelta) -> Result<NaiveDateTime, ImportError> {
    let mut t = utc.with_timezone(&Copenhagen).naive_local();
    for _ in 0..=3 {
        if matches!(Copenhagen.from_local_datetime(&t), LocalResult::Single(_)) {
            return Ok(t);
        }
        t = t.checked_add_signed(step).ok_or(ImportError::Window)?;
    }
    Err(ImportError::Window)
}

impl Pilot {
    /// Reject invalid historical requests before opening a database or making
    /// a provider request. The transport repeats this at the point of use.
    pub fn validate_window(self, interval: Interval) -> Result<(), ImportError> {
        if interval.end() > Utc::now() {
            return Err(ImportError::Window);
        }
        validate_shape(self, interval)
    }
}

fn validate_shape(pilot: Pilot, interval: Interval) -> Result<(), ImportError> {
    let seconds = i64::from(pilot.spec().seconds);
    if interval.seconds() > 86400
        || [interval.start(), interval.end()]
            .iter()
            .any(|t| t.timestamp().rem_euclid(seconds) != 0)
    {
        return Err(ImportError::Window);
    }
    Ok(())
}

fn plan(pilot: Pilot, interval: Interval) -> Result<PageRequest, ImportError> {
    validate_shape(pilot, interval)?;
    let spec = pilot.spec();
    let (a, b) = (spec.a, spec.b);
    let seconds = i64::from(spec.seconds);
    let len = interval.seconds();
    if pilot == Pilot::EnerginetDk2Se4 {
        let mut u = url(energinet::ENDPOINT);
        let start = unambiguous_local(interval.start(), TimeDelta::hours(-1))?;
        let end = unambiguous_local(interval.end(), TimeDelta::hours(1))?;
        // At most a day + 3h fall-back padding; a conservative sentinel detects truncation.
        let cap = (len / seconds + 48 + 1) as usize;
        u.query_pairs_mut()
            .append_pair("start", &start.format("%Y-%m-%dT%H:%M").to_string())
            .append_pair("end", &end.format("%Y-%m-%dT%H:%M").to_string())
            .append_pair("filter", r#"{"PriceArea":["DK2"]}"#)
            .append_pair("columns", "Minutes5UTC,PriceArea,ExchangeSweden")
            .append_pair("sort", "Minutes5UTC ASC")
            .append_pair("limit", &cap.to_string());
        let bound = |t| {
            Copenhagen
                .from_local_datetime(&t)
                .single()
                .map(|s| s.with_timezone(&Utc))
                .ok_or(ImportError::Window)
        };
        let permitted_interval =
            Interval::new(bound(start)?, bound(end)?).map_err(|_| ImportError::Window)?;
        return Ok(PageRequest {
            url: u,
            rows_cap: cap,
            permitted_interval,
        });
    }
    // Both endpoints lists identify *only this one pair*; do not broaden to all
    // borders. Matching the discrete UTC starts avoids provider-local dates and
    // CKAN SQL strings. A single day is 96 native periods.
    let starts: Vec<_> = (0..len / seconds)
        .map(|i| {
            (interval.start() + TimeDelta::seconds(i * seconds))
                .format("%Y-%m-%dT%H:%M:%S")
                .to_string()
        })
        .collect();
    let filter = json!({"start_time_utc":starts,"from_bidding_zone":[a,b],"to_bidding_zone":[a,b]});
    let cap = (2 * len / seconds + 1) as usize;
    let mut u = url(svk::DATASTORE);
    u.query_pairs_mut()
        .append_pair("resource_id", svk::RESOURCE_ID)
        .append_pair("filters", &filter.to_string())
        .append_pair(
            "fields",
            "start_time_utc,from_bidding_zone,to_bidding_zone,power,power_unit",
        )
        .append_pair("include_total", "false")
        .append_pair("limit", &cap.to_string());
    Ok(PageRequest {
        url: u,
        rows_cap: cap,
        permitted_interval: interval,
    })
}

trait GetPage {
    fn get(
        &self,
        request: &PageRequest,
    ) -> impl Future<Output = Result<Vec<u8>, ImportError>> + Send;
}
/// Reuse one client with fixed deadlines, no redirects and bounded response bytes.
pub struct PilotClient(Client);
impl PilotClient {
    pub fn new() -> Result<Self, ImportError> {
        let client = Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(20))
            .user_agent("Control-Room/0.1 (public electricity data)")
            .build()
            .map_err(|_| ImportError::Unavailable)?;
        Ok(Self(client))
    }
    /// Imports a single completed window; successful checkpoint and rows commit atomically.
    /// No app route, automatic poll or provider credentials are involved.
    pub async fn import(
        &self,
        store: &Store,
        pilot: Pilot,
        purpose: Purpose,
        interval: Interval,
    ) -> Result<usize, ImportError> {
        run(self, store, pilot, purpose, interval).await
    }
}
fn retry_after(value: Option<&reqwest::header::HeaderValue>) -> Option<Duration> {
    let s = value?.to_str().ok()?;
    s.parse::<u64>().ok().map(Duration::from_secs).or_else(|| {
        httpdate::parse_http_date(s)
            .ok()
            .map(|t| t.duration_since(SystemTime::now()).unwrap_or_default())
    })
}
impl GetPage for PilotClient {
    async fn get(&self, req: &PageRequest) -> Result<Vec<u8>, ImportError> {
        let mut response = self
            .0
            .get(req.url.clone())
            .send()
            .await
            .map_err(|_| ImportError::Temporary { retry_after: None })?;
        let status = response.status();
        if status == StatusCode::TOO_MANY_REQUESTS
            || status == StatusCode::REQUEST_TIMEOUT
            || status.is_server_error()
        {
            return Err(ImportError::Temporary {
                retry_after: retry_after(response.headers().get(reqwest::header::RETRY_AFTER)),
            });
        }
        if status != StatusCode::OK {
            return Err(ImportError::Rejected);
        }
        if response
            .content_length()
            .is_some_and(|n| n > MAX_PAGE_BYTES as u64)
        {
            return Err(ImportError::InvalidPage);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| ImportError::Temporary { retry_after: None })?
        {
            if chunk.len() > MAX_PAGE_BYTES - body.len() {
                return Err(ImportError::InvalidPage);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }
}
async fn run(
    transport: &impl GetPage,
    store: &Store,
    pilot: Pilot,
    purpose: Purpose,
    interval: Interval,
) -> Result<usize, ImportError> {
    pilot.validate_window(interval)?;
    let req = plan(pilot, interval)?;
    let key = pilot.key();
    let keys = std::slice::from_ref(&key);
    store
        .authorize_import(&key.provider, keys)
        .map_err(|_| ImportError::Unavailable)?;
    let body = transport.get(&req).await?;
    if body.len() > MAX_PAGE_BYTES {
        return Err(ImportError::InvalidPage);
    }
    let ctx = ReadContext {
        first_seen: DateTime::from_timestamp_micros(Utc::now().timestamp_micros())
            .ok_or(ImportError::Window)?,
        rights_version: Id::new(crate::rights::PHYSICAL_FLOW_RIGHTS_VERSION).unwrap(),
        origin: Origin::Provider,
    };
    // Count raw rows, not deduplicated observations: a saturated page might be incomplete.
    let mut rows = match pilot {
        Pilot::EnerginetDk2Se4 => energinet::parse_dk2_page_limited(&body, &ctx, req.rows_cap)?,
        _ => svk::parse_page_limited(&body, &ctx, req.rows_cap)?,
    };
    if rows
        .iter()
        .any(|o| o.series != key || !req.permitted_interval.contains(o.interval.start()))
    {
        return Err(ImportError::InvalidPage);
    }
    rows.retain(|o| interval.contains(o.interval.start()));
    let documented = if purpose == Purpose::Scheduled {
        // A successful scoped response can acknowledge only the exact reviewed
        // provider omission. Unknown holes (including a failed tail) still
        // block the entire scheduled transaction.
        crate::documented_gaps::dispositions_for_window(&key, interval, &rows).map_err(|_| {
            if rows.is_empty() {
                ImportError::Empty
            } else {
                ImportError::Incomplete
            }
        })?
    } else {
        if rows.is_empty() {
            return Err(ImportError::Empty);
        }
        Vec::new()
    };
    let checkpoint = Checkpoint {
        provider: key.provider.clone(),
        stream: pilot.stream(purpose),
        origin: Origin::Provider,
        through: interval.end(),
    };
    store
        .ingest_provider_window_with_gaps(&checkpoint, purpose, keys, interval, &rows, &documented)
        .await
        .map_err(|_| ImportError::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rights::{AudiencePolicy, Credit, Permissions, Registry, ReviewedGrant, RightsKey};
    use std::sync::atomic::{AtomicUsize, Ordering};
    fn utc(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }
    fn iv(a: &str, b: &str) -> Interval {
        Interval::new(utc(a), utc(b)).unwrap()
    }
    const TEST: ReviewedGrant = ReviewedGrant {
        key: RightsKey {
            provider: "energinet",
            series: "electricity-prodex-5-min-realtime-exchange-sweden",
            scope: "physical-flow|DK2|SE4|300s",
        },
        permissions: Permissions {
            ingest: true,
            retain: true,
            display: false,
            export: false,
            derive: false,
        },
        audience: AudiencePolicy::Public,
        credit: Credit {
            attribution: "Test provider: invented fixture only",
            source: "https://example.org/test-source",
            terms: "https://example.org/test-terms",
        },
        evidence: "https://example.org/test-only",
        reviewed_at: 0,
        review_expires_at: 4_102_444_800,
    };
    static GRANTS: [ReviewedGrant; 1] = [TEST];
    struct Fake(Vec<u8>, AtomicUsize);
    impl GetPage for Fake {
        async fn get(&self, _: &PageRequest) -> Result<Vec<u8>, ImportError> {
            self.1.fetch_add(1, Ordering::Relaxed);
            Ok(self.0.clone())
        }
    }
    fn sample(records: serde_json::Value) -> Fake {
        Fake(
            serde_json::to_vec(&json!({"dataset":energinet::DATASET,"records":records})).unwrap(),
            AtomicUsize::new(0),
        )
    }
    fn row(t: &str, v: f64) -> serde_json::Value {
        json!({"Minutes5UTC":t,"PriceArea":"DK2","ExchangeSweden":v})
    }

    #[tokio::test]
    async fn matching_grant_in_read_only_store_denies_before_mock_transport() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("reader.sqlite");
        Store::open(&path).await.unwrap().close().await;
        let reader = Store::open_read_only_with_registry(&path, Registry::new(&GRANTS))
            .await
            .unwrap();
        let pilot = Pilot::EnerginetDk2Se4;
        let key = pilot.key();
        // The exact grant still permits internal read-only checkpoint access.
        assert!(
            reader
                .authorize_fetch(&key.provider, std::slice::from_ref(&key))
                .is_ok()
        );
        assert!(matches!(
            reader.authorize_import(&key.provider, std::slice::from_ref(&key)),
            Err(crate::store::StoreError::ReadOnly)
        ));
        assert_eq!(
            pilot.checkpoint(&reader, Purpose::OneOff).await.unwrap(),
            None
        );
        let fake = sample(json!([row("2025-01-03T11:00:00", 1.0)]));
        assert_eq!(
            run(
                &fake,
                &reader,
                pilot,
                Purpose::OneOff,
                iv("2025-01-03T11:00:00Z", "2025-01-03T11:05:00Z")
            )
            .await,
            Err(ImportError::Unavailable)
        );
        assert_eq!(fake.1.load(Ordering::Relaxed), 0);
        reader.close().await;
    }

    #[tokio::test]
    async fn only_successful_scoped_documented_empty_window_advances() {
        let d = tempfile::tempdir().unwrap();
        let db = Store::open_with_registry(d.path().join("store.sqlite"), Registry::new(&GRANTS))
            .await
            .unwrap();
        let p = Pilot::EnerginetDk2Se4;
        let known = iv("2026-10-25T00:00:00Z", "2026-10-25T01:00:00Z");
        let empty = sample(json!([]));
        assert_eq!(run(&empty, &db, p, Purpose::Scheduled, known).await, Ok(0));
        assert_eq!(
            p.checkpoint(&db, Purpose::Scheduled).await.unwrap(),
            Some(known.end())
        );
        let extended = iv("2026-10-25T00:00:00Z", "2026-10-25T01:05:00Z");
        assert_eq!(
            run(&empty, &db, p, Purpose::Scheduled, extended).await,
            Err(ImportError::Empty)
        );
        assert_eq!(
            p.checkpoint(&db, Purpose::Scheduled).await.unwrap(),
            Some(known.end())
        );
        assert_eq!(
            run(&empty, &db, p, Purpose::OneOff, known).await,
            Err(ImportError::Empty)
        );
        assert_eq!(p.checkpoint(&db, Purpose::OneOff).await.unwrap(), None);
    }

    #[test]
    fn exact_svk_filters_and_window_limits() {
        let q = plan(
            Pilot::SvkSe3Se4,
            iv("2025-01-03T11:00:00Z", "2025-01-03T11:30:00Z"),
        )
        .unwrap();
        assert_eq!(q.url.domain(), Some("data.svk.se"));
        assert_eq!(q.rows_cap, 5);
        let (_, v) = q.url.query_pairs().find(|(k, _)| k == "filters").unwrap();
        let f: serde_json::Value = serde_json::from_str(&v).unwrap();
        assert_eq!(
            f["start_time_utc"],
            json!(["2025-01-03T11:00:00", "2025-01-03T11:15:00"])
        );
        assert_eq!(f["from_bidding_zone"], json!(["SE3", "SE4"]));
        assert_eq!(f["to_bidding_zone"], f["from_bidding_zone"]);
        assert!(
            plan(
                Pilot::SvkSe3Se4,
                iv("2025-01-03T11:01:00Z", "2025-01-03T11:15:00Z")
            )
            .is_err()
        );
        assert!(
            plan(
                Pilot::EnerginetDk2Se4,
                iv("2025-01-03T11:00:00Z", "2025-01-04T11:05:00Z")
            )
            .is_err()
        );
    }
    #[test]
    fn dk_fallback_and_spring_resolve_with_utc_bounds() {
        for (a, b, from, to) in [
            (
                "2025-10-26T00:15:00Z",
                "2025-10-26T01:15:00Z",
                "2025-10-26T01:15",
                "2025-10-26T03:15",
            ),
            (
                "2025-03-30T00:55:00Z",
                "2025-03-30T01:05:00Z",
                "2025-03-30T01:55",
                "2025-03-30T03:05",
            ),
            (
                "2025-05-01T04:05:00Z",
                "2025-05-01T04:10:00Z",
                "2025-05-01T06:05",
                "2025-05-01T06:10",
            ),
        ] {
            let d = iv(a, b);
            let q = plan(Pilot::EnerginetDk2Se4, d).unwrap();
            let pairs = q
                .url
                .query_pairs()
                .collect::<std::collections::HashMap<_, _>>();
            assert_eq!(pairs["start"], from);
            assert_eq!(pairs["end"], to);
            assert!(
                q.permitted_interval.start() <= d.start() && q.permitted_interval.end() >= d.end()
            );
            assert_eq!(pairs["columns"], "Minutes5UTC,PriceArea,ExchangeSweden");
        }
    }
    #[tokio::test]
    async fn denied_before_transport_and_commit_is_atomic() {
        let dir = tempfile::tempdir().unwrap();
        let closed = Store::open(dir.path().join("closed.db")).await.unwrap();
        let d = iv("2025-01-03T11:00:00Z", "2025-01-03T11:15:00Z");
        let p = Pilot::EnerginetDk2Se4;
        let f = sample(json!([row("2025-01-03T11:05:00", -1.0)]));
        assert_eq!(
            run(&f, &closed, p, Purpose::OneOff, d).await,
            Err(ImportError::Unavailable)
        );
        assert_eq!(f.1.load(Ordering::Relaxed), 0);
        let open = Store::open_with_registry(dir.path().join("open.db"), Registry::new(&GRANTS))
            .await
            .unwrap();
        let duplicate = row("2025-01-03T11:05:00", 1.0);
        let full = sample(serde_json::Value::Array(vec![
            duplicate;
            plan(p, d).unwrap().rows_cap
        ]));
        assert_eq!(
            run(&full, &open, p, Purpose::OneOff, d).await,
            Err(ImportError::InvalidPage)
        );
        assert!(
            p.checkpoint(&open, Purpose::OneOff)
                .await
                .unwrap()
                .is_none()
        );
        let unrelated = sample(json!([
            row("2025-01-03T11:05:00", 1.0),
            row("2025-01-03T14:00:00", 2.0)
        ]));
        assert_eq!(
            run(&unrelated, &open, p, Purpose::OneOff, d).await,
            Err(ImportError::InvalidPage)
        );
        assert_eq!(p.checkpoint(&open, Purpose::OneOff).await.unwrap(), None);
        assert_eq!(
            run(&sample(json!([])), &open, p, Purpose::OneOff, d).await,
            Err(ImportError::Empty)
        );
        assert_eq!(p.checkpoint(&open, Purpose::OneOff).await.unwrap(), None);
        assert_eq!(run(&f, &open, p, Purpose::OneOff, d).await, Ok(1));
        assert_eq!(run(&f, &open, p, Purpose::OneOff, d).await, Ok(0));
        assert_eq!(
            p.checkpoint(&open, Purpose::OneOff).await.unwrap(),
            Some(d.end())
        );
        // The one-off result is allowed to be sparse, but cannot move the scheduled cursor.
        for times in [
            vec!["2025-01-03T11:00:00", "2025-01-03T11:05:00"], // missing tail
            vec!["2025-01-03T11:00:00", "2025-01-03T11:10:00"], // interior hole
        ] {
            let partial = sample(serde_json::Value::Array(
                times.into_iter().map(|t| row(t, 0.0)).collect(),
            ));
            assert_eq!(
                run(&partial, &open, p, Purpose::Scheduled, d).await,
                Err(ImportError::Incomplete)
            );
            assert_eq!(p.checkpoint(&open, Purpose::Scheduled).await.unwrap(), None);
        }
        let mut missing = row("2025-01-03T11:10:00", 0.0);
        missing["ExchangeSweden"] = serde_json::Value::Null;
        let complete = sample(json!([
            row("2025-01-03T11:00:00", 0.0),
            row("2025-01-03T11:05:00", -1.0),
            missing
        ]));
        assert_eq!(run(&complete, &open, p, Purpose::Scheduled, d).await, Ok(2));
        assert_eq!(
            p.checkpoint(&open, Purpose::Scheduled).await.unwrap(),
            Some(d.end())
        );
    }
}
