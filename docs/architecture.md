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
| `error` | The one form that the API's errors have |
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

The Rust HTTP API is the source of truth. Its generated [OpenAPI document](api/openapi.json)
describes routes, parameters and response types, including the notification stream.
The frontend uses the generated TypeScript client and declarations in
`frontend/src/api/generated/`.
This is the single generated HTTP DTO source. An omitted field and an explicit
null are different wire values; preserve their Serde semantics in its schema.
The migration in [#260](https://github.com/mtandersson/control-room/pull/260)
verified 44 bidirectional TypeScript assignability assertions covering every legacy DTO before
retiring the old generator. The real HTTP/schema parity tests and typed request
and response checks remain active.

The descriptions in it are the doc comments of the handlers, the types and their
fields: the first line above a handler is its summary. Say which unit a number
has, and what null, an omitted field, an empty list and zero mean where they can
occur. A test fails when something has no description.

After changing a route or an answer type, regenerate the contracts with `just types`.
Run `just check-types` to verify them. On a fresh checkout, first install the locked
frontend dependencies and build the bundled assets:

```sh
npm ci --prefix frontend
npm run build --prefix frontend
just types
just check-types
```

Commit the generated files together with the Rust changes. `cargo test --locked`
checks the Rust-to-contract generation, and CI separately checks that the committed
TypeScript client matches the OpenAPI document. The generator runs from the locked frontend development dependencies. It is invoked
locally rather than downloaded at runtime. The generated fetch client contains
MIT-licensed Hey API runtime code; the source distribution and container notices
retain its licence.
The checked-in contracts break the bootstrap dependency: the normal frontend build
uses them before Rust compiles and embeds the assets. The Docker build does not
need a schema service, the schema documentation, or regeneration of the API types.
The generated schema contains the API's shapes, not live data or API keys. No Swagger
UI or additional server endpoint is needed to use it; it lives in the repository.

Live notifications remain Server-Sent Events: the `changed` message indicates which
answers to fetch again. OpenAPI describes the stream, and the frontend's existing
`EventSource` implementation handles reconnecting and delivery.

## Errors

Every error of the API, also for an unknown address, is the same JSON object,
`ApiError` in the OpenAPI document and `src/error.rs`:

```json
{ "code": "unknown_zone", "message": "There are no such figures for this zone." }
```

`code` is for programs. `message` is a sentence that the page shows as it is, so
it says nothing about files, statements or keys. A handler returns
`Result<_, ApiError>` and takes `Query` and `Body` from `src/error.rs`, not from
Axum, whose own errors are plain text. `Local` comes first among a private
route's arguments, so that nothing is told to a request from another host. The
page turns a failure into words with `reasonOf` in `frontend/src/api/client.ts`,
also one without an answer from the server.

A source that does not answer is not an error of the API: the answer then has
the values there are, and a `status`. The map archive is outside the contract, and
its own errors are a status code only.

## Tests

`cargo test`, `node --test` for the page's models, and browser tests in Chromium.
They use invented values and never contact a source: the browser tests answer the
page's requests themselves, from a server started with `CONTROL_ROOM_OFFLINE=1`.

Decisions: [one process, SQLite](adr/0001-single-process-sqlite.md),
[web rendering](adr/0002-web-rendering.md).
