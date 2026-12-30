<script lang="ts">
  import { onMount } from 'svelte';
  import EnergyMap from './EnergyMap.svelte';
  import PriceChart from './PriceChart.svelte';
  import EuropeFlows from './EuropeFlows.svelte';
  import { withEurope, zoneConnections } from './europe-model';
  import type { EuropeSnapshot } from './europe-model';
  import { formatInstant, formatValue, getJson } from './model';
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
  let showPrice = $state(true);
  let showFlow = $state(true);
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
  function selectZone(id: string) {
    zone = liveZone(id);
    refetchEurope();
    if (window.matchMedia('(max-width: 980px)').matches) {
      document.getElementById('zone-details')?.scrollIntoView({block: 'nearest'});
    }
  }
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
    return () => { controller.abort(); clearTimeout(timer); europeRequest.abort(); clearTimeout(europeTimer); };
  });
</script>

<main class="dashboard">
  <header class="topbar">
    <div class="brand"><div class="brand-mark" aria-hidden="true">∿</div><div><h1>CONTROL<span> ROOM</span></h1><p>European electricity markets</p></div></div>
    <div class="top-meta"><button type="button" onclick={openDemo}>Synthetic demo</button><span class="demo-chip">PRIVATE · REAL DATA</span></div>
  </header>
  {#if snapshot?.refreshing}<p role="status">Showing cached values while sources refresh…</p>{/if}
  <div class="panels overview">
    <section class="panel main-panel" aria-labelledby="map-title">
      <div class="section-header">
        <h2 id="map-title">European bidding zones</h2>
        <div class="toggle-list">
          <label><input type="checkbox" bind:checked={showPrice}> Prices</label>
          <label><input type="checkbox" bind:checked={showFlow}> Physical flows</label>
        </div>
      </div>
      <EnergyMap live snapshot={mapData} selected={geometryZone(zone)} initialRegion="europe"
        onSelect={selectZone} {showPrice} {showFlow} />
      {#if mapError}<p class="error">Zone markers unavailable. See the tables below.</p>{/if}
      <p class="notice">Day-ahead prices in €/MWh · Arrows show measured flows in MW, not cable routes. Grey zones have no current price. Zoom in for more labels.</p>
      {#if europe && europe.progress.read < europe.progress.total}<p role="status" class="notice">Europe: read {europe.progress.read} of {europe.progress.total} series.{europe.progress.keyed ? '' : ' Without a Rebase Grid key this takes about half an hour; set REBASE_GRID to make it a couple of minutes.'}</p>{/if}
      {#if europe?.progress.failed}<p class="notice">Europe: {europe.progress.failed} series could not be read and will be retried.</p>{/if}
      {#if europeError}<p class="error">Europe data: {europeError}</p>{/if}
    </section>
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
        {#if abroadSeries.length}
          <PriceChart readings={abroadSeries} from={abroadSeries[0].start} to={abroadSeries.at(-1)!.end} reference={new Date(now).toISOString()} referenceLabel="Now"/>
        {/if}
        <h3>Physical flows · MW</h3>
        {#each abroadBorders as b (b.a + b.b)}
          <div class="connection">
            <span>{b.mw !== null && b.mw < 0 ? b.b + ' → ' + b.a : b.mw ? b.a + ' → ' + b.b : b.a + ' ↔ ' + b.b}</span>
            <strong>{b.mw !== null ? rounded(Math.abs(b.mw)) : '—'}</strong>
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
        {#if selected?.price.points.length}
          <PriceChart readings={readings(selected.price, 'EUR/MWh')} from={selected.price.points[0].start} to={selected.price.points.at(-1)!.end} reference={new Date(now).toISOString()} referenceLabel="Now"/>
        {/if}
        {#if selected && latest(selected.load)}
          <p class="notice">Consumption · {rounded(latest(selected.load)?.value)} MW · {formatInstant(latest(selected.load)!.start)} {note(selected.load.status)}</p>
        {/if}
        <h3>Physical flows · MW</h3>
        {#each connections as b (b.a + b.b)}
          <div class="connection">
            <span>{b.flow && b.flow.mw < 0 ? b.b + ' → ' + b.a : b.flow?.mw ? b.a + ' → ' + b.b : b.a + ' ↔ ' + b.b}</span>
            <strong>{b.flow ? rounded(Math.abs(b.flow.mw)) : '—'}</strong>
            {#if b.flow}
              <small>{provider(b.flow_source)} · {formatInstant(b.flow.at)}
                {note((b.flow_source === 'fingrid' ? snapshot.fingrid_status : b.flow_source === 'energinet' ? snapshot.energinet_status : snapshot.flow_status) ?? 'unavailable')}</small>
            {/if}
          </div>
        {:else}<p class="notice">No monitored connections for this zone.</p>{/each}
      {/if}
    </aside>
  </div>
  {#if error}<p role="alert" class="error">{error}{snapshot ? ` Showing values fetched ${formatInstant(snapshot.generated_at)}.` : ''}</p>{/if}
  {#if !snapshot}
    {#if !error}<p role="status">Fetching from the sources…</p>{/if}
  {:else}
    <section class="panel" aria-labelledby="zones-title">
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
    {#if selected}
      <div class="live-charts">
        <section class="panel"><h2>{zone} consumption since yesterday · MW</h2>
          {#if selected.load.points.length}<PriceChart readings={readings(selected.load, 'MW')} from={selected.load.points[0].start} to={selected.load.points.at(-1)!.end} reference={new Date(now).toISOString()} referenceLabel="Now"/>{:else}<p class="notice">No consumption values.</p>{/if}
        </section>
      </div>
    {/if}
    <section class="panel" aria-labelledby="borders-title">
      <h2 id="borders-title">Flows and transfer capacity</h2>
      <p class="notice">{note(snapshot.flow_status) && `Flows: ${note(snapshot.flow_status)}`} {snapshot.fingrid_status && note(snapshot.fingrid_status) ? `Fingrid: ${note(snapshot.fingrid_status)}` : ''} {note(snapshot.energinet_status) && `Energinet: ${note(snapshot.energinet_status)}`} {note(snapshot.capacity_status) && `Capacity: ${note(snapshot.capacity_status)}`}</p>
      <div class="table-scroll"><table class="live-table"><thead><tr><th>Connection</th><th>Latest flow<small>MW and direction</small></th><th>Maximum then<small>MW, same direction</small></th><th>Maximum now<small>MW → / ←</small></th></tr></thead>
        <tbody>{#each snapshot.borders as border (border.a + border.b + (border.link ?? ''))}
          <tr><th scope="row">{border.a} – {border.b}{#if border.link}<small>{border.link}</small>{/if}</th>
            <td>{#if border.flow}{rounded(Math.abs(border.flow.mw))}<small>{border.flow.mw >= 0 ? `${border.a} → ${border.b}` : `${border.b} → ${border.a}`} · {formatInstant(border.flow.at)}{border.flow_source === 'fingrid' ? ' · Fingrid' : border.flow_source === 'energinet' ? ' · Energinet' : ''}</small>{:else}—<small>{border.link ? 'Included in the pair above' : 'Not reported'}</small>{/if}</td>
            <td>{rounded(maximumInFlowDirection(border))}</td>
            <td>{rounded(border.capacity_now?.a_to_b)} / {rounded(border.capacity_now?.b_to_a)}</td></tr>
        {/each}</tbody></table></div>
      <p class="notice">Maximum is JAO's flow-based maximum exchange for one connection on its own. The values cannot all be reached at once and must not be added together.</p>
    </section>
    {#if europe}<EuropeFlows snapshot={europe} zone={geometryZone(zone)} label={zoneLabel}/>{/if}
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
    <section class="panel"><h2>Sources</h2><ul>{#each snapshot.sources as source (source.attribution)}<li><a href={source.source} rel="noreferrer" target="_blank">{source.attribution}</a> (<a href={source.terms} rel="noreferrer" target="_blank">terms</a>)</li>{/each}</ul></section>
  {/if}
</main>

<style>
  .inspector select { min-width: 0; max-width: 75%; }
  .connection { display: grid; grid-template-columns: 1fr auto; padding: 10px 0; border-top: 1px solid var(--line); font-variant-numeric: tabular-nums; }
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
