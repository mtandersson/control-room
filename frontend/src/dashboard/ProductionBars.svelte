<script lang="ts">
  import type { Production, Usual, ZoneHistory } from '../api/generated/types.gen';
  import { formatInstant, formatTime, formatValue } from './model';
  import { fromNed, latestMix, listed } from './live-power';
  import NedCredit from './NedCredit.svelte';
  import type { MixRow } from './live-power';
  import { historicalMix } from './history-model';
  let { production, usual, error, historical = null }: { production: Production|null; usual: Usual|null; error: string; historical?:{at:number;frame:ZoneHistory|null;message:string}|null } = $props();
  let pastMix = $derived(historical?.frame ? historicalMix(historical.frame) : null);
  let mix = $derived(historical ? pastMix : production ? latestMix(production, usual) : null);
  // More than the usual delay of an hour or two.
  let behind = $derived(!historical && production?.generation_status === 'ok' && !!mix?.at && Date.now() - Date.parse(mix.at) > 3 * 3_600_000);
  let ranges = $derived(mix ? [...mix.rows, ...mix.silent].flatMap(r => r.usual ? [r.usual] : []) : []);
  // The normal level of a type that produces little now must fit too.
  let largest = $derived(Math.max(1, ...(mix?.rows ?? []).map(r => r.mw ?? 0), ...ranges.map(u => u.normal)));
  const place = (mw: number) => `${Math.max(0, mw) / largest * 100}%`;
  const whole = (mw: number) => formatValue(Math.round(mw));
  const explain = (u: MixRow['usual']) => u ? `Normal for the hour: ${whole(u.normal)} MW, usually ${whole(u.low)} to ${whole(u.high)}` : undefined;
