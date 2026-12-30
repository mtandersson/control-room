<script lang="ts">
  import { formatInstant, formatValue } from './model';
  import { latestMix } from './live-power';
  import type { Production } from './live-power';
  let { production, error }: { production: Production|null; error: string } = $props();
  let mix = $derived(production ? latestMix(production) : null);
</script>
<div class="head"><h3>Production now</h3>{#if mix?.rows.length}<span>{formatValue(Math.round(mix.total))} MW</span>{/if}</div>
{#if mix?.rows.length}
  <ul>{#each mix.rows as row (row.type)}
    <li><span class="name">{row.name}</span><span class="track"><i style:width={`${Math.max(0, row.mw) / Math.max(1, mix.rows[0].mw) * 100}%`}></i></span><strong>{formatValue(Math.round(row.mw))}</strong></li>
  {/each}</ul>
  <p>ENTSO-E via Rebase{mix.from ? `, from ${formatInstant(mix.from)}` : ''}{production?.generation_status === 'ok' ? '' : '. Last refresh failed; showing earlier values.'}</p>
{:else}
  <p>{error || (production ? 'No production values for this zone.' : 'Reading production…')}</p>
{/if}
<style>
  .head { display:flex; justify-content:space-between; align-items:baseline; margin:12px 0 4px; }
  h3 { font-size:13px; margin:0; }
  .head span, p { font-size:11px; color:var(--muted); margin:4px 0 0; }
  ul { list-style:none; margin:0; padding:0; }
  li { display:grid; grid-template-columns:90px minmax(0,1fr) 56px; gap:8px; align-items:center; font-size:12px; padding:2px 0; }
  .track { height:8px; border-radius:4px; background:var(--track); overflow:hidden; }
  i { display:block; height:8px; background:var(--accent); }
  strong { text-align:right; }
</style>
