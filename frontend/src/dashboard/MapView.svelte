<script lang="ts">
  import ColourLegend from './ColourLegend.svelte';
  import type { ConnectionScale } from './connection-capacity';
  import ChoiceGroup from './ChoiceGroup.svelte';
  import EnergyMap from './EnergyMap.svelte';
  import LinkPanel from './LinkPanel.svelte';
  import ZonePanel from './ZonePanel.svelte';
  import ScaleChoice from './ScaleChoice.svelte';
  import TimeScrubber from './TimeScrubber.svelte';
  import type { PriceScale, ScaleMode } from './price-scale';
  import type { Theme } from './theme';
  import { formatInstant } from './model';
  import { findLink, linkFrame } from './link-model';
  import { HISTORY_RANGES, KEPT_HOURS } from './live-data.svelte';
  import type { LiveData } from './live-data.svelte';
  let { data, scale, theme, display, width, height, panel, connectionScale = $bindable(), chosenLink = $bindable(), allFlows = $bindable(), legendOpen = $bindable(), scaleMode = $bindable(), onSelectZone, onSelectLink, onClosePanel, onCloseLink, onShow, onMapStep, onMapRange, onMapCommit, onNow }: {
    data: LiveData; scale: PriceScale; theme: Theme; display: number; width: number; height: number; panel: boolean;
    connectionScale: ConnectionScale; chosenLink: string|null; allFlows: boolean; legendOpen: boolean; scaleMode: ScaleMode;
    onSelectZone: (id: string) => void; onSelectLink: (id: string) => void; onClosePanel: () => void; onCloseLink: () => void; onShow: (view: 'area'|'sources') => void; onMapStep:(hours:number)=>void; onMapRange:(days:number)=>void; onMapCommit:()=>void; onNow:()=>void;
  } = $props();
  let frame = $derived(linkFrame(data.europe, data.past, data.when));
  // The catalogue includes missing flows as well. Keep the chosen connection's
  // identity during a gap or while a different historical hour loads.
  let link = $derived(findLink(frame, chosenLink) ?? findLink(data.europe, chosenLink) ?? findLink(data.past, chosenLink));
  let detailsOpen = $derived(panel || link !== null);
</script>

