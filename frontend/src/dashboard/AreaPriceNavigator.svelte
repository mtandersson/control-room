<script lang="ts">
  import { untrack, type Snippet } from 'svelte';
  import type { AreaChartState } from './time-route';
  import type { EChartsType } from 'echarts/core';
  import { dashboardData, reasonOf } from '../api/client';
  import { getPriceChart } from '../api/generated/sdk.gen';
  import type { PriceChartData, PriceChartPoint, Credit } from '../api/generated/types.gen';
  import PriceChart from './PriceChart.svelte';
  import ValuesDisclosure from './ValuesDisclosure.svelte';
  import { AREA_RANGES, calendarWindow, brushedWindow, readingAt, windowKey, livePricePoints, type AreaDays, type ChartWindow } from './area-chart';
  import { dayStart, formatDay, formatInstant, formatValue, iso, period, type Reading } from './model';
  import { provider } from './live-text';
  import type { Theme } from './theme';

  let { zone, now, selectedAt, colorFor, theme, onSelect, onNow, liveReadings, liveReady, liveError, historical, afterChart, chartState, onChartChange }: {
    chartState:AreaChartState; onChartChange:(state:AreaChartState)=>void; zone:string; now:number; selectedAt:number|null; colorFor:(value:number)=>string; theme:Theme;
    onSelect:(instant:number, actual:PriceChartPoint|null)=>void; onNow:()=>void; liveReadings:Reading[]; liveReady:boolean; liveError:string; historical:boolean; afterChart:Snippet<[Credit[]]>;
  } = $props();
  let days = $derived(chartState.days);
  let anchor = $derived(chartState.anchor);
  let zoomed = $derived(chartState.zoomed);
  const setZoom = (zoomed:ChartWindow|null) => onChartChange({...chartState,zoomed});
  let base = $derived.by(()=>{
    const window=calendarWindow(anchor??now,days);
    const oldest=Math.floor(now/3_600_000)*3_600_000-90*24*3_600_000;
    return {from:Math.max(window.from,oldest),to:window.to};
  });
  let requested = $derived(zoomed ?? base);
  let key = $derived(windowKey(zone,requested));
  let refresh = $state(0);
  let result = $state.raw<{key:string; data:PriceChartData|null; error:string} | null>(null);
  let previous = $state.raw<PriceChartData|null>(null);
  const cache = new Map<string,{data:PriceChartData; expires:number}>();
  // Use the already-collected live price series for today/tomorrow, never
  // issue the stored endpoint on every normal dashboard repaint. Historical
  // and wider/zoomed windows read the bounded stored series instead.
  let liveWindow = $derived(days === 1 && !zoomed && requested.from >= dayStart(now) && requested.to <= dayStart(now,2) && (liveReady || !liveError && !historical));
  let liveFrame = $derived.by((): PriceChartData|null => {
    if (!liveWindow || !liveReady) return null;
    const points = livePricePoints(liveReadings,requested);
    return { zone, from:iso(requested.from), to:iso(requested.to), resolution:'interval', points, sources:[] };
  });
  $effect(() => {
    void refresh;
    const id = key, fromLive = liveWindow;
    const {range,askedZone}=untrack(()=>({range:requested,askedZone:zone}));
    if (fromLive) return;
    const cached = cache.get(id);
    if (cached && cached.expires > Date.now()) { result={key:id,data:cached.data,error:''}; return; }
    const request = new AbortController();
    void dashboardData(request.signal, signal => getPriceChart({query:{zone:askedZone,from:iso(range.from),to:iso(range.to)},signal})).then(answer => {
      if (request.signal.aborted) return;
      if (answer.zone !== askedZone || Date.parse(answer.from)!==range.from || Date.parse(answer.to)!==range.to) throw Error('Stored prices do not match the requested range.');
      cache.set(id,{data:answer,expires:Date.now()+60_000});
      while(cache.size>12) cache.delete(cache.keys().next().value!);
      result={key:id,data:answer,error:''};
    }).catch(error => { if(!request.signal.aborted) result={key:id,data:null,error:reasonOf(error)}; });
    return () => request.abort();
  });
  let current = $derived(liveWindow ? liveFrame : result?.key===key ? result.data : null);
  let error = $derived(!liveWindow && result?.key===key ? result.error : '');
  let loading = $derived(!current && !error);
  $effect(() => {
    const answer=current, pending=loading, askedZone=zone;
    untrack(() => { if(answer) previous=answer; else if(!pending || previous?.zone!==askedZone) previous=null; });
  });
  let displayed = $derived(current ?? (loading && previous?.zone===zone ? previous : null));
  let retained = $derived(loading && !!displayed);
  let activePoints = $derived(current?.points.filter(p => {
    const sample=p.sample_at===null?NaN:Date.parse(p.sample_at);
    return p.value!==null && Number.isFinite(p.value) && sample>=requested.from && sample<requested.to && sample>=Date.parse(p.start) && sample<Date.parse(p.end);
  }) ?? []);
  let chartReadings = $derived((displayed?.points ?? []).map(p => ({start:p.start,end:p.end,value:p.value,source:p.source??'',unit:'EUR/MWh',quality:p.partial?'partial':'reported'})));
  let marker = $derived(selectedAt ?? now);
  let selectedPoint = $derived(readingAt(activePoints, marker));
  let chosenPoint = $derived(selectedAt!==null && selectedPoint?.sample_at && Date.parse(selectedPoint.sample_at)===selectedAt ? selectedPoint.sample_at : '');
  let label = $derived(displayed?.resolution==='day' ? 'Daily mean' : displayed?.resolution==='hour' ? 'Hourly mean' : 'Delivery interval');
  const rangeLabel = (window:ChartWindow) => `${formatInstant(iso(window.from))} – ${formatInstant(iso(window.to))}`;
  const coverage=(p:PriceChartPoint)=>Math.max(0,Math.min(100,Math.round(p.covered_seconds*100_000/(Date.parse(p.end)-Date.parse(p.start)))));
  const describePoint = (p:PriceChartPoint, resolution:PriceChartData['resolution']) => {
    const measure=resolution==='interval' ? 'Price' : resolution==='day' ? 'Daily mean' : 'Hourly mean';
    const selected = p.sample_at && resolution!=='interval' ? `\nSelects ${formatInstant(p.sample_at)}` : '';
    return `${period(p)}\n${measure}: ${formatValue(p.value)} €/MWh${p.partial?` · ${coverage(p)}% covered`:''}${selected}`;
  };
  let pointByStart=$derived(new Map(displayed?.points.map(p=>[p.start,p])??[]));
  const describe = (r:Reading) => {
    const point=pointByStart.get(r.start);
    return point && displayed ? describePoint(point,displayed.resolution) : `${period(r)}\n${formatValue(r.value)} €/MWh`;
  };
  function chooseRange(next:AreaDays) {
    const recent=calendarWindow(now,next);
    onChartChange({days:next,zoomed:null,anchor:selectedAt!==null && (selectedAt<recent.from || selectedAt>=recent.to) ? selectedAt : null});
  }
  function moveDay(step:number) {
    onChartChange({...chartState,anchor:dayStart(anchor??now,step),zoomed:null});
  }
  function selectPoint(p:PriceChartPoint|undefined) {
    if (p && activePoints.includes(p) && p.sample_at !== null) onSelect(Date.parse(p.sample_at),current?.resolution==='interval'?p:null);
  }
  function selectOption(event:Event) {
    const value=(event.currentTarget as HTMLSelectElement).value;
    selectPoint(activePoints.find(p=>p.sample_at===value));
  }
  function zoomIn() {
    if (!current) return;
    const p=selectedPoint;
    const span = requested.to-requested.from;
    if (p && displayed?.resolution!=='interval') {
      const window=brushedWindow(requested,Date.parse(p.start),Date.parse(p.end));
      if(window) { setZoom(window); return; }
    }
    const center = marker>requested.from && marker<requested.to ? marker : requested.from+span/2;
    const half = span/4;
    const start=Math.max(requested.from,Math.min(center-half,requested.to-2*half));
    const window=brushedWindow(requested,start,start+2*half);
    if(window) setZoom(window);
  }
  function nowAction(){ onNow(); }
  function retry(){ cache.delete(key); result=null; refresh++; }

  let plot = $state<HTMLDivElement>();
  let chart = $state.raw<EChartsType|null>(null);
  let gesture = $state<{id:number;start:number;end:number;startY:number;drag:boolean}|null>(null);
  function local(event:PointerEvent){
    const chartNode=plot?.querySelector('.chart');
    if(!chart || !chartNode) return null;
    const rect=chartNode.getBoundingClientRect();
    return {x:(event.clientX-rect.left)*chart.getWidth()/rect.width,y:(event.clientY-rect.top)*chart.getHeight()/rect.height};
  }
  function begin(event:PointerEvent){
    if(!current || !chart || !event.isPrimary || event.button!==0) return;
    const pos=local(event);
    if(!pos || !chart.containPixel({gridIndex:0},[pos.x,pos.y])) return;
    gesture={id:event.pointerId,start:pos.x,end:pos.x,startY:pos.y,drag:false};
    // Touch starts with implicit capture on an SVG child, which ECharts may
    // replace while drawing a tooltip. Own the gesture on the stable wrapper.
    if(event.pointerType==='touch') plot?.setPointerCapture(event.pointerId);
  }
  function move(event:PointerEvent){
    if(!gesture || gesture.id!==event.pointerId) return;
    const pos=local(event); if(!pos) return;
    const dx=Math.abs(pos.x-gesture.start),dy=Math.abs(pos.y-gesture.startY);
    if(!gesture.drag && dx>8 && dx>dy){ gesture.drag=true; if(!plot?.hasPointerCapture(event.pointerId)) plot?.setPointerCapture(event.pointerId); }
    if(gesture.drag) gesture.end=pos.x;
  }
  function finish(event:PointerEvent){
    if(!gesture || gesture.id!==event.pointerId) return;
    const g=gesture; gesture=null;
    if(!chart || !current) return;
    const pos=local(event); if(!pos) return;
    const time=(x:number)=>Number(chart!.convertFromPixel({xAxisIndex:0},x));
    if(g.drag){ const window=brushedWindow(requested,time(g.start),time(pos.x)); if(window) setZoom(window); }
    else if(Math.abs(pos.x-g.start)<8 && Math.abs(pos.y-g.startY)<8) selectPoint(readingAt(activePoints,time(pos.x)));
  }
  function cancel(event:PointerEvent){ if(gesture?.id===event.pointerId) gesture=null; }
  function lostCapture(event:PointerEvent){ if(event.target===plot) cancel(event); }
