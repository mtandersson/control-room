<script lang="ts">
  import { reasonOf } from '../api/client';
  import DataSelect from './DataSelect.svelte';
  import DataChart from './DataChart.svelte';
  import { historyPreview, HISTORY_PREVIEW_LIMIT } from './explorer-preview';
  import ScrollRegion from './ScrollRegion.svelte';
  import SortHeader from './SortHeader.svelte';
  import {
    csv,
    detail,
    measureLabel,
    place,
    readCatalog,
    readChart,
    readPage,
    readHistory,
    stamp,
    status,
    unique,
  } from './explorer';
  import type { Observation } from './explorer';
  import {
    chooseExplorerSeries,
    clearExplorerDay,
    includesExplorerFilter,
    latestRateDay,
    resetExplorerFilters,
    restoreExplorerFilters,
    type ExplorerFilters,
    type ExplorerSortKey,
  } from './explorer-filters';
  import type {
    Cursor,
    StoredSeries,
    StoredRequest,
    StoredHistoryRequest,
  } from '../api/generated/types.gen.ts';
  import type { Theme } from './theme';
  let { theme, filters = $bindable() }: { theme: Theme; filters: ExplorerFilters } = $props();
  const columns = [
    ['start', 'Interval · UTC'],
    ['area', 'Area'],
    ['source', 'Source'],
    ['variant', 'Variant'],
    ['value', 'Value'],
    ['unit', 'Unit'],
    ['status', 'Status'],
    ['written', 'Written · UTC'],
  ] as const;
  let catalog = $state.raw<StoredSeries[]>([]);
  let loading = $state(true),
    failed = $state(''),
    notice = $state('');
  let measures = $derived(unique(catalog.map((s) => s.measure)));
  let byId = $derived(new Map(catalog.map((s) => [s.id, s])));
  let units = $derived(unique(catalog.filter((s) => s.measure === filters.measure).map((s) => s.unit)));
  let options = $derived(catalog.filter((s) => s.measure === filters.measure));
  let chosen = $derived(
    options.filter(
      (s) =>
        (!filters.unit || s.unit === filters.unit) &&
        includesExplorerFilter(filters.areas, place(s)) &&
        includesExplorerFilter(filters.sources, s.source) &&
        includesExplorerFilter(filters.variants, s.variant),
    ),
  );
  let latestDay = $derived(latestRateDay(chosen));
  let latestById = $derived(new Map(catalog.map((s) => [s.id, latestRateDay([s])])));
  let chosenUnits = $derived(unique(chosen.map((s) => s.unit)));
  let unitLabel = $derived(filters.unit || (units.length === 1 ? units[0] : 'All units'));
  function selectLatest(day: string) {
    filters.day = day;
    filters.invalidDay = false;

    filters.start = '';
    filters.end = '';
  }
  let from = $derived(Date.parse(filters.day + 'T' + (filters.start || '00:00') + 'Z') / 1000);
  let to = $derived(
    filters.end
      ? Date.parse(filters.day + 'T' + filters.end + 'Z') / 1000
      : Date.parse(filters.day) / 1000 + 86400,
  );
  let refresh = $state(0);
  let range = $derived(
    !loading && chosen.length && from >= 0 && to > from ? { ids: chosen.map((s) => s.id), from, to } : null,
  );
  let dayRequest = $derived(
    range && {
      ...range,
      sort: filters.sort,
      desc: filters.desc,
      status: filters.quality || null,
      min: filters.low,
      max: filters.high,
      search: filters.search.trim(),
    },
  );
  type ExplorerRequest =
    { kind: 'day'; body: StoredRequest } | { kind: 'history'; body: StoredHistoryRequest };
  let request = $derived<ExplorerRequest | null>(
    dayRequest
      ? { kind: 'day', body: dayRequest }
      : !filters.day && !filters.invalidDay && !loading && chosen.length
        ? {
            kind: 'history',
            body: {
              ids: chosen.map((s) => s.id),
              desc: filters.desc,
              ...(filters.sort === 'start' ? {} : { sort: filters.sort }),
            },
          }
        : null,
  );
  function clearDay() {
    filters = clearExplorerDay(filters);
  }
  // Request identity includes Refresh, query controls and selected series IDs.
  // Never rely only on abort or an effect's scheduling to hide stale results.
  let pageKey = $derived(request ? JSON.stringify([refresh, request]) : '');
  let chartKey = $derived(range ? JSON.stringify([refresh, range]) : '');
  let resultKey = $state(''),
    summaryKey = $state('');
  let summary = $state.raw<Awaited<ReturnType<typeof readChart>>>(),
    chartError = $state('');
  let rows = $state.raw<Observation[]>([]),
    next = $state.raw<Cursor | null>(null);
  let visibleRows = $derived(pageKey && resultKey === pageKey ? rows : []);
  let visibleSummary = $derived(chartKey && summaryKey === chartKey ? summary : undefined);
  let preview = $derived(
    !filters.day && !filters.invalidDay && request?.kind === 'history'
      ? historyPreview(visibleRows, chosen)
      : null,
  );
  let busy = $state(false),
    error = $state(''),
    exportError = $state(''),
    exporting = $state(false);
  let scroller = $state<HTMLDivElement>(),
    dialog: HTMLDialogElement;
  let tableMaxHeight = $state('58vh');
  $effect(() => {
    const element = scroller;
    if (!element) return;
    const main = element.closest('main');
    const panel = element.closest('section');
    const explorer = element.closest('.explorer');
    if (!main || !panel || !explorer) return;
    let frame = 0;
    function measure() {
      frame = 0;
      const box = element!.getBoundingClientRect();
      // Work in document coordinates so scrolling the page does not expand
      // or shrink the table. Include the actual remaining controls/padding,
      // including mobile navigation clearance, instead of guessing pixels.
      const top = box.top + window.scrollY;
      const tail = Math.max(0, main!.getBoundingClientRect().bottom - box.bottom);
      tableMaxHeight = Math.max(240, Math.floor(window.innerHeight - top - tail)) + 'px';
    }
    function schedule() {
      if (!frame) frame = requestAnimationFrame(measure);
    }
    const observer = new ResizeObserver(schedule);
    for (const node of [element, panel, explorer, main]) observer.observe(node);
    window.addEventListener('resize', schedule);
    schedule();
    return () => {
      observer.disconnect();
      window.removeEventListener('resize', schedule);
      if (frame) cancelAnimationFrame(frame);
    };
  });
  let selected = $state.raw<Observation>();
  let controller: AbortController;
  function clear() {
    filters.quality = '';
    filters.search = '';
    filters.start = '';
    filters.end = '';
  }
  function choose(name: string, currency?: string) {
    notice = '';
    filters = chooseExplorerSeries(filters, catalog, name, currency);
  }
  function reset() {
    notice = '';
    filters = resetExplorerFilters(catalog);
  }
  $effect(() => {
    // Refresh rereads the catalogue, including the latest recorded bank dates.
    void refresh;
    loading = true;
    failed = '';
    const load = new AbortController();
    readCatalog(load.signal)
      .then((result) => {
        if (load.signal.aborted) return;
        const restored = restoreExplorerFilters(filters, result);
        filters = restored.filters;
        notice = restored.notice;
        catalog = result;
      })
      .catch((failure) => {
        if (!load.signal.aborted) failed = reasonOf(failure);
      })
      .finally(() => {
        if (!load.signal.aborted) loading = false;
      });
    return () => load.abort();
  });
  $effect(() => {
    const w = range,
      key = chartKey;
    summary = undefined;
    summaryKey = key;
    chartError = '';
    if (!w) return;
    const c = new AbortController();
    readChart(c.signal, w)
      .then((result) => {
        if (!c.signal.aborted && key === chartKey) summary = result;
      })
      .catch((failure) => {
        if (!c.signal.aborted && key === chartKey) chartError = reasonOf(failure);
      });
    return () => c.abort();
  });
  $effect(() => {
    const q = request,
      key = pageKey;
    controller = new AbortController();
    const c = controller;
    resultKey = key;
    rows = [];
    next = null;
    error = '';
    exportError = '';
    exporting = false;
    busy = !!q;
    selected = undefined;
    if (dialog?.open) dialog.close();
    if (scroller) scroller.scrollTop = 0;
    const timer = setTimeout(() => {
      if (q) void loadPage(null, q, key, c.signal);
    }, 150);
    return () => {
      clearTimeout(timer);
      c.abort();
    };
  });
  function current(signal: AbortSignal, key: string) {
    return !signal.aborted && key !== '' && key === pageKey;
  }
  async function loadPage(after: Cursor | null, q: ExplorerRequest, key: string, signal: AbortSignal) {
    if (!current(signal, key)) return;
    busy = true;
    error = '';
    try {
      const data =
        q.kind === 'day'
          ? await readPage(signal, { ...q.body, after })
          : await readHistory(signal, { ...q.body, after });
      if (current(signal, key)) {
        rows = [...rows, ...data.rows];
        next = data.next;
      }
    } catch (failure) {
      if (current(signal, key)) error = reasonOf(failure);
    } finally {
      if (current(signal, key)) busy = false;
    }
  }
  function extend() {
    if (request && resultKey === pageKey && !busy) void loadPage(next, request, pageKey, controller.signal);
  }
  function more() {
    if (
      scroller &&
      next &&
      !error &&
      scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 350
    )
      extend();
  }
  function order(key: ExplorerSortKey) {
    filters.desc = key === filters.sort ? !filters.desc : false;
    filters.sort = key;
  }
  function inspect(row: Observation) {
    if (!byId.has(row[0])) return;
    selected = row;
    dialog.showModal();
  }
  async function download() {
    if (!dayRequest || !visibleRows.length || busy || exporting) return;
    const q = dayRequest,
      key = pageKey,
      name = filters.measure + '-' + filters.day + '.csv';
    const signal = controller.signal;
    if (!current(signal, key)) return;
    exporting = true;
    exportError = '';
    try {
      const page = await readPage(signal, { ...q, export: true });
      if (!current(signal, key)) return;
      if (page.next) {
        exportError = 'It has more than 50,000 rows. Narrow the selection.';
        return;
      }
      const link = document.createElement('a');
      link.href = URL.createObjectURL(new Blob([csv(page.rows, byId)], { type: 'text/csv;charset=utf-8' }));
      link.download = name;
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 1000);
    } catch (failure) {
      if (current(signal, key)) exportError = reasonOf(failure);
    } finally {
      if (current(signal, key)) exporting = false;
    }
  }
