<script lang="ts">
  import { dashboardData, reasonOf } from '../api/client';
  import { getTrend } from '../api/generated/sdk.gen';
  import type { Trend, ZoneAnchor } from '../api/generated/types.gen';
  import type { Theme } from './theme';
  import { untrack } from 'svelte';
  import { zoneChoices, formatValue } from './model';
  import { zoneDisplayName } from './zone-display';
  import { compareHistory, type CompareRange } from './compare-history';
  import ComparisonChart from './ComparisonChart.svelte';
  import NedCredit from './NedCredit.svelte';
  import SourceSummary from './SourceSummary.svelte';
  import { groupSourceContexts } from './source-display';
  import ValuesDisclosure from './ValuesDisclosure.svelte';
  import { fromNed } from './live-power';
  let { zone, anchors, theme }: {zone:string;anchors:ZoneAnchor[];theme:Theme} = $props();
  let chosen = $state<string[]>([]);
  let measure = $state<'price'|'load'>('price');
  let range = $state<CompareRange>(90);
  let entries = $state<Record<string,{data?:Trend;error?:string}>>({});
  let attempt = $state(0);
  let zones = $derived([zone,...chosen.filter(z=>z!==zone)]);
  let others = $derived(chosen.filter(z=>z!==zone));
  let available = $derived(zoneChoices(anchors).filter(a=>!zones.includes(a.id)));
  let today = $state(new Intl.DateTimeFormat('sv-SE',{timeZone:'Europe/Stockholm'}).format(Date.now()));
  let names = $derived(zones.map(zoneDisplayName));
  let unit = $derived(measure==='price'?'EUR/MWh':'MW');
  let colours = $derived(theme.dark ? ['#67b8fa','#f6ba65','#79d9a8','#d7a5f8'] : ['#1765ad','#a9540a','#14794c','#893f9c']);
  let rows = $derived(compareHistory(zones.map(id=>{
    const series=entries[id]?.data?.[measure]; return series && (series.status==='ok'||series.status==='stale') ? series.days : [];
  }),today,range));
  let hasValues = $derived(rows.some(row=>row.values.some(value=>value!==null)));
  let credits = $derived(groupSourceContexts(zones.flatMap((id,i)=>{
    const series=entries[id]?.data?.[measure];
    return series ? [...series.sources,...(series.rate_source?[series.rate_source]:[])].map(credit=>({credit,context:names[i]})) : [];
  })));

  $effect(()=>{if(chosen.includes(zone)) chosen=chosen.filter(id=>id!==zone);});
  // Only explicit comparison selection starts extra requests. Two at a time,
  // keep completed per-zone results, and abort work when selection changes.
  $effect(() => {
    const ids = [...zones]; void attempt;
    if (ids.length < 2) return;
    const request = new AbortController();
    const pending = ids.filter(id=>!untrack(()=>entries[id]?.data || entries[id]?.error));
    async function read(id:string) {
      try {
        const data = await dashboardData(request.signal, signal=>getTrend({query:{zone:id},signal}),180);
        if (data.mode !== 'private-live-trend' || data.zone !== id) throw new Error('Unexpected history response.');
        if (!request.signal.aborted) entries[id]={data};
      } catch (failure) {
        if (!request.signal.aborted) entries[id]={error:reasonOf(failure)};
      }
    }
    void (async()=>{for(let i=0;i<pending.length&&!request.signal.aborted;i+=2) await Promise.all(pending.slice(i,i+2).map(read));})();
    return ()=>request.abort();
  });
  function add(event:Event) {
    const select=event.currentTarget as HTMLSelectElement, id=select.value;
    if(id&&others.length<3&&!zones.includes(id)) chosen=[...others,id];
    select.value='';
  }
  function refresh() {
    entries={}; today=new Intl.DateTimeFormat('sv-SE',{timeZone:'Europe/Stockholm'}).format(Date.now()); attempt++;
  }
</script>

