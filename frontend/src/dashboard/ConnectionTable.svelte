<script lang="ts">
  import type { EuropeBorder } from '../api/generated/types.gen';
  import type { Snippet } from 'svelte';
  import ScrollRegion from './ScrollRegion.svelte';
  import SortHeader from './SortHeader.svelte';
  import { formatInstant, formatValue } from './model';
  import {
    ENTSOE,
    capacityName,
    flowValue,
    isTradeLimit,
    largestFlows,
    maximumAlongFlow,
    orderedBorders,
    outdatedCapacity,
    shareOfMaximum,
    type BorderColumn,
    type BorderOrder,
  } from './europe-model';
  import { note, provider } from './live-text';
  import { shortZone } from './price-scale';
  import { preliminaryFlow } from './reading-cues';
  // `children` are more rows. A `long` table scrolls on its own.
  let {
    borders,
    generatedAt,
    long = false,
    sortable = false,
    historical = false,
    children,
  }: {
    borders: EuropeBorder[];
    generatedAt: string;
    long?: boolean;
    sortable?: boolean;
    historical?: boolean;
    children?: Snippet;
  } = $props();
  let order = $state<BorderOrder>(largestFlows);
  function sortBy(column: BorderColumn) {
    const ascending = order.column === column ? order.direction === 'descending' : column === 'connection';
    order = { column, direction: ascending ? 'ascending' : 'descending' };
  }
  let rows = $derived(sortable ? orderedBorders(borders, null, order) : borders);
  const signed = new Intl.NumberFormat('en-GB', { signDisplay: 'exceptZero', maximumFractionDigits: 2 });
  const signedWhole = new Intl.NumberFormat('en-GB', { signDisplay: 'exceptZero', maximumFractionDigits: 0 });
  const mw = (value: number | null | undefined) => (value == null ? '—' : formatValue(Math.round(value)));
  let headers = $derived<[BorderColumn, string, string][]>([
    ['connection', 'Connection', ''],
    ['flow', historical ? 'Flow at selected time' : 'Latest flow', 'MW and direction'],
    ['spread', 'Price spread', '€/MWh'],
    ['value', 'Flow value', '€/h'],
    ['then', 'Capacity then', 'MW, same direction'],
    ['latest', historical ? 'Capacity at selected time' : 'Latest capacity', 'MW → / ←'],
  ]);
</script>

<ScrollRegion className={long ? 'table-scroll long' : 'table-scroll'} maxHeight={long ? '560px' : undefined}>
  <table class="live-table">
    <thead>
      <tr>
        {#each headers as [column, label, unit] (column)}
          {const direction = $derived(sortable && order.column === column ? order.direction : undefined)}
          <SortHeader
            {label}
            {direction}
            unit={unit ? unit + (sortable && column === 'latest' ? ' · sort by →' : '') : undefined}
            sort={sortable ? () => sortBy(column) : undefined}
          />
        {/each}
      </tr>
    </thead>
    <tbody>
      {#each rows as b (b.a + b.b)}
        {const value = $derived(flowValue(b))}
        <tr>
          <th scope="row">{shortZone(b.a)} – {shortZone(b.b)}</th>
          <td>
            {#if b.flow}{mw(Math.abs(b.flow.mw))}<small>
                {b.flow.mw === 0
                  ? `${shortZone(b.a)} ↔ ${shortZone(b.b)}`
                  : b.flow.mw > 0
                    ? `${shortZone(b.a)} → ${shortZone(b.b)}`
                    : `${shortZone(b.b)} → ${shortZone(b.a)}`} · {formatInstant(b.flow.at)} · {provider(
                  b.flow.source ?? ENTSOE,
                )}{preliminaryFlow(b.flow.source) ? ' · Preliminary' : ''}
                {b.flow_status === 'stale'
                  ? historical
                    ? 'Last source refresh failed.'
                    : note('stale')
                  : ''}
              </small>{:else}—<small>
                {b.flow_status === 'pending' ? 'Not read yet' : 'Not reported'}
              </small>{/if}
          </td>
          <td>{b.price_spread == null ? '—' : signed.format(b.price_spread)}</td>
          <td>{value == null ? '—' : signedWhole.format(value)}</td>
          <td>
            {mw(maximumAlongFlow(b))}{#if shareOfMaximum(b) != null}<small>
                flow is {shareOfMaximum(b)} % of this
              </small>{:else if maximumAlongFlow(b) != null && isTradeLimit(b)}<small>
                limits trade, not the flow
              </small>{/if}
          </td>
          <td>
            {#if b.capacity_kind}{mw(b.capacity_now?.a_to_b)} / {mw(b.capacity_now?.b_to_a)}<small>
                {capacityName[b.capacity_kind]}{outdatedCapacity(b, generatedAt)
                  ? ` · latest, for ${formatInstant(outdatedCapacity(b, generatedAt)!)}`
                  : ''}
              </small>{:else}—<small>No capacity series</small>{/if}
          </td>
        </tr>
      {/each}{@render children?.()}
    </tbody>
  </table>
</ScrollRegion>

<p class="notice">
  Price spread is the receiving zone’s price minus the sending zone’s price at the flow timestamp. Flow value
  multiplies this spread by the measured MW. Negative values mean power flows towards a cheaper zone. This
  estimate excludes losses and trading costs.
</p>

{#if sortable}
  <p class="notice">
    The capacity measures are not comparable. Flow-based maximum is what one connection could carry on its
    own; the values cannot all be reached at once and must not be added. NTC is what the grid operators state
    can be traded across the border day-ahead. Offered day-ahead is what was given to the auction on borders
    without an NTC. Physical flow can exceed any of them, for example through transit flows.
  </p>
{/if}
