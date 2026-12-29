# Architecture

Status: proposed, initial design under review. Scope: a small, single-instance application, not a distributed platform.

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

Use SQLite WAL, one serialized writer, short transactions, bounded readers, foreign keys, embedded migrations, validated constraints and indexes on series/interval/revision. Core tables: `zones`, `zone_mappings`, `borders`, `sources`, `series`, `observations`, `ingest_state`; rights and source versions logged. Add data retention explicitly per provider; backup using SQLite online backup, not only copying a live database file. NDJSON is useful for synthetic fixtures, permitted exports and replay/import. See [ADR](adr/0001-single-process-sqlite.md).

## API (initial draft)

| Route | Meaning |
|---|---|
| GET /api/v1/zones | Registry, labels, applicable geometry version |
| GET /api/v1/borders | Canonical pairs and available series |
| GET /api/v1/sources | Provenance, coverage, age, terms and status |
| GET /api/v1/snapshot?at=...&as_of=... | Observations for selected interval; explicit timestamps per series |
| GET /api/v1/series?series_id=...&from=...&to=...&as_of=... | Bounded UTC interval query, native periods and pagination |
| GET /health/live | Process running |
| GET /health/ready | Local storage and startup ready; provider outage is degraded data status, not crash loop |

The optional `as_of` parameter is a Phase 2 feature; without it the API returns latest known revisions. Snapshot and history include source, quality, unit, interval, last observation age, data coverage, source permission and missing reason as appropriate. Don't include restricted values in error payloads or metadata. No exact simultaneous measurement assumption. Use ISO 8601 UTC plus local timezone formatting in the client. A simple frontend poll with ETag/cache headers is enough initially; SSE only if measured need. Bound query size, validate IDs and dates, prevent unreasonable fanout, and cap responses. No scraping or API keys in the browser.

## Validation

Tests include signed reversal and zero, reciprocal deduplication, 92/96/100 quarterly periods on DST days, variable interval resolutions, negative prices, missing tomorrow values, corrections, provider timeouts/429, restart/crash during backfill, migrations and backup restore. End-to-end tests use synthetic fixtures with exact expected outcomes and no external network. Live provider integration is opt-in and reports actual coverage and verification separately. CI runs formatting, Clippy, tests, frontend type/build and container smoke tests; these are planned, not yet implemented.

References: [Axum](https://docs.rs/axum/latest/axum/), [Tokio missed tick behaviour](https://docs.rs/tokio/latest/tokio/time/enum.MissedTickBehavior.html), [SQLite WAL](https://www.sqlite.org/wal.html), [SQLite backup](https://www.sqlite.org/backup.html), [SQLx migrations](https://docs.rs/sqlx/latest/sqlx/macro.migrate.html).
