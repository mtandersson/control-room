<script lang="ts">
  import { onMount } from 'svelte';

  type Reading = { value: number | null; unit: string; start: string; end: string; source: string; quality: string };
  type Snapshot = {
    mode: 'demo';
    at: string;
    zones: { id: string; label: string; price: Reading }[];
    borders: { id: string; a: string; b: string; flow: Reading }[];
  };
  let snapshot = $state<Snapshot | null>(null);
  let error = $state('');

  onMount(() => {
    const controller = new AbortController();
    fetch('/api/v1/snapshot', { signal: controller.signal }).then(async response => {
      if (!response.ok) throw new Error('Data is unavailable.');
      snapshot = await response.json() as Snapshot;
    }).catch((failure: unknown) => {
      if (!controller.signal.aborted) error = failure instanceof Error ? failure.message : 'Data is unavailable.';
    });
    return () => controller.abort();
  });
</script>

<main>
  <header><span>DEMO · SYNTHETIC DATA</span><h1>Control Room</h1><p>European electricity markets — development preview</p></header>
  {#if error}<p role="alert">{error}</p>
  {:else if snapshot}
    <p>Delivery time: <time datetime={snapshot.at}>{snapshot.at}</time></p>
    <section>
      <h2>Example day-ahead prices</h2>
      <table><thead><tr><th>Zone</th><th>Price (EUR/MWh)</th></tr></thead>
        <tbody>{#each snapshot.zones as zone (zone.id)}<tr><th scope="row">{zone.label}</th><td>{zone.price.value ?? 'Unavailable'}</td></tr>{/each}</tbody>
      </table>
    </section>
    <section>
      <h2>Example net physical flows</h2>
      <table><thead><tr><th>Canonical direction</th><th>Signed flow (MW)</th></tr></thead>
        <tbody>{#each snapshot.borders as border (border.id)}<tr><th scope="row">{border.a} → {border.b}</th><td>{border.flow.value ?? 'Unavailable'}</td></tr>{/each}</tbody>
      </table>
    </section>
  {:else}<p role="status">Loading the demo…</p>
  {/if}
  <footer>No real electricity data. No provider credentials needed.</footer>
</main>

<style>
  :global(body) { margin: 0; background: #0e1624; color: #e6edf7; font: 16px system-ui, sans-serif; }
  main { max-width: 760px; padding: 2rem; margin: auto; }
  header span { display: inline-block; background: #f9d27d; color: #142031; padding: .5rem; border-radius: .25rem; font-weight: 700; }
  h1 { font-size: clamp(2rem, 8vw, 4rem); margin: 1rem 0 0; }
  section { border: 1px solid #526174; border-radius: .5rem; padding: 1rem; margin: 1rem 0; }
  table { width: 100%; text-align: left; border-collapse: collapse; }
  th, td { padding: .5rem; border-bottom: 1px solid #526174; }
  footer { margin-top: 2rem; color: #a4b7cf; }
</style>
