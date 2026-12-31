<script lang="ts">
  import type { Reading } from './model';
  import { formatValue, period, withGaps } from './model';
  /** The chart's values as text, with missing intervals stated. */
  let { readings, from, to, provider, name = 'Price', unit = '€/MWh', periodLabel = 'Delivery' }: { readings: Reading[]; from: string; to: string; provider: (id: string) => string; name?: string; unit?: string; periodLabel?: string } = $props();
  let rows = $derived(withGaps(readings, from, to));
</script>
<details class="value-table"><summary>{name} values as a table ({readings.length})</summary>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex (a scroll area must be reachable by keyboard) -->
  <div class="scroll" role="region" aria-label={`${name} values`} tabindex="0"><table>
    <thead><tr><th scope="col">{periodLabel}, Swedish time</th><th scope="col">{unit}</th><th scope="col">Source</th></tr></thead>
    <tbody>{#each rows as r (r.start)}<tr><th scope="row">{period(r)}</th><td>{r.value === null ? 'No value' : formatValue(r.value)}</td><td>{r.source ? provider(r.source) : '—'}</td></tr>{/each}</tbody>
  </table></div>
</details>
<style>
  summary { cursor: pointer; font-size: 12px; min-height: 28px; }
  .scroll { max-height: 260px; overflow: auto; }
  table { width: 100%; border-collapse: collapse; font-size: 12px; font-variant-numeric: tabular-nums; }
  th, td { text-align: left; font-weight: 400; padding: 5px 10px 5px 0; border-bottom: 1px solid var(--line); vertical-align: top; }
  thead th { position: sticky; top: 0; background: var(--card); font-weight: 600; }
</style>
