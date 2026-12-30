<script lang="ts">
  import { onMount } from 'svelte';
  import EnergyMap from './EnergyMap.svelte';
  import PriceChart from './PriceChart.svelte';
  import { capacityOf, priceScale, NO_PRICE } from './price-scale';
  import EuropeFlows from './EuropeFlows.svelte';
  import { capacityName, withEurope, zoneConnections } from './europe-model';
  import type { EuropeSnapshot } from './europe-model';
  import { direction, formatInstant, formatValue, getJson } from './model';
  import { at, latest, liveMap, liveZone, geometryZone, priceSource, maximumInFlowDirection, settledDays, spotValuePerHour, suspectLatest } from './live-model';
  import type { LiveSeries, LiveSnapshot, ZoneAnchor } from './live-model';
  import './dashboard.css';
  let { openDemo }: { openDemo: () => void } = $props();
  const POLL_MS = 60_000;
  let snapshot = $state<LiveSnapshot|null>(null);
  let error = $state('');
  let now = $state(Date.now());
  let zone = $state('SE3');
  let anchors = $state<ZoneAnchor[]>([]);
  let mapError = $state(false);
  const VIEWS = [['map','Map'],['area','Area'],['links','Links'],['history','History'],['sources','Sources']] as const;
  type View = typeof VIEWS[number][0];
  const viewFrom = () => { const asked = new URLSearchParams(location.search).get('view'); return VIEWS.find(([id]) => id === asked)?.[0] ?? 'map'; };
  let view = $state<View>(viewFrom());
  let chosenLink = $state<string|null>(null);
  let europe = $state<EuropeSnapshot|null>(null);
  let europeError = $state('');
  let refetchEurope = () => {};
  let mapData = $derived(withEurope(liveMap(anchors, snapshot, now), europe));
  let zoneLabel = $derived(anchors.find(a => a.id === geometryZone(zone))?.label ?? zone);
  // Zones outside Sweden are described by the Europe overview.
  let abroad = $derived(snapshot && !snapshot.zones.some(z => z.id === zone) ? europe?.zones.find(z => z.id === geometryZone(zone)) ?? null : null);
  let abroadBorders = $derived(abroad && europe ? zoneConnections(europe, mapData, abroad.id) : []);
  // Never chart the previous zone's prices while the next ones are on the way.
  let abroadSeries = $derived((europe && europe.series_zone === geometryZone(zone) ? europe.series : []).map(p => ({ ...p, unit: 'EUR/MWh', source: 'rebase-entsoe', quality: 'reported' })));
  let connections = $derived(snapshot?.borders.filter(b => !b.link && (b.a === zone || b.b === zone)) ?? []);
  let selected = $derived(snapshot?.zones.find(z => z.id === zone));
  function show(next: View) {
    const url = new URL(location.href);
    if (next === 'map') url.searchParams.delete('view'); else url.searchParams.set('view', next);
    if (next === 'area') url.searchParams.set('zone', zone); else url.searchParams.delete('zone');
    history.pushState(null, '', url); view = next; chosenLink = null; window.scrollTo(0, 0);
  }
  function selectZone(id: string) {
    zone = liveZone(id);
    refetchEurope();
    show('area');
  }
  let scale = $derived(priceScale(mapData.zones.flatMap(z => z.price?.value != null ? [z.price.value] : [])));
  let link = $derived(mapData.borders.find(b => b.id === chosenLink) ?? null);
  const shareOf = (a: string, b: string) => mapData.borders.find(m => [m.a, m.b].sort().join() === [geometryZone(a), geometryZone(b)].sort().join())?.capacity?.share;
  let price = $derived(selected && at(selected.price, now));
  const sourceNames: Record<string, string> = {
    svk: 'Svenska kraftnät', fingrid: 'Fingrid', energinet: 'Energinet',
    'rebase-entsoe': 'ENTSO-E via Rebase', elprisetjustnu: 'Elpriset just nu'
  };
  const provider = (id: string | null) => id ? sourceNames[id] ?? id : 'Unavailable';
  const readings = (series: LiveSeries, unit: string) =>
    series.points.map(p => ({ ...p, unit, source: priceSource(series, p.start) ?? '', quality: 'reported' }));
  const rounded = (value: number|null|undefined) => formatValue(value == null ? null : Math.round(value));
  const note = (status: LiveSeries['status']) => status === 'ok' ? '' : status === 'stale' ? 'Last refresh failed; showing earlier values.' : 'Source unavailable.';
  onMount(() => {
    const restore = () => {
      view = viewFrom(); chosenLink = null;
      const asked = new URLSearchParams(location.search).get('zone');
      if (asked) { zone = asked; refetchEurope(); }
    };
    const initial = new URLSearchParams(location.search).get('zone');
    if (initial) zone = initial;
    addEventListener('popstate', restore);
    let europeRequest = new AbortController();
    let europeTimer: ReturnType<typeof setTimeout>;
    async function pollEurope() {
      clearTimeout(europeTimer); europeRequest.abort(); europeRequest = new AbortController();
      const active = europeRequest;
      try {
        const result = await getJson<EuropeSnapshot>('/api/v1/live/europe', { zone: geometryZone(zone) }, active.signal);
        if (result.mode !== 'private-live-europe') throw new Error('Unexpected mode.');
        europe = result; europeError = '';
      } catch (failure) {
        if (active.signal.aborted) return;
        europeError = failure instanceof Error ? failure.message : 'Data unavailable.';
      }
      // Faster while the server is still filling its cache.
      europeTimer = setTimeout(pollEurope, europe && europe.progress.read < europe.progress.total ? 5000 : POLL_MS);
    }
    refetchEurope = pollEurope;
    pollEurope();
    const controller = new AbortController();
    getJson<ZoneAnchor[]>('/api/v1/zones', {}, controller.signal)
      .then(result => { anchors = result; })
      .catch(() => { if (!controller.signal.aborted) mapError = true; });
    let timer: ReturnType<typeof setTimeout>;
    async function poll() {
      try {
        const result = await getJson<LiveSnapshot>('/api/v1/live/se', {}, controller.signal);
        if (result.mode !== 'private-live') throw new Error('Unexpected mode.');
        snapshot = result; error = '';
      } catch (failure) {
        if (controller.signal.aborted) return;
        error = failure instanceof Error ? failure.message : 'Data unavailable.';
      }
      now = Date.now();
      timer = setTimeout(poll, snapshot?.refreshing ? 2000 : POLL_MS);
    }
    poll();
    return () => { removeEventListener('popstate', restore); controller.abort(); clearTimeout(timer); europeRequest.abort(); clearTimeout(europeTimer); };
  });
