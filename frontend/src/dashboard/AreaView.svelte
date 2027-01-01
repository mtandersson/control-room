<script lang="ts">
  import GradientLegend from './GradientLegend.svelte';
  import ZoneSelect from './ZoneSelect.svelte';
  import ScrollRegion from './ScrollRegion.svelte';
  import ConnectionTable from './ConnectionTable.svelte';
  import NetLine from './NetLine.svelte';
  import SeriesChart from './SeriesChart.svelte';
  import ProductionBars from './ProductionBars.svelte';
  import ZoneBalance from './ZoneBalance.svelte';
  import HistoricalZoneDetails from './HistoricalZoneDetails.svelte';
  import HistoricalCredits from './HistoricalCredits.svelte';
  import HistoricalFrequencyChip from './HistoricalFrequencyChip.svelte';
  import FrequencyChip from './FrequencyChip.svelte';
  import AreaPriceNavigator from './AreaPriceNavigator.svelte';
  import type { PriceScale } from './price-scale';
  import { gridArea } from './price-scale';
  import type { Theme } from './theme';
  import { formatInstant, formatValue, iso } from './model';
  import { ENTSOE, orderedBorders } from './europe-model';
  import { at, latest, spotValuePerHour, geometryZone } from './live-model';
  import { note, provider, readings, rounded } from './live-text';
  import { readingAt, HOUR } from './area-chart';
  import type { PriceChartPoint } from '../api/generated/types.gen';
  import { getPriceChart } from '../api/generated/sdk.gen';
  import { dashboardData, reasonOf } from '../api/client';
  import { QUARTER } from './model';
  import type { LiveData } from './live-data.svelte';
  import type { AreaChartState } from './time-route';
  let {
    data,
    scale,
    theme,
    onSelect,
    chartState,
    onChartChange,
    onTimeChange,
    onNow,
  }: {
    data: LiveData;
    scale: PriceScale;
    theme: Theme;
    onSelect: (id: string) => void;
    chartState: AreaChartState;
    onChartChange: (state: AreaChartState) => void;
    onTimeChange: (at: number) => void;
    onNow: () => void;
  } = $props();
  let historical = $derived(data.when !== null);
  let future = $derived(data.future !== null);
  let selectedAt = $derived(data.future ?? data.when);
  let completedHour = $derived(data.when === null ? null : Math.floor(data.when / HOUR) * HOUR);
  let place = $derived(
    historical ? (data.historicalFrame?.zones.find((z) => z.id === data.zoneId) ?? null) : data.place,
  );
  let chosenFuture = $state.raw<{ zone: string; point: PriceChartPoint } | null>(null);
  let knownFuture = $derived(
    future
      ? (readingAt(data.series, data.future!) ??
          (chosenFuture?.zone === data.zoneId &&
          chosenFuture.point.sample_at &&
          Date.parse(chosenFuture.point.sample_at) === data.future
            ? chosenFuture.point
            : null))
      : null,
  );
  let futureAnswer = $state.raw<{
    zone: string;
    at: number;
    point: PriceChartPoint | null;
    error: string;
  } | null>(null);
  let futureCurrent = $derived(
    futureAnswer?.zone === data.zoneId && futureAnswer.at === data.future ? futureAnswer : null,
  );
  let futurePrice = $derived(knownFuture ?? futureCurrent?.point ?? null);
  // A coarse bucket may have its first actual sample in the future when the
  // earlier part is absent. Never substitute its mean for that published price.
  // Use one bounded, stored-only native query if the live/selected bar lacks it.
  $effect(() => {
    const instant = data.future,
      zone = data.zoneId,
      known = knownFuture;
    if (instant === null || known) return;
    const request = new AbortController();
    const from = iso(instant),
      to = iso(instant + QUARTER);
    void dashboardData(request.signal, (signal) => getPriceChart({ query: { zone, from, to }, signal }))
      .then((answer) => {
        if (request.signal.aborted) return;
        if (
          answer.zone !== zone ||
          Date.parse(answer.from) !== instant ||
          Date.parse(answer.to) !== instant + QUARTER ||
          answer.resolution !== 'interval'
        )
          throw Error('Published price does not match the selected time.');
        const point = readingAt(answer.points, instant);
        futureAnswer = { zone, at: instant, point: point?.value != null ? point : null, error: '' };
      })
      .catch((error) => {
        if (!request.signal.aborted)
          futureAnswer = { zone, at: instant, point: null, error: reasonOf(error) };
      });
    return () => request.abort();
  });
  function selectTime(instant: number, actual: PriceChartPoint | null) {
    if (data.future !== instant) futureAnswer = null;
    chosenFuture = instant > data.now && actual ? { zone: data.zoneId, point: actual } : null;
    onTimeChange(instant);
  }
  let price = $derived(
    future
      ? futurePrice
      : historical && data.when !== null
        ? place?.price && readingAt([place.price], data.when)
          ? place.price
          : null
        : (place?.price ?? null),
  );
  let links = $derived(
    historical ? orderedBorders(data.historicalFrame?.borders ?? [], data.zoneId) : data.connections,
  );
  const zoneNames = ['SE1', 'SE2', 'SE3', 'SE4'];
