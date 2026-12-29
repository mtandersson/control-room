use super::*;

const FLOW: RightsKey<'static> = RightsKey {
    provider: "example-operator",
    series: "physical-flow",
    scope: "AA-BB",
};
const OPEN: Permissions = Permissions {
    ingest: true,
    retain: true,
    display: true,
    export: true,
    derive: true,
};
fn example() -> ReviewedGrant {
    ReviewedGrant {
        key: FLOW,
        audience: AudiencePolicy::Public,
        permissions: OPEN,
        credit: Credit {
            attribution: "Imaginary Operator (test only)",
            terms: "Example test licence",
            source: "synthetic example source",
        },
        evidence: "SYNTHETIC-REVIEW-123",
        reviewed_at: 100,
        review_expires_at: 200,
    }
}
const OPERATIONS: [Operation; 8] = [
    Operation::Ingest,
    Operation::Retain,
    Operation::Display,
    Operation::ReadApi,
    Operation::Export,
    Operation::Derive,
    Operation::DerivativeDisplay,
    Operation::DerivativeApi,
];

#[test]
fn no_grants_means_no_access_even_to_metadata() {
    for use_ in OPERATIONS {
        let result: Result<(), _> =
            Registry::default().authorize(FLOW, &Viewer::anonymous(), use_, |_| {
                panic!("no payload, metadata or export should be produced")
            });
        assert_eq!(result, Err(Unavailable));
    }
}

#[test]
fn reviewed_rule_matches_only_exact_source_series_and_location() {
    let rules = [example()];
    let r = Registry::new(&rules);
    for other in [
        RightsKey {
            provider: "proxy",
            ..FLOW
        },
        RightsKey {
            series: "day-ahead-price",
            ..FLOW
        },
        RightsKey {
            scope: "ZZ-AA",
            ..FLOW
        },
        RightsKey {
            scope: "  ",
            ..FLOW
        },
        RightsKey { scope: "*", ..FLOW },
    ] {
        assert_eq!(
            r.authorize_at(other, &Viewer::anonymous(), Operation::Display, 110, |_| ()),
            Err(Unavailable)
        );
    }
    assert_eq!(
        r.authorize_at(FLOW, &Viewer::anonymous(), Operation::ReadApi, 110, |c| c
            .attribution),
        Ok("Imaginary Operator (test only)")
    );
}

#[test]
fn acquisition_is_not_retention_publication_export_or_derivation() {
    let mut rule = example();
    rule.permissions = Permissions {
        ingest: true,
        ..Default::default()
    };
    let rules = [rule];
    let r = Registry::new(&rules);
    for op in OPERATIONS {
        assert_eq!(
            r.authorize_at(FLOW, &Viewer::anonymous(), op, 101, |_| ())
                .is_ok(),
            op == Operation::Ingest
        );
    }
}

#[test]
fn display_and_derivative_rights_do_not_grant_raw_json_or_downloads() {
    let mut rule = example();
    rule.permissions = Permissions {
        display: true,
        derive: true,
        ..Default::default()
    };
    let rules = [rule];
    let r = Registry::new(&rules);
    for op in OPERATIONS {
        assert_eq!(
            r.authorize_at(FLOW, &Viewer::anonymous(), op, 101, |_| ())
                .is_ok(),
            matches!(
                op,
                Operation::Display | Operation::Derive | Operation::DerivativeDisplay
            )
        );
    }
}

#[test]
fn a_restricted_grant_needs_the_entitled_cohort_not_a_network_or_login_flag() {
    let mut rule = example();
    rule.audience = AudiencePolicy::Restricted("entitled-to-flow");
    let rules = [rule];
    let r = Registry::new(&rules);
    for viewer in [
        Viewer::anonymous(),
        Viewer(Some("different-subscribers")),
        Viewer(Some("")),
    ] {
        assert_eq!(
            r.authorize_at(FLOW, &viewer, Operation::Display, 101, |_| ()),
            Err(Unavailable)
        );
    }
    assert!(
        r.authorize_at(
            FLOW,
            &Viewer(Some("entitled-to-flow")),
            Operation::Display,
            101,
            |_| ()
        )
        .is_ok()
    );
}

