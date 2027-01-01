<script lang="ts">
  import { onMount } from 'svelte';
  import { reasonOf } from '../api/client';
  import DataSelect from './DataSelect.svelte';
  import DataChart from './DataChart.svelte';
  import ScrollRegion from './ScrollRegion.svelte';
  import SortHeader from './SortHeader.svelte';
  import { csv, detail, measureLabel, place, readCatalog, readChart, readPage, stamp, status, unique } from './explorer';
  import type { Observation } from './explorer';
  import type { Cursor, StoredSeries } from '../api/generated/types.gen.ts';
  import type { Theme } from './theme';
  let {theme}:{theme:Theme}=$props();
  const columns = [['start','Interval · UTC'],['area','Area'],['source','Source'],['variant','Variant'],
    ['value','Value'],['status','Status'],['written','Written · UTC']] as const;
  const today=()=>stamp(Date.now()/1000).slice(0,10);
  let catalog=$state.raw<StoredSeries[]>([]);
  let loading=$state(true), failed=$state('');
  let measure=$state('physical_flow'), unit=$state('MW'), day=$state(today());
  let areas=$state<string[]>([]), sources=$state<string[]>([]), variants=$state<string[]>([]);
  let low=$state<number>(), high=$state<number>(), start=$state(''), end=$state(''), search=$state(''), quality=$state('');
  type SortKey = (typeof columns)[number][0];
  let sort=$state<SortKey>('start'), desc=$state(true);
  let measures=$derived(unique(catalog.map(s=>s.measure)));
  let byId=$derived(new Map(catalog.map(s=>[s.id,s])));
  let units=$derived(unique(catalog.filter(s=>s.measure===measure).map(s=>s.unit)));
  let options=$derived(catalog.filter(s=>s.measure===measure && s.unit===unit));
  let chosen=$derived(options.filter(s=>areas.includes(place(s)) && sources.includes(s.source) && variants.includes(s.variant)));
  let from=$derived(Date.parse(day+'T'+(start||'00:00')+'Z')/1000);
  let to=$derived(end ? Date.parse(day+'T'+end+'Z')/1000 : Date.parse(day)/1000+86400);
  let refresh=$state(0);
  let range=$derived(chosen.length && from>=0 && to>from ? {ids:chosen.map(s=>s.id),from,to} : null);
  let request=$derived(range && { ...range, sort, desc, status:quality||null, min:low, max:high, search:search.trim() });
  let summary=$state.raw<Awaited<ReturnType<typeof readChart>>>(), chartError=$state('');
  let rows=$state.raw<Observation[]>([]), next=$state.raw<Cursor|null>(null);
  let busy=$state(false), error=$state(''), exportError=$state(''), exporting=$state(false);
  let scroller=$state<HTMLDivElement>(), dialog:HTMLDialogElement;
  let selected=$state.raw<Observation>();
  let controller:AbortController;
  function clear(){
    quality=''; search=''; start=''; end='';
  }
  function choose(name:string, currency?:string){
    measure=name;
    unit=currency ?? (units.includes('EUR/MWh')?'EUR/MWh':units[0]);
    const places=unique(options.map(place));
    const sweden=places.find(a=>a.replaceAll('_','')==='SE3 → SE4');
    areas=sweden?[sweden]:places.slice(0,1);
    sources=unique(options.map(s=>s.source));
    variants=unique(options.map(s=>s.variant));
    low=high=undefined; clear(); sort='start'; desc=true;
  }
  onMount(()=>{
    const load=new AbortController();
    readCatalog(load.signal).then(result=>{
      catalog=result;
      if(result.length) choose(measures.includes(measure)?measure:measures[0]);
    }).catch(failure=>failed=reasonOf(failure)).finally(()=>loading=false);
    return ()=>load.abort();
  });
  $effect(()=>{
    // Refresh reissues the same window; the counter is not part of the HTTP body.
    refresh;
    const w=range;
    summary=undefined; chartError='';
    if(!w) return;
    const c=new AbortController();
    readChart(c.signal,w).then(result=>{if(!c.signal.aborted)summary=result;})
      .catch(failure=>{if(!c.signal.aborted)chartError=reasonOf(failure);});
    return ()=>c.abort();
  });
  $effect(()=>{
    refresh;
    const q=request;
    controller=new AbortController();
    const c=controller;
    rows=[]; next=null; error=''; exportError=''; exporting=false; busy=!!q;
    if(scroller) scroller.scrollTop=0;
    const timer=setTimeout(()=>{if(q)void loadPage(null,c.signal);},150);
    return ()=>{clearTimeout(timer);c.abort();};
  });
  async function loadPage(after:Cursor|null,signal:AbortSignal){
    if(!request)return;
    busy=true; error='';
    try{
      const data=await readPage(signal,{...request,after});
      if(!signal.aborted){ rows=[...rows,...data.rows]; next=data.next; }
    }catch(failure){if(!signal.aborted) error=reasonOf(failure);}
    finally{if(!signal.aborted) busy=false;}
  }
  function more(){
    if(scroller && !busy && next && !error && scroller.scrollHeight-scroller.scrollTop-scroller.clientHeight<350)
      void loadPage(next,controller.signal);
  }
  function order(key:SortKey){
    desc=key===sort?!desc:false; sort=key;
  }
  function inspect(row:Observation){
    selected=row; dialog.showModal();
  }
  async function download(){
    if(!request)return;
    const signal=controller.signal;
    exporting=true; exportError='';
    try{
      const page=await readPage(signal,{...request,export:true});
      if(signal.aborted)return;
      if(page.next){exportError='It has more than 50,000 rows. Narrow the selection.';return;}
      const result=page.rows;
      const link=document.createElement('a');
      link.href=URL.createObjectURL(new Blob([csv(result,byId)],{type:'text/csv;charset=utf-8'}));
      link.download=measure+'-'+day+'.csv'; link.click();
      setTimeout(()=>URL.revokeObjectURL(link.href),1000);
    }catch(failure){if(!signal.aborted)exportError=reasonOf(failure);}
    finally{if(!signal.aborted)exporting=false;}
  }
