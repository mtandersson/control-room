<script lang="ts">
  import type { FlowSeries, Production, Usual } from '../api/generated/types.gen';
  import { formatInstant, formatValue } from './model';
  import { MIN_DAY_HOURS, incomplete, sums, zoneBalance } from './balance';
  import { blamed, latestMix, listed } from './live-power';
  let { zone, production, usual, flows, error, now, flowStale }: { now: number; flowStale: boolean; zone: string; production: Production|null; usual: Usual|null; flows: FlowSeries[]|null; error: string } = $props();
  let balance = $derived(production?.zone === zone && flows ? zoneBalance(zone, production, flows, now) : null);
  let rows = $derived(balance ? [
    { name: 'Production', group: 'in', part: balance.production },
    { name: 'Import', group: 'in', part: balance.imports },
    { name: 'Consumption', group: 'out', part: balance.load },
    { name: 'Into storage', group: 'out', part: balance.storage },
    { name: 'Export', group: 'out', part: balance.exports },
  ].filter(r => r.part || r.name !== 'Into storage') : []);
  let day = $derived(balance?.day);
  let total = $derived(balance && sums(balance));
  let mix = $derived(production ? latestMix(production, usual) : null);
  let blame = $derived(mix && balance?.difference ? blamed(mix.silent, -balance.difference) : null);
  // One scale for all bars, so that the two sums can be compared.
  let largest = $derived(Math.max(1, total?.in ?? 0, total?.out ?? 0, ...rows.map(r => r.part?.mw ?? 0)));
  const share = (mw: number) => `${Math.max(0, mw) / largest * 100}%`;
  const time = (ms: number) => formatInstant(new Date(ms).toISOString());
  const signed = (mw: number) => `${mw >= .5 ? '+' : ''}${formatValue(Math.round(mw))}`;
  let stale = $derived(!!error || flowStale || production?.generation_status === 'stale' || production?.consumption_status === 'stale');
</script>
<section aria-label="Energy balance">
  <div class="head"><h3>Energy balance</h3>{#if balance?.at != null}<span>MW, hour from {time(balance.at)}</span>{:else if balance}<span>MW, hourly means</span>{/if}</div>
  {#if balance && rows.some(r => r.part)}
    {#each [['in', 'In'], ['out', 'Out']] as const as [group, title] (group)}
      <div class="group">
        <div class="row sum"><h4>{title}</h4>{#if total}<span class="track"><i style:width={share(total[group])}></i></span><strong>{formatValue(Math.round(total[group]))}</strong>{/if}</div>
        <ul>{#each rows.filter(r => r.group === group) as row (row.name)}
          <li class="row"><span>{row.name}</span><span class="track"><i style:width={share(row.part?.mw ?? 0)}></i></span><span class="mw">{row.part ? formatValue(Math.round(row.part.mw)) : '—'}</span>
            {#if balance.at === null && row.part}<small>hour from {time(row.part.at)}</small>{/if}</li>
        {/each}</ul>
      </div>
    {/each}
    {#if balance.difference !== null}
      <p class="difference"><span>Not accounted for (in − out)</span><strong>{signed(balance.difference)}</strong></p>
      {#if incomplete(balance) && !balance.missing.length && blame}<p class="warn">Production may be low in this hour: the source has not reported {listed(blame.names)}{blame.since ? ` since ${formatInstant(blame.since)}` : ' for some time'}.</p>
      {:else if incomplete(balance)}<p class="warn">The difference exceeds 15% for this hour. Production, consumption or flows may be incomplete.</p>{/if}
    {:else}
      <p>{!balance.load ? 'No consumption values for this zone' : balance.loadLacks ? 'Consumption is not for the whole zone' : !balance.production ? 'No production values for this zone' : !balance.imports ? 'No flows read for this zone yet' : 'The parts have no hour in common'}, so in and out cannot be compared.</p>
    {/if}
    {#if balance.lacks}<p class="warn">Production is incomplete: {balance.lacks}.</p>{/if}
    {#if balance.loadLacks && balance.load}<p class="warn">Consumption is incomplete, without {balance.loadLacks}.</p>{/if}
    {#if balance.missing.length}<p>Not reported for the hour shown: {balance.missing.join(', ')}.</p>{/if}
  {:else}
    <p>{error || (balance ? 'No values for this zone.' : 'Reading production and flows…')}</p>
  {/if}
  {#if day}
    <h4 class="day">Last 24 hours</h4>
    <p>{day.hours}/24 complete hours compared, window ending {time(day.end)}.{#if day.last !== null && day.last + 3_600_000 < day.end} Latest comparable hour started {time(day.last)}.{/if}</p>
    {#if stale}<p>Last refresh failed; showing earlier values. No daily estimate.</p>
    {:else if day.hours < MIN_DAY_HOURS}<p>Not enough matching production, consumption and flow data for a daily estimate.</p>
    {:else if day.percent === null}<p>No reported turnover to compare.</p>
    {:else}
      <p class={{ warn: day.estimate !== null }}>In minus out: {day.percent > 0 ? '+' : ''}{formatValue(day.percent)}% over the compared hours.
        {#if day.estimate}Reported {day.estimate} may be too low. This is an estimate; flows, storage, losses or other reporting differences could also explain the gap.
        {:else}No persistent gap detected.{/if}</p>
    {/if}
  {/if}
</section>
<style>
  .head { display:flex; justify-content:space-between; align-items:baseline; gap:8px; margin:12px 0 4px; }
  h3 { font-size:13px; margin:0; }
  .head span, p { font-size:11px; color:var(--muted); margin:4px 0 0; }
  .day { margin-top:12px; }
  .group { margin-top:10px; }
  .row { display:grid; grid-template-columns:90px minmax(0,1fr) 56px; gap:0 8px; align-items:center; font-size:12px; padding:2px 0; }
  .sum { padding-bottom:4px; margin-bottom:2px; border-bottom:1px solid var(--line); }
  h4, .sum strong { font-size:14px; line-height:1.3; font-weight:700; margin:0; }
  ul { list-style:none; margin:0; padding:0; }
  li > span:first-child { padding-left:10px; color:var(--muted); }
  li small { grid-column:2 / -1; color:var(--muted); }
  .track { height:6px; border-radius:4px; background:var(--track); overflow:hidden; }
  i { display:block; height:100%; background:var(--accent); opacity:.6; }
  .sum .track { height:10px; }
  .sum i { opacity:1; }
  strong, .mw { text-align:right; font-variant-numeric:tabular-nums; }
  .difference { display:flex; justify-content:space-between; font-size:12px; color:inherit; border-top:1px solid var(--line); margin-top:10px; padding-top:6px; }
  .warn { color:var(--map-warn); }
</style>
