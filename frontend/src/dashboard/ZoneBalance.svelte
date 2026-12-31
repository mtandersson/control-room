<script lang="ts">
  import type { FlowSeries, Production, Usual } from '../api/generated/types.gen';
  import { formatInstant, formatValue } from './model';
  import { MIN_DAY_HOURS, incomplete, zoneBalance } from './balance';
  import { balancePanel } from './balance-panel';
  import { blamed, latestMix, listed } from './live-power';
  let { zone, production, usual, flows, error, now, flowStale }: { now: number; flowStale: boolean; zone: string; production: Production|null; usual: Usual|null; flows: FlowSeries[]|null; error: string } = $props();
  let balance = $derived(production?.zone === zone && flows ? zoneBalance(zone, production, flows, now) : null);
  let day = $derived(balance?.day);
  let mix = $derived(production ? latestMix(production, usual) : null);
  let blame = $derived(mix && balance?.difference ? blamed(mix.silent, -balance.difference) : null);
  const time = (ms: number) => formatInstant(new Date(ms).toISOString());
  const signed = (mw: number) => `${mw > 0 ? '+' : ''}${formatValue(mw)}`;
  let stale = $derived(!!error || flowStale || production?.generation_status === 'stale' || production?.consumption_status === 'stale');
  let waiting = $derived(production?.generation_status !== 'ok' || production?.consumption_status !== 'ok');
  let panel = $derived(balance && balancePanel(balance, stale, waiting, !!flows?.length));
