//! Generated, intentionally artificial demo observations. No upstream data.
use chrono::{DateTime, Duration, TimeZone, Utc};
use serde::Serialize;

pub(crate) const MODE: &str = "demo";
pub(crate) const SOURCE: &str = "synthetic";
pub(crate) const INTERVAL_SECONDS: i64 = 900;
mod catalog;
pub(crate) use catalog::{BORDERS, ZONES};

#[derive(Clone, Copy, Serialize)]
pub(crate) struct Zone {
    pub id: &'static str,
    pub label: &'static str,
    pub longitude: f64,
    pub latitude: f64,
    pub demo_price_available: bool,
}

#[derive(Clone, Copy, Serialize)]
pub(crate) struct Border {
    pub id: &'static str,
    pub a: &'static str,
    pub b: &'static str,
}

#[derive(Clone, Copy, Serialize)]
pub(crate) struct Reading {
    pub value: Option<f64>,
    pub unit: &'static str,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub source: &'static str,
    pub quality: &'static str,
}

#[derive(Clone, Copy)]
pub(crate) enum Metric {
    Price(usize),
    PhysicalFlow(usize),
}

impl Metric {
    pub fn from_series_id(id: &str) -> Option<Self> {
        let (kind, target) = id.split_once(':')?;
        match kind {
            "price" => ZONES
                .iter()
                .position(|zone| zone.id == target)
                .map(Self::Price),
            "flow" => BORDERS
                .iter()
                .position(|border| border.id == target)
                .map(Self::PhysicalFlow),
            _ => None,
        }
    }

    pub fn reading(self, at: DateTime<Utc>) -> Reading {
        let start = floor_interval(at);
        let end = start + Duration::seconds(INTERVAL_SECONDS);
        let slot = (start - demo_origin()).num_seconds() / INTERVAL_SECONDS;
        let (value, unit) = match self {
            Self::Price(index) => (
                (ZONES[index].demo_price_available && (-6 * 96..192).contains(&slot)).then(|| {
                    // Invented regional and daily patterns, not price-derived data. Preserve pilot samples.
                    if index < 3 {
                        ((slot * 7 + index as i64 * 19).rem_euclid(97) - 12) as f64
                    } else {
                        let regional = (index as i64 * 43).rem_euclid(141) - 20;
                        let day = slot.div_euclid(96);
                        let hour = slot.rem_euclid(96);
                        let daily =
                            25.0 * ((hour as f64 - 28.0) * std::f64::consts::TAU / 96.0).cos();
                        let noise = (slot * 17 + index as i64 * 13 + day * 7).rem_euclid(19) - 9;
                        (regional as f64 + daily + noise as f64).round()
                    }
                }),
                "EUR/MWh",
            ),
            Self::PhysicalFlow(index) => (
                (-6 * 96..=144).contains(&slot).then(|| {
                    // Positive means canonical A -> B. Includes reversals and zero.
                    ((slot + index as i64 * 6).rem_euclid(17) - 8) as f64 * 125.0
                }),
                "MW",
            ),
        };
        Reading {
            value,
            unit,
            start,
            end,
            source: SOURCE,
            quality: if value.is_some() {
                "synthetic"
            } else {
                "missing"
            },
        }
    }
}

fn demo_origin() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 14, 0, 0, 0)
        .single()
        .expect("fixed valid date")
}

pub(crate) fn reference_time() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 15, 12, 0, 0)
        .single()
        .expect("fixed valid date")
}

pub(crate) fn floor_interval(at: DateTime<Utc>) -> DateTime<Utc> {
    let seconds = at.timestamp().div_euclid(INTERVAL_SECONDS) * INTERVAL_SECONDS;
    DateTime::from_timestamp(seconds, 0).expect("validated query date")
}
