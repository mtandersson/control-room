<script lang="ts">
  import { dashboardData, reasonOf } from '../api/client';
  import { getTrend } from '../api/generated/sdk.gen';
  import type { Trend, ZoneAnchor } from '../api/generated/types.gen';
  import { oneOf, recall, remember } from './remember';
  import { onMount, untrack } from 'svelte';
  import PriceChart from './PriceChart.svelte';
  import { dayStart, formatValue, iso, zoneChoices } from './model';
  import { leftOut, perDay, perMonth } from './trend-model';
  import { fromNed, listed } from './live-power';
  import NedCredit from './NedCredit.svelte';
  import type { Row } from './trend-model';
  import { zoneDisplayName } from './zone-display';
  import type { Theme } from './theme';
  let { zone, anchors, theme, onSelect }: { zone: string; anchors: ZoneAnchor[]; theme: Theme; onSelect: (id: string) => void } = $props();
  let measure = $state<'price'|'load'>(recall('history.measure', 'price', oneOf('price', 'load')));
  let range = $state<30|90|'year'>(recall('history.range', 30, oneOf(30, 90, 'year')));
  $effect(() => { remember('history.measure', measure); remember('history.range', range); });
  let trend = $state<Trend|null>(null);
  let error = $state('');
  let attempt = $state(0);
  // An open page moves on to a new day and picks up new figures.
  let now = $state(Date.now());
  onMount(() => {
    const timer = setInterval(() => now = Date.now(), 3_600_000);
    return () => clearInterval(timer);
  });
  $effect(() => {
    const request = new AbortController(), asked = { zone };
    void attempt; void now;
    if (untrack(() => trend)?.zone !== zone) trend = null;
    error = '';
    // Without a key to the Grid API, a zone with two sources takes over a minute.
    dashboardData(request.signal, signal => getTrend({ query: asked, signal }), 180)
      .then(result => { if (result.mode !== 'private-live-trend') throw new Error('Unexpected mode.'); trend = result; })
      .catch(failure => { if (!request.signal.aborted) error = `The history is unavailable. ${reasonOf(failure)}`; });
    return () => request.abort();
  });
  let name = $derived(zoneDisplayName(zone));
  let series = $derived(trend?.[measure]);
  // The date in Central European time, which the days are counted in.
  const day = new Intl.DateTimeFormat('sv-SE', { timeZone: 'Europe/Stockholm' });
  let today = $derived(day.format(now));
  let rows = $derived(!series ? [] : range === 'year' ? perMonth(series.days, today) : perDay(series.days, today, range));
  const midnight = (date: string) => iso(dayStart(Date.parse(`${date}T12:00:00Z`)));
  let readings = $derived(rows.flatMap(r => r.value === null ? [] : [{ start: midnight(r.first), end: midnight(r.after), value: r.value, unit: '', source: '', quality: 'reported' }]));
  let unit = $derived(measure === 'price' ? '€/MWh' : 'MW');
  const figure = (value: number|null) => value === null ? '–' : formatValue(measure === 'price' ? Math.round(value * 10) / 10 : Math.round(value));
  let short = $derived(series && rows.length ? leftOut(series.days, rows[0].first, rows.at(-1)!.after) : []);
  const noteFor = (r: Row) => r.value === null ? 'No value' : [
    r.partial && (range === 'year' ? 'Not the whole month' : 'Part of the day'),
    r.missing.length && `${range === 'year' ? 'Days without' : 'Without'} ${listed(r.missing)}`,
  ].filter(Boolean).join('. ');
