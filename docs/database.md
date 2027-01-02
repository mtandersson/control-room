# Database

Everything the [private live view](private-live.md) reads is kept in one SQLite
file, `data/control-room.sqlite` relative to the working directory. Nothing is
deleted as it gets old. `CONTROL_ROOM_DATABASE` sets another path, and an empty
value keeps everything in memory only.

An earlier estimate before the explorer sort indexes was roughly 0.3–0.8 GB
a year; actual retention and the extra indexes affect the total. Each zone whose production somebody opens adds
the same weeks of three earlier years: a few MB, and up to 10 for Germany, or
some 80 if it is opened all year round. Much of the history cannot be read from
its source again.

## Private backup and recovery

Take a consistent SQLite snapshot at least **daily**, before every application
upgrade, and after major backfills. A reasonable starting retention is seven
daily, four weekly and twelve monthly copies, with a pre-upgrade snapshot kept
until the upgrade and a recovery drill have been verified. Store at least one
encrypted copy on separate storage. Retain the data only under the
[provider rights](provider-rights.md); do not upload a database or backup to a
public issue, CI artifact, container layer or source checkout. Record the
snapshot's creation time, SHA-256, schema version, and the exact running image
tag **and digest** with it.

Use SQLite's own consistent snapshot mechanism, not a file copy of a running
database. This example assumes a new private backup directory, an absolute
source path under the operator's control, and a system with the SQLite CLI.
Choose a new filename (never overwrite the only known good copy):

```sh
umask 077
mkdir -m 0700 /private/control-room-backups
cd /private/control-room-backups
sqlite3 -readonly /path/to/data/control-room.sqlite \
  "VACUUM INTO 'control-room-2027-01-01T120000Z.sqlite'"
sqlite3 -readonly control-room-2027-01-01T120000Z.sqlite \
  'PRAGMA integrity_check; PRAGMA foreign_key_check; PRAGMA application_id; PRAGMA user_version;'
sha256sum control-room-2027-01-01T120000Z.sqlite
```

Replace the example paths and timestamp with actual ones. For an existing
backup directory, check private ownership and permissions rather than
blindly changing them. Integrity must return `ok`, foreign-key check no rows,
and application ID `1131703378` (`0x43746c52`); record the schema version.
Check the command's exit status and sync the completed snapshot on persistent
storage before relying on it. If space, permissions or integrity checks fail,
stop and keep the original and the last verified snapshot. Allow space for both
the snapshot and SQLite's temporary work files. Verify a separate stored copy's
checksum again before recovery.

`VACUUM INTO` sees a consistent database even with a running WAL transaction;
copying the main database file at that time can lose committed observations.
The SQLite connection still needs its usual locking/WAL sidecar access. If that
is not available, stop the server cleanly and take a snapshot from the stopped
database using SQLite. Do not use immutable mode on an active WAL database,
remove `-wal` or `-shm` files, or copy only the main file during a running
transaction.

### Read-only inspection and deliberate migration

`CONTROL_ROOM_OFFLINE=1` never contacts providers. If the selected existing
database has the current schema, it uses SQLite read-only connections and
never migrates it, changes its journal mode, creates a backup, or writes
observations or fetch status. The standard SQLite WAL/locking sidecars may
still need to exist or be created in a writable parent directory; read-only
**database contents** do not mean the containing filesystem can always be
mounted read-only. This is not SQLite immutable mode. Inspect an isolated,
consistent snapshot when the live database is not safely accessible.

An explicitly selected nonempty missing, foreign, invalid, older or newer
database fails startup with an error. When no path is specified and the
default file is absent, offline startup uses an ephemeral in-memory schema;
`CONTROL_ROOM_DATABASE=` also requests memory-only storage. Neither creates
a file or directory. An older image compatible with a retained snapshot can
inspect it; do not silently migrate it just to inspect it.

