# Architecture

Status: partial implementation. Scope: a small, single-instance application, not a distributed platform. The default executable serves synthetic observations and bundled zone geometry, with optional local PMTiles geographic context. The bundled demonstration contains 53 approximate regional geometries, 50 independently generated price series and 102 representative named area relationships with fictional flow values; it is not operational grid topology. The typed domain, SQLite store, reviewed pilot adapters, one-off importer, scheduler primitives and separate persisted history router exist. The scheduler runs only under the explicit `scheduled-flow` subcommand; the history router can be mounted with an existing initialized read-only SQLite file or share the explicitly scheduled process’s one writer-backed Store, using a current reviewed public-flow registry. The default dashboard remains synthetic; a separate historical observations view uses only authorized persisted capabilities, snapshots and bounded series, without synthetic value substitution. The disconnected Rebase and OMIE parsers have no transport, ingestion, persistence or rights grant. This is the intended architecture, not a claim that all providers or live-data paths have been activated.

## System boundary

```mermaid
flowchart LR
  P[Public / authorised data providers] --> I
  subgraph App["One Rust process"]
    I[In-process ingestion and backfill] --> M[Normalize and validate]
    M --> S[(Embedded SQLite)]
    S --> A[Axum versioned API]
    A --> W[Bundled web assets]
  end
  W --> B[Browser: MapLibre, charts, HTML]
  A --> B
```

One Cargo application, with focused modules for `domain`, `sources`, `ingest`, `store`, `http` and `config`. Use Tokio, Axum, reqwest, serde and SQLx; pin crate and frontend dependencies in lock files. No service orchestration, broker, Kubernetes, external SQL server or runtime Node process. Frontend assets are built separately at compile time and embedded in the binary. Serve everything same-origin. Docker multi-stage build, non-root final image, certificates, one writable data directory; keys supplied at runtime through configuration, never built into assets, logs or source. No private infrastructure assumptions.

## Domain and provenance

- `ZoneId` is a stable internal identifier for a bidding zone with provider mappings (e.g. EIC codes, DK_2 vs DK2). Do not use country codes as universal zone IDs. Version geography/identifiers across changes.
- `BorderId` denotes a stable canonical ordered pair of zones. Positive signed flow means A→B; negative means B→A. Reciprocal feeds refer to the same observation, not a second connection. Distinguish flow between bidding zones from individual physical interconnectors and scheduled commercial exchanges; do not aggregate overlapping feeds.
- `SeriesKey` identifies metric, provider, zone/border, physical/scheduled kind, native resolution, unit and price currency. Actual physical flow is average net MW during a delivery interval; capacity and scheduled quantities are separate metrics. Wholesale price is currency/MWh, not retail cost or instantaneous energy consumption.
- Each observation has UTC half-open `[start,end)` delivery interval, native resolution, nullable upstream publication time, first-seen time, source revision/quality, provenance and applicable data rights. Store fixed-point signed quantities with clear scaling; zero and negative are valid. Missing, stale, estimated, corrected and preliminary have explicit semantics. Store revisions instead of overwriting history in place.
- A day-ahead auction is a published future delivery price, not a forecast. Beyond its horizon show unavailable. Any later forecast is a separate series with model/version, issue time, uncertainty and skill evaluation.
- `at` is delivery time; optional `as_of` is knowledge time. Historical reconstruction uses the information actually available by that time, if retained; don't backdate later revisions from bare delivery timestamps. Show latest revised historical view distinctly from as-of replay. A source may be unavailable for an old geometry or period.

## Ingestion

Use small provider-specific adapters exposing capabilities and a typed fetch window. A normalization layer validates source identifiers, intervals, signs, units, gaps and revision semantics. Each source polls at its measured cadence within its quota. Bounded concurrency, timeouts, exponential backoff with jitter and Retry-After; skip missed scheduler ticks rather than bursting. Store successful checkpoint and observations atomically. Use a small overlapping lookback to discover late corrections; bounded lower-priority backfill with resumable state, never chase data indefinitely. No failed fetch creates fabricated zeroes. If a provider goes down, serve last retained values with explicit age/staleness; app remains live. Track coverage/last success per source and series. Never expose credentials in client-facing URLs, logs, traces or errors; provider-required upstream query tokens may be sent over HTTPS only, with full provider request URLs redacted. Validate configs.

