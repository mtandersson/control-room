# NESO named-link one-off import pilot (#70)

**Not wired to the executable.** This stage provides an exact typed, one-day
import boundary and separate explicit policy registries. It does not activate
any source at startup, implement a live HTTP client, create a CLI importer,
broaden the default historical catalog, start a scheduler, or expose a public
named-link endpoint. Transport tests use invented fixture responses only. A
future actual private smoke and any read-catalog mount require their own review.

## Exact checked product and named-link scope

The [NESO source decision](neso-flow-candidate.md) describes the source's
separate 2026 archive and rolling preliminary products. This pilot allows only
four named connections in each, not the ten/nine available raw parser fields:

| Link ID | Canonical endpoints | NESO column | Canonical sign from positive GB import |
|---|---|---|---|
| `nemo-link` | BE, GB | `NEMO_FLOW` | unchanged |
| `britned` | GB, NL | `BRITNED_FLOW` | reversed |
| `north-sea-link` | GB, NO2 | `NSL_FLOW` | reversed |
| `viking-link` | DK1, GB | `VIKING_FLOW` | unchanged |

Mapping sources and evidence are recorded in [the named-link contract](named-link-integration.md).
`Metric::ActualNamedLinkFlow` identifies the individual link, canonical
endpoints and GB measurement end. The upstream series ID additionally contains
the actual CKAN resource UUID and field. Archive and daily are different
sources/products, not silently coalesced revisions and not independent links
whose values should be summed. The raw source is not a complete zone total.

Only the eight entries in `rights/neso.rs` are reviewed for this pilot. The
portal's [specific archive resource](https://www.neso.energy/data-portal/historic-demand-data/historic_demand_data_2026)
and [daily resource](https://www.neso.energy/data-portal/daily-demand-update/demand_data_update)
are within NESO-owned datasets explicitly marked NESO Open Data Licence. The
[licence](https://www.neso.energy/data-portal/neso-open-licence) permits
copying, adaptation, and public redistribution (including incorporating data
in products), provided the specified attribution and conditions accompany the
values. It excludes unauthorized third-party rights, forbids implied endorsement,
and requires regular checking for changes. Preserve exact attribution
**Supported by National Energy SO Open Data**, licence/source links, original
product identity, information-only notice and explicit signed-direction/UTC
normalization. A 30-day local evidence review expiry is not a licence expiry
or a substitute for checking current terms; the exact scope must be reviewed
before actual activation and renewed/revoked when applicable.

Separate registries:

- `neso_named_link_ingest_registry`: exact eight Ingest + Retain operations;
  no public display/export/read or derived value operations.
- `neso_named_link_read_registry`: exact eight Retain + Display + Export;
  allows attributed raw browser data under this separate read policy, but
  **does not authorize acquisition**. There is no mounted catalogue in this
  patch. A later explicit read-mode operation must select this reviewed
  registry and a typed link/product catalog, rather than inheriting rights
  from a provider name or granting access to the whole database.

Neither is selected by the default app or existing Nordic pilot. Both are
strictly exact product+link+meter+native interval (1800s) scopes. No named-link
aggregation/derivative grant is included. No raw price or other dataset is
covered. Parser-only provisional named-link scopes remain unentitled by both
registries; the typed pilot uses the Store's canonical `series_scope` instead.

## Manual import contract

The operator-facing future capability should be confined to a manually
selected `NesoPilot`, exact local date, and one existing approved/initialized
or safely created local SQLite file. The library function
`neso_pilot::import_day(&transport, &store, pilot, date)` calls the actual
Store's `authorize_import` (including writer availability and exact current
scope) before any request; the same check occurs between fixed package, schema
and projected Actual-only records requests and before committing. The Store's
current registry is the sole authority, not a second registry independently
supplied to the adapter. The Store validates the actual SQLite file/schema when opening its writer;
each retention transaction checks exact typed series identity and current rights.
An unrelated/read-only file cannot trigger a request. No way to pass arbitrary provider URLs or keys is added.

Require one fully elapsed London settlement day, exactly 46/48/50 distinct
native reported half-hour periods. The daily product is restricted before any
request to the documented rolling range (first day of the previous London
calendar month onward, no current or future incomplete day); the unresolved
publisher notice for 3–13 October 2026 is excluded from this pilot until
reviewed, without claiming every underlying value is invalid. The 2026 archive
remains a separate fixed-year source. Recheck date scope and rights between
requests and before committing. A source-reported explicit null is a missing
reading; true signed zero is a value; unknown omitted intervals, an empty day,
partial/truncated response, changed metadata/license, repeated or invalid
periods, wrong field or type all prevent the entire import. Preserve archive
Reported and rolling Preliminary quality; neither is guaranteed validated or
live. Local first-seen receipt is distinct from unknown provider publication
and revision (both remain unset). Do not use CKAN slot IDs or last-modified
resource dates as row-level upstream revisions. Store the exact canonical GB-end
flow and separate product; the database retains corrections under its existing
receipt-time contract.

The complete native day and its advisory OneOff checkpoint commit atomically.
No scheduled cursor is read or advanced. This intentionally rejects incomplete
rolling current days and unknown holes, rather than fabricating completeness;
future backfill/coverage disposition should be separately designed and verified.

For eventual live verification, independently review exact source/terms and
transport implementation (fixed HTTPS/no redirects or arbitrary query, no
implicit retries, modest shared request budget, streaming and decoded byte cap,
bounded deadlines and opaque errors). With authorization, choose one exact
named link and one recent complete local day in the corresponding resource,
issue no more than the fixed metadata/schema/records requests, verify count,
native times/sign and atomic retention without exposing individual values.
Do not enable scheduling, recurring requests, anonymous endpoints, derived
aggregation or deployment from that smoke alone. No actual provider requests
were made by this integration; all unit tests use invented source metadata and
values, temporary SQLite, and mock transport callbacks.
