<script lang="ts">
  import CapacityFillBar from './CapacityFillBar.svelte';
  import MapDetailPanel from './MapDetailPanel.svelte';
  import SeriesChart from './SeriesChart.svelte';
  import SourceCredit from './SourceCredit.svelte';
  import { dashboardData } from '../api/client';
  import { comparableDays } from './normal-range';
  import { getLinkNormal } from '../api/generated/sdk.gen';
  import type { EuropeSnapshot, LinkNormal } from '../api/generated/types.gen';
  import type { LinkIdentity } from './link-model';
  import type { Theme } from './theme';
  import {
    LINK_HISTORY_HOURS,
    findLink,
    flowHistory,
    flowHistorySource,
    linkId,
    linkMeasures,
    linkNormalBands,
  } from './link-model';
  import { capacityName, ENTSOE } from './europe-model';
  import { HISTORY_REVISION_NOTE, formatInstant, formatValue, iso } from './model';
  import { note, provider } from './live-text';
  import { shortZone } from './price-scale';
  import { preliminaryFlow } from './reading-cues';

  let {
    link,
    frame,
    when,
    now,
    loading,
    error,
    theme,
    onClose,
  }: {
    link: LinkIdentity;
    frame: EuropeSnapshot | null;
    when: number | null;
    now: number;
    loading: boolean;
    error: string;
    theme: Theme;
    onClose: () => void;
  } = $props();

  let a = $derived(shortZone(link.a)),
    b = $derived(shortZone(link.b));
  let border = $derived(findLink(frame, linkId(link)));
  let measures = $derived(linkMeasures(border, when));
  let end = $derived(when ?? now),
    from = $derived(end - LINK_HISTORY_HOURS * 3_600_000);
  let history = $derived(flowHistory(frame, link, end));
  const hour = 3_600_000;
  let normalAt = $derived(Math.floor(end / hour) * hour);
  let normalPartial = $derived(end > normalAt);
  let normalSource = $derived(flowHistorySource(frame, link));
  let normalHistorical = $derived(when !== null);
  // A retrospective comparison can gain newly completed later-day samples.
  // Refresh at the next completed wall hour; reopening also reads fresh data.
  let normalAsOf = $derived(normalHistorical ? Math.floor(now / hour) * hour : normalAt);
  // Stable across live ticks within the same hour. Closing/changing the
  // drawer or changing the shown hour/source invalidates an outstanding read.
  let normalKey = $derived(
    history?.length && normalSource
      ? JSON.stringify([linkId(link), normalSource, normalAt, normalPartial, normalHistorical, normalAsOf])
      : '',
  );
  let normalState = $state<{ key: string; answer: LinkNormal | null; loading: boolean; error: boolean }>({
    key: '',
    answer: null,
    loading: false,
    error: false,
  });
  $effect(() => {
    const key = normalKey;
    if (!key) {
      normalState = { key, answer: null, loading: false, error: false };
      return;
    }
    const [id, source, at, partial, historical] = JSON.parse(key) as [
      string,
      string,
      number,
      boolean,
      boolean,
      number,
    ];
    const controller = new AbortController();
    normalState = { key, answer: null, loading: true, error: false };
    dashboardData(
      controller.signal,
      (signal) =>
        getLinkNormal({ path: { id }, query: { source, at: iso(at), partial, historical }, signal }),
      15,
    )
      .then((answer) => {
        if (!controller.signal.aborted) normalState = { key, answer, loading: false, error: false };
      })
      .catch(() => {
        if (!controller.signal.aborted) normalState = { key, answer: null, loading: false, error: true };
      });
    return () => controller.abort();
  });
  let normal = $derived(normalState.key === normalKey ? normalState.answer : null);
  let normalBands = $derived(linkNormalBands(normal, link, normalSource, normalAt, normalPartial));
  let innerHours = $derived(normalBands.filter((b) => b.q25 !== undefined && b.q75 !== undefined).length);
  let normalCredit = $derived(normalBands.length ? normal?.source : null);
  let preliminaryHours = $derived(normalBands.filter((b) => b.confidence === 'preliminary').length);
  let normalCaption = $derived(
    normalBands.length
      ? `${preliminaryHours === normalBands.length ? 'Preliminary normal' : 'Normal'} · ${innerHours ? 'middle 50% (25th–75th), shaded' : 'middle 50% unavailable'} · outer 5th–95th, faint · median dashed${innerHours && innerHours < normalBands.length ? ` · middle 50% for ${innerHours} hours` : ''} · ${normalBands.length}/${normal?.hours.length ?? 24} hours · ${comparableDays(normalBands.map((b) => b.days))}${preliminaryHours > 0 && preliminaryHours < normalBands.length ? ` · ${preliminaryHours} preliminary hours` : ''} · ${normal?.timezone ?? ''}${normalHistorical ? ' · centered on selected date' : ''}`
      : !normalSource
        ? 'Normal unavailable: no single comparable source.'
        : normalState.key !== normalKey || normalState.loading
          ? 'Reading comparable hours…'
          : normalState.error
            ? 'Normal range unavailable.'
            : `Normal requires 7 comparable days${normal?.hours.length ? `; ${comparableDays(normal.hours.map((h) => h.days))} available` : ''}.`,
  );
  let pending = $derived(!error && (loading || history === null || border?.flow_status === 'pending'));
  const signed = (value: number | null) =>
    value === null ? 'Unavailable' : (value > 0 ? '+' : '') + formatValue(value);
  const mw = (value: number | null | undefined) =>
    value == null ? 'Unavailable' : formatValue(value) + ' MW';
  let direction = $derived(
    measures.flow
      ? measures.flow.mw > 0
        ? `${a} → ${b}`
        : measures.flow.mw < 0
          ? `${b} → ${a}`
          : 'No net physical flow'
      : 'Direction unavailable',
  );
  let kind = $derived(border?.capacity_kind ? capacityName[border.capacity_kind] : null);
