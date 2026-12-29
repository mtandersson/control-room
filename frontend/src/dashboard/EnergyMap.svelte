<script lang="ts">
  import { onMount } from 'svelte';
  import maplibregl from 'maplibre-gl';
  import type { GeoJSONSource, Map as GLMap, Marker, StyleSpecification } from 'maplibre-gl';
  import type { FeatureCollection, LineString } from 'geojson';
  import 'maplibre-gl/dist/maplibre-gl.css';
  import { zones, isGeometryZone } from './geometry';
  import { direction, flowWidth, formatValue, priceColor, isZoneId } from './model';
  import type { Snapshot } from './model';
  import { attachBasemap, removeBasemap } from './basemap';
  import type { ContextStatus } from './basemap';

  let { snapshot, selected, onSelect, showPrice, showFlow }: { snapshot: Snapshot | null; selected: string; onSelect: (id: string) => void; showPrice: boolean; showFlow: boolean } = $props();
  let container: HTMLDivElement;
  let map: GLMap | undefined;
  let loaded = $state(false);
  let unavailable = $state(false);
  let contextStatus = $state<ContextStatus>('zones');
  let markers: Marker[] = [];
  const empty: FeatureCollection<LineString> = { type: 'FeatureCollection', features: [] };
  const style: StyleSpecification = {
    version: 8,
    sources: {
      zones: { type: 'geojson', data: zones, promoteId: 'zone', attribution: '<a href="https://electricity-spot.com/data#the-boundaries-and-why-they-exist">Electricity Spot</a> · <a href="https://www.naturalearthdata.com/">Natural Earth</a> · <a href="https://creativecommons.org/licenses/by/4.0/">CC BY 4.0</a>' },
      flows: { type: 'geojson', data: empty },
    },
    layers: [
      { id: 'sea', type: 'background', paint: { 'background-color': '#0a1a29' } },
      { id: 'zones-fill', type: 'fill', source: 'zones', paint: { 'fill-color': ['coalesce', ['feature-state', 'color'], '#233240'], 'fill-opacity': 0.94 } },
      { id: 'zones-outline', type: 'line', source: 'zones', paint: { 'line-color': ['case', ['boolean', ['feature-state', 'selected'], false], '#f3e1a3', '#49606d'], 'line-width': ['case', ['boolean', ['feature-state', 'selected'], false], 2.8, 0.8] } },
      { id: 'flows-outline', type: 'line', source: 'flows', paint: { 'line-color': '#061421', 'line-width': ['+', ['get', 'width'], 3] }, layout: { 'line-cap': 'round', 'line-join': 'round' } },
      { id: 'flows-line', type: 'line', source: 'flows', paint: { 'line-color': ['get', 'color'], 'line-width': ['get', 'width'] }, filter: ['!=', ['get', 'missing'], true], layout: { 'line-cap': 'round', 'line-join': 'round' } },
      { id: 'flows-missing', type: 'line', source: 'flows', paint: { 'line-color': '#91a5b7', 'line-width': 1.8, 'line-dasharray': [2, 4] }, filter: ['==', ['get', 'missing'], true] },
    ],
  };
  function zoom(region: 'nordic' | 'europe') {
    if (!map) return;
    map.fitBounds(region === 'nordic' ? [[5, 53], [22.8, 63.5]] : [[-15, 32], [34, 69]], { padding: 38, duration: 0 });
  }
  function discardMarkers() { markers.forEach(marker => marker.remove()); markers = []; }
  function updateMap(data: Snapshot | null, active: string, withPrice: boolean, withFlow: boolean) {
    const currentMap = map;
    if (!currentMap) return;
    const focused = document.activeElement?.getAttribute("data-zone");
    discardMarkers();
    for (const feature of zones.features) {
      const zone = data?.zones.find(z => z.id === feature.properties.internalId);
      currentMap.setFeatureState({ source: 'zones', id: feature.id! }, {
        color: withPrice ? priceColor(zone?.price.value) : '#233240', selected: feature.properties.internalId === active,
      });
    }
    const byId = new Map(data?.zones.map(z => [z.id, z]));
    const links: FeatureCollection<LineString> = { type: 'FeatureCollection', features: [] };
    for (const border of data?.borders ?? []) {
      if (!withFlow) continue;
      const a = byId.get(border.a), b = byId.get(border.b);
      if (!a || !b) continue;
      const reading = border.flow.value;
      const start = reading != null && reading < 0 ? b : a;
      const end = reading != null && reading < 0 ? a : b;
      const color = reading === null ? '#91a5b7' : reading === 0 ? '#a7b6c4' : '#6ff0dc';
      links.features.push({ type: 'Feature', properties: { width: flowWidth(reading), color, missing: reading === null }, geometry: { type: 'LineString', coordinates: [[start.longitude, start.latitude], [end.longitude, end.latitude]] } });
      const midpoint = new maplibregl.LngLat((start.longitude + end.longitude) / 2, (start.latitude + end.latitude) / 2);
      // Fixed north-up projection: calculate direction using projected endpoints rather than raw longitudes.
      const p1 = currentMap.project([start.longitude, start.latitude]); const p2 = currentMap.project([end.longitude, end.latitude]);
      const bearing = Math.atan2(p2.y - p1.y, p2.x - p1.x) * 180 / Math.PI;
      const wrapper = document.createElement('div'); wrapper.className = 'flow-marker'; wrapper.setAttribute('aria-hidden', 'true');
      const arrow = document.createElement('span'); arrow.className = 'flow-arrow'; arrow.textContent = reading == null ? '?' : reading === 0 ? '●' : '➤';
      if (reading !== null && reading !== 0) arrow.style.transform = `rotate(${bearing}deg)`;
      const label = document.createElement('span'); label.className = 'flow-label'; label.textContent = reading == null ? 'No data' : `${formatValue(Math.abs(reading))} MW`;
      wrapper.title = direction(border); wrapper.append(arrow, label);
      markers.push(new maplibregl.Marker({ element: wrapper, anchor: 'center' }).setLngLat(midpoint).addTo(currentMap));
    }
    (currentMap.getSource('flows') as GeoJSONSource).setData(links);
    for (const zone of data?.zones ?? []) {
      const id = zone.id;
      if (!isZoneId(id)) continue;
      const element = document.createElement('button'); element.type = 'button'; element.className = `zone-marker${id === active ? ' active' : ''}`;
      element.setAttribute('aria-label', `Select ${zone.label}`);
      element.setAttribute('aria-pressed', String(id === active));
      element.dataset.zone = id;
      const tag = document.createElement('strong'); tag.textContent = id;
      const price = document.createElement('span'); price.textContent = withPrice ? zone.price.value == null ? 'No data' : `${formatValue(zone.price.value)} €/MWh` : zone.label;
      element.append(tag, price);
      element.addEventListener('click', event => { event.stopPropagation(); onSelect(id); });
      markers.push(new maplibregl.Marker({ element, anchor: 'bottom', offset: [id === 'DK2' ? -17 : id === 'SE4' ? 17 : 0, 0] }).setLngLat([zone.longitude, zone.latitude]).addTo(currentMap));
      if (focused === id) element.focus({ preventScroll: true });
    }
  }
  $effect(() => { if (loaded) updateMap(snapshot, selected, showPrice, showFlow); });
  onMount(() => {
    const controller = new AbortController();
    try {
      map = new maplibregl.Map({ container, style, center: [15, 58.2], zoom: 4, minZoom: 2, maxZoom: 8, maxBounds: [[-37, 26], [57, 78]], dragRotate: false, pitchWithRotate: false, touchPitch: false, maxPitch: 0, attributionControl: { compact: true } });
      map.touchZoomRotate.disableRotation();
      // Keep keyboard pan/zoom accessible, but lock orientation so physical arrow bearings remain valid.
      map.keyboard.disableRotation();
      map.addControl(new maplibregl.NavigationControl({ showCompass: false }), 'top-right');
      map.on('load', () => {
        loaded = true; zoom('nordic');
        if (map && !controller.signal.aborted) void attachBasemap(map, controller.signal).then(status => {
          if (!controller.signal.aborted) contextStatus = status === 'context' && !map?.getSource('osm-context') ? 'unavailable' : status;
        });
      });
      map.on('click', 'zones-fill', event => {
        const zoneId = event.features?.[0]?.properties?.internalId;
        if (typeof zoneId === 'string' && isGeometryZone(zoneId)) onSelect(zoneId);
      });
      map.on('mouseenter', 'zones-fill', event => {
        const zoneId = event.features?.[0]?.properties?.internalId;
        if (typeof zoneId === 'string' && isGeometryZone(zoneId) && map) map.getCanvas().style.cursor = 'pointer';
      });
      map.on('mouseleave', 'zones-fill', () => { if (map) map.getCanvas().style.cursor = ''; });
      map.on('error', event => {
        if (!loaded) { console.warn('Map unavailable', event.error); unavailable = true; }
        else if (map?.getSource('osm-context')) {
          const currentMap = map;
          contextStatus = 'unavailable';
          queueMicrotask(() => { if (!controller.signal.aborted) removeBasemap(currentMap); });
        }
      });
      map.getCanvas().addEventListener('webglcontextlost', () => { unavailable = true; });
    } catch { unavailable = true; }
    const observer = new ResizeObserver(() => map?.resize()); observer.observe(container);
    return () => { controller.abort(); observer.disconnect(); discardMarkers(); map?.remove(); };
  });
