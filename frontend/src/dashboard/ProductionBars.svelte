<script lang="ts">
  import type { Production, Usual, ZoneHistory } from '../api/generated/types.gen';
  import { formatInstant, formatTime, formatValue } from './model';
  import { fromNed, latestMix, listed } from './live-power';
  import NedCredit from './NedCredit.svelte';
  import type { MixRow } from './live-power';
  import { historicalMix } from './history-model';
  import { comparableDays, preliminary } from './normal-range';
  import type { NormalStatus } from './live-data.svelte';
  let {
    production,
    usual,
    normalStatus = 'idle',
    error,
    historical = null,
    deferNed = false,
    retained = false,
  }: {
    production: Production | null;
    usual: Usual | null;
    normalStatus?: NormalStatus;
    error: string;
    deferNed?: boolean;
    retained?: boolean;
    historical?: { at: number; frame: ZoneHistory | null; message: string; pending: boolean } | null;
  } = $props();
  let pastMix = $derived(historical?.frame ? historicalMix(historical.frame) : null);
  let mix = $derived(historical ? pastMix : production ? latestMix(production, usual) : null);
  // More than the usual delay of an hour or two.
  let behind = $derived(
    !historical &&
      production?.generation_status === 'ok' &&
      !!mix?.at &&
      Date.now() - Date.parse(mix.at) > 3 * 3_600_000,
  );
  let ranges = $derived(mix ? [...mix.rows, ...mix.silent].flatMap((r) => (r.usual ? [r.usual] : [])) : []);
  // Retained historical/live frames already have a labelled loading overlay;
  // never suggest that their earlier values belong to the requested instant.
  let provisionalRanges = $derived(ranges.filter(preliminary));
  let establishedRanges = $derived(ranges.filter((r) => !preliminary(r)));
  let pending = $derived(historical ? historical.pending : normalStatus === 'loading');
  let waiting = $derived(!retained && pending);
  let notice = $derived(
    historical
      ? pending
        ? 'Reading stored production history…'
        : ''
      : pending
        ? usual?.reading
          ? 'Reading earlier years and recent days to show what is normal…'
          : 'Reading normal production data…'
        : normalStatus === 'error'
          ? ranges.length
            ? 'Normal refresh unavailable; showing the previous comparison.'
            : 'Normal production data unavailable.'
          : normalStatus === 'ready' && !ranges.length && !!(mix?.rows.length || mix?.silent.length)
            ? 'No comparable normal production data yet (needs 7 complete days).'
            : '',
  );
  // The normal level of a type that produces little now must fit too.
  let largest = $derived(
    Math.max(1, ...(mix?.rows ?? []).map((r) => r.mw ?? 0), ...ranges.map((u) => u.normal)),
  );
  const place = (mw: number) => `${(Math.max(0, mw) / largest) * 100}%`;
  const whole = (mw: number) => formatValue(Math.round(mw));
  const explain = (u: MixRow['usual']) =>
    u
      ? `${preliminary(u) ? 'Preliminary normal' : 'Normal'} for the hour: ${whole(u.normal)} MW, usually ${whole(u.low)} to ${whole(u.high)}${u.days === undefined ? '' : ` · ${u.days} comparable days`}`
      : undefined;
</script>

