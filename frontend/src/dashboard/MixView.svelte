<script lang="ts">
  import MixChart from './MixChart.svelte';
  import { getJson } from './model';
  import { FUELS, GROUPS, countriesOf, countryName, countryOf, hasZoneFigures, partial, perMonth, perYear, present, share, withoutLeadingZeros, yearsOf } from './mix-model';
  import type { Mix, Period } from './mix-model';
  import type { ZoneAnchor } from './live-model';
  import type { Theme } from './theme';
  let { zone, anchors, theme, onSelect }: { zone: string; anchors: ZoneAnchor[]; theme: Theme; onSelect: (id: string) => void } = $props();
  // A whole country is chosen here only. It gives way when the page's zone changes.
  let whole = $state<{ code: string; beside: string }|null>(null);
  $effect(() => { if (whole && whole.beside !== zone) whole = null; });
  let country = $derived(whole?.beside === zone ? whole.code : hasZoneFigures(zone) ? null : countryOf(zone));
  let countries = $derived(countriesOf(anchors.map(a => a.id)));
  let zones = $derived(anchors.filter(a => hasZoneFigures(a.id)).sort((a, b) => a.id.replace('_', '').localeCompare(b.id.replace('_', ''))));
  // Any zone of a country stands for it in the request.
  let member = $derived(country === null || country === countryOf(zone) ? zone : countries.find(c => c.code === country)?.zone ?? zone);
  function choose(value: string) {
    const [kind, id] = value.split(':');
    if (kind === 'country') whole = { code: id, beside: zone };
    else { whole = null; if (id !== zone) onSelect(id); }
  }
  let by = $state<'year'|'month'>('year');
  let asShare = $state(true);
  let year = $state<string|null>(null);
  let mix = $state<Mix|null>(null);
  let error = $state('');
  let attempt = $state(0);
  $effect(() => {
    const request = new AbortController(), asked = { zone: member, level: country === null ? 'zone' : 'country' };
    void attempt;
    mix = null; error = ''; year = null;
    getJson<Mix>('/api/v1/live/mix', asked, request.signal)
      .then(result => { if (result.mode !== 'private-live-mix') throw new Error(); mix = result; })
      .catch(() => { if (!request.signal.aborted) error = 'The production mix is unavailable.'; });
    return () => request.abort();
  });
  let zoneName = $derived(anchors.find(a => a.id === zone)?.label ?? zone);
  let name = $derived(mix?.level === 'country' ? countryName(mix.country) : zoneName);
  let months = $derived(withoutLeadingZeros(mix?.months ?? []));
  let periods = $derived(by === 'year' ? perYear(months) : perMonth(months, year));
  let groups = $derived(GROUPS.filter(g => periods.some(p => present(p.groups[g.id]))));
  // Fuels get columns of their own only where the source splits them.
  let fuels = $derived(periods.some(p => FUELS.some(([id]) => id !== 'thermal' && p.types[id])) ? FUELS.filter(([id]) => periods.some(p => p.types[id])) : []);
  const twh = (gwh: number) => gwh > 0 && gwh < 5 ? '<0.01' : (gwh / 1000).toFixed(2);
  const cell = (p: Period, gwh: number|undefined, key: string) => gwh === undefined ? '–' :
    (asShare ? `${share(gwh, p.total)?.toFixed(1) ?? '–'} %` : twh(gwh)) + (p.short.has(key) ? '†' : '');
  let gaps = $derived(by === 'year' && periods.some(p => [...groups.map(g => g.id), ...fuels.map(([id]) => id)].some(key => p.short.has(key))));
  let short = $derived(periods.filter(partial).map(p => `${p.id} has ${p.months} ${p.months === 1 ? 'month' : 'months'}`));
