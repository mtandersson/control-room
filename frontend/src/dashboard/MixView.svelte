<script lang="ts">
  import { dashboardData, reasonOf } from '../api/client';
  import { getMix } from '../api/generated/sdk.gen';
  import type { Mix, ZoneAnchor } from '../api/generated/types.gen';
  import { flag, oneOf, recall, remember } from './remember';
  import MixChart from './MixChart.svelte';
  import { FUELS, GROUPS, combine, countriesOf, countryName, countryOf, hasZoneFigures, limits, overlap, partial, perMonth, perYear, present, share, withoutLeadingZeros, yearsOf } from './mix-model';
  import type { Period } from './mix-model';
  import { zoneDisplayName } from './zone-display';
  import type { Theme } from './theme';
  let { zone, anchors, theme, onSelect }: { zone: string; anchors: ZoneAnchor[]; theme: Theme; onSelect: (id: string) => void } = $props();
  // A whole country is chosen here only. It gives way when the page's zone changes.
  let whole = $state<{ code: string; beside: string }|null>(recall('mix.country', null, value => typeof (value as { code?: unknown }|null)?.code === 'string'));
  $effect(() => { if (whole && whole.beside !== zone) whole = null; });
  let country = $derived(whole?.beside === zone ? whole.code : hasZoneFigures(zone) ? null : countryOf(zone));
  let countries = $derived(countriesOf(anchors.map(a => a.id)));
  let zones = $derived(anchors.filter(a => hasZoneFigures(a.id)).sort((a, b) => a.id.replace('_', '').localeCompare(b.id.replace('_', ''))));
  let base = $derived(country === null ? `zone:${zone}` : `country:${country}`);
  // Further areas, summed with the first.
  let extras = $state<string[]>(recall('mix.extras', [], value => Array.isArray(value) && value.every(v => typeof v === 'string' && /^(zone|country):\w+$/.test(v))));
  let adder = $state<HTMLSelectElement>();
  $effect(() => { if (extras.some(e => overlap(e, base))) extras = extras.filter(e => !overlap(e, base)); });
  let areas = $derived([base, ...extras]);
  const nameOf = (area: string) => {
    const [kind, id] = area.split(':');
    return kind === 'country' ? countryName(id) : zoneDisplayName(id);
  };
  const list = (names: string[]) => new Intl.ListFormat('en-GB').format(names);
  function choose(value: string) {
    const [kind, id] = value.split(':');
    if (kind === 'country') whole = { code: id, beside: zone };
    else { whole = null; if (id !== zone) onSelect(id); }
  }
  /** A country replaces its own zones, and a zone its country. */
  function add(area: string) {
    if (overlap(area, base)) choose(area);
    else extras = [...extras.filter(e => !overlap(e, area)), area];
  }
  // Any zone of a country stands for it in the request.
  let asked = $derived(areas.map(area => {
    const [kind, id] = area.split(':');
    if (kind === 'zone') return `${id} zone`;
    return `${id === countryOf(zone) ? zone : countries.find(c => c.code === id)?.zone ?? id} country`;
  }).join());
  let by = $state<'year'|'month'>(recall('mix.by', 'year', oneOf('year', 'month')));
  let asShare = $state(recall('mix.share', true, flag));
  $effect(() => {
    remember('mix.country', whole); remember('mix.extras', extras);
    remember('mix.by', by); remember('mix.share', asShare);
  });
  let year = $state<string|null>(null);
  let mixes = $state.raw<Mix[]|null>(null);
  let error = $state('');
  let attempt = $state(0);
  // A remembered country is asked for through one of its zones, known with the
  // anchors. Derived, so that their arrival does not restart other requests.
  let waiting = $derived(!anchors.length && areas.some(a => a.startsWith('country:') && a.slice(8) !== countryOf(zone)));
  $effect(() => {
    const request = new AbortController();
    void attempt;
    mixes = null; error = ''; year = null;
    if (waiting) return;
    // One at a time, as the server reads them, so that none waits out its time in a queue.
    const read = async (areas: string[]) => {
      const results: Mix[] = [];
      for (const area of areas) {
        const [zone, level] = area.split(' ');
        if (level !== 'zone' && level !== 'country') throw new Error('Unknown area level.');
        results.push(await dashboardData(request.signal, signal => getMix({ query: { zone, level }, signal })));
      }
      return results;
    };
    read(asked.split(','))
      .then(results => { if (results.some(r => r.mode !== 'private-live-mix')) throw new Error('Unexpected mode.'); mixes = results; })
      .catch(failure => { if (!request.signal.aborted) error = `The production mix is unavailable. ${reasonOf(failure)}`; });
    return () => request.abort();
  });
  let zoneName = $derived(zoneDisplayName(zone));
  let name = $derived(list(areas.map(nameOf)));
  let parts = $derived((mixes ?? []).map((mix, i) => ({ name: nameOf(areas[i] ?? base), status: mix.status, months: withoutLeadingZeros(mix.months) })));
  let silent = $derived(parts.filter(p => p.status === 'unavailable').map(p => p.name));
  let empty = $derived(parts.filter(p => !p.months.length).map(p => p.name));
  let months = $derived(combine(parts.map(p => p.months)));
  let span = $derived(parts.length > 1 && months.length ? limits(parts, months) : null);
  let sources = $derived((mixes ?? []).flatMap(m => m.source ?? []).filter((s, i, all) => all.findIndex(o => o.provider === s.provider) === i));
  let periods = $derived(by === 'year' ? perYear(months) : perMonth(months, year));
  let groups = $derived(GROUPS.filter(g => periods.some(p => present(p.groups[g.id]))));
  // Fuels get columns of their own only where the source splits them.
  let fuels = $derived(periods.some(p => FUELS.some(([id]) => id !== 'thermal' && p.types[id])) ? FUELS.filter(([id]) => periods.some(p => p.types[id])) : []);
  const twh = (gwh: number) => gwh > 0 && gwh < 5 ? '<0.01' : (gwh / 1000).toFixed(2);
  const cell = (p: Period, gwh: number|undefined, key: string) => gwh === undefined ? '–' :
    (asShare ? `${share(gwh, p.total)?.toFixed(1) ?? '–'} %` : twh(gwh)) + (p.short.has(key) ? '†' : '');
  let gaps = $derived(periods.some(p => [...groups.map(g => g.id), ...fuels.map(([id]) => id)].some(key => p.short.has(key))));
  let short = $derived(periods.filter(partial).map(p => `${p.id} has ${p.months} ${p.months === 1 ? 'month' : 'months'}`));
