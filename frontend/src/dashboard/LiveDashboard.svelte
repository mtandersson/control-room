<script lang="ts">
  import { onMount, setContext, tick, untrack } from 'svelte';
  // Before the views, so that their own rules win a tie.
  import './dashboard.css';
  import './live.css';
  import AreaView from './AreaView.svelte';
  import EnergyMap from './EnergyMap.svelte';
  import FrequencyChip from './FrequencyChip.svelte';
  import { gridArea, type GridArea } from './frequency-model';
  import HistoricalFrequencyChip from './HistoricalFrequencyChip.svelte';
  import ThemeButton from './ThemeButton.svelte';
  import HistoryView from './HistoryView.svelte';
  import DataView from './DataView.svelte';
  import { defaultExplorerFilters, type ExplorerFilters } from './explorer-filters';
  import {
    readExplorerRoute,
    writeExplorerRoute,
    readExplorerSearch,
    rememberExplorerSearch,
  } from './explorer-route';
  import CoverageView from './CoverageView.svelte';
  import LinksView from './LinksView.svelte';
  import type { ConnectionScale } from './connection-capacity';
  import MapView from './MapView.svelte';
  import SourcesView from './SourcesView.svelte';
  import { sourcesNavigation } from './source-display';
  import WallPanel from './WallPanel.svelte';
  import { LiveData } from './live-data.svelte';
  import { findLink, seriesZoneForLink } from './link-model';
  import { liveZone } from './live-model';
  import { dayStart, formatInstant } from './model';
  import { calendarWindow } from './area-chart';
  import { defaultChart, writeTimeRoute, timeView, type AreaChartState } from './time-route';
  import { priceScale } from './price-scale';
  import type { ScaleMode } from './price-scale';
  import { flag, oneOf, recall, remember } from './remember';
  import { initialThemeMode, systemTheme, themeFor, watchTheme } from './theme';
  import type { ThemeMode } from './theme';
  import { displayScale } from './wall-model';
  import { VIEWS, canRefreshEurope, readDashboardRoute, usesLiveReaders, type View } from './dashboard-route';

  let view = $state<View>('map');
  // Phones in landscape can be wider than the portrait breakpoint. Do not
  // replace desktop tabs just because a desktop window happens to be short.
  const mobileQuery = window.matchMedia(
    '(max-width: 680px), (max-width: 980px) and (max-height: 430px) and (orientation: landscape) and (pointer: coarse)',
  );
  let mobileNav = $state(mobileQuery.matches);
  let menuOpen = $state(false);
  let navElement = $state<HTMLElement>();
  let menuToggle = $state<HTMLButtonElement>();
  let activeViewName = $derived(VIEWS.find(([id]) => id === view)?.[1] ?? 'Map');
  // View navigation remounts DataView. Keep query controls and encode shareable Data filters in its URL.
  let explorerFilters = $state<ExplorerFilters>(defaultExplorerFilters());
  let chosenLink = $state<string | null>(null);
  let panel = $state(false);
  let pickerFocusZone: string | null = null;
  $effect(() => {
    if (!panel) pickerFocusZone = null;
  });
  let overviewArea = $state<GridArea>('NSA');
  let allFlows = $state(recall('flows.all', false, flag));
  let connectionScale = $state<ConnectionScale>(
    recall('flows.scale', 'mw', oneOf('mw', 'capacity', 'observed')),
  );
  let scaleMode = $state<ScaleMode>(recall('price.scale', 'relative', oneOf('relative', 'fixed')));
  let legendOpen = $state(recall('legend.open', false, flag));
  let system = $state.raw(systemTheme()),
    mode = $state<ThemeMode>(initialThemeMode());
  let theme = $derived(themeFor(mode, system));
  let width = $state(1440);
  let height = $state(900);
  let display = $derived(displayScale(width, height, view === 'wall'));
  const data = new LiveData(
    () => timeView(view),
    () => panel || view === 'area',
    () => view === 'area',
  );
  let zoneFrequency = $derived(view === 'area' || view === 'history' || (view === 'map' && panel));
  let headerArea = $derived(zoneFrequency ? gridArea(data.zoneId) : overviewArea);
  let chooseOverviewArea = $derived(zoneFrequency ? undefined : (area: GridArea) => (overviewArea = area));
  const liveReads = $derived(usesLiveReaders(view));
  const refreshEurope = $derived(canRefreshEurope(view, data.when ?? data.future));
  $effect(() => {
    if (liveReads) return untrack(() => data.start());
  });
  let scale = $derived(
    priceScale(
      data.shown.zones.flatMap((z) => (z.price?.value != null ? [z.price.value] : [])),
      theme,
      scaleMode,
    ),
  );
  let chartState = $state<AreaChartState>(defaultChart());
  let routeError = $state('');
  let invalidTime = $state(false);

  function restoreRoute(fallbackZone: string) {
    const route = readDashboardRoute(new URL(location.href), data.now, fallbackZone);
    view = route.view;
    if (view === 'data') {
      const url = new URL(location.href);
      explorerFilters = readExplorerRoute(url);
      if (explorerFilters.day) explorerFilters.search = readExplorerSearch(url);
    }
    panel = route.panel;
    data.zone = route.zone;
    // Keep the map instant when visiting a view without time controls.
    // Future deliveries and chart zoom belong to Areas alone.
    if (timeView(view)) data.restoreTime(route.at, route.mapDays);
    else data.areaFuture = null;
    if (view === 'area') chartState = route.chart;
    routeError = route.error;
    invalidTime = route.invalidTime;
    return route;
  }

  // Only a new document needs the saved preference. Back/Forward without
  // a zone preserves the current selection and closes the map drawer.
  restoreRoute(
    recall('zone', data.zone, (value) => typeof value === 'string' && /^[A-Za-z0-9_]{2,12}$/.test(value)),
  );
  // Filters edit the current Data history entry, rather than producing a new
  // Back entry for every checkbox/keystroke. View navigation still pushes.
  $effect(() => {
    if (view !== 'data') return;
    const url = new URL(location.href);
    writeExplorerRoute(url, explorerFilters);
    if (url.href !== location.href) history.replaceState(null, '', url);
    rememberExplorerSearch(url, explorerFilters.day ? explorerFilters.search : '');
  });
  function pinChartDay(state: AreaChartState) {
    return state.anchor === null ? { ...state, anchor: dayStart(data.now) } : state;
  }

  function alignChart(at: number | null) {
    if (at === null) return;
    const window = chartState.zoomed ?? calendarWindow(chartState.anchor ?? data.now, chartState.days);
    if (at < window.from || at >= window.to)
      chartState = { ...chartState, anchor: dayStart(at), zoomed: null };
    else chartState = pinChartDay(chartState);
  }
  // One each, so that an old tab does not put back its other choices.
  $effect(() => remember('zone', data.zone));
  // A reload never renews the one-hour lifetime. Only the explicit button
  // writes a timestamp; the chosen palette stays stable in this document.
  function chooseTheme(chosen: ThemeMode) {
    mode = chosen;
    if (chosen !== null) remember('theme', { version: 1, mode: chosen, changedAt: Date.now() });
  }
  $effect(() => {
    document
      .querySelector<HTMLMetaElement>('meta[name="theme-color"]')
      ?.setAttribute('content', theme.dark ? '#0e1624' : '#f4f7fa');
  });
  $effect(() => remember('price.scale', scaleMode));
  $effect(() => remember('flows.scale', connectionScale));
  $effect(() => remember('flows.all', allFlows));
  $effect(() => remember('legend.open', legendOpen));
  function address(next: View, open: boolean) {
    routeError = '';
    invalidTime = false;
    const url = new URL(location.href);
    if (next === 'map') url.searchParams.delete('view');
    else url.searchParams.set('view', next);
    if (next === 'area' || next === 'history' || open) url.searchParams.set('zone', data.zone);
    else url.searchParams.delete('zone');
    const at = next === 'area' ? (data.areaFuture ?? data.chosen) : next === 'map' ? data.chosen : null;
    writeTimeRoute(url, next, at, data.historyDays, chartState, data.now);
    writeExplorerRoute(url, next === 'data' ? explorerFilters : null);
    if (url.href !== location.href) history.pushState(null, '', url);
  }
  function commitMapTime() {
    address('map', panel);
  }
  function mapStep(hours: number) {
    data.goBack(hours);
    commitMapTime();
  }
  function mapRange(days: number) {
    data.historyRange(days);
    commitMapTime();
  }
  function followNow() {
    data.followNow();
    chartState = defaultChart();
    address(view, panel);
  }
  function selectTime(at: number) {
    data.selectInstant(at);
    chartState = pinChartDay(chartState);
    address('area', false);
  }
  function selectChart(state: AreaChartState) {
    const instantSelected = data.chosen !== null || data.areaFuture !== null;
    chartState = instantSelected ? pinChartDay(state) : state;
    address('area', false);
  }
  async function focusMenuToggle() {
    await tick();
    if (mobileNav) menuToggle?.focus({ preventScroll: true });
  }
  function closeMenu(restoreFocus = false) {
    if (!menuOpen) return;
    menuOpen = false;
    if (restoreFocus) void focusMenuToggle();
  }
  function chooseMobileView(next: View) {
    show(next);
    void focusMenuToggle();
  }
  function show(next: View) {
    closeMenu();
    if (next !== 'area') data.areaFuture = null;
    if (next === 'area' && view !== 'area') alignChart(data.chosen);
    address(next, false);
    view = next;
    panel = false;
    clearLink(refreshEurope);
    window.scrollTo(0, 0);
  }
  setContext(sourcesNavigation, () => {
    show('sources');
    void tick().then(() => document.getElementById('sources-heading')?.focus());
  });
  function selectZone(id: string, fromPicker = false) {
    pickerFocusZone = view === 'map' && fromPicker ? id : null;
    chosenLink = null;
    data.linkZone = null;
    data.zone = liveZone(id);
    if (refreshEurope) data.readEurope();
    if (view === 'map') {
      panel = true;
      address('map', true);
      void tick().then(() => document.querySelector<HTMLElement>('.zone-panel h2')?.focus());
    } else address(view, false);
  }
  // The wall view fills the screen when the browser allows it. Opened by its
  // address it stays in the window, as a kiosk browser is full screen already.
  function openWall() {
    show('wall');
    void tick().then(() => document.querySelector<HTMLElement>('.wall-panel .exit')?.focus());
    document.documentElement
      .requestFullscreen?.()
      .then(() => {
        if (view !== 'wall') void document.exitFullscreen();
      })
      .catch(() => {});
  }
  function closeWall() {
    show('map');
    if (mobileNav) void focusMenuToggle();
    else void tick().then(() => document.querySelector<HTMLElement>('.open-wall')?.focus());
  }
  $effect(() => {
    if (view !== 'wall') return;
    let lock: WakeLockSentinel | undefined,
      over = false;
    // The browser drops the lock whenever the page is hidden.
    const keepAwake = async () => {
      if (document.visibilityState !== 'visible') return;
      try {
        const next = await navigator.wakeLock?.request('screen');
        if (over) void next?.release();
        else lock = next;
      } catch {
        /* the screen may sleep */
      }
    };
    const left = () => {
      if (!document.fullscreenElement) closeWall();
    };
    void keepAwake();
    document.addEventListener('visibilitychange', keepAwake);
    document.addEventListener('fullscreenchange', left);
    return () => {
      over = true;
      void lock?.release();
      document.removeEventListener('visibilitychange', keepAwake);
      document.removeEventListener('fullscreenchange', left);
      if (document.fullscreenElement) void document.exitFullscreen();
    };
  });
  function closePanel() {
    if (panel) {
      panel = false;
      address('map', false);
    }
  }
  // Closing hands the keyboard back to the zone the panel was opened from.
  async function dismissPanel() {
    if (!panel) return;
    const id = data.zoneId;
    const returnToPicker = pickerFocusZone === id;
    closePanel();
    await tick();
    (returnToPicker
      ? document.querySelector<HTMLElement>('.zone-picker-trigger')
      : (document.querySelector<HTMLElement>(`[data-zone="${id}"]`) ??
        document.querySelector<HTMLElement>('.map canvas'))
    )?.focus({ preventScroll: true });
  }
  function clearLink(refresh = true) {
    const before = data.seriesZone;
    chosenLink = null;
    data.linkZone = null;
    if (refresh && data.seriesZone !== before) data.readEurope();
  }
  async function dismissLink() {
    const id = chosenLink;
    if (id === null) return;
    clearLink();
    await tick();
    (
      document.querySelector<HTMLElement>(`[data-border="${CSS.escape(id)}"]`) ??
      document.querySelector<HTMLElement>('.map canvas')
    )?.focus({ preventScroll: true });
  }
  function selectLink(id: string) {
    const link = findLink(data.europe, id) ?? findLink(data.past, id);
    if (!link) return;
    const before = data.seriesZone;
    closePanel();
    chosenLink = id;
    data.linkZone = seriesZoneForLink(link, data.zoneId);
    if (data.seriesZone !== before) data.readEurope();
    void tick().then(() => {
      if (chosenLink === id) document.querySelector<HTMLElement>('.link-panel h2')?.focus();
    });
  }
  onMount(() => {
    const restore = () => {
      closeMenu(!!navElement?.contains(document.activeElement));
      const before = data.seriesZone;
      clearLink(false);
      const route = restoreRoute(data.zone);
      const missingLiveSeries =
        timeView(view) && route.at === null && data.europe?.series_zone !== data.seriesZone;
      if (refreshEurope && (before !== data.seriesZone || route.explicitZone || missingLiveSeries)) {
        data.readEurope();
      }
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return;
      if (menuOpen) {
        event.preventDefault();
        closeMenu(true);
        return;
      }
      if (view === 'wall') {
        closeWall();
        return;
      }
      if (chosenLink !== null) void dismissLink();
      else void dismissPanel();
    };
    const outside = (event: Event) => {
      if (menuOpen && event.target instanceof Node && !navElement?.contains(event.target)) closeMenu();
    };
    const resizeMenu = () => {
      const next = mobileQuery.matches;
      if (next === mobileNav) return;
      const wasFocused = !!navElement?.contains(document.activeElement);
      menuOpen = false;
      mobileNav = next;
      if (wasFocused) {
        if (next) void focusMenuToggle();
        else
          void tick().then(() =>
            (
              navElement?.querySelector<HTMLButtonElement>('[aria-current="page"]') ??
              navElement?.querySelector<HTMLButtonElement>('button')
            )?.focus({ preventScroll: true }),
          );
      }
    };
    mobileQuery.addEventListener('change', resizeMenu);
    document.addEventListener('pointerdown', outside);
    document.addEventListener('focusin', outside);
    addEventListener('popstate', restore);
    addEventListener('keydown', escape);
    const stopTheme = watchTheme((next) => (system = next));
    return () => {
      mobileQuery.removeEventListener('change', resizeMenu);
      document.removeEventListener('pointerdown', outside);
      document.removeEventListener('focusin', outside);
      removeEventListener('popstate', restore);
      removeEventListener('keydown', escape);
      stopTheme();
    };
  });
