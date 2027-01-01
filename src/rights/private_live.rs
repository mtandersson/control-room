//! Owner-only policy for the private live view and its local cache. Every grant
//! is `Restricted`, so an anonymous (public) viewer is always denied.
use super::{AudiencePolicy, Credit, Permissions, Registry, ReviewedGrant, RightsKey, Viewer};

const COHORT: &str = "local-owner";
const REVIEWED_AT: i64 = 1_798_588_800; // 2026-12-30 UTC.
const REVIEW_EXPIRES_AT: i64 = 1_830_124_800; // 2027-12-30 UTC, then review the terms again.
/// Sources that only the SE1–SE4 zones and their connections have.
pub const PRIVATE_LIVE_SCOPE: &str = "private-live|SE1-SE4";

/// The Europe overview.
pub const PRIVATE_LIVE_EUROPE_SCOPE: &str = "private-live|europe";

const fn grant(
    provider: &'static str,
    series: &'static str,
    attribution: &'static str,
    terms: &'static str,
    source: &'static str,
) -> ReviewedGrant {
    scoped(
        PRIVATE_LIVE_SCOPE,
        provider,
        series,
        attribution,
        terms,
        source,
    )
}

const fn scoped(
    scope: &'static str,
    provider: &'static str,
    series: &'static str,
    attribution: &'static str,
    terms: &'static str,
    source: &'static str,
) -> ReviewedGrant {
    ReviewedGrant {
        key: RightsKey {
            provider,
            series,
            scope,
        },
        audience: AudiencePolicy::Restricted(COHORT),
        permissions: Permissions {
            ingest: true,
            retain: true,
            display: true,
            export: true,
            derive: true,
        },
        credit: Credit {
            attribution,
            terms,
            source,
        },
        evidence: source,
        reviewed_at: REVIEWED_AT,
        review_expires_at: REVIEW_EXPIRES_AT,
    }
}

/// A source may be documented without giving it any operational permission.
/// These exact route/series combinations remain pending review; do not infer
/// a grant from account credentials, an API response, or related publishers.
#[cfg(test)]
pub(crate) fn pending_reason(provider: &str, series: &str) -> Option<&'static str> {
    match (provider, series) {
        ("opem", "day-ahead-price") => {
            Some("Currency conversion and derivative use are not cleared by the terms.")
        }
        ("epias", "day-ahead-price") => Some(
            "Technical API documentation is not permission; account-specific use terms are unverified.",
        ),
        ("jao", "nordic-max-exchange") => Some(
            "JAO terms prohibit automated access; research API guidance does not establish an exception.",
        ),
        _ => None,
    }
}

/// Existing mediated private-use access is supported by Rebase's offered API
/// and internal-use terms. Operator/account-specific terms and continued
/// retention still require verification; it is not public-broadcast consent.
#[cfg(test)]
fn conditional_reason(provider: &str, series: &str) -> Option<&'static str> {
    match (provider, series) {
        ("rebase-epias", "generation" | "total-load") | ("rebase-mavir", "frequency") => Some(
            "Existing private API use only; confirm applicable account, upstream rights and continued retention terms before release. No external redistribution.",
        ),
        _ => None,
    }
}

const fn pending(mut row: ReviewedGrant) -> ReviewedGrant {
    row.permissions = Permissions {
        ingest: false,
        retain: false,
        display: false,
        export: false,
        derive: false,
    };
    row
}

const ENTSOE_TERMS: &str = "https://transparencyplatform.zendesk.com/hc/en-us/articles/40921911218961-Legal-Terms-and-Conditions";

/// Production per type, now and per month, and grid frequency.
pub const PRIVATE_LIVE_POWER_SCOPE: &str = "private-live|power";

const BMRS_TERMS: &str = "https://www.elexon.co.uk/bsc/data/balancing-mechanism-reporting-agent/copyright-licence-bmrs-data/";
const BMRS_CREDIT: &str =
    "Contains BMRS data © Elexon Limited copyright and database right 2026–2027.";

