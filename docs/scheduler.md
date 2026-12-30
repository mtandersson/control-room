# In-process job scheduling

`ingest` provides scheduling primitives and an explicit Nordic pilot supervisor.
The executable serves a synthetic dashboard by default and supports a separate,
explicit read-only persisted history mount. Neither mode activates the scheduler.
Only the explicit `collect` and `scheduled-flow` subcommands below construct reviewed bounded
provider jobs, current data permissions and checkpoint-backed storage.

- `WindowPlanner` calculates finite, UTC-aligned half-open windows from an
  explicit history start and durable successful checkpoint. Native-period
  lookback finds corrections; the maximum batch includes lookback and ensures
  catch-up can progress. A provider-specific horizon accounts for publication
  lag (physical measurements) or published auction delivery periods (prices).
  A backwards clock adjustment cannot move the durable cursor backwards.
- `Clock` provides wall time for delivery windows; elapsed cadence, backoff
  and timeout use Tokio's monotonic clock. Missed scheduler ticks are skipped,
  not replayed in a burst. Periodic polling and lower-priority backfill use
  distinct checkpoint streams.
- `JobExecutor` reads a successful checkpoint and fetches at most one typed
  window. The concrete implementation must enforce current ingest and retention
  rights, normalize records, commit samples and successful checkpoint in one
  transaction, and be cancellation-safe. A failed or timed-out request must not
  fabricate readings or advance an unsuccessful checkpoint. No source-specific
  network access is implemented here.
- One active attempt per runner and a shared semaphore limit concurrent work.
  Release the slot before sleeping. Concrete provider clients must share
  account-specific request limits and Retry-After across their streams;
  use cadence consistent with the provider's actual publication schedule.
- Retry transient failures or timeouts with capped exponential deterministic
  jitter, honoring a longer Retry-After. Permanent failures stop the runner for
  supervisor intervention. Cancellation interrupts waits and in-flight work.
  The scheduler receives only opaque failure categories, not URLs or credentials.

The tests use paused Tokio time and an artificial checkpoint/fetch executor.
A separate integration test exercises the actual scheduler and shared SQLite
history router with an invented observation. Source status endpoints, prioritized historic backfill and retention tooling
remain separate work. No test establishes operational availability of a provider.

## Standard no-key collection

The explicit command selects fixed reviewed source groups and their attributed
read catalog (anonymous HTTP, not authenticated). It derives a bounded recent
start for new jobs or resumes each durable scheduled cursor. Before a stream
has its first successful checkpoint, a new process recomputes the bounded
recent bootstrap; this is not a guarantee of earlier full history. Once a
checkpoint exists, it is authoritative. No separate
read-mode environment variables, API keys, database process or cron are needed.
The one Store is shared by the collectors and HTTP history routes.

```sh
umask 077
mkdir -m 700 -p "$HOME/.local/share/control-room"
DATABASE="$HOME/.local/share/control-room/flow-history.sqlite"
cargo run --locked -- collect all "$DATABASE"
```

- `nordic`: two reviewed Svk 15-minute physical borders and independent
  Energinet 5-minute DK2–SE4 (3 jobs). Initial Svk window begins at the
  previous complete UTC day before its one-day publication horizon; Energinet
  starts 45 minutes before its aligned 15-minute-lag horizon. The existing
  per-source lookback, cadence, native coverage check and seven-day gap guard
  still apply. The actual provider may publish later.
- `neso`: four rolling preliminary individually measured GB-end link jobs,
  with archive and rolling products presented independently. Complete London
  settlement days respect DST and the usual 08:30 UTC publication with an
  allowance to 09:00 UTC. A six-hour cycle imports at most one elapsed
  settlement day per link and rechecks the latest eligible day for corrections.
  Earlier preliminary revisions may require a separate manual import.
  Archive products are **not** automatically collected; previously imported
  authorized archive observations remain readable as separate series.
- `all`: both groups (7 jobs), one HTTP service, shared SQLite Store, at most
  two concurrent in-flight jobs; same-origin streams share provider budgets.
  Each group authorization is evaluated independently at the point of use; no
  keys, derivatives, prices, unreviewed sources, or broad rights are inferred.

