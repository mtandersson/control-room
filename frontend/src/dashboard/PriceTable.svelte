<script lang="ts">
  import ValuesDisclosure from './ValuesDisclosure.svelte';
  import type { Reading } from './model';
  import { formatValue, period, withGaps } from './model';
  /** The chart's values as text, with missing intervals stated. */
  let { readings, from, to, provider, name = 'Price', unit = '€/MWh', periodLabel = 'Delivery' }: { readings: Reading[]; from: string; to: string; provider: (id: string) => string; name?: string; unit?: string; periodLabel?: string } = $props();
  let rows = $derived(withGaps(readings, from, to));
</script>
<ValuesDisclosure className="value-table" title={`${name} values as a table (${readings.length})`} scrollClass="scroll" label={`${name} values`} maxHeight="260px" fontSize="12px"><table>
    <thead><tr><th scope="col">{periodLabel}, Swedish time</th><th scope="col">{unit}</th><th scope="col">Source</th></tr></thead>
    <tbody>{#each rows as r (r.start)}<tr><th scope="row">{period(r)}</th><td>{r.value === null ? 'No value' : formatValue(r.value)}</td><td>{r.source ? provider(r.source) : '—'}</td></tr>{/each}</tbody>
  </table></ValuesDisclosure>
<style>
  table { width: 100%; border-collapse: collapse; font-size: 12px; font-variant-numeric: tabular-nums; }
  th, td { text-align: left; font-weight: 400; padding: 5px 10px 5px 0; border-bottom: 1px solid var(--line); vertical-align: top; }
  thead th { position: sticky; top: 0; background: var(--card); font-weight: 600; }
</style>