static GRANTS: [ReviewedGrant; 44] = [
    scoped(
        PRIVATE_LIVE_POWER_SCOPE,
        "esett",
        "monthly-production",
        "Source: eSett Open Data, CC0.",
        "https://creativecommons.org/publicdomain/zero/1.0/",
        "https://opendata.esett.com/",
    ),
    scoped(
        PRIVATE_LIVE_POWER_SCOPE,
        "eurostat",
        "monthly-production",
        "Source: Eurostat, net electricity generation by type of fuel (nrg_cb_pem).",
        "https://ec.europa.eu/eurostat/web/main/help/copyright-notice",
        "https://ec.europa.eu/eurostat/databrowser/product/view/nrg_cb_pem",
    ),
    scoped(
        PRIVATE_LIVE_EUROPE_SCOPE,
        "rebase-litgrid",
        "transfer-capacity",
        "Source: Litgrid, CC BY 4.0, via Rebase Grid API.",
        "https://creativecommons.org/licenses/by/4.0/",
        "https://www.litgrid.eu/atviri-duomenys",
    ),
    pending(scoped(
        PRIVATE_LIVE_EUROPE_SCOPE,
        "opem",
        "day-ahead-price",
        "Source: OPEM, day-ahead market results (Moldova). Non-commercial, internal use only; not for republication.",
        "https://opem.md/tranzactionare-produse/6",
        "https://opem.md/tranzactionare-rezultate/rezultate-pzu",
    )),
    scoped(
        PRIVATE_LIVE_EUROPE_SCOPE,
        "elma",
        "day-ahead-price",
        "Source: Elma orkuviðskipti ehf., day-ahead market prices (Iceland). Private analysis only; not for republication.",
        "https://elma.is/is/terms-of-use/",
        "https://elma.is/is/market-data/day-ahead/",
    ),
    pending(scoped(
        PRIVATE_LIVE_EUROPE_SCOPE,
        "epias",
        "day-ahead-price",
        "Source: EPİAŞ Transparency Platform, day-ahead market clearing price (Türkiye). Private use; not for republication.",
        "https://seffaflik.epias.com.tr/electricity-service/technical/en/index.html",
        "https://seffaflik.epias.com.tr/",
    )),
    scoped(
        PRIVATE_LIVE_EUROPE_SCOPE,
        "nbu",
        "exchange-rate",
        "National Bank of Ukraine, official exchange rate.",
        "https://bank.gov.ua/en/useterms",
        "https://bank.gov.ua/en/markets/exchangerates",
    ),
    scoped(
        PRIVATE_LIVE_EUROPE_SCOPE,
        "bnm",
        "exchange-rate",
        "National Bank of Moldova, official exchange rate.",
        "https://www.bnm.md/en/content/terms-and-conditions-use-data-and-statistics-published-website-national-bank-moldova",
        "https://www.bnm.md/en/official_exchange_rates",
    ),
    scoped(
        PRIVATE_LIVE_EUROPE_SCOPE,
        "neso",
        "day-ahead-price",
        "Supported by National Energy SO Open Data. Nord Pool N2EX GB day-ahead price.",
        "https://www.neso.energy/data-portal/ngeso-open-licence",
        "https://www.neso.energy/data-portal/day-ahead-power-exchange-prices-nordpool",
    ),
    scoped(
        PRIVATE_LIVE_EUROPE_SCOPE,
        "elexon",
        "day-ahead-price",
        BMRS_CREDIT,
        BMRS_TERMS,
        "https://bmrs.elexon.co.uk/market-index-prices",
    ),
    scoped(
        PRIVATE_LIVE_EUROPE_SCOPE,
        "elexon",
        "physical-flow",
        BMRS_CREDIT,
        BMRS_TERMS,
        "https://bmrs.elexon.co.uk/interconnector-flows",
    ),
    scoped(
        PRIVATE_LIVE_EUROPE_SCOPE,
        "ecb",
        "exchange-rate",
        "Source: European Central Bank, euro foreign exchange reference rates.",
        "https://www.ecb.europa.eu/services/disclaimer/html/index.en.html",
        "https://www.ecb.europa.eu/stats/policy_and_exchange_rates/euro_reference_exchange_rates/html/index.en.html",
    ),
    scoped(
        PRIVATE_LIVE_POWER_SCOPE,
        "elexon",
        "generation",
        BMRS_CREDIT,
        BMRS_TERMS,
        "https://bmrs.elexon.co.uk/generation-by-fuel-type",
    ),
    scoped(
        PRIVATE_LIVE_POWER_SCOPE,
        "elexon",
        "total-load",
        BMRS_CREDIT,
        BMRS_TERMS,
        "https://bmrs.elexon.co.uk/demand-outturn",
    ),
    scoped(
        PRIVATE_LIVE_POWER_SCOPE,
        "rebase-ned",
        "generation",
        "Source: Nationaal Energie Dashboard (ned.nl), via Rebase Grid API.",
        "https://ned.nl/nl/algemene-voorwaarden",
        "https://ned.nl/",
    ),
    scoped(
        PRIVATE_LIVE_POWER_SCOPE,
        "rebase-ned",
        "total-load",
        "Source: Nationaal Energie Dashboard (ned.nl), via Rebase Grid API.",
        "https://ned.nl/nl/algemene-voorwaarden",
        "https://ned.nl/",
    ),
    scoped(
        PRIVATE_LIVE_POWER_SCOPE,
        "rebase-epias",
        "generation",
        "EPİAŞ transparency platform, via Rebase Grid API. Existing private API use only; upstream retention terms need confirmation.",
        "https://www.rebase.energy/terms-of-service",
        "https://grid.rebase.energy/docs/v1/guides/sources/",
    ),
    scoped(
        PRIVATE_LIVE_POWER_SCOPE,
        "rebase-epias",
        "total-load",
        "EPİAŞ transparency platform, via Rebase Grid API. Existing private API use only; upstream retention terms need confirmation.",
        "https://www.rebase.energy/terms-of-service",
        "https://grid.rebase.energy/docs/v1/guides/sources/",
    ),
    scoped(
        PRIVATE_LIVE_POWER_SCOPE,
        "rebase-eirgrid",
        "total-load",
        "Supported by EirGrid Group Data. Via Rebase Grid API.",
        "https://www.smartgriddashboard.com/all/open-data-license/",
        "https://grid.rebase.energy/docs/v1/guides/sources/",
    ),
    grant(
        "rebase-entsoe",
        "day-ahead-price",
        "ENTSO-E Transparency Platform, via Rebase Grid API. Private use; not licensed for republication.",
        ENTSOE_TERMS,
        "https://grid.rebase.energy/docs/v1/guides/sources/",
    ),
    grant(
        "elprisetjustnu",
        "day-ahead-price",
        "Elpriset just nu.se (upstream ENTSO-E). Private use.",
        ENTSOE_TERMS,
        "https://www.elprisetjustnu.se/elpris-api",
    ),
    grant(
        "rebase-entsoe",
        "total-load",
        "ENTSO-E Transparency Platform, via Rebase Grid API.",
        ENTSOE_TERMS,
        "https://grid.rebase.energy/docs/v1/guides/sources/",
    ),
    grant(
        "svk",
        "physical-flow",
        "Source: Svenska kraftnät (data.svk.se), CC BY 4.0. Information only; not for grid operation.",
        "https://creativecommons.org/licenses/by/4.0/",
        "https://data.svk.se/about",
    ),
    grant(
        "fingrid",
        "physical-flow",
        "Source: Fingrid / data.fingrid.fi, license CC BY 4.0. Datasets 60 and 61, sign reversed to show direction from Sweden.",
        "https://creativecommons.org/licenses/by/4.0/",
        "https://data.fingrid.fi/en/about",
    ),
    grant(
        "energinet",
        "physical-flow",
        "Source: Energinet (www.energidataservice.dk), ElectricityProdex5MinRealtime, CC BY 4.0; preliminary.",
        "https://creativecommons.org/licenses/by/4.0/",
        "https://www.energidataservice.dk/tso-electricity/ElectricityProdex5MinRealtime",
    ),
    grant(
        "esett",
        "settlement-consumption",
        "Source: eSett Open Data, CC0; summed to Swedish market days.",
        "https://creativecommons.org/publicdomain/zero/1.0/",
        "https://opendata.esett.com/",
    ),
    pending(grant(
        "jao",
        "nordic-max-exchange",
        "JAO Publication Tool, Nordic capacity calculation region.",
        "https://www.jao.eu/terms-conditions",
        "https://publicationtool.jao.eu/nordic/",
    )),
    grant(
        "scb",
        "monthly-use",
        "Source: Swedish Energy Administration, via Statistics Sweden (SCB), table TAB78, CC0.",
        "https://creativecommons.org/publicdomain/zero/1.0/",
        "https://www.scb.se/en/services/open-data-api/",
    ),
    scoped(
        PRIVATE_LIVE_EUROPE_SCOPE,
        "rebase-entsoe",
        "day-ahead-price",
        "ENTSO-E Transparency Platform, via Rebase Grid API. Private use; not licensed for republication.",
        ENTSOE_TERMS,
        "https://grid.rebase.energy/docs/v1/guides/sources/",
    ),
    scoped(
        PRIVATE_LIVE_EUROPE_SCOPE,
        "rebase-entsoe",
        "physical-flow",
        "ENTSO-E Transparency Platform, via Rebase Grid API.",
        ENTSOE_TERMS,
        "https://grid.rebase.energy/docs/v1/guides/sources/",
    ),
    scoped(
        PRIVATE_LIVE_EUROPE_SCOPE,
        "rebase-entsoe",
        "transfer-capacity",
        "ENTSO-E Transparency Platform, via Rebase Grid API.",
        ENTSOE_TERMS,
        "https://grid.rebase.energy/docs/v1/guides/sources/",
    ),
    scoped(
        PRIVATE_LIVE_EUROPE_SCOPE,
        "rebase-jao",
        "transfer-capacity",
        "JAO Publication Tool (Nordic and Core capacity calculation regions), via Rebase Grid API. Private use.",
        "https://www.rebase.energy/terms-of-service",
        "https://grid.rebase.energy/docs/v1/guides/sources/",
    ),
    scoped(
        PRIVATE_LIVE_POWER_SCOPE,
        "rebase-energinet",
        "generation",
        "Energinet via Rebase Grid API, ElectricityProdex5MinRealtime, CC BY 4.0. Preliminary production by plant class.",
        "https://creativecommons.org/licenses/by/4.0/",
        "https://www.energidataservice.dk/tso-electricity/ElectricityProdex5MinRealtime",
    ),
    scoped(
        PRIVATE_LIVE_POWER_SCOPE,
        "entsoe",
        "generation",
        "ENTSO-E Transparency Platform. Private use; not licensed for republication.",
        ENTSOE_TERMS,
        "https://transparency.entsoe.eu/",
    ),
    scoped(
        PRIVATE_LIVE_POWER_SCOPE,
        "rebase-entsoe",
        "generation",
        "ENTSO-E Transparency Platform, via Rebase Grid API.",
        ENTSOE_TERMS,
        "https://grid.rebase.energy/docs/v1/guides/sources/",
    ),
    scoped(
        PRIVATE_LIVE_POWER_SCOPE,
        "rebase-entsoe",
        "total-load",
        "ENTSO-E Transparency Platform, via Rebase Grid API.",
        ENTSOE_TERMS,
        "https://grid.rebase.energy/docs/v1/guides/sources/",
    ),
    scoped(
        PRIVATE_LIVE_POWER_SCOPE,
        "rebase-esett",
        "settled-production",
        "Source: eSett Open Data, CC0, via Rebase Grid API; summed to Central European market days.",
        "https://creativecommons.org/publicdomain/zero/1.0/",
        "https://opendata.esett.com/",
    ),
    scoped(
        PRIVATE_LIVE_POWER_SCOPE,
        "rebase-svk",
        "frequency",
        "Source: Svenska kraftnät via Rebase Grid API. CC BY 4.0 listed by Rebase, not confirmed at source. Private use; information only, not for grid operation.",
        "https://grid.rebase.energy/docs/v1/guides/sources/",
        "https://data.svk.se/about",
    ),
    scoped(
        PRIVATE_LIVE_POWER_SCOPE,
        "rebase-mavir",
        "frequency",
        "Source: MAVIR, via Rebase Grid API. Existing private API use only; upstream retention terms need confirmation.",
        "https://www.rebase.energy/terms-of-service",
        "https://grid.rebase.energy/docs/v1/guides/sources/",
    ),
    scoped(
        PRIVATE_LIVE_POWER_SCOPE,
        "rebase-bmrs",
        "frequency",
        "Contains BMRS data © Elexon Limited copyright and database right 2026–2027. Via Rebase Grid API.",
        "https://www.elexon.co.uk/data/balancing-mechanism-reporting-agent/copyright-licence-bmrs-data/",
        "https://grid.rebase.energy/docs/v1/guides/sources/",
    ),
    scoped(
        PRIVATE_LIVE_POWER_SCOPE,
        "rebase-eirgrid",
        "frequency",
        "Supported by EirGrid Group Data. Via Rebase Grid API.",
        "https://www.smartgriddashboard.com/all/open-data-license/",
        "https://grid.rebase.energy/docs/v1/guides/sources/",
    ),
    scoped(
        PRIVATE_LIVE_EUROPE_SCOPE,
        "entsoe",
        "day-ahead-price",
        "ENTSO-E Transparency Platform. Private use; not licensed for republication.",
        ENTSOE_TERMS,
        "https://transparency.entsoe.eu/",
    ),
    scoped(
        PRIVATE_LIVE_EUROPE_SCOPE,
        "entsoe",
        "physical-flow",
        "ENTSO-E Transparency Platform. Private use; not licensed for republication.",
        ENTSOE_TERMS,
        "https://transparency.entsoe.eu/",
    ),
    scoped(
        PRIVATE_LIVE_EUROPE_SCOPE,
        "entsoe",
        "transfer-capacity",
        "ENTSO-E Transparency Platform. Private use; not licensed for republication.",
        ENTSOE_TERMS,
        "https://transparency.entsoe.eu/",
    ),
];

