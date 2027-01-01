<script lang="ts">
  import type { CoverageProfile } from '../api/generated/types.gen';
  import CoverageBars from './CoverageBars.svelte';
  import { absent, best, age, percentage, legacy, WINDOW } from './coverage-model';
  let { profile, area, from, to }:{profile:CoverageProfile|undefined;area:string;from:number;to:number}=$props();
  let selected=$derived(best(profile,area));
</script>
{#if selected}
  <div class="coverage-cell">
    <strong class={selected.seconds===WINDOW?'full':''}>{selected.seconds===0?(legacy(selected.series)?'0% verified interval coverage':'Missing · 0% stored'):percentage(selected.seconds)+' stored'}</strong>
    <CoverageBars series={selected.series} {from}/>
    <small>{selected.source.source} · {selected.source.series.length} known series
      {#if legacy(selected.series)} · {percentage(legacy(selected.series))} unverified legacy{/if}
      {#if selected.series.latest_end!==null} · {age(to-selected.series.latest_end)} old{/if}
      {#if selected.series.latest_end!==null && to-selected.series.latest_end>86400} · stale{/if}
      {#if !selected.source.configured} · not configured{/if}
    </small>
  </div>
{:else}
  <span class="absent">{absent(profile,area)}</span>
{/if}
<style>
  .coverage-cell{display:grid;gap:4px;min-width:120px}.coverage-cell strong{font-variant-numeric:tabular-nums}.coverage-cell small,.absent{color:var(--muted);font-size:.77rem}.full{color:#269e89}
</style>
