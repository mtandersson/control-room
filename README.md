# Control Room

A planned European electricity dashboard with interactive bidding-zone maps, cross-border physical power flows, wholesale electricity prices and historical exploration.

The aim is the clarity of a grid control room, with a modern, responsive interface and transparent data provenance. This is an independent project, not affiliated with any transmission system operator.

## Goals

- See physical power exchange between electricity bidding zones, its direction, magnitude, measurement time and source.
- Explore current and published future day-ahead prices, historical price curves and past flow snapshots across Nordic and European markets.
- Keep unknown, stale, preliminary and estimated values distinct from measured values. Never manufacture missing data.
- Run a single Rust executable in a single Docker container, with embedded SQLite and bundled web assets. No separate database server, worker or cron service.
- Use accessible HTML controls and charts alongside an interactive geographic map.

**Status:** architecture and implementation planning. There is no working application yet. Real data is enabled only where the applicable display, retention and redistribution permissions have been verified. A synthetic demo is planned so development needs no credentials.

## Project documents

- [Architecture](docs/architecture.md)
- [Data sources and rights](docs/data-sources.md)
- [Frontend and visual design](docs/frontend.md)
- [Implementation roadmap](docs/roadmap.md)
- [ADR 0001 – one process, SQLite](docs/adr/0001-single-process-sqlite.md)
- [ADR 0002 – browser rendering](docs/adr/0002-web-rendering.md)

The repository is public; selection of a code licence is pending. Data and basemap licences are independent of any future code licence.
