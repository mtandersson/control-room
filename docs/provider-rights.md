# Provider data rights

Every real value passes a register of reviewed grants, `src/rights/private_live.rs`,
before it is fetched, stored or served.

- A grant names the exact source, series and scope, who may see it, the
  attribution and terms, and the date the review expires. There are no wildcards;
  what is not listed is denied, and so is an ambiguous entry.
- All grants are restricted to the local owner. Nobody else can be granted access
  through a request, and there is no application login. The [owner-only network
  boundary](private-access.md) must prevent any other requester from reaching
  private handlers.
- After the review date the values are no longer read or shown, including stored
  ones, until the terms have been read again and the date is moved.

The dashboard's Sources view is a static catalogue of the reviewed source
names, series, scopes, attribution and terms, generated from the registry.
It contains no account configuration, observations or active-reader state.
After editing the grants, run `just sources` (with the frontend already built)
and commit the generated catalogue; the Rust tests verify it matches exactly.
Compact contextual credits retain required visible attribution and full terms;
the catalogue is not a new rights decision.

What the sources would allow in public is in the
[public release review](public-release-review.md), and the research behind it in
[data sources](data-sources.md) and [price sources](price-source-decision.md).
That a source answers without a key, or accepts one, says nothing about the right
to publish.

## Keys

`Confidential` holds a key and prints as `[REDACTED]`. Transport errors are
dropped rather than logged, because they can contain the address with its query.
Keep keys in the environment or in `.env`, which git and the container build
ignore, and never in source, tests or web assets.

## Source-specific eligibility (reviewed 1 January 2027)

The static catalogue distinguishes reviewed routes, pending routes and existing mediated private-use routes whose account/retention terms still require confirmation.
A pending route is not an accusation that the provider prohibits all private use;
it means this implementation does not have evidence for its complete automated
collection, retention, private display/export and derivative pipeline. Existing
raw observations are left intact in the local database, but excluded from the
application's figures, stored-data catalogue, queries, exports and coverage.
Do not publish them. Review retention/disposition with the applicable rights
holder before other use. Missing measurements are unknown, not zero. A pending
route does not make unrelated grants invalid; credentials do not override it.

| Exact route / series | Evidence and decision | Evidence needed to enable |
|---|---|---|
| OPEM day-ahead price | [OPEM information terms](https://www.opem.md/tranzactionare-produse/6) allow attributed non-commercial use but restrict modification. This reader converts native prices into EUR and makes derived charts. Pending, including historical EUR conversion. BNM rate has separate permission and remains available. | Written or published authorization for automated XML retrieval, stored copies, currency conversion, aggregation and owner-only output. |
| Direct JAO Nordic maximum exchange | [JAO Section A](https://www.jao.eu/terms-conditions) permits legitimate internal/research use but prohibits automated bot collection from its information systems; Section B explicitly discusses authorized restricted API tokens. [Nordic RCC, 15 September 2026](https://nordic-rcc.net/flow-based/qa-post-go-live/) confirms Nordic PuTo data can be used and redistributed; its 10 November answer recommends the monitoring API. Data reuse permission does not by itself resolve the access-method conflict. The unauthenticated direct periodic collector is pending. | Endpoint-specific automated-access exception/authorization for the public Nordic maximum-exchange reader, consistent with JAO's terms and applicable limits. |
| Rebase-mediated JAO Nordic/Core capacity | **Retained, owner only.** Rebase [Grid API](https://www.rebase.energy/grid-api) identifies JAO and explicitly offers raw data through programmatic API access; [general Terms of Service](https://www.rebase.energy/terms-of-service) §§4.1, 5.3, 5.4 distinguish intended internal usage and offered API access from external redistribution and platform scraping. Nordic RCC data permission and JAO's legitimate internal use provisions support continued private use through this separate API. The project makes no direct JAO access for this route and does not infer a licence for public display or bulk external redistribution. | Re-evaluate the exact mediated contract and upstream scope if terms change; no public grant. |
| Direct EPİAŞ day-ahead price | [Technical API documentation](https://seffaflik.epias.com.tr/electricity-service/technical/en/index.html) describes authenticated access, not an account's licence for retention/transform/display. Pending even if credentials exist. | Applicable account terms for automated retrieval, retained native price, currency conversion and owner-only display/export. |
| Rebase-mediated EPİAŞ generation and total load | Rebase offers the route and internal use under its general terms; not a direct EPİAŞ login. However those terms recognize third-party rights, and the upstream reuse/retention terms for these series remain unverified. **Existing private API use preserved conditionally**; no new retention scope, external redistribution or public access. | Confirm applicable Grid API account and upstream data entitlement through Rebase, including retention, derived private views and export. |
| Rebase-mediated MAVIR frequency | Public Rebase product identifies MAVIR; Rebase internal-use/API terms are evidence of route access, not confirmation of MAVIR retention and reuse. [MAVIR legal information](https://www.mavir.hu/web/mavir/impresszum) did not establish the needed licence during the review. **Existing private API use preserved conditionally**; no new retention scope, external redistribution or public access. | Confirm applicable Grid API account and MAVIR terms or provider confirmation of the specific mediated frequency data retention/reuse; alternatively a separately reviewed real Continental Europe measurement source. |

Rebase's old detailed [source-list link](https://grid.rebase.energy/docs/v1/guides/sources/)
was inaccessible in this review, but its public Grid API product page did
identify JAO, EPİAŞ and MAVIR. General terms are written for a registered legal
entity and may not be the specific Grid API account agreement; operator should
confirm the applicable offer/account terms. No provider data endpoint, key,
account or production database was accessed to establish these conclusions.

Withholding direct JAO affects the distinct SouthWest Link capacity shown in
the Sweden panel; Nordic/Core capacity from Rebase remains supported, as do
other reviewed ENTSO-E and Litgrid capacity measures. Moldova and Türkiye national prices are unavailable. Existing mediated Türkiye production/load and CESA frequency continue for private internal use only, subject to operator verification before release. Other synchronous-area measurements remain available.
The [ENTSO-E technical note](https://www.entsoe.eu/news/2019/05/28/entso-e-technical-report-on-the-january-2019-significant-frequency-deviations-in-continental-europe/)
points to Swissgrid/Amprion for actual Continental European frequency; no
already reviewed machine-readable equivalent is registered, so if the existing CESA feed must later be withheld, no substitute or nominal frequency will be manufactured.

A future change must be a dated, exact rights review and tests, not an
environment override. Public software and dependency-cache artifacts do not
include any source observations and do not authorize a public data service.

### Operator acceptance before 1.0 (#388 / #380)

- Confirm that the actual Grid API account's terms allow intended automated private access and retention of reviewed mediated series, including JAO, EPİAŞ and MAVIR, under the specific offer; the general contract §§2.1, 4.1, 5.3 and 5.4 supports this interpretation.
- Confirm upstream retention and locally derived/private export conditions under §4.2; §13.5 ends rights when the agreement terminates. Establish the data handling/retention rule for expiry or termination before declaring release cleared. Until then retain the *existing* private-use scope, not a new or broader grant. If contrary account/source conditions emerge, suspend the affected route and hide its stored observations immediately; do not turn off other sources or invent substitutes.
- This check is an outstanding owner/rights-holder confirmation, not evidence that these mediated API uses are prohibited. No provider has been contacted.
