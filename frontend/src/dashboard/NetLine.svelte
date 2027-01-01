<script lang="ts">
  import { formatInstant } from './model';
  import { rounded } from './live-text';
  import type { LiveData } from './live-data.svelte';
  let { data, reading }: { data: LiveData; reading?:{net:LiveData['net'];unread:LiveData['unread']} } = $props();
  let net = $derived(reading ? reading.net : data.net);
  let unread = $derived(reading ? reading.unread : data.unread);
</script>

{#if net}<p class="net"><span>Net {net.mw < 0 ? 'export' : 'import'}<small>{net.from === net.to ? formatInstant(net.to) : `readings from ${formatInstant(net.from)} to ${formatInstant(net.to)}`}</small>{#if unread.length}<small>No reading from {unread.join(', ')}; not included.</small>{/if}</span><strong>{rounded(Math.abs(net.mw))} MW</strong></p>{/if}

<style>
  .net { display: flex; justify-content: space-between; gap: 8px; margin: 0; padding: 6px 0; border-top: 1px solid var(--line); font-size: 13px; font-weight: 600; }
  .net strong { white-space: nowrap; }
  .net small { display: block; font-weight: 400; font-size: 11px; color: var(--muted); }
</style>