</script>

<main class={['dashboard', 'live', view === 'map' && 'map-view']}>
  <header class="topbar">
    <div class="brand"><div class="brand-mark" aria-hidden="true">∿</div><div><h1>CONTROL<span> ROOM</span></h1><p>European electricity markets</p></div></div>
    <nav aria-label="Views">{#each VIEWS as [id, name] (id)}<button type="button" aria-current={view === id ? 'page' : undefined} onclick={() => show(id)}>{name}</button>{/each}</nav>
    <div class="top-meta"><button type="button" onclick={openDemo}>Synthetic demo</button><span class="demo-chip">PRIVATE · REAL DATA</span></div>
  </header>
  {#if error}<p role="alert" class="error">{error}{snapshot ? ` Showing values fetched ${formatInstant(snapshot.generated_at)}.` : ''}</p>{/if}
  {#if view === 'map'}
    <section class="map-page" aria-label="Prices and physical flows now">
      <h2 class="sr-only">Day-ahead prices and physical flows now</h2>
      <div class="map-stage">
        <EnergyMap live snapshot={mapData} selected={geometryZone(zone)} initialRegion="europe" onSelect={selectZone}
          onSelectBorder={id => chosenLink = id} selectedSeries={chosenLink ?? undefined} colorFor={scale.color} showPrice showFlow />
        {#if link}
          <div class="link-card" role="status">
            <button type="button" class="close" aria-label="Close" onclick={() => chosenLink = null}>×</button>
            <strong>{direction(link)}</strong>
            <span class="amount">{link.flow.value === null ? 'No reading' : `${rounded(Math.abs(link.flow.value))} MW`}</span>
            {#if link.capacity}
              <span>{link.capacity.share} % of {rounded(link.capacity.mw)} MW</span>
              <small>{capacityName[link.capacity.kind]}</small>
            {:else}<small>No capacity for this time</small>{/if}
            {#if link.flow.start}<small>{formatInstant(link.flow.start)}</small>{/if}
          </div>
        {/if}
      </div>
      <div class="map-foot">
        <span>Day-ahead price, €/MWh</span>
        {#each scale.bins as bin (bin.label)}<span class="key"><i style:background={bin.color}></i>{bin.label}</span>{/each}
        <span class="key"><i style:background={NO_PRICE}></i>no price</span>
        <span>Flows in MW, % of capacity where known. Not cable routes.</span>
        {#if snapshot?.refreshing}<span role="status">Refreshing sources…</span>{/if}
        {#if europe && europe.progress.read < europe.progress.total}<span role="status">Europe: read {europe.progress.read} of {europe.progress.total} series.{europe.progress.keyed ? '' : ' Set REBASE_GRID to speed this up.'}</span>{/if}
        {#if europe?.progress.failed}<span>{europe.progress.failed} series will be retried.</span>{/if}
        {#if europeError}<span class="error">Europe data: {europeError}</span>{/if}
        {#if mapError}<span class="error">Zone markers unavailable.</span>{/if}
      </div>
    </section>
  {:else if view === 'area'}
    <aside id="zone-details" class="panel inspector" aria-label="Selected zone details">
      <div class="section-header"><h2>{zone}</h2>
        <select aria-label="Select bidding zone" value={geometryZone(zone)} onchange={e => selectZone(e.currentTarget.value)}>
          {#each anchors as anchor (anchor.id)}<option value={anchor.id}>{anchor.label}</option>{/each}
        </select>
      </div>
      {#if !snapshot}
        <p class="notice">{error || 'Loading observations…'}</p>
      {:else if abroad}
        {#if abroad.price}
          <div class="chart-head"><div><strong>{formatValue(abroad.price.value)}</strong> €/MWh</div></div>
          <p class="notice">ENTSO-E via Rebase · {formatInstant(abroad.price.start)}</p>
        {:else}
          <p class="notice">{abroad.status === 'pending' ? 'Price not read yet.' : 'No current price for this zone.'}</p>
        {/if}
        <p class="scale">€/MWh {#each scale.bins as bin (bin.label)}<span class="key"><i style:background={bin.color}></i>{bin.label}</span>{/each}</p>
        {#if abroadSeries.length}
          <PriceChart readings={abroadSeries} from={abroadSeries[0].start} to={abroadSeries.at(-1)!.end} reference={new Date(now).toISOString()} referenceLabel="Now" colorFor={scale.color}/>
        {/if}
        <h3>Physical flows · MW</h3>
        {#each abroadBorders as b (b.a + b.b)}
          <div class="connection">
            <span>{b.mw !== null && b.mw < 0 ? b.b + ' → ' + b.a : b.mw ? b.a + ' → ' + b.b : b.a + ' ↔ ' + b.b}</span>
            <strong>{b.mw !== null ? rounded(Math.abs(b.mw)) : '—'}{#if b.mw !== null && shareOf(b.a, b.b) != null}<em>{shareOf(b.a, b.b)} %</em>{/if}</strong>
            {#if b.at}<small>{provider(b.source)} · {formatInstant(b.at)}</small>{/if}
          </div>
        {:else}<p class="notice">No connections for this zone.</p>{/each}
      {:else}
        {#if selected && price}
          <div class="chart-head"><div><strong>{formatValue(price.value)}</strong> €/MWh</div></div>
          <p class="notice">{provider(priceSource(selected.price, price.start))} · {formatInstant(price.start)} {note(selected.price.status)}</p>
        {:else}
          <p class="notice">No current price for this zone.</p>
        {/if}
        <p class="scale">€/MWh {#each scale.bins as bin (bin.label)}<span class="key"><i style:background={bin.color}></i>{bin.label}</span>{/each}</p>
        {#if selected?.price.points.length}
          <PriceChart readings={readings(selected.price, 'EUR/MWh')} from={selected.price.points[0].start} to={selected.price.points.at(-1)!.end} reference={new Date(now).toISOString()} referenceLabel="Now" colorFor={scale.color}/>
        {/if}
        {#if selected && latest(selected.load)}
          <p class="notice">Consumption · {rounded(latest(selected.load)?.value)} MW · {formatInstant(latest(selected.load)!.start)} {note(selected.load.status)}</p>
        {/if}
        <h3>Physical flows · MW</h3>
        {#each connections as b (b.a + b.b)}
          <div class="connection">
            <span>{b.flow && b.flow.mw < 0 ? b.b + ' → ' + b.a : b.flow?.mw ? b.a + ' → ' + b.b : b.a + ' ↔ ' + b.b}</span>
            <strong>{b.flow ? rounded(Math.abs(b.flow.mw)) : '—'}{#if b.flow && shareOf(b.a, b.b) != null}<em>{shareOf(b.a, b.b)} %</em>{/if}</strong>
            {#if b.flow}
              <small>{provider(b.flow_source)} · {formatInstant(b.flow.at)}
                {note((b.flow_source === 'fingrid' ? snapshot.fingrid_status : b.flow_source === 'energinet' ? snapshot.energinet_status : snapshot.flow_status) ?? 'unavailable')}</small>
            {/if}
          </div>
        {:else}<p class="notice">No monitored connections for this zone.</p>{/each}
      {/if}
    </aside>
    {#if !snapshot}
      {#if !error}<p role="status">Fetching from the sources…</p>{/if}
    {:else}
      {#if selected}
      <div class="live-charts">
        <section class="panel"><h2>{zone} consumption since yesterday · MW</h2>
          {#if selected.load.points.length}<PriceChart readings={readings(selected.load, 'MW')} from={selected.load.points[0].start} to={selected.load.points.at(-1)!.end} reference={new Date(now).toISOString()} referenceLabel="Now"/>{:else}<p class="notice">No consumption values.</p>{/if}
        </section>
      </div>
    {/if}
    <section class="panel" aria-labelledby="zones-title" hidden={!!abroad}>
      <h2 id="zones-title">Zones</h2>
      <div class="table-scroll"><table class="live-table"><thead><tr><th>Zone</th><th>Price now<small>EUR/MWh</small></th><th>Consumption<small>MW</small></th><th>Spot value of that load<small>EUR per hour</small></th></tr></thead>
        <tbody>{#each snapshot.zones as z (z.id)}
          <tr><th scope="row"><button type="button" class="plain-link" aria-pressed={zone === z.id} onclick={() => selectZone(z.id)}>{z.id}</button></th>
            <td>{formatValue(at(z.price, now)?.value)}<small>{note(z.price.status) || (at(z.price, now) ? provider(priceSource(z.price, at(z.price, now)!.start)) : '')}</small></td>
            <td>{rounded(latest(z.load)?.value)}<small>{note(z.load.status)} {latest(z.load) ? `at ${formatInstant(latest(z.load)!.start)}` : ''}</small>{#if suspectLatest(z.load)}<small class="warn">Sudden change in the newest values; likely to be revised.</small>{/if}</td>
            <td>{rounded(spotValuePerHour(z.price, z.load))}</td></tr>
        {/each}</tbody></table></div>
      <p class="notice">Spot value is wholesale price times consumption in the same quarter. It is not a household cost: taxes, grid fees and supplier margins are not included. The newest consumption quarters can still be revised.</p>
    </section>
    {/if}
  {:else if view === 'links'}
    {#if !snapshot}
      {#if !error}<p role="status">Fetching from the sources…</p>{/if}
    {:else}
    <section class="panel" aria-labelledby="borders-title">
      <h2 id="borders-title">Flows and transfer capacity</h2>
      <p class="notice">{note(snapshot.flow_status) && `Flows: ${note(snapshot.flow_status)}`} {snapshot.fingrid_status && note(snapshot.fingrid_status) ? `Fingrid: ${note(snapshot.fingrid_status)}` : ''} {note(snapshot.energinet_status) && `Energinet: ${note(snapshot.energinet_status)}`} {note(snapshot.capacity_status) && `Capacity: ${note(snapshot.capacity_status)}`}</p>
      <div class="table-scroll"><table class="live-table"><thead><tr><th>Connection</th><th>Latest flow<small>MW and direction</small></th><th>Maximum then<small>MW, same direction</small></th><th>Used<small>of that maximum</small></th><th>Maximum now<small>MW → / ←</small></th></tr></thead>
        <tbody>{#each snapshot.borders as border (border.a + border.b + (border.link ?? ''))}
          <tr><th scope="row">{border.a} – {border.b}{#if border.link}<small>{border.link}</small>{/if}</th>
            <td>{#if border.flow}{rounded(Math.abs(border.flow.mw))}<small>{border.flow.mw >= 0 ? `${border.a} → ${border.b}` : `${border.b} → ${border.a}`} · {formatInstant(border.flow.at)}{border.flow_source === 'fingrid' ? ' · Fingrid' : border.flow_source === 'energinet' ? ' · Energinet' : ''}</small>{:else}—<small>{border.link ? 'Included in the pair above' : 'Not reported'}</small>{/if}</td>
            <td>{rounded(maximumInFlowDirection(border))}</td>
            <td>{capacityOf(border.flow, maximumInFlowDirection(border), 'nordic')?.share ?? '—'}{capacityOf(border.flow, maximumInFlowDirection(border), 'nordic') ? ' %' : ''}</td>
            <td>{rounded(border.capacity_now?.a_to_b)} / {rounded(border.capacity_now?.b_to_a)}</td></tr>
        {/each}</tbody></table></div>
      <p class="notice">Maximum is JAO's flow-based maximum exchange for one connection on its own. The values cannot all be reached at once and must not be added together.</p>
    </section>
    {#if europe}<EuropeFlows snapshot={europe} zone={geometryZone(zone)} label={zoneLabel}/>{/if}
    {/if}
  {:else if view === 'history'}
    {#if snapshot && !snapshot.monthly_use && !settledDays(snapshot.settlement).length}<p class="notice">No history to show yet.</p>{/if}
    {#if !snapshot}
      {#if !error}<p role="status">Fetching from the sources…</p>{/if}
    {:else}
    {#if settledDays(snapshot.settlement).length || snapshot.settlement.some(z => z.status !== 'ok')}
      <section class="panel"><h2>Settled consumption per day · GWh</h2>
        {#each snapshot.settlement.filter(z => note(z.status)) as z (z.id)}<p class="notice">{z.id}: {note(z.status)}</p>{/each}
        <div class="table-scroll"><table class="live-table"><thead><tr><th>Day</th>{#each snapshot.settlement as z (z.id)}<th>{z.id}</th>{/each}</tr></thead>
          <tbody>{#each settledDays(snapshot.settlement) as day (day.date)}<tr><th scope="row">{day.date}</th>{#each day.gwh as value, zoneIndex (zoneIndex)}<td>{formatValue(value == null ? null : Math.round(value * 10) / 10)}</td>{/each}</tr>{/each}</tbody></table></div>
        <p class="notice">eSett settlement data. It trails delivery by a few days, only complete days are shown and values can still be corrected.</p>
      </section>
    {/if}
    {#if snapshot.monthly_use}
      <section class="panel"><h2>Monthly consumption · GWh</h2>
        <div class="table-scroll"><table class="live-table"><thead><tr><th>Month</th>{#each snapshot.zones as z (z.id)}<th>{z.id}</th>{/each}</tr></thead>
          <tbody>{#each [...snapshot.monthly_use.months.entries()].reverse() as [i, month] (month)}<tr><th scope="row">{month.replace('M', '-')}</th>{#each snapshot.monthly_use.gwh as values, zoneIndex (zoneIndex)}<td>{rounded(values[i])}</td>{/each}</tr>{/each}</tbody></table></div>
        <p class="notice">{note(snapshot.monthly_status)} Official statistics, largely model-based, published with about two months' delay.</p>
      </section>
    {/if}
    {/if}
  {:else}
    {#if !snapshot}
      {#if !error}<p role="status">Fetching from the sources…</p>{/if}
    {:else}
    <section class="panel"><h2>Sources</h2><ul>{#each snapshot.sources as source (source.attribution)}<li><a href={source.source} rel="noreferrer" target="_blank">{source.attribution}</a> (<a href={source.terms} rel="noreferrer" target="_blank">terms</a>)</li>{/each}</ul></section>
    <p><button type="button" onclick={openDemo}>Open the synthetic demo</button></p>
    {#if europe}<section class="panel"><h2>Europe</h2><ul>{#each europe.sources as source (source.attribution)}<li><a href={source.source} rel="noreferrer" target="_blank">{source.attribution}</a> (<a href={source.terms} rel="noreferrer" target="_blank">terms</a>)</li>{/each}</ul></section>{/if}
    {/if}
  {/if}
</main>

<style>
  .inspector { margin: 14px 0; }
  .inspector select { min-width: 0; max-width: 75%; }
  nav { display: flex; flex-wrap: wrap; gap: 4px; }
  nav button { background: transparent; border-color: transparent; min-height: 36px; }
  nav button[aria-current=page] { background: #d8e8f5; color: #0b1521; }
  .live.map-view { max-width: none; padding: 0 12px; height: 100vh; height: 100svh; min-height: 520px; display: flex; flex-direction: column; }
  .live .topbar { min-height: 60px; }
  @media (max-width: 680px) {
    .live { padding-bottom: 68px; }
    .live.map-view { padding-bottom: 56px; }
    .live .topbar { flex-direction: row; align-items: center; min-height: 52px; padding: 6px 0; }
    .live .brand p, .live .brand-mark, .live .top-meta button { display: none; }
    nav { position: fixed; z-index: 10; left: 0; right: 0; bottom: 0; flex-wrap: nowrap; justify-content: space-around; padding: 6px; background: #101e2c; border-top: 1px solid var(--line); }
    nav button { flex: 1; min-height: 44px; padding: 4px; font-size: 13px; }
  }
  .map-page { flex: 1; min-height: 0; margin: 8px 0 0; display: flex; flex-direction: column; }
  .map-stage { flex: 1; min-height: 0; position: relative; display: flex; flex-direction: column; }
  /* The map takes what the context notes below it leave. */
  .map-stage :global(.map-wrap) { flex: 1; min-height: 0; height: auto; }
  .map-foot { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 12px; padding: 8px 0; font-size: 11px; color: var(--muted); }
  .scale { display: flex; flex-wrap: wrap; gap: 10px; font-size: 11px; color: var(--muted); margin: 8px 0 0; }
  .key { display: inline-flex; align-items: center; gap: 5px; color: #d5e3ec; }
  .key i { width: 18px; height: 10px; border-radius: 2px; }
  .link-card { position: absolute; right: 10px; bottom: 34px; z-index: 5; display: grid; gap: 2px; min-width: 200px; max-width: calc(100% - 20px); padding: 12px 40px 12px 14px; background: #101e2cf5; border: 1px solid var(--line); border-radius: 10px; font-size: 12px; }
  .link-card .amount { font-size: 22px; font-weight: 700; }
  .link-card small { color: var(--muted); }
  .link-card .close { position: absolute; top: 6px; right: 6px; padding: 2px 9px; }
  .connection { display: grid; grid-template-columns: 1fr auto; padding: 10px 0; border-top: 1px solid var(--line); font-variant-numeric: tabular-nums; }
  .connection em { font-style: normal; font-weight: 500; color: var(--muted); margin-left: 8px; }
  .connection small { grid-column: 1 / -1; color: var(--muted); margin-top: 4px; }
  section { margin-bottom: 14px; }
  .live-charts { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(420px, 100%), 1fr)); gap: 14px; }
  .table-scroll { overflow-x: auto; }
  .live-table { width: 100%; border-collapse: collapse; font-variant-numeric: tabular-nums; }
  .live-table th, .live-table td { text-align: left; padding: 8px 12px 8px 0; border-bottom: 1px solid var(--line); vertical-align: top; }
  .live-table small { display: block; color: var(--muted); font-size: 11px; font-weight: 400; }
  .live-table small.warn { color: #f4d28e; }
  li { margin: 4px 0; font-size: 12px; }
</style>