</script>

<MapDetailPanel variant="link-panel" label={`${a} ↔ ${b} connection details`} title={`${a} ↔ ${b}`} {onClose}>
  <p class="subtitle">
    Physical interconnection · {when === null ? 'latest readings' : formatInstant(iso(when))}
  </p>
  {#if error}<p class="notice warn" role="status">
      {error}{#if frame}
        · Showing earlier reported values.{/if}
    </p>{/if}
  {#if border?.flow_status === 'stale'}<p class="warn notice">
      {when === null ? note('stale') : 'Last source refresh failed.'}
    </p>{/if}
  <section class="history" aria-label="Physical flow history">
    <div class="section-head">
      <h3>Physical flow history</h3>
      <span class="range">24 h · MW</span>
    </div>
    <p class="convention">Positive {a} → {b} · Negative {b} → {a}</p>
    {#if history?.length}
      <SeriesChart
        readings={history}
        from={iso(from)}
        to={iso(end)}
        reference={iso(end)}
        referenceLabel={when === null ? 'Now' : 'Shown'}
        ink={theme}
        height={180}
        zeroLine
        {normalBands}
        {provider}
        name="Flow"
        unit="MW (signed)"
        periodLabel="Interval"
      >
        {#snippet between()}
          <p class="notice normal-caption" role="status">
            {#if normalBands.length}<span class="normal-key" aria-hidden="true"></span>{/if}{normalCaption}
          </p>
          <p class="notice">Measured intervals. Gaps are unknown, not zero.</p>
        {/snippet}
      </SeriesChart>
      {#if normalBands.length}
        <details class="normal-values">
          <summary>Normal percentiles by hour</summary>
          <table>
            <caption>Signed MW · comparable complete hours</caption>
            <thead>
              <tr>
                <th scope="col">Hour</th><th scope="col">Middle 50%</th><th scope="col">Median</th><th
                  scope="col"
                >
                  Outer 5–95%
                </th>
              </tr>
            </thead>
            <tbody>
              {#each normalBands as band (band.start)}
                <tr>
                  <th scope="row">
                    {formatInstant(band.start)}<small>
                      {band.days} days{band.confidence === 'preliminary' ? ' · preliminary' : ''}
                    </small>
                  </th>
                  <td>
                    {band.q25 === undefined || band.q75 === undefined
                      ? '—'
                      : `${formatValue(band.q25)} to ${formatValue(band.q75)}`}
                  </td>
                  <td>{formatValue(band.normal)}</td>
                  <td>{formatValue(band.low)} to {formatValue(band.high)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </details>
      {/if}
    {:else if pending}
      <p class="empty" role="status">Reading connection history…</p>
    {:else}
      <p class="empty">No measured flow intervals available in this 24-hour window.</p>
    {/if}
  </section>

  <section class="reading" aria-label={when === null ? 'Latest measured flow' : 'Flow at shown time'}>
    <h3>{when === null ? 'Latest measured flow' : 'Flow at shown time'}</h3>
    {#if measures.flow}
      <div class="reading-line">
        <strong>{signed(measures.flow.mw)} <small>MW</small></strong><span>{direction}</span>
      </div>
      <p class="notice">
        {formatInstant(measures.flow.at)} · {provider(measures.flow.source ?? ENTSOE)}{preliminaryFlow(
          measures.flow.source,
        )
          ? ' · Preliminary'
          : ''}
      </p>
    {:else}
      <p class="empty">{pending ? 'Reading flow…' : 'Physical flow unavailable for this time.'}</p>
    {/if}
    {#if kind}<p class="notice">{kind} at the flow timestamp</p>{/if}
    {#if measures.maximum !== null}
      {#if measures.share !== null}
        <p class="capacity-line"><strong>{measures.share} % of {mw(measures.maximum)}</strong></p>
        <CapacityFillBar share={measures.share} element="div" decorative />
      {:else}
        <p class="capacity-line">
          <strong>{mw(measures.maximum)}</strong>{measures.tradeLimit
            ? ' · limits trade, not physical flow'
            : ' · share unavailable'}
        </p>
      {/if}
    {:else}<p class="notice">
        Capacity in the measured direction unavailable{measures.flow?.mw === 0 ? ' (no flow direction)' : ''}.
      </p>{/if}
  </section>

  <section class="market" aria-label="Market signals at the flow timestamp">
    <h3>Market signals</h3>
    <dl>
      <div>
        <dt>Price spread</dt>
        <dd>{signed(measures.spread)}{measures.spread !== null ? ' €/MWh' : ''}</dd>
      </div>
      <div>
        <dt>Estimated flow value</dt>
        <dd>{signed(measures.value)}{measures.value !== null ? ' €/h' : ''}</dd>
      </div>
    </dl>
    <p class="notice">
      Receiving minus sending price at the flow timestamp, multiplied by measured MW for the estimated value.
      Excludes losses and trading costs.
    </p>
  </section>

  <section class="capacity" aria-label="Directional capacity">
    <h3>Directional capacity</h3>
    {#if kind}<p class="notice">
        {kind}{#if measures.directional}
          · applicable {formatInstant(measures.directional.at)}{/if}
      </p>{/if}
    <dl>
      <div>
        <dt>{a} → {b}</dt>
        <dd>{mw(measures.directional?.a_to_b)}</dd>
      </div>
      <div>
        <dt>{b} → {a}</dt>
        <dd>{mw(measures.directional?.b_to_a)}</dd>
      </div>
    </dl>
    <p class="notice">
      Flow-based maximum is what one connection could carry on its own, not a fixed physical limit. These
      values cannot all be reached at once and must not be added. NTC and offered day-ahead capacity describe
      trade; physical flow can exceed them.
    </p>
  </section>
  {#if normalCredit}<p class="notice">
      Normal flow source: <SourceCredit credit={normalCredit} short />
    </p>{/if}
  {#if when !== null}<small>{HISTORY_REVISION_NOTE}</small>{/if}
</MapDetailPanel>

<style>
  .subtitle {
    font-size: 12px;
    color: var(--muted);
    margin: 0 0 12px;
  }
  section {
    border-top: 1px solid var(--line);
    padding: 10px 0 0;
    margin-top: 12px;
  }
  h3 {
    margin: 0 0 4px;
    font-size: 13px;
    font-weight: 650;
  }
  .section-head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 8px;
  }
  .range,
  .convention {
    color: var(--muted);
    font-size: 11px;
  }
  .convention {
    margin: 0 0 4px;
  }
  .notice {
    margin: 4px 0 0;
    color: var(--muted);
    font-size: 11px;
    line-height: 1.45;
  }
  .normal-caption {
    min-height: 2.9em;
  }
  .normal-key {
    display: inline-block;
    width: 12px;
    height: 8px;
    margin-right: 4px;
    background: color-mix(in srgb, var(--muted) 28%, transparent);
    border-bottom: 1px dashed var(--muted);
  }
  .normal-values {
    font-size: 11px;
    color: var(--muted);
    margin: 4px 0;
  }
  .normal-values summary {
    cursor: pointer;
    min-height: 28px;
    display: list-item;
    align-content: center;
  }
  .normal-values table {
    width: 100%;
    table-layout: fixed;
    border-collapse: collapse;
    font-variant-numeric: tabular-nums;
  }
  .normal-values caption {
    text-align: left;
  }
  .normal-values th,
  .normal-values td {
    padding: 4px 2px;
    border-bottom: 1px solid var(--line);
    text-align: right;
    overflow-wrap: anywhere;
  }
  .normal-values tr > :first-child {
    text-align: left;
  }
  .normal-values small {
    display: block;
    font-size: inherit;
    font-weight: normal;
  }
  .warn {
    color: var(--map-warn);
  }
  .empty {
    color: var(--muted);
    font-size: 12px;
    margin: 10px 0;
  }
  .reading-line {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 6px 12px;
    font-variant-numeric: tabular-nums;
  }
  .reading-line strong {
    font-size: 30px;
    line-height: 1.2;
  }
  .reading-line small {
    font-size: 14px;
    color: var(--muted);
  }
  .reading-line span {
    font-size: 13px;
  }
  .capacity-line {
    font-size: 12px;
    margin: 4px 0;
    font-variant-numeric: tabular-nums;
  }
  dl {
    margin: 4px 0;
  }
  dl > div {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 8px;
    padding: 4px 0;
    border-top: 1px solid var(--line);
  }
  dt {
    color: var(--muted);
    font-size: 12px;
  }
  dd {
    margin: 0;
    text-align: right;
    font-size: 13px;
    font-weight: 650;
    font-variant-numeric: tabular-nums;
  }
</style>
