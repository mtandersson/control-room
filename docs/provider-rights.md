# Provider data rights boundary

The initial process serves its independent generated demo only. A successful
API-token login, an anonymous data URL or a local/private network does not
permit publication. Real-data activation requires separate reviewed evidence.

- The static registry starts empty. A grant names exact provider, upstream
  series, and canonical metric/target/resolution scope (see `series_scope`),
  intended audience, evidence, attribution, review and expiry times and each
  allowed operation. No wildcards or duplicate rule fallback. Review expires
  at current UTC time, even when viewing old delivery or knowledge times.
- Browser-readable raw values require both display and export permissions.
  A chart-only route is not inherently exempt just because its queries are
  bounded. Any narrower machine-readable transport must be separately reviewed
  and enforced. Derivative output requires permission over every input.
- The SQLite store denies provider ingestion, cursor reads and observation
  egress by default. A future real-data scheduler checks
  `Store::authorize_fetch` for every planned series before sending a request,
  then calls `ingest_provider_window` (which checks again before writing/committing
  and rejects observations outside the planned set). The store never treats
  a provider row as synthetic merely because its source is unavailable.
  The synthetic write API is a trusted application-generated path, not an
  importer or request handler, and requires the reserved `synthetic:` source
  prefix; real provider identifiers cannot be relabeled as synthetic. There is deliberately no network adapter
  invocation in this prototype.
- The store's raw-value query checks current retention and read/API rights
  before selecting rows and again before returning a provider value, and
  supplies reviewed attribution for allowed data only. Unlicensed values
  look absent; provider cursors and alias mappings are not exposed as public
  metadata. The provider cursor API is internal to the trusted scheduler,
  with each stream bound without collisions to
  the sorted/deduplicated exact planned series keys. Existing provider alias
  maps cannot be written through the unscoped synthetic path.
- Secrets are runtime values; the `Confidential` wrapper hides the full
  request URL/error/secret from Display and Debug. No keys in generated web
  assets, source, logs, real-response fixtures or public query strings.

Before live provider activation, integration must exercise the actual
scheduler, snapshot/history, exports, metadata, logs and cached-output
paths, enforce applicable data-retention periods and deletion/revocation
(including backups), bind source rights/attribution to all returned rows,
and avoid shared caches for restricted data. No restricted audience is
usable absent a real authenticated-entitlement implementation. No real
provider grant is active by default; no credentials are shipped. No actual provider-data
export, cache or network path is added by the registry/store work.

## Reviewed opt-in physical-flow import and display

Checked 29 December 2026; re-review due 29 March 2027 (a conservative project
control, not an expiration of CC BY 4.0). The default registry remains empty.

- Svenska kraftnät [Physical Power Flows resource](https://data.svk.se/dataset/net_cross_border_physical_flows/resource/4aa94b88-9f42-4f0a-a6a8-8e47aadc782a):
  both resource and dataset explicitly list CC BY 4.0; the named attribution
  text acknowledges Svk's business units. The dataset specifies 15-minute
  resolution and daily publication. Opt-in scope is exactly SE3–SE4 and
  DK2–SE4; no absent sample is manufactured. The portal's [usage conditions](https://data.svk.se/about)
  permit analysis, development and visualization but expressly exclude operational
  decisions and grid operations, as well as time- or safety-critical functions.
  Preserve the informational-only notice in each Svk public response. Its [API
  guide](https://data.svk.se/blog/api_guide) encourages a retained local data
  layer rather than upstream requests for each browser interaction.
- Energinet [terms](https://www.energidataservice.dk/terms-and-conditions):
  published datasets generally use CC BY 4.0; specified price and gas data
  are excluded. [ElectricityProdex5MinRealtime](https://www.energidataservice.dk/tso-electricity/ElectricityProdex5MinRealtime)
  exchange data is not one of those exclusions. Credit Energinet and identify
  transformations; no implied endorsement. Opt-in scope is exactly the
  DK2–SE4 Sweden-exchange field, 5-minute native periods. Adapter must establish
  correct sign/coverage, including Bornholm, separately from this rights review.
- [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) permits redistribution
  and adaptation with appropriate attribution, indication of changes and no
  implied endorsement. The reviewed `physical_flow_ingest_registry()` permits
  only ingest and retention; a separately selected server-side
  `physical_flow_public_registry()` permits display and exact raw API/export
  for just these three series, with credited source URL, licence and
  normalization disclosure. No route activates this registry yet. Future
  handlers must include the credit with each real value, measurement interval,
  quality (including preliminary Energinet readings) and data age; unknown
  values remain missing. Derivative output beyond normalization remains
  disabled as a conservative scope choice. Prices are still denied.

The opt-in registry is an explicit trusted server-side selection and cannot
be obtained via a query argument. No request was made to retrieve real
provider observations during this rights review or its tests.
