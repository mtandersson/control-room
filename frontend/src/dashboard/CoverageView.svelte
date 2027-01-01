<script lang="ts">
  import { dashboardData, reasonOf } from '../api/client';
  import { getDataCoverage } from '../api/generated/sdk.gen';
  import type { DataCoverage, CoverageZone, CoverageMeasure } from '../api/generated/types.gen';
  import CoverageCell from './CoverageCell.svelte';
  import BackfillProgress from './BackfillProgress.svelte';
  import CoverageProfile from './CoverageProfile.svelte';
  import NedCredit from './NedCredit.svelte';
  import { best, stamp, WINDOW } from './coverage-model';
  import { zoneDisplayName } from './zone-display';
  let report=$state.raw<DataCoverage|null>(null), loading=$state(true), error=$state(''), refresh=$state(0);
  let search=$state(''), incomplete=$state(false), selected=$state<string|null>(null);
  const primary:CoverageMeasure[]=['day_ahead_price','load','generation'];
  const profile=(zone:CoverageZone, measure:CoverageMeasure)=>zone.profiles.find(p=>p.measure===measure);
  const links=(zone:string)=>report?.borders.filter(b=>b.a===zone||b.b===zone)??[];
  const complete=(zone:CoverageZone, measure:CoverageMeasure)=>best(profile(zone,measure),zone.zone)?.seconds===WINDOW;
  const fullLinks=(zone:string)=>links(zone).filter(b=>best(b.flow,b.a)?.seconds===WINDOW).length;
  const anyLinks=(zone:string)=>links(zone).filter(b=>(best(b.flow,b.a)?.seconds??0)>0).length;
  let rows=$derived((report?.zones??[]).filter(z=>{
    const term=search.trim().toLowerCase();
    return (!term||z.zone.toLowerCase().includes(term)||zoneDisplayName(z.zone).toLowerCase().includes(term))
      && (!incomplete||!primary.every(m=>complete(z,m))||fullLinks(z.zone)!==links(z.zone).length);
  }).sort((a,b)=>zoneDisplayName(a.zone).localeCompare(zoneDisplayName(b.zone))));
  $effect(()=>{
    refresh;
    const c=new AbortController();
    loading=true;error='';
    dashboardData(c.signal,signal=>getDataCoverage({signal})).then(value=>{
      if(!c.signal.aborted)report=value;
    }).catch(failure=>{if(!c.signal.aborted)error=reasonOf(failure);})
      .finally(()=>{if(!c.signal.aborted)loading=false;});
    return ()=>c.abort();
  });