pub(crate) fn can_cache_live() -> bool {
    let registry = private_live_registry();
    GRANTS.iter().any(|grant| {
        [super::Operation::Retain, super::Operation::ReadApi]
            .into_iter()
            .all(|op| {
                registry
                    .authorize(grant.key, &Viewer::local_owner(), op, |_| ())
                    .is_ok()
            })
    })
}

pub fn private_live_registry() -> Registry<'static> {
    Registry::new(&GRANTS)
}

impl Viewer<'static> {
    /// The operator of a private instance. Construct only behind the
    /// bind and Host checks; this is not authentication.
    pub(crate) fn local_owner() -> Self {
        Viewer(Some(COHORT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rights::Operation;

    const SOURCE_CATALOG: &str = "frontend/src/dashboard/source-catalog.json";

    // Only the already-public, reviewed source descriptions are projected into
    // the static UI catalogue. No observations, enabled providers, keys,
    // permissions, private configuration or cohort identifiers are exported.
    fn source_catalog() -> String {
        let mut rows: Vec<_> = GRANTS.iter().collect();
        rows.sort_by_key(|grant| (grant.key.provider, grant.key.series, grant.key.scope));
        let catalog: Vec<_> = rows
            .into_iter()
            .map(|grant| {
                serde_json::json!({
                    "provider": grant.key.provider,
                    "series": grant.key.series,
                    "scope": grant.key.scope,
                    "audience": match grant.audience {
                        AudiencePolicy::Public => "public",
                        AudiencePolicy::Restricted(_) => "owner-only",
                    },
                    "credit": grant.credit,
                    "eligibility": if pending_reason(grant.key.provider, grant.key.series).is_some() { "pending-review" } else if conditional_reason(grant.key.provider, grant.key.series).is_some() { "conditional-private" } else { "reviewed" },
                    "limitation": pending_reason(grant.key.provider, grant.key.series).or_else(|| conditional_reason(grant.key.provider, grant.key.series)),
                })
            })
            .collect();
        serde_json::to_string_pretty(&catalog).unwrap() + "\n"
    }

    #[test]
    #[ignore = "Explicitly regenerates the static source catalogue"]
    fn export_source_catalog() {
        std::fs::write(SOURCE_CATALOG, source_catalog()).unwrap();
    }

    #[test]
    fn source_catalog_is_up_to_date() {
        assert_eq!(
            std::fs::read_to_string(SOURCE_CATALOG).unwrap_or_default(),
            source_catalog(),
            "run just sources and commit the regenerated catalogue"
        );
    }

    #[test]
    fn only_the_local_owner_can_read_private_values() {
        let registry = private_live_registry();
        for entry in &GRANTS {
            for operation in [Operation::Ingest, Operation::ReadApi, Operation::Display] {
                assert!(
                    registry
                        .authorize_at(
                            entry.key,
                            &Viewer::anonymous(),
                            operation,
                            REVIEWED_AT,
                            |_| ()
                        )
                        .is_err()
                );
                assert!(
                    registry
                        .authorize_at(
                            entry.key,
                            &Viewer::local_owner(),
                            operation,
                            REVIEWED_AT,
                            |_| ()
                        )
                        .is_ok()
                        == pending_reason(entry.key.provider, entry.key.series).is_none()
                );
            }
            assert!(
                registry
                    .authorize_at(
                        entry.key,
                        &Viewer::local_owner(),
                        Operation::ReadApi,
                        REVIEW_EXPIRES_AT,
                        |_| ()
                    )
                    .is_err()
            );
        }
    }
}
