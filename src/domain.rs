//! Canonical identities and quantities at the adapter/storage boundary.
//!
//! Delivery intervals are UTC, left-closed and right-open. Quantities use
//! signed thousandths of the named unit; the store never uses binary floats.
use chrono::{DateTime, Utc};
use std::fmt;
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DomainError {
    #[error("invalid identifier (expected 1–128 ASCII letters, numbers, '.', '_', ':' or '-')")]
    Identifier,
    #[error("invalid currency (expected three uppercase ASCII letters)")]
    Currency,
    #[error("invalid or imprecise UTC interval")]
    Interval,
    #[error("invalid border or flow direction")]
    Border,
    #[error("value cannot be represented in the opposite direction")]
    Overflow,
    #[error("metric, target, currency or quantity mismatch")]
    Metric,
    #[error("missing quality must have no quantity and other qualities require a quantity")]
    Missing,
    #[error("invalid provenance or upstream revision")]
    Provenance,
}

/// Non-secret public identifier. Use a provider's series code, never a request URL.
#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct Id(String);
impl Id {
    pub fn new(s: impl Into<String>) -> Result<Self, DomainError> {
        let s = s.into();
        if s.is_empty()
            || s.len() > 128
            || !s
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.:".contains(&c))
        {
            return Err(DomainError::Identifier);
        }
        Ok(Self(s))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Stable zone identity, not a country, current shape, or mutable provider alias.
#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct ZoneId(Id);
impl ZoneId {
    pub fn new(s: impl Into<String>) -> Result<Self, DomainError> {
        Id::new(s).map(Self)
    }
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct BorderId {
    a: ZoneId,
    b: ZoneId,
}
impl BorderId {
    pub fn new(x: ZoneId, y: ZoneId) -> Result<Self, DomainError> {
        match x.cmp(&y) {
            std::cmp::Ordering::Less => Ok(Self { a: x, b: y }),
            std::cmp::Ordering::Greater => Ok(Self { a: y, b: x }),
            std::cmp::Ordering::Equal => Err(DomainError::Border),
        }
    }
    pub fn a(&self) -> &ZoneId {
        &self.a
    }
    pub fn b(&self) -> &ZoneId {
        &self.b
    }
    /// Normalize a signed measurement in source direction `from → other`.
    /// Only for net measurements, never for a directional transfer capacity.
    pub fn orient(&self, from: &ZoneId, milli_mw: i64) -> Result<i64, DomainError> {
        if from == &self.a {
            Ok(milli_mw)
        } else if from == &self.b {
            milli_mw.checked_neg().ok_or(DomainError::Overflow)
        } else {
            Err(DomainError::Border)
        }
    }
}

/// One named electrical connection, not a zone-border total. The measurement
/// end is an endpoint, so two meters on the same connection remain distinct
/// (losses and sampling can differ). Callers orient quantities via the
/// canonical border; the measurement end never changes the sign convention.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct NamedLink {
    id: Id,
    border: BorderId,
    measurement_end: ZoneId,
}
impl NamedLink {
    pub fn new(id: Id, border: BorderId, measurement_end: ZoneId) -> Result<Self, DomainError> {
        if &measurement_end != border.a() && &measurement_end != border.b() {
            return Err(DomainError::Border);
        }
        Ok(Self {
            id,
            border,
            measurement_end,
        })
    }
    pub fn id(&self) -> &Id {
        &self.id
    }
    pub fn border(&self) -> &BorderId {
        &self.border
    }
    pub fn measurement_end(&self) -> &ZoneId {
        &self.measurement_end
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct Currency(String);
impl Currency {
    pub fn new(s: impl Into<String>) -> Result<Self, DomainError> {
        let s = s.into();
        if s.len() == 3 && s.bytes().all(|b| b.is_ascii_uppercase()) {
            Ok(Self(s))
        } else {
            Err(DomainError::Currency)
        }
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interval {
    start: DateTime<Utc>,
    end: DateTime<Utc>,
}
impl Interval {
    /// Electricity-market delivery boundaries must be whole UTC seconds.
    pub fn new(start: DateTime<Utc>, end: DateTime<Utc>) -> Result<Self, DomainError> {
        if end <= start || start.timestamp_subsec_nanos() != 0 || end.timestamp_subsec_nanos() != 0
        {
            return Err(DomainError::Interval);
        }
        Ok(Self { start, end })
    }
    pub fn start(self) -> DateTime<Utc> {
        self.start
    }
    pub fn end(self) -> DateTime<Utc> {
        self.end
    }
    pub fn seconds(self) -> i64 {
        (self.end - self.start).num_seconds()
    }
    pub fn contains(self, at: DateTime<Utc>) -> bool {
        self.start <= at && at < self.end
    }
    /// Native delivery windows and observations are aligned to the UTC grid,
    /// not merely of the right duration.
    pub fn is_aligned(self, resolution: std::num::NonZeroU32) -> bool {
        let seconds = i64::from(resolution.get());
        self.start.timestamp().rem_euclid(seconds) == 0
            && self.end.timestamp().rem_euclid(seconds) == 0
    }
}

/// Variant and geography are coupled to avoid persisting a price on a border,
/// a directionless capacity, or a physical reading as a commercial exchange.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Metric {
    ActualPhysicalFlow(BorderId),
    ActualNamedLinkFlow(NamedLink),
    ScheduledExchange(BorderId),
    TransferCapacity {
        border: BorderId,
        direction: Direction,
    },
    DayAheadPrice {
        zone: ZoneId,
        currency: Currency,
    },
    DeliveredEnergy(ZoneId),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    AtoB,
    BtoA,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Quantity {
    PowerMilliMw(i64),
    EnergyMilliMwh(i64),
    PriceMilliPerMwh(i64),
}
impl fmt::Debug for Quantity {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self {
            Self::PowerMilliMw(_) => "PowerMilliMw",
            Self::EnergyMilliMwh(_) => "EnergyMilliMwh",
            Self::PriceMilliPerMwh(_) => "PriceMilliPerMwh",
        };
        out.debug_tuple(kind).field(&"redacted").finish()
    }
}
impl Quantity {
    pub fn scaled(self) -> i64 {
        match self {
            Self::PowerMilliMw(x) | Self::EnergyMilliMwh(x) | Self::PriceMilliPerMwh(x) => x,
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SeriesKey {
    pub provider: Id,
    /// Stable source-series identity, not a direction-specific query URL.
    pub upstream_series: Id,
    pub metric: Metric,
    pub resolution_seconds: std::num::NonZeroU32,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Quality {
    Reported,
    Preliminary,
    Estimated,
    Corrected,
    Missing,
}
/// Staleness is a read-time assessment; a formerly fresh observation is not a correction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Origin {
    Provider,
    Synthetic,
}
#[derive(Clone, Eq, PartialEq)]
pub struct Provenance {
    pub origin: Origin,
    pub adapter_version: Id,
    pub rights_version: Id,
    /// Monotonic upstream revision when supplied (not a locally invented counter).
    pub source_revision: Option<u32>,
    pub published_at: Option<DateTime<Utc>>,
    pub first_seen: DateTime<Utc>,
}
impl fmt::Debug for Provenance {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Provenance").finish_non_exhaustive()
    }
}
#[derive(Clone, Eq, PartialEq)]
pub struct Observation {
    pub series: SeriesKey,
    pub interval: Interval,
    pub quantity: Option<Quantity>,
    pub quality: Quality,
    pub provenance: Provenance,
}
impl fmt::Debug for Observation {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Observation").finish_non_exhaustive()
    }
}
impl Observation {
    pub fn validate(&self) -> Result<(), DomainError> {
        if self.interval.seconds() != i64::from(self.series.resolution_seconds.get())
            || !self.interval.is_aligned(self.series.resolution_seconds)
        {
            return Err(DomainError::Interval);
        }
        if self.quantity.is_none() != (self.quality == Quality::Missing) {
            return Err(DomainError::Missing);
        }
        match (&self.series.metric, self.quantity) {
            (_, None)
            | (
                Metric::ActualPhysicalFlow(_)
                | Metric::ActualNamedLinkFlow(_)
                | Metric::ScheduledExchange(_),
                Some(Quantity::PowerMilliMw(_)),
            )
            | (Metric::DayAheadPrice { .. }, Some(Quantity::PriceMilliPerMwh(_)))
            | (Metric::DeliveredEnergy(_), Some(Quantity::EnergyMilliMwh(_))) => (),
            (Metric::TransferCapacity { .. }, Some(Quantity::PowerMilliMw(n))) if n >= 0 => (),
            _ => return Err(DomainError::Metric),
        }
        let p = &self.provenance;
        if !p.first_seen.timestamp_subsec_nanos().is_multiple_of(1000)
            || p.published_at
                .is_some_and(|t| !t.timestamp_subsec_nanos().is_multiple_of(1000))
        {
            return Err(DomainError::Provenance);
        }
        Ok(())
    }
}