Normal writable startup still prepares the schema automatically. To initialize
or migrate a **deliberately selected** database without starting the server or
any provider, pass a nonempty explicit path to:

```sh
CONTROL_ROOM_DATABASE=/private/restore/control-room.sqlite \
  CONTROL_ROOM_MIGRATE_ONLY=1 ./control-room
```

This exits after preparation; it creates a missing database or migrates an
older one and retains a private pre-migration snapshot. It rejects
`CONTROL_ROOM_OFFLINE=1` at the same time. It does not bypass retention rights.
Take an independent backup first; check the exit status rather than treating
a log message as a completed migration.

### Upgrade, restore and rollback drill

1. Note the running release and immutable image digest. Take and verify the
   consistent snapshot above. Stop the only server using the old database;
   preserve its directory or volume unchanged as a recovery option.
2. Copy the **complete standalone SQLite snapshot** to a *new private* directory
   or dedicated named volume. Never overwrite an existing DB, or mix files
   with the old WAL/SHM sidecars. Keep the original snapshot separate. For
   containers check the numerical UID/GID ownership and mode using
   [the persistence guide](container-persistence.md).
3. Recheck the snapshot hash, identity, version, foreign keys and integrity on
   the copy. For a new release, use its exact image and migrate-only on the
   copy; if this fails, keep the old snapshot and inspect the error. After
   success, check integrity/version again, start the copied database in
   offline mode and verify representative historic rows and missing/zero
   intervals. A version-tagged image must match its recorded digest.
4. Only after these checks, start normal operation with the selected copy.
   One process per file. If rollback is needed, stop the new process and use
   another fresh directory/volume created from the **pre-migration** snapshot
   with the previous exact image digest. The old application may correctly
   refuse the newly migrated schema. Never try to downgrade a migrated file
   by editing `user_version`, delete its sidecars, or point an old binary at
   an unknown newer schema.
5. Verify the restored version, integrity and the historic rows before resuming
   provider fetches, retaining the failed attempt for diagnosis. Rollback to a
   snapshot loses writes since that snapshot; these might not be recoverable
   from the original providers. Restore rehearsal uses a disposable copy, not
   the live volume.

