<script lang="ts">
  import SourceCredit from './SourceCredit.svelte';
  import SourcesLink from './SourcesLink.svelte';
  import FrequencyAreaChoice from './FrequencyAreaChoice.svelte';
  import type { EuropeSnapshot } from '../api/generated/types.gen';
  import { gridName, historicalSample, formatFrequencyTime, type GridArea } from './frequency-model';
  let { frame, at, area, compact=false, footer=false, chooseArea }: {
    frame:EuropeSnapshot|null;at:number;area:GridArea|null;compact?:boolean;footer?:boolean;chooseArea?:(area:GridArea)=>void;
  }=$props();
  let name=$derived(gridName(area));
  let sample=$derived(historicalSample(frame,at,area));
  let readingPending=$derived(!!area&&(!frame?.at||Date.parse(frame.at)!==at));
  let description=$derived(sample?`${name} frequency ${sample.hz.toFixed(2)} Hz measured ${formatFrequencyTime(sample.at)}. ${sample.source.attribution}`:area?`${name} frequency not stored for this instant.`:'Grid frequency unavailable for this synchronous area.');
</script>
{#if compact}
  <details class={['historical-frequency','compact',footer&&'footer']} data-area={area??'unsupported'}>
    <summary title={description} aria-label={description}>
      <span class="name">{name}</span>
      {#if sample}<strong>{sample.hz.toFixed(2)} Hz</strong>{:else}<span class="frequency-unavailable" aria-label={description}>— Hz</span>{/if}
      <small>then ▾</small>
    </summary>
    <div class="frequency-popover">
      {#if chooseArea}<FrequencyAreaChoice {area} onChoose={chooseArea}/>{/if}
      <strong>{name}{sample?` · ${sample.hz.toFixed(2)} Hz`:' · unavailable'}</strong>
      <span>Frequency is a measurement of the synchronous grid, not an individual bidding zone or Europe as a whole.</span>
      {#if sample}<span>Measured {formatFrequencyTime(sample.at)}; stored sample, not hourly average.</span><span><SourceCredit credit={sample.source}/></span>
      {:else}<span>{readingPending?'No matching stored frame has been received.':description}</span>{/if}
      <SourcesLink/>
    </div>
  </details>
{:else}
  <div class="historical-frequency detail" aria-label={name+' historical frequency'} data-area={area??'unsupported'}>
    {#if sample}
      <strong>{name} · {sample.hz.toFixed(2)} Hz</strong>
      <span>Measured {formatFrequencyTime(sample.at)}; stored synchronous-grid sample, not hourly average.</span>
      <span><SourceCredit credit={sample.source}/></span>
    {:else}<strong>{name} · — Hz</strong><span class="frequency-unavailable">{description}</span>{/if}
  </div>
{/if}
<style>
  .compact { display:inline-block; position:relative; min-width:0; font-size:12px; }
  .compact summary { cursor:pointer; display:grid; grid-template-columns:auto auto; align-items:center; gap:0 4px; list-style:none; min-height:36px; padding:3px 0; }
  .compact summary::-webkit-details-marker { display:none; }
  .compact .name { grid-column:1 / -1; font-size:11px; color:var(--muted); white-space:nowrap; line-height:1.2; }
  .compact summary strong { font-variant-numeric:tabular-nums; font-size:14px; line-height:1.15; }
  .frequency-popover { position:absolute; z-index:20; right:0; top:calc(100% + 6px); width:min(280px,calc(100vw - 24px)); box-sizing:border-box; display:flex; flex-direction:column; gap:7px; padding:10px; white-space:normal; overflow-wrap:anywhere; background:var(--card); border:1px solid var(--line); border-radius:8px; box-shadow:0 6px 24px #0004; color:var(--muted); }
  .frequency-popover strong {color:var(--map-ink);font-size:13px;}
  .footer .frequency-popover { top:auto; bottom:calc(100% + 6px); left:0; right:auto; }
  .compact small,.detail span { color:var(--muted); font-size:11px; }
  .detail { min-width:0; width:100%; display:flex; flex-direction:column; gap:3px; overflow-wrap:anywhere; }
  .detail strong { font-size:13px; font-variant-numeric:tabular-nums; }
  @media(max-width:680px) { .compact summary {min-height:44px;} .compact .name {font-size:10px;} .compact summary strong{font-size:13px;} }
</style>
