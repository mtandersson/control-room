# Control Room

A developing European electricity dashboard with interactive bidding-zone maps, cross-border physical power flows, wholesale electricity prices and historical exploration.

The aim is the clarity of a grid control room, with a modern, responsive interface and transparent data provenance. This is an independent project, not affiliated with any transmission system operator. It is for information and analysis only, not for operational grid control, safety-critical functions, or time-critical decisions.

## Goals

- See physical power exchange between electricity bidding zones, its direction, magnitude, measurement time and source.
- Explore current and published future day-ahead prices, historical price curves and past flow snapshots across Nordic and European markets.
- Keep unknown, stale, preliminary and estimated values distinct from measured values. Never manufacture missing data.
- Run a single Rust executable in a single Docker container, with embedded SQLite and bundled web assets. No separate database server, worker or cron service.
- Use accessible HTML controls and charts alongside an interactive geographic map.

**Status:** by default the app is a clearly labelled synthetic demonstration, with 53 approximate zones, 50 generated price series and 102 illustrative flows. It needs no database, keys or network. The [private live view](docs/private-live.md) shows real prices, flows, transfer capacity, consumption and production for the person running it. The app is not published with real values; see [what each source allows](docs/public-release-review.md).

## Preview

![Default European bidding-zone map and SE4 price chart, clearly labelled synthetic demo](docs/images/demo-europe.webp)

*Default dashboard at the linked preview revision, with generated example flows and prices, not actual market data. Optional local geographic context is configured separately as described below. Approximate zone geometry: [Electricity Spot](https://electricity-spot.com/data#the-boundaries-and-why-they-exist) and [Natural Earth](https://www.naturalearthdata.com/), [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/); styled, coloured and annotated for this application.*

[Reproduce this preview](docs/preview.md).

## Local development

Run `just dev` in the direnv shell, or `nix develop -c just dev` from the
repository root. Open <http://127.0.0.1:5173/>. The first run installs frontend
dependencies and builds the assets and Rust server. Vite updates the UI as
you edit it. Rust and Cargo changes restart the API on port 8080.
The development command overrides `CONTROL_ROOM_BIND` for the Vite proxy.
Restart with Ctrl+C and `just dev` after editing `.env`.

`just arrows` opens a separate editor for [moving the map's arrows and zone
names](docs/flow-arrows.md) by dragging them.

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

To keep the private live view's values, follow [container persistence and non-root ownership](docs/container-persistence.md). The demo does not need a volume.

Published GHCR images use two independent paths. The rolling
`ghcr.io/mtandersson/control-room:latest` follows successful main CI;
a superseded run is skipped if main has already advanced, so an older build
cannot overwrite a newer publication. Stable release tags (`vX.Y.Z`) and their
`sha-<commit>` aliases are published only by version-tag CI, which never
modifies `latest`. Both paths publish the tested, revision-labelled image only
after the required checks pass, never from a pull request.

### Private live view for SE1–SE4 (operator only)

`CONTROL_ROOM_ENABLE_PRIVATE_LIVE=1` shows real price, consumption, physical flow and transfer capacity for your own use. What it reads is kept in `data/control-room.sqlite`; see [database](docs/database.md). Settings and keys can be kept in an untracked `.env` file; see [`.env.example`](.env.example). See [private live view](docs/private-live.md).

### Optional local geographic context

The default map uses bundled approximate bidding-zone geometry, not an external map service. A compatible PMTiles archive can be configured locally for richer context. Only an archive explicitly cleared for **entire-file public download** may be used. Follow [local basemap](docs/local-basemap.md) for the configuration, licence obligations and fallback behavior. No archive is downloaded automatically. For street-level detail without preparing an archive, set `CONTROL_ROOM_ENABLE_OPENFREEMAP=1` and choose **Online detailed map** in the browser. The browser only contacts OpenFreeMap after this explicit opt-in; see [detailed context, terms and privacy](docs/local-basemap.md#optional-online-detailed-map).

## Project documents

- [Architecture](docs/architecture.md)
- [Database](docs/database.md)
- [Data sources and rights](docs/data-sources.md)
- [Frontend and visual design](docs/frontend.md)
- [Optional local basemap](docs/local-basemap.md)
- [Private live view](docs/private-live.md)
- [Public display: rights per source](docs/public-release-review.md)
- [Container persistence and ownership](docs/container-persistence.md)
- [Price-source release decision](docs/price-source-decision.md)
- [Implementation roadmap](docs/roadmap.md)
- [ADR 0001 – one process, SQLite](docs/adr/0001-single-process-sqlite.md)
- [ADR 0002 – browser rendering](docs/adr/0002-web-rendering.md)

## Licence

The source code is released under the [MIT licence](LICENSE).

The licence covers this project's code only. It grants no rights to data from any provider (prices, consumption, flows or capacity), to the bundled bidding-zone geometry ([CC BY 4.0](frontend/src/dashboard/assets/NOTICE.md)), to the preview image that shows it, or to basemap data. Those keep their own terms; see [data sources and rights](docs/data-sources.md).

The container image carries the licences of the bundled third-party code in `/usr/share/doc/control-room/`, and its web server serves them at `/third-party-licenses.txt`. A locally built executable does not include that file.
