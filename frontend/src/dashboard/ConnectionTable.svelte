<script lang="ts">
  import type { EuropeBorder } from '../api/generated/types.gen';
  import type { Snippet } from 'svelte';
  import { formatInstant, formatValue } from './model';
  import { ENTSOE, capacityName, flowValue, isTradeLimit, maximumAlongFlow, outdatedCapacity, shareOfMaximum, type BorderColumn, type BorderOrder } from './europe-model';
  import { provider } from './live-text';
  import { shortZone } from './price-scale';
  // `children` are more rows. A `long` table scrolls on its own.
  let { borders, generatedAt, long = false, sorting, children }: { borders: EuropeBorder[]; generatedAt: string; long?: boolean; sorting?: { order: BorderOrder; sortBy: (column: BorderColumn) => void }; children?: Snippet } = $props();
  const signed = new Intl.NumberFormat('en-GB', { signDisplay: 'exceptZero', maximumFractionDigits: 2 });
  const mw = (value: number|null|undefined) => value == null ? '—' : formatValue(Math.round(value));
  const headers: [BorderColumn, string, string][] = [
    ['connection', 'Connection', ''], ['flow', 'Latest flow', 'MW and direction'],
    ['spread', 'Price spread', '€/MWh'], ['value', 'Flow value', '€/h'],
    ['then', 'Capacity then', 'MW, same direction'], ['latest', 'Latest capacity', 'MW → / ←'],
  ];
</script>

<div class={['table-scroll', long && 'long']}><table class="live-table"><thead><tr>
  {#each headers as [column, label, unit] (column)}
    {const direction = $derived(sorting?.order.column === column ? sorting.order.direction : undefined)}
    <th scope="col" aria-sort={direction}>
      {#if sorting}
        <button type="button" class="sort-header" onclick={() => sorting?.sortBy(column)}>
          {label} <span aria-hidden="true">{direction === 'ascending' ? '▴' : direction === 'descending' ? '▾' : '↕'}</span>
          {#if unit}<small>{unit}{column === 'latest' ? ' · sort by →' : ''}</small>{/if}
        </button>
      {:else}{label}{#if unit}<small>{unit}</small>{/if}{/if}
    </th>
  {/each}
</tr></thead>
  <tbody>{#each borders as b (b.a + b.b)}
    {const value = $derived(flowValue(b))}
    <tr><th scope="row">{shortZone(b.a)} – {shortZone(b.b)}</th>
      <td>{#if b.flow}{mw(Math.abs(b.flow.mw))}<small>{b.flow.mw >= 0 ? `${shortZone(b.a)} → ${shortZone(b.b)}` : `${shortZone(b.b)} → ${shortZone(b.a)}`} · {formatInstant(b.flow.at)} · {provider(b.flow.source ?? ENTSOE)}</small>{:else}—<small>{b.flow_status === 'pending' ? 'Not read yet' : 'Not reported'}</small>{/if}</td>
      <td>{b.price_spread == null ? '—' : signed.format(b.price_spread)}</td>
      <td>{value == null ? '—' : signed.format(value)}</td>
      <td>{mw(maximumAlongFlow(b))}{#if shareOfMaximum(b) != null}<small>flow is {shareOfMaximum(b)} % of this</small>{:else if maximumAlongFlow(b) != null && isTradeLimit(b)}<small>limits trade, not the flow</small>{/if}</td>
      <td>{#if b.capacity_kind}{mw(b.capacity_now?.a_to_b)} / {mw(b.capacity_now?.b_to_a)}<small>{capacityName[b.capacity_kind]}{outdatedCapacity(b, generatedAt) ? ` · latest, for ${formatInstant(outdatedCapacity(b, generatedAt)!)}` : ''}</small>{:else}—<small>No capacity series</small>{/if}</td></tr>
  {/each}{@render children?.()}</tbody></table></div>

<p class="notice">Price spread is the receiving zone’s price minus the sending zone’s price at the flow timestamp. Flow value multiplies this spread by the measured MW. Negative values mean power flows towards a cheaper zone. This estimate excludes losses and trading costs.</p>

<style>
  .long { overflow: auto; max-height: 560px; }
  .sort-header { background: transparent; color: inherit; border: 0; padding: 2px; font: inherit; letter-spacing: inherit; text-transform: inherit; text-align: left; cursor: pointer; }
  .sort-header:hover, th[aria-sort] .sort-header span { color: var(--accent); }
  .sort-header:focus-visible { outline: 2px solid var(--accent); }
</style>
