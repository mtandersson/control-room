# Persisted history read adapter (not enabled by default)

The synthetic demo remains the default. This module adds a separate, optional
read-only router for an explicitly server-configured series catalog and a
rights-gated Store instance. It does not open a database, activate any provider,
send requests, replace the demo, or add a new public data grant.

Example embedding (with the same Store instance as the trusted importer; never
use a registry selected from a request parameter):

```rust,ignore
let app = control_room::http::router().merge(
    control_room::history::router(store, control_room::history::pilot_flow_catalog())?
);
```

The catalog includes exact approved keys for Svk's two historical flows and
Energinet's preliminary DK2–SE4 flow. Ingest-only or expired registries return
no data or provider-specific metadata. Only exact current display **and raw
export** rights, with retention permission, permit an HTTP response. Prices
are not in this catalog; they never fall back to invented or other market data.
Credit, terms, source link and modification/informational-use notices accompany
every allowed series. Requests cannot introduce a new series/provider. The
database's global local revision counter is deliberately not exposed because
it could reveal unrelated/restricted write activity.

## Requests

- GET `/api/v1/persisted/capabilities` lists the currently authorized catalog
  with fixed current knowledge time, per-series credit, and earliest_start /
  latest_end retained interval bounds (nullable). Bounds describe reported
  intervals, including explicit missing rows, not gap-free coverage or the
  availability of the value. No unauthorized metadata or data values appear.
- GET `/api/v1/persisted/snapshot?at=...&as_of=...`
  returns only the authorized members of the catalog, with their full native
  interval at the requested instant. Both parameters default to the current
  UTC time. A current interval may have no observation: a separately labeled,
  bounded last-known prior value is included if one exists. Its age and stale
  flag are evaluated at the requested time against the configured expected
  publication delay plus one native period. Never display it as the current
  value or convert it into a measured zero.
- GET `/api/v1/persisted/series?series_id=...&from=...&to=...&limit=...&as_of=...`
  returns native UTC intervals for one catalog ID. Request boundaries must be
  aligned to the series' resolution and form a nonempty half-open window no
  larger than 31 days. Limit defaults to 256 and may be reduced (minimum 1).
  Follow `next_from` if present, retaining the original `to` and the response's
  effective `as_of` for consistent knowledge-time pagination.
- Dates are bounded to 1970–2100; a future knowledge time is rejected. Delivery
  time may be in the future, but unavailable data are not forecast. Without
  `as_of`, the result uses the current time, including corrections already known
  at that time. A historical knowledge query requires both retained first-seen
  and publication times (where supplied) to precede/equal its cutoff.

Quantities are signed integer thousandths of the descriptor's unit; for price
the currency is explicit. No binary floats are used at the API boundary.
An available observation can have value 0 or a negative value. Missing samples,
explicit provider-reported missing values, and not-yet-expected intervals have
null quantities and distinct statuses. The response includes source revision,
quality, first-seen time, publication time when supplied, adapter/rights
version, and age of delivery interval relative to the selected knowledge time.
The not_yet_expected status is merely cadence-based; provider outage or availability
cannot be inferred from that flag. A five-minute Energinet bucket is
preliminary and is not an asserted settlement average.

## Limits and safety

One SQL bounded range lookup selects latest applicable revisions per interval,
using native interval indexes. At most 576 intervals are read per series
(snapshot fallback) and 256 points emitted per history page. The trusted catalog
contains at most 32 entries; a shared semaphore allows four active requests,
returning a generic 503 when busy. Responses carry Cache-Control: no-store; no
cached raw-value path or shared authenticated cache is implemented. An absent,
restricted or expired series returns the same generic 404, and denied catalog
members disappear from snapshot results. Rights are evaluated again after
database reads and immediately before response construction.

A separate [historical observations view](historical-frontend.md) is implemented
for explicitly authorized capabilities. Remaining work: real source status
and coverage, durable ingestion and retention policy,
end-to-end tests with the opt-in transport and server, and any separate
authenticated or derivative/export functionality. No live data are fetched or
deployed by this module; tests use invented provider values and fake grants.

## Optional executable mount

The executable also supports a deliberate paired environment opt-in. With
neither setting present, it serves the unchanged synthetic demo. To mount real
physical-flow history read routes, set both:

```sh
CONTROL_ROOM_ENABLE_PUBLIC_FLOWS=1 \
CONTROL_ROOM_PERSISTED_DB=/data/control-room.sqlite \
control-room
```

The operator must supply an existing, initialized absolute local SQLite file populated by
an approved importer. This standalone read mount opens SQLite in read-only mode,
validates the known schema version and read schema, and never creates/migrates or
opens a writer pool. The explicit scheduled mode in [scheduler.md](scheduler.md) shares its single
write-capable Store when both public flow settings match the same absolute
database path; standalone read-only mode remains separate. Mount its data directory in Docker; no private paths or
credentials are built into the image. Populate it before starting the server;
do not run a separate writer concurrently. This mode selects only the reviewed
three-series CC BY physical-flow public registry. A rights expiry still
blocks the values and restricted metadata. It adds no automatic collection,
price permissions, or authenticated audience. The default dashboard and its original routes remain visibly synthetic. When
authorized capabilities are available, select **Historical observations** to
open a separate read-only view of retained past physical flows. The historical
view does not show live status or invented data; it keeps missing and denied
observations unavailable. Missing/invalid configuration fails closed with a
static startup message, not fallback to invented observations.

The optional local PMTiles configuration remains independent; setting
CONTROL_ROOM_BASEMAP to a reviewed, publicly shareable archive adds map
context in either mode, using the existing local basemap rules. No archive or
history route is enabled implicitly. The combined in-process constructor can
reuse the same Store and an explicitly selected Basemap, avoiding additional
database writers or duplicate archive initialization.
