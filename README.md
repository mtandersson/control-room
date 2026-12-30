# Control Room

A developing European electricity dashboard with interactive bidding-zone maps, cross-border physical power flows, wholesale electricity prices and historical exploration.

The aim is the clarity of a grid control room, with a modern, responsive interface and transparent data provenance. This is an independent project, not affiliated with any transmission system operator. It is for information and analysis only, not for operational grid control, safety-critical functions, or time-critical decisions.

## Goals

- See physical power exchange between electricity bidding zones, its direction, magnitude, measurement time and source.
- Explore current and published future day-ahead prices, historical price curves and past flow snapshots across Nordic and European markets.
- Keep unknown, stale, preliminary and estimated values distinct from measured values. Never manufacture missing data.
- Run a single Rust executable in a single Docker container, with embedded SQLite and bundled web assets. No separate database server, worker or cron service.
- Use accessible HTML controls and charts alongside an interactive geographic map.

**Status:** the default web application is a clearly labeled synthetic demonstration whose interactive Europe-wide map has 53 approximate zone/area polygons, 50 independently generated price series, 102 documented named-area relationships depicted as illustrative flows, selectable charts and interval replay. It requires no database, external tile service or data-provider credentials and initiates no upstream data fetch. The Rust foundation now includes SQLite revision/history storage, a rights-gated one-off flow importer, an in-process scheduler implementation and an optional persisted history API. The scheduler runs only with the explicit `collect` or `scheduled-flow` operator subcommand. The separate persisted history routes can be mounted through an explicit read-only operator opt-in or within the same explicitly scheduled process and shared database; the default dashboard remains synthetic and an explicitly selected historical view is available only for authorized persisted observations. Disconnected Rebase and OMIE parser candidates have no ingestion, transport or rights grants. Real market prices and live European-wide observations are not enabled. The data rights and source limitations documented in this repository apply independently of the code licence.

## Preview

![Default European bidding-zone map and SE4 price chart, clearly labelled synthetic demo](docs/images/demo-europe.webp)

