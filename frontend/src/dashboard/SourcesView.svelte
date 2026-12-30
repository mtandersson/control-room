<script lang="ts">
  import type { LiveData } from './live-data.svelte';
  let { data, openDemo }: { data: LiveData; openDemo: () => void } = $props();
</script>

{#if !data.snapshot}
  {#if !data.error}<p role="status">Fetching from the sources…</p>{/if}
{:else}
  <section class="panel"><h2>Sources</h2><ul>{#each data.snapshot.sources as source (source.attribution)}<li><a href={source.source} rel="noreferrer" target="_blank">{source.attribution}</a> (<a href={source.terms} rel="noreferrer" target="_blank">terms</a>)</li>{/each}</ul></section>
  <p><button type="button" onclick={openDemo}>Open the synthetic demo</button></p>
  <section class="panel"><h2>Production and grid frequency</h2><p class="notice">Production per type and consumption: ENTSO-E via Rebase. Frequency: Svenska kraftnät (Nordic), MAVIR (continental), Elexon BMRS (Great Britain) and EirGrid (Ireland).</p></section>
  {#if data.europe}<section class="panel"><h2>Europe</h2><ul>{#each data.europe.sources as source (source.attribution)}<li><a href={source.source} rel="noreferrer" target="_blank">{source.attribution}</a> (<a href={source.terms} rel="noreferrer" target="_blank">terms</a>)</li>{/each}</ul></section>{/if}
{/if}

<style>
  section { margin-bottom: 14px; }
  li { margin: 4px 0; font-size: 12px; }
</style>
