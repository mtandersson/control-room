<script lang="ts">
  import ConnectionTable from './ConnectionTable.svelte';
  import EuropeFlows from './EuropeFlows.svelte';
  import { formatInstant } from './model';
  import { orderedBorders } from './europe-model';
  import { note, rounded } from './live-text';
  import type { LiveData } from './live-data.svelte';
  let { data }: { data: LiveData } = $props();
  let swedish = $derived(orderedBorders(data.europe?.borders ?? [], null).filter(b => b.a.startsWith('SE') || b.b.startsWith('SE')));
  // Sweden's own sources that are not in order.
  let states = $derived(data.snapshot ? ([['Svenska kraftnät', data.snapshot.flow_status], ['Fingrid', data.snapshot.fingrid_status], ['Energinet', data.snapshot.energinet_status], ['JAO', data.snapshot.capacity_status]] as const)
    .flatMap(([name, status]) => status && note(status) ? [`${name}: ${note(status)}`] : []) : []);
</script>

{#if !data.europe}
  <p role={data.europeError ? 'alert' : 'status'}>{data.europeError || 'Fetching from the sources…'}</p>
{:else}
  {#if data.europeError}<p role="alert" class="error">{data.europeError} Showing flows fetched {formatInstant(data.europe.generated_at)}.</p>{/if}
  <section class="panel" aria-labelledby="borders-title">
    <h2 id="borders-title">Sweden · flows and transfer capacity</h2>
    {#each states as state (state)}<p class="notice">{state}</p>{/each}
    <ConnectionTable borders={swedish} generatedAt={data.europe.generated_at}>
      {#each data.snapshot?.links ?? [] as link (link.name)}
        <tr><th scope="row">{link.a} – {link.b}<small>{link.name}</small></th><td>—<small>Included in the pair above</small></td><td>—</td><td>—</td><td>—</td>
          <td>{rounded(link.capacity_now?.a_to_b)} / {rounded(link.capacity_now?.b_to_a)}</td></tr>
      {/each}
    </ConnectionTable>
    <p class="notice">Capacity is JAO's flow-based maximum exchange for one connection on its own. The values cannot all be reached at once and must not be added together.</p>
  </section>
  <EuropeFlows snapshot={data.europe} zone={data.zoneId} label={data.zoneLabel}/>
{/if}

<style>
  section { margin-bottom: 14px; }
</style>
