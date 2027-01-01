<script lang="ts">
  import CapacityFillBar from './CapacityFillBar.svelte';
  import GradientLegend from './GradientLegend.svelte';
  import type { Frequency, LiveSnapshot } from '../api/generated/types.gen';
  import { onMount } from 'svelte';
  import FrequencyChip from './FrequencyChip.svelte';
  import { dayStart, formatDay, formatTime, formatValue, iso } from './model';
  import type { MapSnapshot } from './model';
  import { at, latest } from './live-model';
  import { loadLevel, shortZone } from './price-scale';
  import ScaleChoice from './ScaleChoice.svelte';
  import type { PriceScale, ScaleMode } from './price-scale';
  import type { Theme } from './theme';
  import { fullestConnections, isOld, priceBars } from './wall-model';
  let {
    snapshot,
    map,
    scale,
    theme,
    frequency,
    frequencyFailed,
    error,
    europeError,
    mapError,
    europeAt,
    scaleMode = $bindable(),
    onExit,
  }: {
    snapshot: LiveSnapshot | null;
    map: MapSnapshot;
    scale: PriceScale;
    theme: Theme;
    frequency: Frequency | null;
    frequencyFailed: boolean;
    scaleMode: ScaleMode;
    error: string;
    europeError: string;
    mapError: boolean;
    europeAt: string | null;
    onExit: () => void;
  } = $props();
  const WIDTH = 220,
    HEIGHT = 46;
  let clock = $state(Date.now());
  let from = $derived(dayStart(clock)),
    to = $derived(dayStart(clock, 1));
  let marker = $derived(((clock - from) / (to - from)) * WIDTH);
  let zones = $derived(
    (snapshot?.zones ?? []).map((z) => ({
      id: z.id,
      now: at(z.price, clock)?.value ?? null,
      load: latest(z.load),
      late: z.load.status !== 'ok',
      bars: priceBars(z.price.points, from, to, WIDTH, HEIGHT),
    })),
  );
  // The clock alone is no sign of life: say when anything behind it has stopped.
  const day = (instant: string) =>
    dayStart(Date.parse(instant)) === dayStart(clock) ? '' : `${formatDay(instant).replace(/ \d{4}$/, '')} `;
  const hour = (instant: string) => `${day(instant)}${formatTime(instant).split(' ')[0]}`;
  let problems = $derived.by(() => {
    const list: string[] = [];
    if (mapError) list.push('The map has no zones to show yet; retrying.');
    if (snapshot && (error || isOld(snapshot.generated_at, clock, 0.5)))
      list.push(`Swedish values are from ${hour(snapshot.generated_at)}.`);
    else if (error) list.push(error);
    if (europeAt && (europeError || isOld(europeAt, clock, 0.5)))
      list.push(`European values are from ${hour(europeAt)}.`);
    else if (europeError) list.push(`Europe: ${europeError}`);
    if (snapshot?.zones.some((z) => z.price.status !== 'ok'))
      list.push('Swedish prices could not be refreshed.');
    if (snapshot && snapshot.flow_status !== 'ok') list.push('Swedish flows could not be refreshed.');
    if (snapshot && snapshot.capacity_status !== 'ok') list.push('Nordic capacity could not be refreshed.');
    return list;
  });
  // Some countries always report late, so a few old arrows are a note, not an alarm.
  let drawn = $derived(map.borders.filter((b) => b.flow.value !== null));
  let aged = $derived(drawn.filter((b) => isOld(b.flow.start, clock)).length);
  let full = $derived(fullestConnections(map, problems.length ? 5 : 8));
  let measured = $derived(
    full
      .map((b) => b.flow.start)
      .filter(Boolean)
      .sort()[0],
  );
  onMount(() => {
    const timer = setInterval(() => (clock = Date.now()), 1000);
    return () => clearInterval(timer);
  });
</script>

