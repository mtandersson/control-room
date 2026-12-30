# Provider data rights boundary

The default executable serves an independent synthetic dashboard and has no
provider network connections, retained-history access or data-provider keys.
A successful API-token login, an anonymous data URL or a local/private network
does not permit publication. Real-data activation requires separate reviewed
evidence and an explicit trusted server-side opt-in.

## Enforced policy

- The default registry is empty. A grant names exact provider, upstream
  series, and canonical metric/target/resolution scope (see `series_scope`),
  intended audience, evidence, attribution, review and expiry times and each
  allowed operation. No wildcards or duplicate rule fallback. Review expires
  at current UTC time, even when viewing old delivery or knowledge times.
- Browser-readable raw values require both display and export permissions,
  plus applicable retention permission. A chart-only route is not inherently
  exempt just because its queries are bounded. Derivative output requires
  permission over every input. No independent bulk-download endpoint or
  derivative publisher is enabled.
- The SQLite store denies provider ingestion, cursor reads and observation
  egress by default. The opt-in one-off importer and scheduled pilot jobs
  check `Store::authorize_fetch` for every exact planned series before sending
  a request, then call `ingest_provider_window` (or its narrowly documented-gap
  variant). The store checks rights again before writing/committing and rejects
  observations outside the planned set; only a successfully covered native
  scheduled window may advance its durable checkpoint. Missing provider rows
  do not become zero or synthetic values. The synthetic write API is a trusted
  application-generated path, not an importer or request handler, and requires
  the reserved `synthetic:` source prefix; provider identities cannot be
  relabeled as synthetic.
- The store's raw-value query checks current retention and read/API rights
  before selecting rows and again before returning a provider value, and
  supplies reviewed attribution for allowed data only. Unlicensed values
  look absent; provider cursors and alias mappings are not exposed as public
  metadata. The provider cursor API is internal to the trusted scheduler,
  with each stream bound without collisions to the sorted/deduplicated exact
  planned series keys. Existing provider alias maps cannot be written through
  the unscoped synthetic path.
- The opt-in persisted `/api/v1/persisted/capabilities`, `/snapshot` and
  `/series` routes apply the current server-selected registry to exact catalog
  members, carry reviewed source credit and native measurement/revision
  provenance, and send `Cache-Control: no-store`. Expired, restricted or
  unconfigured series cannot reveal raw values or restricted coverage metadata.
  The independent demo endpoints never read provider observations. The
  historical view uses only the authorized retained series, with no synthetic
  substitution or simultaneous-source summation. The UI distinguishes native
  period, preliminary quality, explicit missing/zero, documented gaps, and
  last-known (not current) readings. See [persisted history](persisted-history.md)
  and [historical observations view](historical-frontend.md).

## Runtime credentials and diagnostic safety

Secrets are runtime values. `Confidential<String>::from_env` reads a fixed
adapter-selected environment variable only when used, rejects missing/blank
values with an opaque error, and does not serialize the result. The
`Confidential<T>` wrapper redacts the **entire** request URL, error or secret
from Debug and Display rather than trying to strip known query parameters.
The anonymous Nordic pilot sources require no key. A provider-specific secret
may only be supplied to an independently authorized, fixed HTTPS upstream
request; never embed it in web assets, repository source, logs, test fixtures
or public application query strings. Raw upstream payloads and private local
paths do not appear in application diagnostic output. The Docker build context
also excludes common named secret and credential files recursively; keep
secrets outside the source checkout because no filename rule can identify every
possible secret.

The disconnected [direct ENTSO-E transport](entsoe-direct-pilot.md) reserves
`CONTROL_ROOM_ENTSOE_TOKEN` for a future entitled server runtime. Its
production reviewed-pilot registry is empty and no executable route, job or
provider grant activates it. Even inside the transport, the credential
callback can read the environment only after an exact reviewed pilot and both
independent directional Ingest, Retain and Derive rights pass; rights are
rechecked after waits, before requests and after receipt. The HTTP client is
restricted to the fixed HTTPS endpoint with no proxy, redirects or internal
retries; the full token-bearing URL is wrapped in `Confidential`, and transport
errors discard upstream diagnostic content. The mock tests verify denial
before credential loading or any request, exact bounded reciprocal URL
construction and whole-URL redaction. Supplying a token alone cannot enable
this candidate. It has not made real provider requests or read a real token;
no directional responses, net values, prices or new rights have been
activated or persisted. Future bilateral reconciliation and raw public
output require separate independently reviewed source rights and semantics.

Current tests exercise default denial, exact scope and expiry, ingest-only
versus display/export rights, atomic writes, restricted/corrupt metadata,
synthetic namespace protection, redacted credential-bearing URL and error
formatters, and no-cache persisted routes. The separate Chromium regression
creates a throwaway database containing invented readings only, verifies
allowed and denied history routes and absence of external provider requests.
No tests require actual provider credentials or real network access to a data
provider. No authenticated restricted-audience runtime is implemented.

Future providers and arbitrary public redistribution remain denied until
independently reviewed. Applicable retention periods, physical deletion or
backup revocation procedures, and any wider export, derivative output,
restricted-audience access or caching require separate review and work. A
registry expiry blocks access now; it is not itself a physical deletion of
previously permitted data. No credentials or real provider grants are active
by default.

## Reviewed opt-in physical-flow import and display

Checked 30 December 2026; re-review due 30 December 2027 (a conservative project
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
  DK2–SE4 Sweden-exchange field, 5-minute native periods. The reviewed adapter
  preserves preliminary SCADA quality; official metadata and an independent matched
  interval check establish sign and Bornholm inclusion (see
  [flow adapters](flow-adapters.md)). It never adds the separate Bornholm
  component.
- [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) permits redistribution
  and adaptation with appropriate attribution, indication of changes and no
  implied endorsement. The reviewed `physical_flow_ingest_registry()` permits
  only ingest and retention; a separately selected server-side
  `physical_flow_public_registry()` permits display and exact raw API/export
  for just these three series, with credited source URL, licence and
  normalization disclosure. The separate opt-in history
  routes use exactly this registry and include reviewed credit, measurement
  interval, quality (including preliminary Energinet readings), age and
  knowledge-time provenance; unknown values remain missing. Derivative output
  beyond normalization remains disabled as a conservative scope choice. Prices are still denied.

The opt-in registries are explicit trusted server-side selections and cannot
be obtained via a query argument. The `import-flow` command selects the
ingestion/retention registry for a bounded historical window; the
`scheduled-flow` command selects it for explicitly configured recent pilot
jobs. Neither enables raw provider egress by default. To enable attributed
read-only history, configure both `CONTROL_ROOM_ENABLE_PUBLIC_FLOWS=1` and
`CONTROL_ROOM_PERSISTED_DB` pointing at an existing initialized absolute local
SQLite file. An explicit scheduled process may share one Store and this
public registry only when its configured absolute database path matches the
read setting; unlike standalone read-only mode, scheduled startup may initialize
its configured database. See [one-off importer](flow-adapters.md), [scheduler](scheduler.md)
and [persisted history](persisted-history.md) for precise usage and constraints.
Default demo mode requires neither setting, database nor upstream access.

The initial registry rights review and its tests made no observation requests.
Later explicitly authorized bounded, private pilot smoke imports validated
native intervals and direction against the official sources. The public source
repository contains no actual provider observation database or raw captured
response; opt-in runtime access does not imply publication beyond the exact
reviewed series or authorization for prices.