</script>

{#snippet viewButtons(choose: (next: View) => void)}
  {#each VIEWS as [id, name] (id)}
    <button type="button" aria-current={view === id ? 'page' : undefined} onclick={() => choose(id)}>
      {name}
    </button>
  {/each}
{/snippet}

<svelte:window bind:innerWidth={width} bind:innerHeight={height} />
<main
  class={[
    'dashboard',
    'live',
    view === 'map' && 'map-view',
    view === 'wall' && 'wall-view',
    mobileNav && 'with-mobile-nav',
  ]}
  style:--s={display}
  data-theme={theme.dark ? 'dark' : 'light'}
>
  {#if view === 'wall'}
    <h1 class="sr-only">Prices and physical flows</h1>
    <div class="wall-map">
      <EnergyMap
        bare
        {theme}
        {display}
        snapshot={data.shown}
        selected=""
        onSelect={() => {}}
        colorFor={scale.color}
      />
    </div>
    <div class="wall-side">
      <WallPanel
        snapshot={data.snapshot}
        map={data.shown}
        {scale}
        {theme}
        frequency={data.frequency}
        frequencyFailed={data.frequencyFailed}
        error={data.error}
        europeError={data.europeError}
        mapError={data.mapError}
        europeAt={data.europe?.generated_at ?? null}
        bind:scaleMode
        onExit={closeWall}
      />
    </div>
  {:else}
    <header class="topbar">
      <div class="brand">
        <div class="brand-mark" aria-hidden="true">∿</div>
        <div>
          <h1>CONTROL<span> ROOM</span></h1>
          <p>Private · real data</p>
        </div>
      </div>
      <nav aria-label="Views" bind:this={navElement} class={mobileNav ? 'mobile-nav' : undefined}>
        {#if mobileNav}
          <button
            type="button"
            class="nav-toggle"
            bind:this={menuToggle}
            aria-label={`Views menu, current view: ${activeViewName}`}
            aria-expanded={menuOpen}
            aria-controls="view-options"
            onclick={() => (menuOpen = !menuOpen)}
          >
            <svg
              width="22"
              height="22"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2"
              stroke-linecap="round"
              aria-hidden="true"
            >
              {#if menuOpen}<path d="m6 6 12 12M18 6 6 18" />{:else}<path d="M4 6h16M4 12h16M4 18h16" />{/if}
            </svg>
            <strong>{activeViewName}</strong><span>Views</span>
            <svg
              width="16"
              height="16"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2"
              stroke-linecap="round"
              stroke-linejoin="round"
              aria-hidden="true"
            >
              {#if menuOpen}<path d="m6 9 6 6 6-6" />{:else}<path d="m6 15 6-6 6 6" />{/if}
            </svg>
          </button>
          <div id="view-options" class="view-options" hidden={!menuOpen}>
            {@render viewButtons(chooseMobileView)}
          </div>
        {:else}
          {@render viewButtons(show)}
        {/if}
      </nav>
      <div class="top-meta">
        <ThemeButton dark={theme.dark} onchoose={chooseTheme} />
        {#if view === 'map'}
          <button type="button" class="open-wall" onclick={openWall}> Wall screen </button>
        {/if}{#if liveReads}
          {#if data.future !== null}
            <FrequencyChip frequency={null} area={headerArea} future />
          {:else if data.when === null}
            <FrequencyChip
              frequency={data.frequency}
              failed={data.frequencyFailed}
              area={headerArea}
              chooseArea={chooseOverviewArea}
            />
          {:else}
            <HistoricalFrequencyChip
              frame={data.past}
              at={data.when}
              area={headerArea}
              compact
              chooseArea={chooseOverviewArea}
            />
          {/if}
        {/if}
      </div>
    </header>
    {#if routeError}
      <div class="route-notice" role="alert">
        {routeError}{#if invalidTime}
          Showing live readings instead.{/if} <button type="button" onclick={followNow}>Use Now</button>
      </div>
    {/if}
    {#if refreshEurope && data.error}
      <p role="alert" class="error">
        {data.error}{data.snapshot
          ? ` Showing values fetched ${formatInstant(data.snapshot.generated_at)}.`
          : ''}
      </p>
    {/if}
    {#if view === 'map'}
      <MapView
        {data}
        {scale}
        {theme}
        {display}
        {width}
        {height}
        {panel}
        bind:connectionScale
        bind:chosenLink
        bind:allFlows
        bind:legendOpen
        bind:scaleMode
        onSelectZone={selectZone}
        onSelectLink={selectLink}
        onClosePanel={dismissPanel}
        onCloseLink={dismissLink}
        onShow={show}
        onMapStep={mapStep}
        onMapRange={mapRange}
        onMapCommit={commitMapTime}
        onNow={followNow}
      />
    {:else if view === 'area'}
      <AreaView
        {data}
        {scale}
        {theme}
        onSelect={selectZone}
        {chartState}
        onChartChange={selectChart}
        onTimeChange={selectTime}
        onNow={followNow}
      />
    {:else if view === 'links'}
      <LinksView {data} />
    {:else if view === 'data'}
      <DataView {theme} bind:filters={explorerFilters} />
    {:else if view === 'coverage'}
      <CoverageView />
    {:else if view === 'history'}
      <HistoryView {data} {theme} onSelect={selectZone} />
    {:else}
      <SourcesView {data} onCoverage={() => show('coverage')} />
    {/if}
  {/if}
</main>

<style>
  .route-notice {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    padding: 6px 10px;
    border: 1px solid var(--map-warn);
    border-radius: 6px;
    color: var(--map-ink);
    font-size: 12px;
    margin: 4px 0;
  }
  .route-notice button {
    min-height: 36px;
  }
  @media (max-width: 680px) {
    .route-notice button {
      min-height: 44px;
    }
  }
  nav {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  nav button {
    background: transparent;
    border-color: transparent;
    min-height: 36px;
  }
  nav button[aria-current='page'] {
    background: #d8e8f5;
    color: #0b1521;
  }
  .live.map-view {
    max-width: none;
    padding: 0 12px;
    height: 100vh;
    height: 100svh;
    min-height: 520px;
    display: flex;
    flex-direction: column;
  }
  .live .topbar {
    min-height: 60px;
  }
  .live.with-mobile-nav:not(.wall-view) {
    padding-bottom: 68px;
  }
  .live.map-view.with-mobile-nav {
    padding-bottom: 56px;
  }
  .mobile-nav {
    position: fixed;
    z-index: 30;
    left: 0;
    right: 0;
    bottom: 0;
    flex-wrap: nowrap;
    padding: 6px;
    background: var(--card);
    border-top: 1px solid var(--line);
  }
  .mobile-nav .nav-toggle {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    min-height: 44px;
    padding: 5px 12px;
    font-size: 15px;
    text-align: left;
  }
  .nav-toggle span {
    margin-left: auto;
    font-size: 12px;
    color: var(--muted);
  }
  .nav-toggle svg {
    flex: none;
  }
  .view-options {
    position: absolute;
    bottom: calc(100% + 6px);
    inset-inline: 8px;
    display: grid;
    gap: 4px;
    padding: 6px;
    max-height: calc(100svh - 72px);
    overflow: auto;
    overscroll-behavior: contain;
    background: var(--card);
    border: 1px solid var(--line);
    border-radius: 12px;
    box-shadow: 0 -8px 28px #0004;
  }
  .view-options[hidden] {
    display: none;
  }
  .view-options button {
    min-height: 44px;
    padding: 8px 12px;
    font-size: 14px;
    text-align: left;
  }
  @media (orientation: landscape) {
    .view-options {
      grid-template-columns: repeat(2, minmax(0, 1fr));
      max-width: 480px;
      margin-inline: auto;
    }
  }
  @media (max-width: 680px) {
    .live .topbar {
      flex-direction: row;
      align-items: center;
      min-height: 52px;
      padding: 4px 0;
    }
    .live .brand p,
    .live .brand-mark {
      display: none;
    }
    .live .brand h1 {
      font-size: 16px;
      letter-spacing: 0.08em;
    }
    .live .topbar,
    .live .top-meta {
      flex-wrap: nowrap;
      gap: 8px;
    }
    .live .top-meta :global(.hz svg) {
      display: none;
    }
  }
  /* On a short phone, the optional detailed-map choice and its mandatory
     privacy notice must not squeeze the actual map beneath its controls. */
  @media (max-width: 680px) and (max-height: 720px) {
    .live.map-view:has(:global(.online-choice)) {
      height: auto;
      min-height: 100svh;
    }
    /* The fixed bottom bar is 57px including its border. Scrollable map
       layouts need a full clearance, even after fractional header rounding. */
    .live.map-view.with-mobile-nav:has(:global(.online-choice)) {
      padding-bottom: 58px;
    }
  }
  @media (max-width: 340px) {
    .live .brand h1 {
      font-size: 13px;
      letter-spacing: 0;
    }
    .live .topbar,
    .live .top-meta {
      gap: 5px;
    }
  }
  /* On a very large window the bars grow with the map's text. */
  .map-view .topbar,
  .wall-side {
    zoom: var(--s, 1);
  }
  .live.wall-view {
    max-width: none;
    height: 100vh;
    height: 100svh;
    padding: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
  }
  .wall-map {
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .wall-map :global(.map-wrap) {
    flex: 1;
    min-height: 0;
    height: auto;
    border-radius: 0;
  }
  .wall-side {
    width: 340px;
    min-height: 0;
  }
  @media (max-width: 680px), (max-aspect-ratio: 1/1) {
    .live.wall-view {
      height: auto;
      min-height: 100svh;
      padding: 0;
      grid-template-columns: 1fr;
      grid-template-rows: 55svh auto;
    }
    .wall-side {
      width: auto;
    }
    .open-wall {
      display: none;
    }
  }
</style>
