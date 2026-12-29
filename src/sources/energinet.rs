//! Energinet five-minute real-time SCADA measurements (preliminary, not settlement).
//! [Official field metadata](https://api.energidataservice.dk/meta/dataset/ElectricityProdex5MinRealtime)
//! defines positive ExchangeSweden as imports to Denmark. DK2 already includes the
//! Bornholm–SE4 exchange. Never add, subtract, or substitute the BornholmSE4 column.
use super::flow::{FlowError, ReadContext, Source, page, reconcile_window};
use crate::domain::{Observation, Quality};
use serde::Deserialize;
use std::num::NonZeroU32;

pub const DATASET: &str = "ElectricityProdex5MinRealtime";
pub const ENDPOINT: &str = "https://api.energidataservice.dk/dataset/ElectricityProdex5MinRealtime";
const SOURCE: Source = Source {
    provider: "energinet",
    series: "electricity-prodex-5-min-realtime-exchange-sweden",
    step: NonZeroU32::new(300).unwrap(),
    quality: Quality::Preliminary,
};

#[derive(Deserialize)]
struct Envelope {
    dataset: String,
    records: Vec<Row>,
}
#[derive(Deserialize)]
struct Row {
    #[serde(rename = "Minutes5UTC")]
    utc: String,
    #[serde(rename = "PriceArea")]
    area: String,
    #[serde(rename = "ExchangeSweden", deserialize_with = "Option::deserialize")]
    exchange_sweden: Option<f64>,
}

/// Read a DK2-scoped page only. Reject unexpected zones rather than treating an
/// accidental DK1 record as a DK2 observation. A missing row is not a zero flow.
/// This deliberately never deserializes BornholmSE4 or any price series.
pub fn parse_dk2_page(bytes: &[u8], ctx: &ReadContext) -> Result<Vec<Observation>, FlowError> {
    parse_dk2_page_limited(bytes, ctx, usize::MAX)
}
pub(super) fn parse_dk2_page_limited(
    bytes: &[u8],
    ctx: &ReadContext,
    cap: usize,
) -> Result<Vec<Observation>, FlowError> {
    let resp: Envelope = page(bytes)?;
    if resp.dataset != DATASET {
        return Err(FlowError::InvalidResponse);
    }
    if resp.records.len() >= cap {
        return Err(FlowError::OversizedPage);
    }
    resp.records
        .into_iter()
        .map(|r| {
            if r.area != "DK2" {
                return Err(FlowError::InvalidZone);
            }
            SOURCE.measurement(ctx, &r.utc, "SE4", "DK2", r.exchange_sweden)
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
            first_seen: DateTime::from_timestamp(1_800_000_000, 0).unwrap(),
            rights_version: Id::new("test-policy").unwrap(),
            origin: Origin::Synthetic,
        }
    }
    fn envelope(rows: Value) -> Vec<u8> {
        serde_json::to_vec(&json!({"dataset":DATASET,"records":rows})).unwrap()
    }
    fn row(area: &str, exchange: Value, bornholm: Value) -> Value {
        json!({"PriceArea":area,"Minutes5UTC":"2025-01-03T02:05:00","ExchangeSweden":exchange,"BornholmSE4":bornholm})
    }
    #[test]
    fn signed_imports_exports_and_fractional_noise() {
        for (raw, oriented) in [(12.500004, -12500), (-12.500004, 12500), (0.0, 0)] {
            let r = parse_dk2_page(
                &envelope(json!([row("DK2", json!(raw), json!(5.0))])),
                &ctx(),
            )
            .unwrap()
            .remove(0);
            assert_eq!(r.quantity, Some(Quantity::PowerMilliMw(oriented)));
            assert_eq!(r.quality, Quality::Preliminary);
            assert_eq!(r.series.resolution_seconds.get(), 300);
            assert!(r.provenance.published_at.is_none());
        }
    }
    #[test]
    fn bornholm_is_neither_addend_nor_fallback() {
        for b in [json!(1234.0), json!(-84.5), Value::Null] {
            let r = parse_dk2_page(&envelope(json!([row("DK2", Value::Null, b)])), &ctx())
                .unwrap()
                .remove(0);
            assert!(r.quantity.is_none());
            assert_eq!(r.quality, Quality::Missing);
        }
    }
    #[test]
    fn absence_and_outage_are_not_zero_or_success() {
        assert!(
            parse_dk2_page(&envelope(json!([])), &ctx())
                .unwrap()
                .is_empty()
        );
        for body in [
            b"upstream temporarily unavailable".as_slice(),
            br#"{"error":"unavailable"}"#,
            br#"{"dataset":"other","records":[]}"#,
        ] {
            assert!(parse_dk2_page(body, &ctx()).is_err());
        }
        let mut bad = row("DK2", json!(1), Value::Null);
        bad.as_object_mut().unwrap().remove("ExchangeSweden");
        assert!(parse_dk2_page(&envelope(json!([bad])), &ctx()).is_err());
        assert_eq!(
            parse_dk2_page(&envelope(json!([row("DK1", json!(2), json!(1))])), &ctx()).unwrap_err(),
            FlowError::InvalidZone
        );
    }
}
