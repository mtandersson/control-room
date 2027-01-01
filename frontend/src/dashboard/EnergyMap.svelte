<script lang="ts">
  import { dashboardData } from '../api/client';
  import { getProduction } from '../api/generated/sdk.gen';
  import type { Production } from '../api/generated/types.gen';
  import type { Snippet } from 'svelte';
  import { onMount, tick, untrack } from 'svelte';
  import * as maplibregl from 'maplibre-gl';
  import type { GeoJSONSource, Map as GLMap, Marker, StyleSpecification } from 'maplibre-gl';
  import type { FeatureCollection, LineString, Point as GeoPoint } from 'geojson';
  import 'maplibre-gl/dist/maplibre-gl.css';
  import { zones, isGeometryZone, zoneById } from './geometry';
  import { after, FALLBACK_MS, waitOf } from './repeat';
  import { localNet, localNetSeries } from './balance';
  import { direction, formatInstant, formatTime, formatValue } from './model';
  import { isMinorFlow, loadLevel, shortZone, ALL_FLOWS_ZOOM } from './price-scale';
  import { DARK } from './theme';
  import type { Theme } from './theme';
  import { arrowLayout, atLeast, halfway, placeZones } from './flow-layout';
  import type { MapLayout } from './flow-layout';
  import layoutFile from './assets/flow-arrows.json';
  import { observedFor, observedShare, connectionMagnitude } from './connection-capacity';
  const flowShare = (border: Border) => (observed ? observedShare(border) : border.capacity?.share);
  import { capacityName } from './europe-model';
  import { pairAnchors, screenGlyph } from './flow-anchors';
  import type { Coordinate } from './flow-anchors';
  import type { MapSnapshot, Border } from './model';
  import { selectLabels } from './marker-layout';
  import type { LabelCandidate } from './marker-layout';
  import {
    labelCrossesFlow,
    majorPlaces,
    roadLabels,
    MIN_PLACE_ZOOM,
    DETAIL_ZOOM,
    townLabels,
  } from './place-labels';
  import type { ScreenSegment, PlaceLabel } from './place-labels';
  import { loadDetail } from './map-detail';
  import type { MapDetail } from './map-detail';
  import {
    attachLocalBasemap,
    attachOnlineBasemap,
    colourBasemap,
    contextCapability,
    removeBasemap,
    CONTEXT_SOURCE,
  } from './basemap';
  import { ONLINE_PREFERENCE, rememberedOnline, rememberOnline } from './online-map';
  import type { ContextStatus } from './basemap';

  let {
    observed = false,
    netHour = null,
    fetchNet = false,
    production = null,
    snapshot: given,
    selected,
    onSelect,
    selectedSeries,
    onSelectBorder,
    colorFor,
    theme = DARK,
    allFlows = false,
    covered = { right: 0, bottom: 0 },
    panelOpen = false,
    display = 1,
    bare = false,
    overlay,
    controls,
    reveal,
    layout = layoutFile,
    onMap,
  }: {
    observed?: boolean;
    netHour?: number | null;
    fetchNet?: boolean;
    production?: Production | null;
    snapshot: MapSnapshot | null;
    selected: string;
    onSelect: (id: string) => void;
    selectedSeries?: string;
    onSelectBorder?: (id: string) => void;
    colorFor: (value: number | null | undefined) => string;
    theme?: Theme;
    allFlows?: boolean;
    covered?: { right: number; bottom: number };
    panelOpen?: boolean;
    display?: number;
    bare?: boolean;
    overlay?: Snippet;
    controls?: Snippet;
    reveal?: { zone: string; sequence: number } | null;
    layout?: MapLayout;
    onMap?: (map: GLMap) => void;
  } = $props();
  let snapshot = $derived(given ? { ...given, zones: placeZones(given.zones, layout.zones) } : given);
  let container: HTMLDivElement;
  let map: GLMap | undefined;
  let loaded = $state(false);
  let zoomedOut = $state(true);
  let unavailable = $state(false);
  let contextStatus = $state<ContextStatus>('zones');
  let onlineOffered = $state(false),
    onlineChosen = $state(false),
    onlineFailed = $state(false);
  let localAvailable = false,
    contextController: AbortController | undefined;
  function localPreference(): Storage | null {
    try {
      return window.localStorage;
    } catch {
      return null;
    }
  }
  async function selectContext(wantOnline: boolean, failed = false) {
    const currentMap = map;
    if (!currentMap || unavailable) return;
    contextController?.abort();
    const active = new AbortController();
    contextController = active;
    removeBasemap(currentMap);
    discardContextMarkers();
    onlineChosen = wantOnline && onlineOffered;
    onlineFailed = failed;
    contextStatus = onlineChosen || localAvailable ? 'loading' : failed ? 'unavailable' : 'zones';
    const result = onlineChosen
      ? await attachOnlineBasemap(currentMap, active.signal)
      : localAvailable
        ? await attachLocalBasemap(currentMap, active.signal)
        : contextStatus;
    if (active.signal.aborted) return;
    if (onlineChosen && result !== 'online') {
      rememberOnline(localPreference(), false);
      void selectContext(false, true);
      return;
    }
    colourBasemap(currentMap, theme.dark);
    contextStatus = result;
    renderContextLabels(currentMap);
  }
  function toggleOnline() {
    const next = !onlineChosen;
    rememberOnline(localPreference(), next);
    void selectContext(next);
  }
  let markers: Marker[] = [];
  let detail = $state.raw<MapDetail | null>(null);
  // A basemap has water and places of its own.
  const hasContext = () => contextStatus === 'context' || contextStatus === 'online';
  function lookCloser(currentMap: GLMap) {
    if (detail || currentMap.getZoom() < DETAIL_ZOOM + Math.log2(display)) return;
    loadDetail()
      .then((found) => {
        if (map !== currentMap || detail || unavailable) return;
        detail = found;
        (currentMap.getSource('zones') as GeoJSONSource).setData(found.zones);
        currentMap.addSource('lakes', { type: 'geojson', data: found.lakes });
        currentMap.addLayer(
          {
            id: 'lakes',
            type: 'fill',
            source: 'lakes',
            minzoom: DETAIL_ZOOM,
            paint: { 'fill-color': theme.sea },
          },
          'zones-outline',
        );
      })
      .catch((error) => console.warn('Map detail unavailable', error));
  }
  $effect(() => {
    const hidden = hasContext();
    if (detail && map?.getLayer('lakes'))
      map.setLayoutProperty('lakes', 'visibility', hidden ? 'none' : 'visible');
  });
  let contextMarkers: Marker[] = [];
  let contextKey = '';
  let contextMeasure: CanvasRenderingContext2D | null | undefined;
  type View = { data: MapSnapshot | null; active: string; activeSeries?: string };
  let lastView: View | undefined;
  let previousActive: string | undefined;
  let lastPickerReveal = 0;
  let lastPickerLayout = '';
  const getPairAnchor = pairAnchors(
    new Map(zones.features.map((f) => [f.properties.internalId!, f.geometry])),
  );
  const emptyArrows: FeatureCollection<GeoPoint> = { type: 'FeatureCollection', features: [] };
  const empty: FeatureCollection<LineString> = { type: 'FeatureCollection', features: [] };
  const style: StyleSpecification = {
    version: 8,
    sources: {
      zones: {
        type: 'geojson',
        data: zones,
        promoteId: 'zone',
        attribution:
          '<a href="https://electricity-spot.com/data#the-boundaries-and-why-they-exist">Electricity Spot</a> · <a href="https://www.naturalearthdata.com/">Natural Earth</a> · <a href="https://creativecommons.org/licenses/by/4.0/">CC BY 4.0</a>',
      },
      flows: { type: 'geojson', data: empty },
      'flow-arrows': { type: 'geojson', data: emptyArrows },
    },
    layers: [
      { id: 'sea', type: 'background', paint: { 'background-color': '#0a1a29' } },
      {
        id: 'zones-fill',
        type: 'fill',
        source: 'zones',
        paint: { 'fill-color': ['coalesce', ['feature-state', 'color'], '#233240'], 'fill-opacity': 0.94 },
      },
      {
        id: 'zones-outline',
        type: 'line',
        source: 'zones',
        paint: {
          'line-color': ['case', ['boolean', ['feature-state', 'selected'], false], '#f3e1a3', '#49606d'],
          'line-width': ['case', ['boolean', ['feature-state', 'selected'], false], 2.8, 0.8],
        },
      },
      {
        id: 'flows-outline',
        type: 'line',
        source: 'flows',
        paint: { 'line-color': '#061421', 'line-width': ['+', ['get', 'width'], 3] },
        layout: { 'line-cap': 'round', 'line-join': 'round' },
      },
      {
        id: 'flows-line',
        type: 'line',
        source: 'flows',
        paint: { 'line-color': ['get', 'color'], 'line-width': ['get', 'width'] },
        filter: ['!=', ['get', 'missing'], true],
        layout: { 'line-cap': 'round', 'line-join': 'round' },
      },
      {
        id: 'flows-missing',
        type: 'line',
        source: 'flows',
        paint: { 'line-color': '#91a5b7', 'line-width': 1.8, 'line-dasharray': [2, 4] },
        filter: ['==', ['get', 'missing'], true],
      },
      // A compact directional line must not silently become headless just
      // because a neighboring symbol collides. Exact overlapping hits stay
      // ambiguous; active/high-magnitude indicators paint on top.
      {
        id: 'flow-heads',
        type: 'symbol',
        source: 'flow-arrows',
        filter: ['==', ['get', 'kind'], 'arrow'],
        layout: {
          'icon-image': ['get', 'head'],
          'icon-rotate': ['get', 'rotation'],
          'icon-rotation-alignment': 'map',
          'icon-allow-overlap': true,
          'symbol-sort-key': ['get', 'priority'],
          'icon-size': ['interpolate', ['linear'], ['zoom'], 2, 0.75, 6, 1],
        },
      },
      {
        id: 'flow-zeroes',
        type: 'circle',
        source: 'flow-arrows',
        filter: ['==', ['get', 'kind'], 'zero'],
        paint: {
          'circle-color': '#a7b6c4',
          'circle-radius': 3,
          'circle-stroke-color': '#061421',
          'circle-stroke-width': 1,
        },
      },
    ],
  };
  function zoom(region: 'nordic' | 'europe') {
    if (!map) return;
    // Iceland stays outside the first view, to give the connected zones more
    // room. A phone's legend lies over the bottom of the map. The wall view has none.
    const narrow = container.clientWidth < 680;
    const north: [[number, number], [number, number]] = narrow
      ? [
          [5, 53.5],
          [25, 68.5],
        ]
      : [
          [4, 47],
          [24, 69.5],
        ];
    map.fitBounds(
      region === 'nordic'
        ? north
        : [
            [-10, 36],
            [30, 70],
          ],
      { padding: narrow && !bare ? { top: 12, right: 12, bottom: 136, left: 12 } : 12, duration: 0 },
    );
  }
  function discardMarkers() {
    markers.forEach((marker) => marker.remove());
    markers = [];
  }
  function discardContextMarkers() {
    contextMarkers.forEach((marker) => marker.remove());
    contextMarkers = [];
    contextKey = '';
  }
  // Text and arrows grow by `display` on a large screen, and so does the zoom
  // at which the smaller flows find room.
  const effectiveZoom = (currentMap: GLMap) => currentMap.getZoom() - Math.log2(display);
  const placedArrow = $derived(arrowLayout(layout.borders));
  // Zoomed out, only the large and the nearly full connections are drawn.
  const tooSmall = (currentMap: GLMap, border: Border) =>
    !allFlows &&
    border.id !== selectedSeries &&
    isMinorFlow(border.flow.value, flowShare(border), effectiveZoom(currentMap));
  function placedLink(currentMap: GLMap, a: string, b: string, value: number | null) {
    const placed = placedArrow(a, b, value);
    if (!placed) return null;
    const points = atLeast(
      placed.path.map((p) => {
        const q = currentMap.project(p);
        return [q.x, q.y] as Coordinate;
      }),
      34 * display,
    );
    const center = placed.label
      ? (() => {
          const q = currentMap.project(placed.label);
          return [q.x, q.y] as Coordinate;
        })()
      : halfway(points);
    const at = (p: Coordinate) => currentMap.unproject(p).toArray() as Coordinate;
    const [from, to] = points.slice(-2);
    const midpoint = currentMap.unproject(center);
    const kind: 'arrow' | 'zero' | 'missing' = value === null ? 'missing' : value === 0 ? 'zero' : 'arrow';
    const path = kind === 'zero' ? [at(center), at(center)] : points.map(at);
    return {
      midpoint,
      bearing: (Math.atan2(to[1] - from[1], to[0] - from[0]) * 180) / Math.PI,
      pixel: center,
      path,
      head: at(kind === 'zero' ? center : to),
      kind,
      placement: 'file' as 'file' | 'boundary' | 'gap',
    };
  }
  function projectedLink(
    currentMap: GLMap,
    a: MapSnapshot['zones'][number],
    b: MapSnapshot['zones'][number],
    value: number | null,
  ) {
    // The arrow file has each border's own path. A border it lacks gets an arrow
    // where the two zones meet.
    const placed = placedLink(currentMap, a.id, b.id, value);
    if (placed) return placed;
    const anchor = getPairAnchor(a.id, b.id);
    if (!anchor) return null;
    const glyph = screenGlyph(
      anchor,
      (p) => {
        const q = currentMap.project(p);
        return [q.x, q.y];
      },
      value,
    );
    if (!glyph) return null;
    const midpoint = currentMap.unproject(glyph.center);
    // Zero is a dot, not even a short line. A degenerate screen segment is
    // used only for label collision avoidance around the dot.
    const path: Coordinate[] =
      glyph.kind === 'zero'
        ? [midpoint.toArray() as Coordinate, midpoint.toArray() as Coordinate]
        : [glyph.start, glyph.end].map((p) => currentMap.unproject(p).toArray() as Coordinate);
    return {
      midpoint,
      bearing: glyph.bearing,
      pixel: glyph.center,
      path,
      head: currentMap.unproject(glyph.kind === 'zero' ? glyph.center : glyph.head).toArray() as Coordinate,
      kind: glyph.kind,
      placement: anchor.kind as 'file' | 'boundary' | 'gap',
    };
  }
  type ProjectedLink = NonNullable<ReturnType<typeof projectedLink>>;
  type Net = ReturnType<typeof localNet>;
  const netCache = new Map<string, { value: ReturnType<typeof localNetSeries> | null; expires: number }>();
  let visibleIds = $state('');
  const selectedNet = $derived(production ? localNetSeries(production) : null);

  // The production route can use several upstream requests per zone. Wait
  // for the camera to settle and read only visible tags, one at a time.
  $effect(() => {
    if (!fetchNet || !visibleIds) return;
    const ids = visibleIds.split(',').filter((id) => id !== production?.zone);
    const request = new AbortController();
    const refresh = async () => {
      for (const zone of ids) {
        if (request.signal.aborted) return;
        if ((netCache.get(zone)?.expires ?? 0) > Date.now()) continue;
        let value: ReturnType<typeof localNetSeries> | null = null;
        let wait = FALLBACK_MS;
        try {
          const result = await dashboardData(request.signal, (signal) =>
            getProduction({ query: { zone, timeline: true }, signal }),
          );
          if (result.zone === zone) {
            value = localNetSeries(result);
            wait = waitOf(result.next_change_ms);
          }
        } catch {
          /* Leave the compact price tag in place. */
        }
        if (request.signal.aborted) return;
        netCache.set(zone, { value, expires: Date.now() + wait });
        if (map && lastView && !map.isMoving()) {
          renderMarkers(map, lastView);
          renderContextLabels(map);
        }
      }
      const next = Math.min(...ids.map((id) => netCache.get(id)!.expires));
      if (ids.length) cancel = after(waitOf(next - Date.now()), refresh);
    };
    let cancel = after(450, refresh);
    return () => {
      cancel();
      request.abort();
    };
  });

  function createZoneMarker(
    currentMap: GLMap,
    zone: MapSnapshot['zones'][number],
    active: string,
    focused: string | null,
    net: Net,
  ) {
    const id = zone.id;
    const element = document.createElement(bare ? 'div' : 'button');
    element.className = `zone-marker${id === active ? ' active' : ''}`;
    element.dataset.zone = id;
    if (element instanceof HTMLButtonElement) {
      element.type = 'button';
      element.setAttribute('aria-pressed', String(id === active));
    }
    const tag = document.createElement('strong');
    tag.textContent = shortZone(id);
    const price = document.createElement('span');
    price.textContent = zone.price?.value == null ? 'No data' : String(Math.round(zone.price.value));
    element.title = `${zone.label} · ${zone.price?.value == null ? 'no price' : `${formatValue(zone.price.value)} €/MWh`}`;
    // Without a role MapLibre would announce the marker as a button.
    if (bare) element.setAttribute('role', 'img');
    element.append(tag, price);
    if (net) {
      const detail = document.createElement('small');
      const mw = (n: number) => formatValue(Math.round(n));
      const amount = Math.sign(net.net) * Math.round(Math.abs(net.net));
      // A source can be up to a day late. That is told, not passed off as now.
      const late = netHour === null && Date.now() - net.at > 6 * 3_600_000,
        hour = new Date(net.at).toISOString();
      detail.textContent = `${net.lacks ? '≥ ' : ''}${amount > 0 ? '+' : ''}${mw(amount)} ${late ? `at ${formatTime(hour).split(' ')[0]}` : 'MW'}`;
      if (amount > 0) detail.className = 'positive';
      // What is missing could turn a shortage into a surplus.
      if (amount < 0) detail.className = net.lacks ? '' : 'negative';
      element.append(detail);
      element.title += ` · Net ${detail.textContent}${late ? ` (${formatInstant(hour)})` : ''} · Production ${mw(net.generated)} MW · Consumption incl. storage ${mw(net.used)} MW${net.lacks ? ` · Incomplete: ${net.lacks}` : ''}`;
    }
    element.setAttribute('aria-label', bare ? element.title : `Open ${element.title}`);
    if (!bare)
      element.addEventListener('click', (event) => {
        event.stopPropagation();
        onSelect(id);
      });
    // Centred on its place without any offset in pixels, which would be another
    // distance on the map at every zoom. The net hangs below and is not counted.
    markers.push(
      new maplibregl.Marker({ element, anchor: 'center' })
        .setLngLat([zone.longitude, zone.latitude])
        .addTo(currentMap),
    );
    if (focused === id) element.focus({ preventScroll: true });
  }
  function capacityDescription({ capacity }: Border) {
    if (!capacity) return 'Reported capacity unavailable';
    const reference = capacity.share === undefined ? 'trading limit' : `${capacity.share}% of`;
    return `${reference} ${formatValue(Math.round(capacity.mw))} MW (${capacityName[capacity.kind]})`;
  }

  function createFlowMarker(
    currentMap: GLMap,
    border: Border,
    link: ProjectedLink,
    activeSeries: string | undefined,
    focused: string | null,
    shift: Coordinate,
  ) {
    const reading = border.flow.value;
    const percent = flowShare(border);
    const peak = observedFor(border);
    const historical = peak
      ? `${observedShare(border)}% of observed peak ${connectionMagnitude(peak.mw)} MW (${peak.source.attribution})`
      : 'Observed peak unavailable';
    const wrapper = document.createElement(onSelectBorder ? 'button' : 'div');
    wrapper.className = 'flow-marker';
    wrapper.dataset.border = border.id;
    wrapper.dataset.placement = link.placement;
    if (wrapper instanceof HTMLButtonElement) {
      wrapper.type = 'button';
      wrapper.classList.add('selectable-flow');
      const description = [direction(border)];
      if (reading !== null) description.push(`${Math.round(Math.abs(reading))} MW`);
      if (percent !== undefined)
        description.push(`${percent} % of ${observed ? 'observed peak' : 'capacity'}`);
      wrapper.setAttribute('aria-label', description.join(', '));
      wrapper.setAttribute('aria-pressed', String(border.id === activeSeries));
      wrapper.addEventListener('click', (event) => {
        event.stopPropagation();
        onSelectBorder?.(border.id);
      });
    } else wrapper.setAttribute('aria-hidden', 'true');
    const label = document.createElement('span');
    label.className = 'flow-label';
    label.textContent = reading === null ? '–' : Math.round(Math.abs(reading)).toLocaleString('en-GB');
    const level = loadLevel(percent);
    if (percent !== undefined && level !== 'normal') {
      const share = document.createElement('b');
      share.textContent = `${percent} %`;
      share.className = level;
      label.append(share);
    }
    wrapper.title = [
      `${border.a} ↔ ${border.b}`,
      direction(border),
      capacityDescription(border),
      historical,
      `schematic ${link.placement === 'boundary' ? 'boundary' : 'gap'} indicator`,
    ].join(' · ');
    wrapper.append(label);
    markers.push(
      new maplibregl.Marker({ element: wrapper, anchor: 'center', offset: shift })
        .setLngLat(link.midpoint)
        .addTo(currentMap),
    );
    if (focused === border.id) wrapper.focus({ preventScroll: true });
  }
  function renderContextLabels(currentMap: GLMap) {
    const zoom = currentMap.getZoom(),
      view = lastView;
    const context = hasContext();
    if (
      unavailable ||
      !view ||
      (context
        ? zoom < MIN_PLACE_ZOOM || !currentMap.getSource(CONTEXT_SOURCE)
        : !detail || zoom < DETAIL_ZOOM + Math.log2(display))
    ) {
      discardContextMarkers();
      return;
    }
    // Query only already-loaded local vector tiles after the camera settles.
    // An archive without places is still a valid context map.
    if (currentMap.isMoving() || (context && !currentMap.isSourceLoaded(CONTEXT_SOURCE))) return;
    let places: PlaceLabel[];
    if (!context) places = townLabels(detail!.places, zoom - Math.log2(display));
    else
      try {
        const online = contextStatus === 'online';
        places = majorPlaces(
          currentMap.querySourceFeatures(CONTEXT_SOURCE, { sourceLayer: online ? 'place' : 'places' }),
          zoom,
          online ? 'openmaptiles' : 'protomaps',
        );
        if (zoom >= 12)
          places.push(
            ...roadLabels(
              currentMap.querySourceFeatures(CONTEXT_SOURCE, {
                sourceLayer: online ? 'transportation_name' : 'roads',
              }),
              zoom,
            ),
          );
      } catch {
        discardContextMarkers();
        return;
      }
    const width = container.clientWidth,
      height = container.clientHeight;
    const mapRect = container.getBoundingClientRect();
    const occupied: LabelCandidate[] = [];
    function reserve(element: Element, id: string) {
      const rect = element.getBoundingClientRect();
      if (rect.width && rect.height)
        occupied.push({
          id,
          x: rect.left - mapRect.left + rect.width / 2,
          y: rect.top - mapRect.top + rect.height / 2,
          width: rect.width,
          height: rect.height,
          priority: 1,
        });
    }
    for (const [i, marker] of markers.entries()) {
      reserve(marker.getElement(), `energy-${i}`);
      const net = marker.getElement().querySelector('small');
      if (net) reserve(net, `net-${i}`);
    }
    // Reserve actual occupied screen rectangles instead of estimating mobile,
    // localized or expanded attribution controls.
    const controls = container.parentElement?.querySelectorAll(
      '.map-buttons,.map-reference,.maplibregl-ctrl-top-right,.maplibregl-ctrl-attrib',
    );
    controls?.forEach((element, i) => reserve(element, `control-${i}`));
    const segments: ScreenSegment[] = [];
    const byId = new Map((view.data?.zones ?? []).map((zone) => [zone.id, zone]));
    for (const border of view.data?.borders ?? []) {
      const a = byId.get(border.a),
        b = byId.get(border.b);
      if (!a || !b || tooSmall(currentMap, border)) continue;
      const link = projectedLink(currentMap, a, b, border.flow.value);
      if (!link) continue;
      const path = link.path.map((point) => currentMap.project(point));
      for (let i = 1; i < path.length; i++)
        segments.push({ ax: path[i - 1].x, ay: path[i - 1].y, bx: path[i].x, by: path[i].y });
    }
    contextMeasure ??= document.createElement('canvas').getContext('2d');
    const measurement = contextMeasure;
    if (!measurement) {
      discardContextMarkers();
      return;
    }
    const candidates: LabelCandidate[] = [];
    measurement.font = '600 11px system-ui';
    for (const place of places) {
      const p = currentMap.project([place.longitude, place.latitude]);
      const text = place.kind === 'country' ? place.name.toUpperCase() : place.name;
      const letterSpacing = place.kind === 'country' ? [...text].length * 11 * 0.065 : 0;
      const labelWidth = Math.min(172, Math.ceil(measurement.measureText(text).width + letterSpacing) + 18);
      const candidate = {
        id: place.id,
        x: p.x,
        y: p.y,
        width: labelWidth,
        height: 19,
        priority: place.priority,
      };
      if (!segments.some((segment) => labelCrossesFlow(candidate, segment))) candidates.push(candidate);
    }
    // Table/flow markers take precedence; even a dense archive can place only
    // a small, viewport-scaled set of contextual labels.
    const limit = Math.min(
      zoom < 5.5 ? 6 : zoom < 10 ? 14 : 32,
      Math.max(1, Math.floor((width * height) / (zoom < 10 ? 40000 : 16000))),
    );
    const chosen = selectLabels(candidates, width, height, limit, occupied);
    const byPlace = new Map(places.map((place) => [place.id, place]));
    const key = JSON.stringify(chosen.map((item) => byPlace.get(item.id)));
    if (key === contextKey) return;
    discardContextMarkers();
    contextKey = key;
    for (const item of chosen) {
      const place = byPlace.get(item.id);
      if (!place) continue;
      const element = document.createElement('span');
      element.className = `place-marker ${place.kind}`;
      element.setAttribute('aria-hidden', 'true');
      element.setAttribute('role', 'presentation');
      // Treat archive-provided place names as text, never HTML or links.
      element.textContent = place.name;
      contextMarkers.push(
        new maplibregl.Marker({ element, anchor: 'center' })
          .setLngLat([place.longitude, place.latitude])
          .addTo(currentMap),
      );
    }
  }
  function isSelectedFlow(border: Border, zone: string, series: string | undefined) {
    if (series !== undefined) return border.id === series;
    return border.a === zone || border.b === zone;
  }

  function flowLabelCandidate(border: Border, link: ProjectedLink, selectedPair: boolean): LabelCandidate {
    return {
      id: border.id,
      x: link.pixel[0],
      y: link.pixel[1],
      width: 30 * display,
      height: (loadLevel(flowShare(border)) !== 'normal' ? 24 : 13) * display,
      priority: (selectedPair ? 1e6 : 0) + Math.abs(border.flow.value ?? 0),
    };
  }
  // A flow figure that would land on a zone tag or another figure moves to
  // a free spot beside its arrow before it is given up.
  function placeAround(
    candidates: LabelCandidate[],
    width: number,
    height: number,
    occupied: LabelCandidate[],
  ) {
    const chosen: LabelCandidate[] = [];
    for (const item of [...candidates].sort((a, b) => b.priority - a.priority)) {
      for (const [dx, dy] of [
        [0, 0],
        [0, -14],
        [0, 14],
        [20, 0],
        [-20, 0],
      ]) {
        const moved = { ...item, x: item.x + dx * display, y: item.y + dy * display };
        if (selectLabels([moved], width, height, 1, [...occupied, ...chosen]).length) {
          chosen.push(moved);
          break;
        }
      }
    }
    return chosen;
  }
  function renderMarkers(currentMap: GLMap, view: View) {
    const { data, active, activeSeries } = view;
    const focused = document.activeElement?.getAttribute('data-zone') ?? null;
    const focusedFlow = document.activeElement?.getAttribute('data-border') ?? null;
    discardMarkers();
    discardContextMarkers();
    const byId = new Map(
      (data?.zones ?? []).filter((zone) => isGeometryZone(zone.id)).map((zone) => [zone.id, zone]),
    );
    const width = container.clientWidth,
      height = container.clientHeight;
    const projected = new Map<string, ProjectedLink>();
    for (const border of data?.borders ?? []) {
      const a = byId.get(border.a),
        b = byId.get(border.b);
      if (!a || !b || tooSmall(currentMap, border)) continue;
      const link = projectedLink(currentMap, a, b, border.flow.value);
      if (link) projected.set(border.id, link);
    }
    const zoneCandidates: LabelCandidate[] = [];
    for (const zone of byId.values()) {
      if (zone.price?.value == null && zone.id !== active) continue;
      const point = currentMap.project([zone.longitude, zone.latitude]);
      const bounds = zoneById.get(zone.id)?.bounds;
      const area = bounds ? (bounds[2] - bounds[0]) * (bounds[3] - bounds[1]) : 0;
      // The flow figures move out of the way of a tag, so the tag stays on its area.
      zoneCandidates.push({
        id: zone.id,
        x: point.x,
        y: point.y,
        width: 38 * display,
        height: 30 * display,
        priority: zone.id === active ? 1e6 : zone.id === focused ? 9e5 : area,
      });
    }
    // The selected flow is the primary reading, so its label is reserved before
    // the zone tags (the selected zone stays highlighted).
    let reserved: LabelCandidate[] = [];
    const selectedLink = data?.borders.find((border) => border.id === activeSeries);
    if (selectedLink) {
      const link = projected.get(selectedLink.id);
      if (link) reserved = selectLabels([flowLabelCandidate(selectedLink, link, true)], width, height, 1);
    }
    const visibleZones = selectLabels(zoneCandidates, width, height, zoneCandidates.length, reserved);
    const detailed = effectiveZoom(currentMap) >= 5.2;
    visibleIds = detailed && fetchNet ? visibleZones.map((m) => m.id).join(',') : '';
    const details = new Map<string, Net>();
    if (detailed) {
      for (const marker of visibleZones) {
        const series =
          marker.id === production?.zone ? selectedNet : fetchNet ? netCache.get(marker.id)?.value : null;
        const net = series && localNet(series, netHour);
        if (!net) continue;
        const expanded = {
          ...marker,
          y: marker.y + 7.5 * display,
          width: 86 * display,
          height: 45 * display,
        };
        const others = visibleZones.filter((m) => m !== marker);
        if (!selectLabels([expanded], width, height, 1, [...reserved, ...others]).length) continue;
        Object.assign(marker, expanded);
        details.set(marker.id, net);
      }
    }
    for (const marker of visibleZones) {
      const zone = byId.get(marker.id);
      if (zone) createZoneMarker(currentMap, zone, active, focused, details.get(marker.id) ?? null);
    }
    const borderCandidates: LabelCandidate[] = [];
    for (const border of data?.borders ?? []) {
      const link = projected.get(border.id);
      if (!link) continue;
      const selectedPair = isSelectedFlow(border, active, activeSeries);
      const candidate = flowLabelCandidate(border, link, selectedPair);
      if (border.id === focusedFlow && border.id !== activeSeries) candidate.priority += 900000;
      borderCandidates.push(candidate);
    }
    const byBorder = new Map((data?.borders ?? []).map((border) => [border.id, border]));
    for (const marker of placeAround(borderCandidates, width, height, visibleZones)) {
      const border = byBorder.get(marker.id),
        link = projected.get(marker.id);
      if (border && link) {
        const base = flowLabelCandidate(border, link, false);
        createFlowMarker(currentMap, border, link, activeSeries, focusedFlow, [
          marker.x - base.x,
          marker.y - base.y,
        ]);
      }
    }
  }
  function updateMap(data: MapSnapshot | null, active: string, activeSeries?: string) {
    const currentMap = map;
    if (!currentMap) return;
    zoomedOut = effectiveZoom(currentMap) < ALL_FLOWS_ZOOM;
    lastView = { data, active, activeSeries };
    const byId = new Map(
      (data?.zones ?? []).filter((zone) => isGeometryZone(zone.id)).map((zone) => [zone.id, zone]),
    );
    for (const feature of zones.features) {
      const zone = byId.get(feature.properties.internalId!);
      currentMap.setFeatureState(
        { source: 'zones', id: feature.id! },
        { color: colorFor(zone?.price?.value), selected: feature.properties.internalId === active },
      );
    }
    const activeZone = byId.get(active);
    if (active !== previousActive && activeZone) {
      previousActive = active;
      const point = currentMap.project([activeZone.longitude, activeZone.latitude]);
      if (
        point.x < 50 ||
        point.x > container.clientWidth - 50 ||
        point.y < 70 ||
        point.y > container.clientHeight - 50
      )
        currentMap.jumpTo({ center: [activeZone.longitude, activeZone.latitude] });
    }
    const links: FeatureCollection<LineString> = { type: 'FeatureCollection', features: [] };
    const arrows: FeatureCollection<GeoPoint> = { type: 'FeatureCollection', features: [] };
    for (const border of data?.borders ?? []) {
      const a = byId.get(border.a),
        b = byId.get(border.b);
      if (!a || !b || tooSmall(currentMap, border)) continue;
      const reading = border.flow.value,
        link = projectedLink(currentMap, a, b, reading);
      if (!link) continue;
      const selectedPair = isSelectedFlow(border, active, activeSeries);
      const level = loadLevel(flowShare(border));
      const color =
        reading === null || reading === 0 ? theme.missing : theme[level === 'normal' ? 'arrow' : level];
      if (link.kind !== 'zero')
        links.features.push({
          type: 'Feature',
          properties: {
            id: border.id,
            width: (level === 'normal' ? 1.8 : 2.7) * display,
            color,
            missing: link.kind === 'missing',
          },
          geometry: { type: 'LineString', coordinates: link.path },
        });
      if (link.kind !== 'missing')
        arrows.features.push({
          type: 'Feature',
          properties: {
            id: border.id,
            head: `head-${level}`,
            kind: link.kind,
            rotation: link.bearing,
            priority:
              border.id === activeSeries ? 2_000_000 : selectedPair ? 1_000_000 : Math.abs(reading ?? 0),
          },
          geometry: { type: 'Point', coordinates: link.head },
        });
    }
    (currentMap.getSource('flows') as GeoJSONSource).setData(links);
    (currentMap.getSource('flow-arrows') as GeoJSONSource).setData(arrows);
    renderMarkers(currentMap, lastView);
  }
  function installArrowImage(currentMap: GLMap) {
    // Small local icons pointing right at zero rotation, generated here rather
    // than fetched as a sprite.
    const draw = (name: string, paint: (ctx: CanvasRenderingContext2D) => void) => {
      const canvas = document.createElement('canvas');
      const size = Math.round(20 * display);
      canvas.width = size;
      canvas.height = size;
      const ctx = canvas.getContext('2d');
      if (!ctx) return;
      ctx.scale(size / 20, size / 20);
      paint(ctx);
      const image = ctx.getImageData(0, 0, size, size);
      // An image cannot change size in place.
      if (currentMap.hasImage(name)) currentMap.removeImage(name);
      currentMap.addImage(name, image);
    };
    // An open head with its tip at the centre, so it ends where the line does.
    for (const [level, colour, line] of [
      ['normal', theme.arrow, 2.2],
      ['warn', theme.warn, 3],
      ['full', theme.full, 3],
    ] as const) {
      draw(`head-${level}`, (ctx) => {
        ctx.lineCap = 'round';
        ctx.lineJoin = 'round';
        for (const [stroke, width] of [
          [theme.casing, line + 3],
          [colour, line],
        ] as const) {
          ctx.beginPath();
          ctx.moveTo(3, 4);
          ctx.lineTo(10, 10);
          ctx.lineTo(3, 16);
          ctx.strokeStyle = stroke;
          ctx.lineWidth = width;
          ctx.stroke();
        }
      });
    }
  }
  function applyTheme(currentMap: GLMap) {
    currentMap.setPaintProperty('sea', 'background-color', theme.sea);
    if (currentMap.getLayer('lakes')) currentMap.setPaintProperty('lakes', 'fill-color', theme.sea);
    currentMap.setPaintProperty('zones-fill', 'fill-color', [
      'coalesce',
      ['feature-state', 'color'],
      theme.noPrice,
    ]);
    currentMap.setPaintProperty('zones-outline', 'line-color', [
      'case',
      ['boolean', ['feature-state', 'selected'], false],
      theme.selected,
      theme.edge,
    ]);
    currentMap.setPaintProperty('zones-outline', 'line-width', [
      'case',
      ['boolean', ['feature-state', 'selected'], false],
      2.8,
      theme.dark ? 1.3 : 0.8,
    ]);
    currentMap.setPaintProperty('flows-outline', 'line-color', theme.casing);
    currentMap.setPaintProperty('flows-outline', 'line-width', ['+', ['get', 'width'], 3]);
    installArrowImage(currentMap);
    colourBasemap(currentMap, theme.dark);
  }
  // Select an unambiguous nearby rendered path, not an arbitrary link at
  // shared endpoints or crossings. Markers and table buttons always retain the
  // exact series identity even when paths overlap.
  function pickFlow(currentMap: GLMap, point: { x: number; y: number }): string | undefined {
    if (!onSelectBorder || !lastView) return;
    const hits = currentMap.queryRenderedFeatures(
      [
        [point.x - 4, point.y - 4],
        [point.x + 4, point.y + 4],
      ],
      { layers: ['flows-outline', 'flow-zeroes', 'flow-heads'] },
    );
    const ids = [
      ...new Set(hits.map((hit) => hit.properties?.id).filter((id): id is string => typeof id === 'string')),
    ];
    if (ids.length === 1) return ids[0];
    return undefined;
  }
  $effect(() => {
    if (loaded && map) {
      void theme;
      void display;
      applyTheme(map);
    }
  });
  $effect(() => {
    void theme;
    void netHour;
    void fetchNet;
    void selectedNet;
    void observed;
    void allFlows;
    void display;
    void placedArrow;
    if (loaded) updateMap(snapshot, selected, selectedSeries);
  });
  // The searchable picker may choose a hidden or unpriced marker. Measure
  // the actual drawer and controls after layout, rather than assuming a
  // fraction of the window (the map is smaller than the window on phones).
  function revealPickedZone(currentMap: GLMap, id: string, sequence: number) {
    const zone = snapshot?.zones.find((item) => item.id === id);
    if (!zone) return;
    const mapRect = container.getBoundingClientRect();
    const drawer = container.parentElement?.querySelector('.map-detail-panel')?.getBoundingClientRect();
    if (!drawer) return;
    const width = container.clientWidth,
      height = container.clientHeight;
    // Portrait drawers begin below the map's top; desktop/landscape drawers
    // occupy its right-hand side. Work in map-local pixels.
    let right = width,
      bottom = height;
    if (drawer.top - mapRect.top > height * 0.25) bottom = Math.max(0, drawer.top - mapRect.top);
    else right = Math.max(0, drawer.left - mapRect.left);
    let top = 0;
    const controlsRect = container.parentElement?.querySelector('.map-buttons')?.getBoundingClientRect();
    if (controlsRect) top = Math.max(0, controlsRect.bottom - mapRect.top + 6);
    const legend = container.parentElement?.querySelector('.legend');
    if (legend && getComputedStyle(legend).display !== 'none') {
      const rect = legend.getBoundingClientRect();
      if (rect.width && rect.height && rect.left < mapRect.left + right)
        bottom = Math.min(bottom, rect.top - mapRect.top - 6);
    }
    const mx = 36 * display,
      my = 24 * display;
    if (right < 2 * mx || bottom - top < 2 * my) return;
    const coordinate: Coordinate = [zone.longitude, zone.latitude];
    const fits = (p: { x: number; y: number }) =>
      p.x >= mx && p.x <= right - mx && p.y >= top + my && p.y <= bottom - my;
    const fresh = lastPickerReveal !== sequence;
    const layout = [width, height, right, bottom, top, display].join(':');
    // Ordinary data refreshes must not undo the user's manual camera movement.
    if (!fresh && lastPickerLayout === layout) return;
    lastPickerReveal = sequence;
    lastPickerLayout = layout;
    currentMap.resize();
    if (!fresh && fits(currentMap.project(coordinate))) return;
    // At Europe zoom the camera's geographic bounds may prevent a southern
    // or northern zone from being panned into the small uncovered phone area.
    // Only zoom closer if the measured safe region cannot be reached at the
    // current zoom; bounded steps preserve the user's flow/scale settings.
    for (let attempts = 0; attempts < 5; attempts++) {
      const point = currentMap.project(coordinate);
      currentMap.panBy([point.x - right / 2, point.y - (top + bottom) / 2], { duration: 0 });
      if (fits(currentMap.project(coordinate))) break;
      const zoom = Math.min(currentMap.getMaxZoom(), currentMap.getZoom() + 1);
      if (zoom <= currentMap.getZoom()) break;
      currentMap.jumpTo({ center: coordinate, zoom });
    }
  }
  // A panel over the map must not hide the zone or link it describes.
  $effect(() => {
    const id = selected,
      series = selectedSeries,
      { right, bottom } = covered,
      open = panelOpen,
      ready = !!snapshot?.zones.length;
    const request = reveal;
    if (!loaded || !map || !open || !ready) return;
    if (request?.zone === id && !series) {
      const currentMap = map;
      let cancelled = false;
      void tick().then(() => {
        if (!cancelled && map === currentMap && panelOpen) revealPickedZone(currentMap, id, request.sequence);
      });
      return () => {
        cancelled = true;
      };
    }
    untrack(() => {
      if (!map) return;
      // The window bindings may update before MapLibre's ResizeObserver.
      // Project onto the real, resized canvas before calculating a pan.
      map.resize();
      const zone = snapshot?.zones.find((item) => item.id === id);
      let point: { x: number; y: number } | null = zone ? map.project([zone.longitude, zone.latitude]) : null;
      if (series) {
        const border = snapshot?.borders.find((item) => item.id === series);
        const a = snapshot?.zones.find((item) => item.id === border?.a),
          b = snapshot?.zones.find((item) => item.id === border?.b);
        const link = border && a && b ? projectedLink(map, a, b, border.flow.value) : null;
        if (link) point = { x: link.pixel[0], y: link.pixel[1] };
      }
      if (!point) return;
      const width = Math.max(1, container.clientWidth - right),
        height = Math.max(1, container.clientHeight - bottom);
      if (point.x < 50 || point.x > width - 50 || point.y < 50 || point.y > height - 40)
        map.panBy([point.x - width / 2, point.y - height / 2], { duration: 0 });
    });
  });
  onMount(() => {
    const controller = new AbortController();
    // Revocation propagates to other same-origin tabs when storage supports
    // events. A remote opt-in never starts a session in an already-open tab.
    function onPreference(event: StorageEvent) {
      if (
        (event.key === ONLINE_PREFERENCE || event.key === null) &&
        onlineChosen &&
        !rememberedOnline(localPreference())
      )
        void selectContext(false);
    }
    window.addEventListener('storage', onPreference);
    try {
      // Arrow heads and labels must not fade in again each time the hour changes.
      map = new maplibregl.Map({
        container,
        style,
        fadeDuration: 0,
        center: [15, 58.2],
        zoom: 4,
        minZoom: 2,
        maxZoom: 9,
        // Wide enough to fit all of Europe in a full window.
        maxBounds: [
          [-75, 20],
          [95, 80],
        ],
        dragRotate: false,
        pitchWithRotate: false,
        touchPitch: false,
        maxPitch: 0,
        attributionControl: { compact: true },
      });
      map.touchZoomRotate.disableRotation();
      // Keep keyboard pan/zoom accessible, but lock orientation so physical arrow bearings remain valid.
      map.keyboard.disableRotation();
      if (!untrack(() => bare))
        map.addControl(new maplibregl.NavigationControl({ showCompass: false }), 'top-right');
      map.on('load', () => {
        if (map) installArrowImage(map);
        loaded = true;
        zoom('nordic');
        if (map) onMap?.(map);
        if (map && !controller.signal.aborted)
          void contextCapability(controller.signal).then((capability) => {
            if (controller.signal.aborted || unavailable || !capability) return;
            onlineOffered = capability.online;
            localAvailable = capability.local;
            void selectContext(onlineOffered && rememberedOnline(localPreference()));
          });
      });
      map.on('movestart', discardContextMarkers);
      // Each settled camera change reprojects the constant-screen-size glyphs.
      // Do not repeatedly rebuild DOM markers or recalculate polygon anchors
      // during MapLibre's own pan/zoom animation.
      map.on('moveend', () => {
        if (map) lookCloser(map);
        if (map && lastView) updateMap(lastView.data, lastView.active, lastView.activeSeries);
      });
      map.on('idle', () => {
        if (map) renderContextLabels(map);
      });
      map.on('click', (event) => {
        if (!map || !loaded) return;
        const borderId = pickFlow(map, event.point);
        if (borderId) {
          onSelectBorder?.(borderId);
          return;
        }
        const zoneId = map.queryRenderedFeatures(event.point, { layers: ['zones-fill'] })[0]?.properties
          ?.internalId;
        if (typeof zoneId === 'string' && isGeometryZone(zoneId)) onSelect(zoneId);
      });
      map.on('mousemove', (event) => {
        if (!map || !loaded) return;
        const hasZone = map
          .queryRenderedFeatures(event.point, { layers: ['zones-fill'] })
          .some((feature) => isGeometryZone(feature.properties?.internalId));
        map.getCanvas().style.cursor = pickFlow(map, event.point) || hasZone ? 'pointer' : '';
      });
      map.on('mouseout', () => {
        if (map) map.getCanvas().style.cursor = '';
      });
      map.on('error', (event) => {
        if (!loaded) {
          console.warn('Map unavailable', event.error);
          unavailable = true;
        } else if (map?.getSource(CONTEXT_SOURCE) && !contextController?.signal.aborted) {
          const currentMap = map,
            active = contextController;
          const wasOnline = onlineChosen;
          active?.abort();
          contextStatus = 'unavailable';
          discardContextMarkers();
          queueMicrotask(() => {
            if (controller.signal.aborted || active !== contextController) return;
            if (wasOnline) {
              rememberOnline(localPreference(), false);
              void selectContext(false, true);
            } else removeBasemap(currentMap);
          });
        }
      });
      map.getCanvas().addEventListener('webglcontextlost', () => {
        unavailable = true;
        contextController?.abort();
        discardContextMarkers();
      });
    } catch {
      unavailable = true;
    }
    const observer = new ResizeObserver(() => {
      map?.resize();
      if (bare && loaded) zoom('nordic');
      if (map && loaded && lastView) updateMap(lastView.data, lastView.active, lastView.activeSeries);
    });
    observer.observe(container);
    return () => {
      window.removeEventListener('storage', onPreference);
      controller.abort();
      contextController?.abort();
      observer.disconnect();
      discardContextMarkers();
      discardMarkers();
      map?.remove();
    };
  });