</script>

<aside id="zone-details" class="panel inspector" aria-label="Selected zone details">
  <div class="section-header">
    <h2>{data.zoneLabel}</h2>
    <ZoneSelect
      anchors={data.anchors}
      value={data.zoneId}
      label="Select bidding zone"
      {onSelect}
      maxWidth="75%"
      minWidth="0"
    />
  </div>
  <div
    class={['selected-time', selectedAt === null && 'current-time']}
    role="status"
    data-at={selectedAt === null ? undefined : iso(selectedAt)}
  >
    <strong>
      {selectedAt === null
        ? `Live now · ${formatInstant(iso(data.now))}`
        : `${future ? 'Future delivery' : 'Selected time'} · ${formatInstant(iso(selectedAt))}`}
    </strong>
  </div>
  {#if historical}<p class="notice revision-note">
      Stored history uses the latest retained revisions, not what was known at the time.
    </p>{/if}
  {#if !place && !future && !historical}
    <p class="notice">{data.europeError || 'Loading observations…'}</p>
  {:else}
    {#if !historical && !future && data.europeError && data.europe}<p role="alert" class="error">
        {data.europeError} Showing values fetched {formatInstant(data.europe.generated_at)}.
      </p>{/if}
    {#if price}
      <div class="chart-head"><div><strong>{formatValue(price.value)}</strong> €/MWh</div></div>
      <p class="notice price-note">
        {future
          ? `Published price for future delivery${futurePrice?.source ? ' · ' + provider(futurePrice.source) : ''}`
          : (place?.note ?? provider(place?.source ?? ENTSOE))} · {formatInstant(price.start)}
        {historical || future || place?.status === 'none' || !place ? '' : note(place.status)}
      </p>
    {:else}
      <div class="chart-head"><div><strong>—</strong> €/MWh</div></div>
      <p class="notice price-note">
        {future
          ? futureCurrent?.error ||
            (!futureCurrent ? 'Reading the published price…' : 'No published price for this delivery time.')
          : historical
            ? data.loading
              ? 'Reading selected price…'
              : data.pastError || 'No price for this selected time.'
            : place?.status === 'pending'
              ? 'Price not read yet.'
              : 'No current price for this zone.'}
      </p>
    {/if}
  {/if}
  <GradientLegend variant="area" stops={scale.stops} label="Price colour gradient, €/MWh" />
  <AreaPriceNavigator
    zone={data.zoneId}
    now={data.now}
    {selectedAt}
    colorFor={scale.color}
    {theme}
    onSelect={selectTime}
    onNow={() => {
      chosenFuture = null;
      futureAnswer = null;
      onNow();
    }}
    {chartState}
    {onChartChange}
    liveReadings={data.series}
    liveReady={data.europe?.series_zone === data.zoneId}
    liveError={data.europeError}
    historical={historical || future}
  >
    {#snippet afterChart(priceCredits)}
      {#if future}
        <p class="notice future-note">
          Only published prices are available for this future delivery. Physical readings and capacity use are
          unavailable for this future time.
        </p>
      {:else if historical}
        <h3 id="area-flows-title">Physical flows and transfer capacity at selected time</h3>
        {#if data.historicalFrame}
          {#if links.length}<div class="area-flows" aria-labelledby="area-flows-title" role="region">
              <ConnectionTable sortable historical borders={links} generatedAt={iso(data.when!)} />
            </div>
          {:else}<p class="notice">No connections for this selected time.</p>{/if}
          <NetLine {data} />
        {:else}<p class="notice" role={data.loading ? 'status' : 'alert'}>
            {data.loading
              ? 'Reading selected connections…'
              : data.pastError || 'Connections unavailable at this time.'}
          </p>{/if}
        <HistoricalFrequencyChip frame={data.historicalFrame} at={data.when!} area={gridArea(data.zoneId)} />
      {:else if place}
        {#if data.swedish && latest(data.swedish.load)}
          <p class="notice">
            Consumption · {rounded(latest(data.swedish.load)?.value)} MW · {formatInstant(
              latest(data.swedish.load)!.start,
            )}
            {note(data.swedish.load.status)}
          </p>
        {/if}
        <h3 id="area-flows-title">Physical flows and transfer capacity</h3>
        {#if data.europe && links.length}
          <div class="area-flows" aria-labelledby="area-flows-title" role="region">
            <ConnectionTable sortable borders={links} generatedAt={data.europe.generated_at} />
          </div>
        {:else}<p class="notice">No connections for this zone.</p>{/if}
        <NetLine {data} />
      {/if}
      {#if !historical && !future}<FrequencyChip
          frequency={data.frequency}
          failed={data.frequencyFailed}
          area={gridArea(data.zoneId)}
          detail
        />{/if}
      {#if priceCredits.length}<div class="source-footer" aria-label="Area price sources">
          <HistoricalCredits label="Price chart sources" sources={priceCredits} />
        </div>{/if}
    {/snippet}
  </AreaPriceNavigator>
</aside>
{#if historical && completedHour !== null}
  <section class="panel area-history" aria-label="Stored readings for the selected area">
    <h2>Completed-hour readings</h2>
    <p class="notice">
      Balance, production and consumption use the last fully completed hour ending {formatInstant(
        iso(completedHour),
      )}, not an incomplete delivery interval.
    </p>
    <HistoricalZoneDetails zone={data.zoneId} at={completedHour} {theme} expanded />
  </section>
  <section class="panel" aria-labelledby="zones-title">
    <h2 id="zones-title">Zones · selected time</h2>
    <ScrollRegion>
      <table class="live-table">
        <thead>
          <tr>
            <th>Zone</th><th>Price at selected time<small>EUR/MWh</small></th><th>
              Consumption<small>MW</small>
            </th><th>Spot value of that load<small>EUR per hour</small></th>
          </tr>
        </thead>
        <tbody>
          {#each zoneNames as id}
            {const other = $derived(data.historicalFrame?.zones.find((z) => z.id === geometryZone(id)))}
            <tr>
              <th scope="row">
                <button
                  type="button"
                  class="plain-link"
                  aria-pressed={data.zone === id}
                  onclick={() => onSelect(id)}
                >
                  {id}
                </button>
              </th>
              <td>
                {formatValue(other?.price && readingAt([other.price], data.when!) ? other.price.value : null)}
              </td><td>—</td><td>—</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </ScrollRegion>
    <p class="notice">
      Consumption and its spot value are not read for every zone at historical times. The chosen area’s stored
      consumption is in its completed-hour readings.
    </p>
  </section>
{:else if !future}
  <section class="panel">
    <ZoneBalance
      now={data.now}
      flowStale={data.connections.some((b) => b.flow_status === 'stale')}
      zone={data.zoneId}
      production={data.production}
      usual={data.usual}
      flows={data.flowSeries}
      error={data.productionError || data.europeError}
    />
  </section>
  <section class="panel">
    <ProductionBars
      production={data.production}
      usual={data.usual}
      normalStatus={data.normalStatus}
      error={data.productionError}
    />
  </section>
  {#if data.snapshot && data.swedish}
    <div class="live-charts">
      <section class="panel">
        <h2>{data.zoneLabel} consumption since yesterday · MW</h2>
        {#if data.swedish.load.points.length}<SeriesChart
            name="Consumption"
            unit="MW"
            readings={readings(data.swedish.load, 'MW')}
            from={data.swedish.load.points[0].start}
            to={data.swedish.load.points.at(-1)!.end}
            reference={new Date(data.now).toISOString()}
            referenceLabel="Now"
            ink={theme}
            {provider}
          />{:else}<p class="notice">No consumption values.</p>{/if}
      </section>
    </div>
    <section class="panel" aria-labelledby="zones-title">
      <h2 id="zones-title">Zones</h2>
      <ScrollRegion>
        <table class="live-table">
          <thead>
            <tr>
              <th>Zone</th><th>Price now<small>EUR/MWh</small></th><th>Consumption<small>MW</small></th><th>
                Spot value of that load<small>EUR per hour</small>
              </th>
            </tr>
          </thead>
          <tbody>
            {#each data.snapshot.zones as z (z.id)}
              <tr>
                <th scope="row">
                  <button
                    type="button"
                    class="plain-link"
                    aria-pressed={data.zone === z.id}
                    onclick={() => onSelect(z.id)}
                  >
                    {z.id}
                  </button>
                </th>
                <td>
                  {formatValue(at(z.price, data.now)?.value)}<small>
                    {note(z.price.status) ||
                      (at(z.price, data.now)
                        ? provider(at(z.price, data.now)!.source ?? z.price.source)
                        : '')}
                  </small>
                </td>
                <td>
                  {rounded(latest(z.load)?.value)}<small>
                    {note(z.load.status)}
                    {latest(z.load) ? `at ${formatInstant(latest(z.load)!.start)}` : ''}
                  </small>
                </td>
                <td>{rounded(spotValuePerHour(z.price, z.load))}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </ScrollRegion>
      <p class="notice">
        Spot value is wholesale price times consumption in the same quarter. It is not a household cost:
        taxes, grid fees and supplier margins are not included. Consumption is shown up to the last whole
        hour, because the source first gives newer quarters incomplete.
      </p>
    </section>
  {/if}
{/if}

<style>
  .inspector {
    margin: 14px 0;
  }
  .source-footer {
    border-top: 1px solid var(--line);
    margin-top: 8px;
    padding-top: 6px;
  }
  section {
    margin-bottom: 14px;
  }
  .selected-time {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px 8px;
    padding: 5px 8px;
    border: 1px solid var(--map-warn);
    border-radius: 8px;
    margin-bottom: 8px;
    color: var(--map-warn);
    min-height: 34px;
  }
  .selected-time.current-time {
    border-color: var(--line);
    color: var(--muted);
  }
  @media (max-width: 680px) {
    .section-header {
      flex-wrap: nowrap;
      margin-bottom: 6px;
      gap: 6px;
    }
    .section-header h2 {
      font-size: 16px;
      min-width: 0;
    }
    .section-header :global(select) {
      max-width: 58% !important;
      min-height: 44px;
    }
    .selected-time {
      font-size: 12px;
      min-height: 30px;
      padding: 4px 7px;
      margin-bottom: 4px;
    }
  }
  .future-note {
    border: 1px solid var(--line);
    padding: 10px;
    border-radius: 8px;
  }
  .live-charts {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(420px, 100%), 1fr));
    gap: 14px;
  }
</style>
