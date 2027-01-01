<script lang="ts">
  import type { FlowSeries, Production, Usual, ZoneHistory } from '../api/generated/types.gen';
  import { formatInstant, formatValue } from './model';
  import { MIN_DAY_HOURS, incomplete, zoneBalance } from './balance';
  import BalanceOperator from './BalanceOperator.svelte';
  import { balancePanel } from './balance-panel';
  import { blamed, latestMix, listed } from './live-power';
  import { historicalBalance } from './history-model';
  let { zone, production, usual, flows, error, now, flowStale, historical = null }: { now: number; flowStale: boolean; zone: string; production: Production|null; usual: Usual|null; flows: FlowSeries[]|null; error: string; historical?:{at:number;frame:ZoneHistory|null;message:string;error?:string}|null } = $props();
  let balance = $derived(production?.zone === zone && flows ? zoneBalance(zone, production, flows, now) : null);
  let stored = $derived(historical?.frame ? historicalBalance(historical.frame) : null);
  let day = $derived(historical ? stored?.day : balance?.day);
  let mix = $derived(production ? latestMix(production, usual) : null);
  let blame = $derived(mix && balance?.difference ? blamed(mix.silent, -balance.difference) : null);
  const time = (ms: number) => formatInstant(new Date(ms).toISOString());
  let stale = $derived(!!error || flowStale || production?.generation_status === 'stale' || production?.consumption_status === 'stale');
  let waiting = $derived(production?.generation_status !== 'ok' || production?.consumption_status !== 'ok');
  let panel = $derived(balance && balancePanel(balance, stale, waiting, !!flows?.length));
</script>
<section aria-label="Energy balance">
  <div class="head"><h3>Energy balance</h3>{#if historical}<span title={`Stored hourly means ending ${time(historical.at)} (end exclusive)`}>Hour from {time(historical.at-3_600_000)} · MW</span>{:else if balance?.at != null}<span>Hour from {time(balance.at)} · MW</span>{:else if balance}<span>Hourly means · MW</span>{/if}</div>
  {#if historical}
    {#if stored}
      <BalanceOperator panel={stored.panel} at={stored.at} difference={stored.difference} reasons={stored.reasons} showUnavailableResidual/>
      {#if !stored.comparable}<p class="warn">Known components are incomplete. In and out cannot be compared for this hour.</p>
      {:else if stored.difference !== null && Math.abs(stored.difference) > Math.max(stored.supply!,stored.demand!)*.15}<p class="warn">The difference exceeds 15% for this hour. Even comparable known scope may omit physical production, consumption or flows.</p>{/if}
      {#if stored.hour.missing.length}<p>Not reported or incomplete: {stored.hour.missing.join('; ')}.</p>{/if}
      {#if stored.estimated}<p>Includes estimated or provisional readings.</p>{/if}
    {:else}
      <p role={historical.error ? 'alert' : 'status'}>{historical.message || 'No stored values for this completed hour.'}</p>
    {/if}
  {:else if balance && panel && panel.groups.some(group => group.parts.some(part => part.reading))}
    {#if stale}<p class="warn">Earlier readings; last refresh failed.</p>{:else if waiting}<p>Awaiting an updated reading.</p>{/if}
    {#if balance.at !== null && panel.partial}<p class="warn">Reported totals only; some readings are incomplete.</p>{/if}
    <BalanceOperator {panel} at={balance.at} difference={balance.difference}/>
    {#if balance.difference !== null}
      {#if incomplete(balance) && !balance.missing.length && blame}<p class="warn">Production may be low in this hour: the source has not reported {listed(blame.names)}{blame.since ? ` since ${formatInstant(blame.since)}` : ' for some time'}.</p>
      {:else if incomplete(balance)}<p class="warn">The difference exceeds 15% for this hour. Production, consumption or flows may be incomplete.</p>{/if}
    {:else}
      <p>{!balance.load ? 'No consumption values for this zone' : balance.loadLacks ? 'Consumption is not for the whole zone' : !balance.production ? 'No production values for this zone' : !balance.imports ? 'No flows read for this zone yet' : 'The parts have no hour in common'}, so in and out cannot be compared.</p>
    {/if}
    {#if balance.lacks}<p class="warn">Production is incomplete: {balance.lacks}.</p>{/if}
    {#if balance.loadLacks && balance.load}<p class="warn">Consumption is incomplete, without {balance.loadLacks}.</p>{/if}
    {#if balance.missing.length}<p>Not reported for the hour shown: {balance.missing.join(', ')}.</p>{/if}
  {:else}
    <p>{error || (production?.generation_status === 'pending' || production?.consumption_status === 'pending' ? 'Awaiting the first power readings…' : balance ? 'No values for this zone.' : 'Reading production and flows…')}</p>
  {/if}
  {#if !historical && production?.unverified_hours?.length}<p class="warn">Unverified legacy Grid intervals excluded from confirmed energy totals. Inspect raw readings in Data.</p>{/if}
  {#if day}
    <div class="day"><h4>Last 24 hours</h4><span class="coverage" aria-hidden="true"><i style:width={`${day.hours / 24 * 100}%`}></i></span></div>
    <p>{day.hours}/24 {historical ? 'comparable hours' : 'complete hours compared'}, window ending {time(day.end)}.{#if day.last !== null && day.last + 3_600_000 < day.end} Latest comparable hour started {time(day.last)}.{/if}</p>
    {#if !historical && stale}<p>Last refresh failed; showing earlier values. No daily estimate.</p>
    {:else if day.hours < MIN_DAY_HOURS}<p>Not enough matching production, consumption and flow data for a daily estimate.</p>
    {:else if !historical && waiting}<p>Awaiting an updated reading. No daily estimate.</p>
    {:else if day.percent === null}<p>No reported turnover to compare.</p>
    {:else}
      <p class={{ warn: day.estimate !== null }}>In minus out: {day.percent > 0 ? '+' : ''}{formatValue(day.percent)}% over the compared hours.{historical ? ' No missing hours are extrapolated.' : ''}
        {#if day.estimate}Reported {day.estimate} may be too low. This is an estimate; flows, storage, losses or other reporting differences could also explain the gap.
        {:else}No persistent gap detected.{/if}</p>
    {/if}
    {#if stored?.dayEstimated}<p>Some comparable hours include estimated or provisional readings.</p>{/if}
  {:else if historical}
    <div class="day"><h4>Last 24 hours</h4><span class="coverage" aria-hidden="true"></span></div>
    <p>Coverage unavailable.</p>
  {/if}
</section>
<style>
  h4 { font-size:12px; font-weight:650; margin:0; }
  .head { display:flex; flex-wrap:wrap; justify-content:space-between; align-items:baseline; gap:4px 8px; margin:12px 0 8px; }
  h3 { font-size:14px; margin:0; }
  .head span, p { font-size:11px; color:var(--muted); margin:4px 0 0; line-height:1.45; }
  .day { display:flex; align-items:center; justify-content:space-between; gap:12px; margin-top:10px; border-top:1px solid var(--line); padding-top:8px; }
  .coverage { width:84px; height:5px; border-radius:3px; overflow:hidden; background:var(--track); }
  .coverage i { display:block; height:100%; background:var(--accent); }
  .warn { color:var(--map-warn); }
</style>