</script>

<div class="explorer">
  <div class="section-header"><h2>Data explorer</h2>
    <div><button onclick={()=>refresh++}>Refresh</button>
    <button disabled={!rows.length || busy || exporting || !!error} onclick={download}>{exporting?'Exporting…':'Export CSV'}</button></div>
  </div>
  {#if exportError}<p role="alert">Could not complete the export. {exportError}</p>{/if}
  {#if loading}<p role="status">Reading available series…</p>
  {:else if failed || !catalog.length}
    <p>{failed?`Could not read the stored series. ${failed}`:'No series stored yet.'} <button onclick={()=>location.reload()}>Reload</button></p>
  {:else}
    <div class="filters">
      <label>Measure<select value={measure} onchange={e=>choose(e.currentTarget.value)}>
        {#each measures as m}<option value={m}>{measureLabel(m)}</option>{/each}
      </select></label>
      {#if units.length>1}<label>Unit<select value={unit} onchange={e=>choose(measure,e.currentTarget.value)}>
        {#each units as u}<option>{u}</option>{/each}
      </select></label>{/if}
      <DataSelect label={options[0]?.to_area?'Connections':'Areas'} items={unique(options.map(place))} bind:selected={areas}/>
      <DataSelect label="Sources" items={unique(options.map(s=>s.source))} bind:selected={sources}/>
      {#if options.some(s=>s.variant)}<DataSelect label="Variants" items={unique(options.map(s=>s.variant))} bind:selected={variants}/>{/if}
      <label>Date · UTC<input type="date" min="1970-01-01" bind:value={day}/></label>
      <button onclick={()=>{day=today();choose(measure);}}>Reset</button>
    </div>
    <section class="panel">
      <div class="section-header"><h2>{measureLabel(measure)} · {unit}</h2>
        {#if summary}
          <span>{chosen.length} series · {summary.count.toLocaleString('en-US')} observations ·
            <strong>{(100*summary.covered/((to-from)*chosen.length)).toFixed(1)}% time coverage excluding unverified intervals</strong>{#if summary.legacy_unverified} · <strong>{(100*summary.legacy_unverified/((to-from)*chosen.length)).toFixed(1)}% unverified legacy</strong>{/if}</span>
        {/if}
      </div>
      {#if !chosen.length}<p>No matching series. Check your selections.</p>
      {:else if !range}<p>Choose a valid date and end time after the start.</p>
      {:else if chartError}<p role="alert">Could not load coverage. {chartError}</p>
      {:else if !summary}<p>Reading intervals…</p>
      {:else if !summary.count}<p>No stored observations overlap this window.</p>
      {:else if !summary.points.length}<p>Select up to 8 series and 5,000 observations to compare lines. All matches are available below.</p>
      {:else}<DataChart points={summary.points} series={chosen} {from} {to} {theme} {inspect}/>{/if}
    </section>
    <section class="panel">
      <div class="section-header"><h2>Observations</h2><span aria-live="polite">{rows.length} loaded{busy?' · Loading…':next?' · Scroll for more':''}</span></div>
      <div class="filters">
        <label>Status<select bind:value={quality}><option value="">All statuses</option><option>Recorded</option><option>Estimated</option><option>Unverified legacy</option><option>Missing</option></select></label>
        <label>From · UTC<input type="time" bind:value={start}/></label>
        <label>Until · UTC<input type="time" bind:value={end}/></label>
        <label>Min value<input type="number" step="any" placeholder="No limit" bind:value={low}/></label>
        <label>Max value<input type="number" step="any" placeholder="No limit" bind:value={high}/></label>
        <label>Search<input type="search" maxlength="120" placeholder="Area, source, value" bind:value={search}/></label>
        <button onclick={()=>{clear();low=high=undefined;}}>Clear filters</button>
      </div>
      <p class="hint">Coverage excludes unverified legacy Grid intervals. Their raw values are retained in the table and export but are not drawn as measured values. Missing marks uncovered time, including future intervals. Positive flows follow the arrow.</p>
      <ScrollRegion className="scroll" bind:element={scroller} onscroll={more} maxHeight="58vh" marginBottom="10px">
        <table>
          <thead><tr>{#each columns as [key,title]}
            <SortHeader label={title} direction={sort===key?(desc?'descending':'ascending'):'none'} sort={()=>order(key)} variant="explorer"/>
          {/each}</tr></thead>
          <tbody>{#each rows as row}
            <tr onclick={()=>inspect(row)}>
              <td><button class="plain-link" onclick={e=>{e.stopPropagation();inspect(row);}}>{stamp(row[1])} – {stamp(row[2]).slice(row[2]>=Date.parse(day)/1000+86400?0:11)}</button></td>
              <td>{place(byId.get(row[0])!)}</td><td>{byId.get(row[0])!.source}</td><td>{byId.get(row[0])!.variant||'—'}</td>
              <td>{row[3]??'—'}</td><td class={{missing:row[3]===null, estimated:row[4]===1, unverified:row[6]===1}}>{status(row)}{#if row[6] && row[4]} · Estimated{/if}</td>
              <td>{row[5]===null?'—':stamp(row[5])}</td>
            </tr>
          {/each}</tbody>
        </table>
      </ScrollRegion>
      {#if error}<p role="alert">Could not load observations. {error} <button onclick={()=>loadPage(next,controller.signal)}>Retry</button></p>
      {:else if next}<button disabled={busy} onclick={()=>loadPage(next,controller.signal)}>Load more</button>
      {:else if !busy && !rows.length}<p>No matching observations.</p>{/if}
    </section>
  {/if}
  <dialog bind:this={dialog} aria-label="Interval details">
    <div class="section-header"><h2>Interval details</h2><button onclick={()=>dialog.close()}>Close</button></div>
    {#if selected}
      <p>{stamp(selected[1])} – {stamp(selected[2])} UTC</p>
      {#if selected[3]===null}<p>No stored row covers this interval.</p>{/if}
      <pre>{JSON.stringify(detail(byId.get(selected[0])!,selected),null,2)}</pre>
    {/if}
  </dialog>
</div>
<style>
  .explorer{padding:24px 0;max-width:1450px;margin:auto;font-size:14px}
  .explorer>div h2{font-size:26px}
  .filters{display:flex;align-items:end;gap:12px;flex-wrap:wrap;margin-bottom:18px}
  label,.filters :global(details){flex:1 1 144px;min-width:0;color:var(--muted)}
  label:first-child{flex-basis:185px}
  select,input{display:block;width:100%;height:42px;margin-top:5px;border:1px solid var(--line);border-radius:7px;padding:8px;color:var(--normal);background:var(--card)}
  section{margin-bottom:20px}
  table{font-size:14px;white-space:nowrap}
  :global(.explorer th),td{padding:11px 9px;vertical-align:middle}
  :global(.explorer th){position:sticky;top:0;background:var(--card);font-size:14px}
  tr{cursor:pointer}
  tbody tr:hover{background:var(--track)}
  td:nth-child(5){text-align:right;font-weight:650}
  .hint,.section-header span{color:var(--muted)}
  .hint{margin-bottom:12px}
  strong,td:nth-child(6){color:var(--accent)}
  td.missing{color:var(--map-warn)}
  td.estimated{color:var(--below)}
  td.unverified{color:var(--map-warn)}
  dialog{width:min(500px,94%);background:var(--card);color:inherit;border:1px solid var(--line);border-radius:12px}
  dialog::backdrop{background:#020a13bb}
  pre{overflow:auto;background:var(--track);padding:12px;color:var(--accent)}
</style>