</script>
<section class="panel" aria-labelledby="mix-title">
  <h2 id="mix-title">Production mix{mix?.months.length ? ` · ${name}` : ''}</h2>
  <div class="choices">
    <select aria-label="Select country or bidding zone" value={country === null ? `zone:${zone}` : `country:${country}`} onchange={e => choose(e.currentTarget.value)}>
      <optgroup label="Whole countries">{#each countries as c (c.code)}<option value={`country:${c.code}`}>{c.name}</option>{/each}</optgroup>
      <optgroup label="Bidding zones">{#each zones as z (z.id)}<option value={`zone:${z.id}`}>{z.label}</option>{/each}</optgroup>
    </select>
    <div class="group" role="group" aria-label="Years or months">
      <button type="button" aria-pressed={by === 'year'} onclick={() => by = 'year'}>Years</button>
      <button type="button" aria-pressed={by === 'month'} onclick={() => by = 'month'}>Months</button>
    </div>
    <div class="group" role="group" aria-label="Share or energy">
      <button type="button" aria-pressed={asShare} onclick={() => asShare = true}>Share</button>
      <button type="button" aria-pressed={!asShare} onclick={() => asShare = false}>Energy</button>
    </div>
    {#if by === 'month' && mix}
      <select aria-label="Select months" value={year ?? ''} onchange={e => year = e.currentTarget.value || null}>
        <option value="">Latest 24 months</option>
        {#each yearsOf(months).filter(y => months.some(m => m.month.startsWith(y))).reverse() as y (y)}<option value={y}>{y}</option>{/each}
      </select>
    {/if}
  </div>
  {#if error || mix?.status === 'unavailable'}
    <p class="error" role="alert">{error || 'The source did not answer. It is asked again after five minutes at the earliest.'} <button type="button" onclick={() => attempt++}>Try again</button></p>
  {:else if !mix}
    <p role="status">Reading production… The first time can take half a minute.</p>
  {:else if !months.length}
    <p class="notice">There are no monthly figures for {name}.</p>
  {:else}
    <h3>{asShare ? `Share of production per ${by}` : `Production per ${by}, TWh`}</h3>
    <div class="legend">{#each groups as g (g.id)}<span><i style:background={theme.mix[g.id]}></i>{g.name}</span>{/each}</div>
    <MixChart {periods} {asShare} {theme}/>
    <div class="table-scroll"><table>
      <caption class="sr-only">Production mix in {name} per {by}</caption>
      <thead>
        {#if fuels.length}<tr><td colspan={groups.length + 1}></td><th colspan={fuels.length} scope="colgroup" class="split">Burned fuels, split</th><td></td></tr>{/if}
        <tr><th scope="col">{by === 'year' ? 'Year' : 'Month'}</th>{#each groups as g (g.id)}<th scope="col">{g.name}</th>{/each}{#each fuels as [id, label], i (id)}<th scope="col" class={{ split: i === 0 }}>{label}</th>{/each}<th scope="col">Total, TWh</th></tr>
      </thead>
      <tbody>{#each [...periods].reverse() as p (p.id)}
        <tr><th scope="row">{p.id}{partial(p) ? '*' : ''}{p.estimated ? ' e' : ''}</th>{#each groups as g (g.id)}<td>{cell(p, p.groups[g.id], g.id)}</td>{/each}{#each fuels as [id], i (id)}<td class={{ split: i === 0 }}>{cell(p, p.types[id], id)}</td>{/each}<td>{p.months ? (p.total / 1000).toFixed(by === 'year' ? 1 : 2) : '–'}</td></tr>
      {/each}</tbody>
    </table></div>
    <p class="notice">
      {#if short.length}* Not a whole year: {short.join(', ')}.{/if}
      {#if periods.some(p => p.estimated)}e: includes estimated or provisional figures.{/if}
      {#if gaps}†: the source has this figure for only some of the months.{/if}
      –: no figure from the source, or only zeros before the type's first production. The production is then in Other or missing from the total.
      {#if fuels.some(([id]) => id === 'thermal')}Not split: burned, but the source does not say which fuel.{/if}
      {#if mix.level === 'country' && zoneName !== name}The figures are for the whole country.{/if}
      Newest month: {months.at(-1)?.month}.
      {#if mix.status === 'stale'}<span class="warn">The last refresh failed; showing earlier figures.</span>{/if}
      {#if mix.source}<a href={mix.source.source} rel="noreferrer" target="_blank">{mix.source.attribution}</a> (<a href={mix.source.terms} rel="noreferrer" target="_blank">terms</a>){/if}
    </p>
  {/if}
</section>
<style>
  section { margin:14px 0; }
  .choices { display:flex; flex-wrap:wrap; gap:8px; margin:10px 0 14px; font-size:13px; }
  select { max-width:100%; }
  .group { display:flex; }
  .group button { border-radius:0; margin-left:-1px; position:relative; }
  .group button:first-child { border-radius:7px 0 0 7px; margin-left:0; }
  .group button:last-child { border-radius:0 7px 7px 0; }
  .group button[aria-pressed=true] { font-weight:650; z-index:1; }
  h3 { font-size:14px; }
  .legend { display:flex; flex-wrap:wrap; gap:4px 16px; font-size:12px; margin:8px 0; }
  .legend i { display:inline-block; width:11px; height:11px; border-radius:3px; margin-right:6px; vertical-align:-1px; }
  .table-scroll { overflow:auto; max-height:480px; margin-top:12px; }
  th, td { text-align:right; white-space:nowrap; padding:7px 10px; }
  th:first-child { text-align:left; }
  thead th { text-transform:none; letter-spacing:0; font-size:12px; }
  thead tr:first-child th.split { text-align:left; }
  .split { border-left:1px solid var(--line); }
</style>
