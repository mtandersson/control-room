<script lang="ts">
  import type { CoverageProfile } from '../api/generated/types.gen';
  import CoverageBars from './CoverageBars.svelte';
  import NedCredit from './NedCredit.svelte';
  import { DAY, age, covered, estimated, legacy, percentage, stamp, title } from './coverage-model';
  let { profile, from, to, label }:{profile:CoverageProfile;from:number;to:number;label?:string}=$props();
  const cadence=(seconds:number|null)=>seconds===null?'—':seconds%3600===0?seconds/3600+'h':seconds%60===0?seconds/60+'m':seconds+'s';
</script>
<details class="profile">
  <summary>{label ?? title[profile.measure]} <span>{profile.sources.length} {profile.sources.length===1?'reader':'readers'}</span></summary>
  {#if !profile.sources.length}
    <p>No supported reader for this area and measure.</p>
  {/if}
  {#each profile.sources as source}
    <div class="source">
      <div class="source-head"><strong>{source.source} · {source.area}</strong><span>{source.configured?'Reader configured':'Not configured'}</span></div>
      {#if source.note}<p class="note">{source.note}</p>{/if}
      {#if !source.series.length}
        <p>No stored series. This does not mean zero output or a successful read.</p>
      {:else}
    <!-- svelte-ignore a11y_no_noninteractive_tabindex (a scroll area must be reachable by keyboard) -->
        <div class="scroll" role="region" aria-label={title[profile.measure]+' stored series from '+source.source} tabindex="0"><table>
          <thead><tr><th scope="col">Stored type</th><th scope="col">Seven-day coverage</th><th scope="col">Marked estimated</th><th scope="col">Observed cadence</th><th scope="col">Latest completed / age</th></tr></thead>
          <tbody>{#each source.series as series}
            <tr>
              <th scope="row">{series.variant.replaceAll('_',' ') || title[profile.measure]}<small>{series.unit}</small></th>
              <td><strong>{percentage(covered(series))}</strong><CoverageBars {series} {from}/>
                <small>{stamp(series.days.find(d=>d.first!==null)?.first ?? null)} → {stamp(series.days.findLast(d=>d.last!==null)?.last ?? null)}</small>
                <details class="day-details"><summary>Daily totals</summary><ul>
                  {#each series.days as day,i}<li>{stamp(from+i*DAY)} – {stamp(from+(i+1)*DAY)}: <strong>{percentage(day.covered_seconds,DAY)}</strong> stored, {percentage(day.estimated_seconds,DAY)} marked estimated, {percentage(day.legacy_unverified_seconds ?? 0,DAY)} unverified legacy{#if day.first!==null}<small>First to last: {stamp(day.first)} – {stamp(day.last)}</small>{/if}</li>{/each}
                </ul></details>
              </td>
              <td>{percentage(estimated(series))}{#if legacy(series)}<small>{percentage(legacy(series))} unverified legacy</small>{/if}</td>
              <td>{cadence(series.min_interval_seconds)}{series.min_interval_seconds!==series.max_interval_seconds?' – '+cadence(series.max_interval_seconds):''}</td>
              <td>{stamp(series.latest_end)}{#if series.latest_end!==null}<small>{age(to-series.latest_end)} old{to-series.latest_end>86400?' · stale (>24h)':''} · {cadence(series.latest_interval_seconds)} interval</small>{/if}<small>Written {stamp(series.latest_written)}</small></td>
            </tr>
          {/each}</tbody>
        </table></div>
      {/if}
      {#if source.source==='rebase-ned' && source.series.length}<NedCredit/>{/if}
      <small class="credit">{source.credit.attribution} <a href={source.credit.source} target="_blank" rel="noreferrer">Source</a> · <a href={source.credit.terms} target="_blank" rel="noreferrer">Terms</a></small>
    </div>
  {/each}
</details>
<style>
  .profile{border:1px solid var(--line);border-radius:8px;margin:6px 0;padding:8px 12px}.profile summary{cursor:pointer;font-weight:650}.profile summary span{font-weight:400;color:var(--muted);margin-left:8px;font-size:.8rem}
  .source{margin:12px 0;padding:10px;border-top:1px solid var(--line)}.source-head{display:flex;flex-wrap:wrap;justify-content:space-between;gap:8px}.source-head span,.note,.credit,p{font-size:.82rem;color:var(--muted)}.scroll{overflow-x:auto}table{width:100%;font-size:.83rem;border-collapse:collapse;min-width:740px}th,td{text-align:left;padding:8px;vertical-align:top;border-bottom:1px solid var(--line)}td small,th small{display:block;color:var(--muted);font-size:.73rem;margin-top:3px}.credit{display:block;margin-top:8px}.day-details{margin-top:5px}.day-details summary{font-size:.77rem}.day-details ul{margin:5px 0;padding-left:16px;font-size:.73rem}.day-details li{margin:5px 0}
</style>
