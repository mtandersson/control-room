<script lang="ts">
  import type { Snippet } from 'svelte';
  import { formatInstant, formatValue } from './model';
  import { ENTSOE, capacityName, maximumAlongFlow, outdatedCapacity, shareOfMaximum } from './europe-model';
  import type { EuropeBorder } from './europe-model';
  import { provider } from './live-text';
  import { shortZone } from './price-scale';
  // `children` are more rows. A `long` table scrolls on its own.
  let { borders, generatedAt, long = false, children }: { borders: EuropeBorder[]; generatedAt: string; long?: boolean; children?: Snippet } = $props();
  const mw = (value: number|null|undefined) => value == null ? '—' : formatValue(Math.round(value));
</script>

<div class={['table-scroll', long && 'long']}><table class="live-table"><thead><tr><th>Connection</th><th>Latest flow<small>MW and direction</small></th><th>Capacity then<small>MW, same direction</small></th><th>Latest capacity<small>MW → / ←</small></th></tr></thead>
  <tbody>{#each borders as b (b.a + b.b)}
    <tr><th scope="row">{shortZone(b.a)} – {shortZone(b.b)}</th>
      <td>{#if b.flow}{mw(Math.abs(b.flow.mw))}<small>{b.flow.mw >= 0 ? `${shortZone(b.a)} → ${shortZone(b.b)}` : `${shortZone(b.b)} → ${shortZone(b.a)}`} · {formatInstant(b.flow.at)} · {provider(b.flow.source ?? ENTSOE)}</small>{:else}—<small>{b.flow_status === 'pending' ? 'Not read yet' : 'Not reported'}</small>{/if}</td>
      <td>{mw(maximumAlongFlow(b))}{#if shareOfMaximum(b) != null}<small>flow is {shareOfMaximum(b)} % of this</small>{/if}</td>
      <td>{#if b.capacity_kind}{mw(b.capacity_now?.a_to_b)} / {mw(b.capacity_now?.b_to_a)}<small>{capacityName[b.capacity_kind]}{outdatedCapacity(b, generatedAt) ? ` · latest, for ${formatInstant(outdatedCapacity(b, generatedAt)!)}` : ''}</small>{:else}—<small>No capacity series</small>{/if}</td></tr>
  {/each}{@render children?.()}</tbody></table></div>

<style>
  .long { overflow: auto; max-height: 560px; }
</style>