No upstream activity occurs before local job validation and HTTP listener
startup. A stale/invalid cursor or unavailable rights disables the affected
job without skipping or deleting the cursor; other prepared jobs keep running.
If all locally prepared jobs are unavailable, the server reports this explicitly
and can still serve authorized retained history. If no selected source has
current collect rights at all, startup fails before creating a database.
Temporary errors retry with bounded exponential delay and provider Retry-After.
Unknown omissions remain missing and block scheduled cursor advancement.
The app web-readiness endpoint indicates HTTP—not provider freshness or collector
health. The historical UI shows delivery time, knowledge/receipt and source
quality; refresh it to see newer retained observations. Do not equate any
publication target or age with real-time grid telemetry.

Use an absolute local SQLite path and one process per database. The legacy
explicit-window Nordic and one-off import commands retain their existing
behavior; do not run them concurrently on the collector's database.
No named-link net-pair total is inferred, and no market-prices source is enabled.
Actual provider availability remains subject to their own service, terms and
current grant review dates.

## Optional Nordic pilot supervisor

The default (no arguments) remains the offline synthetic web demonstration.
Explicitly select one or more distinct reviewed sources to run background
ingestion under that same HTTP process:

```sh
umask 077
mkdir -p data
# Set START to an aligned UTC delivery time within seven days of each pilot's
# initial publication horizon. On restart use the same starting boundary.
cargo run --locked -- scheduled-flow svk-se3-se4,svk-dk2-se4,energinet-dk2-se4 "$START" data/control-room.sqlite
```

All jobs are validated locally before the listener starts and before any
upstream request. Their durable cursors use a scheduled-purpose namespace,
separate from explicit historical one-off imports. A new job or a stale
cursor cannot skip more than seven days of history; resolve longer gaps
explicitly, rather than silently moving a checkpoint to the present.
A source-reported null counts as a missing reading; an unknown omitted
interval stalls its scheduled cursor and retries with backoff. Only a narrowly
reviewed [documented gap disposition](documented-gaps.md) can acknowledge a
verified permanent source omission after a successful validated response. It
never creates a measured value. Older backfill beyond the recent pilot window
needs separate tooling; the seven-day guard is intentionally not bypassed.

Svk requests up to one day of 15-minute data per twelve-hour tick, with one hour
of overlap and a conservative one-day publication lag. Twice-daily polling
ensures each bounded window can still advance more than elapsed time even with
overlap. Energinet requests
up to one hour of five-minute data every five minutes, with 15 minutes
of overlap and conservative 15-minute publication lag. The first request
is immediate after explicit startup, and catch-up is intentionally slow.
The supervisor shares one SQLite store and an HTTP client, at most two
in-flight jobs, and a serialized per-provider budget with minimum five
seconds between requests; both Svk streams share Retry-After state.
These are conservative pilot settings, not measured provider quota claims.
Use only one process for a given local pilot database.

Permanent errors stop only the affected job and report a safe category.
Shutdown cancels waits and requests, joins all runners and closes storage.
Private-ingestion mode does not return source values, restricted content,
credentials or raw provider errors through HTTP. The demo remains synthetic.
The optional public read mode below is separate and explicit.

### Explicitly combine collection and public read routes

The scheduled command above is private-ingestion only unless the operator also
chooses both existing public history environment settings. To enable the three
reviewed public physical-flow series in the **same running process**, use one
identical absolute database path for the CLI and the read setting:

```sh
umask 077
mkdir -p data
DATABASE="$(pwd)/data/control-room.sqlite"
CONTROL_ROOM_ENABLE_PUBLIC_FLOWS=1 CONTROL_ROOM_PERSISTED_DB="$DATABASE" \
  cargo run --locked -- scheduled-flow svk-se3-se4,svk-dk2-se4,energinet-dk2-se4 "$START" "$DATABASE"
```

Unlike standalone read-only mode, the explicit scheduled command may initialize
its configured local database. A mismatched or incomplete public setting is
rejected before opening any database or starting collection. The selected
public registry enables only the reviewed physical series for which current
rights permit display and export. The scheduler and versioned persisted
history API share one Store, not a second connection pool or process. The
synthetic demo and its API remain independent. Choose **Historical observations**
when authorized retained coverage is available; this separate read-only view
uses the `/api/v1/persisted/*` routes and labels historical data as not live.
No price data or credentials are enabled by this opt-in.