</script>

<div class="explorer">
  <div class="section-header">
    <h2>Data explorer</h2>
    <div class="actions">
      <button onclick={reset}>Reset filters</button><button onclick={() => refresh++}>Refresh</button>
      <button
        disabled={!filters.day || !visibleRows.length || busy || exporting || !!error}
        title={!filters.day ? 'Choose a date to export CSV' : undefined}
        onclick={download}
      >
        {exporting ? 'Exporting…' : 'Export CSV'}
      </button>
    </div>
  </div>
  {#if exportError}<p role="alert">Could not complete the export. {exportError}</p>{/if}
  {#if loading}<p role="status">Reading available series…</p>
  {:else if failed || !catalog.length}
    <p>
      {failed ? `Could not read the stored series. ${failed}` : 'No series stored yet.'}
      <button onclick={() => location.reload()}>Reload</button>
    </p>
  {:else}
    {#if notice}<p class="filter-notice" role="status">{notice}</p>{/if}
    <p class="active-filters" aria-live="polite">
      <strong>Active filters:</strong>
      {measureLabel(filters.measure)} · {unitLabel} · {filters.invalidDay
        ? 'Invalid date'
        : filters.day || 'All dates'} · {#if filters.day}{filters.start || '00:00'}–{filters.end || '24:00'} UTC
        ·
      {/if}{chosen.length} series
      {#if filters.quality}{' · '}{filters.quality}{/if}{#if filters.low !== undefined}{' · min '}{filters.low}{/if}{#if filters.high !== undefined}{' · max '}{filters.high}{/if}
      {#if filters.search.trim()}{' · Search: '}{filters.search.trim()}{/if}
    </p>
    <div class="filters" role="group" aria-label="Series filters">
      <label>
        Measure<select value={filters.measure} onchange={(e) => choose(e.currentTarget.value)}>
          {#each measures as m}<option value={m}>{measureLabel(m)}</option>{/each}
        </select>
      </label>
      {#if units.length > 1}<label>
          Unit<select value={filters.unit} onchange={(e) => (filters.unit = e.currentTarget.value)}>
            <option value="">All units</option>{#each units as u}<option>{u}</option>{/each}
          </select>
        </label>{/if}
      <DataSelect
        label={filters.measure === 'exchange_rate'
          ? 'Currencies'
          : options[0]?.to_area
            ? 'Connections'
            : 'Areas'}
        items={unique(options.map(place))}
        bind:selected={filters.areas}
      />
      <DataSelect
        label="Sources"
        items={unique(options.map((s) => s.source))}
        bind:selected={filters.sources}
      />
      {#if options.some((s) => s.variant) || filters.variants?.length === 0}<DataSelect
          label="Variants"
          items={unique(options.map((s) => s.variant))}
          bind:selected={filters.variants}
        />{/if}
      <label>
        Date · UTC (optional)<input
          type="date"
          min="1970-01-01"
          value={filters.day}
          oninput={(event) => {
            if (event.currentTarget.value) {
              filters.day = event.currentTarget.value;
              filters.invalidDay = false;
            } else clearDay();
          }}
        />
      </label>
      {#if filters.day || filters.invalidDay}<button class="latest-rate" onclick={clearDay}>
          All dates
        </button>{/if}
      {#if latestDay}<button
          class="latest-rate"
          disabled={filters.day === latestDay && !filters.start && !filters.end}
          onclick={() => selectLatest(latestDay!)}
        >
          Latest recorded date · {latestDay}
        </button>{/if}
    </div>
    {#if filters.invalidDay}<p role="alert" class="filter-notice">
        Invalid date in this link. Choose a valid UTC date or All dates to read observations.
      </p>{/if}
    {#if filters.day}<section class="panel">
        <div class="section-header">
          <h2>{measureLabel(filters.measure)} · {unitLabel}</h2>
          {#if visibleSummary}
            <span>
              {chosen.length} series · {visibleSummary.count.toLocaleString('en-US')} observations ·
              <strong>
                {((100 * visibleSummary.covered) / ((to - from) * chosen.length)).toFixed(1)}% time coverage
                excluding unverified intervals
              </strong>{#if visibleSummary.legacy_unverified}
                · <strong>
                  {((100 * visibleSummary.legacy_unverified) / ((to - from) * chosen.length)).toFixed(1)}%
                  unverified legacy
                </strong>{/if}
            </span>
          {/if}
        </div>
        {#if !chosen.length}<p>No matching series. Check your selections.</p>
        {:else if !range}<p>Choose a valid date and end time after the start.</p>
        {:else if chartError}<p role="alert">Could not load coverage. {chartError}</p>
        {:else if !visibleSummary}<p>Reading intervals…</p>
        {:else if !visibleSummary.count}<p>No stored observations overlap this window.</p>
        {:else if chosenUnits.length > 1}<p>
            Choose one unit to compare lines. All matching observations are available below.
          </p>
        {:else if !visibleSummary.points.length}<p>
            Select up to 8 series and 5,000 observations to compare lines. All matches are available below.
          </p>
        {:else}<DataChart points={visibleSummary.points} series={chosen} {from} {to} {theme} {inspect} />{/if}
      </section>{:else if !filters.invalidDay}<section
        class="panel history-preview"
        aria-label="Loaded history chart"
      >
        <div class="section-header">
          <h2>{measureLabel(filters.measure)} · {chosenUnits.length === 1 ? chosenUnits[0] : unitLabel}</h2>
          {#if preview}<span>
              {preview.observed} plotted {preview.observed === 1 ? 'interval' : 'intervals'} · {preview.series
                .length} series · {stamp(preview.from)}–{stamp(preview.to)} UTC
            </span>{/if}
        </div>
        {#if !chosen.length}<p>No matching series. Check your selections.</p>
        {:else if chosenUnits.length > 1}<p>
            Choose one unit to compare lines. All matching observations are available below.
          </p>
        {:else if chosen.length > 8}<p>
            Select up to 8 series to compare lines. All matching observations are available below.
          </p>
        {:else if preview}
          {#if preview.observed}<DataChart
              points={preview.points}
              series={preview.series}
              from={preview.from}
              to={preview.to}
              {theme}
              {inspect}
              history={true}
            />
          {:else}<p>No verified intervals to plot in these loaded rows.</p>{/if}
          <p class="hint">
            Graph uses {preview.points.length} loaded {preview.points.length === 1
              ? 'observation'
              : 'observations'}{#if preview.capped}
              {' '}(first {HISTORY_PREVIEW_LIMIT} of {visibleRows.length} loaded in current order){:else if next}
              {' · '}Load more to include more intervals{/if}. Not coverage of all history.{#if preview.estimated}
              {' '}{preview.estimated} estimated intervals plotted.{/if}{#if preview.legacy}
              {' '}{preview.legacy} unverified legacy intervals excluded from the line.{/if} Uncovered intervals
            remain gaps.
          </p>
        {:else if busy}<p>Reading stored intervals…</p>
        {:else}<p>No loaded observations to plot.</p>{/if}
      </section>{/if}
    <section class="panel">
      <div class="section-header">
        <h2>Observations</h2>
        <span aria-live="polite">
          {visibleRows.length} loaded{busy ? ' · Loading…' : next ? ' · Scroll for more' : ''}
        </span>
      </div>
      {#if filters.day}<div class="filters">
          <label>
            Status<select bind:value={filters.quality}>
              <option value="">All statuses</option><option>Recorded</option><option>
                Estimated
              </option><option> Unverified legacy </option><option>Missing</option>
            </select>
          </label>
          <label>From · UTC<input type="time" bind:value={filters.start} /></label>
          <label>Until · UTC<input type="time" bind:value={filters.end} /></label>
          <label>
            Min value<input type="number" step="any" placeholder="No limit" bind:value={filters.low} />
          </label>
          <label>
            Max value<input type="number" step="any" placeholder="No limit" bind:value={filters.high} />
          </label>
          <label>
            Search<input
              type="search"
              maxlength="120"
              placeholder="Area, source, value"
              bind:value={filters.search}
            />
          </label>
          <button
            onclick={() => {
              clear();
              filters.low = filters.high = undefined;
            }}
          >
            Clear observation filters
          </button>
        </div>
        <p class="hint">
          Coverage excludes unverified legacy Grid intervals. Their raw values are retained in the table and
          export but are not drawn as measured values. Missing marks uncovered time, including future
          intervals. Positive flows follow the arrow.
        </p>{:else if !filters.invalidDay}<p class="hint">
          All stored dates; sorting applies to every matching stored interval. Choose a date to view coverage
          and missing intervals, filter values or export CSV. Free-text searches are saved in this tab, not in
          shared links.
        </p>{/if}
      {#if chosenUnits.length > 1}<p class="hint">
          Value sorting uses the raw numbers in each row's own unit; choose a single unit for a physical
          comparison.
        </p>{/if}
      <ScrollRegion
        className="scroll"
        bind:element={scroller}
        onscroll={more}
        maxHeight={tableMaxHeight}
        label="Observations"
        marginBottom="10px"
      >
        <table>
          <thead>
            <tr>
              {#each columns as [key, title]}
                <SortHeader
                  label={key === 'value' && chosenUnits.length > 1 ? 'Value (raw)' : title}
                  direction={filters.sort === key ? (filters.desc ? 'descending' : 'ascending') : 'none'}
                  sort={() => order(key)}
                  variant="explorer"
                />
              {/each}{#if filters.measure === 'exchange_rate'}<SortHeader
                  label="Latest recorded date · UTC"
                  direction={filters.sort === 'latest' ? (filters.desc ? 'descending' : 'ascending') : 'none'}
                  sort={() => order('latest')}
                  variant="explorer"
                />{/if}
            </tr>
          </thead>
          <tbody>
            {#each visibleRows as row}
              <tr onclick={() => inspect(row)}>
                <td>
                  <button
                    class="plain-link"
                    onclick={(e) => {
                      e.stopPropagation();
                      inspect(row);
                    }}
                  >
                    {stamp(row[1])} – {stamp(row[2]).slice(
                      stamp(row[2]).slice(0, 10) !== stamp(row[1]).slice(0, 10) ? 0 : 11,
                    )}
                  </button>
                </td>
                <td>{place(byId.get(row[0])!)}</td><td>{byId.get(row[0])!.source}</td><td>
                  {byId.get(row[0])!.variant || '—'}
                </td>
                <td>{row[3] ?? '—'}</td><td>{byId.get(row[0])!.unit}</td><td
                  class={{ missing: row[3] === null, estimated: row[4] === 1, unverified: row[6] === 1 }}
                >
                  {status(row)}{#if row[6] && row[4]}
                    · Estimated{/if}
                </td>
                <td>{row[5] === null ? '—' : stamp(row[5])}</td>
                {#if filters.measure === 'exchange_rate'}
                  <td>
                    {#if latestById.get(row[0]) && latestById.get(row[0]) !== filters.day}<button
                        class="plain-link"
                        aria-label={'Show ' + place(byId.get(row[0])!) + ' on ' + latestById.get(row[0])}
                        onclick={(e) => {
                          e.stopPropagation();
                          selectLatest(latestById.get(row[0])!);
                        }}
                      >
                        {latestById.get(row[0])}
                      </button>{:else}{latestById.get(row[0]) ?? '—'}{/if}
                  </td>
                {/if}
              </tr>
            {/each}
          </tbody>
        </table>
      </ScrollRegion>
      {#if error}<p role="alert">
          Could not load observations. {error} <button onclick={extend}>Retry</button>
        </p>
      {:else if next}<button disabled={busy} onclick={extend}>Load more</button>
      {:else if !filters.invalidDay && !busy && !visibleRows.length}<p>
          {chosen.length
            ? 'No matching observations.'
            : 'No matching series. Check your selections or Reset filters.'}
        </p>{/if}
    </section>
  {/if}
  <dialog bind:this={dialog} aria-label="Interval details">
    <div class="section-header">
      <h2>Interval details</h2>
      <button onclick={() => dialog.close()}>Close</button>
    </div>
    {#if selected}
      <p>{stamp(selected[1])} – {stamp(selected[2])} UTC</p>
      {#if selected[3] === null}<p>No stored row covers this interval.</p>{/if}
      <pre>{JSON.stringify(detail(byId.get(selected[0])!, selected), null, 2)}</pre>
    {/if}
  </dialog>
</div>

<style>
  .explorer {
    padding: 24px 0;
    max-width: 1450px;
    margin: auto;
    font-size: 14px;
  }
  .explorer > div h2 {
    font-size: 26px;
  }
  .actions {
    display: flex;
    gap: 8px;
    align-items: center;
    flex-wrap: wrap;
  }
  .active-filters,
  .filter-notice {
    margin: 0 0 12px;
    overflow-wrap: anywhere;
    line-height: 1.45;
  }
  .active-filters {
    color: var(--muted);
  }
  .filter-notice {
    border-left: 3px solid var(--map-warn);
    padding: 8px 10px;
    background: var(--card);
  }
  .filters {
    display: flex;
    align-items: end;
    gap: 12px;
    flex-wrap: wrap;
    margin-bottom: 18px;
  }
  label,
  .filters :global(details) {
    flex: 1 1 144px;
    min-width: 0;
    color: var(--muted);
  }
  label:first-child {
    flex-basis: 185px;
  }
  select,
  input {
    display: block;
    width: 100%;
    height: 42px;
    margin-top: 5px;
    border: 1px solid var(--line);
    border-radius: 7px;
    padding: 8px;
    color: var(--normal);
    background: var(--card);
  }
  .latest-rate {
    min-height: 42px;
  }
  section {
    margin-bottom: 20px;
  }
  table {
    font-size: 14px;
    white-space: nowrap;
  }
  :global(.explorer th),
  td {
    padding: 11px 9px;
    vertical-align: middle;
  }
  :global(.explorer th) {
    position: sticky;
    top: 0;
    background: var(--card);
    font-size: 14px;
  }
  tr {
    cursor: pointer;
  }
  tbody tr:hover {
    background: var(--track);
  }
  td:nth-child(5) {
    text-align: right;
    font-weight: 650;
  }
  .hint,
  .section-header span {
    color: var(--muted);
  }
  .hint {
    margin-bottom: 12px;
  }
  strong,
  td:nth-child(7) {
    color: var(--accent);
  }
  td.missing {
    color: var(--map-warn);
  }
  td.estimated {
    color: var(--below);
  }
  td.unverified {
    color: var(--map-warn);
  }
  dialog {
    width: min(500px, 94%);
    background: var(--card);
    color: inherit;
    border: 1px solid var(--line);
    border-radius: 12px;
  }
  dialog::backdrop {
    background: #020a13bb;
  }
  pre {
    overflow: auto;
    background: var(--track);
    padding: 12px;
    color: var(--accent);
  }
  @media (max-width: 680px) {
    .actions {
      width: 100%;
      gap: 6px;
    }
    .actions button,
    .filters button {
      min-height: 44px;
    }
    .filters {
      gap: 8px;
    }
    select,
    input {
      height: 44px;
    }
  }
</style>
