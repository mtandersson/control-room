# In-process job scheduling (foundation)

`ingest` provides unactivated scheduling building blocks. The executable serves
a synthetic dashboard by default and supports a separate, explicit read-only
persisted history mount. Neither mode activates the scheduler. A later source
integration explicitly constructs a job supervisor with approved provider configurations, data permissions,
checkpoint-backed storage and source-status reporting.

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
Real providers, status endpoints, prioritized scheduling and durable backfill
integration will be wired in subsequent reviewed changes. History API, coverage,
and rights-gated egress are not supplied by this module.
