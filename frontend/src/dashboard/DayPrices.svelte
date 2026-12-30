<script lang="ts">
  import PriceChart from './PriceChart.svelte';
  import PriceTable from './PriceTable.svelte';
  import type { Reading } from './model';
  import { dayStart, formatInstant, iso } from './model';
  /** One local day of prices: today, the published tomorrow or, with `past`, the
   * day around an earlier time. */
  let { readings, at, past, loading, colorFor, ink, provider }: { readings: Reading[]; at: number; past: boolean; loading: boolean; colorFor: (value: number) => string; ink: { axis: string; grid: string }; provider: (id: string) => string } = $props();
  let chosen = $state<0|1>(0);
  let day = $derived(past ? 0 : chosen);
  let from = $derived(dayStart(at, day));
  let to = $derived(dayStart(at, day + 1));
  let shown = $derived(readings.filter(r => Date.parse(r.start) >= from && Date.parse(r.start) < to));
  let end = $derived(Math.max(...shown.map(r => Date.parse(r.end))));
</script>
<div class="head">
  <h3>{past ? 'Price that day' : 'Price'} <span>same colours as the map</span></h3>
  {#if !past}<div class="days" role="group" aria-label="Day shown">
    <button type="button" aria-pressed={day === 0} onclick={() => chosen = 0}>Today</button>
    <button type="button" aria-pressed={day === 1} onclick={() => chosen = 1}>Tomorrow</button>
  </div>{/if}
</div>
{#if shown.length}
  <PriceChart readings={shown} from={iso(from)} to={iso(to)} reference={iso(at)} referenceLabel={past ? 'Shown' : 'Now'} {colorFor} {ink} height={150}/>
  {#if end < to}<p class="notice">No prices after {formatInstant(iso(end))}{past ? '.' : ' yet.'}</p>{/if}
  <PriceTable readings={shown} from={iso(from)} to={iso(to)} {provider}/>
{:else}<p class="notice">{past ? loading ? 'Loading…' : 'No prices kept for this day.' : !readings.length ? 'No prices to show for this zone.' : day === 0 ? 'No prices for today for this zone yet.' : 'No prices for tomorrow yet. They are set in the day-ahead auction and usually arrive in the early afternoon.'}</p>{/if}
<style>
  .head { display: flex; justify-content: space-between; align-items: center; gap: 8px; margin-top: 12px; }
  h3 { font-size: 13px; margin: 0; }
  h3 span { font-size: 11px; font-weight: 400; color: var(--muted); margin-left: 6px; }
  .days { display: flex; gap: 3px; }
  .days button { font-size: 12px; min-height: 32px; padding: 3px 10px; }
  .days button[aria-pressed=true] { background: #d8e8f5; color: #0b1521; }
</style>
