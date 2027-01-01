<script lang="ts">
  import { onMount } from 'svelte';
  import type { Frequency } from '../api/generated/types.gen';
  import { gridName, liveFrequency, frequencyAge, formatFrequencyTime, OLD_SAMPLE_MS, type GridArea } from './frequency-model';
  import SourceCredit from './SourceCredit.svelte';
  import SourcesLink from './SourcesLink.svelte';
  import FrequencyAreaChoice from './FrequencyAreaChoice.svelte';
  import FrequencySparkline from './FrequencySparkline.svelte';
  let { frequency, area, detail=false, footer=false, future=false, failed=false, chooseArea }: {
    frequency:Frequency|null;area:GridArea|null;detail?:boolean;footer?:boolean;future?:boolean;failed?:boolean;chooseArea?:(area:GridArea)=>void;
  }=$props();
  let now=$state(Date.now());
  onMount(()=>{const timer=setInterval(()=>now=Date.now(),15_000);return()=>clearInterval(timer);});
  let reading=$derived(liveFrequency(frequency,area,now,future,failed));
  let name=$derived(gridName(area));
  let value=$derived(reading.sample?`${reading.sample.hz.toFixed(2)} Hz`:'— Hz');
  let measured=$derived(reading.sample?`Measured ${formatFrequencyTime(reading.sample.at)}`:'');
  let description=$derived(`${name} frequency ${value}${measured?` measured ${formatFrequencyTime(reading.sample!.at)}`:''}${reading.status?`, ${reading.status}`:''}`);
</script>
<details class={['hz','frequency-chip',detail&&'detail',footer&&'footer']} data-area={area??'unsupported'} data-frequency-state={reading.status||'measured'}>
  <summary title={description} aria-label={description}>
    <span class="name">{name}</span>
    <strong>{value}{#if reading.status}<small>{reading.status}</small>{/if}</strong>
    {#if !detail && reading.samples.length>1}<FrequencySparkline samples={reading.samples}/>{/if}
    <span class="disclosure" aria-hidden="true">▾</span>
    {#if detail && measured}<span class="measured">{measured}{reading.age!==null?` · ${frequencyAge(reading.age)}`:''}</span>{/if}
  </summary>
  <div class="frequency-popover">
    {#if chooseArea}<FrequencyAreaChoice {area} onChoose={chooseArea}/>{/if}
    <strong>{name} · {value}</strong>
    <span>Frequency is a measurement of the synchronous grid, not of an individual bidding zone or Europe as a whole.</span>
    {#if reading.sample}
      <span>{measured} · {frequencyAge(reading.age!)}.</span>
      {#if reading.status==='Refresh failed'}<span>Last refresh failed; showing the previous measurement.</span>{/if}
      {#if reading.age!==null&&reading.age>OLD_SAMPLE_MS}<span>This sample is older than two minutes.</span>{/if}
      {#if reading.credit}<span><SourceCredit credit={reading.credit}/></span>{:else}<span>Source credit was not supplied with this measurement.</span>{/if}
      {#if reading.samples.length}<FrequencySparkline samples={reading.samples} detail/>{/if}
    {:else if future}<span>Frequency is not available for a future delivery time.</span>
    {:else if !area}<span>No verified supported synchronous area for this bidding zone.</span>
    {:else if failed&&!frequency}<span>Frequency refresh failed. No measured sample was received.</span>
    {:else if !frequency}<span>Waiting for a frequency answer.</span>
    {:else}<span>No usable measured sample for this grid.</span>{/if}
    <SourcesLink/>
  </div>
</details>
<style>
  .frequency-chip { position:relative; display:inline-block; min-width:0; color:var(--map-ink); }
  summary { display:grid; grid-template-columns:auto auto auto; align-items:center; gap:0 6px; cursor:pointer; list-style:none; padding:3px 0; min-height:36px; }
  summary::-webkit-details-marker { display:none; }
  summary .name { grid-column:1; grid-row:1; font-size:11px; color:var(--muted); line-height:1.2; white-space:nowrap; }
  summary strong { grid-column:1; grid-row:2; font-size:14px; line-height:1.15; font-variant-numeric:tabular-nums; white-space:nowrap; }
  summary strong small { display:block; font-size:10px; font-weight:400; color:var(--map-warn); line-height:1.15; }
  summary :global(svg) { grid-row:1 / 3; grid-column:2; }
  .disclosure { grid-column:3; grid-row:1 / 3; color:var(--muted); font-size:11px; }
  .frequency-popover { position:absolute; z-index:20; right:0; top:calc(100% + 6px); width:min(280px,calc(100vw - 24px)); display:flex; flex-direction:column; gap:7px; padding:10px; white-space:normal; overflow-wrap:anywhere; background:var(--card); border:1px solid var(--line); border-radius:8px; box-shadow:0 6px 24px #0004; font-size:12px; color:var(--muted); }
  .frequency-popover strong { color:var(--map-ink); font-size:13px; }
  .footer .frequency-popover { top:auto; bottom:calc(100% + 6px); left:0; right:auto; }
  .detail { width:100%; margin-top:6px; }
  .detail summary { grid-template-columns:minmax(0,1fr) auto; gap:2px 6px; justify-content:start; }
  .detail .name { grid-row:1; grid-column:1; font-size:12px; }
  .detail summary strong { grid-row:2; grid-column:1; font-size:15px; }
  .detail .disclosure { grid-row:1 / 3; grid-column:2; }
  .detail .measured { grid-column:1 / -1; color:var(--muted); font-size:11px; white-space:normal; }
  .detail .frequency-popover { position:static; width:100%; box-shadow:none; margin-top:4px; }
  @media(max-width:680px) {summary{min-height:44px;gap:0 4px;} summary :global(svg){display:none;} summary .name{font-size:10px;} summary strong{font-size:13px;} }
</style>
