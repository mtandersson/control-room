<script lang="ts">
  import { formatInstant } from './model';
  import { rounded } from './live-text';
  import type { LiveData } from './live-data.svelte';
  let { data }: { data: LiveData } = $props();
</script>

{#if data.net}<p class="net"><span>Net {data.net.mw < 0 ? 'export' : 'import'}<small>{data.net.from === data.net.to ? formatInstant(data.net.to) : `readings from ${formatInstant(data.net.from)} to ${formatInstant(data.net.to)}`}</small>{#if data.unread.length}<small>No reading from {data.unread.join(', ')}; not included.</small>{/if}</span><strong>{rounded(Math.abs(data.net.mw))} MW</strong></p>{/if}

<style>
  .net { display: flex; justify-content: space-between; gap: 8px; margin: 0; padding: 6px 0; border-top: 1px solid var(--line); font-size: 13px; font-weight: 600; }
  .net strong { white-space: nowrap; }
  .net small { display: block; font-weight: 400; font-size: 11px; color: var(--muted); }
</style>
