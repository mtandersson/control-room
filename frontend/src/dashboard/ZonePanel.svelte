<script lang="ts">
  import DayPrices from './DayPrices.svelte';
  import FrequencyChip from './FrequencyChip.svelte';
  import NetLine from './NetLine.svelte';
  import ProductionBars from './ProductionBars.svelte';
  import ZoneBalance from './ZoneBalance.svelte';
  import { gridArea, loadLevel, shortZone } from './price-scale';
  import type { PriceScale } from './price-scale';
  import type { Theme } from './theme';
  import { formatValue } from './model';
  import { provider, rounded } from './live-text';
  import type { LiveData } from './live-data.svelte';
  let { data, scale, theme, onClose, onArea }: { data: LiveData; scale: PriceScale; theme: Theme; onClose: () => void; onArea: () => void } = $props();
  const sendsFrom = (b: { a: string; b: string; flow: { value: number|null } }) => (b.flow.value ?? 0) >= 0 ? b.a : b.b;
</script>

<aside class="zone-panel" aria-label={`${data.zoneLabel} details`}>
  <div class="panel-head"><h2 tabindex="-1">{data.zoneLabel}</h2><button type="button" aria-label="Close panel" onclick={onClose}>×</button></div>
  <p class="now">{data.zonePrice === null ? '—' : formatValue(Math.round(data.zonePrice))} <span>€/MWh {data.when === null ? 'now' : 'then'}</span></p>
  <DayPrices readings={data.dayReadings} at={data.drawnAt} past={data.when !== null} loading={data.loading} colorFor={scale.color} ink={theme} {provider}/>
  <h3>{data.when === null ? 'Connections now' : 'Connections then'} <span>MW · share of capacity</span></h3>
  <ul class="connections">{#each data.zoneFlows as b (b.id)}
    <li><span>{b.flow.value === 0 ? 'with' : sendsFrom(b) === data.zoneId ? 'to' : 'from'} <strong>{shortZone(b.a === data.zoneId ? b.b : b.a)}</strong></span><strong class="mw">{rounded(Math.abs(b.flow.value!))}</strong>
      <span class="track">{#if b.capacity?.share !== undefined}<i class={loadLevel(b.capacity.share)} style:width={`${Math.min(100, b.capacity.share)}%`}></i>{/if}</span>
      <span class={['share', loadLevel(b.capacity?.share)]} title={b.capacity && b.capacity.share === undefined ? `Trading limit ${rounded(b.capacity.mw)} MW: not comparable with the flow` : undefined}>{b.capacity?.share === undefined ? '–' : `${b.capacity.share} %`}</span></li>
  {:else}<li>No measured connections.</li>{/each}</ul>
  <NetLine {data}/>
  {#if data.when === null}
    <ZoneBalance now={data.now} flowStale={data.connections.some(b => b.flow_status === 'stale')} zone={data.zoneId} production={data.production} usual={data.usual} flows={data.flowSeries} error={data.productionError || data.europeError}/>
    <ProductionBars production={data.production} usual={data.usual} error={data.productionError}/>
  {:else}<p class="notice">Energy balance, production and grid frequency are shown for the present only.</p>{/if}
  <div class="panel-foot">{#if data.when === null && gridArea(data.zoneId)}<FrequencyChip frequency={data.frequency} area={gridArea(data.zoneId)!}/>{/if}<button type="button" class="plain-link" onclick={onArea}>All about {shortZone(data.zoneId)} →</button></div>
</aside>

<style>
  /* On a very large window the panel grows with the map's text. */
  .zone-panel { position: absolute; z-index: 6; right: 10px; top: 10px; bottom: 10px; width: 400px; max-width: calc(100% - 20px); overflow: auto; padding: 14px 18px; border-radius: 12px; background: var(--card); border: 1px solid var(--line); box-shadow: 0 6px 24px #0003; zoom: var(--s, 1); }
  .panel-head { display: flex; justify-content: space-between; align-items: center; gap: 8px; }
  .panel-head h2 { font-size: 22px; margin: 0; outline: 0; }
  .panel-head button { font-size: 20px; min-width: 40px; min-height: 40px; }
  .now { font-size: 34px; font-weight: 800; margin: 2px 0; }
  .now span { font-size: 14px; font-weight: 500; color: var(--muted); }
  .zone-panel h3 { display: flex; justify-content: space-between; align-items: baseline; font-size: 13px; margin: 12px 0 4px; }
  .zone-panel h3 span { font-size: 11px; font-weight: 400; color: var(--muted); }
  .connections { list-style: none; margin: 0; padding: 0; }
  .connections li { margin: 0; display: grid; grid-template-columns: 84px 52px minmax(0,1fr) 48px; gap: 8px; align-items: center; padding: 4px 0; border-top: 1px solid var(--line); font-size: 12px; font-variant-numeric: tabular-nums; }
  .mw, .share { text-align: right; }
  .track { height: 7px; border-radius: 4px; background: var(--track); overflow: hidden; }
  .track i { display: block; height: 7px; background: var(--accent); }
  .track i.warn { background: var(--map-warn); }
  .track i.full { background: var(--map-full); }
  .share.warn { color: var(--map-warn); font-weight: 700; }
  .share.full { color: var(--map-full); font-weight: 700; }
  .panel-foot { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: 8px; margin-top: 10px; padding-top: 8px; border-top: 1px solid var(--line); }
  @media (max-width: 680px) { .zone-panel { left: 0; right: 0; bottom: 0; top: 40%; width: auto; max-width: none; border-radius: 18px 18px 0 0; } }
</style>
