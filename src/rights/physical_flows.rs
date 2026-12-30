use super::{AudiencePolicy, Credit, Permissions, Registry, ReviewedGrant, RightsKey};

/// Current reviewed policy for the opt-in three-series physical-flow importer.
/// This identifier goes into stored provenance; it is not an entitlement token.
pub const PHYSICAL_FLOW_RIGHTS_VERSION: &str = "physical-flow-cc-by-4-review-2026-12-29";

const SVK_EVIDENCE: &str = "https://data.svk.se/dataset/net_cross_border_physical_flows/resource/4aa94b88-9f42-4f0a-a6a8-8e47aadc782a";
const ENERGINET_EVIDENCE: &str = "https://www.energidataservice.dk/terms-and-conditions";
const CC_BY: &str = "https://creativecommons.org/licenses/by/4.0/";
const REVIEWED_AT: i64 = 1_798_588_800; // 2026-12-30 UTC.
const REVIEW_EXPIRES_AT: i64 = 1_830_124_800; // 2027-12-30 UTC; policy check, not the licence's expiry.

const INGEST_ONLY: Permissions = Permissions {
    ingest: true,
    retain: true,
    display: false,
    export: false,
    derive: false,
};

const fn svk(scope: &'static str, permissions: Permissions) -> ReviewedGrant {
    ReviewedGrant {
        key: RightsKey {
            provider: "svk",
            series: "net-cross-border-physical-flows",
            scope,
        },
        permissions,
        audience: AudiencePolicy::Public,
        credit: Credit {
            attribution: "Svenska kraftnät (Produced by Svk business units), Physical Power Flows, CC BY 4.0; normalized to canonical signed flow and UTC intervals. Information only; not for grid operation, safety-critical or time-critical decisions. See https://data.svk.se/about.",
            terms: CC_BY,
            source: SVK_EVIDENCE,
        },
        evidence: SVK_EVIDENCE,
        reviewed_at: REVIEWED_AT,
        review_expires_at: REVIEW_EXPIRES_AT,
    }
}
const PUBLIC_VIEW: Permissions = Permissions {
    display: true,
    export: true,
    ..INGEST_ONLY
};
const fn grants(permissions: Permissions) -> [ReviewedGrant; 3] {
    [
        svk("physical-flow|DK2|SE4|900s", permissions),
        svk("physical-flow|SE3|SE4|900s", permissions),
        ReviewedGrant {
            key: RightsKey {
                provider: "energinet",
                series: "electricity-prodex-5-min-realtime-exchange-sweden",
                scope: "physical-flow|DK2|SE4|300s",
            },
            permissions,
            audience: AudiencePolicy::Public,
            credit: Credit {
                attribution: "Source: Energinet (www.energidataservice.dk), ElectricityProdex5MinRealtime, CC BY 4.0; normalized to canonical signed flow and UTC intervals.",
                terms: CC_BY,
                source: "https://www.energidataservice.dk/tso-electricity/ElectricityProdex5MinRealtime",
            },
            evidence: ENERGINET_EVIDENCE,
            reviewed_at: REVIEWED_AT,
            review_expires_at: REVIEW_EXPIRES_AT,
        },
    ]
}
const GRANTS: [ReviewedGrant; 3] = grants(INGEST_ONLY);
const VIEW_GRANTS: [ReviewedGrant; 3] = grants(PUBLIC_VIEW);

/// Server-side explicit opt-in for bounded physical-flow fetch/retain only.
/// Does NOT authorize publication, exports, derivatives, other series or prices.
/// Default registry remains empty. Candidate adapters still require verified
/// sign, revision, completeness and scope before real observations are fetched.
pub fn physical_flow_ingest_registry() -> Registry<'static> {
    Registry::new(&GRANTS)
}

