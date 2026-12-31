<script lang="ts">
  import MixView from './MixView.svelte';
  import TrendView from './TrendView.svelte';
  import ValuesDisclosure from './ValuesDisclosure.svelte';
  import CompareTrend from './CompareTrend.svelte';
  import type { Theme } from './theme';
  import { formatValue } from './model';
  import { settledDays } from './live-model';
  import { note, rounded } from './live-text';
  import type { LiveData } from './live-data.svelte';
  let { data, theme, onSelect }: { data: LiveData; theme: Theme; onSelect: (id: string) => void } = $props();
</script>

<TrendView zone={data.zoneId} anchors={data.anchors} {theme} {onSelect}/>
<CompareTrend zone={data.zoneId} anchors={data.anchors} {theme}/>
<MixView zone={data.zoneId} anchors={data.anchors} {theme} {onSelect}/>
{#if data.snapshot?.monthly_status === 'pending'}<p class="notice">Monthly consumption: {note('pending')}</p>{/if}
{#if !data.snapshot}
  {#if !data.error}<p role="status">Fetching from the sources…</p>{/if}
{:else}
{#if settledDays(data.snapshot.settlement).length || data.snapshot.settlement.some(z => z.status !== 'ok')}
  <section class="panel"><h2>Settled consumption per day · GWh</h2>
    {#each data.snapshot.settlement.filter(z => note(z.status)) as z (z.id)}<p class="notice">{z.id}: {note(z.status)}</p>{/each}
    {#if settledDays(data.snapshot.settlement).length}<ValuesDisclosure title={`Values as a table (${settledDays(data.snapshot.settlement).length} days)`}><table class="live-table"><thead><tr><th>Day</th>{#each data.snapshot.settlement as z (z.id)}<th>{z.id}</th>{/each}</tr></thead>
      <tbody>{#each settledDays(data.snapshot.settlement) as day (day.date)}<tr><th scope="row">{day.date}</th>{#each day.gwh as value, zoneIndex (zoneIndex)}<td>{formatValue(value == null ? null : Math.round(value * 10) / 10)}</td>{/each}</tr>{/each}</tbody></table></ValuesDisclosure>{/if}
    <p class="notice">eSett settlement data. It trails delivery by a few days, only complete days are shown and values can still be corrected.</p>
  </section>
{/if}
{#if data.snapshot.monthly_use}
  <section class="panel"><h2>Monthly consumption · GWh</h2>
    <ValuesDisclosure title={`Values as a table (${data.snapshot.monthly_use.months.length} months)`}><table class="live-table"><thead><tr><th>Month</th>{#each data.snapshot.zones as z (z.id)}<th>{z.id}</th>{/each}</tr></thead>
      <tbody>{#each [...data.snapshot.monthly_use.months.entries()].reverse() as [i, month] (month)}<tr><th scope="row">{month.replace('M', '-')}</th>{#each data.snapshot.monthly_use.gwh as values, zoneIndex (zoneIndex)}<td>{rounded(values[i])}</td>{/each}</tr>{/each}</tbody></table></ValuesDisclosure>
    <p class="notice">{note(data.snapshot.monthly_status)} Official statistics, largely model-based, published with about two months' delay.</p>
  </section>
{/if}
{/if}

<style>
  section { margin-bottom: 14px; }
</style>
