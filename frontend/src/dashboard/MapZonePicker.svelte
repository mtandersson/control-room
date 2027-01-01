<script lang="ts">
  import { onMount, tick } from 'svelte';
  import type { ZoneAnchor } from '../api/generated/types.gen';
  import { mapZoneChoices } from './zone-picker';
  import { shortZone, zoneDisplayName } from './zone-display';
  let { anchors, onChoose }: {anchors:readonly ZoneAnchor[];onChoose:(id:string)=>void}=$props();
  let root:HTMLDivElement;
  let trigger:HTMLButtonElement;
  let input=$state<HTMLInputElement>();
  let open=$state(false),query=$state(''),active=$state(0);
  let choices=$derived(mapZoneChoices(anchors,query));
  let current=$derived(choices[active]);
  const optionId=(id:string)=>`map-zone-option-${id}`;
  async function show(){
    open=true;query='';active=0;
    await tick();input?.focus({preventScroll:true});
  }
  async function close(restoreFocus=false){
    open=false;
    if(restoreFocus){await tick();trigger?.focus({preventScroll:true});}
  }
  function choose(anchor:ZoneAnchor){
    void close();onChoose(anchor.id);
  }
  async function clear(){query='';active=0;await tick();input?.focus({preventScroll:true});}
  async function move(delta:number){
    if(!choices.length)return;
    active=(active+delta+choices.length)%choices.length;
    await tick();document.getElementById(optionId(choices[active]?.id??''))?.scrollIntoView({block:'nearest'});
  }
  function key(event:KeyboardEvent){
    if(event.key==='Escape'){
      event.preventDefault();event.stopPropagation();void close(true);
    }else if(event.target===input&&(event.key==='ArrowDown'||event.key==='ArrowUp')){
      event.preventDefault();void move(event.key==='ArrowDown'?1:-1);
    }else if(event.target===input&&event.key==='Enter'&&current){
      event.preventDefault();choose(current);
    }
  }
  onMount(()=>{
    const outside=(event:Event)=>{if(open&&event.target instanceof Node&&!root.contains(event.target))void close();};
    document.addEventListener('pointerdown',outside);document.addEventListener('focusin',outside);
    return ()=>{document.removeEventListener('pointerdown',outside);document.removeEventListener('focusin',outside);};
  });
</script>

<div class="zone-picker" bind:this={root}>
  <button type="button" class="zone-picker-trigger" title="Find zone by name or code" bind:this={trigger} aria-label="Find a bidding zone" aria-expanded={open} onkeydown={event=>{if(open&&event.key==='Escape')key(event);}} aria-controls={open?'map-zone-search-panel':undefined} onclick={()=>open?void close(true):void show()}>
    <svg aria-hidden="true" viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="10.8" cy="10.8" r="6.4"/><path d="m16 16 4 4"/></svg><span>Find zone</span>
  </button>
  {#if open}
    <div class="zone-search-panel" id="map-zone-search-panel" role="group" aria-label="Find a bidding zone">
      <div class="zone-search-row">
        <input bind:this={input} type="search" role="combobox" aria-label="Search zones by name or code" aria-autocomplete="list" aria-expanded="true" aria-controls="map-zone-options" aria-activedescendant={current?optionId(current.id):undefined} autocomplete="off" placeholder="Name or code…" value={query} onkeydown={key} oninput={event=>{query=event.currentTarget.value;active=0;}}/>
        <button type="button" aria-label="Clear zone search" disabled={!query} onkeydown={key} onclick={clear}>Clear</button>
      </div>
      <p class="zone-search-status" role="status">{!anchors.length?'Reading available zones…':choices.length?`${choices.length} ${choices.length===1?'zone':'zones'}`:'No matching zones'}</p>
      <div class="zone-search-results" role="listbox" id="map-zone-options" aria-label="Matching zones">
        {#each choices as anchor,index (anchor.id)}
          <button type="button" role="option" tabindex="-1" data-choice={anchor.id} id={optionId(anchor.id)} aria-selected={index===active} onclick={()=>choose(anchor)}>
            <span>{zoneDisplayName(anchor.id)}</span><small>{shortZone(anchor.id)}</small>
          </button>
        {/each}
      </div>
    </div>
  {/if}
</div>
<style>
  .zone-picker-trigger { display:flex;align-items:center;gap:4px;padding:7px 8px;white-space:nowrap;min-height:36px;font-size:13px; }
  .zone-picker-trigger svg { flex:none; }
  .zone-search-panel { position:absolute;z-index:8;inset-inline-start:0;top:calc(100% + 6px);width:min(310px,calc(100vw - 48px));max-height:min(330px,41vh);display:flex;flex-direction:column;gap:6px;padding:8px;border:1px solid var(--line);border-radius:10px;background:var(--card);color:var(--map-ink);box-shadow:0 6px 24px #0006; }
  .zone-search-row { display:flex;align-items:center;gap:6px; }
  .zone-search-row input { flex:1;min-width:0;width:100%;border:1px solid var(--line);border-radius:6px;background:var(--card);color:var(--map-ink);padding:7px 8px;font-size:15px;min-height:44px; }
  .zone-search-row input::-webkit-search-cancel-button { display:none; }
  .zone-search-row button { min-height:44px;padding:5px 8px;font-size:13px;flex:none; }
  .zone-search-status { font-size:12px;color:var(--muted);padding:0 2px; }
  .zone-search-results { min-height:0;overflow:auto;overscroll-behavior:contain;display:grid;gap:2px; }
  .zone-search-results button { min-height:44px;display:flex;justify-content:space-between;align-items:center;gap:8px;text-align:left;background:transparent;border-color:transparent;padding:6px 8px;font-size:13px; }
  .zone-search-results button[aria-selected=true] { border-color:var(--accent); }
  .zone-search-results button span { min-width:0;overflow-wrap:anywhere; }
  .zone-search-results small { color:var(--muted);font-size:11px;flex:none; }
  @media(max-width:680px), (max-width:980px) and (max-height:430px) and (orientation:landscape) and (pointer:coarse) { .zone-picker-trigger { min-height:44px;padding:6px 7px; } }
  /* At 320px the labelled button would cover an existing map flow hit.
     Keep a full-size magnifier target; accessible name and tooltip remain. */
  @media(max-width:340px) { .zone-picker-trigger { width:44px;min-width:44px;justify-content:center; } .zone-picker-trigger span { display:none; } }
</style>
