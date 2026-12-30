//! Explicit, reviewed product-scoped NESO named-link policy. No runtime default
//! uses these registries. A successful parser or an available URL never grants
//! rights. Keep fetch/retention separate from attributed raw display/export.
use super::{AudiencePolicy, Credit, Permissions, Registry, ReviewedGrant, RightsKey};

pub const NESO_RIGHTS_VERSION: &str = "neso-named-link-ogl-review-2026-12-29";
const REVIEWED_AT: i64 = 1_798_588_800; // 2026-12-30 UTC, evidence checked on this date
const REVIEW_EXPIRES_AT: i64 = 1_830_124_800; // 2027-12-30 UTC; engineering review, not licence expiry
const TERMS: &str = "https://www.neso.energy/data-portal/neso-open-licence";
const ARCHIVE: &str =
    "https://www.neso.energy/data-portal/historic-demand-data/historic_demand_data_2026";
const DAILY: &str = "https://www.neso.energy/data-portal/daily-demand-update/demand_data_update";
const ARCHIVE_CREDIT: &str = "Supported by National Energy SO Open Data. Historic Demand Data 2026; GB-end named-link outturn, normalized signed direction and UTC delivery intervals. Reported, delayed and subject to correction. Information only; not operational or safety-critical.";
const DAILY_CREDIT: &str = "Supported by National Energy SO Open Data. Demand Data Update; GB-end named-link outturn, normalized signed direction and UTC delivery intervals. Preliminary actual; may be delayed or revised. Information only; not operational or safety-critical.";
const INGEST: Permissions = Permissions {
    ingest: true,
    retain: true,
    display: false,
    export: false,
    derive: false,
};
// OGL-derived terms expressly permit publication, copying and redistribution
// with attribution, including incorporation in products. This separate read
// registry cannot initiate a provider import; no aggregate/derivative grant.
const PUBLIC: Permissions = Permissions {
    ingest: false,
    retain: true,
    display: true,
    export: true,
    derive: false,
};
const fn grant(
    series: &'static str,
    scope: &'static str,
    archive: bool,
    permissions: Permissions,
) -> ReviewedGrant {
    ReviewedGrant {
        key: RightsKey {
            provider: "neso",
            series,
            scope,
        },
        audience: AudiencePolicy::Public,
        permissions,
        credit: Credit {
            attribution: if archive {
                ARCHIVE_CREDIT
            } else {
                DAILY_CREDIT
            },
            terms: TERMS,
            source: if archive { ARCHIVE } else { DAILY },
        },
        evidence: if archive { ARCHIVE } else { DAILY },
        reviewed_at: REVIEWED_AT,
        review_expires_at: REVIEW_EXPIRES_AT,
    }
}
// Independently scoped exact resource UUID/field and canonical link, pair,
// measurement end, and native resolution. Tests cross-check the typed pilot.
const fn grants(permissions: Permissions) -> [ReviewedGrant; 8] {
    [
        grant(
            "8a4a771c-3929-4e56-93ad-cdf13219dea5:NEMO_FLOW",
            "physical-named-link|nemo-link|BE|GB|GB|1800s",
            true,
            permissions,
        ),
        grant(
            "8a4a771c-3929-4e56-93ad-cdf13219dea5:BRITNED_FLOW",
            "physical-named-link|britned|GB|NL|GB|1800s",
            true,
            permissions,
        ),
        grant(
            "8a4a771c-3929-4e56-93ad-cdf13219dea5:NSL_FLOW",
            "physical-named-link|north-sea-link|GB|NO2|GB|1800s",
            true,
            permissions,
        ),
        grant(
            "8a4a771c-3929-4e56-93ad-cdf13219dea5:VIKING_FLOW",
            "physical-named-link|viking-link|DK1|GB|GB|1800s",
            true,
            permissions,
        ),
        grant(
            "177f6fa4-ae49-4182-81ea-0c6b35f26ca6:NEMO_FLOW",
            "physical-named-link|nemo-link|BE|GB|GB|1800s",
            false,
            permissions,
        ),
        grant(
            "177f6fa4-ae49-4182-81ea-0c6b35f26ca6:BRITNED_FLOW",
            "physical-named-link|britned|GB|NL|GB|1800s",
            false,
            permissions,
        ),
        grant(
            "177f6fa4-ae49-4182-81ea-0c6b35f26ca6:NSL_FLOW",
            "physical-named-link|north-sea-link|GB|NO2|GB|1800s",
            false,
            permissions,
        ),
        grant(
            "177f6fa4-ae49-4182-81ea-0c6b35f26ca6:VIKING_FLOW",
            "physical-named-link|viking-link|DK1|GB|GB|1800s",
            false,
            permissions,
        ),
    ]
}
const INGEST_GRANTS: [ReviewedGrant; 8] = grants(INGEST);
const COLLECT_GRANTS: [ReviewedGrant; 8] = collect_grants();
const fn collect_grants() -> [ReviewedGrant; 8] {
    let mut result = grants(PUBLIC);
    let mut i = 4;
    while i < result.len() {
        result[i].permissions.ingest = true;
        i += 1;
    }
    result
}
const READ_GRANTS: [ReviewedGrant; 8] = grants(PUBLIC);
/// Opt-in import-only rights for exactly the eight named NESO keys. No default
/// configuration, background requests, or application route is added here.
pub fn neso_named_link_ingest_registry() -> Registry<'static> {
    Registry::new(&INGEST_GRANTS)
}
/// Separate opt-in read policy. Exact original values in attributed bounded
/// browser responses may be shared under NESO's licence; other datasets/links,
/// unlicensed third-party information, net-border derivation and access remain
/// denied. This is not a mounted public catalogue or running instance.
pub fn neso_named_link_read_registry() -> Registry<'static> {
    Registry::new(&READ_GRANTS)
}

