//! Svenska kraftnät quarter-hour physical flows. These data are published daily, not live.
//! [Dataset](https://data.svk.se/dataset/net_cross_border_physical_flows).
use super::flow::{FlowError, ReadContext, Source, page, reconcile_window};
use crate::domain::{Observation, Quality};
use serde::Deserialize;
use std::num::NonZeroU32;

pub const RESOURCE_ID: &str = "4aa94b88-9f42-4f0a-a6a8-8e47aadc782a";
pub const DATASTORE: &str = "https://data.svk.se/api/3/action/datastore_search";
const SOURCE: Source = Source {
    provider: "svk",
    series: "net-cross-border-physical-flows",
    step: NonZeroU32::new(900).unwrap(),
    quality: Quality::Reported,
};

#[derive(Deserialize)]
struct Envelope {
    success: bool,
    result: Option<Page>,
}
#[derive(Deserialize)]
struct Page {
    resource_id: String,
    records: Vec<Row>,
}
#[derive(Deserialize)]
struct Row {
    from_bidding_zone: String,
    to_bidding_zone: String,
    start_time_utc: String,
    power_unit: String,
    #[serde(deserialize_with = "Option::deserialize")]
    power: Option<f64>,
}

/// Normalize a bounded CKAN page. An absent row means unknown (could be zero or an
/// unreported observation). Null is an explicit gap, while numeric zero is a reading.
/// The CKAN request must select the native columns, including power (even if null).
pub fn parse_page(bytes: &[u8], ctx: &ReadContext) -> Result<Vec<Observation>, FlowError> {
    parse_page_limited(bytes, ctx, usize::MAX)
}
pub(super) fn parse_page_limited(
    bytes: &[u8],
    ctx: &ReadContext,
    cap: usize,
) -> Result<Vec<Observation>, FlowError> {
    let resp: Envelope = page(bytes)?;
    if !resp.success {
        return Err(FlowError::ProviderRejected);
    }
    let page = resp
        .result
        .filter(|p| p.resource_id == RESOURCE_ID)
        .ok_or(FlowError::InvalidResponse)?;
    if page.records.len() >= cap {
        return Err(FlowError::OversizedPage);
    }
    page.records
        .into_iter()
        .map(|r| {
            // Only the two pilot borders have reviewed provider-to-domain mappings.
            // Fetch in both directions. An unfiltered unrelated border is a caller error,
            // not permission to promote an arbitrary source code to a canonical zone.
            if !matches!(
                (r.from_bidding_zone.as_str(), r.to_bidding_zone.as_str()),
                ("SE3", "SE4") | ("SE4", "SE3") | ("DK2", "SE4") | ("SE4", "DK2")
            ) {
                return Err(FlowError::InvalidZone);
            }
            if r.power_unit != "MW" {
                return Err(FlowError::InvalidUnit);
            }
            if r.power.is_some_and(|x| x < 0.0) {
                return Err(FlowError::InvalidPower);
            }
            SOURCE.measurement(
                ctx,
                &r.start_time_utc,
                &r.from_bidding_zone,
                &r.to_bidding_zone,
                r.power,
            )
        })
        .collect::<Result<Vec<_>, FlowError>>()
        .and_then(reconcile_window)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Id, Origin, Quantity};
    use chrono::DateTime;
    use serde_json::{Value, json};

    fn ctx() -> ReadContext {
        ReadContext {
            first_seen: DateTime::from_timestamp(1_736_035_200, 0).unwrap(),
            rights_version: Id::new("test-policy").unwrap(),
            origin: Origin::Synthetic,
        }
    }
    fn envelope(rows: Value) -> Vec<u8> {
        serde_json::to_vec(
            &json!({"success":true,"result":{"resource_id":RESOURCE_ID,"records":rows}}),
        )
        .unwrap()
    }
    fn row(a: &str, b: &str, v: Value) -> Value {
        json!({"start_time_utc":"2025-01-03T02:15:00","from_bidding_zone":a,"to_bidding_zone":b,"power_unit":"MW","power":v})
    }
    #[test]
    fn quarter_hour_both_directions() {
        for (from, to, expected) in [("SE3", "SE4", 12500), ("SE4", "SE3", -12500)] {
            let r = parse_page(&envelope(json!([row(from, to, json!(12.5))])), &ctx())
                .unwrap()
                .remove(0);
            assert_eq!(r.quantity, Some(Quantity::PowerMilliMw(expected)));
            assert_eq!(r.series.resolution_seconds.get(), 900);
            assert_eq!(r.quality, Quality::Reported);
            assert!(r.provenance.published_at.is_none());
        }
    }
    #[test]
    fn absent_null_and_zero_are_distinct() {
        assert!(parse_page(&envelope(json!([])), &ctx()).unwrap().is_empty());
        for (p, expected) in [
            (Value::Null, None),
            (json!(0.0), Some(Quantity::PowerMilliMw(0))),
        ] {
            let r = parse_page(&envelope(json!([row("SE3", "SE4", p)])), &ctx())
                .unwrap()
                .remove(0);
            assert_eq!(r.quantity, expected);
            assert_eq!(
                r.quality,
                if expected.is_some() {
                    Quality::Reported
                } else {
                    Quality::Missing
                }
            );
        }
    }
    #[test]
    fn invalid_page_does_not_yield_partial_data() {
        let good = row("SE3", "SE4", json!(10.0));
        for (key, v) in [
            ("power_unit", json!("GW")),
            ("power", json!(-1)),
            ("power", json!(1e80)),
            ("start_time_utc", json!("2025-01-03T02:14:00")),
        ] {
            let mut bad = good.clone();
            bad[key] = v;
            assert!(parse_page(&envelope(json!([good, bad])), &ctx()).is_err());
        }
        let mut bad = good.clone();
        bad.as_object_mut().unwrap().remove("power");
        assert!(parse_page(&envelope(json!([bad])), &ctx()).is_err());
        assert_eq!(
            parse_page(br#"{"success":false}"#, &ctx()).unwrap_err(),
            FlowError::ProviderRejected
        );
    }

    #[test]
    fn unknown_mapping_fails_closed() {
        assert_eq!(
            parse_page(&envelope(json!([row("SE-4", "DK2", json!(10))])), &ctx()).unwrap_err(),
            FlowError::InvalidZone
        );
    }
    #[test]
    fn conflicting_same_interval_is_not_a_revision() {
        let fwd = row("SE3", "SE4", json!(10));
        let rev = row("SE4", "SE3", json!(10));
        assert_eq!(
            parse_page(&envelope(json!([fwd, rev])), &ctx()).unwrap_err(),
            FlowError::ConflictingObservation
        );
        let same = json!([row("SE4", "SE3", json!(0)), row("SE3", "SE4", json!(0))]);
        assert_eq!(parse_page(&envelope(same), &ctx()).unwrap().len(), 1);
    }
    #[tokio::test]
    async fn overlapping_reimport_is_idempotent_and_can_correct() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::store::Store::open(dir.path().join("test.sqlite"))
            .await
            .unwrap();
        let reading =
            |mw| parse_page(&envelope(json!([row("SE3", "SE4", json!(mw))])), &ctx()).unwrap();
        let first = reading(10);
        let checkpoint = crate::store::Checkpoint {
            provider: first[0].series.provider.clone(),
            origin: Origin::Synthetic,
            stream: Id::new("svk-history").unwrap(),
            through: first[0].interval.end(),
        };
        assert_eq!(db.ingest(&checkpoint, &first).await.unwrap(), 1);
        assert_eq!(db.ingest(&checkpoint, &first).await.unwrap(), 0);
        let mut correction = reading(12);
        correction[0].provenance.first_seen += chrono::TimeDelta::seconds(1);
        assert_eq!(db.ingest(&checkpoint, &correction).await.unwrap(), 1);
        let latest = db
            .at(&first[0].series, first[0].interval.start(), None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            latest.observation.quantity,
            Some(Quantity::PowerMilliMw(12_000))
        );
        assert_eq!(latest.observation.series.provider.as_str(), "synthetic:svk");
        db.close().await;
    }
}