#[test]
fn evidence_must_be_present_and_current_even_for_cached_outputs() {
    let mut rule = example();
    for at in [0, 99, 100, 199, 200, i64::MAX] {
        let r = Registry::new(std::slice::from_ref(&rule));
        assert_eq!(
            r.authorize_at(FLOW, &Viewer::anonymous(), Operation::Export, at, |_| ())
                .is_ok(),
            (100..200).contains(&at)
        );
    }
    rule.reviewed_at = 201;
    assert!(
        Registry::new(std::slice::from_ref(&rule))
            .authorize_at(FLOW, &Viewer::anonymous(), Operation::Export, 201, |_| ())
            .is_err()
    );
    for field in 0..4 {
        let mut candidate = example();
        match field {
            0 => candidate.evidence = "",
            1 => candidate.credit.attribution = " ",
            2 => candidate.credit.terms = "",
            _ => candidate.credit.source = "",
        }
        assert!(
            Registry::new(&[candidate])
                .authorize_at(FLOW, &Viewer::anonymous(), Operation::Export, 101, |_| ())
                .is_err()
        );
    }
}

#[test]
fn duplicate_applicable_rules_cannot_be_combined_to_launder_permissions() {
    let rules = [example(), example()];
    assert_eq!(
        Registry::new(&rules).authorize_at(
            FLOW,
            &Viewer::anonymous(),
            Operation::Display,
            100,
            |_| ()
        ),
        Err(Unavailable)
    );
}

#[test]
fn explicitly_stricter_restricted_grant_takes_precedence() {
    let public = example();
    let mut cohort = example();
    cohort.audience = AudiencePolicy::Restricted("contract-X");
    cohort.permissions.export = false;
    let rules = [public, cohort];
    let r = Registry::new(&rules);
    assert!(
        r.authorize_at(FLOW, &Viewer::anonymous(), Operation::Export, 111, |_| ())
            .is_ok()
    );
    assert!(
        r.authorize_at(
            FLOW,
            &Viewer(Some("contract-X")),
            Operation::Export,
            111,
            |_| ()
        )
        .is_err()
    );
}

#[test]
fn diagnostics_never_include_wrapped_values_or_upstream_url_components() {
    let target = Confidential::new(
        "https://user:test@upstream.invalid/private-path?api-key=test&secret=yes#fragment",
    );
    assert_eq!(format!("{target} {target:#?}"), "[REDACTED] [REDACTED]");
    let error = Confidential::new(format!(
        "error sending request to {}",
        target.expose_to_transport()
    ));
    assert_eq!(format!("{error} {error:?}"), "[REDACTED] [REDACTED]");
    assert_eq!(Unavailable.to_string(), "unavailable");
    assert_eq!(
        RuntimeSecretError.to_string(),
        "provider credential unavailable"
    );
}

#[test]
fn exact_policy_catalog_pair_does_not_union_permissions_or_override_duplicate() {
    let first = [example()];
    let alternate = RightsKey {
        scope: "AA-CC",
        ..FLOW
    };
    let second = [ReviewedGrant {
        key: alternate,
        ..example()
    }];
    let pair = Registry::new(&first).pair(Registry::new(&second)).unwrap();
    let viewer = Viewer::anonymous();
    for key in [FLOW, alternate] {
        assert!(
            pair.authorize_at(key, &viewer, Operation::ReadApi, 110, |_| ())
                .is_ok()
        );
        assert!(
            pair.authorize_at(key, &viewer, Operation::ReadApi, 200, |_| ())
                .is_err()
        );
    }
    assert!(
        pair.authorize_at(
            RightsKey {
                scope: "AA-DD",
                ..FLOW
            },
            &viewer,
            Operation::ReadApi,
            110,
            |_| ()
        )
        .is_err()
    );
    assert!(pair.pair(Registry::new(&second)).is_err());
    let duplicate = [ReviewedGrant {
        permissions: Permissions {
            ingest: true,
            ..Default::default()
        },
        ..example()
    }];
    let ambiguous = Registry::new(&first)
        .pair(Registry::new(&duplicate))
        .unwrap();
    for op in OPERATIONS {
        assert!(
            ambiguous
                .authorize_at(FLOW, &viewer, op, 110, |_| panic!("ambiguous permit"))
                .is_err()
        );
    }
}