<section class="panel comparison" aria-labelledby="comparison-title">
  <h2 id="comparison-title">Compare zones</h2>
  <div class="compare-controls">
    <strong>{zoneDisplayName(zone)}</strong>
    {#each others as id (id)}<button type="button" aria-label={'Remove '+zoneDisplayName(id)} onclick={()=>chosen=chosen.filter(z=>z!==id)}>{zoneDisplayName(id)} ×</button>{/each}
    <select aria-label="Add comparison zone" onchange={add} disabled={others.length>=3}>
      <option value="">Add zone…</option>
      {#each available as a (a.id)}<option value={a.id}>{a.label}</option>{/each}
    </select>
  </div>
  {#if !others.length}
    <p class="notice">Compare up to four bidding zones using completed historical periods.</p>
  {:else}
    <div class="compare-controls">
      <label>Measure <select aria-label="Comparison measure" bind:value={measure}><option value="price">Price</option><option value="load">Consumption</option></select></label>
      <label>Range <select aria-label="Comparison range" bind:value={range}><option value={30}>30 days</option><option value={90}>90 days</option><option value="months">13 months</option></select></label>
      <button type="button" onclick={refresh}>Refresh comparison</button>
    </div>
    <ul class="compare-legend" aria-label="Compared zones">
      {#each zones as id,i (id)}
        {const series=$derived(entries[id]?.data?.[measure])}
        <li><span class="swatch" style:--swatch={colours[i]} data-pattern={i} aria-hidden="true"></span><strong>{names[i]}</strong>
          {#if entries[id]?.error}<span role="alert">Unavailable: {entries[id].error}</span>
          {:else if !series}<span role="status">Reading history…</span>
          {:else if series.status==='unavailable'}<span>Unavailable</span>
          {:else if series.status==='stale'}<span>Last refresh failed; retained complete periods shown.</span>{/if}
          {#if series?.note}<span>{series.note}</span>{/if}
        </li>
      {/each}
    </ul>
    <h3>Average per {range==='months'?'complete month':'complete day'} · {unit}</h3>
    {#if hasValues}<ComparisonChart {rows} {names} {colours} {theme} {unit}/>
    {:else}<p class="notice">No complete comparable periods yet.</p>{/if}
    <p class="notice">Shared Stockholm-calendar periods, ending before today{range==='months'?', or before this month':''}. Missing or incomplete periods are gaps, never zero. Monthly averages are weighted by the length of each complete day. The trend API provides up to 400 preceding days; the oldest comparison month may be unavailable.</p>
    <ValuesDisclosure title={`Comparison values as a table (${rows.length})`} label="Comparison values" maxHeight="380px" marginTop="8px" fontSize="13px"><table>
        <thead><tr><th scope="col">Period</th>{#each names as name}<th scope="col">{name} · {unit}</th>{/each}</tr></thead>
        <tbody>{#each [...rows].reverse() as row (row.id)}<tr><th scope="row">{row.id}</th>{#each row.values as value}<td>{value===null?'Unavailable':formatValue(Math.round(value*100)/100)}</td>{/each}</tr>{/each}</tbody>
      </table></ValuesDisclosure>
    {#if credits.length}<div class="source-footer" aria-label="Compared zone sources">
      <SourceSummary label="Compared zone sources" entries={credits} grouped/>
      {#if fromNed(credits.map(entry=>entry.credit))}<NedCredit/>{/if}
    </div>{/if}
  {/if}
</section>
<style>
  .comparison { margin:14px 0; min-width:0; }
  .compare-controls { display:flex; flex-wrap:wrap; align-items:center; gap:8px; margin:8px 0; font-size:13px; }
  .compare-controls select { max-width:100%; min-height:32px; }
  .compare-controls button { min-height:32px; }
  .compare-legend { padding:0; margin:10px 0; list-style:none; display:grid; grid-template-columns:repeat(auto-fit,minmax(min(100%,220px),1fr)); gap:8px; }
  .compare-legend li { display:flex; flex-wrap:wrap; align-items:center; gap:5px; font-size:12px; min-width:0; }
  .source-footer { border-top:1px solid var(--line); margin-top:10px; padding-top:6px; }
  .swatch { width:22px; border-top:3px solid var(--swatch); }
  .swatch[data-pattern='1'] { border-top-style:dashed; }
  .swatch[data-pattern='2'] { border-top-style:dotted; }
  h3 { font-size:14px; }
  th,td { white-space:nowrap; padding:7px; text-align:right; }
  th:first-child { text-align:left; }
</style>