</script>
<section aria-label="Energy balance">
  <div class="head"><h3>Energy balance</h3>{#if balance?.at != null}<span>Hour from {time(balance.at)} · MW</span>{:else if balance}<span>Hourly means · MW</span>{/if}</div>
  {#if balance && panel && panel.groups.some(group => group.parts.some(part => part.reading))}
    {#if stale}<p class="warn">Earlier readings; last refresh failed.</p>{:else if waiting}<p>Awaiting an updated reading.</p>{/if}
    {#if balance.at !== null && panel.partial}<p class="warn">Reported totals only; some readings are incomplete.</p>{/if}
    <div class="operator">
      <div class="totals">
        {#if panel.comparable}<p class="scale">{panel.scale === 0 ? 'Shared scale · no reported turnover' : `Shared scale · 0–${formatValue(panel.scale!)} MW`}</p>{/if}
        {#each panel.groups as group (group.key)}
          <div class="group" role="group" aria-label={group.key === 'in' ? 'Inflow' : 'Outflow'}>
            <div class="sum"><h4>{group.label} <span>reported</span></h4><strong>{group.total === null ? '—' : formatValue(group.total)}</strong><small>MW</small></div>
            <div class="detail">
              {#if panel.comparable}
                <div class="track" aria-hidden="true">
                  {#each group.parts as part (part.key)}
                    {#if part.reading && part.reading.mw > 0}<i class={part.key} style:width={`${panel.share(part.reading.mw)}%`}></i>{/if}
                  {/each}
                </div>
              {/if}
              <ul>{#each group.parts as part (part.key)}
                <li><span class="swatch {part.key}" aria-hidden="true"></span><span>{part.label}</span><strong>{part.reading ? formatValue(part.reading.mw) : '—'}</strong>
                  {#if balance.at === null && part.reading}<small>Hour from {time(part.reading.at)}</small>
                  {:else if !part.reading}<small>Not reported</small>{/if}
                </li>
              {/each}</ul>
            </div>
          </div>
        {/each}
      </div>
      <div class="exchange" role="group" aria-label="Net exchange">
        <h4>Net exchange</h4>
        <strong class="net">{panel.net === null ? '—' : signed(panel.net)} <small>MW</small></strong>
        <p>{panel.netStatus}</p>
        <p class="formula">Export − import</p>
        {#if balance.difference !== null}
          <div class="residual"><span>Not accounted for (in − out)</span><strong>{signed(balance.difference)} MW</strong></div>
        {/if}
      </div>
    </div>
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
  {#if day}
    <div class="day"><h4>Last 24 hours</h4><span class="coverage" aria-hidden="true"><i style:width={`${day.hours / 24 * 100}%`}></i></span></div>
    <p>{day.hours}/24 complete hours compared, window ending {time(day.end)}.{#if day.last !== null && day.last + 3_600_000 < day.end} Latest comparable hour started {time(day.last)}.{/if}</p>
    {#if stale}<p>Last refresh failed; showing earlier values. No daily estimate.</p>
    {:else if day.hours < MIN_DAY_HOURS}<p>Not enough matching production, consumption and flow data for a daily estimate.</p>
    {:else if waiting}<p>Awaiting an updated reading. No daily estimate.</p>
    {:else if day.percent === null}<p>No reported turnover to compare.</p>
    {:else}
      <p class={{ warn: day.estimate !== null }}>In minus out: {day.percent > 0 ? '+' : ''}{formatValue(day.percent)}% over the compared hours.
        {#if day.estimate}Reported {day.estimate} may be too low. This is an estimate; flows, storage, losses or other reporting differences could also explain the gap.
        {:else}No persistent gap detected.{/if}</p>
    {/if}
  {/if}
</section>
<style>
  section {
    container-type:inline-size;
    --balance-production:var(--accent);
    --balance-imports:color-mix(in srgb, var(--accent) 55%, var(--normal) 45%);
    --balance-load:var(--muted);
    --balance-storage:color-mix(in srgb, var(--muted) 50%, var(--normal) 50%);
    --balance-exports:color-mix(in srgb, var(--muted) 70%, var(--track) 30%);
  }
  .head { display:flex; flex-wrap:wrap; justify-content:space-between; align-items:baseline; gap:4px 8px; margin:12px 0 8px; }
  h3 { font-size:14px; margin:0; }
  .head span, p { font-size:11px; color:var(--muted); margin:4px 0 0; line-height:1.45; }
  .operator { display:grid; grid-template-columns:minmax(0,1fr) minmax(130px,.38fr); gap:12px; margin-top:8px; align-items:stretch; }
  .totals { min-width:0; }
  .scale { text-align:right; font-size:10px; margin:0 0 4px; }
  .group { display:grid; grid-template-columns:clamp(90px,23cqi,145px) minmax(0,1fr); align-items:start; gap:10px; padding:7px 0; }
  .group + .group { border-top:1px solid var(--line); }
  .sum { display:flex; flex-wrap:wrap; column-gap:4px; align-items:baseline; font-variant-numeric:tabular-nums; min-width:0; }
  h4 { font-size:12px; font-weight:650; margin:0; }
  .sum h4 { flex-basis:100%; color:var(--muted); font-size:11px; text-transform:uppercase; letter-spacing:.06em; margin-bottom:2px; }
  .sum h4 span { font-size:9px; font-weight:400; text-transform:none; letter-spacing:0; }
  .sum strong { font-size:clamp(17px,3cqi,23px); line-height:1.15; overflow-wrap:anywhere; }
  small { font-size:10px; color:var(--muted); font-weight:400; }
  .detail { min-width:0; padding-top:2px; }
  .track { height:14px; border-radius:4px; background:var(--track); overflow:hidden; display:flex; }
  .track i { display:block; height:100%; flex:none; }
  .track i + i { box-shadow:inset 1px 0 var(--card); }
  .production { background:var(--balance-production); }
  .imports { background:var(--balance-imports); }
  .load { background:var(--balance-load); }
  .storage { background:var(--balance-storage); }
  .exports { background:var(--balance-exports); }
  ul { list-style:none; margin:6px 0 0; padding:0; display:grid; gap:3px; grid-template-columns:repeat(auto-fit,minmax(min(126px,100%),1fr)); }
  li { display:grid; grid-template-columns:7px minmax(0,1fr) auto; align-items:baseline; gap:1px 4px; font-size:11px; color:var(--muted); }
  li strong { color:var(--normal); font-variant-numeric:tabular-nums; font-size:11px; font-weight:600; }
  li small { grid-column:2 / -1; }
  .swatch { width:7px; height:7px; border-radius:2px; align-self:center; }
  .exchange { background:var(--track); border:1px solid var(--line); border-radius:7px; padding:12px; display:flex; flex-direction:column; justify-content:center; min-width:0; }
  .exchange h4 { color:var(--muted); }
  .net { font-size:clamp(22px,4cqi,32px); line-height:1.15; font-variant-numeric:tabular-nums; margin-top:5px; overflow-wrap:anywhere; }
  .net small { font-size:11px; }
  .exchange p { color:var(--normal); font-weight:600; font-size:12px; }
  .exchange .formula { font-size:10px; color:var(--muted); font-weight:400; }
  .residual { display:flex; flex-wrap:wrap; justify-content:space-between; gap:4px; border-top:1px solid var(--line); padding-top:7px; margin-top:10px; font-size:11px; color:var(--muted); }
  .residual strong { font-variant-numeric:tabular-nums; color:var(--normal); }
  .day { display:flex; align-items:center; justify-content:space-between; gap:12px; margin-top:10px; border-top:1px solid var(--line); padding-top:8px; }
  .coverage { width:84px; height:5px; border-radius:3px; overflow:hidden; background:var(--track); }
  .coverage i { display:block; height:100%; background:var(--accent); }
  .warn { color:var(--map-warn); }
  @container (max-width:480px) {
    .operator { grid-template-columns:minmax(0,1fr); gap:8px; }
    .exchange { padding:8px 10px; }
  }
  @container (max-width:260px) {
    .group { grid-template-columns:minmax(0,1fr); gap:5px; }
    .sum h4 { flex-basis:auto; margin:0; }
  }
</style>
