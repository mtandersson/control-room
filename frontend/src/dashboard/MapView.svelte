<script lang="ts">
  import EnergyMap from './EnergyMap.svelte';
  import ZonePanel from './ZonePanel.svelte';
  import ScaleChoice from './ScaleChoice.svelte';
  import type { PriceScale, ScaleMode } from './price-scale';
  import type { Theme } from './theme';
  import { capacityName } from './europe-model';
  import { direction, formatInstant } from './model';
  import { rounded } from './live-text';
  import { KEPT_HOURS } from './live-data.svelte';
  import type { LiveData } from './live-data.svelte';
  let { data, scale, theme, display, width, height, panel, chosenLink = $bindable(), allFlows = $bindable(), legendOpen = $bindable(), scaleMode = $bindable(), onSelectZone, onSelectLink, onClosePanel, onShow }: {
    data: LiveData; scale: PriceScale; theme: Theme; display: number; width: number; height: number; panel: boolean;
    chosenLink: string|null; allFlows: boolean; legendOpen: boolean; scaleMode: ScaleMode;
    onSelectZone: (id: string) => void; onSelectLink: (id: string) => void; onClosePanel: () => void; onShow: (view: 'area'|'sources') => void;
  } = $props();
  let link = $derived(data.read.borders.find(b => b.id === chosenLink) ?? null);
</script>

