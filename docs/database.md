# Database

Everything the [private live view](private-live.md) reads is kept in one SQLite
file, `data/control-room.sqlite` relative to the working directory. Nothing is
deleted as it gets old. `CONTROL_ROOM_DATABASE` sets another path, and an empty
value keeps everything in memory only.

Expect roughly 0.3–0.8 GB a year. Each zone whose production somebody opens adds
the same weeks of three earlier years: a few MB, and up to 10 for Germany, or
some 80 if it is opened all year round. Much of the history cannot be read from
its source again, so take copies of the file now and then:

```sh
sqlite3 data/control-room.sqlite "VACUUM INTO 'control-room-copy.sqlite'"
```

This is safe while the server runs. Copying the file itself is not.

## Tables

The tables are defined by the files in [`src/migrations/`](../src/migrations).

| Table | One row is |
| --- | --- |
| `series` | A measure in an area, from one source and in one unit |
| `observations` | One value of a series for one interval |
| `frequency_samples` | Actual frequency point in one UTC minute for a synchronous area/source |
| `fetches` | How the reads of one kind of request have gone, and what range they cover |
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
`control-room.sqlite.v<version>.bak`.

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
Choose a measure, a single unit, areas or directed connections, sources and
variants. The available combinations come from `series`. Times are UTC.
Refresh reruns the current selection. Reload the page to discover new series.

A window covers at most one day. An observation overlaps it if it starts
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

Older stored rows do not record the original Grid slot and label; previously
inferred longer intervals cannot safely be distinguished from actual hourly
measurements. This change does not delete or rewrite historical storage or
reset backfill jobs. Any corrective historical reread must use bounded source
requests, preserve a backup, verify the original delivery coverage, and
reconcile the affected rows and backfill markers explicitly.
