<script lang="ts">
  import ChoiceGroup from './ChoiceGroup.svelte';
  import { onDestroy, untrack } from 'svelte';
  import type { ZoneHistory, Credit } from '../api/generated/types.gen';
  import { getZoneHistory } from '../api/generated/sdk.gen';
  import { dashboardData, reasonOf } from '../api/client';
  import type { Theme } from './theme';
  import { formatInstant, formatValue, iso, period } from './model';
  import { historyFrames } from './history-frames';
  import type { HistoryKey, HistoryState } from './history-frames';
  import { checkedHistory, historicalBalance, historicalReadings, borderNet, uniqueCredits } from './history-model';
  import type { HistoryMetric } from './history-model';
  import { MIN_DAY_HOURS } from './balance';
  import { shortZone } from './price-scale';
  import { typeName, fromNed } from './live-power';
  import { groupSourceContexts } from './source-display';
  import SourceSummary from './SourceSummary.svelte';
  import NedCredit from './NedCredit.svelte';
  import BalanceOperator from './BalanceOperator.svelte';
  import HistoricalReadingRow from './HistoricalReadingRow.svelte';
  import HistoricalUsualDetails from './HistoricalUsualDetails.svelte';
  import PriceChart from './PriceChart.svelte';
  import ValuesDisclosure from './ValuesDisclosure.svelte';
  import HistoricalCredits from './HistoricalCredits.svelte';

  let { zone, at: selectedAt, theme, expanded=false }: {zone:string; at:number; theme:Theme; expanded?:boolean} = $props();
  let at = $derived(Math.floor(selectedAt / 3_600_000) * 3_600_000);
  let responseState = $state<{key:HistoryKey; answer:HistoryState<ZoneHistory>}|null>(null);
  const frames = historyFrames<ZoneHistory>(
    async (key,signal) => checkedHistory(await dashboardData(signal, signal => getZoneHistory({query:{zone:key.zone,at:iso(key.at)},signal})),key),
    (answer,key) => responseState = {key,answer},
  );
  $effect(() => { frames.want({zone,at}); });
  onDestroy(() => frames.close());

  // A stale selection must not flash even during the render before its effect
  // has asked for the new stored frame.
  let current = $derived(responseState?.key.zone === zone && responseState.key.at === at ? responseState.answer : null);
  let frame = $derived(current?.frame ?? null);
  let facts = $derived(frame ? historicalBalance(frame) : null);
  let pending = $derived(!current || current.pending);
  let unavailable = $derived(pending ? 'Reading stored history…' : current?.error ? reasonOf(current.error) : 'No stored values for this hour.');
  let metric = $state<HistoryMetric>(untrack(()=>expanded?'load':'generation'));
  let showDetails = $state(untrack(()=>expanded));
  const metrics = [['generation','Production'],['load','Consumption'],['exchange','Net exchange']] as const;
  let readings = $derived(frame ? historicalReadings(frame,metric) : []);
  let chartSources = $derived(uniqueCredits(readings.flatMap(r=>r.sources)));
  const signed = (value:number|null) => value === null ? '—' : (value>0 ? '+' : '')+formatValue(value);
  let from = $derived(at-24*3_600_000);
  let start = $derived(at-3_600_000);
  const direction = (value:number|null,other:string) => value===null ? `With ${other}` : value===0 ? `With ${other} · no net flow` : value>0 ? `To ${other}` : `From ${other}`;
  // Every reading's exact source remains associated with its component in the
  // footer disclosure. Only credits for content actually shown are included.
  let footerSources=$derived.by(()=>{
    const entries:{credit:Credit;context:string}[]=[];
    const add=(context:string, credit:Credit|null|undefined)=>{if(credit)entries.push({credit,context});};
    const measured=(context:string, reading:{mw:number|null;source:Credit|null}|null|undefined)=>{
      if(reading?.mw!=null && Number.isFinite(reading.mw))add(context,reading.source);
    };
    if(facts){
      for(const source of facts.selectedSources)add('Completed-hour balance',source);
      for(const source of facts.dailySources)add('Comparable-hour balance',source);
      for(const row of facts.hour.generation)measured('Production · '+typeName(row.type),row);
      if(showDetails){
        for(const flow of facts.hour.flows){
          const other=shortZone(flow.a===zone?flow.b:flow.a),value=borderNet(zone,flow);
          measured('Connection · '+direction(value,other),{mw:value,source:flow.source});
        }
        measured('Load',facts.hour.load);
        for(const row of facts.hour.storage)measured('Storage · '+typeName(row.type),row);
      }
    }
    for(const row of frame?.usual.types??[])if(row.range)add('Normal · '+typeName(row.type),row.source);
    if(showDetails)for(const source of chartSources)add('Hourly chart · '+metrics.find(([id])=>id===metric)![1],source);
    return groupSourceContexts(entries);
  });

