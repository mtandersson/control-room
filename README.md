# Control Room

A developing European electricity dashboard with interactive bidding-zone maps, cross-border physical power flows, wholesale electricity prices and historical exploration.

The aim is the clarity of a grid control room, with a modern, responsive interface and transparent data provenance. This is an independent project, not affiliated with any transmission system operator. It is for information and analysis only, not for operational grid control, safety-critical functions, or time-critical decisions.

## Goals

- See physical power exchange between electricity bidding zones, its direction, magnitude, measurement time and source.
- Explore current and published future day-ahead prices, historical price curves and past flow snapshots across Nordic and European markets.
- Keep unknown, stale, preliminary and estimated values distinct from measured values. Never manufacture missing data.
- Run a single Rust executable in a single Docker container, with embedded SQLite and bundled web assets. No separate database server, worker or cron service.
- Use accessible HTML controls and charts alongside an interactive geographic map.

**Status:** the app shows real prices, flows, transfer capacity, consumption and production for the person running it, and only for them; see [private live view](docs/private-live.md). Most values need no key. The app is not published with real values; see [what each source allows](docs/public-release-review.md).

## Local development

Run `just dev` in the direnv shell, or `nix develop -c just dev` from the
repository root. Open <http://127.0.0.1:5173/>. The first run installs frontend
dependencies and builds the assets and Rust server. Vite updates the UI as
you edit it. Rust and Cargo changes restart the API on port 8080.
The development command overrides `CONTROL_ROOM_BIND` for the Vite proxy.
Restart with Ctrl+C and `just dev` after editing `.env`.

`just arrows` opens a separate editor for [moving the map's arrows and zone
names](docs/flow-arrows.md) by dragging them. `just types` regenerates the OpenAPI
and TypeScript contracts after changing [the server's answers](docs/architecture.md#the-answers-types).
`just check-types` verifies the generated files without rewriting them.

## Run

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

The server reads its sources from the start and keeps what it reads in `data/control-room.sqlite`; see [database](docs/database.md). Settings and optional keys can be kept in an untracked `.env` file; see [`.env.example`](.env.example). Set `CONTROL_ROOM_OFFLINE=1` to contact no source and inspect an existing current-schema database read-only, or use ephemeral memory if the default file is absent. See the [backup and recovery runbook](docs/database.md#private-backup-and-recovery) for deliberate migrations and rollback.

The checks below contact no source:

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
bash scripts/api-contract.sh check
npm run check --prefix frontend
cargo build --locked
bash scripts/smoke.sh target/debug/control-room
node --test frontend/tests/*.test.mjs
CHROMIUM_BIN=chromium node frontend/tests/run-browser.mjs
```

The last command starts its own loopback servers and a disposable Chromium
profile. Pass test names, such as `live`, to run only those.

Container:

```sh
docker build -t control-room:local .
docker run --rm -v control-room-live:/data -p 127.0.0.1:8080:8080 \
  -e CONTROL_ROOM_PRIVATE_LIVE_ALLOW_REMOTE=1 control-room:local
```

Publish the port on loopback only: there is no application authentication. The server listens on every address inside the container, and refuses to start there without the flag that says you restrict access yourself. For remote use, protect the entire application behind an owner-only authenticated boundary; do not publish the backend port. See [network boundary and verified reference proxy](docs/private-access.md).

Build from a clean source checkout. The build context includes only compile-time inputs; local databases, archives, credentials and nested environment files are excluded. Keep those files outside the checkout anyway. The final image has one non-root executable and a writable `/data` directory for the database; see [container persistence and non-root ownership](docs/container-persistence.md).

Published GHCR images use two independent paths. The rolling
`ghcr.io/mtandersson/control-room:latest` follows successful main CI;
a superseded run is skipped if main has already advanced, so an older build
cannot overwrite a newer publication. Stable release tags (`vX.Y.Z`) and their
`sha-<commit>` aliases are published only by version-tag CI, which never
modifies `latest`. Both paths publish the tested, revision-labelled image only
after the required checks pass, never from a pull request.

### Optional local geographic context

The default map uses bundled approximate bidding-zone geometry, not an external map service. A compatible PMTiles archive can be configured locally for richer context. Only an archive explicitly cleared for **entire-file public download** may be used. Follow [local basemap](docs/local-basemap.md) for the configuration, licence obligations and fallback behavior. No archive is downloaded automatically. For street-level detail without preparing an archive, set `CONTROL_ROOM_ENABLE_OPENFREEMAP=1` and choose **Online detailed map** in the browser. The browser only contacts OpenFreeMap after this explicit opt-in; see [detailed context, terms and privacy](docs/local-basemap.md#optional-online-detailed-map).

## Project documents

- [Architecture](docs/architecture.md)
- [Generated OpenAPI contract](docs/api/openapi.json)
- [Database](docs/database.md)
- [Data sources and rights](docs/data-sources.md)
- [Frontend and visual design](docs/frontend.md)
- [Optional local basemap](docs/local-basemap.md)
- [Private live view](docs/private-live.md)
- [Owner-only network boundary](docs/private-access.md)
- [Public display: rights per source](docs/public-release-review.md)
- [Container persistence and ownership](docs/container-persistence.md)
- [Price-source release decision](docs/price-source-decision.md)
- [Implementation roadmap](docs/roadmap.md)
- [Stable release acceptance](docs/release-acceptance.md)
- [ADR 0001 – one process, SQLite](docs/adr/0001-single-process-sqlite.md)
- [ADR 0002 – browser rendering](docs/adr/0002-web-rendering.md)

## Licence

The source code is released under the [MIT licence](LICENSE).

The licence covers this project's code only. It grants no rights to data from any provider (prices, consumption, flows or capacity), to the bundled bidding-zone geometry ([CC BY 4.0](frontend/src/dashboard/assets/NOTICE.md)) or to basemap data. Those keep their own terms; see [data sources and rights](docs/data-sources.md).

The container image carries the licences of the bundled third-party code in `/usr/share/doc/control-room/`, and its web server serves them at `/third-party-licenses.txt`. A locally built executable does not include that file.
