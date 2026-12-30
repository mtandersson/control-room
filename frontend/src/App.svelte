<script lang="ts">
  import { onMount } from 'svelte';
  import Dashboard from './dashboard/Dashboard.svelte';
  import LiveDashboard from './dashboard/LiveDashboard.svelte';
  type Mode = 'demo'|'live';
  let mode = $state<Mode>('demo');
  let live = $state(false);
  let initialized = $state(false);
  // A server with the private live view opts in explicitly, so it is the
  // default there. Everywhere else the synthetic demo is all there is.
  const restore = () => { mode = live && new URLSearchParams(location.search).get('mode') !== 'demo' ? 'live' : 'demo'; initialized = true; };
  function switchMode(next:Mode) {
    const url=new URL(location.href);
    for(const key of ['at','series','zone','border','as_of','view']) url.searchParams.delete(key);
    if(next==='demo'&&live) url.searchParams.set('mode',next); else url.searchParams.delete('mode');
    history.pushState(null,'',url); mode=next;
  }
  onMount(()=>{
    const probe=new AbortController();
    // A separate probe so that opening the page never triggers an upstream fetch.
    fetch('/api/v1/live/se/available',{signal:probe.signal}).then(result=>{ live=result.status===204; }).catch(()=>{}).finally(()=>{ if(!probe.signal.aborted) restore(); });
    addEventListener('popstate',restore);
    return()=>{probe.abort();removeEventListener('popstate',restore);};
  });
</script>
{#if initialized}
  {#if mode==='live'}
    <LiveDashboard openDemo={()=>switchMode('demo')}/>
  {:else}
    {#if live}<p class="live-return"><button type="button" onclick={()=>switchMode('live')}>← Real data, SE1–SE4</button></p>{/if}
    <Dashboard/>
  {/if}
{/if}
