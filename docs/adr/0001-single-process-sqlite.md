# ADR 0001 – One process, SQLite

Status: accepted. The tables are described in [database](../database.md).

## Context

A personal-sized but reusable web application needs interval-series history, late updates, bounded ingestion and simple packaging. A separate database service or job runner would add operational complexity without a demonstrated need.

## Decision

One executable/container; Tokio tasks run scheduled fetches in-process; Axum serves the UI and API. SQLite is the embedded persistent store. Prefer WAL on a local writable filesystem, serialized write transactions, migrations and bounded readers. No external scheduler, database daemon or message queue. Supply configuration and secrets at runtime.

## Alternatives

- JSON documents: readable but poor for incremental, indexed interval queries and updates to large time series.
- NDJSON (JSON Lines): sequential JSON records are useful for fixtures/import/export, but crash-safe indexing, deduplication, checkpointing and revision lookup would need new application code.
- PostgreSQL/time-series service: powerful but a separate service is unjustified for an initial single-instance application.

## Consequences

SQLite is already a database in a file, with query/index/transaction semantics. Backfill, corrections and checkpoints are durable, and local history queries are straightforward. Measure real row counts, storage and query latency before deciding on a retention/aggregation policy; source-specific rights may constrain retention. Back up online rather than copying the live db alone. Revisit only when measured workloads exceed the design's capabilities.

References: [WAL](https://www.sqlite.org/wal.html), [online backup](https://www.sqlite.org/backup.html), [NDJSON](https://github.com/ndjson/ndjson-spec).
