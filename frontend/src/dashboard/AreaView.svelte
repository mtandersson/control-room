<script lang="ts">
  import NetLine from './NetLine.svelte';
  import PriceChart from './PriceChart.svelte';
  import PriceTable from './PriceTable.svelte';
  import ProductionBars from './ProductionBars.svelte';
  import ZoneBalance from './ZoneBalance.svelte';
  import { shortZone } from './price-scale';
  import type { PriceScale } from './price-scale';
  import type { Theme } from './theme';
  import { formatInstant, formatValue } from './model';
  import { ENTSOE, shareOfMaximum } from './europe-model';
  import { at, latest, spotValuePerHour, suspectLatest } from './live-model';
  import { note, provider, readings, rounded } from './live-text';
  import type { LiveData } from './live-data.svelte';
  let { data, scale, theme, onSelect }: { data: LiveData; scale: PriceScale; theme: Theme; onSelect: (id: string) => void } = $props();
</script>

<aside id="zone-details" class="panel inspector" aria-label="Selected zone details">
  <div class="section-header"><h2>{data.zone}</h2>
    <select aria-label="Select bidding zone" value={data.zoneId} onchange={e => onSelect(e.currentTarget.value)}>
      {#each data.anchors as anchor (anchor.id)}<option value={anchor.id}>{anchor.label}</option>{/each}
    </select>
  </div>
  {#if !data.place}
    <p class="notice">{data.europeError || 'Loading observations…'}</p>
  {:else}
    {#if data.europeError && data.europe}<p role="alert" class="error">{data.europeError} Showing values fetched {formatInstant(data.europe.generated_at)}.</p>{/if}
    {#if data.place.price}
      <div class="chart-head"><div><strong>{formatValue(data.place.price.value)}</strong> €/MWh</div></div>
      <p class="notice">{data.place.note ?? provider(data.place.source ?? ENTSOE)} · {formatInstant(data.place.price.start)} {data.place.status === 'none' ? '' : note(data.place.status)}</p>
    {:else}
      <p class="notice">{data.place.status === 'pending' ? 'Price not read yet.' : 'No current price for this zone.'}</p>
    {/if}
    <p class="chart-scale">€/MWh {#each scale.bins as bin (bin.label)}<span class="key"><i style:background={bin.color}></i>{bin.label}</span>{/each}</p>
    {#if data.series.length}
      <PriceChart readings={data.series} from={data.series[0].start} to={data.series.at(-1)!.end} reference={new Date(data.now).toISOString()} referenceLabel="Now" colorFor={scale.color} ink={theme}/>
      <PriceTable readings={data.series} from={data.series[0].start} to={data.series.at(-1)!.end} {provider}/>
    {/if}
    {#if data.swedish && latest(data.swedish.load)}
      <p class="notice">Consumption · {rounded(latest(data.swedish.load)?.value)} MW · {formatInstant(latest(data.swedish.load)!.start)} {note(data.swedish.load.status)}</p>
    {/if}
    <h3>Physical flows · MW</h3>
    {#each data.connections as b (b.a + b.b)}
      <div class="connection">
        <span>{shortZone(b.flow && b.flow.mw < 0 ? b.b : b.a)} {b.flow?.mw ? '→' : '↔'} {shortZone(b.flow && b.flow.mw < 0 ? b.a : b.b)}</span>
        <strong>{b.flow ? rounded(Math.abs(b.flow.mw)) : '—'}{#if shareOfMaximum(b) != null}<em>{shareOfMaximum(b)} %</em>{/if}</strong>
        {#if b.flow}<small>{provider(b.flow.source ?? ENTSOE)} · {formatInstant(b.flow.at)} {b.flow_status === 'stale' ? note('stale') : ''}</small>{/if}
      </div>
    {:else}<p class="notice">No connections for this zone.</p>{/each}
    <NetLine {data}/>
  {/if}
</aside>
<section class="panel"><ZoneBalance now={data.now} flowStale={data.connections.some(b => b.flow_status === 'stale')} zone={data.zoneId} production={data.production} usual={data.usual} flows={data.flowSeries} error={data.productionError || data.europeError}/></section>
<section class="panel"><ProductionBars production={data.production} usual={data.usual} error={data.productionError}/></section>
{#if data.snapshot && data.swedish}
  <div class="live-charts">
    <section class="panel"><h2>{data.zone} consumption since yesterday · MW</h2>
      {#if data.swedish.load.points.length}<PriceChart readings={readings(data.swedish.load, 'MW')} from={data.swedish.load.points[0].start} to={data.swedish.load.points.at(-1)!.end} reference={new Date(data.now).toISOString()} referenceLabel="Now" ink={theme}/>
        <PriceTable name="Consumption" unit="MW" readings={readings(data.swedish.load, 'MW')} from={data.swedish.load.points[0].start} to={data.swedish.load.points.at(-1)!.end} {provider}/>{:else}<p class="notice">No consumption values.</p>{/if}
    </section>
  </div>
<section class="panel" aria-labelledby="zones-title">
  <h2 id="zones-title">Zones</h2>
  <div class="table-scroll"><table class="live-table"><thead><tr><th>Zone</th><th>Price now<small>EUR/MWh</small></th><th>Consumption<small>MW</small></th><th>Spot value of that load<small>EUR per hour</small></th></tr></thead>
    <tbody>{#each data.snapshot.zones as z (z.id)}
      <tr><th scope="row"><button type="button" class="plain-link" aria-pressed={data.zone === z.id} onclick={() => onSelect(z.id)}>{z.id}</button></th>
        <td>{formatValue(at(z.price, data.now)?.value)}<small>{note(z.price.status) || (at(z.price, data.now) ? provider(at(z.price, data.now)!.source ?? z.price.source) : '')}</small></td>
        <td>{rounded(latest(z.load)?.value)}<small>{note(z.load.status)} {latest(z.load) ? `at ${formatInstant(latest(z.load)!.start)}` : ''}</small>{#if suspectLatest(z.load)}<small class="warn">Sudden change in the newest values; likely to be revised.</small>{/if}</td>
        <td>{rounded(spotValuePerHour(z.price, z.load))}</td></tr>
    {/each}</tbody></table></div>
  <p class="notice">Spot value is wholesale price times consumption in the same quarter. It is not a household cost: taxes, grid fees and supplier margins are not included. The newest consumption quarters can still be revised.</p>
</section>
{/if}

<style>
  .inspector { margin: 14px 0; }
  .inspector select { min-width: 0; max-width: 75%; }
  .connection { display: grid; grid-template-columns: 1fr auto; padding: 10px 0; border-top: 1px solid var(--line); font-variant-numeric: tabular-nums; }
  .connection em { font-style: normal; font-weight: 500; color: var(--muted); margin-left: 8px; }
  .connection small { grid-column: 1 / -1; color: var(--muted); margin-top: 4px; }
  section { margin-bottom: 14px; }
  .live-charts { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(420px, 100%), 1fr)); gap: 14px; }
  .chart-scale { display: flex; flex-wrap: wrap; gap: 10px; font-size: 11px; color: var(--muted); margin: 8px 0 0; }
  .key { display: inline-flex; align-items: center; gap: 5px; }
  .key i { width: 18px; height: 10px; border-radius: 2px; }
</style>
