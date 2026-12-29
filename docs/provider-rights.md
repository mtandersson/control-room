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
  then calls `ingest_provider` (which checks again before writing/committing
  and rejects observations outside the planned set). The store never treats
  a provider row as synthetic merely because its source is unavailable.
  The synthetic write API is a trusted application-generated path, not an
  importer or request handler. There is deliberately no network adapter
  invocation in this prototype.
- The store's raw-value query checks current retention and read/API rights
  before selecting rows and again before returning a provider value, and
  supplies reviewed attribution for allowed data only. Unlicensed values
  look absent; provider cursors and alias mappings are not exposed as public
  metadata. The provider cursor API is internal to the trusted scheduler,
  with a separate stream per exact planned batch. Existing provider alias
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
provider grant or credential is shipped here. No actual provider-data
export, cache or network path is added by the registry/store work.
