<script lang="ts">
  import { onMount, tick } from 'svelte';
  import type { Map as GLMap } from 'maplibre-gl';
  import EnergyMap from '../src/dashboard/EnergyMap.svelte';
  import { pairAnchors, screenGlyph } from '../src/dashboard/flow-anchors';
  import type { Coordinate } from '../src/dashboard/flow-anchors';
  import { halfway } from '../src/dashboard/flow-layout';
  import type { ArrowEntry, MapLayout } from '../src/dashboard/flow-layout';
  import { isGeometryZone, zones as shapes } from '../src/dashboard/geometry';
  import { geometryZone } from '../src/dashboard/live-model';
  import type { ZoneAnchor } from '../src/dashboard/live-model';
  import type { MapSnapshot } from '../src/dashboard/model';
  import { priceScale, shortZone } from '../src/dashboard/price-scale';
  import { DARK, themeFor, watchTheme } from '../src/dashboard/theme';
  import type { ThemeMode } from '../src/dashboard/theme';
  import ThemeButton from '../src/dashboard/ThemeButton.svelte';
  import { addPoint, borderId, centreLabel, formatLayout, moveArrow, moveLabel, movePoint, moveZone, removePoint } from './arrows';
  import '../src/dashboard/dashboard.css';
  import '../src/dashboard/live.css';

  type Border = { id: string; a: string; b: string };
  let system = $state.raw(DARK), mode = $state<ThemeMode>(null);
  let theme = $derived(themeFor(mode, system));
  let zones = $state.raw<ZoneAnchor[]>([]);
  let borders = $state.raw<Border[]>([]);
  let layout = $state.raw<MapLayout>({ zones: [], borders: [] });
  let history = $state.raw<MapLayout[]>([]);
  let base = $state('');
  // The border or the zone being worked on, never both.
  let chosen = $state<string>();
  let zone = $state('');
  let reversed = $state(false);
  let saving = $state(false);
  let message = $state('');
  let failed = $state(false);
  let map = $state.raw<GLMap>();
  // Changes with every camera movement, so that the handles follow the map.
  let camera = $state(0);
  let area: HTMLElement;

  let unsaved = $derived(base !== '' && formatLayout(layout) !== base);
  let border = $derived(borders.find(b => b.id === chosen));
  let saved = $derived(layout.borders.find(e => borderId(e.a, e.b) === chosen));
  let name = (b: { a: string; b: string }) => `${shortZone(b.a)} – ${shortZone(b.b)}`;
  // Invented values: a price for every zone and one flow for every border, so
  // that every tag and figure that can be on the map takes up its room.
  let snapshot = $derived<MapSnapshot>({
    zones: zones.map((z, i) => ({ ...z, price: { value: 20 + i * 37 % 90, unit: 'EUR/MWh', start: '', end: '', source: '', quality: '' } })),
    borders: borders.map(b => ({ ...b, flow: { value: reversed ? -1000 : 1000, unit: 'MW', start: '', end: '', source: '', quality: '' } })),
  });
  let scale = $derived(priceScale(snapshot.zones.map(z => z.price!.value!), theme));

  const project = (p: number[]): Coordinate => { const q = map!.project([p[0], p[1]]); return [q.x, q.y]; };
  const unproject = (p: Coordinate) => map!.unproject(p).toArray() as Coordinate;
  const anchorOf = pairAnchors(new Map(shapes.features.map(f => [f.properties.internalId!, f.geometry])));
  /** A border that is not in the file starts from its automatic arrow. */
  function automatic(b: Border): ArrowEntry|undefined {
    const anchor = anchorOf(b.a, b.b), glyph = anchor && screenGlyph(anchor, project, 1);
    return glyph ? { a: b.a, b: b.b, path: [unproject(glyph.start), unproject(glyph.end)] } : undefined;
  }
  let current = $derived.by(() => { void camera; return saved ?? (map && border ? automatic(border) : undefined); });
  /** Where to take hold of a stretch to bend it: on the line if there is room
   * between the points and the figure, otherwise next to it. */
  const beside = (from: Coordinate, to: Coordinate, figure: Coordinate): Coordinate => {
    const dx = to[0] - from[0], dy = to[1] - from[1], length = Math.hypot(dx, dy) || 1;
    const spots = [.5, .28, .72].map(t => [from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t] as Coordinate);
    return spots.find(p => (Math.abs(p[0] - figure[0]) > 28 || Math.abs(p[1] - figure[1]) > 18)
      && [from, to].every(end => Math.hypot(p[0] - end[0], p[1] - end[1]) > 18))
      ?? [spots[0][0] - dy / length * 32, spots[0][1] + dx / length * 32];
  };
  let handles = $derived.by(() => {
    void camera;
    if (!map || !current) return [];
    const points = current.path.map(project), last = points.length - 1;
    const figure = current.label ? project(current.label) : halfway(points);
    return [
      ...points.map((at, index) => ({ key: `p${index}`, kind: index === 0 || index === last ? 'end' as const : 'bend' as const, index, at,
        text: index === 0 ? shortZone(current!.a) : index === last ? shortZone(current!.b) : '' })),
      ...points.slice(1).map((q, i) => ({ key: `n${i}`, kind: 'new' as const, index: i + 1, text: '',
        at: beside(points[i], q, figure) })),
    ];
  });

  function put(entry: ArrowEntry) {
    const id = borderId(entry.a, entry.b);
    layout = { ...layout, borders: [...layout.borders.filter(e => borderId(e.a, e.b) !== id), entry] };
    message = '';
  }
  function putZone(id: string, to: Coordinate) { layout = { ...layout, zones: moveZone(layout.zones, id, to) }; message = ''; }
  function choose(next: { border?: string; zone?: string }) { chosen = next.border; zone = next.zone ?? ''; }
  const remember = (before: MapLayout) => { history = [...history.slice(-199), before]; };
  function change(entry: ArrowEntry) { if (entry !== current) { remember(layout); put(entry); } }
  function undo() { const before = history.at(-1); if (before) { layout = before; history = history.slice(0, -1); message = ''; } }
  function useAutomatic() {
    remember(layout); message = '';
    layout = { zones: layout.zones.filter(e => e.zone !== zone), borders: layout.borders.filter(e => e !== saved) };
  }
  let placed = $derived(!!saved || layout.zones.some(e => e.zone === zone));

  let dragging = false;
  type Shift = (p: Coordinate) => Coordinate;
  function drag(event: PointerEvent, edit: (by: Shift) => void) {
    if (!map || dragging) return;
    dragging = true;
    const camera = map, before = layout;
    let moved = false;
    // The map stays still while an arrow is moved.
    camera.dragPan.disable(); camera.scrollZoom.disable();
    const move = (now: PointerEvent) => {
      if (now.pointerId !== event.pointerId) return;
      const dx = now.clientX - event.clientX, dy = now.clientY - event.clientY;
      if (!moved && Math.hypot(dx, dy) < 3) return;
      moved = true;
      edit(p => { const [x, y] = project(p); return unproject([x + dx, y + dy]); });
    };
    const stop = (now: PointerEvent) => {
      if (now.pointerId !== event.pointerId) return;
      removeEventListener('pointermove', move); removeEventListener('pointerup', stop); removeEventListener('pointercancel', stop);
      camera.dragPan.enable(); camera.scrollZoom.enable();
      if (moved && layout !== before) remember(before);
      dragging = false;
    };
    addEventListener('pointermove', move); addEventListener('pointerup', stop); addEventListener('pointercancel', stop);
  }
  function dragArrow(event: PointerEvent, edit: (entry: ArrowEntry, by: Shift) => ArrowEntry) {
    const start = current;
    if (start) drag(event, by => put(edit(start, by)));
  }
  /** The place on the map that a tag or figure is centred on. */
  function middleOf(element: Element): Coordinate {
    const at = element.getBoundingClientRect(), box = area.querySelector('.map')!.getBoundingClientRect();
    return unproject([at.left + at.width / 2 - box.left, at.top + at.height / 2 - box.top]);
  }
  /** Before the map sees the press: take hold of a handle, a figure or a line. */
  function press(event: PointerEvent) {
    if (event.button !== 0 || dragging || !map || !(event.target instanceof Element)) return;
    const handle = handles.find(h => h.key === (event.target as Element).closest<HTMLElement>('[data-handle]')?.dataset.handle);
    if (handle) {
      const { kind, index } = handle, from = unproject(handle.at);
      return dragArrow(event, (entry, by) => kind === 'new' ? addPoint(entry, index, by(from)) : movePoint(entry, index, by(from)));
    }
    const tag = event.target.closest<HTMLElement>('.zone-marker');
    if (tag) {
      const from = middleOf(tag), id = tag.dataset.zone!;
      choose({ zone: id });
      return drag(event, by => putZone(id, by(from)));
    }
    const figure = event.target.closest<HTMLElement>('.flow-marker');
    if (figure) {
      const from = middleOf(figure);
      choose({ border: figure.dataset.border });
      return dragArrow(event, (entry, by) => moveLabel(entry, by(from)));
    }
    if (!event.target.closest('.maplibregl-canvas-container')) return;
    const box = area.querySelector('.map')!.getBoundingClientRect();
    const x = event.clientX - box.left, y = event.clientY - box.top;
    const near = (r: number) => map!.queryRenderedFeatures([[x - r, y - r], [x + r, y + r]], { layers: ['flows-outline', 'flow-heads'] }).map(hit => String(hit.properties.id));
    // The nearest line, with some margin for a thin one.
    const hits = [0, 3, 7].map(near).find(ids => ids.length);
    if (!hits) return;
    // Where arrows cross, the chosen one stays in hand.
    if (!chosen || !hits.includes(chosen)) choose({ border: hits[0] });
    dragArrow(event, moveArrow);
  }
  function dropBend(index: number) { if (saved) change(removePoint(saved, index)); }
  async function handleKey(event: KeyboardEvent, handle: typeof handles[number]) {
    if (dragging) return;
    if (event.key === 'Delete' || event.key === 'Backspace') { event.preventDefault(); if (handle.kind === 'bend') dropBend(handle.index); return; }
    const to = nudge(event, handle.at);
    if (!to || !current) return;
    if (handle.kind !== 'new') return change(movePoint(current, handle.index, to));
    change(addPoint(current, handle.index, to));
    // The next press moves the new bend instead of adding another.
    await tick();
    area.querySelector<HTMLElement>(`[data-handle=p${handle.index}]`)?.focus();
  }
  /** One pixel per arrow key, ten with Shift. */
  function nudge(event: KeyboardEvent, [x, y]: Coordinate): Coordinate|undefined {
    const step = ({ ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] } as Record<string, Coordinate>)[event.key];
    if (!step || !map) return;
    event.preventDefault(); event.stopPropagation();
    const size = event.shiftKey ? 10 : 1;
    return unproject([x + step[0] * size, y + step[1] * size]);
  }
  /** Arrow keys on a focused tag or figure, before the map pans with them. */
  function markerKey(event: KeyboardEvent) {
    const marker = (event.target as Element).closest<HTMLElement>('.zone-marker, .flow-marker');
    if (!marker || !map || dragging) return;
    const to = nudge(event, project(middleOf(marker)));
    if (!to) return;
    choose(marker.dataset);
    if (zone) { remember(layout); putZone(zone, to); }
    else if (current) change(moveLabel(current, to));
  }
  function keys(event: KeyboardEvent) {
    if (dragging) return;
    if (event.key === 'Escape') { choose({}); return; }
    if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey) return;
    if (event.key === 's') { event.preventDefault(); void save(); }
    if (event.key === 'z') { event.preventDefault(); undo(); }
  }

  async function load() {
    try {
      const response = await fetch('/api/layout'), result = await response.json();
      if (!response.ok) throw new Error(result.error);
      layout = JSON.parse(result.text);
      // Compared with what a save would write, not with how the file is spaced.
      base = formatLayout(layout); original = result.text;
      zones = result.zones.filter((z: ZoneAnchor) => isGeometryZone(z.id)).sort((x: ZoneAnchor, y: ZoneAnchor) => shortZone(x.id).localeCompare(shortZone(y.id)));
      const known = new Set(zones.map(z => z.id)), found = new Map<string, Border>();
      for (const link of result.borders) {
        const [a, b] = [geometryZone(link.a), geometryZone(link.b)].sort();
        if (known.has(a) && known.has(b)) found.set(borderId(a, b), { id: borderId(a, b), a, b });
      }
      borders = [...found.values()].sort((x, y) => name(x).localeCompare(name(y)));
    } catch (error) { failed = true; message = `Could not read the arrows. ${error instanceof Error ? error.message : ''}`; }
  }
  let original = '';
  async function save() {
    if (!unsaved || saving) return;
    saving = true; message = '';
    const sent = layout;
    try {
      const response = await fetch('/api/layout', { method: 'PUT', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ base: original, layout: sent }) });
      const result = await response.json();
      if (!response.ok) throw new Error(result.error);
      original = base = result.text; failed = false; message = 'Saved to flow-arrows.json.';
    } catch (error) { failed = true; message = error instanceof Error ? error.message : 'Not saved.'; }
    saving = false;
  }
  function ready(next: GLMap) { map = next; next.boxZoom.disable(); next.on('move', () => camera++); next.on('resize', () => camera++); }
  const anchorPoint = (id: string) => { const z = zones.find(item => item.id === id); return z && [z.longitude, z.latitude]; };
  /** From the list, which also reaches what is hidden at this zoom. */
  function find(value: string) {
    const [kind, id] = value.split(':');
    choose({ [kind]: id });
    const place = kind === 'zone' ? layout.zones.find(e => e.zone === id)?.at ?? anchorPoint(id) : current?.path[0];
    if (map && place) {
      const [x, y] = project(place), { clientWidth, clientHeight } = map.getContainer();
      if (x < 40 || y < 40 || x > clientWidth - 40 || y > clientHeight - 40) map.jumpTo({ center: place as Coordinate });
    }
  }
  onMount(() => { void load(); return watchTheme(next => system = next); });
