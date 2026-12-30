<script lang="ts">
  import EuropeFlows from './EuropeFlows.svelte';
  import { capacityOf } from './price-scale';
  import { formatInstant } from './model';
  import { maximumInFlowDirection } from './live-model';
  import { note, provider, rounded } from './live-text';
  import type { LiveData } from './live-data.svelte';
  let { data }: { data: LiveData } = $props();
</script>

{#if !data.snapshot}
  {#if !data.error}<p role="status">Fetching from the sources…</p>{/if}
{:else}
  <section class="panel" aria-labelledby="borders-title">
    <h2 id="borders-title">Flows and transfer capacity</h2>
    <p class="notice">{note(data.snapshot.flow_status) && `Flows: ${note(data.snapshot.flow_status)}`} {data.snapshot.fingrid_status && note(data.snapshot.fingrid_status) ? `Fingrid: ${note(data.snapshot.fingrid_status)}` : ''} {note(data.snapshot.energinet_status) && `Energinet: ${note(data.snapshot.energinet_status)}`} {note(data.snapshot.capacity_status) && `Capacity: ${note(data.snapshot.capacity_status)}`}</p>
    <div class="table-scroll"><table class="live-table"><thead><tr><th>Connection</th><th>Latest flow<small>MW and direction</small></th><th>Maximum then<small>MW, same direction</small></th><th>Used<small>of that maximum</small></th><th>Maximum now<small>MW → / ←</small></th></tr></thead>
      <tbody>{#each data.snapshot.borders as border (border.a + border.b + (border.link ?? ''))}
        <tr><th scope="row">{border.a} – {border.b}{#if border.link}<small>{border.link}</small>{/if}</th>
          <td>{#if border.flow}{rounded(Math.abs(border.flow.mw))}<small>{border.flow.mw >= 0 ? `${border.a} → ${border.b}` : `${border.b} → ${border.a}`} · {formatInstant(border.flow.at)} · {provider(border.flow_source)}</small>{:else}—<small>{border.link ? 'Included in the pair above' : data.snapshot.flow_status === 'pending' ? 'Not read yet' : 'Not reported'}</small>{/if}</td>
          <td>{rounded(maximumInFlowDirection(border))}</td>
          <td>{capacityOf(border.flow, maximumInFlowDirection(border), 'nordic')?.share ?? '—'}{capacityOf(border.flow, maximumInFlowDirection(border), 'nordic') ? ' %' : ''}</td>
          <td>{rounded(border.capacity_now?.a_to_b)} / {rounded(border.capacity_now?.b_to_a)}</td></tr>
      {/each}</tbody></table></div>
    <p class="notice">Maximum is JAO's flow-based maximum exchange for one connection on its own. The values cannot all be reached at once and must not be added together.</p>
  </section>
  {#if data.europe}<EuropeFlows snapshot={data.europe} zone={data.zoneId} label={data.zoneLabel}/>{/if}
{/if}

<style>
  section { margin-bottom: 14px; }
</style>
