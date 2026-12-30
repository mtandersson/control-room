//! Rights decisions for provider data, independently of API credentials.
//!
//! The registry is server-owned. Register exact, reviewed **upstream** series (not
//! the name of an aggregator) and a canonical zone/border. Do not select policies
//! from a client-supplied source name. A registry with no reviewed entries denies
//! every operation. Demo observations must be generated separately, never obtained
//! by changing the provenance label on a real observation.
//!
//! Check `authorize` before fetching, persisting, reading cached output, or building
//! a response, including alternate formats. Findings are scoped to a single access;
//! do not cache permits. Raw JSON used by a browser is still machine-readable.
//! Logs/health/errors should use fixed status categories, not payloads, response
//! bodies, headers, upstream errors or URLs. A public code licence is not a data licence.

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

mod confidential;
mod neso;
mod physical_flows;
pub(crate) mod private_live;
mod scope;
pub use confidential::{Confidential, RuntimeSecretError};
pub use neso::{
    NESO_RIGHTS_VERSION, neso_named_link_collect_registry, neso_named_link_ingest_registry,
    neso_named_link_read_registry,
};
pub use physical_flows::{
    PHYSICAL_FLOW_RIGHTS_VERSION, physical_flow_ingest_registry, physical_flow_public_registry,
};
pub use private_live::{PRIVATE_LIVE_EUROPE_SCOPE, PRIVATE_LIVE_SCOPE, private_live_registry};
pub use scope::series_scope;

/// IDs from the trusted adapter or stored series. No wildcards or fallbacks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RightsKey<'a> {
    pub provider: &'a str,
    pub series: &'a str,
    pub scope: &'a str,
}

/// Exposure that a terms review explicitly covers. A restricted cohort is not
/// interchangeable with all authenticated accounts (or everyone on the LAN).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AudiencePolicy {
    Public,
    Restricted(&'static str),
}

/// Server-side audience, not deserializable from a request. There is deliberately
/// no authenticated principal constructor until a real authentication layer exists.
/// The test module exercises the contract using an already-verified cohort.
#[derive(Default)]
pub struct Viewer<'a>(Option<&'a str>);

impl Viewer<'_> {
    pub fn anonymous() -> Self {
        Self::default()
    }

    fn qualifies(&self, policy: AudiencePolicy) -> bool {
        match policy {
            AudiencePolicy::Public => true,
            AudiencePolicy::Restricted(cohort) => !cohort.is_empty() && self.0 == Some(cohort),
        }
    }
}

/// Per-series capabilities. Omitting a capability is always denial, never inheritance.
#[derive(Default, Clone, Copy)]
pub struct Permissions {
    pub ingest: bool,
    pub retain: bool,
    pub display: bool,
    pub export: bool,
    pub derive: bool,
}

/// For one row use the operation matching the actual destination. For a derived
/// multi-source result, check **every** input under `Derivative*` before aggregation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Operation {
    Ingest,
    Retain,
    Display,
    /// A snapshot or a query for raw values (including browser-facing JSON).
    ReadApi,
    Export,
    Derive,
    DerivativeDisplay,
    DerivativeApi,
}

impl Permissions {
    fn allows(self, operation: Operation) -> bool {
        match operation {
            Operation::Ingest => self.ingest,
            Operation::Retain => self.retain,
            Operation::Display => self.display,
            Operation::ReadApi => self.display && self.export,
            Operation::Export => self.export,
            Operation::Derive => self.derive,
            Operation::DerivativeDisplay => self.display && self.derive,
            Operation::DerivativeApi => self.display && self.export && self.derive,
        }
    }
}

/// Information reviewed as safe for publication, never derived from provider
/// responses. Supply the published licence/terms and any required attribution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Credit {
    pub attribution: &'static str,
    pub terms: &'static str,
    pub source: &'static str,
}