<section class="map-page" aria-label="Prices and physical flows">
  <h2 class="sr-only">Day-ahead prices and physical flows</h2>
  <div class={['map-stage', detailsOpen && 'with-panel', data.when !== null && 'with-past']}>
    <EnergyMap fetchNet={data.europe?.progress.keyed === true && data.hoursBack <= KEPT_HOURS} netHour={data.when === null ? null : data.drawnAt}
      production={data.when === null ? data.production : null} {theme} {display} {allFlows} observed={connectionScale === 'observed'} snapshot={data.shown} selected={link ? '' : data.zoneId} onSelect={onSelectZone}
      onSelectBorder={onSelectLink} selectedSeries={chosenLink ?? undefined} colorFor={scale.color} panelOpen={detailsOpen}
      covered={width > 680 ? { right: 420 * display, bottom: 0 } : { right: 0, bottom: Math.round(height * .55) }} >
      {#snippet overlay()}
        {#if data.when !== null}
          <div class="past-note" role="status">
            <span title="Stored history uses the latest retained revisions, not a reconstruction of what was known then.">Not now: <strong>{formatInstant(new Date(data.when).toISOString())}</strong><span class="sr-only">. Stored history uses the latest retained revisions.</span></span>
            <button type="button" onclick={onNow}>Back to now</button>
          </div>
        {/if}
        <ChoiceGroup variant="flow" label="Which flows to draw" choices={[{value:false,label:'Largest flows'},{value:true,label:'All flows'}]} value={allFlows} onchoose={choice => allFlows=choice}/>
        <div class={['legend', legendOpen && 'open']}>
          <strong>{data.when === null || data.drawnAt === data.now ? 'Price now' : `Price ${formatInstant(new Date(data.drawnAt).toISOString())}`}, €/MWh</strong>
          <button type="button" class="plain-link more" aria-expanded={legendOpen} onclick={() => legendOpen = !legendOpen}>{legendOpen ? 'Less' : 'More'}</button>
          <ColourLegend variant="map" bins={scale.bins} missing={theme.noPrice}/>
          <div class="scale-row"><ScaleChoice mode={scaleMode} onchoose={chosen => scaleMode = chosen}/></div>
          <div class="scale-row">
            <ChoiceGroup variant="scale" label="Flow percentage reference" prefix="Flows" value={connectionScale === 'observed'}
              choices={[{value:false,label:'Reported',title:'Reported capacity in the flow direction'},{value:true,label:'Observed',title:'Corroborated historical peak in the flow direction'}]}
              onchoose={observed => connectionScale = observed ? 'observed' : 'capacity'}/>
          </div>
          <div class="keys"><span><b style:background={theme.arrow}></b>Flow, MW</span><span><b style:background={theme.warn}></b>70–89 %</span><span><b style:background={theme.full}></b>≥90 %</span>
            <button type="button" class="plain-link" onclick={() => onShow('sources')}>Sources</button></div>
          {#if data.when !== null}<p class="revision-note">Stored history · latest retained revisions.</p>{/if}
          {#if data.europe && data.europe.progress.read < data.europe.progress.total}<p class="progress" role="status">Read {data.europe.progress.read} of {data.europe.progress.total} series.{data.europe.progress.keyed ? '' : ' Set REBASE_GRID to speed this up.'}</p>{/if}
          {#if data.europe?.progress.failed}<p>{data.europe.progress.failed} series will be retried.</p>{/if}
          {#if data.europeError}<p class="error">Prices and flows: {data.europeError}</p>{/if}
          {#if data.mapError}<p class="error">Zone markers unavailable.</p>{/if}
        </div>
        {#if link}
          <LinkPanel {link} {frame} when={data.when} now={data.now} loading={data.loading} error={data.when === null ? data.europeError : data.pastError} {theme} onClose={onCloseLink}/>
        {/if}
        {#if panel && !link}
          <ZonePanel bind:connectionScale {data} {scale} {theme} onClose={onClosePanel} onArea={() => onShow('area')}/>
        {/if}
      {/snippet}
    </EnergyMap>
  </div>
  <div class="time-bar" role="group" aria-label="Time shown on the map">
    <div class="time-summary">
      <label class="history-range"><span class="sr-only">Map time range</span>
        <select aria-label="Map time range" value={data.historyDays} onchange={event => onMapRange(Number(event.currentTarget.value))}>
          {#each HISTORY_RANGES as days}<option value={days} disabled={!data.canShowRange(days)}>{days} days{days > 7 ? ' · stored' : ''}</option>{/each}
        </select>
      </label>
      <output aria-live="polite">{data.chosen === null ? 'Now' : formatInstant(new Date(data.chosen).toISOString())}{#if data.hoursBack > KEPT_HOURS}<small> · stored data only (no net markers)</small>{/if}{#if data.loading}<small> · loading…</small>{:else if data.pastError}<small class="error"> · {data.pastError}</small>{/if}</output>
    </div>
    <button type="button" aria-label="One hour earlier" disabled={data.hoursBack >= data.historyHours} onclick={() => onMapStep(data.hoursBack + 1)}>‹</button>
    <TimeScrubber hoursBack={data.hoursBack} keptHours={data.historyHours}
      absolute={data.chosen === null ? 'Now' : formatInstant(new Date(data.chosen).toISOString())}
      onChange={hours => data.goBack(hours)} onCommit={onMapCommit}/>
    <button type="button" aria-label="One hour later" disabled={data.chosen === null} onclick={() => onMapStep(data.hoursBack - 1)}>›</button>
    <button type="button" disabled={data.chosen === null} onclick={onNow}>Now</button>
  </div>
</section>

<style>
  /* Beside the map the panel would leave a corner of the zoom buttons. */
  @media (min-width: 681px) { .with-panel :global(.maplibregl-ctrl-top-right) { display: none; } }
  /* On a very large window the bars and cards grow with the map's text. */
  .time-bar, .map-stage :global(.flow-choice), .past-note, .legend { zoom: var(--s, 1); }
  .map-page { flex: 1; min-height: 0; margin: 8px 0 0; display: flex; flex-direction: column; }
  .map-stage { flex: 1; min-height: 0; position: relative; display: flex; flex-direction: column; }
  /* The map takes what the context notes below it leave. */
  .map-stage :global(.map-wrap) { flex: 1; min-height: 0; height: auto; }
  .past-note { position: absolute; z-index: 5; top: 56px; left: 10px; display: flex; align-items: center; gap: 10px; padding: 5px 6px 5px 14px; white-space: nowrap; font-size: 14px; background: var(--card); border: 2px solid var(--map-warn); border-radius: 999px; box-shadow: 0 6px 24px #0004; }
  .past-note strong { color: var(--map-warn); }
  .past-note button { border-radius: 999px; min-height: 34px; }
  .time-bar { display: flex; align-items: center; gap: 8px; padding: 8px 2px; }
  /* On desktop these two items keep their original places in the flex bar. */
  .time-summary { display: contents; }
  .history-range select { max-width: 100%; font-size: 13px; min-height: 36px; }
  .time-bar button { min-width: 40px; min-height: 36px; }
  .time-bar output { min-width: 19em; font-size: 13px; font-variant-numeric: tabular-nums; order: 1; }
  .time-bar button:last-child { order: 2; }
  @media (max-width: 680px) {
    /* Detailed basemap attribution can leave less height inside the map. */
    .map-stage { --mobile-note-top: clamp(100px, calc(100% - 230px), 108px); }
    .past-note { top: var(--mobile-note-top); left: 8px; right: 8px; justify-content: space-between; gap: 6px; padding: 1px 4px 1px 10px; white-space: normal; border-radius: 12px; font-size: 12px; }
    .past-note span { min-width: 0; overflow-wrap: anywhere; }
    .past-note button { flex: none; min-height: 44px; white-space: nowrap; padding: 5px 8px; }
    /* The flow chooser is hidden behind the selected detail drawer. Use its
       free space so the history control stays above that drawer. */
    .with-panel .past-note { top: clamp(68px, calc(40% - 52px), 76px); }
    .time-bar { display: grid; grid-template-columns: 44px minmax(0,1fr) 44px auto; align-items: center; gap: 4px; padding: 2px 0; }
    .time-summary { grid-row: 1; grid-column: 1 / -1; display: flex; align-items: center; gap: 6px; }
    .time-bar output { order: -1; flex: 1; min-width: 0; line-height: 1.2; overflow-wrap: anywhere; }
    .time-bar output small { font-size: 11px; }
    .history-range { min-width: 0; flex: 0 0 auto; max-width: 48%; }
    .history-range select { max-width: 100%; min-height: 44px; padding: 4px 6px; }
    .time-bar button { min-width: 44px; min-height: 44px; padding: 4px 8px; }
    .time-bar button[aria-label="One hour earlier"] { grid-row: 2; grid-column: 1; }
    .time-bar :global(.time-scrubber) { grid-row: 2; grid-column: 2; min-width: 0; }
    .time-bar button[aria-label="One hour later"] { grid-row: 2; grid-column: 3; }
    .time-bar button:last-child { grid-row: 2; grid-column: 4; }
  }
  .map-stage :global(.flow-choice), .legend { position: absolute; z-index: 5; background: var(--card); border: 1px solid var(--line); box-shadow: 0 6px 24px #0003; }
  .map-stage :global(.flow-choice) { left: 210px; top: 8px; }
  .legend { left: 10px; bottom: 10px; width: min(440px, calc(100% - 20px)); padding: 10px 12px; border-radius: 12px; font-size: 11px; }
  .legend .more { display: none; position: absolute; top: 2px; right: 6px; min-height: 28px; padding: 4px 8px; font-size: 11px; }
  .legend .scale-row { margin-top: 8px; }
  .legend .keys { display: flex; flex-wrap: wrap; gap: 4px 12px; align-items: center; margin-top: 8px; }
  .legend .keys b { display: inline-block; width: 18px; height: 3px; vertical-align: middle; margin-right: 5px; }
  .legend .keys button { margin-left: auto; font-size: 11px; }
  .legend p { margin: 4px 0 0; color: var(--muted); }
  .legend p.error { color: var(--map-full); }
  @media (max-width: 680px) {
    .map-stage :global(.flow-choice) { left: 8px; top: 56px; }
    .legend { display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: center; gap: 0 6px; padding: 2px 10px 8px; bottom: 44px; }
    /* A long localized historical timestamp may wrap, but never under More. */
    .legend strong { overflow-wrap: anywhere; }
    .legend .more { display: block; position: static; min-width: 44px; min-height: 44px; }
    .legend :global(.map-scale), .legend .scale-row, .legend .keys, .legend p { grid-column: 1 / -1; }
    .legend:not(.open) .scale-row, .legend:not(.open) .keys, .legend:not(.open) .progress, .legend:not(.open) .revision-note { display: none; }
    /* On the shortest phones, scroll the legend instead of covering the
       history control. Leave room for its 50px height, 4px gap and the
       44px attribution below the legend. */
    .with-past .legend { max-height: max(90px, calc(100% - var(--mobile-note-top) - 98px)); overflow: auto; overscroll-behavior: contain; }
    .map-stage :global(.map-reference) { display: none; }
    .with-panel .legend, .with-panel :global(.flow-choice) { display: none; }
  }
  /* Allow normal document scrolling only when the optional map switch and
     privacy notice would otherwise leave too little map. Keep both attribution
     and the compact timeline without covering controls inside the map. */
  @media (max-width: 680px) and (max-height: 720px) {
    .map-page:has(:global(.online-choice)), .map-stage:has(:global(.online-choice)) { min-height: auto; }
    .map-stage:has(:global(.online-choice)) :global(.map-wrap) { flex-basis: 350px; height: 350px; min-height: 350px; }
  }
  /* A short phone in landscape can retain its side drawer at desktop width,
     but the note must fit in the portion of the map that remains visible. */
  @media (min-width: 681px) and (max-width: 980px) and (max-height: 430px) and (orientation: landscape) and (pointer: coarse) {
    .with-panel .past-note { top: 62px; right: 420px; gap: 6px; justify-content: space-between; padding: 3px 4px 3px 10px; white-space: normal; border-radius: 12px; font-size: 12px; }
    .with-panel .past-note span { min-width: 0; overflow-wrap: anywhere; }
    .with-panel .past-note button { flex: none; min-height: 44px; white-space: nowrap; padding: 5px 8px; }
    .with-panel .legend, .with-panel :global(.flow-choice) { display: none; }
  }
  @media (max-width: 680px) and (max-height: 430px) and (orientation: landscape) {
    .with-panel .past-note { top: 62px; right: 46px; }
  }
</style>
