# Optional local geographic context (PMTiles)

Control Room draws approximate electricity bidding-zone boundaries with no network or separate map service. A local regional basemap is optional; the application remains usable without WebGL or an archive. This step adds geographic context, not additional power measurements or exact electrical infrastructure.

## Choose a compatible archive

Use a trusted [Protomaps v4 vector basemap](https://docs.protomaps.com/basemaps/downloads) in PMTiles v3 format (MVT). The source is based on OpenStreetMap and Natural Earth; [Protomaps documents ODbL Produced Work terms](https://docs.protomaps.com/basemaps/downloads). Keep the relevant OpenStreetMap attribution and [ODbL terms](https://opendatacommons.org/licenses/odbl/). The operator is responsible for the archive's origin, rights and any additional notices. A code licence does not confer rights to the map data.

- Prefer a **regional extract**, limited to Europe or the Nordics and suitable maximum zoom (for example 7–8), rather than the worldwide archive. Use the supported [PMTiles extract command](https://docs.protomaps.com/pmtiles/cli) from a permitted source.
- Pin the source/version and verify its published integrity hash; retain its licence and provenance with the archive. Do not fetch, scrape, prefetch or hotlink public OpenStreetMap tile servers. See [OSM tile usage policy](https://operations.osmfoundation.org/policies/tiles/).
- The archive is not placed in Git or downloaded by the application. No paid map account, external tile server or second process is needed.

## Reproduce the low-zoom Europe validation

The following bounded example was verified against Protomaps daily build
`20261229.pmtiles` (basemap v4.15.2; OpenStreetMap replication
2026-12-29 04:00 UTC). It uses the official [go-pmtiles v1.31.2
CLI](https://github.com/protomaps/go-pmtiles/releases/tag/v1.31.2). Verify
the platform-specific CLI binary against the release's published digest.
Keep the downloaded archive and its provenance outside the repository.

```sh
# Estimate first; this is a range-based archive extract, not tile scraping.
pmtiles extract https://build.protomaps.com/20261229.pmtiles europe-z6.pmtiles \
  --bbox=-26,32,45,73 --maxzoom=6 --download-threads=2 --overfetch=0.05 --dry-run
# Once the size/requests are acceptable, run once without --dry-run.
pmtiles extract https://build.protomaps.com/20261229.pmtiles europe-z6.pmtiles \
  --bbox=-26,32,45,73 --maxzoom=6 --download-threads=2 --overfetch=0.05
pmtiles verify europe-z6.pmtiles
sha256sum europe-z6.pmtiles
```

Measured result: 28 HTTP requests and about 11 MB transferred; 10,610,561
bytes in the extracted vector archive, with 262 directory tile entries.
The pinned source ETag was `"8d794f6683d1674103540ac151acef2d-524"` before
and after extraction. The local archive SHA-256 was
`db8641225083f7f9d80c3baca084019a11b72f66b37b231834ac72a1991edd5d`.
This is an integrity reference for that extraction, not verification of the
140 GB full planet file. The provider retains daily archives for only a
limited period; if this source expires, select a reviewed available build
from [Protomaps Builds](https://maps.protomaps.com/builds/), verify its version,
metadata, origin and rights, and record new size/digest after dry-run. Do not
retry repeatedly or silently replace a pinned build.

Retain credit to © OpenStreetMap contributors, Protomaps and Natural Earth,
[ODbL terms](https://opendatacommons.org/licenses/odbl/) and the source
date/version alongside the archive. Protomaps' official docs describe these
downloads as ODbL Produced Works. The extraction selects bounded tiles and
zoom levels; low-zoom tiles can include geographic context beyond the exact
bounding box. No access token, public OSM tile service or ongoing external
tile requests are needed. This archive is appropriate for overview context;
city-scale street detail requires a separately reviewed higher-zoom archive. Major place names included in these overview tiles can be drawn locally without additional map data.

## Enable or disable

Set `CONTROL_ROOM_BASEMAP` to the path of a compatible local, read-only archive readable by the process. For containers, mount only that file read-only and use its in-container path. Leave the environment variable unset for the usual zone-only map. Use only a trusted archive, not user-uploaded data. By setting this variable you deliberately publish the entire file: any visitor can download all bytes, not just individual visible map tiles. Choose only an archive with reviewed raw-redistribution rights; never configure private or custom maps, sensitive metadata, unrelated files, or archives containing private additions or trailing data. Keep any archive licence and provenance notices available with the published map. Replace the archive while the application is stopped and restart; files are verified at startup and must not change in place during serving. Startup computes a strong SHA-256 ETag incrementally; for huge archives this takes time, another reason to use regional extracts.

The Rust server exposes availability at `/api/v1/basemap` and only the configured archive at the fixed `/assets/basemap.pmtiles` URL. No request parameter can select a local file. The file is served over ordinary HTTP byte ranges (206/416) without whole-archive compression; HEAD and ETag conditionals are supported. Data is streamed in bounded 64 KiB reads. A malformed header, missing or changed archive is not advertised as available; source paths are not returned to clients.

The browser dynamically loads the [PMTiles reader](https://docs.protomaps.com/pmtiles/maplibre) (BSD-3-Clause npm package) only when configured. It uses a custom muted [Protomaps v4 layer style](https://docs.protomaps.com/basemaps/layers) with neutral slate earth/land cover, water, boundaries and roads; no hosted tile, sprite, font or glyph requests. The base avoids the thematic price palette so land outside a bidding zone does not suggest a price. The existing approximate bidding-zone polygons and schematic flow overlays remain above the base. Source credits are visible beneath the map and in its attribution control. The archive's extent determines where richer context is available. At settled map zoom 4.5 and above, a small viewport-scaled set of country names, capitals and large cities is selected from the archive's documented `places` layer. Browser HTML/system-font labels require no bundled font, glyph service or fetched gazetteer. The existing price-zone and flow labels always take priority; local place names are excluded from those labels, map controls, credits and projected flow paths. Geographic names are decorative, pointer-inert, and never replace the accessible energy data tables. An archive without the places layer still works normally. Street-scale detail remains follow-up work.

## Failure and tests

Missing optional configuration retains the existing zone-only map. Invalid vector metadata or a tile error removes the optional source and restores the original zone opacity; the price charts, zone/flow tables and map controls remain usable. Without WebGL, the existing table/chart fallback is unchanged. No operational or safety-critical use is intended.

Test fixture: `tests/fixtures/synthetic-context.pmtiles` is a 313-byte archive with two entirely invented shapes, generated by `python3 scripts/make-test-basemap.py tests/fixtures/synthetic-context.pmtiles`. It contains no licensed OSM data and is **for tests only**, never actual geographic context. It tests HTTP and browser integration without fetching a large archive. It is not a suitable default map and is not embedded in production assets.

- `cargo test --locked --test basemap`: availability, byte ranges including suffix and open-ended forms, invalid/multiple ranges, HEAD, ETags, two concurrent streamed reads, file change and malformed header.
- `frontend/tests/basemap.browser.mjs`: optional Chromium smoke test with three isolated loopback instances (fixture configured, no archive and bad metadata), verifies 206 reads, visible attribution, zero external HTTP requests, desktop/mobile layout, no fabricated place labels in the invented fixture and retained zone/flow markers on fallback. With a reviewed local archive containing places, add `--real-places` to verify zoom-gated labels, collision avoidance, keyboard focus, mobile and no glyph requests. See usage at the top of the test script.

The real low-zoom regional archive described above was also validated in local Chromium: 53 synthetic zone and 100 synthetic flow overlays remained usable in Europe and Nordic views; actual OSM land and water appeared with visible ODbL/OpenStreetMap attribution, local HTTP 206 range reads, no external HTTP assets, no horizontal overflow at 390px, and the unchanged zone-only fallback. The geographic archive itself is not a test fixture or repository artifact.