</script>
<section class="panel" aria-labelledby="trend-title">
  <h2 id="trend-title">Price and consumption · {name}</h2>
  <div class="choices">
    <select aria-label="Select zone for price and consumption" value={zone} onchange={e => onSelect(e.currentTarget.value)}>
      {#each zoneChoices(anchors) as anchor (anchor.id)}<option value={anchor.id}>{anchor.label}</option>{/each}
    </select>
    <div class="group" role="group" aria-label="Price or consumption">
      <button type="button" aria-pressed={measure === 'price'} onclick={() => measure = 'price'}>Price</button>
      <button type="button" aria-pressed={measure === 'load'} onclick={() => measure = 'load'}>Consumption</button>
    </div>
    <div class="group" role="group" aria-label="How far back">
      <button type="button" aria-pressed={range === 30} onclick={() => range = 30}>30 days</button>
      <button type="button" aria-pressed={range === 90} onclick={() => range = 90}>90 days</button>
      <button type="button" aria-pressed={range === 'year'} onclick={() => range = 'year'}>Months</button>
    </div>
  </div>
  {#if error || series?.status === 'unavailable'}
    <p class="error" role="alert">{error || 'There are no figures for this zone, or the source did not answer. It is asked again after five minutes at the earliest.'} <button type="button" onclick={() => attempt++}>Try again</button></p>
  {:else if !series}
    <p role="status">Reading a year of values… The first time can take a minute or two.</p>
  {:else if !readings.length}
    <p class="notice">There are no values for {name} in this period.</p>
  {:else}
    <h3>Average per {range === 'year' ? 'month' : 'day'}, {unit}</h3>
    <PriceChart {readings} from={midnight(rows[0].first)} to={midnight(rows.at(-1)!.after)} reference="" colorFor={() => theme.axis} ink={theme} dates/>
    {#each short as s (s.who)}<p class="notice short">Incomplete on {s.days} {s.days === 1 ? 'day' : 'days'}, the latest {s.last}: without {s.who}. Those figures are too low to compare with complete ones.</p>{/each}
    <details><summary>Values as a table</summary>
      <!-- svelte-ignore a11y_no_noninteractive_tabindex (a scroll area must be reachable by keyboard) -->
      <div class="table-scroll" role="region" aria-label="History values" tabindex="0"><table>
        <thead><tr><th scope="col">{range === 'year' ? 'Month' : 'Day'}</th><th scope="col">Average, {unit}</th><th scope="col">Lowest</th><th scope="col">Highest</th><th scope="col">Note</th></tr></thead>
        <tbody>{#each [...rows].reverse() as r (r.id)}<tr><th scope="row">{r.id}</th><td>{figure(r.value)}</td><td>{figure(r.min)}</td><td>{figure(r.max)}</td><td>{noteFor(r)}</td></tr>{/each}</tbody>
      </table></div>
    </details>
    <p class="notice">
      Days are Central European time. {measure === 'price' ? 'Day-ahead auction price; the lowest and highest are single delivery intervals.' : 'Actual total load, up to the last whole hour; the newest values can still be revised.'}
      An average covers only the values there are.
      {#if series.status === 'stale'}<span class="warn">The last refresh failed; showing earlier figures.</span>{/if}
      {#if series.note}{series.note}{/if}
      {#each series.sources as credit, i (credit.attribution)}{i ? ', ' : ''}<a href={credit.source} rel="noreferrer" target="_blank">{credit.attribution}</a> (<a href={credit.terms} rel="noreferrer" target="_blank">terms</a>){/each}
      {#if series.rate_source}Converted to € with the rate of each day: <a href={series.rate_source.source} rel="noreferrer" target="_blank">{series.rate_source.attribution}</a> (<a href={series.rate_source.terms} rel="noreferrer" target="_blank">terms</a>){/if}
    </p>
    {#if fromNed(series.sources)}<NedCredit/>{/if}
  {/if}
</section>
<style>
  section { margin:14px 0; }
  .choices { display:flex; flex-wrap:wrap; gap:8px; margin:10px 0 14px; font-size:13px; }
  select { max-width:100%; }
  .group { display:flex; }
  .group button { border-radius:0; margin-left:-1px; position:relative; }
  .group button:first-child { border-radius:7px 0 0 7px; margin-left:0; }
  .group button:last-child { border-radius:0 7px 7px 0; }
  .group button[aria-pressed=true] { font-weight:650; z-index:1; }
  h3 { font-size:14px; }
  .short { color:var(--map-warn); }
  summary { cursor:pointer; min-height:28px; font-size:13px; }
  .table-scroll { overflow:auto; max-height:380px; margin-top:8px; }
  th, td { text-align:right; white-space:nowrap; padding:7px 10px; }
  th:first-child { text-align:left; }
  thead th { text-transform:none; letter-spacing:0; font-size:12px; }
</style>
