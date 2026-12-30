<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import EnergyMap from './EnergyMap.svelte';
  import PriceChart from './PriceChart.svelte';
  import { DEMO_ANCHOR, QUARTER, direction, formatDay, formatInstant, formatClockRange, formatValue, getJson, historyLimit, iso, parseSelection, period, rangeFor } from './model';
  import type { Border, Snapshot, Series, Reading } from './model';
  import { zoneList, isGeometryZone, hasMarketInGeometry } from './geometry';
  import './dashboard.css';
  let { historyAvailable=false, openHistory }: {historyAvailable?:boolean;openHistory?:()=>void}=$props();

  let latest = $state(iso(Date.parse(DEMO_ANCHOR)));
  let at = $state(iso(Date.parse(DEMO_ANCHOR)));
  let zone = $state('SE4');
  let borderId = $state<string|null>(null);
  let borderRegistry = $state<{id:string;a:string;b:string}[]>([]);
  let initialized = $state(false);
  let snapshot = $state<Snapshot | null>(null);
  let demoZoneIds = $state<string[]>([]);
  // The API is the source of which zones are in the demo; the pinned geometry
  // retains every mapped region, even those with no fictional auction price.
  let registryKey='';
  const rememberRegistry = (data:Snapshot) => { const ids=data.zones.filter(z=>isGeometryZone(z.id)&&z.demo_price_available!==false).map(z=>z.id).sort(); const key=ids.join('|'); if(key!==registryKey) {registryKey=key;demoZoneIds=ids;} if(!borderRegistry.length)borderRegistry=data.borders.map(({id,a,b})=>({id,a,b})); };
  let selectablePrice = $derived(demoZoneIds.includes(zone)&&hasMarketInGeometry(zone));
  type ChartView = { series: string; rangeKey: string; points: Reading[] };
  let chartView = $state<ChartView | null>(null);
  let bootstrapSnapshot: Snapshot | null = null;
  let firstSnapshotRequest = true;
  const SNAPSHOT_DEBOUNCE_MS = 140;
  let snapshotError = $state('');
  let seriesError = $state('');
  let loading = $state(true);
  let seriesLoading = $state(true);
  let showPrice = $state(true);
  let showFlow = $state(true);
  let range = $state<'two-days' | 'week'>('two-days');
  let sortKey = $state<'name' | 'value'>('name');
  let copied = $state(false);
  let timestamp = $derived(Date.parse(at));
  let hasMatchingSnapshot = $derived(snapshot !== null && Date.parse(snapshot.at) === timestamp);
  let snapshotForSelection = $derived(hasMatchingSnapshot ? snapshot : null);
  let current = $derived(snapshotForSelection?.zones.find(z => z.id === zone));
  let chosenBorder = $derived(borderRegistry.find(b=>b.id===borderId));
  let currentBorder = $derived(snapshotForSelection?.borders.find(b=>b.id===borderId));
  let selectedGeometry = $derived(zoneList.find(item => item.id === zone));
  let borders = $derived((snapshotForSelection?.borders ?? []).filter(b => b.a === zone || b.b === zone));
  let listedZones = $derived([...(snapshotForSelection?.zones ?? [])].sort((a,b) => sortKey === 'name' ? a.id.localeCompare(b.id) : a.price.value == null ? b.price.value == null ? a.id.localeCompare(b.id) : 1 : b.price.value == null ? -1 : b.price.value-a.price.value));
  // A primitive day-window key stays equal when the selected quarter changes
  // inside the same local day. Do not fetch or rebuild the unchanged chart.
  let intervalKey = $derived(rangeFor(at, range).join('|'));
  let requestedSeries = $derived(chosenBorder?`flow:${chosenBorder.id}`:`price:${zone}`);
  let renderedChart = $derived(chartView&&chartView.series.split(':')[0]===requestedSeries.split(':')[0]?chartView:null);
  let renderedInterval = $derived((renderedChart?.rangeKey ?? intervalKey).split('|'));
  let points = $derived(renderedChart?.points ?? []);
  let isLatest = $derived(at === latest);
  let selectableSeries = $derived(!!chosenBorder||selectablePrice);
  let chartMatchesSelection = $derived(chartView !== null && chartView.series === requestedSeries && chartView.rangeKey === intervalKey);
  let publishedThrough = $derived(points.filter(p => p.value !== null).reduce<number | null>((max, p) => Math.max(max ?? -Infinity, Date.parse(p.end)), null));

  function restoreUrl() {
    const selection = parseSelection(window.location.search, latest,isGeometryZone);
    zone = selection.zone; at = selection.at;
    const requestedBorder=new URLSearchParams(window.location.search).get('border');
    borderId=null; if(requestedBorder)selectBorder(requestedBorder);
  }
  function selectTime(value:number) { if (Number.isFinite(value)) at = iso(Math.max(historyLimit(latest), Math.min(Date.parse(latest), Math.floor(value/QUARTER)*QUARTER))); }
  function selectZone(id: string) { if (isGeometryZone(id)) { zone = id; borderId=null; } }
  function selectBorder(id:string) { const border=borderRegistry.find(b=>b.id===id); if(!border)return; borderId=border.id;if(zone!==border.a&&zone!==border.b)zone=border.a; }
  async function copyLink() {
    try { await navigator.clipboard.writeText(window.location.href); copied = true; setTimeout(() => { copied = false; }, 2500); }
    catch { copied = false; }
  }
  onMount(() => {
    const controller = new AbortController();
    getJson<Snapshot>('/api/v1/snapshot', {}, controller.signal).then(result => {
      if (result.mode !== 'demo') throw new Error('Unexpected snapshot mode.');
      latest = iso(Date.parse(result.at)); rememberRegistry(result); bootstrapSnapshot = result; restoreUrl(); initialized = true;
    }).catch(() => { if (!controller.signal.aborted) { restoreUrl(); initialized = true; } });
    window.addEventListener('popstate', restoreUrl);
    return () => { controller.abort(); window.removeEventListener('popstate', restoreUrl); };
  });
  $effect(() => {
    if (!initialized) return;
    const requested = at;
    const controller = new AbortController();
    const bootstrap = bootstrapSnapshot;
    bootstrapSnapshot = null;
    if (bootstrap && Date.parse(bootstrap.at) === Date.parse(requested)) {
      snapshot = bootstrap; loading = false; snapshotError = ''; firstSnapshotRequest = false;
      return;
    }
    loading = true; snapshotError = ''; snapshot = null;
    const delay = firstSnapshotRequest ? 0 : SNAPSHOT_DEBOUNCE_MS;
    firstSnapshotRequest = false;
    // Rapid timeline input cancels queued or in-flight snapshots. Never present
    // a previous interval as the selected observation while waiting.
    const timer = setTimeout(() => {
      getJson<Snapshot>('/api/v1/snapshot', { at: requested }, controller.signal).then(result => {
        if (controller.signal.aborted || at !== requested) return;
        if (result.mode !== 'demo' || Date.parse(result.at) !== Date.parse(requested)) throw new Error('Snapshot did not match selected interval.');
        rememberRegistry(result);
        snapshot = result;
      }).catch((failure:unknown) => { if (!controller.signal.aborted && at === requested) snapshotError = failure instanceof Error ? failure.message : 'Data unavailable.'; })
        .finally(() => { if (!controller.signal.aborted && at === requested) loading = false; });
    }, delay);
    return () => { clearTimeout(timer); controller.abort(); };
  });
  $effect(() => {
    if (!initialized) return;
    const series = requestedSeries;
    const key = intervalKey;
    const [from,to] = key.split('|');
    if (!selectableSeries) { chartView = null; seriesLoading = false; seriesError = "No demo price series for this zone."; return; }
    const controller = new AbortController();
    // Keep an already rendered series while a different window is loading;
    // the UI labels this as a previous result and preserves its own axes.
    seriesLoading = true; seriesError = '';
    const prior=untrack(()=>chartView);if(prior&&prior.series.split(':')[0]!==series.split(':')[0])chartView=null;
    const stillCurrent = () => !controller.signal.aborted && requestedSeries === series && intervalKey === key;
    getJson<Series>('/api/v1/series', { series_id: series, from, to }, controller.signal).then(result => {
      if (!stillCurrent()) return;
      if (result.mode !== 'demo' || result.series_id !== series || result.points.some(p=>p.unit!==(series.startsWith('flow:')?'MW':'EUR/MWh'))) throw new Error('Series did not match selected view.');
      chartView = {series,rangeKey:key,points:result.points};
    }).catch((failure: unknown) => { if (stillCurrent()) seriesError = failure instanceof Error ? failure.message : 'Selected series unavailable.'; })
      .finally(() => { if (stillCurrent()) seriesLoading = false; });
    return () => controller.abort();
  });
  $effect(() => {
    if (!initialized) return;
    const url = new URL(window.location.href);
    url.searchParams.set('zone', zone);
    if(borderId)url.searchParams.set('border',borderId);else url.searchParams.delete('border');
    if (at === latest) url.searchParams.delete('at'); else url.searchParams.set('at', at);
    window.history.replaceState(null, '', url);
  });
  function magnitude(border: Border) { return formatValue(border.flow.value == null ? null : Math.abs(border.flow.value)); }
