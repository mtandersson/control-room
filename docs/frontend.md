# Frontend and visual direction

The visual goal: an original, polished European control-room dashboard inspired by the information hierarchy of [Svenska kraftnät's Kontrollrummet](https://www.svk.se/om-kraftsystemet/kontrollrummet/), not a copy of its assets, layout or private endpoints.

## Stack

Svelte + TypeScript + Vite, MapLibre GL JS for a real geographic map, modular Apache ECharts with SVG rendering for price charts. Build static assets once and serve them from the single Rust binary. Use ordinary HTML text, controls and tables so users can copy numbers and select text. WebAssembly itself does not prevent selection, but an all-canvas UI does; a heavy Rust/WASM renderer adds little here. Add WASM selectively later if measured bottlenecks justify it.

### Formatting UI changes

Run `npm ci --prefix frontend` and then `npm run format --prefix frontend` from the repository root.
This formats staged, unstaged and untracked Svelte and TypeScript files in `frontend/src` and
`frontend/arrow-editor`. Review the diff before staging. Generated clients, vendor trees, datasets
and build output stay outside the check.

To check a whole branch without writing files, run
`npm run format:check --prefix frontend -- "$(git merge-base origin/main HEAD)"` after fetching main.
To apply the same check to the working tree including committed changes, pass the merge base
with `npm run format --prefix frontend -- "$(git merge-base origin/main HEAD)"`.
Pull requests compare the tested merge commit to its first parent. Keep mechanical formatting
and behavior changes in separate commits when touching an older component.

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
- Each canonical observed border gets a compact schematic arrow exporter→importer, width proportional to absolute MW on a fixed scale across replay, label/value at readable zoom or on hover/focus. A cached geometric anchor uses the pinned polygon outline: a shared seam with opposite interior-side probes; simplified intersecting outlines with the same probes; or the midpoint of the closest edge pair for separated polygons. It is not a cable route, infrastructure point or inferred topology. Reproject a constant-size screen glyph after each settled camera/layout change; zero is a dot, unavailable a dashed glyph without arrowhead. If approximate geometry is ambiguous, keep the exact row/table available rather than inventing an anchor. Physical and scheduled overlays independent, not combined.
- Click zone/border to show selected delivery period, current auction price, current/historical flow, import/export breakdown, stepped price curve; include source, publication/measurement time, freshness, native resolution, currency and units. Use time-aware chart axes with native intervals and gaps. Future published auction points and unpublished values distinct; no linear interpolation through missing prices. Show Now indicator, local CET/CEST or zone time, UTC share links, offsets on repeated DST hours.
- Timeline moving away from live pauses live state. Offer Back to latest and a dated historical selection. Historical readings use the latest retained revisions, not a reconstruction of what was known at that moment. Source-specific timestamps remain visible, not fictitious synchronized values. Preserve selection and reject stale network responses when users change it quickly.
- On small screens collapse inspector under map and retain an equivalent keyboard-friendly sortable text table. Controls and values selectable; keyboard, touch, reduced-motion and WebGL-disabled fallback tested. Use native HTML for labels/tooltips/table fallback. Show no-data and zero accurately, not just color.
- Optional selected-zone Sankey: generation + imports → zone → consumption + exports; residual and overlapping intervals visible. Do not apply a standard DAG Sankey to the whole cyclic grid or imply source-specific electricity reaches a chosen destination.

### Synchronous-grid frequency

Frequency is a point measurement of a synchronous grid, not a bidding-zone or pan-European value. The Europe overview offers a choice of Nordic, Continental, British and Irish grids using the existing four-area answer; Area, selected map drawer and History follow the selected bidding zone. The Sweden-oriented wall screen explicitly shows the Nordic grid. Unsupported or unknown zones show no frequency. Frequency labels remain visible on narrow phones; measurement time, age, status and exact returned source credit are available by opening the label. Values more than two minutes old are marked, and a failed refresh retains its previous measurement with an explicit warning. Sparklines position actual timestamps and break between missing ten-second sample buckets rather than interpolating across gaps. Historical frequency is a stored point within the preceding minute of the requested instant, never a later sample or hourly average. Future delivery times have no frequency.

### Time navigation links

Map and Areas can be bookmarked within a private installation using `at`, an exact UTC delivery/selection instant (`YYYY-MM-DDTHH:mm:ss.000Z`). Map slider steps are whole UTC hours, and an Areas price-chart sample may be a quarter-hour or another recorded boundary. Display timestamps use Swedish time with the UTC offset, so repeated autumn hours remain distinct. The map supports earlier selections up to 90 days; Areas additionally supports published price-only selections through tomorrow. Invalid, expired and unsupported future-map links explicitly say that live readings are shown instead. Choose Now to clear the time. A map range cannot be narrowed past the selected instant.

`mapDays` preserves a widened map slider. In Areas, `range`, `chartDay`, `chartFrom` and `chartTo` preserve the calendar range, anchor day and a zoomed window independently of the selected instant. The UTC chart bounds are not aggregate values. A drag of the map slider changes the displayed time while dragging and commits one navigation entry on release. The other views remain live or have their own date controls; they do not consume the shared historical URL state.

## Map geometry and basemaps

Start with lightweight public-domain [Natural Earth](https://www.naturalearthdata.com/about/terms-of-use/) coastlines and country background plus pinned, approximate [Electricity Spot bidding-zone shapes](https://electricity-spot.com/data#the-boundaries-and-why-they-exist), attributed CC BY 4.0 with Natural Earth credit. Use handles for selected zone and exact canonical border indicators independent of geometry versions. Load geometry once; update feature state and source data rather than recreating the map every refresh. The map’s **Find zone** control filters the same bidding-zone anchors by display name or code (including legacy aliases), even when a price is missing or a marker is hidden by label packing. Use the search field and arrow keys/Enter or touch a result; Escape or closing the opened detail returns focus to the picker. Selection goes through the normal zone route at the currently selected instant and preserves flow settings. The map pans to reveal the marker clear of the actual drawer and controls, moving closer only when the camera’s geographic bounds prevent a safe reveal at the current zoom.

For a richer OpenStreetMap basemap, use a legally obtained regional [Protomaps PMTiles archive](https://docs.protomaps.com/basemaps/downloads), with OSM credit and applicable ODbL/Produced Work notices. Extract Europe or Nordic region and bound maxzoom; do not hotlink or bulk-download from OSM's public tile server. Serve permitted archive via HTTP Range (206, correct 416 for invalid ranges) using the same Rust process. Bundle or author styles, glyphs/sprites with their own appropriate licences. Fallback to lightweight base if optional archive absent; no account needed. See [optional local-basemap setup and tests](local-basemap.md). Do not mix current boundaries into historical snapshots as exact historical geography.

References: [MapLibre style spec](https://maplibre.org/maplibre-style-spec/layers/), [ECharts canvas vs SVG](https://echarts.apache.org/handbook/en/best-practices/canvas-vs-svg/), [PMTiles in MapLibre](https://docs.protomaps.com/pmtiles/maplibre), [OSM tile usage policy](https://operations.osmfoundation.org/policies/tiles/), [OSM copyright](https://www.openstreetmap.org/copyright).

## Frontend acceptance

Verify 390px mobile and 1440px desktop, keyboard navigation, selection/copy, reduced motion, disabled WebGL table fallback. Test invented SE3↔SE4 and SE4↔DK2 signed flow reversal, zero vs missing, old data, negative day-ahead price, unpublished tomorrow, 23/25-hour local days, historical replay URL roundtrip, stale response not overwriting selection, PMTiles 206/416 and fallback/attribution. Compare actual provider data only after permissions and semantics have been verified.

### Browser tests

`node frontend/tests/run-browser.mjs` starts its own servers and a disposable
Chromium. `live` covers the views, partial and failed answers, both themes, phone
widths, keyboard and mouse on the map, and the tables without WebGL; `basemap` and
`online-basemap` cover the optional background maps.

### Shared dashboard building blocks

Reuse the components in `frontend/src/dashboard` instead of copying their
markup or lifecycle. The view still owns the data, time range, formatting
rules, coverage/missing states, and source rights.

- `chart-lifecycle.ts`: `mountSvgChart` creates the SVG ECharts instance,
  observes its own container and disconnects/disposes on unmount. Register
  the chart-specific ECharts modules and options in the calling chart.
- `SeriesChart`: the existing single-series `PriceChart` + `PriceTable` pair,
  with an optional `between` snippet for the view's notice. `PriceTable` still
  inserts explicit gaps; charts don't fabricate zero measurements.
- `ValuesDisclosure` and `ScrollRegion`: common disclosure/scroll shells.
  Provide a region label where the scroller is keyboard-reachable; the view
  supplies table headings, body rows, sizing and any pagination handler.
  `SortHeader` renders the heading, direction indicator and button; callers
  retain their sorting state and chosen ordering.
- `ChoiceGroup`, `ZoneSelect`, `RetryNotice`, `SourceCredit`: shared controlled
  selection, retry and attribution markup. `ChoiceGroup` variants retain the
  joined buttons, map controls, day chooser, colour-scale and history styles.
  `SourceCredit` is the individual source/terms link, not a rights policy;
  keep the existing NED logo/other required credits wherever figures are used.
- `ColourLegend`: same swatch markup with map, wall, Area and mix display
  variants. `CapacityFillBar` is for the single utilization track; use the
  existing `CapacityShareBar` for signed, diverging connection bars instead.