<div class="head production-head">
  <h3>
    {historical ? 'Production then' : 'Production now'}<span
      class={['normal-indicator', waiting && 'waiting']}
      aria-hidden="true"
      title={waiting ? notice : undefined}
    ></span>
  </h3>
  <span class="sr-only" role="status">
    {retained ? '' : notice}
  </span>{#if mix?.rows.length && mix.total !== null}<span>
      {whole(mix.total)} MW{pastMix?.incomplete || mix.rows.some((r) => r.missing.length)
        ? ', incomplete'
        : ''}
    </span>{/if}
</div>
{#if mix && (mix.rows.length || mix.silent.length)}
  <ul class="production-bars">
    {#each mix.rows as row (row.type)}
      {const normalText = $derived(explain(row.usual))}
      {const historicalText = $derived(
        'normalContext' in row
          ? [
              normalText && row.normalContext
                ? `${normalText} · ${row.normalContext}`
                : row.normalUnavailable,
              row.source?.attribution,
            ]
              .filter(Boolean)
              .join(' · ')
          : normalText,
      )}
      <li title={historicalText || undefined}>
        <span class="name">
          {row.name}{#if row.apart}<small>
              at {Date.now() - Date.parse(row.at) > 12 * 3_600_000
                ? formatInstant(row.at)
                : formatTime(row.at)}
            </small>{/if}
        </span>
        <span class="track">
          {#if row.mw !== null}<i
              class={[row.level, row.missing.length && 'partial']}
              style:width={place(row.mw)}
            ></i>{/if}{#if row.usual}<b
              class={preliminary(row.usual) ? 'preliminary' : ''}
              style:left={place(row.usual.normal)}
            ></b>{/if}
        </span>
        <strong class={row.level}>
          {#if row.level}<span aria-hidden="true">{row.level === 'above' ? '▲' : '▼'}</span><span
              class="sr-only"
            >
              {row.level} normal,
            </span>{/if}
          {row.mw === null ? '—' : whole(row.mw)}
        </strong>{#if row.usual}<span class="sr-only">
            {'normalContext' in row && row.normalContext
              ? `${normalText} · ${row.normalContext}`
              : normalText}
          </span>{/if}
        {#if row.mw === null}<small class="silent">
            {row.missing.length ? listed(row.missing) : 'Not reported for this hour.'}
          </small>
        {:else if row.missing.length}<small class="silent">
            Incomplete, without {listed(row.missing)}
          </small>{/if}
        {#if 'estimated' in row && row.mw !== null && row.estimated}<small class="silent">
            Estimated / provisional
          </small>{/if}
        {#if 'normalUnavailable' in row && row.mw !== null && row.normalUnavailable && !historical?.frame?.usual.unavailable}<small
            class="silent"
            title={row.normalUnavailable}
          >
            Normal unavailable
          </small>{/if}
        {#if 'source' in row && row.source}<span class="sr-only">Source: {row.source.attribution}</span>{/if}
      </li>
    {/each}
    {#each mix.silent as row (row.type)}
      <li title={explain(row.usual)}>
        <span class="name">{row.name}</span>
        <span class="track">
          {#if row.usual}<b
              class={preliminary(row.usual) ? 'preliminary' : ''}
              style:left={place(row.usual.normal)}
            ></b>{/if}
        </span><strong>—</strong>
        <small class="silent">Not reported since {formatInstant(row.since)}</small>
      </li>
    {/each}
  </ul>
  {#if ranges.length}
    <p class="key">
      {#if establishedRanges.length}<span>
          <b></b> Normal for the hour{comparableDays(establishedRanges.map((r) => r.days))
            ? ` · ${comparableDays(establishedRanges.map((r) => r.days))}`
            : ''}
        </span><span class="above">▲ above</span><span class="below">▼ below normal</span>{/if}
      {#if provisionalRanges.length}<span>
          <b class="preliminary"></b> Preliminary normal · {comparableDays(
            provisionalRanges.map((r) => r.days),
          )}
        </span>{/if}
    </p>
    <p>
      The median and 5th–95th percentiles use the same local hour
      {historical
        ? 'on up to 22 days on either side of the selected date, using completed measurements only'
        : 'on the preceding 45 days'}
      and around the same date in the previous three years. 7–29 comparable days are preliminary; above/below markers
      require at least 30.
    </p>
  {:else if historical?.frame?.usual.unavailable}<p>{historical.frame.usual.unavailable}</p>
  {:else if !historical && notice}<p class="normal-notice">{notice}</p>{/if}
  {#if !historical && ranges.length && normalStatus === 'error'}<p class="normal-notice">{notice}</p>{/if}
  {#if historical}<p>
      Completed hour from {formatInstant(mix.at!)}. Normal uses the latest stored readings including later
      imports and revisions.
    </p>
  {:else}
    {#if behind}<p class="behind">The source is late: most values are from {formatInstant(mix.at!)}.</p>{/if}
    <p>
      {production?.generation_name}{mix.at && !behind
        ? `, from ${formatInstant(mix.at)}`
        : ''}{production?.generation_status === 'stale'
        ? '. Last refresh failed; showing earlier values.'
        : production?.generation_status === 'pending'
          ? '. Awaiting a reading.'
          : ''}
    </p>
    {#if production?.generation_note}<p>{production.generation_note}</p>{/if}
    {#if !deferNed && production && fromNed(production.sources)}<NedCredit />{/if}
  {/if}
{:else}
  {#if historical}<p>{historical.message || 'No stored production values for this completed hour.'}</p>
  {:else}<p>
      {error ||
        (production?.generation_status === 'pending'
          ? 'Awaiting the first production reading…'
          : production
            ? 'No production values for this zone.'
            : 'Reading production…')}
    </p>{/if}
{/if}

<style>
  .head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    margin: 12px 0 4px;
  }
  h3 {
    display: flex;
    align-items: center;
    font-size: 13px;
    margin: 0;
  }
  .head span,
  p {
    font-size: 11px;
    color: var(--muted);
    margin: 4px 0 0;
  }
  /* Reserve the same tiny slot in every state, without shifting the heading.
     The graph keeps its existing scale for actual and available normal values. */
  .head .normal-indicator {
    display: inline-block;
    flex: none;
    width: 11px;
    height: 11px;
    margin: 0 0 0 5px;
    box-sizing: border-box;
    border: 1.5px solid transparent;
    border-radius: 50%;
  }
  .head .normal-indicator.waiting {
    border-color: currentColor;
    border-inline-end-color: transparent;
    animation: normal-spin 0.9s linear infinite;
  }
  @keyframes normal-spin {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .head .normal-indicator.waiting {
      animation: none;
      border-style: dotted;
    }
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li {
    display: grid;
    grid-template-columns: 90px minmax(0, 1fr) 60px;
    gap: 0 8px;
    align-items: center;
    font-size: 12px;
    padding: 2px 0;
  }
  small {
    font-size: 11px;
    color: var(--muted);
  }
  .name small {
    display: block;
  }
  .behind {
    color: var(--map-warn);
  }
  .silent {
    grid-column: 2 / -1;
  }
  .track {
    position: relative;
    height: 8px;
    border-radius: 4px;
    background: var(--track);
  }
  i {
    display: block;
    height: 8px;
    border-radius: 4px;
    background: var(--accent);
  }
  i.above {
    background: var(--above);
  }
  /* Striped: there is more than the bar shows. */
  i.partial {
    background: repeating-linear-gradient(135deg, var(--accent) 0 4px, transparent 4px 7px);
  }
  i.below {
    background: var(--below);
  }
  /* The normal level, set off from the bar on both sides. */
  .track b {
    position: absolute;
    top: -3px;
    width: 2px;
    height: 14px;
    margin-left: -1px;
    background: var(--normal);
    box-shadow: 0 0 0 1px var(--card);
  }
  strong {
    text-align: right;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  strong > span {
    font-size: 9px;
  }
  .above {
    color: var(--above);
  }
  .below {
    color: var(--below);
  }
  .key {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 12px;
    margin-top: 8px;
  }
  .track b.preliminary,
  .key b.preliminary {
    background: repeating-linear-gradient(to bottom, var(--normal) 0 2px, transparent 2px 4px);
  }
  .key b {
    display: inline-block;
    width: 2px;
    height: 11px;
    margin-right: 4px;
    vertical-align: -1px;
    background: var(--normal);
  }
</style>