<section class="map-page" aria-label="Prices and physical flows">
  <h2 class="sr-only">Day-ahead prices and physical flows</h2>
  <div class={['map-stage', panel && 'with-panel', data.when !== null && 'with-past']}>
    <EnergyMap fetchNet={data.europe?.progress.keyed === true} netHour={data.when === null ? null : data.drawnAt}
      production={data.when === null ? data.production : null} {theme} {display} {allFlows} snapshot={data.shown} selected={data.zoneId} onSelect={onSelectZone}
      onSelectBorder={onSelectLink} selectedSeries={chosenLink ?? undefined} colorFor={scale.color} panelOpen={panel}
      covered={width > 680 ? { right: 420 * display, bottom: 0 } : { right: 0, bottom: Math.round(height * .55) }} >
      {#snippet overlay()}
        {#if data.when !== null}
          <div class="past-note" role="status">
            <span>Not now: <strong>{formatInstant(new Date(data.when).toISOString())}</strong></span>
            <button type="button" onclick={() => data.chosen = null}>Back to now</button>
          </div>
        {/if}
        <div class="flow-choice" role="group" aria-label="Which flows to draw">
          <button type="button" aria-pressed={!allFlows} onclick={() => allFlows = false}>Largest flows</button>
          <button type="button" aria-pressed={allFlows} onclick={() => allFlows = true}>All flows</button>
        </div>
        <div class={['legend', legendOpen && 'open']}>
          <strong>{data.when === null || data.drawnAt === data.now ? 'Price now' : `Price ${formatInstant(new Date(data.drawnAt).toISOString())}`}, €/MWh</strong>
          <button type="button" class="plain-link more" aria-expanded={legendOpen} onclick={() => legendOpen = !legendOpen}>{legendOpen ? 'Less' : 'More'}</button>
          <div class="scale">{#each scale.bins as bin (bin.label)}<span><i style:background={bin.color}></i>{bin.label}</span>{/each}<span><i style:background={theme.noPrice}></i>no price</span></div>
          <div class="scale-row"><ScaleChoice mode={scaleMode} onchoose={chosen => scaleMode = chosen}/></div>
          <div class="keys"><span><b style:background={theme.arrow}></b>Flow, MW</span><span><b style:background={theme.warn}></b>70–90 % full</span><span><b style:background={theme.full}></b>over 90 %</span>
            <button type="button" class="plain-link" onclick={() => onShow('sources')}>Sources</button></div>
          {#if data.europe && data.europe.progress.read < data.europe.progress.total}<p class="progress" role="status">Read {data.europe.progress.read} of {data.europe.progress.total} series.{data.europe.progress.keyed ? '' : ' Set REBASE_GRID to speed this up.'}</p>{/if}
          {#if data.europe?.progress.failed}<p>{data.europe.progress.failed} series will be retried.</p>{/if}
          {#if data.europeError}<p class="error">Prices and flows: {data.europeError}</p>{/if}
          {#if data.mapError}<p class="error">Zone markers unavailable.</p>{/if}
        </div>
        {#if link}
          <div class="link-card" role="status">
            <button type="button" class="close" aria-label="Close" onclick={() => chosenLink = null}>×</button>
            <strong>{direction(link)}</strong>
            <span class="amount">{link.flow.value === null ? 'No reading' : `${rounded(Math.abs(link.flow.value))} MW`}</span>
            {#if link.capacity}
              {#if link.capacity.share === undefined}
                <span>Trading limit {rounded(link.capacity.mw)} MW</span>
                <small>{capacityName[link.capacity.kind]}. Power passing through can take the flow above it.</small>
              {:else}
                <span>{link.capacity.share} % of {rounded(link.capacity.mw)} MW</span>
                <small>{capacityName[link.capacity.kind]}</small>
              {/if}
            {:else}<small>No capacity for this time</small>{/if}
            {#if link.flow.start}<small>{formatInstant(link.flow.start)}</small>{/if}
          </div>
        {/if}
        {#if panel}
          <ZonePanel {data} {scale} {theme} onClose={onClosePanel} onArea={() => onShow('area')}/>
        {/if}
      {/snippet}
    </EnergyMap>
  </div>
  <div class="time-bar" role="group" aria-label="Time shown on the map">
    <button type="button" aria-label="One hour earlier" disabled={data.hoursBack >= KEPT_HOURS} onclick={() => data.goBack(data.hoursBack + 1)}>‹</button>
    <input type="range" min={-KEPT_HOURS} max="0" step="1" value={-data.hoursBack} aria-label="Hours back in time"
      aria-valuetext={data.chosen === null ? 'Now' : formatInstant(new Date(data.chosen).toISOString())}
      oninput={e => data.goBack(-Number(e.currentTarget.value))}/>
    <button type="button" aria-label="One hour later" disabled={data.chosen === null} onclick={() => data.goBack(data.hoursBack - 1)}>›</button>
    <output aria-live="polite">{data.chosen === null ? 'Now' : formatInstant(new Date(data.chosen).toISOString())}{#if data.loading}<small> · loading…</small>{:else if data.pastError}<small class="error"> · {data.pastError}</small>{/if}</output>
    <button type="button" disabled={data.chosen === null} onclick={() => data.chosen = null}>Now</button>
  </div>
</section>

<style>
  /* Beside the map the panel would leave a corner of the zoom buttons. */
  @media (min-width: 681px) { .with-panel :global(.maplibregl-ctrl-top-right) { display: none; } }
  /* On a very large window the bars and cards grow with the map's text. */
  .time-bar, .flow-choice, .past-note, .legend, .link-card { zoom: var(--s, 1); }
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
  .flow-choice, .legend, .link-card { position: absolute; z-index: 5; background: var(--card); border: 1px solid var(--line); box-shadow: 0 6px 24px #0003; }
  .flow-choice { left: 210px; top: 8px; display: flex; gap: 3px; padding: 3px; border-radius: 10px; }
  .flow-choice button { border: 0; background: transparent; font-size: 13px; }
  .flow-choice button[aria-pressed=true] { background: #d8e8f5; color: #0b1521; }
  .legend { left: 10px; bottom: 10px; width: min(440px, calc(100% - 20px)); padding: 10px 12px; border-radius: 12px; font-size: 11px; }
  .legend .more { display: none; position: absolute; top: 2px; right: 6px; min-height: 28px; padding: 4px 8px; font-size: 11px; }
  .legend .scale { display: flex; flex-wrap: wrap; margin-top: 5px; }
  .legend .scale span { flex: 1; min-width: 52px; text-align: center; }
  .legend .scale i { display: block; height: 10px; margin-bottom: 3px; }
  .legend .scale-row { margin-top: 8px; }
  .legend .keys { display: flex; flex-wrap: wrap; gap: 4px 12px; align-items: center; margin-top: 8px; }
  .legend .keys b { display: inline-block; width: 18px; height: 3px; vertical-align: middle; margin-right: 5px; }
  .legend .keys button { margin-left: auto; font-size: 11px; }
  .legend p { margin: 4px 0 0; color: var(--muted); }
  .legend p.error { color: var(--map-full); }
  .link-card { left: 10px; top: 60px; display: grid; gap: 2px; min-width: 200px; max-width: min(260px, calc(100% - 20px)); padding: 12px 40px 12px 14px; border-radius: 10px; font-size: 12px; }
  .link-card .amount { font-size: 22px; font-weight: 700; }
  .link-card small { color: var(--muted); }
  .link-card .close { position: absolute; top: 6px; right: 6px; padding: 2px 9px; }
  @media (max-width: 680px) {
    .flow-choice { left: 8px; top: 56px; }
    .link-card { top: 108px; }
    .legend { padding: 8px 10px; bottom: 44px; }
    .legend .more { display: block; }
    .legend .scale { flex-wrap: nowrap; }
    .legend .scale span { min-width: 0; font-size: 10px; }
    .legend:not(.open) .scale-row, .legend:not(.open) .keys, .legend:not(.open) .progress { display: none; }
    .map-stage :global(.map-reference) { display: none; }
    .with-panel .legend, .with-panel .flow-choice { display: none; }
  }
</style>
