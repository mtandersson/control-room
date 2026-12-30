<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import EnergyMap from './EnergyMap.svelte';
  import PriceChart from './PriceChart.svelte';
  import PriceTable from './PriceTable.svelte';
  import DayPrices from './DayPrices.svelte';
  import TrendView from './TrendView.svelte';
  import { capacityOf, gridArea, loadLevel, priceScale, shortZone } from './price-scale';
  import { pastFrames } from './past-frames';
  import { DARK, nextMode, themeFor, watchTheme } from './theme';
  import type { ThemeMode } from './theme';
  import ProductionBars from './ProductionBars.svelte';
  import ZoneBalance from './ZoneBalance.svelte';
  import { netImport } from './balance';
  import MixView from './MixView.svelte';
  import FrequencyChip from './FrequencyChip.svelte';
  import type { Frequency, Production } from './live-power';
  import WallPanel from './WallPanel.svelte';
  import { displayScale } from './wall-model';
  import EuropeFlows from './EuropeFlows.svelte';
  import { capacityName, expired, withEurope, zoneConnections } from './europe-model';
  import type { EuropeSnapshot } from './europe-model';
  import { QUARTER, direction, formatInstant, formatValue, getJson } from './model';
  import { at, latest, liveMap, liveZone, geometryZone, priceSource, maximumInFlowDirection, settledDays, spotValuePerHour, suspectLatest } from './live-model';
  import type { LiveSeries, LiveSnapshot, ZoneAnchor } from './live-model';
  import './dashboard.css';
  import './live.css';
  let { openDemo }: { openDemo: () => void } = $props();
  const POLL_MS = 60_000;
  let snapshot = $state<LiveSnapshot|null>(null);
  let error = $state('');
  let now = $state(Date.now());
  let zone = $state('SE3');
  let anchors = $state<ZoneAnchor[]>([]);
  let mapError = $state(false);
  const VIEWS = [['map','Map'],['area','Areas'],['links','Links'],['history','History']] as const;
  type View = typeof VIEWS[number][0]|'sources'|'wall';
  const viewFrom = () => { const asked = new URLSearchParams(location.search).get('view'); return asked === 'sources' || asked === 'wall' ? asked : VIEWS.find(([id]) => id === asked)?.[0] ?? 'map'; };
  let view = $state<View>(viewFrom());
  let chosenLink = $state<string|null>(null);
  let europe = $state<EuropeSnapshot|null>(null);
  let europeError = $state('');
  let refetchEurope = () => {};
  let mapData = $derived(withEurope(liveMap(anchors, snapshot, now), europe, now));
  let zoneLabel = $derived(anchors.find(a => a.id === geometryZone(zone))?.label ?? zone);
  // Zones outside Sweden are described by the Europe overview.
  let abroadZone = $derived(snapshot && !snapshot.zones.some(z => z.id === zone) ? europe?.zones.find(z => z.id === geometryZone(zone)) ?? null : null);
  let abroad = $derived(abroadZone && expired(abroadZone, now) ? { ...abroadZone, price: null } : abroadZone);
  let abroadBorders = $derived(abroad && europe ? zoneConnections(europe, mapData, abroad.id) : []);
  // Never chart the previous zone's prices while the next ones are on the way.
  let abroadSeries = $derived((europe && europe.series_zone === geometryZone(zone) ? europe.series : []).map(p => ({ ...p, unit: 'EUR/MWh', source: europe?.series_source ?? 'entsoe', quality: 'reported' })));
  let connections = $derived(snapshot?.borders.filter(b => !b.link && (b.a === zone || b.b === zone)) ?? []);
  let selected = $derived(snapshot?.zones.find(z => z.id === zone));
  let panel = $state(false);
  let panelTitle = $state<HTMLElement>();
  let allFlows = $state(false);
  // On a phone the legend shows only the price scale until it is opened.
  let legendOpen = $state(false);
  let system = $state.raw(DARK), mode = $state<ThemeMode>('auto');
  let theme = $derived(themeFor(mode, system));
  const HOUR = 3_600_000;
  const KEPT_HOURS = 7 * 24;
  // The earlier hour shown on the map; null follows the present.
  let chosen = $state<number|null>(null);
  let past = $state<EuropeSnapshot|null>(null);
  let pastError = $state('');
  let hourNow = $derived(Math.floor(now / HOUR) * HOUR);
  let when = $derived(view === 'map' ? chosen : null);
  let hoursBack = $derived(chosen === null ? 0 : Math.min(KEPT_HOURS, Math.round((hourNow - chosen) / HOUR)));
  function goBack(hours: number) { chosen = hours > 0 ? hourNow - Math.min(KEPT_HOURS, hours) * HOUR : null; }
  let loading = $derived(when !== null && !pastError && (!past?.at || Date.parse(past.at) !== when || past.series_zone !== geometryZone(zone)));
  // While the next hour is on its way the last loaded one stays on the map, so
  // that dragging the slider does not blank it. `drawnAt` labels what is drawn.
  let drawnAt = $derived(when === null ? now : past?.at ? Date.parse(past.at) : pastError ? when : now);
  let shown = $derived(when === null || !past && !pastError ? mapData : withEurope(liveMap(anchors, null, drawnAt), past));
  // The panel and link card say "then", so they show nothing until an earlier
  // hour is in, even while the map still draws the present.
  let read = $derived(when !== null && !past ? withEurope(liveMap(anchors, null, when), null) : shown);
  // The oldest hour moves with the clock.
  $effect(() => { if (chosen !== null && chosen < hourNow - KEPT_HOURS * HOUR) chosen = hourNow - KEPT_HOURS * HOUR; });
  const frames = pastFrames<EuropeSnapshot>(
    ({ at, zone }, signal) => getJson<EuropeSnapshot>('/api/v1/live/europe', { zone, at: new Date(at).toISOString() }, signal),
    (frame, failed) => { past = frame; pastError = failed ? 'No data for this time.' : ''; },
    () => hourNow, { filling: 5000, settled: POLL_MS });
  $effect(() => {
    const at = when, id = geometryZone(zone);
    pastError = '';
    if (at === null) { frames.stop(); past = null; return; }
    untrack(() => frames.want({ at, zone: id }));
  });
  $effect(() => () => frames.stop());
  let frequency = $state<Frequency|null>(null);
  let production = $state<Production|null>(null);
  let productionError = $state('');
  let width = $state(1440);
  let height = $state(900);
  let display = $derived(displayScale(width, height, view === 'wall'));
  function address(next: View, open: boolean) {
    const url = new URL(location.href);
    if (next === 'map') url.searchParams.delete('view'); else url.searchParams.set('view', next);
    if (next === 'area' || next === 'history' || open) url.searchParams.set('zone', zone); else url.searchParams.delete('zone');
    history.pushState(null, '', url);
  }
  function show(next: View) {
    address(next, false); view = next; panel = false; chosenLink = null; window.scrollTo(0, 0);
  }
  function selectZone(id: string) {
    zone = liveZone(id);
    refetchEurope();
    if (view === 'map') { chosenLink = null; panel = true; address('map', true); void tick().then(() => panelTitle?.focus()); } else address(view, false);
  }
  // The wall view fills the screen when the browser allows it. Opened by its
  // address it stays in the window, as a kiosk browser is full screen already.
  function openWall() {
    show('wall'); void tick().then(() => document.querySelector<HTMLElement>('.wall-panel .exit')?.focus());
    document.documentElement.requestFullscreen?.().then(() => { if (view !== 'wall') void document.exitFullscreen(); }).catch(() => {});
  }
  function closeWall() { show('map'); void tick().then(() => document.querySelector<HTMLElement>('.open-wall')?.focus()); }
  $effect(() => {
    if (view !== 'wall') return;
    let lock: WakeLockSentinel|undefined, over = false;
    // The browser drops the lock whenever the page is hidden.
    const keepAwake = async () => {
      if (document.visibilityState !== 'visible') return;
      try { const next = await navigator.wakeLock?.request('screen'); if (over) void next?.release(); else lock = next; } catch { /* the screen may sleep */ }
    };
    const left = () => { if (!document.fullscreenElement) closeWall(); };
    void keepAwake();
    document.addEventListener('visibilitychange', keepAwake); document.addEventListener('fullscreenchange', left);
    return () => { over = true; void lock?.release(); document.removeEventListener('visibilitychange', keepAwake); document.removeEventListener('fullscreenchange', left);
      if (document.fullscreenElement) void document.exitFullscreen(); };
  });
  function closePanel() { if (panel) { panel = false; address('map', false); } }
  // Closing hands the keyboard back to the zone the panel was opened from.
  async function dismissPanel() {
    if (!panel) return;
    const id = geometryZone(zone);
    closePanel(); await tick();
    (document.querySelector<HTMLElement>(`[data-zone="${id}"]`) ?? document.querySelector<HTMLElement>('.map canvas'))?.focus({ preventScroll: true });
  }
  const sendsFrom = (b: { a: string; b: string; flow: { value: number|null } }) => (b.flow.value ?? 0) >= 0 ? b.a : b.b;
  function selectLink(id: string) { closePanel(); chosenLink = id; }
  // Read production only for a zone someone is looking at.
  let watched = $derived(panel || view === 'area' ? geometryZone(zone) : null);
  $effect(() => {
    const id = watched;
    production = null; productionError = '';
    if (!id) return;
    const request = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    async function read() {
      try {
        production = await getJson<Production>('/api/v1/live/production', { zone: id! }, request.signal);
        productionError = '';
      } catch {
        if (request.signal.aborted) return;
        productionError = 'Production is unavailable for this zone.';
        const earlier = untrack(() => production);
        if (earlier) production = { ...earlier, generation_status: 'stale' };
      }
      timer = setTimeout(read, 5 * POLL_MS);
    }
    read();
    return () => { request.abort(); clearTimeout(timer); };
  });
  let scale = $derived(priceScale(shown.zones.flatMap(z => z.price?.value != null ? [z.price.value] : []), theme));
  let zonePrice = $derived(read.zones.find(z => z.id === geometryZone(zone))?.price?.value ?? null);
  let zoneFlows = $derived(read.borders.filter(b => b.flow.value !== null && (b.a === geometryZone(zone) || b.b === geometryZone(zone)))
    .sort((x, y) => Math.abs(y.flow.value!) - Math.abs(x.flow.value!)));
  let link = $derived(read.borders.find(b => b.id === chosenLink) ?? null);
  // The overview that the shown flows come from. Without it only the Swedish
  // zones have all of their connections, and other zones get no sum.
  let overview = $derived(when === null ? europe : past);
  let net = $derived(overview || when === null && selected ? netImport(geometryZone(zone), zoneFlows) : null);
  // Connections that the sum leaves out, since nothing recent is known.
  let unread = $derived(overview ? overview.borders.filter(b => b.a === geometryZone(zone) || b.b === geometryZone(zone)).map(b => b.a === geometryZone(zone) ? b.b : b.a)
    .filter(other => !zoneFlows.some(b => b.a === other || b.b === other)).map(shortZone) : []);
  // Never the previous zone's flows, and not before all of its borders are read:
  // a half-read zone would show a false difference.
  let flowSeries = $derived(europe && europe.series_zone === geometryZone(zone)
    && !europe.borders.some(b => b.flow_status === 'pending' && (b.a === geometryZone(zone) || b.b === geometryZone(zone))) ? europe.flow_series : null);
  const shareOf = (a: string, b: string) => mapData.borders.find(m => [m.a, m.b].sort().join() === [geometryZone(a), geometryZone(b)].sort().join())?.capacity?.share;
  let price = $derived(selected && at(selected.price, now));
  const sourceNames: Record<string, string> = {
    svk: 'Svenska kraftnät', fingrid: 'Fingrid', energinet: 'Energinet',
    entsoe: 'ENTSO-E', 'rebase-entsoe': 'ENTSO-E via Rebase', elprisetjustnu: 'Elpriset just nu',
    neso: 'Nord Pool via NESO', elexon: 'Elexon', opem: 'OPEM', epias: 'EPİAŞ'
  };
  const provider = (id: string | null) => id ? sourceNames[id] ?? id : 'Unavailable';
  const readings = (series: LiveSeries, unit: string) =>
    series.points.map(p => ({ ...p, unit, source: priceSource(series, p.start) ?? '', quality: 'reported' }));
  let allReadings = $derived(abroad ? abroadSeries : selected ? readings(selected.price, 'EUR/MWh') : []);
  let dayReadings = $derived(when === null ? allReadings
    : (past?.series_zone === geometryZone(zone) ? past.series : []).map(p => ({ ...p, unit: 'EUR/MWh', source: past?.series_source ?? 'entsoe', quality: 'reported' })));
  const rounded = (value: number|null|undefined) => formatValue(value == null ? null : Math.round(value));
  const note = (status: LiveSeries['status']) => status === 'ok' ? '' : status === 'stale' ? 'Last refresh failed; showing earlier values.' : status === 'pending' ? 'Not read yet.' : 'Source unavailable.';
  onMount(() => {
    const restore = () => {
      view = viewFrom(); chosenLink = null;
      const asked = new URLSearchParams(location.search).get('zone');
      if (asked) { zone = asked; refetchEurope(); }
      panel = view === 'map' && !!asked;
    };
    const initial = new URLSearchParams(location.search).get('zone');
    if (initial) { zone = initial; panel = view === 'map'; }
    const escape = (event: KeyboardEvent) => { if (event.key === 'Escape') { if (view === 'wall') { closeWall(); return; } chosenLink = null; void dismissPanel(); } };
    addEventListener('popstate', restore); addEventListener('keydown', escape);
    const stopTheme = watchTheme(next => system = next);
    const power = new AbortController();
    let powerTimer: ReturnType<typeof setTimeout>;
    async function pollFrequency() {
      try { frequency = await getJson<Frequency>('/api/v1/live/frequency', {}, power.signal); }
      catch {
        if (power.signal.aborted) return;
        if (frequency) frequency = { areas: frequency.areas.map(a => ({ ...a, status: 'stale' })) };
      }
      powerTimer = setTimeout(pollFrequency, POLL_MS);
    }
    pollFrequency();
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
    let zonesTimer: ReturnType<typeof setTimeout>;
    const readZones = () => getJson<ZoneAnchor[]>('/api/v1/zones', {}, controller.signal)
      .then(result => { anchors = result; mapError = false; })
      .catch(() => { if (!controller.signal.aborted) { mapError = true; zonesTimer = setTimeout(readZones, POLL_MS); } });
    void readZones();
    // A new delivery interval must show even when no poll has finished.
    const quarter = setInterval(() => { if (Math.floor(Date.now() / QUARTER) !== Math.floor(now / QUARTER)) { now = Date.now(); refetchEurope(); } }, 5000);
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
    return () => { removeEventListener('popstate', restore); removeEventListener('keydown', escape); stopTheme(); power.abort(); clearTimeout(powerTimer); controller.abort(); clearInterval(quarter); clearTimeout(zonesTimer); clearTimeout(timer); europeRequest.abort(); clearTimeout(europeTimer); };
  });
