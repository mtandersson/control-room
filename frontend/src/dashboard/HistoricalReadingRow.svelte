<script lang="ts">
  import type { Credit } from '../api/generated/types.gen';
  import { formatValue } from './model';
  import { fromNed } from './live-power';
  import NedCredit from './NedCredit.svelte';
  let { label, reading, absent = 'Not reported for this hour.' }: {
    label: string; reading: { mw:number|null; estimated:boolean; source:Credit|null; missing?:string[] }|null; absent?:string;
  } = $props();
</script>
<div class="history-reading">
  <dt>{label}</dt>
  <dd>{reading?.mw == null ? '—' : `${formatValue(reading.mw)} MW`}
    {#if reading?.mw == null}<small>{reading?.missing?.length ? reading.missing.join(', ') : absent}</small>
    {:else}
      {#if reading.estimated}<small class="note">Estimated / provisional</small>{/if}
      {#if reading.missing?.length}<small class="note">Incomplete scope: {reading.missing.join(', ')}</small>{/if}
      {#if reading.source}<small><a href={reading.source.source} rel="noreferrer" target="_blank">{reading.source.attribution}</a> (<a href={reading.source.terms} rel="noreferrer" target="_blank">terms</a>)</small>{:else}<small>Source not stated.</small>{/if}
      {#if reading.source && fromNed([reading.source])}<div><NedCredit/></div>{/if}
    {/if}
  </dd>
</div>
<style>
  .history-reading { display:grid; grid-template-columns:minmax(0,1fr) minmax(0,1fr); gap:8px; border-top:1px solid var(--line); padding:5px 0; font-size:12px; }
  dt { color:var(--muted); overflow-wrap:anywhere; }
  dd { margin:0; text-align:right; font-weight:650; font-variant-numeric:tabular-nums; min-width:0; overflow-wrap:anywhere; }
  small { display:block; font-size:10px; font-weight:400; color:var(--muted); }
  small.note { color:var(--map-warn); }
</style>
