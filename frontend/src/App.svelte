<script lang="ts">
  import { onMount } from 'svelte';
  import Dashboard from './dashboard/Dashboard.svelte';
  import HistoryDashboard from './dashboard/HistoryDashboard.svelte';
  import { getJson } from './dashboard/model';
  import { usableCoverage } from './dashboard/history-model';
  import type { Capabilities } from './dashboard/history-model';
  let mode = $state<'demo'|'persisted'>('demo');
  let initialized = $state(false);
  let capabilities = $state<Capabilities|null>(null);
  let probing = $state(true);
  const restore = () => { mode = new URLSearchParams(location.search).get('mode')==='persisted'?'persisted':'demo'; initialized=true; };
  function switchMode(next:'demo'|'persisted') {
    const url=new URL(location.href);
    for(const key of ['at','series','zone','border','as_of']) url.searchParams.delete(key);
    if(next==='persisted') url.searchParams.set('mode','persisted'); else url.searchParams.delete('mode');
    history.pushState(null,'',url); mode=next;
  }
  onMount(()=>{
    restore(); const controller=new AbortController();
    getJson<Capabilities>('/api/v1/persisted/capabilities',{},controller.signal).then(result=>{
      if(!controller.signal.aborted) { capabilities=usableCoverage(result).length>0?result:null; }
    }).catch(()=>{ if(!controller.signal.aborted) capabilities=null; }).finally(()=>{if(!controller.signal.aborted) probing=false;});
    addEventListener('popstate',restore); return()=>{controller.abort();removeEventListener('popstate',restore);};
  });
</script>
{#if initialized}
  {#if mode==='demo'}
    <Dashboard historyAvailable={capabilities!==null} openHistory={()=>switchMode('persisted')}/>
  {:else if capabilities}
    <HistoryDashboard {capabilities} openDemo={()=>switchMode('demo')}/>
  {:else}
    <main class="dashboard"><section class="panel"><h1>Historical observations</h1>{#if probing}<p role="status">Checking historical archive availability…</p>{:else}<p role="alert">Historical observations are not available on this server. No synthetic data has been substituted.</p><button type="button" onclick={()=>switchMode('demo')}>Open synthetic demo</button>{/if}</section></main>
  {/if}
{/if}
