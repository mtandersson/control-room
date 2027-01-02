import type { StoredSeries, StoredSort } from '../api/generated/types.gen.ts';
import { place, stamp, unique, measureLabel } from './explorer.ts';

export type ExplorerSortKey = StoredSort;

// Only these controls survive a view transition. Catalogues, observations,
// cursor, export state and in-flight requests stay in the mounted DataView.
export type ExplorerFilters = {
  initialized: boolean;
  measure: string;
  unit: string;
  day: string;
  dayExplicit: boolean;
  // null means all available now and on future catalogue refreshes; [] is none.
  areas: string[] | null;
  sources: string[] | null;
  variants: string[] | null;
  low?: number;
  high?: number;
  start: string;
  end: string;
  search: string;
  quality: string;
  sort: ExplorerSortKey;
  desc: boolean;
};

export function defaultExplorerFilters(now = Date.now()): ExplorerFilters {
  return {
    initialized: false,
    measure: 'physical_flow',
    unit: '',
    day: stamp(now / 1000).slice(0, 10),
    dayExplicit: false,
    areas: null,
    sources: null,
    variants: null,
    low: undefined,
    high: undefined,
    start: '',
    end: '',
    search: '',
    quality: '',
    sort: 'start',
    desc: true,
  };
}

function preferredMeasure(catalog: StoredSeries[]) {
  const measures = unique(catalog.map((s) => s.measure));
  return measures.includes('physical_flow') ? 'physical_flow' : measures[0];
}

// Only dates of genuinely recorded rate intervals are offered. There is no
// implied observation on weekends or holidays.
export function latestRateDay(series: StoredSeries[]): string | undefined {
  const starts = series.flatMap((s) =>
    s.measure === 'exchange_rate' &&
    s.area_kind === 'currency' &&
    typeof s.latest_start_s === 'number' &&
    Number.isSafeInteger(s.latest_start_s) &&
    s.latest_start_s >= 0 &&
    s.latest_start_s <= 253402300799
      ? [s.latest_start_s]
      : [],
  );
  return starts.length ? stamp(Math.max(...starts)).slice(0, 10) : undefined;
}

export const includesExplorerFilter = (selected: string[] | null, value: string) =>
  selected === null || selected.includes(value);

export function chooseExplorerSeries(
  filters: ExplorerFilters,
  catalog: StoredSeries[],
  measure: string,
  requestedUnit?: string,
): ExplorerFilters {
  const options = catalog.filter((s) => s.measure === measure);
  const unit = requestedUnit && options.some((s) => s.unit === requestedUnit) ? requestedUnit : '';
  const defaultDay =
    filters.measure === 'exchange_rate' && measure !== 'exchange_rate'
      ? stamp(Date.now() / 1000).slice(0, 10)
      : filters.day;
  // The actual ECB reference date is a common starting point for the FX
  // table. Other holiday calendars may have later rates; those dates remain
  // navigable without dropping any series or fabricating observations.
  const rateDay = latestRateDay(options.filter((s) => s.source === 'ecb')) ?? latestRateDay(options);
  const day = filters.dayExplicit ? filters.day : (rateDay ?? defaultDay);
  return {
    ...filters,
    initialized: true,
    measure,
    unit,
    day,
    areas: null,
    sources: null,
    variants: null,
    low: undefined,
    high: undefined,
    start: '',
    end: '',
    search: '',
    quality: '',
    sort: 'start',
    desc: true,
  };
}

export function resetExplorerFilters(catalog: StoredSeries[], now = Date.now()): ExplorerFilters {
  const filters = defaultExplorerFilters(now);
  return catalog.length ? chooseExplorerSeries(filters, catalog, preferredMeasure(catalog)) : filters;
}

export function restoreExplorerFilters(
  filters: ExplorerFilters,
  catalog: StoredSeries[],
  now = Date.now(),
): { filters: ExplorerFilters; notice: string } {
  // A transient empty result must not silently overwrite the user’s selection.
  if (!catalog.length) return { filters, notice: '' };
  if (!filters.initialized) return { filters: resetExplorerFilters(catalog, now), notice: '' };
  // A retired measure/unit is not an implicit request for unrelated data.
  // Set a valid selector for display, but require a deliberate new selection.
  const measures = unique(catalog.map((s) => s.measure));
  if (!measures.includes(filters.measure)) {
    const next = chooseExplorerSeries(filters, catalog, preferredMeasure(catalog));
    return {
      filters: {
        ...next,
        areas: [],
        sources: [],
        variants: [],
        day: filters.day,
        start: filters.start,
        end: filters.end,
      },
      notice: `The saved measure ${measureLabel(filters.measure)} is no longer available. Showing ${measureLabel(next.measure)} with no series selected. Choose new series or Reset filters; date and time window were retained.`,
    };
  }
  const units = unique(catalog.filter((s) => s.measure === filters.measure).map((s) => s.unit));
  if (filters.unit && !units.includes(filters.unit)) {
    const next = chooseExplorerSeries(filters, catalog, filters.measure);
    return {
      filters: {
        ...next,
        areas: [],
        sources: [],
        variants: [],
        day: filters.day,
        start: filters.start,
        end: filters.end,
      },
      notice: `The saved unit ${filters.unit} is no longer available. Showing all units with no series selected. Choose new series or Reset filters; date and time window were retained.`,
    };
  }
  const options = catalog.filter((s) => s.measure === filters.measure);
  const available = {
    areas: unique(options.map(place)),
    sources: unique(options.map((s) => s.source)),
    variants: unique(options.map((s) => s.variant)),
  };
  const next = { ...filters };
  const removed: string[] = [];
  for (const key of ['areas', 'sources', 'variants'] as const) {
    const selected = filters[key];
    if (selected === null) continue;
    const missing = selected.filter((value) => !available[key].includes(value));
    if (missing.length) removed.push(`${key}: ${missing.map((value) => value || 'Unspecified').join(', ')}`);
    next[key] = selected.filter((value) => available[key].includes(value));
  }
  return {
    filters: next,
    notice: removed.length
      ? `Some saved choices are no longer available (${removed.join('; ')}). Available selections were retained; check your series filters.`
      : '',
  };
}
