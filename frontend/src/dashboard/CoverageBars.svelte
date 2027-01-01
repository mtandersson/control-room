<script lang="ts">
  import type { CoverageSeries, CoverageDay } from '../api/generated/types.gen';
  import { DAY, percentage, stamp } from './coverage-model';
  let { series, from }:{series:CoverageSeries;from:number}=$props();
  const describe=(day:CoverageDay,i:number)=>stamp(from+i*DAY)+' to '+stamp(from+(i+1)*DAY)+': '+percentage(day.covered_seconds,DAY)+' stored, '+percentage(day.estimated_seconds,DAY)+' marked estimated, '+percentage(day.legacy_unverified_seconds ?? 0,DAY)+' unverified legacy'+(day.first!==null?' · first to last '+stamp(day.first)+' – '+stamp(day.last):'');
</script>
<div class="coverage-days" aria-label="Seven consecutive days of stored coverage">
  {#each series.days as day,i}
    <span class="day" role="img" title={describe(day,i)} aria-label={describe(day,i)}>
      <span class="recorded" style:width={100*(day.covered_seconds-day.estimated_seconds)/DAY+'%'}></span>
      <span class="estimated" style:width={100*day.estimated_seconds/DAY+'%'}></span>
      <span class="unverified" style:width={100*(day.legacy_unverified_seconds ?? 0)/DAY+'%'}></span>
    </span>
  {/each}
</div>
<style>
  .coverage-days{display:grid;grid-template-columns:repeat(7,minmax(9px,1fr));gap:3px;min-width:85px;max-width:230px}
  .day{display:flex;height:9px;overflow:hidden;border-radius:2px;background:var(--line)}
  .recorded{background:#269e89}.estimated{background:#d09a3a}.unverified{background:repeating-linear-gradient(45deg,#7761aa,#7761aa 3px,#c3b9df 3px,#c3b9df 5px)}
</style>