</script>

<svelte:window onkeydown={keys} onbeforeunload={event => { if (unsaved) event.preventDefault(); }}/>
<main class="dashboard live editor" data-theme={theme.dark ? 'dark' : 'light'}>
  <header>
    <h1>Map layout</h1>
    <label>Edit <select value={zone ? `zone:${zone}` : chosen ? `border:${chosen}` : ''} onchange={event => find(event.currentTarget.value)}>
      <option value="">nothing chosen</option>
      <optgroup label="Zone names">{#each zones as z (z.id)}<option value={`zone:${z.id}`}>{shortZone(z.id)}</option>{/each}</optgroup>
      <optgroup label="Arrows">{#each borders as b (b.id)}<option value={`border:${b.id}`}>{name(b)}</option>{/each}</optgroup>
    </select></label>
    <ThemeButton dark={theme.dark} onchoose={chosen => mode = chosen}/>
    <button type="button" aria-pressed={reversed} onclick={() => reversed = !reversed}>Reverse flows</button>
    <button type="button" disabled={!saved?.label} onclick={() => change(centreLabel(saved!))}>Centre the figure</button>
    <button type="button" disabled={!placed} onclick={useAutomatic}>Use automatic place</button>
    <span class="space"></span>
    <button type="button" disabled={!history.length} onclick={undo}>Undo</button>
    <button type="button" class="save" disabled={!unsaved || saving} onclick={save}>Save</button>
  </header>
  <p class={['hint', failed && message && 'error']} role="status">{message || (unsaved ? 'Unsaved changes. ' : '') + (zone ? 'Drag the tag to move the name and price. Esc deselects.' : chosen
    ? 'Drag the line to move the whole arrow, a round handle to move that point, + to add a bend, or the figure. Double-click a bend to remove it. Esc deselects.'
    : 'Drag an arrow, a figure or a zone name to move it. Click an arrow to bend it. Prices and flows are invented.')}</p>
  <div class="area" role="presentation" bind:this={area} onpointerdowncapture={press} onkeydowncapture={markerKey}>
    <EnergyMap live allFlows {theme} {snapshot} selected={zone} selectedSeries={chosen} onSelect={() => {}} onSelectBorder={id => choose({ border: id })}
      colorFor={scale.color} showPrice showFlow {layout} onMap={ready}>
      {#snippet overlay()}
        {#each handles as h (h.key)}
          <button type="button" class={['handle', h.kind]} data-handle={h.key} style:left={`${h.at[0]}px`} style:top={`${h.at[1]}px`}
            aria-label={h.kind === 'new' ? 'Add a bend' : h.kind === 'bend' ? `Bend ${h.index}` : `End in ${h.text}`}
            ondblclick={() => { if (h.kind === 'bend') dropBend(h.index); }} onkeydown={event => handleKey(event, h)}>{h.kind === 'new' ? '+' : ''}{#if h.text}<span>{h.text}</span>{/if}</button>
        {/each}
      {/snippet}
    </EnergyMap>
  </div>
</main>

<style>
  .editor { max-width:none; height:100vh; padding:8px 12px; display:flex; flex-direction:column; gap:6px; }
  header { display:flex; flex-wrap:wrap; align-items:center; gap:8px; }
  h1 { margin:0 8px 0 0; font-size:18px; }
  .space { flex:1; }
  .hint { margin:0; font-size:13px; min-height:1.4em; }
  .editor .save:not(:disabled) { background:#0f7a6c; border-color:#0f7a6c; color:#fff; }
  .area { flex:1; min-height:0; --overview-map-height:100%; }
  .area :global(.flow-marker), .area :global(.zone-marker.live-marker) { cursor:move; touch-action:none; }
  .editor .handle { position:absolute; z-index:5; width:16px; height:16px; min-width:0; min-height:0; padding:0; transform:translate(-50%,-50%);
    border:2px solid #14202b; border-radius:50%; background:#ffd84d; color:#14202b; cursor:grab; touch-action:none; font:700 12px/1 system-ui; }
  .editor .handle::before { content:''; position:absolute; inset:-6px; border-radius:50%; }
  .editor .handle.new { z-index:4; width:14px; height:14px; border-width:1px; background:#fff; line-height:10px; }
  .handle span { position:absolute; left:50%; bottom:calc(100% + 3px); transform:translateX(-50%); padding:1px 4px; border-radius:3px; background:#ffd84d; font-size:11px; white-space:nowrap; pointer-events:none; }
</style>
