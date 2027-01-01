<script lang="ts">
  import type { FrequencySample } from '../api/generated/types.gen';
  import { frequencyTrace,formatFrequencyTime } from './frequency-model';
  let {samples,detail=false}:{samples:FrequencySample[];detail?:boolean}=$props();
  let trace=$derived(frequencyTrace(samples));
</script>
{#if trace.from!==null}
  {#if detail}<span class="trace-range">Samples {formatFrequencyTime(new Date(trace.from).toISOString())} – {formatFrequencyTime(new Date(trace.to!).toISOString())}. {trace.from===trace.to?'One recorded sample.':trace.gaps?`${trace.gaps} gaps in the displayed samples.`:'No gaps between the displayed ten-second buckets.'}</span>{/if}
  <svg width="60" height="20" viewBox="0 0 60 20" aria-hidden="true" data-segments={trace.segments.length} data-gaps={trace.gaps} class={{ detail }}>
    {#each trace.segments as segment}
      {#if segment.length===1}<circle cx={segment[0].x} cy={segment[0].y} r="1" fill="var(--accent)"/>{:else}<polyline points={segment.map(p=>`${p.x},${p.y}`).join(' ')} fill="none" stroke="var(--accent)" stroke-width="1.4" vector-effect="non-scaling-stroke"/>{/if}
    {/each}
  </svg>
{/if}
<style>
  svg { flex:none; }
  svg.detail { width:100%; height:45px; }
  .trace-range { font-size:11px; color:var(--muted); }
</style>
