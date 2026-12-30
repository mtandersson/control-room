<script lang="ts">
  import { onMount } from 'svelte';
  import Dashboard from './dashboard/Dashboard.svelte';
  import HistoryDashboard from './dashboard/HistoryDashboard.svelte';
  import LiveDashboard from './dashboard/LiveDashboard.svelte';
  import { getJson } from './dashboard/model';
  import { hasRetainedBounds, usableCoverage } from './dashboard/history-model';
  import type { Capabilities } from './dashboard/history-model';
  type Mode = 'demo'|'persisted'|'live';
  let mode = $state<Mode>('demo');
  let live = $state(false);
  let initialized = $state(false);
  let capabilities = $state<Capabilities|null>(null);
  let capabilityEpoch = $state(0);
  let probing = $state(true);
  let refreshing = $state(false);
  let availabilityPolling = $state(false);
  let retained = $derived(capabilities!==null&&hasRetainedBounds(capabilities));
  // Only an explicitly authorized but initially empty catalog is polled.
  // Never poll an absent or denied catalog, and stop once bounds appear.
  const INITIAL_CHECK_DELAY_MS=15_000, MAX_INITIAL_CHECKS=20, REQUEST_TIMEOUT_MS=10_000;
  let initialChecks=0, everRetained=false, generation=0, mounted=false;
  let currentRequest:AbortController|undefined;
  let pollTimer:ReturnType<typeof setTimeout>|undefined;
  // A server with the private live view opts in explicitly, so it is the
  // default there. Everywhere else the synthetic demo stays the default.
  const restore = () => { const asked=new URLSearchParams(location.search).get('mode'); mode = asked==='persisted'?'persisted':live&&asked!=='demo'?'live':'demo'; initialized=true; };
  function switchMode(next:Mode) {
    const url=new URL(location.href);
    for(const key of ['at','series','zone','border','as_of','view']) url.searchParams.delete(key);
    if(next==='persisted' || (next==='demo'&&live)) url.searchParams.set('mode',next); else url.searchParams.delete('mode');
    history.pushState(null,'',url); mode=next;
  }
  function stopPoll() {
    if(pollTimer!==undefined)clearTimeout(pollTimer);
    pollTimer=undefined;availabilityPolling=false;
  }
  function scheduleInitialCheck() {
    if(!mounted||everRetained||!capabilities||hasRetainedBounds(capabilities)||initialChecks>=MAX_INITIAL_CHECKS)return;
    availabilityPolling=true;
    pollTimer=setTimeout(()=>{pollTimer=undefined;initialChecks++;void refreshCapabilities();},INITIAL_CHECK_DELAY_MS);
  }
  async function refreshCapabilities() {
    if(!mounted)return;
    const request=++generation;
    stopPoll();currentRequest?.abort();
    const controller=new AbortController();currentRequest=controller;
    refreshing=true;
    const timeout=setTimeout(()=>controller.abort(),REQUEST_TIMEOUT_MS);
    const isCurrent=()=>mounted&&request===generation;
    try {
      const result=await getJson<Capabilities>('/api/v1/persisted/capabilities',{},controller.signal);
      if(!isCurrent())return;
      if(controller.signal.aborted)throw new Error('Capability request timed out.');
      capabilities=usableCoverage(result).length>0?result:null;
      capabilityEpoch++;
      if(capabilities&&hasRetainedBounds(capabilities))everRetained=true;
    } catch {
      if(!isCurrent())return;
      // Fail closed on unavailable, denied, malformed or timed-out refreshes;
      // the URL keeps the user's historical series and delivery interval.
      capabilities=null;capabilityEpoch++;
    } finally {
      clearTimeout(timeout);
      if(isCurrent()) {currentRequest=undefined;probing=false;refreshing=false;scheduleInitialCheck();}
    }
  }
  onMount(()=>{
    mounted=true;void refreshCapabilities();
    const probe=new AbortController();
    // A separate probe so that opening the page never triggers an upstream fetch.
    fetch('/api/v1/live/se/available',{signal:probe.signal}).then(result=>{ live=result.status===204; }).catch(()=>{}).finally(()=>{ if(!probe.signal.aborted) restore(); });
    addEventListener('popstate',restore);
    return()=>{mounted=false;generation++;stopPoll();currentRequest?.abort();probe.abort();removeEventListener('popstate',restore);};
  });
</script>
{#if initialized}
  {#if mode==='live'}
    <LiveDashboard openDemo={()=>switchMode('demo')}/>
  {:else if mode==='demo'}
    {#if live}<p class="live-return"><button type="button" onclick={()=>switchMode('live')}>← Real data, SE1–SE4</button></p>{/if}
    <Dashboard historyAvailable={capabilities!==null} openHistory={()=>switchMode('persisted')}/>
  {:else if capabilities&&retained}
    <HistoryDashboard {capabilities} {capabilityEpoch} {refreshing} refreshRetained={refreshCapabilities} openDemo={()=>switchMode('demo')}/>
  {:else}
    <main class="dashboard"><section class="panel"><h1>Historical observations</h1>
      {#if probing}<p role="status">Checking historical archive availability…</p>
      {:else if capabilities}
        <p role="status">Waiting for retained observations. Authorized historical series have no retained interval bounds yet. No synthetic data has been substituted.</p>
        <p class="notice">{refreshing?'Checking retained availability…':availabilityPolling?'Checking availability periodically, for a limited time.':'Automatic availability checks paused. Refresh to check again.'} Historical observations are not live readings.</p>
      {:else}<p role="alert">Historical observations are not available on this server. No synthetic data has been substituted.</p>{/if}
      <button type="button" disabled={refreshing} onclick={refreshCapabilities}>Refresh retained observations</button>
      <button type="button" onclick={()=>switchMode('demo')}>Open synthetic demo</button>
    </section></main>
  {/if}
{/if}