</script>

<div class="history-details">
  <section aria-label="Historical energy balance">
    <div class="history-head">
      <h3>Energy balance · completed hour</h3>
      <p>Completed hour: {period({start:iso(start),end:iso(at)})} (end exclusive).</p>
      <p>Stored hourly means ending at this completed-hour boundary, not instant readings or later intervals.</p>
      {#if pending}<p role="status">{unavailable}</p>{:else if current?.error}<p class="warn" role="alert">{unavailable}</p>{/if}
      <button class="plain-link" type="button" disabled={pending} onclick={() => frames.refresh()}>Refresh stored readings</button>
    </div>
    {#if facts}
      <BalanceOperator panel={facts.panel} at={facts.at} difference={facts.difference} reasons={facts.reasons} showUnavailableResidual/>
      {#if !facts.comparable}<p class="warn">Known components are incomplete. In and out cannot be compared for this hour.</p>
      {:else if facts.difference !== null && Math.abs(facts.difference) > Math.max(facts.supply!,facts.demand!)*.15}<p class="warn">The difference exceeds 15% for this hour. Even comparable known scope may omit physical production, consumption or flows.</p>{/if}
      {#if facts.hour.missing.length}<p class="warn">Missing or incomplete: {facts.hour.missing.join('; ')}.</p>{/if}
      {#if facts.estimated}<p class="notice">Includes stored estimated or provisional readings.</p>{/if}
      <p class="notice">A comparable hour covers all known expected components without disclosed gaps; this does not prove that the sources report all physical production or use.</p>
      <div class="coverage-head"><h4>Last 24 completed hours</h4><span class="coverage" aria-hidden="true"><i style:width={`${facts.day.hours/24*100}%`}></i></span></div>
      <p>{facts.day.hours}/24 comparable hours, window ending {formatInstant(iso(at))}.{#if facts.day.last!==null && facts.day.last+3_600_000<at} Latest comparable hour started {formatInstant(iso(facts.day.last))}.{/if}</p>
      {#if facts.day.hours<MIN_DAY_HOURS}<p>Not enough comparable hours for a daily estimate.</p>
      {:else if facts.day.percent===null}<p>No reported turnover to compare.</p>
      {:else}
        <p class={{warn:facts.day.estimate!==null}}>In minus out: {signed(facts.day.percent)}% over the comparable hours. No missing hours are extrapolated.
          {#if facts.day.estimate}Reported {facts.day.estimate} may be too low. Other differences in flows, storage, losses or reporting could explain the gap.{:else}No persistent gap detected.{/if}</p>
        {#if facts.dayEstimated}<p>Some comparable hours include estimated or provisional readings.</p>{/if}
      {/if}
    {:else}
      <dl>{#each ['In','Out','Production','Import','Consumption','Into storage','Export','Net exchange','Not accounted for (in − out)'] as label (label)}
        <HistoricalReadingRow {label} reading={null} absent={unavailable}/>
      {/each}</dl>
      <h4>Last 24 completed hours</h4><p>Coverage unavailable: {unavailable}</p>
    {/if}
  </section>

  <section aria-label="Historical production by type">
    <h3>Production by type · completed hour</h3>
    <dl>{#if facts}{#each facts.hour.generation as r (r.type)}
      <HistoricalReadingRow label={typeName(r.type)} reading={r}/>
    {:else}<HistoricalReadingRow label="Production" reading={null} absent="No reported generation series."/>
    {/each}{:else}<HistoricalReadingRow label="Production" reading={null} absent={unavailable}/>{/if}</dl>
    <HistoricalUsualDetails usual={frame?.usual ?? null} absent={unavailable}/>
  </section>

  <details class="more-history" bind:open={showDetails}>
    <summary>More historical details</summary>
    {#if showDetails}
      <p class="notice">Completed-hour connections, hourly charts and component readings behind this balance.</p>
      <section aria-label="Historical physical connections">
        <h3>Connections · completed hour</h3>
        <dl>{#if facts}
          {#each facts.hour.flows as flow (flow.a+'-'+flow.b)}
            {const value=$derived(borderNet(zone,flow))}
            {const other=$derived(shortZone(flow.a===zone ? flow.b : flow.a))}
            <HistoricalReadingRow label={direction(value,other)} reading={{...flow,mw:value===null?null:Math.abs(value)}} absent="No measured flow for this hour."/>
          {:else}<HistoricalReadingRow label="Catalog connections" reading={null} absent="No catalog connections for this zone."/>
          {/each}
        {:else}<HistoricalReadingRow label="Physical flows" reading={null} absent={unavailable}/>{/if}</dl>
        <p class="notice">Capacity shares at an instant are not substituted for these hourly means.</p>
      </section>
      <section aria-label="Historical hourly chart">
        <div class="chart-head"><h3>Hourly history</h3><span>24 h · MW</span></div>
        <ChoiceGroup variant="history" label="Historical measure" choices={metrics.map(([value,label])=>({value,label}))} value={metric} onchoose={choice=>metric=choice}/>
        {#if frame && readings.some(r=>r.value!==null)}
          <PriceChart {readings} from={iso(from)} to={iso(at)} reference={iso(at)} referenceLabel="Shown" ink={theme} height={160}/>
        {:else}<p class="empty">{frame ? 'No comparable readings for this measure.' : unavailable}</p>{/if}
        <p class="notice">{metric==='exchange'?'Positive export, negative import. Complete incident border coverage required.':'Totals of known reported components; incomplete generation or load scope remains a gap.'} Missing intervals are not zero.</p>
        {#if frame}
          <ValuesDisclosure className="history-table" title="Hourly values as a table (24)" scrollClass="scroll" label="Historical hourly values" maxHeight="240px" fontSize="12px"><table>
              <thead><tr><th scope="col">Interval, Swedish time</th><th scope="col">MW</th><th scope="col">Status</th><th scope="col">Sources</th></tr></thead>
              <tbody>{#each readings as r (r.start)}<tr><th scope="row">{period(r)}</th><td>{r.value===null?'—':metric==='exchange'?signed(r.value):formatValue(r.value)}</td><td>{r.value===null?'Unavailable':r.quality==='estimated'?'Estimated':'Reported'}</td><td>{#if r.value!==null && !r.sources.length}Not stated{:else}<HistoricalCredits sources={r.sources} compact/>{/if}</td></tr>{/each}</tbody>
            </table></ValuesDisclosure>
        {/if}
      </section>
      <section aria-label="Historical consumption and storage">
        <h3>Consumption and storage · completed hour</h3>
        <dl><HistoricalReadingRow label="Load" reading={facts?.hour.load ?? null} absent={facts?'No load reading for this hour.':unavailable}/>
          {#if facts}{#each facts.hour.storage as r (r.type)}<HistoricalReadingRow label={typeName(r.type)} reading={r}/>
          {:else}<HistoricalReadingRow label="Into storage" reading={null} absent="No storage series reported in this window; not a measured zero."/>
          {/each}{:else}<HistoricalReadingRow label="Into storage" reading={null} absent={unavailable}/>{/if}</dl>
      </section>
      <section aria-label="Other historical statistics">
        <h3>Other historical statistics</h3>
        <dl>
          <HistoricalReadingRow label="Station readings" reading={null} absent="No stored historical station readings in this view."/>
          <HistoricalReadingRow label="Monthly and settled statistics" reading={null} absent="Different reporting periods; not substituted for this hour."/>
        </dl>
      </section>
    {/if}
  </details>
  {#if footerSources.length}<div class="source-footer" aria-label="Completed-hour data sources">
    <SourceSummary label="Completed-hour reading sources" entries={footerSources} grouped/>
    {#if fromNed(footerSources.map(entry=>entry.credit))}<NedCredit/>{/if}
  </div>{/if}
</div>
<style>
  .history-details { font-size:12px; }
  .source-footer { border-top:1px solid var(--line); margin-top:10px; padding-top:6px; }
  .history-head { margin:0 0 6px; }
  .history-head button { font-size:11px; }
  h3 { font-size:13px; margin:0 0 6px; }
  h4 { font-size:12px; margin:0; }
  section { border-top:1px solid var(--line); margin-top:12px; padding-top:9px; }
  dl { margin:0; }
  p,.notice { color:var(--muted); font-size:11px; line-height:1.45; margin:4px 0; }
  p.warn { color:var(--map-warn); }
  .coverage-head,.chart-head { display:flex; justify-content:space-between; align-items:baseline; gap:8px; margin-top:8px; }
  .coverage { width:80px; height:5px; background:var(--track); border-radius:3px; overflow:hidden; }
  .coverage i { display:block; height:100%; background:var(--accent); }
  .chart-head span { font-size:11px; color:var(--muted); }
  .empty { margin:10px 0; }
  summary { cursor:pointer; font-size:12px; min-height:28px; }
  .more-history { border-top:1px solid var(--line); margin-top:12px; padding-top:7px; }
  .more-history > summary { min-height:34px; padding:7px 0; font-weight:650; }
  .more-history > summary:focus-visible { outline:2px solid var(--accent); outline-offset:2px; border-radius:3px; }
  table { width:100%; border-collapse:collapse; font-size:11px; font-variant-numeric:tabular-nums; }
  th,td { text-align:left; font-weight:400; padding:5px 5px 5px 0; border-bottom:1px solid var(--line); }
  thead th { position:sticky; top:0; background:var(--card); font-weight:600; }
</style>
