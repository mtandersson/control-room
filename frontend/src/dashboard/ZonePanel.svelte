<script lang="ts">
  import MapDetailPanel from './MapDetailPanel.svelte';
  import CapacityShareBar from './CapacityShareBar.svelte';
  import DayPrices from './DayPrices.svelte';
  import FrequencyChip from './FrequencyChip.svelte';
  import NetLine from './NetLine.svelte';
  import ProductionBars from './ProductionBars.svelte';
  import ZoneBalance from './ZoneBalance.svelte';
  import { gridArea, shortZone } from './price-scale';
  import { connectionCapacity, connectionMagnitude } from './connection-capacity';
  import type { PriceScale } from './price-scale';
  import type { Theme } from './theme';
  import { formatValue } from './model';
  import { provider, rounded } from './live-text';
  import type { LiveData } from './live-data.svelte';
  let { data, scale, theme, onClose, onArea }: { data: LiveData; scale: PriceScale; theme: Theme; onClose: () => void; onArea: () => void } = $props();
</script>

<MapDetailPanel variant="zone-panel" label={`${data.zoneLabel} details`} title={data.zoneLabel} {onClose}>
  <p class="now">{data.zonePrice === null ? '—' : formatValue(Math.round(data.zonePrice))} <span>€/MWh {data.when === null ? 'now' : 'then'}</span></p>
  <DayPrices readings={data.dayReadings} at={data.drawnAt} past={data.when !== null} loading={data.loading} colorFor={scale.color} ink={theme} {provider}/>
  <h3>{data.when === null ? 'Connections now' : 'Connections then'} <span>MW · share of capacity</span></h3>
  {#if data.zoneFlows.length}
    <div class="connection-scale" title="Each side is 100% of the comparable maximum in that direction"><span class="capacity-legend" aria-hidden="true"><span>Import</span><span>0</span><span>Export</span></span><span class="sr-only">Capacity scale: imports left, zero in the middle, exports right; each side is 100% of the comparable maximum.</span></div>
  {/if}
  <ul class="connections">{#each data.zoneFlows as b (b.id)}
    {const flow = $derived(b.rawFlowMw ?? b.flow.value)}
    {const bar = $derived(connectionCapacity(data.zoneId, b.a, b.b, flow, b.capacity?.share))}
    <li><span>{bar.fromTo} <strong>{shortZone(b.a === data.zoneId ? b.b : b.a)}</strong></span><strong class="mw">{connectionMagnitude(flow)}</strong>
      <CapacityShareBar direction={bar.direction} width={bar.width}/>
      <span class={['share', bar.level]} title={b.capacity && b.capacity.share === undefined ? `Trading limit ${rounded(b.capacity.mw)} MW: not comparable with the flow` : undefined}>{bar.share === undefined ? '–' : `${bar.share} %`}{#if bar.level !== 'normal'} <span aria-hidden="true">!</span><span class="sr-only"> {bar.level === 'warn' ? 'High capacity share' : 'Near or above capacity'}</span>{/if}</span></li>
  {:else}<li>No measured connections.</li>{/each}</ul>
  <NetLine {data}/>
  {#if data.when === null}
    <ZoneBalance now={data.now} flowStale={data.connections.some(b => b.flow_status === 'stale')} zone={data.zoneId} production={data.production} usual={data.usual} flows={data.flowSeries} error={data.productionError || data.europeError}/>
    <ProductionBars production={data.production} usual={data.usual} error={data.productionError}/>
  {:else}<p class="notice">Energy balance, production and grid frequency are shown for the present only.</p>{/if}
  <div class="panel-foot">{#if data.when === null && gridArea(data.zoneId)}<FrequencyChip frequency={data.frequency} area={gridArea(data.zoneId)!}/>{/if}<button type="button" class="plain-link" onclick={onArea}>All about {shortZone(data.zoneId)} →</button></div>
</MapDetailPanel>

<style>
  .now { font-size: 34px; font-weight: 800; margin: 2px 0; }
  .now span { font-size: 14px; font-weight: 500; color: var(--muted); }
  h3 { display: flex; justify-content: space-between; align-items: baseline; font-size: 13px; margin: 12px 0 4px; }
  h3 span { font-size: 11px; font-weight: 400; color: var(--muted); }
  .connections { list-style: none; margin: 0; padding: 0; }
  .connections li, .connection-scale { margin: 0; display: grid; grid-template-columns: 84px 52px minmax(0,1fr) 58px; gap: 8px; align-items: center; font-variant-numeric: tabular-nums; }
  .connections li { padding: 4px 0; border-top: 1px solid var(--line); font-size: 12px; }
  .capacity-legend { grid-column: 3; position: relative; display: flex; justify-content: space-between; font-size: 10px; color: var(--muted); padding-bottom: 3px; }
  .capacity-legend span:nth-child(2) { position: absolute; left: 50%; transform: translateX(-50%); }
  .mw, .share { text-align: right; white-space: nowrap; }
  @media (max-width: 380px) { .connections li, .connection-scale { grid-template-columns: 68px 44px minmax(0,1fr) 58px; gap: 4px; } }
  .share.warn { color: var(--map-warn); font-weight: 700; }
  .share.full { color: var(--map-full); font-weight: 700; }
  .panel-foot { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: 8px; margin-top: 10px; padding-top: 8px; border-top: 1px solid var(--line); }
</style>
