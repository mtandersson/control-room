<script lang="ts">
  import NetLine from './NetLine.svelte';
  import PriceChart from './PriceChart.svelte';
  import PriceTable from './PriceTable.svelte';
  import ProductionBars from './ProductionBars.svelte';
  import ZoneBalance from './ZoneBalance.svelte';
  import type { PriceScale } from './price-scale';
  import type { Theme } from './theme';
  import { formatInstant, formatValue } from './model';
  import { at, latest, priceSource, spotValuePerHour, suspectLatest } from './live-model';
  import { note, provider, readings, rounded } from './live-text';
  import type { LiveData } from './live-data.svelte';
  let { data, scale, theme, onSelect }: { data: LiveData; scale: PriceScale; theme: Theme; onSelect: (id: string) => void } = $props();
  let connections = $derived(data.snapshot?.borders.filter(b => !b.link && (b.a === data.zone || b.b === data.zone)) ?? []);
  let price = $derived(data.selected && at(data.selected.price, data.now));
</script>

<aside id="zone-details" class="panel inspector" aria-label="Selected zone details">
  <div class="section-header"><h2>{data.zone}</h2>
    <select aria-label="Select bidding zone" value={data.zoneId} onchange={e => onSelect(e.currentTarget.value)}>
      {#each data.anchors as anchor (anchor.id)}<option value={anchor.id}>{anchor.label}</option>{/each}
    </select>
  </div>
  {#if !data.snapshot}
    <p class="notice">{data.error || 'Loading observations…'}</p>
  {:else if data.abroad}
    {#if data.abroad.price}
      <div class="chart-head"><div><strong>{formatValue(data.abroad.price.value)}</strong> €/MWh</div></div>
      <p class="notice">{data.abroad.note ?? 'ENTSO-E'} · {formatInstant(data.abroad.price.start)}</p>
    {:else}
      <p class="notice">{data.abroad.status === 'pending' ? 'Price not read yet.' : 'No current price for this zone.'}</p>
    {/if}
    <p class="chart-scale">€/MWh {#each scale.bins as bin (bin.label)}<span class="key"><i style:background={bin.color}></i>{bin.label}</span>{/each}</p>
    {#if data.abroadSeries.length}
      <PriceChart readings={data.abroadSeries} from={data.abroadSeries[0].start} to={data.abroadSeries.at(-1)!.end} reference={new Date(data.now).toISOString()} referenceLabel="Now" colorFor={scale.color} ink={theme}/>
      <PriceTable readings={data.abroadSeries} from={data.abroadSeries[0].start} to={data.abroadSeries.at(-1)!.end} {provider}/>
    {/if}
    <h3>Physical flows · MW</h3>
    {#each data.abroadBorders as b (b.a + b.b)}
      <div class="connection">
        <span>{b.mw !== null && b.mw < 0 ? b.b + ' → ' + b.a : b.mw ? b.a + ' → ' + b.b : b.a + ' ↔ ' + b.b}</span>
        <strong>{b.mw !== null ? rounded(Math.abs(b.mw)) : '—'}{#if b.mw !== null && data.shareOf(b.a, b.b) != null}<em>{data.shareOf(b.a, b.b)} %</em>{/if}</strong>
        {#if b.at}<small>{provider(b.source)} · {formatInstant(b.at)}</small>{/if}
      </div>
    {:else}<p class="notice">No connections for this zone.</p>{/each}
  {:else}
    {#if data.selected && price}
      <div class="chart-head"><div><strong>{formatValue(price.value)}</strong> €/MWh</div></div>
      <p class="notice">{provider(priceSource(data.selected.price, price.start))} · {formatInstant(price.start)} {note(data.selected.price.status)}</p>
    {:else}
      <p class="notice">No current price for this zone.</p>
    {/if}
    <p class="chart-scale">€/MWh {#each scale.bins as bin (bin.label)}<span class="key"><i style:background={bin.color}></i>{bin.label}</span>{/each}</p>
    {#if data.selected?.price.points.length}
      <PriceChart readings={readings(data.selected.price, 'EUR/MWh')} from={data.selected.price.points[0].start} to={data.selected.price.points.at(-1)!.end} reference={new Date(data.now).toISOString()} referenceLabel="Now" colorFor={scale.color} ink={theme}/>
      <PriceTable readings={readings(data.selected.price, 'EUR/MWh')} from={data.selected.price.points[0].start} to={data.selected.price.points.at(-1)!.end} {provider}/>
    {/if}
    {#if data.selected && latest(data.selected.load)}
      <p class="notice">Consumption · {rounded(latest(data.selected.load)?.value)} MW · {formatInstant(latest(data.selected.load)!.start)} {note(data.selected.load.status)}</p>
    {/if}
    <h3>Physical flows · MW</h3>
    {#each connections as b (b.a + b.b)}
      <div class="connection">
        <span>{b.flow && b.flow.mw < 0 ? b.b + ' → ' + b.a : b.flow?.mw ? b.a + ' → ' + b.b : b.a + ' ↔ ' + b.b}</span>
        <strong>{b.flow ? rounded(Math.abs(b.flow.mw)) : '—'}{#if b.flow && data.shareOf(b.a, b.b) != null}<em>{data.shareOf(b.a, b.b)} %</em>{/if}</strong>
        {#if b.flow}
          <small>{provider(b.flow_source)} · {formatInstant(b.flow.at)}
            {b.flow_source?.endsWith('entsoe') ? '' : note((b.flow_source === 'fingrid' ? data.snapshot.fingrid_status : b.flow_source === 'energinet' ? data.snapshot.energinet_status : data.snapshot.flow_status) ?? 'unavailable')}</small>
        {/if}
      </div>
    {:else}<p class="notice">No monitored connections for this zone.</p>{/each}
  {/if}
  {#if data.snapshot}<NetLine {data}/>{/if}
</aside>
<section class="panel"><ZoneBalance zone={data.zoneId} production={data.production} flows={data.flowSeries} error={data.productionError || data.europeError}/></section>
<section class="panel"><ProductionBars production={data.production} error={data.productionError}/></section>
{#if !data.snapshot}
  {#if !data.error}<p role="status">Fetching from the sources…</p>{/if}
{:else}
  {#if data.selected}
  <div class="live-charts">
    <section class="panel"><h2>{data.zone} consumption since yesterday · MW</h2>
      {#if data.selected.load.points.length}<PriceChart readings={readings(data.selected.load, 'MW')} from={data.selected.load.points[0].start} to={data.selected.load.points.at(-1)!.end} reference={new Date(data.now).toISOString()} referenceLabel="Now" ink={theme}/>
        <PriceTable name="Consumption" unit="MW" readings={readings(data.selected.load, 'MW')} from={data.selected.load.points[0].start} to={data.selected.load.points.at(-1)!.end} {provider}/>{:else}<p class="notice">No consumption values.</p>{/if}
    </section>
  </div>
{/if}
<section class="panel" aria-labelledby="zones-title" hidden={!!data.abroad}>
  <h2 id="zones-title">Zones</h2>
  <div class="table-scroll"><table class="live-table"><thead><tr><th>Zone</th><th>Price now<small>EUR/MWh</small></th><th>Consumption<small>MW</small></th><th>Spot value of that load<small>EUR per hour</small></th></tr></thead>
    <tbody>{#each data.snapshot.zones as z (z.id)}
      <tr><th scope="row"><button type="button" class="plain-link" aria-pressed={data.zone === z.id} onclick={() => onSelect(z.id)}>{z.id}</button></th>
        <td>{formatValue(at(z.price, data.now)?.value)}<small>{note(z.price.status) || (at(z.price, data.now) ? provider(priceSource(z.price, at(z.price, data.now)!.start)) : '')}</small></td>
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