/// Explicit server-side opt-in for the three exact CC BY 4.0 physical-flow
/// readings, whose original provider licences permit re-use and redistribution.
/// The HTTP layer must always carry source, licence, modification notice,
/// measurement interval, quality and age. No activation by default; no new
/// derivative series, arbitrary sources, wider zones, price series or auth.
pub fn physical_flow_public_registry() -> Registry<'static> {
    Registry::new(&VIEW_GRANTS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rights::{Operation, Viewer};

    #[test]
    fn catalog_matches_independently_reviewed_rights() {
        use crate::{rights::series_scope, sources::pilot::Pilot};
        let pilot_keys: Vec<_> = Pilot::ALL.into_iter().map(Pilot::key).collect();
        for grants in [&GRANTS, &VIEW_GRANTS] {
            assert_eq!(grants.len(), pilot_keys.len());
            for key in &pilot_keys {
                let scope = series_scope(key);
                let matching = RightsKey {
                    provider: key.provider.as_str(),
                    series: key.upstream_series.as_str(),
                    scope: &scope,
                };
                assert_eq!(
                    grants.iter().filter(|grant| grant.key == matching).count(),
                    1
                );
            }
        }
    }

    #[test]
    fn only_exact_opt_in_flow_series_have_ingest_and_retention() {
        let r = physical_flow_ingest_registry();
        let viewer = Viewer::anonymous();
        let expected = [
            (
                "svk",
                "net-cross-border-physical-flows",
                "physical-flow|DK2|SE4|900s",
            ),
            (
                "svk",
                "net-cross-border-physical-flows",
                "physical-flow|SE3|SE4|900s",
            ),
            (
                "energinet",
                "electricity-prodex-5-min-realtime-exchange-sweden",
                "physical-flow|DK2|SE4|300s",
            ),
        ];
        for (provider, series, scope) in expected {
            let key = RightsKey {
                provider,
                series,
                scope,
            };
            for op in [Operation::Ingest, Operation::Retain] {
                assert!(
                    r.authorize_at(key, &viewer, op, REVIEWED_AT, |_| ())
                        .is_ok()
                );
                assert!(
                    Registry::default()
                        .authorize_at(key, &viewer, op, REVIEWED_AT, |_| ())
                        .is_err()
                );
                assert!(
                    r.authorize_at(key, &viewer, op, REVIEW_EXPIRES_AT, |_| ())
                        .is_err()
                );
                assert!(
                    r.authorize_at(
                        RightsKey {
                            scope: "physical-flow|SE3|FI|900s",
                            ..key
                        },
                        &viewer,
                        op,
                        REVIEWED_AT,
                        |_| ()
                    )
                    .is_err()
                );
                assert!(
                    r.authorize_at(
                        RightsKey {
                            series: "day-ahead-price",
                            ..key
                        },
                        &viewer,
                        op,
                        REVIEWED_AT,
                        |_| ()
                    )
                    .is_err()
                );
            }
            for op in [
                Operation::Display,
                Operation::ReadApi,
                Operation::Export,
                Operation::Derive,
                Operation::DerivativeApi,
            ] {
                assert!(
                    r.authorize_at(key, &viewer, op, REVIEWED_AT, |_| ())
                        .is_err()
                );
            }
        }
    }
    #[test]
    fn public_flow_render_path_has_credit_but_no_derivative_or_other_scope_rights() {
        let r = physical_flow_public_registry();
        let viewer = Viewer::anonymous();
        for grant in &VIEW_GRANTS {
            let key = grant.key;
            let credit = r
                .authorize_at(key, &viewer, Operation::ReadApi, REVIEWED_AT, |credit| {
                    credit
                })
                .unwrap();
            assert_eq!(credit.terms, CC_BY);
            assert!(credit.attribution.contains("normalized"));
            assert!(
                r.authorize_at(key, &viewer, Operation::Export, REVIEWED_AT, |_| ())
                    .is_ok()
            );
            assert!(
                r.authorize_at(key, &viewer, Operation::DerivativeApi, REVIEWED_AT, |_| ())
                    .is_err()
            );
            assert!(
                r.authorize_at(key, &viewer, Operation::Derive, REVIEWED_AT, |_| ())
                    .is_err()
            );
            assert!(
                r.authorize_at(
                    RightsKey {
                        series: "day-ahead-price",
                        ..key
                    },
                    &viewer,
                    Operation::ReadApi,
                    REVIEWED_AT,
                    |_| ()
                )
                .is_err()
            );
        }
    }
}
