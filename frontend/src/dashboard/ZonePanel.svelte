<script lang="ts">
  import ChoiceGroup from './ChoiceGroup.svelte';
  import SourceSummary from './SourceSummary.svelte';
  import HistoricalCredits from './HistoricalCredits.svelte';
  import NedCredit from './NedCredit.svelte';
  import { creditKey } from './source-display';
  import MapDetailPanel from './MapDetailPanel.svelte';
  import CapacityShareBar from './CapacityShareBar.svelte';
  import DayPrices from './DayPrices.svelte';
  import FrequencyChip from './FrequencyChip.svelte';
  import HistoricalFrequencyChip from './HistoricalFrequencyChip.svelte';
  import NetLine from './NetLine.svelte';
  import ZonePowerSlot from './ZonePowerSlot.svelte';
  import { untrack } from 'svelte';
  import { netImport } from './balance';
  import type { EuropeBorder } from '../api/generated/types.gen';
  import { gridArea, shortZone } from './price-scale';
  import {
    commonMwScale,
    connectionBar,
    connectionMagnitude,
    type ConnectionScale,
  } from './connection-capacity';
  import type { PriceScale } from './price-scale';
  import type { Theme } from './theme';
  import { HISTORY_REVISION_NOTE, formatValue, formatInstant } from './model';
  import { provider, rounded } from './live-text';
  import type { LiveData } from './live-data.svelte';
  import { priceCue, flowCues } from './reading-cues';
  let {
    connectionScale = $bindable(),
    data,
    scale,
    theme,
    onClose,
    onArea,
  }: {
    connectionScale: ConnectionScale;
    data: LiveData;
    scale: PriceScale;
    theme: Theme;
    onClose: () => void;
    onArea: () => void;
  } = $props();
  import { loadLevel } from './price-scale';
  import { observedFor } from './connection-capacity';
  let historical = $derived(data.when !== null);
  let exactPast = $derived(
    !!data.past?.at && Date.parse(data.past.at) === data.when && data.past.series_zone === data.zoneId,
  );
  type Connections = {
    zone: string;
    at: number | null;
    rows: LiveData['zoneFlows'];
    net: LiveData['net'];
    unread: LiveData['unread'];
    statuses: Map<string, EuropeBorder['flow_status']>;
  };
  let requested = $derived({
    zone: data.zoneId,
    at: data.when,
    rows: data.zoneFlows,
    net: historical
      ? netImport(
          data.zoneId,
          data.zoneFlows.map((b) => ({ ...b, flow: { ...b.flow, value: b.rawFlowMw ?? b.flow.value } })),
        )
      : data.net,
    unread: data.unread,
    statuses: new Map(data.connections.map((b) => [`${b.a}-${b.b}`, b.flow_status])),
  } satisfies Connections);
  let ready = $derived(!historical || exactPast);
  let confirmed = $state.raw<Connections | null>(null);
  $effect(() => {
    const next = requested,
      available = ready,
      pending = data.loading;
    untrack(() => {
      if (available) confirmed = next;
      else if (!pending || confirmed?.zone !== next.zone) confirmed = null;
    });
  });
  let shown = $derived(
    ready ? requested : data.loading && confirmed?.zone === data.zoneId ? confirmed : null,
  );
  let retained = $derived(!ready && !!shown);
  let rows = $derived(shown?.rows ?? []);
  let maxMw = $derived(commonMwScale(rows.map((b) => b.rawFlowMw ?? b.flow.value)));
  let peakSources = $derived.by(() => {
    const sources = new Map<
      string,
      { attribution: string; terms: string; source: string; neighbors: string[] }
    >();
    for (const b of rows) {
      const ref = observedFor(b);
      if (!ref) continue;
      const credit = ref.source;
      const id = creditKey(credit);
      const group = sources.get(id) ?? { ...credit, neighbors: [] };
      group.neighbors.push(shortZone(b.a === data.zoneId ? b.b : b.a));
      sources.set(id, group);
    }
    return [...sources.values()];
  });
  let price = $derived(!historical || exactPast ? data.zonePrice : null);
  let dayReady = $derived(historical ? exactPast : data.europe?.series_zone === data.zoneId);
  let dayLoading = $derived(historical ? data.loading : !dayReady && !data.europeError);
  let dayError = $derived(
    historical && !exactPast && !dayLoading
      ? data.pastError || 'Price unavailable for this time.'
      : !historical && !dayReady
        ? data.europeError
        : '',
  );
  let priceStatus = $derived(historical ? '' : priceCue(data.place?.status, price));
</script>