<aside class="wall-panel" aria-label="Overview">
  <header>
    <time datetime={iso(clock)}>
      <strong>{formatTime(iso(clock)).split(' ')[0]}</strong><span>{formatDay(iso(clock))}</span>
    </time>
    <button type="button" class="exit" onclick={onExit}>Exit</button>
  </header>
  {#if problems.length}<div role="alert">
      {#each problems as problem (problem)}<p class="error">{problem}</p>{/each}
    </div>{/if}
  <section>
    <h2>Sweden <span>€/MWh now · today · use, MW</span></h2>
    <ul>
      {#each zones as z (z.id)}
        <li class="zone">
          <span class="id">{z.id}</span><strong class="price">
            {z.now === null ? '—' : Math.round(z.now)}
          </strong>
          <svg viewBox={`0 0 ${WIDTH} ${HEIGHT}`} preserveAspectRatio="none" aria-hidden="true">
            {#each z.bars as bar (bar.x)}<rect
                x={bar.x}
                y={bar.y}
                width={Math.max(0.5, bar.width - 0.4)}
                height={bar.height}
                fill={scale.color(bar.value)}
              />{/each}
            <line x1={marker} x2={marker} y1="0" y2={HEIGHT} />
          </svg>
          <span class="use">
            {#if z.load}{formatValue(Math.round(z.load.value))}<small
                class={{ old: z.late || isOld(z.load.start, clock) }}
              >
                {hour(z.load.start)}
              </small>{:else}—{/if}
          </span>
        </li>
      {:else}<li>{error ? 'No values.' : 'Fetching from the sources…'}</li>{/each}
    </ul>
  </section>
  <section>
    <h2>Fullest Nordic connections <span>MW · share</span></h2>
    <ul>
      {#each full as b (b.id)}
        <li class="link">
          <span>
            {shortZone(b.flow.value! > 0 ? b.a : b.b)} → {shortZone(b.flow.value! > 0 ? b.b : b.a)}
          </span><strong>{formatValue(Math.round(Math.abs(b.flow.value!)))}</strong>
          <CapacityFillBar share={b.capacity!.share!} />
          <b class={loadLevel(b.capacity!.share)}>{b.capacity!.share} %</b>
        </li>
      {:else}<li>No capacity known yet.</li>{/each}
    </ul>
    {#if measured}<p class={{ old: isOld(measured, clock) }}>Measured {hour(measured)} or later</p>{/if}
    {#if aged}<p class={{ old: aged > drawn.length / 2 }}>
        {aged} of {drawn.length} flows on the map are over 3 hours old
      </p>{/if}
  </section>
  <footer>
    <FrequencyChip {frequency} failed={frequencyFailed} area="NSA" footer />
    <GradientLegend variant="wall" stops={scale.stops} label="Price colour gradient, €/MWh" />
    <ScaleChoice prefix="Colours" mode={scaleMode} onchoose={(chosen) => (scaleMode = chosen)} />
    <p>
      Map colours: day-ahead price, €/MWh. Arrows: MW, gradually coloured by reported capacity share (70%
      warning, ≥90% high).
    </p>
  </footer>
</aside>

<style>
  .wall-panel {
    display: flex;
    flex-direction: column;
    gap: 14px;
    height: 100%;
    overflow: hidden;
    padding: 14px 16px;
    background: var(--card);
    border-left: 1px solid var(--line);
  }
  header,
  h2 {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 8px;
  }
  time {
    display: flex;
    align-items: baseline;
    gap: 10px;
  }
  time strong {
    font-size: 38px;
    line-height: 1;
    font-weight: 750;
    font-variant-numeric: tabular-nums;
  }
  time span,
  h2 span,
  p {
    font-size: 11px;
    font-weight: 400;
    color: var(--muted);
  }
  .exit {
    font-size: 11px;
    padding: 4px 9px;
    opacity: 0.55;
  }
  .exit:hover,
  .exit:focus-visible {
    opacity: 1;
  }
  h2 {
    font-size: 13px;
    margin: 0 0 4px;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li {
    display: grid;
    gap: 8px;
    align-items: center;
    border-top: 1px solid var(--line);
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }
  .zone {
    grid-template-columns: 30px 48px minmax(0, 1fr) 46px;
    padding: 5px 0;
  }
  .id {
    font-weight: 700;
  }
  .price {
    font-size: 24px;
    line-height: 1;
    text-align: right;
  }
  .use,
  .link strong,
  .link b {
    text-align: right;
  }
  svg {
    width: 100%;
    height: 46px;
  }
  line {
    stroke: currentColor;
    stroke-width: 1.2;
    vector-effect: non-scaling-stroke;
  }
  .link {
    grid-template-columns: 82px 44px minmax(0, 1fr) 46px;
    padding: 5px 0;
  }
  b.warn {
    color: var(--map-warn);
  }
  b.full {
    color: var(--map-full);
  }
  .error {
    font-size: 12px;
    color: var(--map-full);
    margin: 0;
  }
  .use small {
    display: block;
    font-size: 10px;
    color: var(--muted);
  }
  .use small.old,
  p.old {
    color: var(--map-warn);
  }
  footer {
    color: inherit;
    padding: 0;
    margin-top: auto;
    display: grid;
    gap: 8px;
  }
</style>