</script>
{#snippet options(without: string[])}
  <optgroup label="Whole countries">{#each countries.filter(c => !without.includes(`country:${c.code}`)) as c (c.code)}<option value={`country:${c.code}`}>{c.name}</option>{/each}</optgroup>
  <optgroup label="Bidding zones">{#each zones.filter(z => !without.includes(`zone:${z.id}`)) as z (z.id)}<option value={`zone:${z.id}`}>{z.label}</option>{/each}</optgroup>
{/snippet}
<section class="panel" aria-labelledby="mix-title">
  <h2 id="mix-title">Production mix{months.length ? ` · ${name}` : ''}</h2>
  <div class="choices">
    <select aria-label="Select country or bidding zone" value={base} onchange={e => choose(e.currentTarget.value)}>{@render options([])}</select>
    {#each extras as extra (extra)}
      <button type="button" aria-label={`Remove ${nameOf(extra)}`} onclick={() => { extras = extras.filter(e => e !== extra); adder?.focus(); }}>{nameOf(extra)} ×</button>
    {/each}
    <select bind:this={adder} aria-label="Add country or bidding zone" value="" onchange={e => { const area = e.currentTarget.value; e.currentTarget.value = ''; if (area) add(area); }}>
      <option value="">+ Add area</option>{@render options(areas)}
    </select>
    <div class="group" role="group" aria-label="Years or months">
      <button type="button" aria-pressed={by === 'year'} onclick={() => by = 'year'}>Years</button>
      <button type="button" aria-pressed={by === 'month'} onclick={() => by = 'month'}>Months</button>
    </div>
    <div class="group" role="group" aria-label="Share or energy">
      <button type="button" aria-pressed={asShare} onclick={() => asShare = true}>Share</button>
      <button type="button" aria-pressed={!asShare} onclick={() => asShare = false}>Energy</button>
    </div>
    {#if by === 'month' && mixes}
      <select aria-label="Select months" value={year ?? ''} onchange={e => year = e.currentTarget.value || null}>
        <option value="">Latest 24 months</option>
        {#each yearsOf(months).filter(y => months.some(m => m.month.startsWith(y))).reverse() as y (y)}<option value={y}>{y}</option>{/each}
      </select>
    {/if}
  </div>
  {#if error || silent.length}
    <p class="error" role="alert">{error || `The source did not answer for ${list(silent)}. It is asked again after five minutes at the earliest.`} <button type="button" onclick={() => attempt++}>Try again</button></p>
  {:else if !mixes}
    <p role="status">Reading production… The first time can take half a minute.</p>
  {:else if !months.length}
    <p class="notice">{empty.length ? `There are no monthly figures for ${list(empty)}.` : `No month has figures for all of ${name}.`}</p>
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
    {#if span}<p class="span">Only months that every chosen area has figures for: {span.first} to {span.last}.{span.starts.length ? ` Latest to start: ${list(span.starts)}.` : ''}{span.ends.length ? ` First to end: ${list(span.ends)}.` : ''}</p>{/if}
    <p class="notice">
      {#if short.length}* Not a whole year: {short.join(', ')}.{/if}
      {#if periods.some(p => p.estimated)}e: includes estimated or provisional figures.{/if}
      {#if gaps}†: the source has this figure for only some of the {parts.length > 1 ? 'months or areas' : 'months'}.{/if}
      –: no figure from the source, or only zeros before the type's first production. The production is then in Other or missing from the total.
      {#if fuels.some(([id]) => id === 'thermal')}Not split: burned, but the source does not say which fuel.{/if}
      {#if parts.length === 1 && country !== null && zoneName !== name}The figures are for the whole country.{/if}
      Newest month: {months.at(-1)?.month}.
      {#if parts.some(p => p.status === 'stale')}<span class="warn">The last refresh failed; showing earlier figures.</span>{/if}
      {#each sources as s (s.provider)}<a href={s.source} rel="noreferrer" target="_blank">{s.attribution}</a> (<a href={s.terms} rel="noreferrer" target="_blank">terms</a>){' '}{/each}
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
  .span { font-size:13px; }
  .legend { display:flex; flex-wrap:wrap; gap:4px 16px; font-size:12px; margin:8px 0; }
  .legend i { display:inline-block; width:11px; height:11px; border-radius:3px; margin-right:6px; vertical-align:-1px; }
  .table-scroll { overflow:auto; max-height:480px; margin-top:12px; }
  th, td { text-align:right; white-space:nowrap; padding:7px 10px; }
  th:first-child { text-align:left; }
  thead th { text-transform:none; letter-spacing:0; font-size:12px; }
  thead tr:first-child th.split { text-align:left; }
  .split { border-left:1px solid var(--line); }
</style>