</script>

<main class="dashboard">
  <header class="topbar">
    <div class="brand"><div class="brand-mark" aria-hidden="true">∿</div><div><h1>CONTROL<span> ROOM</span></h1><p>European electricity markets</p></div></div>
    <div class="top-meta">{#if historyAvailable}<button type="button" onclick={openHistory}>Historical observations</button>{/if}<span class="demo-chip">DEMO · SYNTHETIC DATA</span><span class="mode-chip"><span class={["status-dot", isLatest && "live"]}></span>{isLatest ? 'Latest demo' : 'Historical replay'}</span></div>
  </header>
  <div class="intro"><div><p class="eyebrow">EUROPEAN MARKET OVERVIEW</p><h2>Energy in motion<span>.</span></h2><p>Explore wholesale prices and physical exchanges across bidding zones. All readings here are synthetic, not actual market data.</p></div><div class="time-card"><small>Selected delivery period · CET/CEST</small><strong>{formatDay(at)}</strong><span>{formatClockRange(at,iso(timestamp + QUARTER))}</span></div></div>
  <div class="metrics" aria-label="Selected zone overview">
    <article><span>ZONE · {zone}</span><strong>{current?.label ?? selectedGeometry?.label ?? zone}</strong><small>{selectablePrice ? "Synthetic comparison" : "No demo price"}</small></article>
    <article><span>DAY-AHEAD CLEARING PRICE</span><strong class="price">{hasMatchingSnapshot ? formatValue(current?.price.value) : '—'} <small>€/MWh</small></strong><small>{loading ? 'Loading interval' : current?.price.quality === 'missing' || !current ? 'Not available' : 'Synthetic wholesale price'}</small></article>
    <article><span>PHYSICAL BORDER SERIES</span><strong>{borders.filter(b => b.flow.value != null).length}<small> / {borders.length}</small></strong><small>Available adjacent demo series</small></article>
    <article><span>GENERATION / LOAD</span><strong>—</strong><small>Not available in pilot</small></article>
  </div>
  <div class="panels">
    <section class="panel main-panel" aria-labelledby="map-title">
      <div class="section-header"><div><p class="eyebrow">01 / GEOGRAPHY</p><h2 id="map-title">Bidding-zone map</h2></div><div class="toggle-list"><label><input type="checkbox" bind:checked={showPrice}> Prices</label><label><input type="checkbox" bind:checked={showFlow}> Physical flows</label></div></div>
      <EnergyMap snapshot={snapshotForSelection} selected={zone} initialRegion="europe" onSelect={selectZone} onSelectBorder={selectBorder} selectedSeries={borderId??undefined} {showPrice} {showFlow} />
      <div class="map-legend" aria-label="Map legend">
        <div><strong>PRICE · EUR/MWh</strong><div class="key-items"><span><i style="background:#5479d5"></i>&lt; 0</span><span><i style="background:#296b83"></i>0–25</span><span><i style="background:#2b918f"></i>&gt;25–75</span><span><i style="background:#a18c4b"></i>&gt;75–150</span><span><i style="background:#bc6848"></i>&gt;150</span><span><i style="background:#233240"></i>No data</span></div></div>
        <div><strong>PHYSICAL NET FLOW · MW</strong><div class="key-items"><span class="arrow-key">⟶ wider = more</span><span>● zero</span><span>┄ missing</span></div><p class="notice">Select a short boundary or separated-zone gap indicator, or its label, to inspect signed MW history. Indicators are schematic, not cable routes. Physical flows only, not scheduled exchanges. Use the pair table when nearby indicators overlap.</p></div>
      </div>
      <div class="timeline">
        <div class="section-header"><div><p class="eyebrow">02 / DELIVERY TIME</p><h3>{isLatest ? 'Latest demo interval' : 'Historical replay'}</h3></div><button type="button" class="primary" disabled={isLatest} onclick={() => at = latest}>Back to latest</button></div>
        <div class="time-controls"><button type="button" aria-label="Previous 15 minutes" disabled={timestamp <= historyLimit(latest)} onclick={() => selectTime(timestamp-QUARTER)}>−15m</button><input type="range" aria-label="Delivery interval" aria-valuetext={`${formatInstant(at)}`} min={historyLimit(latest)} max={Date.parse(latest)} step={QUARTER} value={timestamp} oninput={event => selectTime(Number(event.currentTarget.value))}><button type="button" aria-label="Next 15 minutes" disabled={isLatest} onclick={() => selectTime(timestamp+QUARTER)}>+15m</button></div>
        <div class="time-bounds"><span>{formatInstant(iso(historyLimit(latest)))}</span><span>{formatInstant(latest)}</span></div>
        <div class="time-actions"><span>UTC <time datetime={at}>{at}</time></span><button type="button" onclick={copyLink}>{copied ? 'Copied' : 'Copy view link'}</button></div>
      </div>
      {#if loading}<p role="status" class="notice">Loading selected interval…</p>{/if}
      {#if snapshotError}<p role="alert" class="error">{snapshotError} No readings shown for this interval.</p>{/if}
    </section>
    <aside class="panel inspector" aria-label={chosenBorder?"Selected physical flow inspector":"Selected zone inspector"}>
      {#if chosenBorder}
      <div class="section-header"><div><p class="eyebrow">03 / PHYSICAL FLOW</p><h2>{chosenBorder.a} ↔ {chosenBorder.b} · synthetic flow</h2></div><button type="button" onclick={()=>borderId=null}>Zone price</button></div>
      <div class="chart-head"><div><strong>{formatValue(currentBorder?.flow.value)}</strong><span> MW</span></div><small>{currentBorder?direction(currentBorder):'Unavailable'} · signed positive {chosenBorder.a} → {chosenBorder.b}</small></div>
      {:else}
      <div class="section-header"><div><p class="eyebrow">03 / MARKET PRICE</p><h2>{zone} · {selectablePrice?'day-ahead':'no demo price'}</h2></div><div class="zone-select"><label for="zone-select" class="sr-only">Select bidding zone</label><select id="zone-select" bind:value={zone} onchange={()=>borderId=null}><optgroup label="Synthetic price zones">{#each zoneList.filter(item=>demoZoneIds.includes(item.id)&&hasMarketInGeometry(item.id)) as item (item.id)}<option value={item.id}>{item.id} · {item.label}</option>{/each}</optgroup><optgroup label="No demo price">{#each zoneList.filter(item=>!demoZoneIds.includes(item.id)||!hasMarketInGeometry(item.id)) as item (item.id)}<option value={item.id}>{item.id} · {item.label}</option>{/each}</optgroup></select></div></div>
      <div class="chart-head"><div><strong>{formatValue(current?.price.value)}</strong><span> EUR/MWh</span></div><small>Delivery interval, not retail cost</small></div>
      {/if}
      <div class="range-buttons"><button type="button" aria-pressed={range === 'two-days'} onclick={() => range = 'two-days'}>{chosenBorder?'Day + next day (missing future)':'Day + next day'}</button><button type="button" aria-pressed={range === 'week'} onclick={() => range = 'week'}>6 days</button></div>
      {#if renderedChart&&!chartMatchesSelection}<p class="notice" role="status">Previous chart · {renderedChart.series} · {formatInstant(renderedInterval[0])} to {formatInstant(renderedInterval[1])}. {seriesLoading?'Loading the selected view…':'Selected view unavailable.'}</p>{/if}
      <PriceChart readings={points} from={renderedInterval[0]} to={renderedInterval[1]} reference={chosenBorder?at:latest} referenceLabel={chosenBorder?'Selected':'Demo now'}/>
      {#if seriesLoading}<p role="status" class="notice">Loading {chosenBorder?'physical flow':'price'} series…</p>{:else if seriesError}<p class="error" role="alert">{seriesError}</p>{:else if publishedThrough === null}<p class="notice">No synthetic {chosenBorder?'flow':'price'} in this window.</p>{:else}<p class="notice">{chosenBorder?'Synthetic flow readings':'Synthetic auction values'} available through {formatInstant(iso(publishedThrough))}. {chosenBorder?'Missing intervals remain blank; future flow is not predicted.':'Unpublished intervals remain blank; future auction results are not forecasts.'}</p>{/if}
      <details class="price-table"><summary>{chosenBorder?'Signed flow values':'Price values'}{renderedChart&&!chartMatchesSelection?` · previous ${renderedChart.series}`:''} · selectable table ({points.length})</summary><div class="table-scroll"><table><caption class="sr-only">{chosenBorder?'Physical flow':'Price'} intervals for {renderedChart?.series??requestedSeries}</caption><thead><tr><th>Local start</th><th>{chosenBorder?'Signed MW':'EUR/MWh'}</th><th>Quality</th></tr></thead><tbody>{#each points as point (point.start)}<tr><th scope="row">{formatInstant(point.start)}</th><td>{formatValue(point.value)}</td><td>{point.value === null ? 'Missing' : 'Synthetic'}</td></tr>{/each}</tbody></table></div></details>
      <hr>
      <div class="section-header"><div><p class="eyebrow">04 / EXCHANGES</p><h2>Adjacent physical flows</h2></div></div>
      <table class="border-table"><caption class="sr-only">Flows connected to {zone}</caption><thead><tr><th>Pair · Direction</th><th>Absolute MW</th></tr></thead><tbody>{#each borders as b (b.id)}<tr><th scope="row"><button type="button" class="plain-link" data-flow-choice={b.id} aria-pressed={borderId===b.id} onclick={()=>selectBorder(b.id)}>{b.a} / {b.b}</button><small>{direction(b)}</small><small>{period(b.flow)}</small></th><td>{magnitude(b)}<small>{b.flow.value === null ? 'Missing' : 'Synthetic'}</small></td></tr>{:else}<tr><td colspan="2">No adjacent flow readings.</td></tr>{/each}</tbody></table>
      <p class="notice">One signed net-flow observation per zone pair. Boundary and gap indicators are schematic; they do not represent individual power lines.</p>
      <hr><p class="eyebrow">05 / PROVENANCE</p><h2>Data status</h2><p class="notice">Source: synthetic demo. All observations are generated examples. No live market source, API credentials or forecast model are in use.</p>
    </aside>
  </div>
  <section class="panel zones-panel" aria-labelledby="zones-title"><div class="section-header"><div><p class="eyebrow">06 / DATA TABLE</p><h2 id="zones-title">European bidding zones</h2></div><label class="sort">Sort <select bind:value={sortKey} aria-label="Sort zone table"><option value="name">Zone</option><option value="value">Price high to low</option></select></label></div>
    <div class="table-scroll"><table><thead><tr><th>Zone</th><th>Price (EUR/MWh)</th><th>Delivery / quality</th></tr></thead><tbody>{#each listedZones as z (z.id)}<tr><th scope="row"><button type="button" class="plain-link" aria-pressed={z.id === zone} onclick={() => selectZone(z.id)}>{z.id} · {z.label}</button></th><td>{formatValue(z.price.value)}</td><td>{period(z.price)} · {z.price.value === null ? 'Missing' : 'Synthetic'}</td></tr>{:else}<tr><td colspan="3">No zone data for this interval.</td></tr>{/each}</tbody></table></div>
  </section>
  <section class="panel zones-panel" aria-labelledby="all-flows-title"><details><summary id="all-flows-title"><strong>All synthetic physical exchange values</strong> · {snapshotForSelection?.borders.length??0} border pairs</summary><p class="notice">One illustrative signed net flow per pair. Positive A→B, negative B→A. No measured line routing or actual market data.</p><div class="table-scroll"><table><thead><tr><th>Canonical pair</th><th>Signed MW</th><th>Direction</th><th>Interval</th></tr></thead><tbody>{#each snapshotForSelection?.borders??[] as border (border.id)}<tr><th scope="row"><button type="button" class="plain-link" data-flow-choice={border.id} aria-pressed={borderId===border.id} onclick={()=>selectBorder(border.id)}>{border.a} ↔ {border.b}</button></th><td>{formatValue(border.flow.value)}</td><td>{direction(border)}</td><td>{period(border.flow)}</td></tr>{/each}</tbody></table></div></details></section>
  <section class="panel zones-panel" aria-labelledby="geometry-title"><details><summary id="geometry-title"><strong>All 53 bidding-zone boundaries and coordinates</strong> · geometry registry</summary><p class="notice">Approximate WGS84 polygon bounds (west, south; east, north), not transmission routes or exact historical boundaries. The map includes all polygon rings and holes.</p><div class="table-scroll"><table><thead><tr><th>Zone / source ID</th><th>Geographic bounds</th><th>Demo data</th></tr></thead><tbody>{#each zoneList as item (item.id)}<tr><th scope="row"><button type="button" class="plain-link" aria-pressed={zone === item.id} onclick={() => selectZone(item.id)}>{item.id} · {item.label}</button><small> ({item.sourceId})</small></th><td>{item.bounds.map(value => value.toFixed(3)).join(', ')}</td><td>{demoZoneIds.includes(item.id)&&hasMarketInGeometry(item.id) ? 'Synthetic' : 'No demo price'}</td></tr>{/each}</tbody></table></div></details></section>
  <footer><span>CONTROL ROOM / Independent demonstration · Not affiliated with a transmission system operator. Informational only. Not for operational or safety-critical decisions.</span><span>Approximate zone boundaries: <a href="https://electricity-spot.com/data#the-boundaries-and-why-they-exist">Electricity Spot</a> and <a href="https://www.naturalearthdata.com/">Natural Earth</a> · <a href="https://creativecommons.org/licenses/by/4.0/">CC BY 4.0</a></span></footer>
</main>
