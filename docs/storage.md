# Local interval store

The Rust `domain` and `store` modules form the ingestion boundary, not a public data endpoint. The original demonstration still runs against synthetic fixtures alone. No provider credentials or observations are required to run the storage tests.

- Call `Store::open(path)` once per process on a **local** writable filesystem. This applies the embedded migration, enables foreign keys and WAL, and opens one writer and at most four read-only connections. Cloning the handle shares these limits. Unknown database versions are rejected.
- Use dated `map_zone` aliases for reshaped bidding zones. Internally stable zone IDs are not necessarily ISO country codes. A signed net flow is normalized by `BorderId::orient` **before** ingestion. Reciprocal representations of a net series use the same normalized source-series ID. Separate meters, transport capacity and commercial schedules must not be added to actual flow.
- An observation covers a UTC half-open interval with the native resolution in seconds. A value of 1 in the fixed-point representation means **0.001 MW**, **0.001 MWh** or **0.001 currency units/MWh**, as selected by its metric. Store both the currency and the source. Adaptors must document rounding; never implicitly convert a currency. A number, a reported missing observation, and no observation are three distinct states. Freshness is assessed against source cadence at read time.
- Call `ingest` only for an authorized, successful fetch. Store a complete batch and its exclusive-end checkpoint together. Failures roll back the entire batch. Old overlapping fetches cannot move a checkpoint backwards. Use distinct checkpoint streams for distinctly ordered jobs.
- A repeat poll preserves original first-seen time. Corrected rows are immutable new local revisions. Numeric upstream revisions rank first, then publication time, then first-seen and local revision; adapters must use a consistent revision policy per source-series ID. With neither publication nor revision metadata the store can detect adjacent identical content, not distinguish a stale replay from a real correction; backfill must respect this limitation.
- `at(key, delivery_time, as_of)` uses both publication (if known) and first-seen cutoffs. A day-ahead price can be known **before** delivery. Data rights are independent of historical knowledge time: apply current retention and display authorization in the calling layer, **not** inside a historical query. The read result contains source, quality, policy version and implementation provenance; it is not automatically publishable.

Tests are offline with synthetic samples: build frontend assets as in the main README, then run `cargo test --locked --test domain_store`. The current scope excludes HTTP history, retention/backup jobs, and actual providers.

## Audit invariants

An existing SQLite file must match the initialized schema version and exact
embedded schema (including tables, constraints and triggers) in a read-only
preflight before the application requests a writer or WAL. A new database is
reserved using an atomic create-new operation; unrelated, empty, modified-schema
or unsupported-version files are rejected without migration or journal changes.
Every actual writer and reader connection is checked against the same schema
signature again when opened or replaced; only an approved writer requests WAL.

An indexed series ID alone is not trusted: reads and conflicting inserts must
match each stored provider, upstream series, metric, geography, direction,
currency and native-resolution field as well as the derived canonical ID.
A mismatched row cannot supply authorized values or advance a checkpoint.

Provider ingestion requires the exact native UTC-grid window and explicitly
typed one-off versus scheduled purpose. Each observation is aligned to its
native resolution within that requested window and the checkpoint equals its
exclusive end. Scheduled batches cover every native period (explicit reported
missing rows count, silence does not), with no gap from the previous successful
cursor; the continuity check and write happen in the same writer transaction. An
existing scheduled cursor without every exact planned series still present is
corruption, not permission to skip ahead.
Corrections may overlap successfully completed windows. One-off sparse imports
are advisory, not coverage guarantees. Purpose is part of the cursor key to
prevent collisions; old untyped cursors are retained but no longer trusted or
resumed. Scheduled runs restart at their configured starting boundary and
replay existing observations idempotently rather than accepting a possibly
gapped older cursor.

## Named electrical connections (schema V3)

`Metric::ActualNamedLinkFlow(NamedLink)` is a **single connection**, not an
entire bidding-zone border. `NamedLink::new` requires a stable link ID, a
canonical `BorderId`, and the measurement end (one of those two endpoints).
Positive quantities still mean canonical A→B, independent of which end was
measured. Opposite-end measurements can differ through losses and sampling;
never conflate them, a commercial exchange, or a full pair total.

V3 is additive: `series.named_link` and `series.measurement_end` are both NULL
for every legacy row. A coupled CHECK permits non-NULL identity only for the
physical-flow storage shape with a valid endpoint, and the measurement end
references `zones`. The typed metric determines the full identity: old IDs and
planned cursor strings remain byte-for-byte unchanged; named links append
collision-free link and measurement-end identifiers. Every V3 query and
conflicting insert matches both fields (NULL for ordinary series) as well as
all pre-existing exact fields. A corrupt or mislabeled target cannot return a
value or advance its cursor. Separate source-product IDs remain separate even
when link, endpoints, and intervals coincide.

A writer transaction upgrades only an exact initialized V1 or V2 schema to V3;
new files initialize V3. The current read-only runtime accepts exact V1/V2/V3
schemas without migrations. V1/V2 can read legacy series but fail closed for
named-link targets; no grant makes those missing metadata fields available.
The persisted history descriptor for a named link adds `geometry` with
`kind: named_link`, `link_id`, canonical `a`/`b`, and `measurement_end`. Legacy
descriptors remain unchanged. Named-link series may declare an expected delay
up to 31 days; the original catalog's bound stays seven days. Provider transports call `Store::authorize_import` before any upstream request: it requires a writer, compatible schema and exact current grants. Read-only checkpoint queries use `authorize_fetch` without a writer. No named-link
provider grants, catalog entries, transport activation, or aggregation are
added by this storage boundary.

See [staged named-link integration](named-link-integration.md) for subsequent
NESO rights, local-day import and frontend work. Regression fixtures in
`tests/named_links.rs` are entirely invented and use test-only grants.

## Crash and online snapshot regression

`cargo test --locked --test writer_crash -- --nocapture` runs an invented-only
fixture in a fresh temporary directory. The test binary starts its own child
process using the real `Store` writer, commits one synthetic row and cursor,
then begins a larger transaction. Independent zero-timeout SQLite lock probes
prove the writer is active before **and after** a consistent `VACUUM INTO`
snapshot through a read-only source connection. The test forcibly terminates
only that child (no graceful Store close), verifies the committed cursor and
row are intact and no partial batch escaped, checks SQLite integrity, and
reopens/advances both the recovered database and completed backup via `Store`.
The subprocess helper is test-only; there are no production crash hooks, actual
provider requests or operator data. It is not a power-loss certification.

SQLite documents [VACUUM INTO](https://sqlite.org/lang_vacuum.html#vacuum_with_an_into_clause)
as a consistent live database snapshot, not an ordinary filesystem copy. An
interrupted backup may be incomplete: keep new private output paths, verify
integrity/restore before replacing any existing copy, and follow the
[container persistence guide](container-persistence.md). The regression does
not install a recurring backup job or operator backup command.
