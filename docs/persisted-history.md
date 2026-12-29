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

The Nordic catalog includes exact approved keys for Svk's two historical flows and
Energinet's preliminary DK2–SE4 flow. A separately enabled named-link catalog
contains exactly four GB-end NESO connections, with archive and rolling products
kept independent. Ingest-only or expired registries return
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
explicit provider-reported missing values, reviewed documented omissions, and not-yet-expected intervals have
null quantities and distinct statuses. The response includes source revision,
quality, first-seen time, publication time when supplied, adapter/rights
version, and age of delivery interval relative to the selected knowledge time.
The not_yet_expected status is merely cadence-based; provider outage or availability
cannot be inferred from that flag. A five-minute Energinet bucket is
preliminary and is not an asserted settlement average.

## Explicit named-link products

The optional NESO catalog uses the eight exact canonical keys of the reviewed
one-off pilot: Nemo Link (BE–GB), BritNed (GB–NL), North Sea Link (GB–NO2), and
Viking Link (DK1–GB), each in the 2026 archive and rolling daily product. These
are **named link measurements at the GB end**, not aggregated bidding-zone
border totals. They are signed in canonical `a → b` direction. Source products
are independent identities, not replacements or revisions of one another.
Every named-link descriptor carries `geometry` (`kind: named_link`, `link_id`,
`label`, `a`, `b`, `measurement_end`) and `product` (`id`, `label`, `kind`).
The product IDs are `neso-archive2026` (`archive`) and `neso-daily` (`rolling`);
series IDs append `-<link_id>`. All three routes use the same metadata after
current exact rights checks. Nordic descriptors are unchanged. No source
product is inferred from a URL, provider payload or client input.

Both NESO products are native 30-minute UTC delivery intervals, normalized from
London settlement days. The archive's approximately 21-day delay and the
rolling product's conservative one-day expected availability are informational
cadence estimates, not guarantees, and only retained observations have coverage.
The rolling product is preliminary, may be delayed or revised, and is **not
live**. Receipt time is local first-seen; unknown source publication timestamps
remain null. No GB–France/SEM aggregate, price, other connection, forecast, or
unverified source enters this catalog. The historical frontend validates these explicit typed descriptors
against the authorized capability catalog. It shows a separate source
product and individual named link at a time; the Europe view includes
eligible GB connections and preserves parallel paths, never a derived
border total. No incomplete named-link presentation is substituted by
Nordic or demo data.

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

A separate [historical observations view](historical-frontend.md) uses authorized
retained coverage without substituting demo values. Remaining work includes
per-source operational status, broader backfill and retention policy, and any
separate authenticated audience or derivative functionality. Test fixtures use
invented provider values and fake grants; the read module never fetches live data.

## Optional executable mount

The executable supports deliberate read-only environment opt-ins. With all
history settings absent, it serves the unchanged synthetic demo. To mount the
exact reviewed Nordic physical-flow catalog, set:

```sh
CONTROL_ROOM_ENABLE_PUBLIC_FLOWS=1 \
CONTROL_ROOM_PERSISTED_DB=/data/control-room.sqlite \
control-room
```

To mount only the exact reviewed NESO named-link catalog, use:

```sh
CONTROL_ROOM_ENABLE_NESO_NAMED_LINK_HISTORY=1 \
CONTROL_ROOM_PERSISTED_DB=/data/control-room.sqlite \
control-room
```

An operator may intentionally set **both** opt-in flags to `1` with the same
existing absolute path. This mounts the exact union (three Nordic + eight
named-link product series) through one read-only Store, with no merging of
permissions, values or source products. Any flag value other than `1`, missing
path, path without a flag, or relative path fails closed. Missing permissions
or expired reviews still deny every corresponding observation and descriptor.
Legacy V1/V2 databases are never migrated by this read mount and cannot expose
named-link metadata or values. V3 is needed for retained named-link data.

The operator must supply an existing, initialized absolute local SQLite file populated by
an approved importer. This standalone read mount opens SQLite in read-only mode,
validates the known schema version and read schema, and never creates/migrates or
opens a writer pool. The explicit scheduled mode in [scheduler.md](scheduler.md) shares its single
write-capable Store only for Nordic mode when both public flow settings match
the same absolute database path. Any named-link history opt-in is rejected by
`scheduled-flow` before opening a database or constructing a client. Standalone
read-only mode remains separate. Mount its data directory in Docker; no private paths or
credentials are built into the image. Populate it before starting the server;
do not run a separate writer concurrently. The selected flags activate only
the corresponding already-reviewed public rights registry and exact catalog;
the named-link read permissions do not authorize import. A rights expiry still
blocks the values and restricted metadata. It adds no automatic collection,
price permissions, or authenticated audience. The default dashboard and its original routes remain visibly synthetic. When
authorized capabilities are available, select **Historical observations** to
open a separate read-only view of retained past physical flows. The historical
view does not show live status or invented data; it keeps missing and denied
observations unavailable. Missing/invalid configuration fails closed with a
static startup message, not fallback to invented observations.

The optional local PMTiles configuration remains independent; setting
CONTROL_ROOM_BASEMAP to a reviewed, publicly shareable archive adds map
context in any mode, using the existing local basemap rules. No archive or
history route is enabled implicitly. The combined in-process constructor can
reuse the same Store and an explicitly selected Basemap, avoiding additional
database writers or duplicate archive initialization.
