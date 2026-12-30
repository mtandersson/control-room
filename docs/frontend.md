# Frontend and visual direction

The visual goal: an original, polished European control-room dashboard inspired by the information hierarchy of [Svenska kraftnät's Kontrollrummet](https://www.svk.se/om-kraftsystemet/kontrollrummet/), not a copy of its assets, layout or private endpoints.

## Stack

Svelte + TypeScript + Vite, MapLibre GL JS for a real geographic map, modular Apache ECharts with SVG rendering for price charts. Build static assets once and serve them from the single Rust binary. Use ordinary HTML text, controls and tables so users can copy numbers and select text. WebAssembly itself does not prevent selection, but an all-canvas UI does; a heavy Rust/WASM renderer adds little here. Add WASM selectively later if measured bottlenecks justify it.

### Visual layout

```text
+-------------------------------------------------------------+
| CONTROL ROOM   Live / Replay   Last checked   Source status |
| Generation / Load / Net flow (when available)        |
+-----------------------------------+-------------------------+
|                                   | SELECTED ZONE / BORDER  |
|   Europe geographic map           | Hour/quarter price      |
|   Price-filled zones              | Today + tomorrow chart  |
|   Directional power flow arrows   | Historical range        |
|   Zoom to Nordic / continental    | In/out border table     |
|                                   | Source, age, coverage   |
+-----------------------------------+-------------------------+
|     Timeline  [ earlier ] [ selected UTC time ] [ latest ]  |
|     Physical / scheduled     Price scale      Map credits   |
+-------------------------------------------------------------+
```

- Graphite sea, quiet land/coast details, deliberate blue-to-amber price ramp with explicit negative/zero and a distinct missing hatch. High contrast, color not sole encoding, diverging scales where appropriate. Preserve typography and spacing; restrained motion, polished transitions and clear focus.
- Each canonical observed border gets a compact schematic arrow exporter→importer, width proportional to absolute MW on a fixed scale across replay, label/value at readable zoom or on hover/focus. A cached geometric anchor uses the pinned polygon outline: a shared seam with opposite interior-side probes; simplified intersecting outlines with the same probes; or the midpoint of the closest edge pair for separated polygons. It is not a cable route, infrastructure point or inferred topology. Reproject a constant-size screen glyph after each settled camera/layout change; zero is a dot, unavailable a dashed glyph without arrowhead, and parallel named measurements have stable separate display lanes. If approximate geometry is ambiguous, keep the exact row/table available rather than inventing an anchor. Physical and scheduled overlays independent, not combined.
- Click zone/border to show selected delivery period, current auction price, current/historical flow, import/export breakdown, stepped price curve; include source, publication/measurement time, freshness, native resolution, currency and units. Use time-aware chart axes with native intervals and gaps. Future published auction points and unpublished values distinct; no linear interpolation through missing prices. Show Now indicator, local CET/CEST or zone time, UTC share links, offsets on repeated DST hours.
- Timeline moving away from live pauses live state. Offer Back to latest and a dated historical selection; separate as-revised from as-known-at-the-time views. Source-specific timestamps remain visible, not fictitious synchronized values. Preserve selection and reject stale network responses when users change it quickly.
- On small screens collapse inspector under map and retain an equivalent keyboard-friendly sortable text table. Controls and values selectable; keyboard, touch, reduced-motion and WebGL-disabled fallback tested. Use native HTML for labels/tooltips/table fallback. Show no-data and zero accurately, not just color.
- Optional selected-zone Sankey: generation + imports → zone → consumption + exports; residual and overlapping intervals visible. Do not apply a standard DAG Sankey to the whole cyclic grid or imply source-specific electricity reaches a chosen destination.

## Map geometry and basemaps

Start with lightweight public-domain [Natural Earth](https://www.naturalearthdata.com/about/terms-of-use/) coastlines and country background plus pinned, approximate [Electricity Spot bidding-zone shapes](https://electricity-spot.com/data#the-boundaries-and-why-they-exist), attributed CC BY 4.0 with Natural Earth credit. Use handles for selected zone and exact canonical border indicators independent of geometry versions. Load geometry once; update feature state and source data rather than recreating the map every refresh.

For a richer OpenStreetMap basemap, use a legally obtained regional [Protomaps PMTiles archive](https://docs.protomaps.com/basemaps/downloads), with OSM credit and applicable ODbL/Produced Work notices. Extract Europe or Nordic region and bound maxzoom; do not hotlink or bulk-download from OSM's public tile server. Serve permitted archive via HTTP Range (206, correct 416 for invalid ranges) using the same Rust process. Bundle or author styles, glyphs/sprites with their own appropriate licences. Fallback to lightweight base if optional archive absent; no internet or account needed for synthetic demo. See [optional local-basemap setup and tests](local-basemap.md). Do not mix current boundaries into historical snapshots as exact historical geography.

References: [MapLibre style spec](https://maplibre.org/maplibre-style-spec/layers/), [ECharts canvas vs SVG](https://echarts.apache.org/handbook/en/best-practices/canvas-vs-svg/), [PMTiles in MapLibre](https://docs.protomaps.com/pmtiles/maplibre), [OSM tile usage policy](https://operations.osmfoundation.org/policies/tiles/), [OSM copyright](https://www.openstreetmap.org/copyright).

## Frontend acceptance

Verify 390px mobile and 1440px desktop, keyboard navigation, selection/copy, reduced motion, disabled WebGL table fallback. Test synthetic SE3↔SE4 and SE4↔DK2 signed flow reversal, zero vs missing, old data, negative day-ahead price, unpublished tomorrow, 23/25-hour local days, historical replay URL roundtrip, stale response not overwriting selection, PMTiles 206/416 and fallback/attribution. Compare actual provider data only after permissions and semantics have been verified.

### Physical-flow selection and acceptance checks

Select an unambiguous schematic path or a visible flow-label button, or use the
keyboard-accessible pair/readings table if paths cross, labels are crowded,
or WebGL is unavailable. The synthetic flow inspector shows one signed physical
pair in MW, its step chart and selectable readings. Zone-price selection returns
to the EUR/MWh chart; changing the metric never reuses a chart of the other
unit. Copy view link preserves the exact selected synthetic pair and UTC
interval. In separate persisted views, selecting a map path or table row uses
the exact authorized physical series in the current provider/product group;
parallel individually measured links retain their identities. No scheduled
exchanges or aggregate named-link totals are synthesized.

The local browser acceptance script `frontend/tests/dashboard-acceptance.browser.mjs`
checks 1440/390 layouts, reduced motion, actual keyboard and clipboard selection,
flow marker and line clicks, signed-MW chart/replay, and a delayed older snapshot
that resolves after the newer selection. Run against an isolated loopback demo
and a fresh Chromium debug profile; repeat with `--no-webgl` to deterministically
deny the WebGL contexts before application initialization and verify the full
text table and keyboard flow inspector still work. The native invented history
browser fixture separately checks named products and parallel-link identities.