</script>
<div class="head production-head"><h3>{historical ? 'Production then' : 'Production now'}</h3>{#if mix?.rows.length && mix.total !== null}<span>{whole(mix.total)} MW{(pastMix?.incomplete || mix.rows.some(r => r.missing.length)) ? ', incomplete' : ''}</span>{/if}</div>
{#if mix && (mix.rows.length || mix.silent.length)}
  <ul class="production-bars">{#each mix.rows as row (row.type)}
    {const normalText = $derived(explain(row.usual))}
    {const historicalText = $derived('normalContext' in row ? [normalText && row.normalContext ? `${normalText} · ${row.normalContext}` : row.normalUnavailable, row.source?.attribution].filter(Boolean).join(' · ') : normalText)}
    <li title={historicalText || undefined}><span class="name">{row.name}{#if row.apart}<small>at {Date.now() - Date.parse(row.at) > 12 * 3_600_000 ? formatInstant(row.at) : formatTime(row.at)}</small>{/if}</span>
      <span class="track">{#if row.mw !== null}<i class={[row.level, row.missing.length && 'partial']} style:width={place(row.mw)}></i>{/if}{#if row.usual}<b style:left={place(row.usual.normal)}></b>{/if}</span>
      <strong class={row.level}>{#if row.level}<span aria-hidden="true">{row.level === 'above' ? '▲' : '▼'}</span><span class="sr-only">{row.level} normal, </span>{/if} {row.mw === null ? '—' : whole(row.mw)}</strong>{#if row.usual}<span class="sr-only">{'normalContext' in row && row.normalContext ? `${normalText} · ${row.normalContext}` : normalText}</span>{/if}
      {#if row.mw === null}<small class="silent">{row.missing.length ? listed(row.missing) : 'Not reported for this hour.'}</small>
      {:else if row.missing.length}<small class="silent">Incomplete, without {listed(row.missing)}</small>{/if}
      {#if 'estimated' in row && row.mw !== null && row.estimated}<small class="silent">Estimated / provisional</small>{/if}
      {#if 'normalUnavailable' in row && row.mw !== null && row.normalUnavailable && !historical?.frame?.usual.unavailable}<small class="silent" title={row.normalUnavailable}>Normal unavailable</small>{/if}
      {#if 'source' in row && row.source}<span class="sr-only">Source: {row.source.attribution}</span>{/if}
    </li>
  {/each}
  {#each mix.silent as row (row.type)}
    <li title={explain(row.usual)}><span class="name">{row.name}</span>
      <span class="track">{#if row.usual}<b style:left={place(row.usual.normal)}></b>{/if}</span><strong>—</strong>
      <small class="silent">Not reported since {formatInstant(row.since)}</small></li>
  {/each}</ul>
  {#if ranges.length}
    <p class="key"><span><b></b> Normal for the hour</span><span class="above">▲ above</span><span class="below">▼ below normal</span></p>
    {#if historical}<p>Normal is the median at the same local hour, ±15 calendar days in up to three prior years; at least 15 complete days in each of two seasons. Above and below are outside the 5–95% range.</p>
    {:else}<p>Normal is the middle value at the same hour, within 15 days of today's date, in up to three earlier years. Above and below are outside what nine days in ten had.</p>{/if}
  {:else if historical?.frame?.usual.unavailable}<p>{historical.frame.usual.unavailable}</p>
  {:else if usual?.reading}<p>Reading earlier years to show what is normal…</p>{/if}
  {#if historical}<p>Completed hour from {formatInstant(mix.at!)}. Normal uses stored values as of the selected cutoff; later imports or revisions are excluded. Actual readings may have been revised.</p>
  {:else}
  {#if behind}<p class="behind">The source is late: most values are from {formatInstant(mix.at!)}.</p>{/if}
  <p>{production?.generation_name}{mix.at && !behind ? `, from ${formatInstant(mix.at)}` : ''}{production?.generation_status === 'stale' ? '. Last refresh failed; showing earlier values.' : production?.generation_status === 'pending' ? '. Awaiting a reading.' : ''}</p>
  {#if production?.generation_note}<p>{production.generation_note}</p>{/if}
  {#if production && fromNed(production.sources)}<NedCredit/>{/if}
  {/if}
{:else}
  {#if historical}<p>{historical.message || 'No stored production values for this completed hour.'}</p>
  {:else}<p>{error || (production?.generation_status === 'pending' ? 'Awaiting the first production reading…' : production ? 'No production values for this zone.' : 'Reading production…')}</p>{/if}
{/if}
<style>
  .head { display:flex; justify-content:space-between; align-items:baseline; margin:12px 0 4px; }
  h3 { font-size:13px; margin:0; }
  .head span, p { font-size:11px; color:var(--muted); margin:4px 0 0; }
  ul { list-style:none; margin:0; padding:0; }
  li { display:grid; grid-template-columns:90px minmax(0,1fr) 60px; gap:0 8px; align-items:center; font-size:12px; padding:2px 0; }
  small { font-size:11px; color:var(--muted); }
  .name small { display:block; }
  .behind { color:var(--map-warn); }
  .silent { grid-column:2 / -1; }
  .track { position:relative; height:8px; border-radius:4px; background:var(--track); }
  i { display:block; height:8px; border-radius:4px; background:var(--accent); }
  i.above { background:var(--above); }
  /* Striped: there is more than the bar shows. */
  i.partial { background:repeating-linear-gradient(135deg, var(--accent) 0 4px, transparent 4px 7px); }
  i.below { background:var(--below); }
  /* The normal level, set off from the bar on both sides. */
  .track b { position:absolute; top:-3px; width:2px; height:14px; margin-left:-1px; background:var(--normal); box-shadow:0 0 0 1px var(--card); }
  strong { text-align:right; font-variant-numeric:tabular-nums; white-space:nowrap; }
  strong > span { font-size:9px; }
  .above { color:var(--above); }
  .below { color:var(--below); }
  .key { display:flex; flex-wrap:wrap; gap:2px 12px; margin-top:8px; }
  .key b { display:inline-block; width:2px; height:11px; margin-right:4px; vertical-align:-1px; background:var(--normal); }
</style>