</script>

<div class={['map-wrap', bare && 'bare']} style:--s={display} data-context={contextStatus}>
  <div
    class={['map', unavailable && 'unavailable']}
    bind:this={container}
    aria-label="Approximate European electricity bidding zones"
    role="region"
  ></div>
  {#if unavailable}
    <div class="map-fallback" role="status">
      <strong>Map unavailable</strong>
      <p>WebGL could not be opened. All readings remain available in the text tables.</p>
    </div>
  {:else if !bare}
    <div class="map-buttons">
      <button type="button" onclick={() => zoom('nordic')}>Nordics</button><button
        type="button"
        onclick={() => zoom('europe')}
      >
        Europe
      </button>{@render controls?.()}
    </div>
    <span class="map-reference">
      {zoomedOut && !allFlows ? 'ZOOM IN FOR MORE FLOWS' : 'SCHEMATIC FLOW · NOT CABLE ROUTES'}
    </span>
  {/if}
  {@render overlay?.()}
</div>
{#if contextStatus === 'context' && !unavailable}
  <div class="context-credit">
    Map context: © <a href="https://www.openstreetmap.org/copyright">OpenStreetMap contributors</a> ·
    <a href="https://docs.protomaps.com/basemaps/downloads">Protomaps</a>
    · <a href="https://opendatacommons.org/licenses/odbl/">ODbL</a> · Natural Earth. Coverage depends on the archive.
  </div>
{/if}
{#if contextStatus === 'online' && !unavailable}
  <div class="context-credit">
    Map context: <a href="https://openfreemap.org/">OpenFreeMap</a> · ©
    <a href="https://openmaptiles.org/">OpenMapTiles</a>
    · © <a href="https://www.openstreetmap.org/copyright">OpenStreetMap contributors</a> ·
    <a href="https://opendatacommons.org/licenses/odbl/">ODbL</a>. Geographic context is not electricity
    infrastructure.
  </div>
{/if}
{#if onlineOffered && !unavailable && !bare}
  <div class="online-choice">
    <button type="button" aria-pressed={onlineChosen} onclick={toggleOnline}>
      {onlineChosen ? 'Use offline map' : 'Online detailed map'}
    </button>
    <p>
      Optional detailed OpenStreetMap context. Enabling sends your IP, map area and site origin to
      OpenFreeMap; your choice is saved on this browser. <a href="https://openfreemap.org/tos/">Terms</a> ·
      <a href="https://openfreemap.org/privacy/">Privacy</a>.
    </p>
    {#if onlineFailed}<p role="status">
        Online context unavailable. Using offline fallback; try again when ready.
      </p>{/if}
  </div>
{/if}

<style>
  .online-choice {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    font-size: 12px;
    color: #bcd3de;
    padding-top: 8px;
  }
  .online-choice p {
    margin: 0;
    flex: 1;
    min-width: 160px;
  }
  .context-credit {
    font-size: 11px;
    color: #bcd3de;
    padding: 6px 0 0;
  }
  .map-wrap {
    position: relative;
    min-height: 430px;
    height: clamp(430px, 60vh, 690px);
    overflow: hidden;
    background: #0a1a29;
    border-radius: 12px;
  }
  .map {
    width: 100%;
    height: 100%;
  }
  .map.unavailable {
    visibility: hidden;
  }
  .map-fallback {
    position: absolute;
    inset: 0;
    display: grid;
    place-content: center;
    text-align: center;
    padding: 24px;
    color: #d5e0ea;
  }
  .map-buttons {
    position: absolute;
    left: 12px;
    top: 12px;
    display: flex;
    align-items: center;
    gap: 5px;
  }
  .map-buttons:has(:global(.zone-picker-trigger[aria-expanded='true'])) {
    z-index: 8;
  }
  .map-buttons,
  .map-reference,
  .map-wrap :global(.maplibregl-ctrl) {
    zoom: var(--s, 1);
  }
  .map-wrap.bare :global(.maplibregl-ctrl) {
    zoom: calc(var(--s, 1) * 0.7);
  }
  .map-buttons button {
    padding: 7px 10px;
  }
  @media (max-width: 680px),
    (max-width: 980px) and (max-height: 430px) and (orientation: landscape) and (pointer: coarse) {
    .map-buttons {
      left: 8px;
      top: 8px;
    }
    .map-buttons button {
      min-height: 44px;
      min-width: 44px;
      padding: 6px;
      font-size: 13px;
    }
  }
  .map-reference {
    position: absolute;
    bottom: 34px;
    right: 10px;
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.1em;
    background: #071624e8;
    padding: 6px;
    border-radius: 4px;
    color: #bcd3de;
    pointer-events: none;
  }
  .map-wrap :global(.zone-marker) {
    display: grid;
    justify-items: center;
    padding: 0 3px;
    min-width: 0;
    background: transparent;
    border: 0;
    text-align: center;
    color: var(--map-ink, #fff);
    line-height: 1.05;
    text-shadow: var(--map-halo);
    cursor: pointer;
  }
  /* Close to the text, or the ring would cross the net below. */
  .map-wrap :global(.zone-marker:focus-visible) {
    outline-offset: 0;
  }
  .map-wrap :global(.zone-marker small) {
    position: absolute;
    top: 100%;
    left: 50%;
    transform: translateX(-50%);
    white-space: nowrap;
    font: 750 calc(11px * var(--s, 1))/1.2 system-ui;
    margin-top: 2px;
  }
  .map-wrap :global(.zone-marker small.positive) {
    color: var(--map-positive, #64f0af);
  }
  .map-wrap :global(.zone-marker small.negative) {
    color: var(--map-full, #ff6464);
  }
  .map-wrap :global(.zone-marker strong) {
    font-size: calc(10px * var(--s, 1));
    font-weight: 700;
    letter-spacing: 0.04em;
  }
  .map-wrap :global(.zone-marker span) {
    font-size: calc(16px * var(--s, 1));
    font-weight: 800;
    white-space: nowrap;
  }
  .map-wrap :global(.zone-marker.active span) {
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  :global(.place-marker) {
    font:
      600 11px system-ui,
      sans-serif;
    line-height: 15px;
    max-width: 172px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    pointer-events: none !important;
    color: #c2d0d5;
    text-shadow:
      0 1px 3px #071521,
      0 0 4px #071521;
    z-index: 0;
  }
  :global(.place-marker.country) {
    letter-spacing: 0.065em;
    text-transform: uppercase;
    color: #b1c2cb;
  }
  :global(.place-marker.road) {
    font-size: 10px;
    font-weight: 450;
    color: #d4c7a6;
  }
  :global(.place-marker.city)::before {
    content: '·';
    margin-right: 4px;
    color: #c2d0d5;
  }
  :global(.flow-marker) {
    pointer-events: none;
    display: grid;
    justify-items: center;
    gap: 0;
  }
  :global(.selectable-flow) {
    pointer-events: auto;
    background: transparent !important;
    border: 0 !important;
    padding: 0;
    cursor: pointer;
    border-radius: 4px;
  }
  :global(.flow-label) {
    display: grid;
    justify-items: center;
    line-height: 1.05;
    padding: 0 1px;
    white-space: nowrap;
    color: var(--map-ink, #fff);
    font: 750 calc(11.5px * var(--s, 1)) system-ui;
    text-shadow: var(--map-halo);
  }
  :global(.flow-label b) {
    font-size: calc(10.5px * var(--s, 1));
  }
  :global(.flow-label b.warn) {
    color: var(--map-warn, #ffb347);
  }
  :global(.flow-label b.full) {
    color: var(--map-full, #ff6464);
  }
  :global(.selectable-flow[aria-pressed='true'] .flow-label) {
    outline: 2px solid var(--map-ink, #fff);
  }
  :global(.maplibregl-ctrl-attrib) {
    background: #0e2230e8 !important;
    color: #e2edf2 !important;
  }
  :global(.maplibregl-ctrl-attrib a) {
    color: #e2edf2 !important;
  }
  @media (max-width: 600px) {
    .map-wrap {
      min-height: 360px;
      height: 52vh;
    }
  }
</style>
