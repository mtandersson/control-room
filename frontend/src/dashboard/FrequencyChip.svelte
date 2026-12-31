<script lang="ts">
  import type { Frequency } from '../api/generated/types.gen';
  import { formatTime } from './model';
  let { frequency, area }: { frequency: Frequency|null; area: string } = $props();
  const NAMES: Record<string, string> = { NSA: 'Nordic grid', CESA: 'Continental grid', GBSA: 'British grid', ISA: 'Irish grid' };
  let reading = $derived(frequency?.areas.find(a => a.id === area));
  let points = $derived.by(() => {
    const values = reading?.samples.slice(-90).map(s => s.hz) ?? [];
    if (values.length < 2) return '';
    const low = Math.min(49.9, ...values), high = Math.max(50.1, ...values);
    return values.map((v, i) => `${(i * 60 / (values.length - 1)).toFixed(1)},${(19 - (v - low) / (high - low) * 18).toFixed(1)}`).join(' ');
  });
</script>
{#if reading?.latest}
  <span class="hz" title={`${NAMES[area] ?? area} frequency at ${formatTime(reading.latest.at)}${reading.status === 'ok' ? '' : ', not refreshed'}`}>
    <span class="name">{NAMES[area] ?? area}</span><strong>{reading.latest.hz.toFixed(2)} Hz{#if reading.status === 'stale'}<small>Refresh failed</small>{/if}</strong>
    <svg width="60" height="20" viewBox="0 0 60 20" aria-hidden="true"><polyline {points} fill="none" stroke="var(--accent)" stroke-width="1.4"/></svg>
  </span>
{:else if reading?.status === 'unavailable' || reading?.status === 'stale'}
  <span class="hz" title={`${NAMES[area] ?? area} frequency unavailable`}><span class="name">{NAMES[area] ?? area}</span><strong>— Hz<small>Unavailable</small></strong></span>
{/if}
<style>
  .hz { display:inline-flex; align-items:center; gap:8px; white-space:nowrap; }
  .name { font-size:11px; color:var(--muted); }
  strong { font-size:14px; font-variant-numeric:tabular-nums; }
  strong small { display:block; font-size:10px; font-weight:400; color:var(--muted); line-height:1.15; }
  @media (max-width:680px) { .name { display:none; } }
</style>