</script>
<section class="coverage-view">
  <div class="coverage-head">
    <div><p class="eyebrow">DATA QUALITY · STORAGE AUDIT</p><h2>Data Coverage</h2><p>What is actually stored, independently of collection progress or successful requests.</p></div>
    <button onclick={()=>refresh++} disabled={loading}>{loading?'Reading SQLite…':'Refresh coverage'}</button>
  </div>
  {#if error}<p role="alert" class="error">{error}{report?' · Showing the previous audit.':''}</p>{/if}
  {#if loading && !report}<p role="status">Reading stored interval coverage…</p>{/if}
  {#if report}
    <div class="period"><strong>Last 168 completed hours</strong><span>{stamp(report.from)} – {stamp(report.to)}</span><small>Audit: {stamp(report.generated_at)}</small></div>
    <div class="coverage-cards">
      {#each primary as measure,i}
        <article><span>{['Day-ahead price','Load','Generation'][i]}</span><strong>{report.zones.filter(z=>complete(z,measure)).length}<small> / {report.zones.length} zones</small></strong><p>100% non-legacy stored intervals in the best single-source known-series view.</p></article>
      {/each}
      <article><span>Physical links</span><strong>{report.borders.filter(b=>best(b.flow,b.a)?.seconds===WINDOW).length}<small> / {report.borders.length} links</small></strong><p>100% non-legacy stored intervals from one source for each signed link.</p></article>
    </div>
    <div class="collector"><strong>Collection:</strong><span>{report.collection.offline?'Offline — no upstream reads':report.collection.recent_power?'Recent power enabled':'Recent power disabled'}</span><span>{report.collection.history?'Historical backfill enabled':'Historical backfill inactive'} ({report.collection.history_days} days; flow {report.collection.flow_days} days)</span><span>{report.collection.durable?'Durable storage':'In-memory storage'}</span></div>
    {#if report.backfill}<BackfillProgress report={report.backfill}/>{/if}
    <p class="caveat"><strong>How to read this:</strong> Percentages are time with a stored interval clipped to the selected window, not values reported or physical-grid completeness. Each series has a seven-day denominator. Generation uses the least-covered known type of one best source, not a simultaneous intersection or a complete fuel roster. Stored estimates count separately; zeros count as data. Legacy Grid imports with unknown native duration are reported separately and excluded from coverage, never certified merely because they are stored. A configured reader is not proof of publication. “Stale” here means the latest completed stored interval is over 24 hours old, not a provider SLA.</p>
    {#if report.zones.some(z=>z.profiles.some(p=>p.sources.some(s=>s.source==='rebase-ned' && s.series.length))) || report.backfill?.sources.some(s=>s.source==='rebase-ned')}<NedCredit/>{/if}
    <div class="legend"><span><i class="recorded"></i> Stored, not marked estimated</span><span><i class="estimate"></i> Marked estimated</span><span><i class="unverified"></i> Unverified legacy Grid</span><span><i class="gap"></i> No stored interval</span><small>Seven bars = seven consecutive 24-hour blocks, oldest first. Each shows aggregate proportions, not the within-day position of gaps.</small></div>
    <div class="filters"><label>Find zone <input type="search" bind:value={search} placeholder="Sweden, SE4…"/></label><label><input type="checkbox" bind:checked={incomplete}/> Only zones with coverage gaps</label><small>{rows.length} of {report.zones.length} zones</small></div>
    <!-- svelte-ignore a11y_no_noninteractive_tabindex (a scroll area must be reachable by keyboard) -->
    <div class="matrix-scroll" role="region" aria-label="Bidding zone coverage matrix" tabindex="0">
      <table class="matrix">
        <thead><tr><th scope="col">Area</th><th scope="col">Day-ahead price</th><th scope="col">Load</th><th scope="col">Generation</th><th scope="col">Physical links</th></tr></thead>
        <tbody>
          {#each rows as zone (zone.zone)}
            <tr>
              <th scope="row"><button class="zone-button" aria-expanded={selected===zone.zone} onclick={()=>selected=selected===zone.zone?null:zone.zone}>{zoneDisplayName(zone.zone)} <span aria-hidden="true">{selected===zone.zone?'▴':'▾'}</span></button></th>
              {#each primary as measure,i}<td data-label={['Day-ahead price','Load','Generation'][i]}><CoverageCell profile={profile(zone,measure)} area={zone.zone} from={report.from} to={report.generated_at}/></td>{/each}
              <td data-label="Physical links">{#if links(zone.zone).length}<strong>{fullLinks(zone.zone)}/{links(zone.zone).length} full</strong><small>{anyLinks(zone.zone)} with any stored time</small>{:else}<span class="muted">No catalog links</span>{/if}</td>
            </tr>
            {#if selected===zone.zone}
              <tr class="details"><td colspan="5"><div class="detail-body">
                <h3>{zoneDisplayName(zone.zone)} · stored series</h3>
                <p>Expand a measure to inspect individual sources, times, estimates, coverage gaps and reported cadence.</p>
                {#each zone.profiles as p}<CoverageProfile profile={p} from={report.from} to={report.generated_at}/>{/each}
                <h3>Incident physical links and directional capacities</h3>
                {#each links(zone.zone) as border}
                  <div class="border"><h4>{zoneDisplayName(border.a)} ↔ {zoneDisplayName(border.b)}</h4>
                    <CoverageProfile profile={border.flow} from={report.from} to={report.generated_at} label="Signed net physical flow"/>
                    <CoverageProfile profile={border.forward_capacity} from={report.from} to={report.generated_at} label={border.a+' → '+border.b+' capacity'}/>
                    <CoverageProfile profile={border.reverse_capacity} from={report.from} to={report.generated_at} label={border.b+' → '+border.a+' capacity'}/>
                  </div>
                {/each}
              </div></td></tr>
            {/if}
          {:else}<tr><td colspan="5">No matching zones.</td></tr>{/each}
        </tbody>
      </table>
    </div>
  {/if}
</section>
<style>
  .coverage-view{max-width:1440px;margin:0 auto}.coverage-head{display:flex;align-items:center;justify-content:space-between;gap:16px;margin:16px 0}.coverage-head h2{margin:0;font-size:1.75rem}.coverage-head p{margin:3px 0;color:var(--muted)}.eyebrow{font-size:.73rem;font-weight:650;letter-spacing:.11em}
  .period{display:flex;align-items:center;flex-wrap:wrap;gap:10px;padding:12px;border:1px solid var(--line);border-radius:8px;margin-bottom:12px}.period small{margin-left:auto;color:var(--muted)}
  .coverage-cards{display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:10px}.coverage-cards article{background:var(--card);border:1px solid var(--line);border-radius:10px;padding:14px;min-width:0}.coverage-cards article>span{font-size:.85rem;color:var(--muted)}.coverage-cards strong{display:block;font-size:1.7rem;font-variant-numeric:tabular-nums;margin:5px 0}.coverage-cards strong small{font-size:.75rem;color:var(--muted)}.coverage-cards p{font-size:.78rem;color:var(--muted);margin:0}
  .collector,.legend,.filters{display:flex;flex-wrap:wrap;gap:12px;align-items:center;margin:14px 0}.collector{font-size:.83rem}.collector span{border:1px solid var(--line);border-radius:12px;padding:4px 8px}.caveat{font-size:.85rem;color:var(--muted);max-width:115ch;line-height:1.5}.legend span,.legend small{font-size:.78rem;color:var(--muted)}.legend i{display:inline-block;width:12px;height:9px;border-radius:2px;margin-right:4px}.recorded{background:#269e89}.estimate{background:#d09a3a}.unverified{background:repeating-linear-gradient(45deg,#7761aa,#7761aa 3px,#c3b9df 3px,#c3b9df 5px)}.gap{background:var(--line)}.filters input[type=search]{min-height:36px;margin-left:4px;max-width:100%}.filters small{color:var(--muted);margin-left:auto}
  .matrix-scroll{overflow:auto;border:1px solid var(--line);border-radius:9px}.matrix{border-collapse:collapse;width:100%;min-width:720px;background:var(--card)}.matrix>thead th{font-weight:650;background:var(--card);font-size:.85rem;text-align:left;padding:10px}.matrix>tbody>tr>td,.matrix>tbody>tr>th{border-top:1px solid var(--line);padding:10px;vertical-align:top;text-align:left}.matrix>tbody>tr>td>small{display:block;color:var(--muted);font-size:.75rem}.zone-button{padding:5px 8px;text-align:left;background:transparent;border-color:transparent}.zone-button span,.muted,.detail-body p{color:var(--muted);font-size:.8rem}.detail-body{padding:10px 12px}.detail-body h3,.border h4{margin:10px 0}.border{padding:8px 0;border-top:1px solid var(--line)}
  @media(max-width:850px){.coverage-cards{grid-template-columns:repeat(2,minmax(0,1fr))}}
  @media(max-width:650px){
    .matrix-scroll{overflow:visible;border:none}.matrix{min-width:0;display:block;background:transparent}.matrix>thead{position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset(50%)}.matrix>tbody{display:block}
    .matrix>tbody>tr{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:0;border:1px solid var(--line);border-radius:8px;background:var(--card);margin-bottom:8px;overflow:hidden}
    .matrix>tbody>tr>th{grid-column:1/-1;border-top:none;padding:6px}.matrix>tbody>tr>td{min-width:0;padding:8px}.matrix>tbody>tr>td[data-label]::before{content:attr(data-label);display:block;color:var(--muted);font-size:.73rem;margin-bottom:4px}
    .matrix>tbody>tr.details{display:block}.matrix>tbody>tr.details>td{display:block;border-top:none}.matrix>tbody>tr>td[colspan]{grid-column:1/-1}
  }
  @media(max-width:520px){.coverage-head{align-items:flex-start;flex-direction:column}.coverage-cards article{padding:10px}.period{align-items:flex-start;flex-direction:column}.period small{margin:0}.filters{align-items:flex-start;flex-direction:column}.filters small{margin:0}.detail-body{padding:5px}.coverage-cards strong{font-size:1.4rem}}
</style>