</script>

<div class="map-wrap">
  <div class={ ["map", unavailable && "unavailable"] } bind:this={container} aria-label="Approximate European electricity bidding zones" role="region"></div>
  {#if unavailable}
    <div class="map-fallback" role="status"><strong>Map unavailable</strong><p>WebGL could not be opened. Every demo reading remains available in the zone and border tables.</p></div>
  {:else}
    <div class="map-buttons"><button type="button" onclick={() => zoom('nordic')}>Nordics</button><button type="button" onclick={() => zoom('europe')}>Europe</button></div>
    <span class="map-reference">SCHEMATIC FLOW · NOT CABLE ROUTES</span>
    <span class="context-label" role="status">{contextStatus === 'context' ? 'LOCAL OSM CONTEXT' : contextStatus === 'unavailable' ? 'CONTEXT UNAVAILABLE · ZONES ONLY' : 'APPROXIMATE ZONES'}</span>
  {/if}
</div>
{#if contextStatus === 'context' && !unavailable}
  <div class="context-credit">Map context: © <a href="https://www.openstreetmap.org/copyright">OpenStreetMap contributors</a> · <a href="https://docs.protomaps.com/basemaps/downloads">Protomaps</a> · <a href="https://opendatacommons.org/licenses/odbl/">ODbL</a> · Natural Earth. Coverage depends on the archive.</div>
{/if}
<style>
  .context-credit { font-size:11px; color:#bcd3de; padding:6px 0 0; }
  .map-wrap { position:relative; min-height: 430px; height: clamp(430px, 60vh, 690px); overflow: hidden; background:#0a1a29; border-radius: 12px; }
  .map { width:100%; height:100%; }
  .map.unavailable { visibility:hidden; }
  .map-fallback { position:absolute; inset:0; display:grid; place-content:center; text-align:center; padding:24px; color:#d5e0ea; }
  .map-buttons { position:absolute; left:12px; top:12px; display:flex; gap:5px; }
  .map-buttons button { padding: 7px 10px; }
  .context-label { position:absolute; top:51px; left:12px; font-size:10px; font-weight:700; letter-spacing:.08em; color:#d5e5e9; background:#071624e8; padding:5px 7px; border-radius:4px; pointer-events:none; }
  .map-reference { position:absolute; bottom:34px; left:12px; font-size:10px; font-weight:700; letter-spacing:.1em; background:#071624e8; padding:6px; border-radius:4px; color:#bcd3de; pointer-events:none; }
  :global(.zone-marker) { padding: 6px 9px; display:grid; text-align:center; min-width:64px; background:#102333e8; border:1px solid #698394; color:#f0f8ff; box-shadow:0 3px 8px #0006; border-radius:8px; cursor:pointer; }
  :global(.zone-marker.active) { outline:2px solid #f3e1a3; }
  :global(.zone-marker strong) { font-size:12px; letter-spacing:.1em; }
  :global(.zone-marker span) { font-size:10px; color:#e4edf0; white-space:nowrap; }
  :global(.flow-marker) { pointer-events:none; display:grid; justify-items:center; gap:0; color:#b3fff2; }
  :global(.flow-arrow) { display:inline-block; font-size:23px; line-height:22px; text-shadow:0 0 3px #001c24, 0 0 6px #001c24; }
  :global(.flow-label) { font:bold 10px system-ui; padding:3px 5px; border-radius:4px; background:#061421e8; white-space:nowrap; }
  :global(.maplibregl-ctrl-attrib) { background:#0e2230e8!important; color:#e2edf2!important; }
  :global(.maplibregl-ctrl-attrib a) { color:#e2edf2!important; }
  @media(max-width:600px) {.map-wrap { min-height: 360px; height: 52vh; }}
</style>