<MapDetailPanel variant="zone-panel" label={`${data.zoneLabel} details`} title={data.zoneLabel} {onClose}>
  <p class="now">
    {price === null ? '—' : formatValue(Math.round(price))}
    <span>€/MWh {data.when === null ? 'now' : 'then'}{priceStatus ? ` · ${priceStatus}` : ''}</span>
  </p>
  <DayPrices
    readings={dayReady ? data.dayReadings : []}
    zone={data.zoneId}
    at={data.when ?? data.drawnAt}
    past={historical}
    ready={dayReady}
    loading={dayLoading}
    error={dayError}
    colorFor={scale.color}
    ink={theme}
    {provider}
  />
  <div class="connection-heading">
    <h3>{historical ? 'Connections then' : 'Connections now'}</h3>
    <div class="bar-choice">
      <ChoiceGroup
        variant="scale"
        label="Bar scale"
        value={connectionScale}
        onchoose={(chosen) => (connectionScale = chosen)}
        choices={[
          { value: 'mw', label: 'MW', name: 'Power (MW)', title: 'Shared power scale in MW' },
          {
            value: 'observed',
            label: 'Observed',
            name: '% observed peak',
            title: 'Percentage of corroborated historical peak (not capacity)',
          },
          {
            value: 'capacity',
            label: 'Reported',
            name: '% reported capacity',
            title: 'Percentage of comparable reported capacity',
          },
        ]}
      />
    </div>
  </div>
  <div class="connection-slot">
    {#if retained}<div class="connection-overlay" role="status">
        <strong>Reading selected connections…</strong><span>
          {shown?.at == null
            ? 'Previous live readings'
            : `Previous: ${formatInstant(new Date(shown.at).toISOString())}`}
        </span>
      </div>{/if}
    <div class={[retained && 'retained']} inert={retained} aria-hidden={retained ? 'true' : undefined}>
      {#if rows.length}
        <p class="scale-note">
          {connectionScale === 'mw'
            ? `Shared scale: ±${formatValue(maxMw)} MW. Right column: reported capacity share, if comparable.`
            : connectionScale === 'observed'
              ? 'Each side: 100% of a corroborated stored peak in that direction (not a capacity limit). No reference means unavailable.'
              : 'Each side: 100% of the comparable reported capacity in that direction.'}
        </p>
        <div class="connection-scale">
          <span class="capacity-legend" aria-hidden="true">
            <span>Import</span><span>0</span><span>Export</span>
          </span><span class="sr-only">Imports left, zero in the middle, exports right.</span>
        </div>
      {/if}
      <ul class="connections">
        {#each rows as b (b.id)}
          {const flow = $derived(b.rawFlowMw ?? b.flow.value)}
          {const ref = $derived(observedFor(b))}
          {const peak = $derived(ref?.mw)}
          {const bar = $derived(
            connectionBar(connectionScale, data.zoneId, b.a, b.b, flow, b.capacity?.share, maxMw, peak),
          )}
          {const cues = $derived(flowCues(b.flow.source, shown?.statuses.get(b.id), shown?.at != null))}
          <li>
            <span>
              {bar.fromTo}
              <strong>{shortZone(b.a === data.zoneId ? b.b : b.a)}</strong>{#if cues.length}<small
                  class="reading-cue"
                >
                  {cues.join(' · ')}
                </small>{/if}
            </span><strong class="mw">{connectionMagnitude(flow)}</strong>
            <CapacityShareBar direction={bar.direction} width={bar.width} />
            <span
              class={['share', connectionScale === 'observed' ? loadLevel(bar.share) : bar.level]}
              title={connectionScale === 'observed'
                ? flow === 0
                  ? 'No net flow; no direction to compare'
                  : peak == null
                    ? 'No corroborated stored peak in this direction'
                    : `Observed reference: ${peak < 0.001 ? '<0.001' : formatValue(peak)} MW; not physical capacity. ${ref?.source.attribution} Peak: ${formatInstant(ref!.at)}; corroboration: ${formatInstant(ref!.corroborated_at)}.`
                : b.capacity && b.capacity.share === undefined
                  ? `Trading limit ${rounded(b.capacity.mw)} MW: not comparable with the flow`
                  : undefined}
            >
              {bar.share === undefined ? '–' : `${bar.share} %`}{#if connectionScale === 'observed'}<span
                  class="sr-only"
                >
                  {' '}{flow === 0
                    ? 'No net flow; no direction to compare'
                    : peak == null
                      ? 'No corroborated historical reference'
                      : `of observed peak ${peak < 0.001 ? '<0.001' : formatValue(peak)} MW, not a capacity limit. ${ref?.source.attribution}`}
                </span>{/if}{#if bar.level !== 'normal'}
                <span aria-hidden="true">!</span><span class="sr-only">
                  {bar.level === 'warn' ? 'High capacity share' : 'Near or above capacity'}
                </span>{/if}
            </span>
          </li>
        {:else}<li>
            {!ready
              ? data.loading
                ? 'Reading selected connections…'
                : 'Map connections unavailable for this instant.'
              : `No measured connections${historical ? ' for this instant' : ''}.`}
          </li>{/each}
      </ul>
      {#if shown}<NetLine {data} reading={shown} />{/if}
    </div>
  </div>
  <ZonePowerSlot {data}>
    {#snippet footer(powerCredits, powerRetained, liveNed)}
      <div class="panel-foot">
        {#if data.when !== null}<HistoricalFrequencyChip
            frame={data.past}
            at={data.when}
            area={gridArea(data.zoneId)}
            compact
            footer
          />{:else}<FrequencyChip
            frequency={data.frequency}
            failed={data.frequencyFailed}
            area={gridArea(data.zoneId)}
            footer
          />{/if}<button type="button" class="plain-link" onclick={onArea}>
          All about {shortZone(data.zoneId)} →
        </button>
      </div>
      {#if historical}<small>{HISTORY_REVISION_NOTE}</small>{/if}
      {#if powerCredits.length || liveNed || (connectionScale === 'observed' && peakSources.length)}
        <div class="source-footer" aria-label="Zone data sources">
          {#if powerCredits.length || liveNed}<div
              class={[powerRetained && 'retained']}
              inert={powerRetained}
              aria-hidden={powerRetained ? 'true' : undefined}
            >
              <HistoricalCredits
                label="Stored balance, production and normal sources"
                sources={powerCredits}
              />
              {#if liveNed}<NedCredit />{/if}
            </div>{/if}
          {#if connectionScale === 'observed' && peakSources.length}<div
              class={['peak-sources', retained && 'retained']}
              inert={retained}
              aria-hidden={retained ? 'true' : undefined}
            >
              <SourceSummary
                label="Observed peak sources"
                entries={peakSources.map((credit) => ({ credit, context: credit.neighbors.join(', ') }))}
                grouped
              />
            </div>{/if}
        </div>
      {/if}
    {/snippet}
  </ZonePowerSlot>
</MapDetailPanel>

<style>
  .now {
    font-size: 34px;
    font-weight: 800;
    margin: 2px 0;
  }
  .now span {
    font-size: 14px;
    font-weight: 500;
    color: var(--muted);
  }
  .connection-heading {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 0 4px;
    font-size: 13px;
    margin: 12px 0 4px;
  }
  .connection-heading h3 {
    font-size: 13px;
    margin: 0;
  }
  .bar-choice {
    margin-left: auto;
    min-width: 0;
  }
  .connection-slot {
    position: relative;
  }
  .retained {
    opacity: 0.5;
  }
  .connection-overlay {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 3px;
    z-index: 1;
    pointer-events: none;
    font-size: 11px;
    text-align: center;
  }
  .connection-overlay strong,
  .connection-overlay span {
    background: var(--card);
    padding: 3px 6px;
    border-radius: 4px;
  }
  .connection-overlay span {
    color: var(--muted);
  }
  .scale-note {
    margin: 4px 0 6px;
    font-size: 11px;
    color: var(--muted);
  }
  .connections {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .connections li,
  .connection-scale {
    margin: 0;
    display: grid;
    grid-template-columns: 84px 52px minmax(0, 1fr) 58px;
    gap: 8px;
    align-items: center;
    font-variant-numeric: tabular-nums;
  }
  .connections li {
    padding: 4px 0;
    border-top: 1px solid var(--line);
    font-size: 12px;
  }
  .capacity-legend {
    grid-column: 3;
    position: relative;
    display: flex;
    justify-content: space-between;
    font-size: 10px;
    color: var(--muted);
    padding-bottom: 3px;
  }
  .capacity-legend span:nth-child(2) {
    position: absolute;
    left: 50%;
    transform: translateX(-50%);
  }
  .mw,
  .share {
    text-align: right;
    white-space: nowrap;
  }
  .reading-cue {
    display: block;
    font-size: 10px;
    color: var(--muted);
    line-height: 1.2;
    overflow-wrap: anywhere;
  }
  @media (max-width: 380px) {
    .connections li,
    .connection-scale {
      grid-template-columns: 68px 44px minmax(0, 1fr) 58px;
      gap: 4px;
    }
  }
  .share.warn {
    color: var(--map-warn);
    font-weight: 700;
  }
  .share.full {
    color: var(--map-full);
    font-weight: 700;
  }
  .source-footer {
    border-top: 1px solid var(--line);
    margin-top: 8px;
    padding-top: 6px;
  }
  .peak-sources {
    margin: 4px 0;
    padding: 0;
    list-style: none;
    font-size: 10px;
    color: var(--muted);
  }
  .panel-foot {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    margin-top: 10px;
    padding-top: 8px;
    border-top: 1px solid var(--line);
  }
</style>