/// A dated terms review, not the timestamp of an observation. Epoch **seconds**;
/// review validity is half-open. An expired review requires an explicit renewal.
pub struct ReviewedGrant {
    pub key: RightsKey<'static>,
    pub audience: AudiencePolicy,
    pub permissions: Permissions,
    pub credit: Credit,
    /// A source-specific terms record, kept server-side (e.g. a licence review ID).
    pub evidence: &'static str,
    pub reviewed_at: i64,
    pub review_expires_at: i64,
}

/// Deliberately opaque outward result: unknown, restricted and expired need not
/// reveal whether a particular series exists or what its most recent value is.
#[derive(Debug, PartialEq, Eq)]
pub struct Unavailable;

/// Exactly one applicable policy row per `(key, audience)`. Fail closed on an
/// ambiguous matching policy rather than merging permissions or choosing by order.
#[derive(Default, Clone, Copy)]
pub struct Registry<'a> {
    entries: &'a [ReviewedGrant],
    additional_entries: &'a [ReviewedGrant],
}

impl<'a> Registry<'a> {
    /// Accept only server-reviewed policies; never turn untrusted feed metadata or
    /// environment flags into a `ReviewedGrant`. The baseline contains no real grants.
    pub fn new(entries: &'a [ReviewedGrant]) -> Self {
        Self {
            entries,
            additional_entries: &[],
        }
    }

    /// Combine two server-owned exact policy catalogs without broadening
    /// any entry, allocating, or treating duplicate policy keys as unioned
    /// permissions. Intentionally only a single pair; no nested composition.
    pub(crate) fn pair(self, other: Self) -> Result<Self, Unavailable> {
        if !self.additional_entries.is_empty() || !other.additional_entries.is_empty() {
            return Err(Unavailable);
        }
        Ok(Self {
            entries: self.entries,
            additional_entries: other.entries,
        })
    }

    /// Evaluate against **current** wall time, never historical delivery/as-of time.
    /// `load` runs only on success: place payload reads AND metadata generation inside.
    pub fn authorize<T>(
        &self,
        key: RightsKey<'_>,
        viewer: &Viewer<'_>,
        operation: Operation,
        load: impl FnOnce(Credit) -> T,
    ) -> Result<T, Unavailable> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| Unavailable)?;
        let now = i64::try_from(now.as_secs()).map_err(|_| Unavailable)?;
        self.authorize_at(key, viewer, operation, now, load)
    }

    fn authorize_at<T>(
        &self,
        key: RightsKey<'_>,
        viewer: &Viewer<'_>,
        operation: Operation,
        now: i64,
        load: impl FnOnce(Credit) -> T,
    ) -> Result<T, Unavailable> {
        if [key.provider, key.series, key.scope]
            .iter()
            .any(|id| id.trim().is_empty() || id.contains('*'))
        {
            return Err(Unavailable);
        }
        // Resolve an explicit cohort first; an ambiguous or expired cohort cannot
        // borrow public capabilities. Anonymous requests never see restricted rows.
        let mut applicable = self
            .entries
            .iter()
            .chain(self.additional_entries.iter())
            .filter(|e| e.key == key && viewer.qualifies(e.audience));
        let restricted = applicable
            .clone()
            .any(|e| matches!(e.audience, AudiencePolicy::Restricted(_)));
        let mut matching = applicable
            .by_ref()
            .filter(|e| matches!(e.audience, AudiencePolicy::Restricted(_)) == restricted);
        let entry = matching.next().ok_or(Unavailable)?;
        if matching.next().is_some()
            || entry.reviewed_at < 0
            || !(entry.reviewed_at..entry.review_expires_at).contains(&now)
            || entry.evidence.trim().is_empty()
            || entry.credit.attribution.trim().is_empty()
            || entry.credit.terms.trim().is_empty()
            || entry.credit.source.trim().is_empty()
            || !entry.permissions.allows(operation)
        {
            return Err(Unavailable);
        }
        Ok(load(entry.credit))
    }
}

impl fmt::Display for Unavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("unavailable")
    }
}

impl std::error::Error for Unavailable {}

#[cfg(test)]
mod tests;
