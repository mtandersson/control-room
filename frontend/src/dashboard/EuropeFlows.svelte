<script lang="ts">
  import type { EuropeSnapshot } from '../api/generated/types.gen';
  import ConnectionTable from './ConnectionTable.svelte';
  import { flag, recall, remember } from './remember';
  let { snapshot, zone, label }: { snapshot: EuropeSnapshot; zone: string; label: string } = $props();
  let onlyZone = $state(recall('links.onlyZone', false, flag));
  $effect(() => remember('links.onlyZone', onlyZone));
  let borders = $derived(onlyZone ? snapshot.borders.filter(b => b.a === zone || b.b === zone) : snapshot.borders);
</script>

<section class="panel europe-flows" aria-labelledby="europe-flows">
  <div class="section-header"><h2 id="europe-flows">Europe · flows and transfer capacity</h2><label class="sort"><input type="checkbox" bind:checked={onlyZone}> Only {label}</label></div>
  <ConnectionTable long {borders} sortable generatedAt={snapshot.generated_at}/>
</section>

<style>
  .europe-flows { margin-bottom: 14px; }
</style>