</script>

{#snippet netLine()}
  {#if net}<p class="net"><span>Net {net.mw < 0 ? 'export' : 'import'}<small>{net.from === net.to ? formatInstant(net.to) : `readings from ${formatInstant(net.from)} to ${formatInstant(net.to)}`}</small>{#if unread.length}<small>No reading from {unread.join(', ')}; not included.</small>{/if}</span><strong>{rounded(Math.abs(net.mw))} MW</strong></p>{/if}
{/snippet}
<svelte:window bind:innerWidth={width} bind:innerHeight={height}/>
<main class={['dashboard', 'live', view === 'map' && 'map-view', view === 'wall' && 'wall-view']} style:--s={display} data-theme={theme.dark ? 'dark' : 'light'}>
  {#if view === 'wall'}
    <h1 class="sr-only">Prices and physical flows</h1>
    <div class="wall-map">
      <EnergyMap live bare {theme} {display} snapshot={shown} selected="" initialRegion="nordic" onSelect={() => {}} colorFor={scale.color} showPrice showFlow/>
    </div>
    <div class="wall-side"><WallPanel {snapshot} map={shown} {scale} {theme} {frequency} {error} {europeError} {mapError} europeAt={europe?.generated_at ?? null} onExit={closeWall}/></div>
  {:else}
  <header class="topbar">
    <div class="brand"><div class="brand-mark" aria-hidden="true">∿</div><div><h1>CONTROL<span> ROOM</span></h1><p>Private · real data</p></div></div>
    <nav aria-label="Views">{#each VIEWS as [id, name] (id)}<button type="button" aria-current={view === id ? 'page' : undefined} onclick={() => show(id)}>{name}</button>{/each}</nav>
    <div class="top-meta"><button type="button" class="theme-choice" title="Colour theme. Auto follows your device." onclick={() => mode = nextMode(mode, system)}>Theme: {mode[0].toUpperCase() + mode.slice(1)}</button>{#if view === 'map'}<button type="button" class="open-wall" onclick={openWall}>Wall screen</button>{/if}{#if when === null}<FrequencyChip {frequency} area="NSA"/>{/if}</div>
  </header>
  {#if error}<p role="alert" class="error">{error}{snapshot ? ` Showing values fetched ${formatInstant(snapshot.generated_at)}.` : ''}</p>{/if}
  {#if view === 'map'}
    <section class="map-page" aria-label="Prices and physical flows">
      <h2 class="sr-only">Day-ahead prices and physical flows</h2>
      <div class={['map-stage', panel && 'with-panel', when !== null && 'with-past']}>
        <EnergyMap live {theme} {display} {allFlows} snapshot={shown} selected={geometryZone(zone)} initialRegion="nordic" onSelect={selectZone}
          onSelectBorder={selectLink} selectedSeries={chosenLink ?? undefined} colorFor={scale.color} showPrice showFlow panelOpen={panel}
          covered={width > 680 ? { right: 420 * display, bottom: 0 } : { right: 0, bottom: Math.round(height * .55) }} >
          {#snippet overlay()}
        {#if when !== null}
          <div class="past-note" role="status">
            <span>Not now: <strong>{formatInstant(new Date(when).toISOString())}</strong></span>
            <button type="button" onclick={() => chosen = null}>Back to now</button>
          </div>
        {/if}
        <div class="flow-choice" role="group" aria-label="Which flows to draw">
          <button type="button" aria-pressed={!allFlows} onclick={() => allFlows = false}>Largest flows</button>
          <button type="button" aria-pressed={allFlows} onclick={() => allFlows = true}>All flows</button>
        </div>
        <div class={['legend', legendOpen && 'open']}>
          <strong>{when === null || drawnAt === now ? 'Price now' : `Price ${formatInstant(new Date(drawnAt).toISOString())}`}, €/MWh</strong>
          <button type="button" class="plain-link more" aria-expanded={legendOpen} onclick={() => legendOpen = !legendOpen}>{legendOpen ? 'Less' : 'More'}</button>
          <div class="scale">{#each scale.bins as bin (bin.label)}<span><i style:background={bin.color}></i>{bin.label}</span>{/each}<span><i style:background={theme.noPrice}></i>no price</span></div>
          <div class="keys"><span><b style:background={theme.arrow}></b>Flow, MW</span><span><b style:background={theme.warn}></b>70–90 % full</span><span><b style:background={theme.full}></b>over 90 %</span>
            <button type="button" class="plain-link" onclick={() => show('sources')}>Sources</button></div>
          {#if snapshot?.refreshing}<p class="progress" role="status">Refreshing sources…</p>{/if}
          {#if europe && europe.progress.read < europe.progress.total}<p class="progress" role="status">Europe: read {europe.progress.read} of {europe.progress.total} series.{europe.progress.keyed ? '' : ' Set REBASE_GRID to speed this up.'}</p>{/if}
          {#if europe?.progress.failed}<p>{europe.progress.failed} series will be retried.</p>{/if}
          {#if europeError}<p class="error">Europe data: {europeError}</p>{/if}
          {#if mapError}<p class="error">Zone markers unavailable.</p>{/if}
        </div>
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
        {#if panel}
          <aside class="zone-panel" aria-label={`${zoneLabel} details`}>
            <div class="panel-head"><h2 tabindex="-1" bind:this={panelTitle}>{zoneLabel}</h2><button type="button" aria-label="Close panel" onclick={dismissPanel}>×</button></div>
            <p class="now">{zonePrice === null ? '—' : formatValue(Math.round(zonePrice))} <span>€/MWh {when === null ? 'now' : 'then'}</span></p>
            <DayPrices readings={dayReadings} at={drawnAt} past={when !== null} {loading} colorFor={scale.color} ink={theme} {provider}/>
            <h3>{when === null ? 'Connections now' : 'Connections then'} <span>MW · share of capacity</span></h3>
            <ul class="connections">{#each zoneFlows as b (b.id)}
              <li><span>{b.flow.value === 0 ? 'with' : sendsFrom(b) === geometryZone(zone) ? 'to' : 'from'} <strong>{shortZone(b.a === geometryZone(zone) ? b.b : b.a)}</strong></span><strong class="mw">{rounded(Math.abs(b.flow.value!))}</strong>
                <span class="track">{#if b.capacity}<i class={loadLevel(b.capacity.share)} style:width={`${Math.min(100, b.capacity.share)}%`}></i>{/if}</span>
                <span class={['share', loadLevel(b.capacity?.share)]}>{b.capacity ? `${b.capacity.share} %` : '–'}</span></li>
            {:else}<li>No measured connections.</li>{/each}</ul>
            {@render netLine()}
            {#if when === null}
              <ZoneBalance zone={geometryZone(zone)} {production} flows={flowSeries} error={productionError || europeError}/>
              <ProductionBars {production} error={productionError}/>
            {:else}<p class="notice">Energy balance, production and grid frequency are shown for the present only.</p>{/if}
            <div class="panel-foot">{#if when === null}<FrequencyChip {frequency} area={gridArea(geometryZone(zone))}/>{/if}<button type="button" class="plain-link" onclick={() => show('area')}>All about {shortZone(geometryZone(zone))} →</button></div>
          </aside>
        {/if}
          {/snippet}
        </EnergyMap>
      </div>
      <div class="time-bar" role="group" aria-label="Time shown on the map">
        <button type="button" aria-label="One hour earlier" disabled={hoursBack >= KEPT_HOURS} onclick={() => goBack(hoursBack + 1)}>‹</button>
        <input type="range" min={-KEPT_HOURS} max="0" step="1" value={-hoursBack} aria-label="Hours back in time"
          aria-valuetext={chosen === null ? 'Now' : formatInstant(new Date(chosen).toISOString())}
          oninput={e => goBack(-Number(e.currentTarget.value))}/>
        <button type="button" aria-label="One hour later" disabled={chosen === null} onclick={() => goBack(hoursBack - 1)}>›</button>
        <output aria-live="polite">{chosen === null ? 'Now' : formatInstant(new Date(chosen).toISOString())}{#if loading}<small> · loading…</small>{:else if pastError}<small class="error"> · {pastError}</small>{/if}</output>
        <button type="button" disabled={chosen === null} onclick={() => chosen = null}>Now</button>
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
          <p class="notice">{abroad.note ?? 'ENTSO-E'} · {formatInstant(abroad.price.start)}</p>
        {:else}
          <p class="notice">{abroad.status === 'pending' ? 'Price not read yet.' : 'No current price for this zone.'}</p>
        {/if}
        <p class="chart-scale">€/MWh {#each scale.bins as bin (bin.label)}<span class="key"><i style:background={bin.color}></i>{bin.label}</span>{/each}</p>
        {#if abroadSeries.length}
          <PriceChart readings={abroadSeries} from={abroadSeries[0].start} to={abroadSeries.at(-1)!.end} reference={new Date(now).toISOString()} referenceLabel="Now" colorFor={scale.color} ink={theme}/>
          <PriceTable readings={abroadSeries} from={abroadSeries[0].start} to={abroadSeries.at(-1)!.end} {provider}/>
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
        <p class="chart-scale">€/MWh {#each scale.bins as bin (bin.label)}<span class="key"><i style:background={bin.color}></i>{bin.label}</span>{/each}</p>
        {#if selected?.price.points.length}
          <PriceChart readings={readings(selected.price, 'EUR/MWh')} from={selected.price.points[0].start} to={selected.price.points.at(-1)!.end} reference={new Date(now).toISOString()} referenceLabel="Now" colorFor={scale.color} ink={theme}/>
          <PriceTable readings={readings(selected.price, 'EUR/MWh')} from={selected.price.points[0].start} to={selected.price.points.at(-1)!.end} {provider}/>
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
                {b.flow_source?.endsWith('entsoe') ? '' : note((b.flow_source === 'fingrid' ? snapshot.fingrid_status : b.flow_source === 'energinet' ? snapshot.energinet_status : snapshot.flow_status) ?? 'unavailable')}</small>
            {/if}
          </div>
        {:else}<p class="notice">No monitored connections for this zone.</p>{/each}
      {/if}
      {#if snapshot}{@render netLine()}{/if}
    </aside>
    <section class="panel"><ZoneBalance zone={geometryZone(zone)} {production} flows={flowSeries} error={productionError || europeError}/></section>
    <section class="panel"><ProductionBars {production} error={productionError}/></section>
    {#if !snapshot}
      {#if !error}<p role="status">Fetching from the sources…</p>{/if}
    {:else}
      {#if selected}
      <div class="live-charts">
        <section class="panel"><h2>{zone} consumption since yesterday · MW</h2>
          {#if selected.load.points.length}<PriceChart readings={readings(selected.load, 'MW')} from={selected.load.points[0].start} to={selected.load.points.at(-1)!.end} reference={new Date(now).toISOString()} referenceLabel="Now" ink={theme}/>
            <PriceTable name="Consumption" unit="MW" readings={readings(selected.load, 'MW')} from={selected.load.points[0].start} to={selected.load.points.at(-1)!.end} {provider}/>{:else}<p class="notice">No consumption values.</p>{/if}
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
            <td>{#if border.flow}{rounded(Math.abs(border.flow.mw))}<small>{border.flow.mw >= 0 ? `${border.a} → ${border.b}` : `${border.b} → ${border.a}`} · {formatInstant(border.flow.at)} · {provider(border.flow_source)}</small>{:else}—<small>{border.link ? 'Included in the pair above' : snapshot.flow_status === 'pending' ? 'Not read yet' : 'Not reported'}</small>{/if}</td>
            <td>{rounded(maximumInFlowDirection(border))}</td>
            <td>{capacityOf(border.flow, maximumInFlowDirection(border), 'nordic')?.share ?? '—'}{capacityOf(border.flow, maximumInFlowDirection(border), 'nordic') ? ' %' : ''}</td>
            <td>{rounded(border.capacity_now?.a_to_b)} / {rounded(border.capacity_now?.b_to_a)}</td></tr>
        {/each}</tbody></table></div>
      <p class="notice">Maximum is JAO's flow-based maximum exchange for one connection on its own. The values cannot all be reached at once and must not be added together.</p>
    </section>
    {#if europe}<EuropeFlows snapshot={europe} zone={geometryZone(zone)} label={zoneLabel}/>{/if}
    {/if}
  {:else if view === 'history'}
    <TrendView zone={geometryZone(zone)} {anchors} {theme} onSelect={selectZone}/>
    <MixView zone={geometryZone(zone)} {anchors} {theme} onSelect={selectZone}/>
    {#if snapshot?.monthly_status === 'pending'}<p class="notice">Monthly consumption: {note('pending')}</p>{/if}
    {#if !snapshot}
      {#if !error}<p role="status">Fetching from the sources…</p>{/if}
    {:else}
    {#if settledDays(snapshot.settlement).length || snapshot.settlement.some(z => z.status !== 'ok')}
      <section class="panel"><h2>Settled consumption per day · GWh</h2>
        {#each snapshot.settlement.filter(z => note(z.status)) as z (z.id)}<p class="notice">{z.id}: {note(z.status)}</p>{/each}
        {#if settledDays(snapshot.settlement).length}<details><summary>Values as a table ({settledDays(snapshot.settlement).length} days)</summary><div class="table-scroll"><table class="live-table"><thead><tr><th>Day</th>{#each snapshot.settlement as z (z.id)}<th>{z.id}</th>{/each}</tr></thead>
          <tbody>{#each settledDays(snapshot.settlement) as day (day.date)}<tr><th scope="row">{day.date}</th>{#each day.gwh as value, zoneIndex (zoneIndex)}<td>{formatValue(value == null ? null : Math.round(value * 10) / 10)}</td>{/each}</tr>{/each}</tbody></table></div></details>{/if}
        <p class="notice">eSett settlement data. It trails delivery by a few days, only complete days are shown and values can still be corrected.</p>
      </section>
    {/if}
    {#if snapshot.monthly_use}
      <section class="panel"><h2>Monthly consumption · GWh</h2>
        <details><summary>Values as a table ({snapshot.monthly_use.months.length} months)</summary><div class="table-scroll"><table class="live-table"><thead><tr><th>Month</th>{#each snapshot.zones as z (z.id)}<th>{z.id}</th>{/each}</tr></thead>
          <tbody>{#each [...snapshot.monthly_use.months.entries()].reverse() as [i, month] (month)}<tr><th scope="row">{month.replace('M', '-')}</th>{#each snapshot.monthly_use.gwh as values, zoneIndex (zoneIndex)}<td>{rounded(values[i])}</td>{/each}</tr>{/each}</tbody></table></div></details>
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
    <section class="panel"><h2>Production and grid frequency</h2><p class="notice">Production per type and consumption: ENTSO-E via Rebase. Frequency: Svenska kraftnät (Nordic), MAVIR (continental), Elexon BMRS (Great Britain) and EirGrid (Ireland).</p></section>
    {#if europe}<section class="panel"><h2>Europe</h2><ul>{#each europe.sources as source (source.attribution)}<li><a href={source.source} rel="noreferrer" target="_blank">{source.attribution}</a> (<a href={source.terms} rel="noreferrer" target="_blank">terms</a>)</li>{/each}</ul></section>{/if}
    {/if}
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
    .live .brand p, .live .brand-mark { display: none; }
    .live .brand h1 { font-size: 16px; letter-spacing: .08em; }
    .live .topbar, .live .top-meta { flex-wrap: nowrap; gap: 8px; }
    .live .top-meta :global(svg) { display: none; }
    .theme-choice { font-size: 13px; padding: 4px 8px; white-space: nowrap; }
    nav { position: fixed; z-index: 10; left: 0; right: 0; bottom: 0; flex-wrap: nowrap; justify-content: space-around; padding: 6px; background: var(--card); border-top: 1px solid var(--line); }
    nav button { flex: 1; min-height: 44px; padding: 4px; font-size: 13px; }
  }
  /* Beside the map the panel would leave a corner of the zoom buttons. */
  @media (min-width: 681px) { .with-panel :global(.maplibregl-ctrl-top-right) { display: none; } }
  /* On a very large window the bars and panels grow with the map's text. */
  .map-view .topbar, .time-bar, .flow-choice, .past-note, .legend, .link-card, .zone-panel, .wall-side { zoom: var(--s, 1); }
  .live.wall-view { max-width: none; height: 100vh; height: 100svh; padding: 0; display: grid; grid-template-columns: minmax(0, 1fr) auto; }
  .wall-map { min-width: 0; display: flex; flex-direction: column; }
  .wall-map :global(.map-wrap) { flex: 1; min-height: 0; height: auto; border-radius: 0; }
  .wall-side { width: 340px; min-height: 0; }
  @media (max-width: 680px), (max-aspect-ratio: 1/1) {
    .live.wall-view { height: auto; min-height: 100svh; padding: 0; grid-template-columns: 1fr; grid-template-rows: 55svh auto; }
    .wall-side { width: auto; }
    .open-wall { display: none; }
  }
  .map-page { flex: 1; min-height: 0; margin: 8px 0 0; display: flex; flex-direction: column; }
  .map-stage { flex: 1; min-height: 0; position: relative; display: flex; flex-direction: column; }
  /* The map takes what the context notes below it leave. */
  .map-stage :global(.map-wrap) { flex: 1; min-height: 0; height: auto; }
  .past-note { position: absolute; z-index: 5; top: 56px; left: 10px; display: flex; align-items: center; gap: 10px; padding: 5px 6px 5px 14px; white-space: nowrap; font-size: 14px; background: var(--card); border: 2px solid var(--map-warn); border-radius: 999px; box-shadow: 0 6px 24px #0004; }
  .past-note strong { color: var(--map-warn); }
  .past-note button { border-radius: 999px; min-height: 34px; }
  .with-past .link-card { top: 108px; }
  .time-bar { display: flex; align-items: center; gap: 8px; padding: 8px 2px; }
  .time-bar input { flex: 1; min-width: 80px; min-height: 36px; }
  .time-bar button { min-width: 40px; min-height: 36px; }
  .time-bar output { min-width: 19em; font-size: 13px; font-variant-numeric: tabular-nums; }
  @media (max-width: 680px) {
    .past-note { top: 108px; left: 8px; right: 8px; justify-content: space-between; font-size: 12px; }
    .with-past .link-card { top: 158px; }
    .time-bar { flex-wrap: wrap; gap: 6px; padding: 6px 0; }
    .time-bar output { order: -1; width: 100%; text-align: center; }
  }
  .flow-choice, .legend, .link-card, .zone-panel { position: absolute; z-index: 5; background: var(--card); border: 1px solid var(--line); box-shadow: 0 6px 24px #0003; }
  .flow-choice { left: 210px; top: 8px; display: flex; gap: 3px; padding: 3px; border-radius: 10px; }
  .flow-choice button { border: 0; background: transparent; font-size: 13px; }
  .flow-choice button[aria-pressed=true] { background: #d8e8f5; color: #0b1521; }
  .legend { left: 10px; bottom: 10px; width: min(440px, calc(100% - 20px)); padding: 10px 12px; border-radius: 12px; font-size: 11px; }
  .legend .more { display: none; position: absolute; top: 2px; right: 6px; min-height: 28px; padding: 4px 8px; font-size: 11px; }
  .legend .scale { display: flex; flex-wrap: wrap; margin-top: 5px; }
  .legend .scale span { flex: 1; min-width: 52px; text-align: center; }
  .legend .scale i { display: block; height: 10px; margin-bottom: 3px; }
  .legend .keys { display: flex; flex-wrap: wrap; gap: 4px 12px; align-items: center; margin-top: 8px; }
  .legend .keys b { display: inline-block; width: 18px; height: 3px; vertical-align: middle; margin-right: 5px; }
  .legend .keys button { margin-left: auto; font-size: 11px; }
  .legend p { margin: 4px 0 0; color: var(--muted); }
  .legend p.error { color: var(--map-full); }
  .link-card { left: 10px; top: 60px; display: grid; gap: 2px; min-width: 200px; max-width: calc(100% - 20px); padding: 12px 40px 12px 14px; border-radius: 10px; font-size: 12px; }
  .link-card .amount { font-size: 22px; font-weight: 700; }
  .link-card small { color: var(--muted); }
  .link-card .close { position: absolute; top: 6px; right: 6px; padding: 2px 9px; }
  .zone-panel { z-index: 6; right: 10px; top: 10px; bottom: 10px; width: 400px; max-width: calc(100% - 20px); overflow: auto; padding: 14px 18px; border-radius: 12px; }
  .panel-head { display: flex; justify-content: space-between; align-items: center; gap: 8px; }
  .panel-head h2 { font-size: 22px; margin: 0; outline: 0; }
  .panel-head button { font-size: 20px; min-width: 40px; min-height: 40px; }
  .now { font-size: 34px; font-weight: 800; margin: 2px 0; }
  .now span { font-size: 14px; font-weight: 500; color: var(--muted); }
  .zone-panel h3 { display: flex; justify-content: space-between; align-items: baseline; font-size: 13px; margin: 12px 0 4px; }
  .zone-panel h3 span { font-size: 11px; font-weight: 400; color: var(--muted); }
  .connection { display: grid; grid-template-columns: 1fr auto; padding: 10px 0; border-top: 1px solid var(--line); font-variant-numeric: tabular-nums; }
  .connection em { font-style: normal; font-weight: 500; color: var(--muted); margin-left: 8px; }
  .connection small { grid-column: 1 / -1; color: var(--muted); margin-top: 4px; }
  section { margin-bottom: 14px; }
  .live-charts { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(420px, 100%), 1fr)); gap: 14px; }
  .table-scroll { overflow-x: auto; }
  .live-table { width: 100%; border-collapse: collapse; font-variant-numeric: tabular-nums; }
  .live-table th, .live-table td { text-align: left; padding: 8px 12px 8px 0; border-bottom: 1px solid var(--line); vertical-align: top; }
  .live-table small { display: block; color: var(--muted); font-size: 11px; font-weight: 400; }
  .live-table small.warn { color: var(--map-warn); }
  li { margin: 4px 0; font-size: 12px; }
  .net { display: flex; justify-content: space-between; gap: 8px; margin: 0; padding: 6px 0; border-top: 1px solid var(--line); font-size: 13px; font-weight: 600; }
  .net strong { white-space: nowrap; }
  .net small { display: block; font-weight: 400; font-size: 11px; color: var(--muted); }
  .connections { list-style: none; margin: 0; padding: 0; }
  .connections li { margin: 0; display: grid; grid-template-columns: 84px 52px minmax(0,1fr) 48px; gap: 8px; align-items: center; padding: 4px 0; border-top: 1px solid var(--line); font-size: 12px; font-variant-numeric: tabular-nums; }
  .mw, .share { text-align: right; }
  .track { height: 7px; border-radius: 4px; background: var(--track); overflow: hidden; }
  .track i { display: block; height: 7px; background: var(--accent); }
  .track i.warn { background: var(--map-warn); }
  .track i.full { background: var(--map-full); }
  .share.warn { color: var(--map-warn); font-weight: 700; }
  .share.full { color: var(--map-full); font-weight: 700; }
  .panel-foot { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: 8px; margin-top: 10px; padding-top: 8px; border-top: 1px solid var(--line); }
  .chart-scale { display: flex; flex-wrap: wrap; gap: 10px; font-size: 11px; color: var(--muted); margin: 8px 0 0; }
  .key { display: inline-flex; align-items: center; gap: 5px; }
  .key i { width: 18px; height: 10px; border-radius: 2px; }
  @media (max-width: 680px) {
    .flow-choice { left: 8px; top: 56px; }
    .link-card { top: 108px; }
    .legend { padding: 8px 10px; bottom: 44px; }
    .legend .more { display: block; }
    .legend .scale { flex-wrap: nowrap; }
    .legend .scale span { min-width: 0; font-size: 10px; }
    .legend:not(.open) .keys, .legend:not(.open) .progress { display: none; }
    .map-stage :global(.map-reference) { display: none; }
    .with-panel .legend, .with-panel .flow-choice { display: none; }
    .zone-panel { left: 0; right: 0; bottom: 0; top: 40%; width: auto; max-width: none; border-radius: 18px 18px 0 0; }
  }
  @media (max-width: 340px) { .live .brand h1 { font-size: 13px; letter-spacing: 0; } .live .topbar, .live .top-meta { gap: 5px; } .theme-choice { font-size: 12px; padding: 4px 6px; } }
</style>
