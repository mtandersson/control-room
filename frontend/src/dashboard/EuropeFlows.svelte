<script lang="ts">
  import type { EuropeSnapshot } from '../api/generated/types.gen';
  import ConnectionTable from './ConnectionTable.svelte';
  import { largestFlows, orderedBorders, type BorderColumn, type BorderOrder } from './europe-model';
  import { flag, recall, remember } from './remember';
  let { snapshot, zone, label }: { snapshot: EuropeSnapshot; zone: string; label: string } = $props();
  let onlyZone = $state(recall('links.onlyZone', false, flag));
  $effect(() => remember('links.onlyZone', onlyZone));
  let order = $state<BorderOrder>(largestFlows);
  function sortBy(column: BorderColumn) {
    const ascending = order.column === column ? order.direction === 'descending' : column === 'connection';
    order = { column, direction: ascending ? 'ascending' : 'descending' };
  }
  let borders = $derived(orderedBorders(snapshot.borders, onlyZone ? zone : null, order));
</script>

<section class="panel europe-flows" aria-labelledby="europe-flows">
  <div class="section-header"><h2 id="europe-flows">Europe · flows and transfer capacity</h2><label class="sort"><input type="checkbox" bind:checked={onlyZone}> Only {label}</label></div>
  <ConnectionTable long {borders} sorting={{ order, sortBy }} generatedAt={snapshot.generated_at}/>
  <p class="notice">The capacity measures are not comparable. Flow-based maximum is what one connection could carry on its own; the values cannot all be reached at once and must not be added. NTC is what the grid operators state can be traded across the border day-ahead. Offered day-ahead is what was given to the auction on borders without an NTC. Physical flow can exceed any of them, for example through transit flows.</p>
</section>

<style>
  .europe-flows { margin-bottom: 14px; }
</style>
