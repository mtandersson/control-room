<script lang="ts">
  import ColourLegend from './ColourLegend.svelte';
  import ZoneSelect from './ZoneSelect.svelte';
  import ScrollRegion from './ScrollRegion.svelte';
  import ConnectionTable from './ConnectionTable.svelte';
  import NetLine from './NetLine.svelte';
  import SeriesChart from './SeriesChart.svelte';
  import ProductionBars from './ProductionBars.svelte';
  import ZoneBalance from './ZoneBalance.svelte';
  import type { PriceScale } from './price-scale';
  import type { Theme } from './theme';
  import { formatInstant, formatValue } from './model';
  import { ENTSOE } from './europe-model';
  import { at, latest, spotValuePerHour } from './live-model';
  import { note, provider, readings, rounded } from './live-text';
  import type { LiveData } from './live-data.svelte';
  let { data, scale, theme, onSelect }: { data: LiveData; scale: PriceScale; theme: Theme; onSelect: (id: string) => void } = $props();
</script>

<aside id="zone-details" class="panel inspector" aria-label="Selected zone details">
  <div class="section-header"><h2>{data.zoneLabel}</h2>
    <ZoneSelect anchors={data.anchors} value={data.zoneId} label="Select bidding zone" {onSelect} maxWidth="75%" minWidth="0"/>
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
    <ColourLegend variant="area" bins={scale.bins}/>
    {#if data.series.length}
      <SeriesChart readings={data.series} from={data.series[0].start} to={data.series.at(-1)!.end} reference={new Date(data.now).toISOString()} referenceLabel="Now" colorFor={scale.color} ink={theme} {provider}/>
    {/if}
    {#if data.swedish && latest(data.swedish.load)}
      <p class="notice">Consumption · {rounded(latest(data.swedish.load)?.value)} MW · {formatInstant(latest(data.swedish.load)!.start)} {note(data.swedish.load.status)}</p>
    {/if}
    <h3 id="area-flows-title">Physical flows and transfer capacity</h3>
    {#if data.europe && data.connections.length}
      <div class="area-flows" aria-labelledby="area-flows-title" role="region">
        <ConnectionTable sortable borders={data.connections} generatedAt={data.europe.generated_at}/>
      </div>
    {:else}<p class="notice">No connections for this zone.</p>{/if}
    <NetLine {data}/>
  {/if}
</aside>
<section class="panel"><ZoneBalance now={data.now} flowStale={data.connections.some(b => b.flow_status === 'stale')} zone={data.zoneId} production={data.production} usual={data.usual} flows={data.flowSeries} error={data.productionError || data.europeError}/></section>
<section class="panel"><ProductionBars production={data.production} usual={data.usual} error={data.productionError}/></section>
{#if data.snapshot && data.swedish}
  <div class="live-charts">
    <section class="panel"><h2>{data.zoneLabel} consumption since yesterday · MW</h2>
      {#if data.swedish.load.points.length}<SeriesChart name="Consumption" unit="MW" readings={readings(data.swedish.load, 'MW')} from={data.swedish.load.points[0].start} to={data.swedish.load.points.at(-1)!.end} reference={new Date(data.now).toISOString()} referenceLabel="Now" ink={theme} {provider}/>{:else}<p class="notice">No consumption values.</p>{/if}
    </section>
  </div>
<section class="panel" aria-labelledby="zones-title">
  <h2 id="zones-title">Zones</h2>
  <ScrollRegion><table class="live-table"><thead><tr><th>Zone</th><th>Price now<small>EUR/MWh</small></th><th>Consumption<small>MW</small></th><th>Spot value of that load<small>EUR per hour</small></th></tr></thead>
    <tbody>{#each data.snapshot.zones as z (z.id)}
      <tr><th scope="row"><button type="button" class="plain-link" aria-pressed={data.zone === z.id} onclick={() => onSelect(z.id)}>{z.id}</button></th>
        <td>{formatValue(at(z.price, data.now)?.value)}<small>{note(z.price.status) || (at(z.price, data.now) ? provider(at(z.price, data.now)!.source ?? z.price.source) : '')}</small></td>
        <td>{rounded(latest(z.load)?.value)}<small>{note(z.load.status)} {latest(z.load) ? `at ${formatInstant(latest(z.load)!.start)}` : ''}</small></td>
        <td>{rounded(spotValuePerHour(z.price, z.load))}</td></tr>
    {/each}</tbody></table></ScrollRegion>
  <p class="notice">Spot value is wholesale price times consumption in the same quarter. It is not a household cost: taxes, grid fees and supplier margins are not included. Consumption is shown up to the last whole hour, because the source first gives newer quarters incomplete.</p>
</section>
{/if}

<style>
  .inspector { margin: 14px 0; }
  section { margin-bottom: 14px; }
  .live-charts { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(420px, 100%), 1fr)); gap: 14px; }
</style>
