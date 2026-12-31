<script lang="ts">
  import type { LiveData } from './live-data.svelte';
  let { data }: { data: LiveData } = $props();
  // What both answers use is named once.
  let sources = $derived([...new Map([...data.europe?.sources ?? [], ...data.snapshot?.sources ?? []].map(s => [s.attribution, s])).values()]);
</script>

{#if sources.length}
  <section class="panel"><h2>Prices, flows, capacity and consumption</h2><ul>{#each sources as source (source.attribution)}<li><a href={source.source} rel="noreferrer" target="_blank">{source.attribution}</a> (<a href={source.terms} rel="noreferrer" target="_blank">terms</a>)</li>{/each}</ul></section>
{:else if !data.error}<p role="status">Fetching from the sources…</p>{/if}
<section class="panel"><h2>Production and grid frequency</h2><p class="notice">Production per type and consumption: ENTSO-E via Rebase. Frequency: Svenska kraftnät (Nordic), MAVIR (continental), Elexon BMRS (Great Britain) and EirGrid (Ireland).</p></section>

<style>
  section { margin-bottom: 14px; }
  li { margin: 4px 0; font-size: 12px; }
</style>