The automated tests use invented observations. They cover failed migrations
and unavailable backup destinations, read-only inspection (including live WAL
reads and unchanged DB contents), and the actual non-root container with
isolated named volumes, a full temporary filesystem and restart/restore.
See [container recovery smoke](container-persistence.md#recovery-drill).

## Tables

The tables are defined by the files in [`src/migrations/`](../src/migrations).

| Table | One row is |
| --- | --- |
| `series` | A measure in an area, from one source and in one unit |
| `observations` | One value of a series for one interval |
| `frequency_samples` | Actual frequency point in one UTC minute for a synchronous area/source |
| `fetches` | How the reads of one kind of request have gone, and what range they cover |
| `source_cooldowns` | One direct supplemental host’s operational retry deadline, streak and uncertainty; not data coverage |
| `schema_migrations` | A version of the tables that the file has had: when it was applied, and by which version of the app |

- Times are Unix seconds, UTC. Intervals are half-open, `[start_s, end_s)`, and
  those of one series never overlap; a trigger refuses it. A new value replaces
  every stored one that it overlaps. Of a revised value only the latest is kept,
  and `written_s` says when it was stored.
- A missing value has no row. Zero is a value.
- Sources are kept apart, and which one to show is decided on reading. `source`
  is the provider's name in the [rights register](provider-rights.md).
- Prices are stored in the currency they were set in, with the exchange rates as
  series of their own.
- Zones are named as in `src/live/europe_catalog.json`, such as `SE_1`, `SE3` and
  `DK2`. Germany's four control areas are `DE_50HERTZ`, `DE_AMPRION`, `DE_TENNET`
  and `DE_TRANSNETBW`. Countries have Eurostat's codes, so Greece is `EL` and the
  United Kingdom `UK`.
- A border is stored in the direction the catalogue has it. Positive flow goes
  from `area` to `to_area`. Capacity is one series per direction.
- `variant` is the type of production, or the measure of capacity (`nordic`,
  `core`, `ntc`, `offered`). Those measures are not comparable.
- Figures per day and month are stored as published, with the day or month as the
  interval. What the page shows per day from finer values is worked out on
  reading. Frequency is stored separately as one actual timestamped sample per
  UTC minute, synchronous area and permitted publisher. Only correctly labelled subminute or one-minute frequency measurements
  are retained, not coarse hourly readings. The newest sample in
  a minute wins; its original measurement timestamp (nanoseconds) is retained.
  Unattended bounded rolling-window reads and live refreshes supply this history;
  the four `frequency/<area>/<source>` fetch jobs retain attempt status, not a
  claim of complete intervals. Successful attempt and actual sampled rows commit
  together. Older archive coverage is unverified and is not invented. At
  continuous collection of all four areas the upper bound is about 2.1 million rows per year; a synthetic month of
  four areas (172,800 rows) occupied 8.7 MB, about 100 MiB/year at that rate
  before journal/backup overhead. Actual size depends on coverage. Absent
  reads produce gaps.

For example, the latest prices in SE3:

```sql
SELECT datetime(start_s, 'unixepoch'), value, unit, source
FROM series CROSS JOIN observations ON series_id = id
WHERE measure = 'day_ahead_price' AND area = 'SE3'
ORDER BY start_s DESC LIMIT 10;
```

`CROSS JOIN` makes SQLite begin with the few rows of `series`.

## Changing the tables

Each change is a new numbered file in `src/migrations/`, added to the list in
`src/store.rs`. A released file is never edited. At start the server runs the
ones that a file lacks, all or none of them, after saving a copy beside it as
`control-room.sqlite.v<version>.bak`. SQLite writes the snapshot to a uniquely
created private temporary file, verifies its identity/version and quick
integrity check, syncs it, then atomically replaces the named backup before
changing the source. If the backup cannot be completed, the migration does
not begin. Before committing a migration, the target version, tables, ledger,
required schema objects and foreign keys are checked in that same transaction;
validation failure rolls back the migration, leaving the original version. Do not rely on an unfinished `.control-room-backup-*` file left
after an interrupted process; keep the original database and verified backup.

Which version a file has is `PRAGMA user_version`, which can be read before the
server knows that the file is its own. The same transaction writes it and the
row in `schema_migrations`, so the two agree. The server also says the version
in its log at start. Files from before version 2 have no time for version 1.

The server does not start with a file it did not make, one written by a newer
version, or one it cannot open. It leaves the file as it is and says why.

## Compile-time checked queries

Stable static CRUD in the core store uses SQLx's `query!` and
`query_scalar!` macros. They check the SQL, bind count, and inferred result
types/nullability against the SQLite schema during compilation. SQLite does not
provide complete parameter-type inference; runtime constraints, semantic tests,
and checked dynamic SQL construction still matter. The schema migration code
and dynamic explorer queries are not converted.

Ordinary builds, tests, and container builds use only checked-in query
descriptions under `.sqlx/`; `.cargo/config.toml` defaults to
`SQLX_OFFLINE=true`. No local database is needed for compilation.

After updating a checked query or adding a migration, regenerate the
descriptions using the exact CLI version matching the locked SQLx library:

```sh
cargo install --locked --version "=$(bash scripts/sqlx-contract.sh version)" --no-default-features --features sqlite sqlx-cli
npm ci --prefix frontend && npm run build --prefix frontend
just sqlx
just check-sqlx
```

The first command is needed only once per CLI version. Commit the changed
`.sqlx/query-*.json` files along with their query or migration. The helper uses
a new private temporary SQLite file, applies the numbered repository migration
files in order, and deletes the temporary directory on exit. An explicit fresh
URL overrides any `DATABASE_URL` or `.env` in the checkout. The CLI's migration
bookkeeping is scratch-only; production migration handling is unchanged. The
generated files contain SQL and its schema descriptions, not observation data,
database paths, or credentials. Do not prepare against a real instance.

CI installs that same version and invokes `cargo sqlx prepare --check` with
`--locked --all-targets` against the fresh schema to detect missing or changed
descriptions. The helper also compares the fresh cache byte-for-byte, so
unused descriptions fail the check. Future SQLx version upgrades should update the CLI pin and regenerate
metadata in the same change.

## Data explorer

Open **Data** or `/?view=data` on a private instance. The view reads the
existing database, including in offline mode. It never schedules a backfill.
Choose a measure; unit, areas or directed connections, sources and variants
optionally narrow the series. The available combinations come from `series`. Times are UTC.
Refresh reruns the current selection. Reload the page to discover new series.

Without a date, `POST /api/v1/live/data/history` returns up to 100 actual
stored intervals across all dates. The optional `sort` defaults to start time.
All displayed columns (including unit and latest recorded exchange-rate date)
use the same global order and `(series_id,start_s)` ascending ties in either
direction. For value sorting, numbers retain their original units: mixed units
are not a physically meaningful comparison. Choose a single unit to compare.
There are no synthesized gaps, full counts, coverage or CSV exports in this
mode. Sort/direction persist when a date is cleared.

A dated window covers at most one day. An observation overlaps it if it starts
before the end and ends after the start. Raw intervals keep both timestamps.
**Missing** shows contiguous uncovered spans within the window, including
future periods. It does not imply a failed fetch. Time coverage divides
covered seconds by window length times series count, before applying status,
value or search filters. The chart compares up to eight series and 5,000
observations. Select a row to inspect its fields.

The private API lists series at `GET /api/v1/live/data`. POST a selection to
the same path for a sorted page or to `/api/v1/live/data/chart` for coverage
and chart points. Rows use the order series ID, start, end, value, estimated,
written. Missing spans have nulls in the last three fields. Pages contain
up to 100 rows. The next cursor is valid only for the same query. Updates
between reads can move rows, so refresh to see corrections. Export CSV
reads a fresh snapshot of the filtered selection in one query and requires
50,000 rows or fewer. Keep exports private.

Migration 7 adds three per-series indexes for raw numeric value, write time
and numeric quality rank (the same alphabetical labels as the day table).
Series-level columns order only the authorized series metadata and read the
needed primary-key ranges. Observation-specific sorts read the first eligible
key per series. The first 101 series heads are candidates; merge at most 101
rows per head into a bounded top-101 buffer, stopping once no later head
can precede that buffer. Descending sorts use a reverse index seek and replace only a truncated
last tie group with its ascending start-time prefix; they never sort an entire
large tied group. Each page uses a single authorized read snapshot. As with
other cursors, revisions during paging can move observations; refresh for
a fresh view.

These indexes cost disk space and additional maintenance on observation writes.
The schema 7 upgrade creates them in the existing backup-before-migration
transaction and checks their presence before committing. Allow additional
space for the indexes, the version 6 backup and SQLite's temporary/WAL files.
The previous binary must use its version 6 backup, not the upgraded version 7
volume. See the [rollback drill](#upgrade-restore-and-rollback-drill).

In a local synthetic 5,601,715-observation migration/rollback rehearsal,
version 6 used 250.97 MiB and version 7 used 490.59 MiB (+239.62 MiB). The
verified compact version 6 backup used 223.31 MiB; the entire migrate-only
step, including backup, index creation and verification, took 22.74 s.
The WAL file was observed at about 241 MiB before checkpointing (not a
peak or required-space estimate). In 40 synthetic
WAL transactions each inserting 96 intervals into one series, median/p95
commit time changed from 0.565/0.804 ms to 1.035/4.821 ms. These are local
measurements with invented data and a particular disk/CPU, not promises
about production migration duration, storage, or write latency.
With 535 requested series (533 permitted) on that corpus, all nine sort keys
in both directions produced 1,000 unique rows over ten real offline HTTP
pages, matching independent SQL ordering on pages 1, 2 and 10. Median page
latency ranged from about 8–49 ms; selecting four series gave about 1–9 ms.
The previous schema 6 binary rejected the migrated file and successfully
read its separate schema 6 backup; both files' checksums remained unchanged
after offline reads.

### Measured connection peak

The map and zone drawer can show percentages of reported capacity or of
the observed directional peak. The drawer also offers a shared MW scale.
The Europe endpoint reads peaks for all borders regardless of zone
selection in one read transaction. Colours in Observed mode
show proximity to a historical peak and do not indicate overload. For each canonical
border and permitted publisher independently, inspect the three highest
magnitudes per direction from all retained non-estimated, completed physical
flow intervals (strictly that source's distinct, non-overlapping intervals),
ending at or before the snapshot time. Take the largest magnitude backed by
another interval at least 80% as large; if the largest is isolated, the second
may be backed by the third. Keep the highest such corroborated peak among
publishers, or no reference when none qualifies. Each directional reference
includes the winning publisher, terms, and timestamps of both intervals. This heuristic rejects a
single isolated spike but cannot establish a true technical limit or eliminate
correlated errors. Future observations are not used in earlier map snapshots.
The version 3 covering index over nonzero reported readings makes the extreme
value search ordered and avoids sorting each series or loading history into
the map response. It adds database storage and write overhead; it is built
once during the normal schema migration.
A synthetic five-year, six-series, quarter-hour database (1.05 million rows)
on a local development machine took roughly 0.8 seconds to build the index;
the file grew from 31.9 MB to 57.9 MB. Twelve indexed lookups took about
0.13 ms around the current time, or 3.6 ms near the first day of that sample.
Actual cost depends on retained history and the distribution of readings.

### Grid delivery interval resolution

Rebase Grid rows are retained at the resolution declared by each response.
Null slots stay present while pages or adjacent requested ranges are
validated, then are left out of the stored measured values. A repeated
boundary slot must agree in both duration and value; contradictory or
overlapping data is not accepted. Measured zero remains a value.

A series labelled as quarters with hourly timestamps is ambiguous: it may
be an hourly series with an incorrect label, or a quarter-hour series with
gaps. We no longer turn neighbouring timestamps alone into longer measured
intervals. A provider with authoritative native hourly resolution or mixed
resolutions across pages is still represented at those declared durations.
Where the label is wrong but there is no evidence of the actual duration,
coverage remains incomplete rather than implying a measured hour.

Schema version 5 conservatively marks every earlier `rebase-*` observation
as `grid_interval_unverified=1`. The original numeric value, interval,
estimated flag and written timestamp are retained; there is no reliable
historical native-duration label and we do not infer one from deployment
dates or timestamp spacing. A migration backup remains available. The
ordinary reads omit these rows, and they cannot establish confirmed balance,
historical normal, observed peak or measured coverage. The Data explorer
lists retained raw values with an explicit Unverified legacy status and CSV
provenance columns; charts leave the corresponding intervals blank. The v1
Observation six-tuple remains unchanged; optional `legacy_rows` metadata
identifies raw rows by `series_id` and `start_s` in each chart or page response.
Consumers displaying historical coverage should use this provenance. Coverage
reports unverified seconds separately.

No new historical sweep or repair command is started by the migration. On
normal bounded reads, an identical native interval with identical value and
estimated flag may clear the marker without changing the original write
time. Gap-only backfill never replaces contradictory or narrower overlaps.
Normal authoritative replacement follows the existing storage policy. Do
not manually infer a shorter interval or clear markers in bulk: unresolved
observations remain inspectable and uncertain until authoritative evidence
is available.
