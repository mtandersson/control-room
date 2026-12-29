# ADR 0002 – Geographic web rendering and accessible HTML

Status: proposed.

## Decision

Use Svelte/TypeScript/Vite to generate browser assets, MapLibre GL JS for geographic presentation, Apache ECharts SVG for stepped time-series graphics, and accessible native HTML alongside. Embed the production bundle in the Rust binary. No runtime Node service. Keep the data representation independent from any frontend renderer.

## Alternatives

A Rust/WASM frontend is viable, but MapLibre's native JS integration and browser-native accessible controls offer a simpler initial path. WASM does not imply nonselectable text; a canvas-only UI often does. Add Rust/WASM computation if evidence of a bottleneck warrants it. A plain country-outline SVG is useful fallback but insufficient as the rich interactive map. A paid hosted basemap is not necessary for the initial project.

## Consequences

The map uses GPU-accelerated browser rendering; numbers and controls are selectable and accessible. The build needs Node tooling, not a second production runtime. Use optional OSM-based packaged tiles with legitimate source/licence and plain base fallback. Keep API keys server-side, data permissions independent and existing attribution visible.

References: [MapLibre](https://maplibre.org/), [ECharts SVG](https://echarts.apache.org/handbook/en/best-practices/canvas-vs-svg/), [Protomaps](https://docs.protomaps.com/basemaps/downloads).
