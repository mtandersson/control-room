<script lang="ts">
  import { onMount } from 'svelte';
  import EnergyMap from './EnergyMap.svelte';
  import SeriesChart from './PriceChart.svelte';
  import { formatDay, formatInstant, formatClockRange, period, getJson, iso, direction } from './model';
  import type { Reading } from './model';
  import { zoneList, isGeometryZone } from './geometry';
  import { acceptedSnapshot, ageLabel, align, historyIdentity, defaultCoverage, formatPoint, historyMap, HISTORY_EPOCH, inputTime, latestReported, pointReading, providerName, sourceLink, usableCoverage, utcInput, validHistoryPage, validTime, windowFor } from './history-model';
  import type { Capabilities, HistoryPage, HistorySnapshot, Point } from './history-model';
  import './dashboard.css';
  let {capabilities, capabilityEpoch, refreshing, refreshRetained, openDemo}: {capabilities:Capabilities;capabilityEpoch:number;refreshing:boolean;refreshRetained:()=>void;openDemo:()=>void}=$props();
  let coverage = $derived(usableCoverage(capabilities));
  let seriesId = $state('');
  let at = $state('');
  let zone = $state('SE4');
  let hours = $state<6|24>(24);
  let initialized = $state(false);
  let snapshotResult = $state<{value:HistorySnapshot;at:string;asOf:string;epoch:number}|null>(null);
  let seriesResult = $state<{value:Point[];id:string;from:string;to:string;asOf:string;epoch:number}|null>(null);
  let snapshotError = $state('');
  let seriesError = $state('');
  let snapshotLoading = $state(false);
  let seriesLoading = $state(false);
  let copied = $state(false);
  let invalidTime = $state(false);
  let selected = $derived(coverage.find(entry=>entry.series.id===seriesId));
  let selectionAllowed = $derived(!!selected);
  let provider = $derived(selected?.series.provider??'');
  let identity = $derived(selected?historyIdentity(selected.series):null);
  let group = $derived(identity?.group??'');
  let named = $derived(identity?.named===true);
  let sourceLabel = $derived(identity?.product?.label??providerName(provider));
  let region = $derived(named?'europe' as const:'nordic' as const);
  let hasNamedCoverage = $derived(coverage.some(entry=>historyIdentity(entry.series)?.named));
  let optionGroups = $derived.by(()=>{
    const groups=new Map<string,{key:string;label:string;entries:typeof coverage}>();
    for(const entry of coverage){const key=historyIdentity(entry.series);if(!key)continue;const label=key.product?.label??providerName(entry.series.provider);let section=groups.get(key.group);if(!section){section={key:key.group,label,entries:[]};groups.set(key.group,section);}section.entries.push(entry);}
    return [...groups.values()];
  });
  let nativeSeconds = $derived(selected?.series.resolution_seconds??900);
  let snapshot = $derived(snapshotResult&&snapshotResult.at===at&&snapshotResult.asOf===capabilities.as_of&&snapshotResult.epoch===capabilityEpoch&&selectionAllowed?snapshotResult.value:null);
  let mapSnapshot = $derived(historyMap(snapshot,group,coverage));
  let visibleRows = $derived(snapshot?.readings.filter(item=>historyIdentity(item.series)?.group===group)??[]);
  let window = $derived(at?windowFor(at,nativeSeconds,hours):['',''] as [string,string]);
  let points = $derived(seriesResult&&seriesResult.id===seriesId&&seriesResult.from===window[0]&&seriesResult.to===window[1]&&seriesResult.asOf===capabilities.as_of&&seriesResult.epoch===capabilityEpoch&&selectionAllowed?seriesResult.value:[]);
  let chart = $derived(selected?points.map(p=>pointReading(p,selected!.series)):[] as Reading[]);
  let latest = $derived(selected?latestReported(selected):null);
  const timeAcceptable = (value:string) => validTime(value) && Date.parse(value)>=Date.parse(HISTORY_EPOCH) && Date.parse(value)<=Date.parse(capabilities.as_of);
  function restore() {
    const params=new URLSearchParams(globalThis.location.search);
    const requested=params.get('series'), proposed=params.get('at'), requestedZone=params.get('zone');
    // An explicit deep link (including one restored after a failed refresh)
    // must not silently select another provider/product if access changed.
    const entry=requested!==null?coverage.find(item=>item.series.id===requested):defaultCoverage(capabilities,null);
    if(!entry) {
      seriesId=requested??'';
      at=proposed&&timeAcceptable(proposed)?iso(Date.parse(proposed)):'';
      zone=requestedZone&&isGeometryZone(requestedZone)?requestedZone:'SE4';
      initialized=true;return;
    }
    seriesId=entry.series.id;
    at=align(proposed&&timeAcceptable(proposed)?proposed:baselineFor(entry),entry.series.resolution_seconds);
    const key=historyIdentity(entry.series);
    zone=requestedZone&&isGeometryZone(requestedZone)?requestedZone:key?.mapMeasurementEnd??key?.mapB??'SE4';
    initialized=true;
  }
  function baselineFor(entry:typeof coverage[number]) {
    const reported=latestReported(entry);
    return reported&&timeAcceptable(reported)?reported:iso(Math.max(Date.parse(HISTORY_EPOCH),Date.parse(capabilities.as_of)-86400000));
  }
  onMount(()=>{ restore(); globalThis.addEventListener('popstate',restore); return()=>globalThis.removeEventListener('popstate',restore); });
  function chooseSeries(id:string) {
    const entry=coverage.find(item=>item.series.id===id);
    if(!entry) return;
    seriesId=id;
    at=align(at&&timeAcceptable(at)?at:baselineFor(entry),entry.series.resolution_seconds);
    invalidTime=false;
    const key=historyIdentity(entry.series);zone=key?.mapMeasurementEnd??key?.mapB??zone;
  }
  let selectedMapBorder = $derived(identity?.named?seriesId:identity?`${identity.a}-${identity.b}`:undefined);
  function chooseMapBorder(id:string) {
    const entry=coverage.find(item=>{const key=historyIdentity(item.series);return key?.group===group&&(key.named?item.series.id:`${key.a}-${key.b}`)===id;});
    if(entry)chooseSeries(entry.series.id);
  }
  function chooseTime(value:string) {
    if(!timeAcceptable(value)) { invalidTime=true; return; }
    invalidTime=false; at=align(value,nativeSeconds);
  }
  const jump = (steps:number) => { if(at) chooseTime(iso(Date.parse(at)+steps*nativeSeconds*1000)); };
  async function copyLink() {
    try { await navigator.clipboard.writeText(globalThis.location.href); copied=true; setTimeout(()=>copied=false,2500); } catch { copied=false; }
  }
  $effect(()=>{
    if(!initialized||!at||!selectionAllowed) return;
    const requested=at, asOf=capabilities.as_of, epoch=capabilityEpoch, requestedCoverage=coverage;
    const controller=new AbortController(); snapshotResult=null; snapshotLoading=true; snapshotError='';
    const stillCurrent=()=>!controller.signal.aborted&&at===requested&&capabilities.as_of===asOf&&capabilityEpoch===epoch&&selectionAllowed;
    getJson<HistorySnapshot>('/api/v1/persisted/snapshot',{at:requested,as_of:asOf},controller.signal).then(result=>{
      if(!stillCurrent()) return;
      snapshotResult={value:acceptedSnapshot(result,requested,asOf,requestedCoverage),at:requested,asOf,epoch};
    }).catch(()=>{if(stillCurrent()) snapshotError='Historical observations unavailable. No demo observations are substituted.';})
    .finally(()=>{if(stillCurrent()) snapshotLoading=false;});
    return()=>controller.abort();
  });
  $effect(()=>{
    if(!initialized||!selected||!at) return;
    const descriptor=selected.series, id=descriptor.id, asOf=capabilities.as_of, epoch=capabilityEpoch, [from,to]=window;
    const controller=new AbortController(); seriesResult=null; seriesLoading=true; seriesError='';
    const stillCurrent=()=>!controller.signal.aborted&&seriesId===id&&window[0]===from&&window[1]===to&&capabilities.as_of===asOf&&capabilityEpoch===epoch&&selectionAllowed;
    async function read() {
      const collected:Point[]=[]; let cursor=from;
      // 24 hours at the smallest pilot resolution is 288 intervals, at most two pages.
      for(let page=0;page<2;page++) {
        const result=await getJson<HistoryPage>('/api/v1/persisted/series',{series_id:id,from:cursor,to,as_of:asOf,limit:'256'},controller.signal);
        if(!stillCurrent()) return;
        if(!validHistoryPage(result,descriptor,cursor,to,asOf)) throw new Error('Unmatched history page');
        collected.push(...result.points);
        if(result.next_from===null) { if(stillCurrent()) seriesResult={value:collected,id,from,to,asOf,epoch}; return; }
        if(!validTime(result.next_from)||Date.parse(result.next_from)<=Date.parse(cursor)||Date.parse(result.next_from)>=Date.parse(to)) throw new Error('Invalid continuation');
        cursor=result.next_from;
      }
      throw new Error('Too many pages');
    }
    read().catch(()=>{if(stillCurrent()) seriesError='Historical series unavailable.';})
    .finally(()=>{if(stillCurrent()) seriesLoading=false;});
    return()=>controller.abort();
  });
  $effect(()=>{
    if(!initialized||!seriesId||!at) return;
    const url=new URL(globalThis.location.href); url.searchParams.set('mode','persisted');url.searchParams.set('series',seriesId);url.searchParams.set('at',at);url.searchParams.set('zone',zone);
    globalThis.history.replaceState(null,'',url);
  });
  function seriesTitle(entry:typeof coverage[number]) {
    const key=historyIdentity(entry.series)!;
    return `${key.linkLabel?key.linkLabel+' · ':providerName(entry.series.provider)+' · '}${key.a} ↔ ${key.b} · ${entry.series.resolution_seconds/60} min${key.measurementEnd?' · '+key.measurementEnd+' metered':''}`;
  }
  function displayDirection(item:typeof visibleRows[number]) {
    const key=historyIdentity(item.series)!;
    return direction({id:item.series.id,a:key.a,b:key.b,flow:pointReading(item.reading,item.series)});
  }
