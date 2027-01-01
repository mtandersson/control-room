<script lang="ts">
  import SourceCredit from './SourceCredit.svelte';
  import type { EuropeSnapshot } from '../api/generated/types.gen';
  let { frame, at, area, compact=false, footer=false }: {frame:EuropeSnapshot|null;at:number;area:string|null;compact?:boolean;footer?:boolean} = $props();
  const names:Record<string,string>={NSA:'Nordic grid',CESA:'Continental grid',GBSA:'British grid',ISA:'Irish grid'};
  let name=$derived(area?names[area]??area:'Grid');
  let sample=$derived.by(()=>{
    if(!area||!frame?.at||Date.parse(frame.at)!==at||!frame.historical_frequency||Date.parse(frame.historical_frequency.at)!==at)return null;
    const value=frame.historical_frequency.areas.find(a=>a.id===area)?.sample;
    const age=value?at-Date.parse(value.at):Infinity;
    return value&&age>=0&&age<=60_000&&Number.isFinite(value.hz)&&value.hz>0?value:null;
  });
  const clock=new Intl.DateTimeFormat('en-GB',{timeZone:'Europe/Stockholm',year:'numeric',month:'short',day:'numeric',hour:'2-digit',minute:'2-digit',second:'2-digit',timeZoneName:'shortOffset'});
  let description=$derived(sample?`${name} frequency ${sample.hz.toFixed(2)} Hz measured ${clock.format(Date.parse(sample.at))}. ${sample.source.attribution}`:area?`${name} frequency not stored for this hour.`:'Grid frequency unavailable for this synchronous area.');
</script>
{#if compact}
  {#if sample}
    <details class={['historical-frequency','compact',footer&&'footer']}>
      <summary title={description} aria-label={description}>{#if footer}<span class="name">{name}</span>{/if}<strong>{sample.hz.toFixed(2)} Hz</strong><small>then ▾</small></summary>
      <div class="frequency-popover">
        <strong>{name} · {sample.hz.toFixed(2)} Hz</strong>
        <span>Measured {clock.format(Date.parse(sample.at))}; stored sample, not hourly average.</span>
        <span><SourceCredit credit={sample.source}/></span>
      </div>
    </details>
  {:else}
    <span class={['historical-frequency','compact',footer&&'footer']} title={description}>{#if footer}<span class="name">{name}</span>{/if}<span class="frequency-unavailable" aria-label={description}>— Hz</span><small>then</small></span>
  {/if}
{:else}
  <div class="historical-frequency detail" aria-label={name+' historical frequency'}>
    {#if sample}
      <strong>{name} · {sample.hz.toFixed(2)} Hz</strong>
      <span>Measured {clock.format(Date.parse(sample.at))}; stored sample, not hourly average.</span>
      <span><SourceCredit credit={sample.source}/></span>
    {:else}<span class="frequency-unavailable">{description}</span>{/if}
  </div>
{/if}
<style>
  .compact { display:inline-flex; align-items:center; gap:4px; white-space:nowrap; font-size:12px; }
  details.compact { position:relative; }
  .compact summary { cursor:pointer; display:flex; align-items:center; gap:4px; list-style:none; }
  .compact summary::-webkit-details-marker { display:none; }
  .frequency-popover { position:absolute; z-index:20; right:0; top:calc(100% + 6px); width:min(280px,calc(100vw - 24px)); box-sizing:border-box; display:flex; flex-direction:column; gap:5px; padding:10px; white-space:normal; overflow-wrap:anywhere; background:var(--card); border:1px solid var(--line); border-radius:8px; box-shadow:0 6px 24px #0003; }
  .footer .frequency-popover { top:auto; bottom:calc(100% + 6px); left:0; right:auto; }
  .footer .name { font-size:11px; color:var(--muted); }
  @media(max-width:680px) { .footer .name { display:none; } }
  .compact small,.detail span { color:var(--muted); font-size:11px; }
  .detail { min-width:0; width:100%; display:flex; flex-direction:column; gap:3px; overflow-wrap:anywhere; }
  .detail strong { font-size:13px; font-variant-numeric:tabular-nums; }
  @media(max-width:340px) { .compact { font-size:11px; gap:2px; } .compact small { font-size:9px; } }
</style>
