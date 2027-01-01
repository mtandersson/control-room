<script lang="ts">
  import SourceCredit from './SourceCredit.svelte';
  import ScrollRegion from './ScrollRegion.svelte';
  import NedCredit from './NedCredit.svelte';
  import { sourceCatalog, sourceName, seriesName, scopeName, termsName, creditKey } from './source-display';
  import type { LiveData } from './live-data.svelte';
  let { data, onCoverage }: { data: LiveData; onCoverage: () => void } = $props();
  let search = $state('');
  const ownerOnly=sourceCatalog.every(row=>row.audience==='owner-only');
  const providers = [...new Set(sourceCatalog.map(row=>row.provider))].map(id=>({
    id, name:sourceName(id), rows:sourceCatalog.filter(row=>row.provider===id),
  })).sort((a,b)=>a.name.localeCompare(b.name));
  const grouped = (rows:typeof sourceCatalog) => {
    const groups = new Map<string,{credit:typeof rows[number]['credit'];audience:string;rows:typeof rows}>();
    for (const row of rows) {
      const key=creditKey(row.credit)+row.audience;
      const group=groups.get(key)??{credit:row.credit,audience:row.audience,rows:[]};
      group.rows.push(row); groups.set(key,group);
    }
    return [...groups.values()];
  };
  let visible = $derived(providers.filter(provider=>{
    const q=search.trim().toLowerCase();
    return !q || [provider.id, provider.name, ...provider.rows.flatMap(row=>[seriesName(row.series,row.provider),scopeName(row.scope),row.credit.attribution,termsName(row.credit.terms),row.audience,row.eligibility,row.limitation??""])].join(' ').toLowerCase().includes(q);
  }));
  // Rates already loaded during the normal dashboard session can be inspected
  // here. Opening the catalogue directly does not start any readers.
  let rates = $derived(data.europe?.rates ?? []);
  const figure = (value: number) => value.toLocaleString('en-GB', { maximumSignificantDigits: 6 });
</script>