</script>

<main class="dashboard">
  <header class="topbar"><div class="brand"><div class="brand-mark" aria-hidden="true">∿</div><div><h1>CONTROL<span> ROOM</span></h1><p>European electricity markets</p></div></div><div class="top-meta"><button type="button" disabled={refreshing} onclick={refreshRetained}>Refresh retained observations</button><button type="button" onclick={openDemo}>Synthetic demo</button><span class="mode-chip"><span class="status-dot"></span>HISTORICAL OBSERVATIONS · NOT LIVE</span></div></header>
  <div class="intro"><div><p class="eyebrow">{named?'NAMED INTERCONNECTOR ARCHIVE':'NORDIC PHYSICAL FLOW ARCHIVE'}</p><h2>Energy in motion<span>.</span></h2><p>Explore stored historical observations. No synthetic data, current price feed or forecast is used in this view. Provider delays, gaps and preliminary readings are visible. Refresh updates the knowledge cutoff without changing the selected delivery time.</p>{#if refreshing}<p role="status">Refreshing retained observations…</p>{/if}</div><div class="time-card"><small>{selected?'Selected delivery period':'Requested delivery time'} · CET/CEST</small><strong>{at?(selected?formatDay(at):formatInstant(at)):'Unavailable'}</strong><span>{selected&&at?formatClockRange(at,iso(Date.parse(at)+nativeSeconds*1000)):''}</span><small>Revisions known by <time class="knowledge-cutoff" datetime={capabilities.as_of} title={capabilities.as_of}>{formatInstant(capabilities.as_of)}</time></small></div></div>
  {#if !coverage.length}
    <section class="panel"><h2>Historical observations unavailable</h2><p class="notice">Historical observations are not available on this server. No synthetic data has been substituted.</p></section>
  {:else if !selected}
    <section class="panel"><h2>Selected historical series unavailable</h2><p role="alert" class="notice">The previously selected series is no longer authorized or available. No other series has been substituted.</p><label class="history-input">Choose an authorized physical flow series<select value="" onchange={event=>chooseSeries(event.currentTarget.value)}><option value="" disabled>Choose series</option>{#each optionGroups as options (options.key)}<optgroup label={options.label}>{#each options.entries as item (item.series.id)}<option value={item.series.id}>{seriesTitle(item)}</option>{/each}</optgroup>{/each}</select></label></section>
  {:else if at}
    <div class="metrics" aria-label="Historical data overview"><article><span>SOURCE · HISTORICAL</span><strong>{providerName(provider)}</strong><small>{named?sourceLabel:'Selected source only'}</small></article><article><span>DAY-AHEAD CLEARING PRICE</span><strong>—</strong><small>No authorized price series in this view</small></article><article><span>{named?'NAMED LINK SERIES':'PHYSICAL BORDER SERIES'}</span><strong>{visibleRows.filter(item=>pointReading(item.reading,item.series).value!==null).length}<small> / {visibleRows.length}</small></strong><small>{named?'Individual links · no border total':'At this delivery time'}</small></article><article><span>NATIVE INTERVAL / EXPECTED DELAY</span><strong>{nativeSeconds/60}<small> min</small></strong><small>Expected delay {ageLabel(selected.series.expected_delay_seconds)}, not guaranteed</small>{#if named&&identity?.product?.kind==='rolling'}<small>Preliminary · may be revised</small>{/if}</article></div>
    <div class="panels">
      <section class="panel main-panel" aria-labelledby="map-title"><div class="section-header"><div><p class="eyebrow">01 / GEOGRAPHY</p><h2 id="map-title">{named?'Historical named-link flow map':'Historical bidding-zone flow map'}</h2><p class="notice">Selected zone · {zone} · {zoneList.find(item=>item.id===zone)?.label??zone}</p></div><span class="mode-chip">PRICES UNAVAILABLE</span></div>
        {#key region}<EnergyMap snapshot={mapSnapshot} selected={zone} onSelect={id=>zone=id} showPrice={false} showFlow={true} initialRegion={region} selectedSeries={selectedMapBorder} onSelectBorder={chooseMapBorder}/>{/key}
        <div class="map-legend"><div><strong>{named?'GB-END INDIVIDUAL LINK FLOW':'PHYSICAL NET FLOW'} · MW · {sourceLabel}</strong><div class="key-items"><span class="arrow-key">⟶ wider = more</span><span>● zero</span><span>┄ missing</span></div>{#if named}<p class="notice">Select a short link indicator or its label to inspect it. Each indicator is one named interconnector, measured at its GB end. Parallel links stay separate; boundary and gap placement is schematic, not a cable route. No pair total is inferred.</p>{:else}<p class="notice">Select a short boundary or gap indicator or its label, or use the observation table. Placement is schematic, not a cable route. Physical flows only, not scheduled exchanges.</p>{/if}</div></div>
        <div class="timeline"><div class="section-header"><div><p class="eyebrow">02 / DELIVERY TIME</p><h3>Historical interval selector</h3></div><button type="button" class="primary" disabled={!latest||!timeAcceptable(latest)} onclick={()=>latest&&chooseTime(latest)}>Latest reported interval</button></div>
          <label class="history-input">Select physical flow series<select value={seriesId} onchange={event=>chooseSeries(event.currentTarget.value)}>{#if hasNamedCoverage}{#each optionGroups as options (options.key)}<optgroup label={options.label}>{#each options.entries as item (item.series.id)}<option value={item.series.id}>{seriesTitle(item)}</option>{/each}</optgroup>{/each}{:else}{#each coverage as item (item.series.id)}<option value={item.series.id}>{seriesTitle(item)}</option>{/each}{/if}</select></label>
          <label class="history-input">Delivery time (UTC)<input type="datetime-local" min="1970-01-01T00:00" step={nativeSeconds} value={utcInput(at)} max={utcInput(capabilities.as_of)} onchange={event=>{const parsed=inputTime(event.currentTarget.value); if(parsed) chooseTime(parsed); else invalidTime=true;}}></label>
          {#if invalidTime}<p role="alert" class="error">Choose a valid past UTC delivery time.</p>{/if}
          <div class="time-controls"><button type="button" aria-label="Previous native interval" disabled={Date.parse(at)-nativeSeconds*1000<Date.parse(HISTORY_EPOCH)} onclick={()=>jump(-1)}>−{nativeSeconds/60}m</button><span class="notice">{formatInstant(at)}</span><button type="button" aria-label="Next native interval" disabled={Date.parse(at)+nativeSeconds*1000>Date.parse(capabilities.as_of)} onclick={()=>jump(1)}>+{nativeSeconds/60}m</button></div>
          <p class="notice">Reported bounds: {selected.earliest_start?formatInstant(selected.earliest_start):'Unknown'} to {selected.latest_end?formatInstant(selected.latest_end):'Unknown'}. Reported intervals may include missing values and gaps; these are not guaranteed continuous coverage.</p>
          <div class="time-actions"><span>UTC <time datetime={at}>{at}</time></span><button type="button" onclick={copyLink}>{copied?'Copied':'Copy view link'}</button></div>
        </div>
        {#if snapshotLoading}<p role="status" class="notice">Loading historical observations…</p>{/if}{#if snapshotError}<p class="error" role="alert">{snapshotError}</p>{/if}
      </section>
      <aside class="panel inspector" aria-label="Historical flow details"><div class="section-header"><div><p class="eyebrow">03 / FLOW HISTORY</p><h2>{identity?.linkLabel?identity.linkLabel+' · ':''}{identity?.a} ↔ {identity?.b}</h2></div><span>{sourceLabel}</span></div><p class="notice">Signed MW: positive {identity?.a} → {identity?.b}; negative is reverse. Missing intervals remain blank.</p>{#if named}<p class="notice">Measured at {identity?.measurementEnd} · {identity?.product?.kind==='rolling'?'preliminary rolling product, subject to revision':'archive product, source-reported'}. Not a border total.</p>{/if}
        <div class="range-buttons"><button type="button" aria-pressed={hours===6} onclick={()=>hours=6}>Last 6 hours</button><button type="button" aria-pressed={hours===24} onclick={()=>hours=24}>Last 24 hours</button></div>
        <SeriesChart readings={chart} from={window[0]} to={window[1]} reference={at} referenceLabel="Selected"/>
        {#if seriesLoading}<p role="status" class="notice">Loading flow history…</p>{:else if seriesError}<p role="alert" class="error">{seriesError}</p>{:else if !chart.some(p=>p.value!==null)}<p class="notice">No authorized observations in this window. No substitute data is shown.</p>{/if}
        <details class="price-table"><summary>Signed flow values · selectable table ({points.length})</summary><div class="table-scroll"><table><caption class="sr-only">Historical signed flow readings</caption><thead><tr><th>Native interval</th><th>MW</th><th>Quality / status</th></tr></thead><tbody>{#each points as p (p.start)}<tr><th scope="row">{formatDay(p.start)}<small>{formatClockRange(p.start,p.end)}</small></th><td>{formatPoint(p)}</td><td>{p.quality??'—'} · {p.status.replaceAll('_',' ')}{#if p.status==='documented_gap'&&p.documented_gap}<br><small>{p.documented_gap.description}</small>{#if sourceLink(p.documented_gap.evidence_url)} · <a href={sourceLink(p.documented_gap.evidence_url)??undefined}>Evidence</a>{/if}{/if}</td></tr>{/each}</tbody></table></div></details><hr>
        <p class="eyebrow">04 / SOURCE &amp; RIGHTS</p><h2>Observation provenance</h2><p>{selected.series.attribution.name}</p><p class="notice">{selected.series.attribution.licence}</p>{#if sourceLink(selected.series.attribution.source_url)}<p><a href={sourceLink(selected.series.attribution.source_url)??undefined}>Provider source</a></p>{/if}<p class="notice">Scope {selected.series.scope}. {named?'One selected source product; individually measured links and overlapping products are never combined.':'One selected provider; overlapping feed values are not combined.'} This is informational only.</p>
      </aside>
    </div>
    <section class="panel zones-panel" aria-labelledby="observations-title"><div class="section-header"><div><p class="eyebrow">05 / OBSERVATIONS</p><h2 id="observations-title">Source readings at the selected time</h2></div><span>{sourceLabel}</span></div><div class="table-scroll"><table><thead><tr><th>{named?'Named link / direction':'Physical pair / direction'}</th><th>{named?'Measured link MW':'Actual net MW'}</th><th>Native period, quality and age</th><th>Last known (not selected interval)</th></tr></thead><tbody>{#each visibleRows as item (item.series.id)}<tr data-series={item.series.id}><th scope="row"><button type="button" class="plain-link" data-history-choice={item.series.id} aria-pressed={seriesId===item.series.id} onclick={()=>chooseSeries(item.series.id)}>{#if named}<strong>{historyIdentity(item.series)?.linkLabel}</strong><br>{/if}{historyIdentity(item.series)?.a} / {historyIdentity(item.series)?.b}</button><br><small>{displayDirection(item)}</small><br><small>{sourceLabel}{#if named} · {historyIdentity(item.series)?.measurementEnd} metered{/if}</small></th><td>{formatPoint(item.reading)}</td><td><strong>{item.reading.status.replaceAll('_',' ')}</strong> · {item.reading.quality??'No reported quality'}{#if item.reading.status==='documented_gap'&&item.reading.documented_gap}<br><small>{item.reading.documented_gap.description}</small>{#if sourceLink(item.reading.documented_gap.evidence_url)} · <a href={sourceLink(item.reading.documented_gap.evidence_url)??undefined}>Evidence</a>{/if}{/if}<br>{period(item.reading)}<br><small>Delivery age at known time: {ageLabel(item.reading.delivery_age_seconds)}</small><br><small>Published: {item.reading.published_at?formatInstant(item.reading.published_at):'Unavailable'}</small><br><small>First seen: {item.reading.first_seen?formatInstant(item.reading.first_seen):'Unavailable'}</small></td><td>{#if item.last_known}<strong>{formatPoint(item.last_known.reading)} MW</strong> · {item.last_known.stale?'Stale':'Prior observation'}<br>{period(item.last_known.reading)}<br><small>{ageLabel(item.last_known.age_at_requested_seconds)} old at selected time; not used on map.</small>{:else}—{/if}</td></tr>{:else}<tr><td colspan="4">No authorized readings for the selected source and time.</td></tr>{/each}</tbody></table></div></section>
  {/if}
  <footer><span>CONTROL ROOM / Independent, non-operational information · Not affiliated with a transmission system operator. Not for operational or safety-critical decisions.</span><span>Approximate zone boundaries: <a href="https://electricity-spot.com/data#the-boundaries-and-why-they-exist">Electricity Spot</a> and <a href="https://www.naturalearthdata.com/">Natural Earth</a> · <a href="https://creativecommons.org/licenses/by/4.0/">CC BY 4.0</a></span></footer>
</main>
<style>
  .history-input {display:grid; gap:5px; font-size:12px; color:#bcd3de; margin:9px 0;}
  .history-input input {background:#142a3b; color:#e5f1f8; border:1px solid #486071; border-radius:7px; padding:8px; width:100%; min-width:0;}
  .history-input select {max-width:100%; min-width:0;}
  .time-controls span {text-align:center;}
  .price-table th small {display:block; font-size:10px; color:#a9bfcd;}
</style>
