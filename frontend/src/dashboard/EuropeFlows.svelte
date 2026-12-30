<script lang="ts">
  import { formatInstant, formatValue } from './model';
  import { capacityName, maximumAlongFlow, orderedBorders, outdatedCapacity, shareOfMaximum } from './europe-model';
  import type { EuropeSnapshot } from './europe-model';
  import { shortZone } from './price-scale';
  let { snapshot, zone, label }: { snapshot: EuropeSnapshot; zone: string; label: string } = $props();
  let onlyZone = $state(false);
  let borders = $derived(orderedBorders(snapshot.borders, onlyZone ? zone : null));
  const mw = (value: number|null|undefined) => value == null ? '—' : formatValue(Math.round(value));
</script>

<section class="panel europe-flows" aria-labelledby="europe-flows">
  <div class="section-header"><h2 id="europe-flows">Europe · flows and transfer capacity</h2><label class="sort"><input type="checkbox" bind:checked={onlyZone}> Only {label}</label></div>
  <div class="table-scroll"><table><thead><tr><th>Connection</th><th>Latest flow (MW)</th><th>Capacity then (MW)</th><th>Latest capacity (MW → / ←)</th></tr></thead>
    <tbody>{#each borders as b (b.a + b.b)}
      <tr><th scope="row">{shortZone(b.a)} – {shortZone(b.b)}</th>
        <td>{#if b.flow}{mw(Math.abs(b.flow.mw))}<small>{b.flow.mw >= 0 ? `${shortZone(b.a)} → ${shortZone(b.b)}` : `${shortZone(b.b)} → ${shortZone(b.a)}`} · {formatInstant(b.flow.at)}</small>{:else}—<small>{b.flow_status === 'pending' ? 'Not read yet' : 'Not reported'}</small>{/if}</td>
        <td>{mw(maximumAlongFlow(b))}{#if shareOfMaximum(b) != null}<small>flow is {shareOfMaximum(b)} % of this</small>{/if}</td>
        <td>{#if b.capacity_kind}{mw(b.capacity_now?.a_to_b)} / {mw(b.capacity_now?.b_to_a)}<small>{capacityName[b.capacity_kind]}{outdatedCapacity(b, snapshot.generated_at) ? ` · latest, for ${formatInstant(outdatedCapacity(b, snapshot.generated_at)!)}` : ''}</small>{:else}—<small>No capacity series</small>{/if}</td></tr>
    {/each}</tbody></table></div>
  <p class="notice">The capacity measures are not comparable. Flow-based maximum is what one connection could carry on its own; the values cannot all be reached at once and must not be added. NTC is what the grid operators state can be traded across the border day-ahead. Offered day-ahead is what was given to the auction on borders without an NTC. Physical flow can exceed any of them, for example through transit flows.</p>
  <ul>{#each snapshot.sources as source (source.attribution)}<li><a href={source.source} rel="noreferrer" target="_blank">{source.attribution}</a> (<a href={source.terms} rel="noreferrer" target="_blank">terms</a>)</li>{/each}</ul>
</section>

<style>
  .europe-flows { margin-bottom: 14px; }
  .table-scroll { overflow: auto; max-height: 560px; }
  td small { display: block; color: var(--muted); font-size: 11px; }
  li { margin: 4px 0; font-size: 12px; }
</style>
