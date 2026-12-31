<script lang="ts">
  import { untrack } from 'svelte';
  import ChoiceGroup from './ChoiceGroup.svelte';
  import PriceChart from './PriceChart.svelte';
  import PriceTable from './PriceTable.svelte';
  import type { Reading } from './model';
  import { dayStart, formatDay, formatInstant, iso } from './model';
  import { shortZone } from './zone-display';
  /** One local day of prices: today, the published tomorrow or, with `past`, the
   * day around an earlier time. Retain the last confirmed chart while the map
   * reads a different hour; never treat an intermediate answer as that hour. */
  let { readings, zone, at, past, ready, loading, error, colorFor, ink, provider }: { readings: Reading[]; zone: string; at: number; past: boolean; ready: boolean; loading: boolean; error: string; colorFor: (value: number) => string; ink: { axis: string; grid: string }; provider: (id: string) => string } = $props();
  let chosen = $state<0|1>(0);
  let day = $derived(past ? 0 : chosen);
  let from = $derived(dayStart(at, day));
  let to = $derived(dayStart(at, day + 1));
  type Day = { zone: string; from: number; to: number; at: number; readings: Reading[]; colorFor: (value: number) => string };
  let confirmed = $state.raw<Day|null>(null);
  let requested = $derived({ zone, from, to, at, colorFor, readings: readings.filter(r => Date.parse(r.start) >= from && Date.parse(r.start) < to) });
  $effect(() => {
    const next = requested, available = ready, pending = loading;
    untrack(() => {
      if (available) confirmed = next.readings.length ? next : null;
      else if (!pending || confirmed?.zone !== next.zone) confirmed = null;
    });
  });
  // The immediate render of a confirmed answer does not wait for the effect.
  // During loading only a previously confirmed chart for this same zone may be
  // retained. Its own date, values and table remain paired together.
  let displayed = $derived(ready ? requested : loading && confirmed?.zone === zone ? confirmed : null);
  let retained = $derived(loading && !ready && !!displayed?.readings.length);
  let mark = $derived(displayed && retained && displayed.from !== from ? displayed.at : at);
  let markLabel = $derived(retained ? displayed?.from === from ? 'Requested' : 'Previous' : past ? 'Shown' : 'Now');
  let end = $derived(displayed ? Math.max(...displayed.readings.map(r => Date.parse(r.end))) : 0);
  let emptyMessage = $derived(error || (past ? 'No prices kept for this day.' : !readings.length ? 'No prices to show for this zone.' : day === 0 ? 'No prices for today for this zone yet.' : 'No prices for tomorrow yet. They are set in the day-ahead auction and usually arrive in the early afternoon.'));
</script>
<div class="head">
  <h3>{past ? 'Price that day' : 'Price'} <span>{retained ? 'previous map colours' : 'same colours as the map'}</span></h3>
  {#if !past}<ChoiceGroup variant="days" label="Day shown" choices={[{value:0,label:'Today'},{value:1,label:'Tomorrow'}]} value={day} onchoose={choice => chosen=choice}/>{/if}
</div>
<div class="day-prices" data-zone={zone} data-day={iso(from)} aria-label={`Day prices for ${shortZone(zone)}, ${formatDay(iso(from))}`}>
  <div class="chart-slot">
    {#if displayed?.readings.length}
      <div class={retained ? 'retained' : undefined} aria-hidden={retained ? 'true' : undefined} inert={retained}>
        <PriceChart readings={displayed.readings} from={iso(displayed.from)} to={iso(displayed.to)} reference={iso(mark)} referenceLabel={markLabel} colorFor={displayed.colorFor} {ink} height={150}/>
      </div>
    {/if}
    {#if loading && !ready}
      <div class="chart-overlay" role="status"><strong>Loading {shortZone(zone)} · {formatDay(iso(from))}</strong>
        {#if retained && displayed}<span>Previous prices: {formatDay(iso(displayed.from))}</span>{/if}
      </div>
    {:else if !displayed?.readings.length}
      <div class="chart-empty"><p class="notice">{emptyMessage}</p></div>
    {/if}
  </div>
  {#if displayed?.readings.length}
    <div class={retained ? 'retained' : undefined} aria-hidden={retained ? 'true' : undefined} inert={retained}>
      {#if end < displayed.to}<p class="notice">No prices after {formatInstant(iso(end))}{past ? '.' : ' yet.'}</p>{/if}
      <PriceTable readings={displayed.readings} from={iso(displayed.from)} to={iso(displayed.to)} {provider}/>
    </div>
  {/if}
</div>
<style>
  .head { display: flex; justify-content: space-between; align-items: center; gap: 8px; margin-top: 12px; min-height: 36px; }
  /* The live heading wraps beside Today/Tomorrow at narrow widths. Reserve
     its actual two-line height in history too, without adding another row. */
  @media (max-width: 400px) { .head { min-height: 38px; } }
  h3 { font-size: 13px; margin: 0; }
  h3 span { font-size: 11px; font-weight: 400; color: var(--muted); margin-left: 6px; }
  .chart-slot { position: relative; min-height: 150px; }
  .retained { opacity: .65; }
  .chart-overlay, .chart-empty { min-height: 150px; display: flex; flex-direction: column; justify-content: center; align-items: center; gap: 4px; padding: 8px; text-align: center; font-size: 12px; }
  .chart-overlay { position: absolute; inset: 0; justify-content: flex-start; background: color-mix(in srgb, var(--card) 28%, transparent); pointer-events: none; }
  .chart-overlay span { color: var(--muted); font-size: 11px; }
  /* A solid backing makes the status readable without hiding the old plot. */
  .chart-overlay strong, .chart-overlay span { background: var(--card); padding: 2px 6px; border-radius: 4px; }
</style>
