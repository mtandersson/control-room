import maplibregl from 'maplibre-gl';
import type { LayerSpecification, Map } from 'maplibre-gl';

// Protomaps v4 vector-layer names. No glyphs, sprites, hosted tiles or CSS
// packages are needed for this context map; the existing HTML labels remain.
const source = 'osm-context';
const layerIds = ['osm-earth', 'osm-landcover', 'osm-water', 'osm-boundaries', 'osm-roads'];
const attribution = '© <a href="https://www.openstreetmap.org/copyright">OpenStreetMap contributors</a> · <a href="https://docs.protomaps.com/basemaps/downloads">Protomaps</a> · <a href="https://opendatacommons.org/licenses/odbl/">ODbL</a> · Natural Earth';
// Geographic context is neutral slate, not the blue/teal/ochre price
// palette: land outside a bidding zone must not look price-coloured.
const layers: LayerSpecification[] = [
  { id: layerIds[0], type: 'fill', source, 'source-layer': 'earth', paint: { 'fill-color': '#293541' } },
  { id: layerIds[1], type: 'fill', source, 'source-layer': 'landcover', paint: { 'fill-color': ['match', ['get', 'kind'], 'forest', '#2c3944', 'farmland', '#374149', 'urban_area', '#414952', 'glacier', '#68737d', '#303c46'], 'fill-opacity': 0.6 } },
  { id: layerIds[2], type: 'fill', source, 'source-layer': 'water', paint: { 'fill-color': '#0a1a29' } },
  { id: layerIds[3], type: 'line', source, 'source-layer': 'boundaries', filter: ['match', ['get', 'kind'], ['country', 'region'], true, false], paint: { 'line-color': '#607982', 'line-opacity': 0.7, 'line-width': 1 } },
  { id: layerIds[4], type: 'line', source, 'source-layer': 'roads', minzoom: 5, filter: ['match', ['get', 'kind'], ['highway', 'major_road'], true, false], paint: { 'line-color': '#a0a9a2', 'line-opacity': 0.4, 'line-width': ['interpolate', ['linear'], ['zoom'], 5, 0.6, 8, 1.1] } },
];
export type ContextStatus = 'zones' | 'context' | 'unavailable';

export function removeBasemap(map: Map) {
  for (const id of layerIds) if (map.getLayer(id)) map.removeLayer(id);
  if (map.getSource(source)) map.removeSource(source);
  if (map.getLayer('zones-fill')) map.setPaintProperty('zones-fill', 'fill-opacity', 0.94);
}

let protocol: import('pmtiles').Protocol | undefined;
export async function attachBasemap(map: Map, signal: AbortSignal): Promise<ContextStatus> {
  try {
    const response = await fetch('/api/v1/basemap', { signal, cache: 'no-store' });
    if (!response.ok) return 'unavailable';
    const capability: unknown = await response.json();
    if (!isAvailable(capability)) return 'zones';
    // Never use arbitrary server-provided URLs. The archived tiles must be same-origin.
    const url = new URL('/assets/basemap.pmtiles', window.location.origin).href;
    const { Protocol, PMTiles } = await import('pmtiles');
    const archive = new PMTiles(url);
    const header = await archive.getHeader();
    const metadata = await archive.getMetadata();
    if (header.tileType !== 1 || header.minLon >= header.maxLon || header.minLat >= header.maxLat || !isProtomaps(metadata)) {
      return 'unavailable';
    }
    if (signal.aborted) return 'zones';
    if (!protocol) {
      protocol = new Protocol({ metadata: false }); // ignore archive-supplied HTML attribution
      maplibregl.addProtocol('pmtiles', protocol.tile);
    }
    protocol.add(archive);
    map.addSource(source, { type: 'vector', url: `pmtiles://${url}`, attribution });
    for (const layer of layers) map.addLayer(layer, 'zones-fill');
    // Preserve a clear thematic zone colour while letting underlying coasts
    // and major water features show through.
    map.setPaintProperty('zones-fill', 'fill-opacity', 0.68);
    return 'context';
  } catch {
    if (!signal.aborted) removeBasemap(map);
    return 'unavailable';
  }
}

function isAvailable(value: unknown): boolean {
  return value !== null && typeof value === 'object' && 'available' in value && value.available === true;
}
function isProtomaps(value: unknown): boolean {
  if (value === null || typeof value !== 'object' || !('vector_layers' in value) || !Array.isArray(value.vector_layers)) return false;
  const ids = new Set(value.vector_layers.map(layer => layer !== null && typeof layer === 'object' && 'id' in layer ? layer.id : undefined));
  return ids.has('earth') && ids.has('water');
}