/// Explicit combined Store authority for collection and attributed history.
/// Same eight individually reviewed scopes; archive stays read/retain only,
/// four rolling scopes may ingest. No derived value or border aggregation. Default/read-only modes are
/// unchanged. The scheduler itself only selects the four rolling products.
pub fn neso_named_link_collect_registry() -> Registry<'static> {
    Registry::new(&COLLECT_GRANTS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::{Metric, NamedLink, ZoneId},
        rights::{
            Operation, Viewer, physical_flow_ingest_registry, physical_flow_public_registry,
            series_scope,
        },
        sources::{
            neso::{Dataset, Link},
            neso_pilot::NesoPilot,
        },
    };
    #[test]
    fn independently_declared_exact_policy_matches_typed_keys_and_expires() {
        let viewer = Viewer::anonymous();
        let ingest = neso_named_link_ingest_registry();
        let read = neso_named_link_read_registry();
        let collect = neso_named_link_collect_registry();
        for pilot in NesoPilot::ALL {
            let key = pilot.key();
            let scope = series_scope(&key);
            let matching = RightsKey {
                provider: key.provider.as_str(),
                series: key.upstream_series.as_str(),
                scope: &scope,
            };
            for grants in [&INGEST_GRANTS, &READ_GRANTS, &COLLECT_GRANTS] {
                assert_eq!(grants.iter().filter(|g| g.key == matching).count(), 1);
            }
            assert_eq!(
                collect
                    .authorize_at(matching, &viewer, Operation::Ingest, REVIEWED_AT, |_| ())
                    .is_ok(),
                pilot.dataset == Dataset::Daily
            );
            for op in [
                Operation::Retain,
                Operation::Display,
                Operation::ReadApi,
                Operation::Export,
            ] {
                assert!(
                    collect
                        .authorize_at(matching, &viewer, op, REVIEWED_AT, |_| ())
                        .is_ok()
                );
            }
            for op in [
                Operation::Derive,
                Operation::DerivativeApi,
                Operation::DerivativeDisplay,
            ] {
                assert!(
                    collect
                        .authorize_at(matching, &viewer, op, REVIEWED_AT, |_| ())
                        .is_err()
                );
            }
            assert!(
                collect
                    .authorize_at(
                        matching,
                        &viewer,
                        Operation::Ingest,
                        REVIEW_EXPIRES_AT,
                        |_| ()
                    )
                    .is_err()
            );
            for op in [Operation::Ingest, Operation::Retain] {
                let credit = ingest
                    .authorize_at(matching, &viewer, op, REVIEWED_AT, |c| c)
                    .unwrap();
                assert!(
                    credit
                        .attribution
                        .starts_with("Supported by National Energy SO Open Data.")
                );
                assert_eq!(credit.terms, TERMS);
                assert_eq!(
                    credit.source,
                    if pilot.dataset == Dataset::Archive2026 {
                        ARCHIVE
                    } else {
                        DAILY
                    }
                );
            }
            for op in [
                Operation::Display,
                Operation::ReadApi,
                Operation::Export,
                Operation::Derive,
                Operation::DerivativeDisplay,
                Operation::DerivativeApi,
            ] {
                assert!(
                    ingest
                        .authorize_at(matching, &viewer, op, REVIEWED_AT, |_| ())
                        .is_err()
                );
            }
            for op in [
                Operation::Retain,
                Operation::Display,
                Operation::ReadApi,
                Operation::Export,
            ] {
                assert!(
                    read.authorize_at(matching, &viewer, op, REVIEWED_AT, |_| ())
                        .is_ok()
                );
            }
            for op in [
                Operation::Ingest,
                Operation::Derive,
                Operation::DerivativeApi,
            ] {
                assert!(
                    read.authorize_at(matching, &viewer, op, REVIEWED_AT, |_| ())
                        .is_err()
                );
            }
            for reg in [
                Registry::default(),
                physical_flow_ingest_registry(),
                physical_flow_public_registry(),
            ] {
                assert!(
                    reg.authorize_at(matching, &viewer, Operation::Ingest, REVIEWED_AT, |_| ())
                        .is_err()
                );
                assert!(
                    reg.authorize_at(matching, &viewer, Operation::ReadApi, REVIEWED_AT, |_| ())
                        .is_err()
                );
            }
            assert!(
                ingest
                    .authorize_at(
                        matching,
                        &viewer,
                        Operation::Ingest,
                        REVIEW_EXPIRES_AT,
                        |_| ()
                    )
                    .is_err()
            );
            assert!(
                read.authorize_at(
                    matching,
                    &viewer,
                    Operation::ReadApi,
                    REVIEW_EXPIRES_AT,
                    |_| ()
                )
                .is_err()
            );
            let Metric::ActualNamedLinkFlow(link) = &key.metric else {
                panic!()
            };
            let other = if link.border().a().as_str() == "GB" {
                link.border().b()
            } else {
                link.border().a()
            };
            let mut wrong = key.clone();
            wrong.metric = Metric::ActualNamedLinkFlow(
                NamedLink::new(
                    link.id().clone(),
                    link.border().clone(),
                    ZoneId::new(other.as_str()).unwrap(),
                )
                .unwrap(),
            );
            let s = series_scope(&wrong);
            let wrong = RightsKey {
                scope: &s,
                ..matching
            };
            assert!(
                read.authorize_at(wrong, &viewer, Operation::ReadApi, REVIEWED_AT, |_| ())
                    .is_err()
            );
            for reg in [ingest, read, collect] {
                for l in [
                    Link::Ifa,
                    Link::Ifa2,
                    Link::Moyle,
                    Link::EastWest,
                    Link::ElecLink,
                    Link::Greenlink,
                ] {
                    let s = format!("{}:{}", pilot.dataset.resource(), l.field());
                    let denied = RightsKey {
                        series: &s,
                        ..matching
                    };
                    assert!(
                        reg.authorize_at(denied, &viewer, Operation::Retain, REVIEWED_AT, |_| ())
                            .is_err()
                    );
                }
            }
        }
        assert_eq!(INGEST_GRANTS.len(), NesoPilot::ALL.len());
    }
}
