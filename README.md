# Control Room

A planned European electricity dashboard with interactive bidding-zone maps, cross-border physical power flows, wholesale electricity prices and historical exploration.

The aim is the clarity of a grid control room, with a modern, responsive interface and transparent data provenance. This is an independent project, not affiliated with any transmission system operator. It is for information and analysis only, not for operational grid control, safety-critical functions, or time-critical decisions.

## Goals

- See physical power exchange between electricity bidding zones, its direction, magnitude, measurement time and source.
- Explore current and published future day-ahead prices, historical price curves and past flow snapshots across Nordic and European markets.
- Keep unknown, stale, preliminary and estimated values distinct from measured values. Never manufacture missing data.
- Run a single Rust executable in a single Docker container, with embedded SQLite and bundled web assets. No separate database server, worker or cron service.
- Use accessible HTML controls and charts alongside an interactive geographic map.

**Status:** the initial single-process foundation runs a clearly labeled synthetic demo. It does not retrieve real electricity data, store history in SQLite or require provider credentials yet. Real data remains disabled until applicable display, retention and redistribution permissions are verified.

## Run the synthetic demo

Requirements: Rust 1.100, Node.js 24 and npm. On Nix, enter the pinned development environment with `nix develop`.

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
```

Container (local demo):

```sh
docker build -t control-room:demo .
docker run --rm -p 127.0.0.1:8080:8080 control-room:demo
```

The final image has one non-root executable and a writable `/data` directory reserved for future embedded SQLite storage. No database or credentials are necessary for the demo. For the current route contract see [demo API](docs/demo-api.md).

## Project documents

- [Architecture](docs/architecture.md)
- [Data sources and rights](docs/data-sources.md)
- [Frontend and visual design](docs/frontend.md)
- [Implementation roadmap](docs/roadmap.md)
- [ADR 0001 – one process, SQLite](docs/adr/0001-single-process-sqlite.md)
- [ADR 0002 – browser rendering](docs/adr/0002-web-rendering.md)

The repository is public; selection of a code licence is pending. Data and basemap licences are independent of any future code licence.