<section class="sources-view" aria-labelledby="sources-heading">
  <div class="catalogue-head">
    <div><h2 id="sources-heading" tabindex="-1">Data sources</h2><p class="notice">The central reference for the providers, datasets and terms registered in Control Room.</p></div>
    <button type="button" class="plain-link" onclick={onCoverage}>Actual stored coverage →</button>
  </div>
  <section class="panel policy" aria-label="Data access and licensing">
    <strong>{ownerOnly?'Private dashboard · owner-only data':'Reviewed data-access policies'}</strong>
    <p>These are the reviewed source descriptions, not an inventory of enabled readers or a promise of availability. {ownerOnly?'All current live grants restrict display to the local owner.':'The audience shown for each grant describes Control Room’s display policy.'} A provider's open licence or access to its API is not permission to republish this dashboard. Source-specific terms apply; some public reuse is limited to particular series.</p>
  </section>
  <div class="catalogue-search"><label>Find a source or series <input type="search" placeholder="Provider, price, flow, licence…" bind:value={search}/></label><p role="status">{visible.length} of {providers.length} providers · {sourceCatalog.length} registered grants</p></div>
  <div class="provider-grid">
    {#each visible as provider (provider.id)}
      <article class="panel provider-card" data-provider={provider.id}>
        <header><h3>{provider.name}</h3><span>{provider.id}</span></header>
        {#if provider.id==='rebase-ned'}<NedCredit/>{/if}
        {#each grouped(provider.rows) as group (creditKey(group.credit)+group.audience)}
          <div class="grant-group">
            <div class="grant-heading"><strong>{group.audience==='owner-only'?'Owner only':'Public grant'}</strong><a href={group.credit.terms} target="_blank" rel="noreferrer">{termsName(group.credit.terms)}</a></div>
            <ul>{#each group.rows as row (row.series+'|'+row.scope)}<li><strong title={row.series}>{seriesName(row.series,row.provider)}</strong> <span>· {scopeName(row.scope)}</span>{#if row.eligibility==='pending-review'} <strong class="warn">Unavailable · terms pending review</strong><p>{row.limitation}</p>{:else if row.eligibility==='conditional-private'} <strong class="warn">Private use · terms to confirm</strong><p>{row.limitation}</p>{/if}</li>{/each}</ul>
            <p class="credit">{group.credit.attribution}</p><a class="source-link" href={group.credit.source} target="_blank" rel="noreferrer">Source website</a>
          </div>
        {/each}
      </article>
    {:else}<p class="notice">No matching providers.</p>{/each}
  </div>
  {#if rates.length}
    <section class="panel rates"><h2 id="rates-title">Last loaded exchange rates</h2>
      <p class="notice">Prices in another currency use the rate of their delivery day, or the last rate before weekends and holidays. These values were loaded in another dashboard view and are not refreshed here.</p>
      <ScrollRegion labelledby="rates-title" marginTop="8px"><table>
        <thead><tr><th scope="col">Currency</th><th scope="col">Per €</th><th scope="col">Date</th><th scope="col">Source</th></tr></thead>
        <tbody>{#each rates as rate (rate.currency)}<tr><th scope="row">{rate.currency}</th><td>{figure(rate.per_euro)}</td><td>{rate.date}{#if rate.status !== 'ok'} <span class="warn">Last refresh failed</span>{/if}</td><td><SourceCredit credit={rate.source}/></td></tr>{/each}</tbody>
      </table></ScrollRegion>
    </section>
  {/if}
  <section class="panel geography"><h2>Geographic data</h2>
    <p>Approximate bidding-zone boundaries: <a href="https://electricity-spot.com/data#the-boundaries-and-why-they-exist" target="_blank" rel="noreferrer">Electricity Spot</a> · <a href="https://www.naturalearthdata.com/" target="_blank" rel="noreferrer">Natural Earth</a> · <a href="https://creativecommons.org/licenses/by/4.0/" target="_blank" rel="noreferrer">CC BY 4.0</a>. Modified coastlines and national borders; schematic connections, not infrastructure routes.</p>
    <p>Optional detailed map: © <a href="https://www.openstreetmap.org/copyright" target="_blank" rel="noreferrer">OpenStreetMap contributors</a> · <a href="https://opendatacommons.org/licenses/odbl/" target="_blank" rel="noreferrer">ODbL</a>. Local archives use <a href="https://docs.protomaps.com/basemaps/downloads" target="_blank" rel="noreferrer">Protomaps</a> and Natural Earth; the optional online map uses <a href="https://openfreemap.org/" target="_blank" rel="noreferrer">OpenFreeMap</a> and <a href="https://openmaptiles.org/" target="_blank" rel="noreferrer">OpenMapTiles</a>. Attribution is also retained on the map.</p>
  </section>
</section>

<style>
  .sources-view { padding:18px 0 0; }
  .catalogue-head,.catalogue-search { display:flex; flex-wrap:wrap; align-items:center; justify-content:space-between; gap:8px 16px; margin-bottom:12px; }
  .catalogue-head h2 { font-size:24px; }
  .catalogue-head button { min-height:44px; }
  .policy { margin-bottom:16px; }
  .policy p,.geography p { font-size:12px; color:var(--muted); line-height:1.55; margin:5px 0; }
  .catalogue-search label { display:grid; gap:4px; font-size:12px; width:min(340px,100%); }
  .catalogue-search input { width:100%; min-width:0; border:1px solid var(--line); background:var(--card); padding:9px 10px; min-height:44px; border-radius:7px; color:var(--normal); }
  .catalogue-search p { font-size:12px; color:var(--muted); }
  .provider-grid { display:grid; grid-template-columns:repeat(auto-fit,minmax(min(345px,100%),1fr)); gap:12px; align-items:start; }
  .provider-card header { display:flex; flex-wrap:wrap; align-items:baseline; gap:4px 12px; justify-content:space-between; }
  .provider-card h3 { font-size:15px; font-weight:650; }
  .provider-card header span { font-size:11px; color:var(--muted); }
  .grant-group { border-top:1px solid var(--line); padding-top:9px; margin-top:9px; font-size:12px; overflow-wrap:anywhere; }
  .grant-heading { display:flex; align-items:center; justify-content:space-between; gap:8px; color:var(--muted); font-size:11px; }
  .grant-heading strong { font-weight:550; }
  .grant-group ul { list-style:none; margin:6px 0; padding:0; }
  .grant-group li { margin:3px 0; }
  .grant-group li span,.credit { color:var(--muted); }
  .source-link { display:inline-block; margin-top:4px; }
  .provider-card header,.policy,.geography { overflow-wrap:anywhere; }
  .rates,.geography { margin-top:14px; }
  table { width:auto; font-size:12px; }
  th,td { text-align:left; padding:6px 14px 6px 0; }
  thead th { text-transform:none; letter-spacing:0; }
</style>