*Default dashboard at the linked preview revision, with generated example flows and prices, not actual market data. Optional local geographic context and rights-gated historical observations are configured separately as described below. Approximate zone geometry: [Electricity Spot](https://electricity-spot.com/data#the-boundaries-and-why-they-exist) and [Natural Earth](https://www.naturalearthdata.com/), [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/); styled, coloured and annotated for this application.*

[Reproduce this preview](docs/preview.md).

## Local development

Run `just dev` in the direnv shell, or `nix develop -c just dev` from the
repository root. Open <http://127.0.0.1:5173/>. The first run installs frontend
dependencies and builds the assets and Rust server. Vite updates the UI as
you edit it. Rust, migration, and Cargo changes restart the API on port 8080.
The development command overrides `CONTROL_ROOM_BIND` for the Vite proxy.
Restart with Ctrl+C and `just dev` after editing `.env`.

## Run the synthetic demo

Requirements: Rust 1.100, Node.js 24 and npm. On Nix, enter the pinned
flake development environment with `nix develop`. Alternatively, if `direnv`
is installed and its [shell hook](https://direnv.net/docs/hook.html) is enabled,
approve the checked-in `.envrc` once from this checkout:

```sh
direnv allow
```

The `.envrc` loads the same flake development shell; no application settings,
provider credentials or data are loaded by it. Run the following build and
start commands inside either the `nix develop` shell or the direnv-managed
shell. Without Nix, use the required toolchain directly.

```sh
npm ci --prefix frontend
npm run build --prefix frontend
cargo run --locked
```

Open <http://127.0.0.1:8080/>. Assets are embedded at build time: the executable needs neither Node nor frontend files at runtime. Run `npm run build --prefix frontend` before compiling Rust, including when frontend code changes. Set `CONTROL_ROOM_BIND` to an explicit socket address to change the listener.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
npm run check --prefix frontend
cargo build --locked
bash scripts/smoke.sh target/debug/control-room
node --test frontend/tests/*.test.mjs
CHROMIUM_BIN=chromium node frontend/tests/run-browser.mjs
```

The last command starts its own loopback servers and a disposable Chromium
profile. Pass test names, such as `europe-demo`, to run only those.

Container (local demo):

```sh
docker build -t control-room:demo .
docker run --rm -p 127.0.0.1:8080:8080 control-room:demo
```

Build from a clean source checkout. The build context includes only compile-time inputs; local databases, archives, credentials and nested environment files are excluded. Keep those files outside the checkout anyway. The final image has one non-root executable and a writable `/data` directory for optional local storage. No database or credentials are necessary for the demo. See [demo API](docs/demo-api.md) for the routes actually served by default.

For optional persistent imports or scheduled collection, follow [container persistence and non-root ownership](docs/container-persistence.md). The demo does not need a volume.

Published GHCR images use two independent paths. The rolling
`ghcr.io/mtandersson/control-room:latest` follows successful main CI;
a superseded run is skipped if main has already advanced, so an older build
cannot overwrite a newer publication. Stable release tags (`vX.Y.Z`) and their
`sha-<commit>` aliases are published only by version-tag CI, which never
modifies `latest`. Both paths publish the tested, revision-labelled image only
after the required checks pass, never from a pull request.

### Private live view for SE1–SE4 (operator only)

`CONTROL_ROOM_ENABLE_PRIVATE_LIVE=1` shows real price, consumption, physical flow and transfer capacity for your own use. The owner-only view caches observations in `data/private-live.sqlite` across restarts. Settings and keys can be kept in an untracked `.env` file; see [`.env.example`](.env.example). See [private live view](docs/private-live.md).

### Optional local geographic context

The default map uses bundled approximate bidding-zone geometry, not an external map service. A compatible PMTiles archive can be configured locally for richer context. Only an archive explicitly cleared for **entire-file public download** may be used. Follow [local basemap](docs/local-basemap.md) for the configuration, licence obligations and fallback behavior. No archive is downloaded automatically. For street-level detail without preparing an archive, set `CONTROL_ROOM_ENABLE_OPENFREEMAP=1` and choose **Online detailed map** in the browser. The browser only contacts OpenFreeMap after this explicit opt-in; see [detailed context, terms and privacy](docs/local-basemap.md#optional-online-detailed-map).

### Optional one-off flow import (operator only)

The `import-flow` subcommand is separate from the demo server. It makes a real provider request and writes to a caller-specified local SQLite file after checking the exact reviewed ingest and retention grants. It accepts only the three configured physical-flow pilot series; the operator must confirm the currently applicable source terms. In particular, Svenska kraftnät publishes daily data, not a live feed, and Energinet's five-minute readings are preliminary, not settlement data.

```sh
# Example: one completed, aligned 15-minute delivery interval.
# Keep downloaded provider observations outside the source checkout.
umask 077
mkdir -m 700 -p "$HOME/.local/share/control-room"
cargo run --locked -- import-flow svk-se3-se4 \
  2025-01-03T11:00:00Z 2025-01-03T11:15:00Z \
  "$HOME/.local/share/control-room/flow-history.sqlite"
```

Accepted source identifiers: `svk-se3-se4`, `svk-dk2-se4` (15 minutes) and `energinet-dk2-se4` (5 minutes). A window is UTC, half-open, aligned to the native resolution, already completed and no longer than 24 hours. An absent observation is not a measured zero. A one-off import may contain gaps and reports only a count, never upstream values. Keep the database local, outside the public repository and accessible only to its owner. Import success does not itself enable public display, mount the persisted routes or schedule recurring polling. No provider token is required for these specific anonymous sources; no other provider is enabled by this command.

### Optional attributed physical-flow history API (operator only)

After importing approved data and stopping all writers, the executable can open an existing initialized database read-only and mount a separate, rights-gated history API. Both environment settings are required. The selected three pilot series must have current retention, public display and raw-export permission; expired or unreviewed sources remain denied. This option deliberately makes eligible retained observations available to anonymous HTTP clients, with source credit and modification notices. It is not a private/authenticated server mode. The default dashboard and its original demo routes remain visibly synthetic. With authorized capabilities available, select **Historical observations** to open the separate historical physical-flow view; it never includes synthetic substitutes for missing provider observations or market prices. This shows retained past observations with source, quality, selected delivery time and knowledge cutoff, not a live feed. No provider request or scheduler is triggered. Do not serve the database file itself.

```sh
CONTROL_ROOM_ENABLE_PUBLIC_FLOWS=1 \
CONTROL_ROOM_PERSISTED_DB="$HOME/.local/share/control-room/flow-history.sqlite" \
cargo run --locked
```

Alternatively, use `CONTROL_ROOM_ENABLE_NESO_NAMED_LINK_HISTORY=1` with the same existing absolute database setting to mount only the reviewed NESO named-link history (four links, archive and rolling products kept separate). Explicitly set both flags to `1` for the combined read-only catalog. These are attributed retained observations, not live feeds or net border totals; no named-link collection is started. Any named-link flag is incompatible with `scheduled-flow`. The historical view uses product-specific, individually named link measurements, with GB metering-end attribution, native 30-minute charts and a Europe-wide map. The original Nordic historical behavior and synthetic demonstration remain separate; no pair total or synthetic price is inferred.

See [persisted history](docs/persisted-history.md) for precise request limits, configuration and security constraints. Invalid or incomplete configuration fails closed; ordinary demo mode requires no history settings.

### Optional no-key collection and retained history (operator only)

`collect all` starts the reviewed anonymous Svenska kraftnät, Energinet and
rolling NESO physical-flow jobs **inside the web process** and makes only the
currently authorized retained catalog available to the separate observations
view. It requires no API key or separate cron/worker. Use `collect nordic`
or `collect neso` to select just one group. Explicit collection never makes
the synthetic dashboard into a real feed.

```sh
umask 077
mkdir -m 700 -p "$HOME/.local/share/control-room"
cargo run --locked -- collect all "$HOME/.local/share/control-room/flow-history.sqlite"
```

Open <http://127.0.0.1:8080/> and choose **Historical observations** to see
eligible retained readings. Initial imports may take time, and freshness is
source-specific; see delivery time, quality, receipt time and expected delay.
The Nordic catalog includes the two reviewed Svk borders and the Energinet
DK2–SE4 measurement as a separate feed. The NESO rolling product covers four
individually measured GB-end links; imported archive values remain independently
readable but the archive is not automatically fetched. No licensed prices,
pair-total derivations or further sources are enabled. All actual data routes
are anonymous HTTP, not an authenticated view; bind or expose only to the
intended audience. Keep the SQLite database private.

Use one private absolute database path, omit the separate historical read
environment flags in this mode, and do not start a second writer. Previously
successful scheduled cursors resume, not jump to the present. An overdue
cursor, expired rights or failed source can stop that collector without
fabricating values or hiding retained observations; inspect the safe diagnostics.
See [bounded collection](docs/scheduler.md#standard-no-key-collection) and
[container persistence](docs/container-persistence.md) before enabling.

### Optional explicit-window Nordic collection (operator only)

The `scheduled-flow` subcommand explicitly selects one or more reviewed pilot
sources and a local database, starts bounded ingestion jobs in the same process
as HTTP, and retains independent scheduled cursors. This is not a real-time feed
or a broad historical backfill tool. Public read routes require the separate
paired opt-in above and must share the identical absolute database path. Do not
start another writer or expose the SQLite file. See [the scheduler guide](docs/scheduler.md)
for explicit startup syntax, conservative polling, gap behavior and limits.

## Project documents

- [Architecture](docs/architecture.md)
- [Data sources and rights](docs/data-sources.md)
- [Frontend and visual design](docs/frontend.md)
- [Optional local basemap](docs/local-basemap.md)
- [Private live view](docs/private-live.md)
- [Public display: rights per source](docs/public-release-review.md)
- [Persisted history API](docs/persisted-history.md)
- [Historical observations view](docs/historical-frontend.md)
- [Optional in-process scheduler](docs/scheduler.md)
- [Container persistence and ownership](docs/container-persistence.md)
- [Rebase flow candidate (disconnected)](docs/rebase-flow-candidate.md)
- [Price-source release decision](docs/price-source-decision.md)
- [Implementation roadmap](docs/roadmap.md)
- [ADR 0001 – one process, SQLite](docs/adr/0001-single-process-sqlite.md)
- [ADR 0002 – browser rendering](docs/adr/0002-web-rendering.md)

## Licence

The source code is released under the [MIT licence](LICENSE).

The licence covers this project's code only. It grants no rights to data from any provider (prices, consumption, flows or capacity), to the bundled bidding-zone geometry ([CC BY 4.0](frontend/src/dashboard/assets/NOTICE.md)), to the preview image that shows it, or to basemap data. Those keep their own terms; see [data sources and rights](docs/data-sources.md).

The container image carries the licences of the bundled third-party code in `/usr/share/doc/control-room/`, and its web server serves them at `/third-party-licenses.txt`. A locally built executable does not include that file.
