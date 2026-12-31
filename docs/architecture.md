# Architecture

One Rust process serves the web app and its API, and reads the data sources in
the background. There is no other service, worker or database server.

```mermaid
flowchart LR
  P[Data sources] --> L
  subgraph App["One Rust process"]
    L[Private live view] <--> S[(SQLite database)]
    L --> A[Axum API]
    A --> W[Bundled web assets]
  end
  W --> B[Browser]
  A --> B
```

| Module | What it does |
| --- | --- |
| `http`, `places` | The page's assets, health, and the names and places of the zones |
| `live` | Real values for the owner: reading the sources, keeping them and serving them. See [private live view](private-live.md) |
| `store` | The one [database](database.md): tables, migrations, and writing and reading values |
| `rights` | Which source and series may be used, by whom and until when. See [provider rights](provider-rights.md) |
| `basemap` | An optional local map archive. See [local basemap](local-basemap.md) |

The application is private. There is no mode that shows real values to others;
one existed for a few physical flow series and was removed when it was decided
not to publish the app. The [public release review](public-release-review.md)
lists what each source would allow.

## Conventions

- Times are UTC and intervals half-open, `[start, end)`. Source resolutions are
  kept. The page shows local time.
- Flow is net power in MW and signed: positive is `a` → `b` of the border.
  Capacity is a separate measure per direction, and measures of capacity are not
  comparable with each other.
- A day-ahead price is a published auction result, not a forecast. What has not
  been published is unavailable.
- Zero is a value. A missing value stays missing and is never filled in with a
  synthetic or estimated one. A source that fails keeps its earlier values,
  marked stale.
- Keys are read at runtime, each is sent to its own origin only, and they never
  reach the browser, the database, logs or errors.

## The answers' types

The page's types in `frontend/src/dashboard/api.ts` are generated from the Rust
structs that are serialized. After a change to one, run `just types` and commit
the file; `cargo test` fails when it is out of date. A field that is left out
rather than null needs `#[ts(optional)]` beside `skip_serializing_if`.

## Tests

`cargo test`, `node --test` for the page's models, and browser tests in Chromium.
They use invented values and never contact a source: the browser tests answer the
page's requests themselves, from a server started with `CONTROL_ROOM_OFFLINE=1`.

Decisions: [one process, SQLite](adr/0001-single-process-sqlite.md),
[web rendering](adr/0002-web-rendering.md).