Provider registry carries explicit display, retention, derivative and export permissions with documentation and verification date. Default deny unknown rights; distinguish anonymous/public display from a restricted audience and enforce effective access control or deny, including cached outputs. Authentication alone does not grant data redistribution. Never pack actual provider responses in source/test assets unless authorised; use generated fixtures. Public source code and data publication are distinct. An entitled instance can configure lawful provider use; no bypass of rights gates or raw API/export paths.

## Persistence

Use SQLite WAL, one serialized writer, short transactions, bounded readers, foreign keys, embedded migrations, validated constraints and indexes on series/interval/revision. The intended schema includes zone and provider mappings; the current SQLite schema and persisted validation are described in [storage](storage.md). Rights and source versions are recorded with observations. Add data retention explicitly per provider; backup using SQLite online backup, not only copying a live database file. NDJSON is useful for synthetic fixtures, permitted exports and replay/import. See [ADR](adr/0001-single-process-sqlite.md).

## API (implemented and planned)

| Route | Current behavior |
|---|---|
| `GET /api/v1/zones`, `/borders`, `/sources` | Synthetic registry, zone anchors, canonical pairs, source status |
| `GET /api/v1/snapshot?at=...` | Explicitly synthetic snapshot, UTC intervals |
| `GET /api/v1/series?series_id=...&from=...&to=...` | Synthetic readings, at most seven days |
| `GET /api/v1/basemap`, `/assets/basemap.pmtiles` | Local archive availability, optional fixed-path byte-range delivery; see [local basemap](local-basemap.md) |
| `GET /health/live`, `/health/ready` | Demo process status; these are not provider or database readiness reports |
| `GET /api/v1/persisted/capabilities` | Optional authorized catalog with retained interval bounds, not a coverage or freshness guarantee |
| `GET /api/v1/persisted/snapshot?at=...&as_of=...` | Implemented in a separate rights-gated router; not mounted by default |
| `GET /api/v1/persisted/series?series_id=...&from=...&to=...&as_of=...&limit=...` | Implemented bounded, aligned native-period history with pagination and knowledge-time cutoff; not mounted by default |

`at` is delivery time; `as_of` is an optional knowledge time for the persisted API. Without `as_of`, the persisted adapter returns the latest known revision. The separate synthetic contract intentionally has no `as_of` parameter. A persisted response identifies source, licence, unit, interval, quality, first-seen/publication time and missing reason; last-known readings are separate from requested-interval observations. The registry independently decides whether each exact series can be retained and exported as HTTP JSON, and persisted responses disable caching. The explicit executable history mount preserves separate synthetic and persisted routes. A separate [historical observations view](historical-frontend.md) is available when authorized capabilities are usable; it never joins overlapping providers or substitutes synthetic readings for missing observations. Historical charts use aligned native intervals and a fixed knowledge cutoff. The explicit scheduled runtime and future live-data wiring must preserve this separation and never substitute a stale measurement for a fresh one. Provider and local storage readiness/status remain separate from process liveness. Use ISO 8601 UTC plus local timezone formatting in the client. No scraping or API keys in the browser. Bound query size, validate IDs and dates, prevent unreasonable fanout, and cap responses.

## Validation

Implemented automated tests cover canonical direction and zero, reciprocal deduplication, 92/96/100 quarterly periods on DST days, different native resolutions, negative prices, gaps, publication/revision cutoffs, mocked provider errors and bounded retries, transactional SQLite storage and schema handling. CI runs Rust formatting, strict Clippy, locked tests/build, frontend type checks and build, Node dashboard tests, a local executable smoke test, a Docker container build/smoke test and Chromium regressions for the map, archive fallback, history view and timeline request behavior. Tests use synthetic fixtures and mocked sources, not market provider requests. Real regional map-archive verification, provider coverage verification, broader historical backfill, operational source status and backup/restore drills remain separate work; a passing synthetic test is not evidence that a provider is live or that public data rights are granted.

References: [Axum](https://docs.rs/axum/latest/axum/), [Tokio missed tick behaviour](https://docs.rs/tokio/latest/tokio/time/enum.MissedTickBehavior.html), [SQLite WAL](https://www.sqlite.org/wal.html), [SQLite backup](https://www.sqlite.org/backup.html), [SQLx migrations](https://docs.rs/sqlx/latest/sqlx/macro.migrate.html).