</script>

<section class="area-price-navigator" aria-label="Price chart time navigation" data-range={days} data-zoomed={!!zoomed} data-resolution={displayed?.resolution ?? ''}>
  <div class="chart-toolbar">
    <div class="ranges" role="group" aria-label="Price chart range">
      {#each AREA_RANGES as range}<button type="button" aria-pressed={days===range} onclick={()=>chooseRange(range)}>{range}d</button>{/each}
    </div>
    {#if days===1 && !zoomed}<div class="day-navigation" role="group" aria-label="Chart day">
      <button type="button" aria-label="Previous day" disabled={base.from<=dayStart(now,-89)} onclick={()=>moveDay(-1)}>‹</button>
      <span>{formatDay(iso(base.from))}</span>
      <button type="button" aria-label="Next day" disabled={base.from>=dayStart(now,1)} onclick={()=>moveDay(1)}>›</button>
    </div>{/if}
    <div class="chart-actions">{#if zoomed}<button type="button" onclick={()=>setZoom(null)}>Reset zoom</button>{/if}<button type="button" onclick={nowAction}>Now</button></div>
  </div>
  <div class="range-summary" aria-label={rangeLabel(requested)}>{#if zoomed}<span>{rangeLabel(requested)}</span>{:else if days!==1}<span>{formatDay(iso(requested.from))} – {formatDay(iso(requested.to-1))}</span>{/if}<strong>{label}{zoomed?' · zoomed':''}</strong></div>
  <p class="notice chart-hint">Drag to zoom · click a bar to select time.{#if displayed?.resolution!=='interval'}{' '}Mean bars choose the first recorded sample, not the mean price.{/if}</p>
  <div class={["chart-slot",retained&&"retained"]} aria-busy={loading}>
    <div class="chart-interaction" bind:this={plot} role="presentation" onpointerdown={begin} onpointermove={move} onpointerup={finish} onpointercancel={cancel} onlostpointercapture={lostCapture} inert={retained}>
      {#if displayed}
        <PriceChart readings={chartReadings} from={displayed.from} to={displayed.to} reference={iso(marker)} referenceLabel={selectedAt===null?'Now':'Selected'} {colorFor} ink={theme} dates={displayed.resolution==='day'} {describe} onReady={instance=>chart=instance}/>
      {/if}
      {#if gesture?.drag}<span class="brush" aria-hidden="true" style:left={`${Math.min(gesture.start,gesture.end)}px`} style:width={`${Math.abs(gesture.end-gesture.start)}px`}></span>{/if}
    </div>
    {#if loading}<p class="chart-overlay" role="status">Loading prices · {rangeLabel(requested)}{#if retained && displayed}<small>Previous range: {rangeLabel({from:Date.parse(displayed.from),to:Date.parse(displayed.to)})}</small>{/if}</p>
    {:else if error}<div class="chart-empty" role="alert">{error}<button type="button" onclick={retry}>Retry prices</button></div>
    {:else if !activePoints.length}<p class="chart-empty">No stored prices for this range.</p>{/if}
  </div>
  {#if current}
    <div class="chart-keyboard">
      <label><span>Choose an interval</span><select aria-label="Select price observation" value={chosenPoint} onchange={selectOption} disabled={!activePoints.length}>
        <option value="">Choose a bar</option>
        {#each activePoints as p (p.start)}<option value={p.sample_at ?? ''}>{formatInstant(p.sample_at!)} · {current.resolution==='interval'?'':label+' '}{formatValue(p.value)} €/MWh{p.partial?` · ${coverage(p)}% covered`:''}</option>{/each}
      </select></label>
      <button type="button" onclick={zoomIn} disabled={requested.to-requested.from<=900_000}>Zoom in</button>
    </div>
    <ValuesDisclosure title={`Price values as a table (${current.points.length})`} label="Price values" maxHeight="260px" fontSize="12px">
      <table class="live-table"><thead><tr><th scope="col">Period · Swedish time</th><th scope="col">{label}<small>€/MWh</small></th><th scope="col">Coverage / sample</th><th scope="col">Source</th></tr></thead>
        <tbody>{#each current.points as p (p.start)}<tr><th scope="row">{#if p.sample_at && p.value!==null}<button type="button" class="plain-link" onclick={()=>selectPoint(p)}>{period(p)}</button>{:else}{period(p)}{/if}</th><td>{p.value===null?'No value':formatValue(p.value)}</td><td>{p.value===null?'Unavailable':p.partial?`Partial · ${coverage(p)}%`:'Recorded'}{#if current.resolution!=='interval' && p.sample_at}<small>Sample {formatInstant(p.sample_at)}</small>{/if}</td><td>{p.source?provider(p.source):p.value!==null?'Mixed sources':'—'}</td></tr>{/each}</tbody>
      </table>
    </ValuesDisclosure>
  {/if}
</section>
{@render afterChart(current?.sources??[])}
<style>
  .area-price-navigator { margin:12px 0 16px; min-width:0; }
  .chart-toolbar,.range-summary,.chart-keyboard { display:flex; flex-wrap:wrap; align-items:center; gap:8px; justify-content:space-between; }
  .ranges,.day-navigation,.chart-actions { display:flex; align-items:center; gap:4px; }
  .chart-toolbar button,.chart-keyboard button { min-height:36px; }
  .ranges button { min-width:44px; padding:6px 9px; }
  .day-navigation span,.range-summary { font-size:12px; color:var(--muted); }
  .range-summary { margin-top:8px; }
  .range-summary strong { color:var(--map-ink); }
  .chart-slot { min-height:230px; position:relative; }
  .chart-interaction { position:relative; touch-action:pan-y; user-select:none; cursor:crosshair; min-height:230px; }
  .retained .chart-interaction { opacity:.5; }
  .brush { position:absolute; top:24px; height:calc(100% - 66px); background:color-mix(in srgb,var(--accent) 21%,transparent); border:1px solid var(--accent); pointer-events:none; }
  .chart-overlay,.chart-empty { position:absolute; inset:0; display:flex; justify-content:center; align-items:center; flex-direction:column; gap:8px; text-align:center; font-size:13px; padding:10px; }
  .chart-overlay { background:color-mix(in srgb,var(--card) 30%,transparent); pointer-events:none; }
  .chart-overlay small { display:block; padding:4px; border-radius:4px; background:var(--card); }
  .chart-keyboard { justify-content:flex-start; margin:4px 0 10px; }
  .chart-keyboard label { display:grid; gap:3px; flex:1; min-width:0; color:var(--muted); font-size:12px; }
  .chart-keyboard select { width:100%; min-width:0; }
  @media(max-width:680px) {
    .chart-toolbar button,.chart-keyboard button,.chart-keyboard select { min-height:44px; }
    .chart-toolbar { gap:6px; }
    .range-summary { margin-top:4px; }
    .chart-hint { margin:4px 0; }
    .day-navigation { order:3; width:100%; justify-content:space-between; }
    .day-navigation button { min-width:44px; }
    .chart-actions { margin-left:auto; }
    .chart-keyboard { align-items:end; }
  }
</style>
