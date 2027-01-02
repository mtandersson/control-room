<script lang="ts">
  import { onDestroy, untrack, type Snippet } from 'svelte';
  import type { ZoneHistory, Production, Usual, FlowSeries, Credit } from '../api/generated/types.gen';
  import { getZoneHistory } from '../api/generated/sdk.gen';
  import { dashboardData, reasonOf } from '../api/client';
  import { historyFrames, type HistoryKey, type HistoryState } from './history-frames';
  import { checkedHistory, historicalBalance, historicalMix, uniqueCredits } from './history-model';
  import { formatInstant, iso } from './model';
  import type { LiveData, NormalStatus } from './live-data.svelte';
  import ZoneBalance from './ZoneBalance.svelte';
  import ProductionBars from './ProductionBars.svelte';
  import { fromNed, latestMix } from './live-power';

  let { data, footer }: { data: LiveData; footer: Snippet<[Credit[], boolean, boolean]> } = $props();
  const HOUR = 3_600_000;
  let at = $derived(data.when === null ? null : Math.floor(data.when / HOUR) * HOUR);
  let response = $state<{ key: HistoryKey; answer: HistoryState<ZoneHistory> } | null>(null);
  const frames = historyFrames<ZoneHistory>(
    async (key, signal) =>
      checkedHistory(
        await dashboardData(signal, (signal) =>
          getZoneHistory({ query: { zone: key.zone, at: iso(key.at) }, signal }),
        ),
        key,
      ),
    (answer, key) => (response = { key, answer }),
  );
  let comparisonAsOf = $derived(Math.floor(data.now / HOUR) * HOUR);
  let previousAsOf: number | null = null;
  $effect(() => {
    if (at === null) {
      previousAsOf = null;
      return;
    }
    const asOf = comparisonAsOf;
    // A selected historical hour may gain later-day observations. Re-read
    // stored values as the completed wall-hour cutoff advances, preserving
    // the exact selected frame and ordinary short-TTL cache on navigation.
    frames.want({ zone: data.zoneId, at }, previousAsOf !== null && previousAsOf !== asOf);
    previousAsOf = asOf;
  });
  onDestroy(() => frames.close());

  type Historical = {
    at: number;
    frame: ZoneHistory | null;
    message: string;
    pending: boolean;
    error?: string;
  };
  type Power = {
    zone: string;
    now: number;
    production: Production | null;
    usual: Usual | null;
    normalStatus: NormalStatus;
    flows: FlowSeries[] | null;
    flowStale: boolean;
    productionError: string;
    balanceError: string;
    historical: Historical | null;
  };
  let current = $derived(
    response?.key.zone === data.zoneId && response.key.at === at ? response.answer : null,
  );
  let historical = $derived(
    at === null
      ? null
      : ({
          at,
          frame: current?.frame ?? null,
          pending: !current || current.pending,
          message:
            !current || current.pending
              ? 'Reading stored history…'
              : current.error
                ? reasonOf(current.error)
                : '',
          error: current?.error ? reasonOf(current.error) : undefined,
        } satisfies Historical),
  );
  let requested = $derived({
    zone: data.zoneId,
    now: data.now,
    production: at === null && data.production?.zone === data.zoneId ? data.production : null,
    usual: at === null && data.usual?.zone === data.zoneId ? data.usual : null,
    normalStatus: at === null ? data.normalStatus : 'idle',
    flows: at === null ? data.flowSeries : null,
    flowStale: at === null && data.connections.some((b) => b.flow_status === 'stale'),
    productionError: at === null ? data.productionError : '',
    balanceError: at === null ? data.productionError || data.europeError : '',
    historical,
  } satisfies Power);
  let confirmed = $state.raw<Power | null>(null);
  let pending = $derived(
    at !== null ? !current || current.pending : !requested.production && !requested.productionError,
  );
  $effect(() => {
    const next = requested,
      loading = pending;
    untrack(() => {
      if (!loading && (next.historical?.frame || next.production)) confirmed = next;
      else if (!loading || confirmed?.zone !== next.zone) confirmed = null;
    });
  });
  // Only a previously confirmed same-zone view can hold the slot open while
  // loading. It is visibly dimmed, labelled with its own time and inaccessible
  // to interaction or assistive technology until that exact frame is ready.
  let previous = $derived(pending && confirmed?.zone === data.zoneId ? confirmed : null);
  let shown = $derived(previous ?? requested);
  let credits = $derived.by(() => {
    const frame = shown.historical?.frame;
    if (!frame) return [];
    const facts = historicalBalance(frame);
    return uniqueCredits([...facts.selectedSources, ...facts.dailySources, ...historicalMix(frame).sources]);
  });
  let liveNed = $derived.by(() => {
    if (shown.historical || !shown.production || !fromNed(shown.production.sources)) return false;
    const mix = latestMix(shown.production, shown.usual);
    return !!(mix.rows.length || mix.silent.length);
  });
</script>

<div class="power-slot">
  {#if previous}
    <div class="status-anchor">
      <div class="status-overlay" role="status">
        <strong>
          {at === null
            ? 'Reading current production and flows…'
            : `Reading completed hour ending ${formatInstant(iso(at))}…`}
        </strong>
        <span>
          {previous.historical
            ? `Previous completed hour ending ${formatInstant(iso(previous.historical.at))}`
            : 'Previous live readings'}
        </span>
      </div>
    </div>
  {/if}
  <div class={[previous && 'retained']} inert={!!previous} aria-hidden={previous ? 'true' : undefined}>
    <ZoneBalance
      zone={shown.zone}
      now={shown.now}
      production={shown.production}
      usual={shown.usual}
      flows={shown.flows}
      flowStale={shown.flowStale}
      error={shown.balanceError}
      historical={shown.historical}
    />
    <ProductionBars
      production={shown.production}
      usual={shown.usual}
      normalStatus={shown.normalStatus}
      error={shown.productionError}
      historical={shown.historical}
      retained={!!previous}
      deferNed
    />
  </div>
</div>
{@render footer(credits, !!previous, liveNed)}

<style>
  /* Keep the same margin boundary whether a zero-height sticky status is
     present or not: the first balance heading must not suddenly add 12px. */
  .power-slot {
    display: flow-root;
  }
  .retained {
    opacity: 0.5;
  }
  .status-anchor {
    position: sticky;
    top: 0;
    height: 0;
    z-index: 2;
    pointer-events: none;
  }
  .status-overlay {
    display: flex;
    flex-direction: column;
    gap: 3px;
    align-items: center;
    text-align: center;
    font-size: 11px;
  }
  .status-overlay strong,
  .status-overlay span {
    background: var(--card);
    padding: 3px 6px;
    border-radius: 4px;
  }
  .status-overlay span {
    color: var(--muted);
  }
</style>
