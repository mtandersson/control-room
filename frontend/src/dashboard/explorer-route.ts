import { defaultExplorerFilters, type ExplorerFilters, type ExplorerSortKey } from './explorer-filters.ts';
import { unique } from './explorer.ts';

// Own only these keys while on the Data view. No database IDs, arbitrary
// search text or observations belong in a shared URL.
const names = [
  'measure',
  'unit',
  'dataArea',
  'source',
  'variant',
  'date',
  'dataFrom',
  'dataUntil',
  'min',
  'max',
  'status',
  'sort',
  'order',
];
const token = (value: string | null) =>
  value !== null && value.length <= 128 && /^[A-Za-z0-9_. /%+→()\-]*$/.test(value) ? value : null;
const date = (value: string | null) =>
  value &&
  /^\d{4}-\d{2}-\d{2}$/.test(value) &&
  value >= '1970-01-01' &&
  Number.isFinite(Date.parse(value)) &&
  new Date(value).toISOString().slice(0, 10) === value
    ? value
    : '';
const time = (value: string | null) => (value && /^(?:[01]\d|2[0-3]):[0-5]\d$/.test(value) ? value : '');
const number = (value: string | null) =>
  value !== null && value.trim() !== '' && Number.isFinite(Number(value)) ? Number(value) : undefined;
const sorts: ExplorerSortKey[] = [
  'start',
  'area',
  'source',
  'variant',
  'value',
  'unit',
  'status',
  'written',
  'latest',
];
const qualities = ['Recorded', 'Estimated', 'Unverified legacy', 'Missing'];
function values(params: URLSearchParams, name: string): string[] | null {
  if (!params.has(name)) return null;
  const raw = params.getAll(name);
  if (raw.includes('~none')) return [];
  // Invalid entries narrow to no matching choice, not a broader default.
  return unique(raw.slice(0, 4096).flatMap((v) => (token(v) === null ? [] : [v])));
}
export function readExplorerRoute(url: URL): ExplorerFilters {
  const p = url.searchParams;
  const f = defaultExplorerFilters();
  f.initialized = names.some((name) => p.has(name));
  f.measure = token(p.get('measure')) || f.measure;
  f.unit = token(p.get('unit')) || '';
  f.areas = values(p, 'dataArea');
  f.sources = values(p, 'source');
  f.variants = values(p, 'variant');
  // An explicitly malformed series selector must not broaden to unrelated
  // observations merely because its token was rejected.
  if ((p.has('measure') && !token(p.get('measure'))) || (p.has('unit') && token(p.get('unit')) === null)) {
    f.areas = [];
    f.sources = [];
    f.variants = [];
  }
  f.day = date(p.get('date'));
  // Missing/blank is the deliberate all-history state. An invalid nonblank
  // day must not unexpectedly broaden a shared link to all dates.
  f.invalidDay = !!p.get('date') && !f.day;
  f.desc = p.get('order') !== 'asc';
  const sort = p.get('sort') as ExplorerSortKey;
  f.sort = sorts.includes(sort) ? sort : 'start';
  if (f.sort === 'latest' && f.measure !== 'exchange_rate') f.sort = 'start';
  if (!f.day && !f.invalidDay) return f;
  f.start = time(p.get('dataFrom'));
  f.end = time(p.get('dataUntil'));
  if (f.end && f.end <= (f.start || '00:00')) {
    f.start = '';
    f.end = '';
  }
  f.low = number(p.get('min'));
  f.high = number(p.get('max'));
  const status = p.get('status') || '';
  f.quality = qualities.includes(status) ? status : '';
  return f;
}
function writeValues(params: URLSearchParams, name: string, selected: string[] | null) {
  if (selected === null) return;
  if (!selected.length) {
    params.append(name, '~none');
    return;
  }
  for (const item of unique(selected)) params.append(name, item);
}
export function writeExplorerRoute(url: URL, filters: ExplorerFilters | null) {
  const p = url.searchParams;
  for (const name of names) p.delete(name);
  if (!filters) return;
  if (filters.measure !== 'physical_flow') p.set('measure', filters.measure);
  if (filters.unit) p.set('unit', filters.unit);
  writeValues(p, 'dataArea', filters.areas);
  writeValues(p, 'source', filters.sources);
  writeValues(p, 'variant', filters.variants);
  if (filters.day || filters.invalidDay) {
    p.set('date', filters.invalidDay ? '~invalid' : filters.day);
    if (filters.start) p.set('dataFrom', filters.start);
    if (filters.end) p.set('dataUntil', filters.end);
    if (filters.low !== undefined && Number.isFinite(filters.low)) p.set('min', String(filters.low));
    if (filters.high !== undefined && Number.isFinite(filters.high)) p.set('max', String(filters.high));
    if (filters.quality) p.set('status', filters.quality);
  }
  if (filters.sort !== 'start') p.set('sort', filters.sort);
  if (!filters.desc) p.set('order', 'asc');
}
// Free text is intentionally local to this tab, not a link that can expose a
// user-entered string. Preserve the matching text across a reload if available.
const searchKey = 'control-room.explorer-search';
export function readExplorerSearch(url: URL): string {
  try {
    const saved = JSON.parse(sessionStorage.getItem(searchKey) || 'null');
    return saved?.url === url.search && typeof saved.search === 'string' && saved.search.length <= 120
      ? saved.search
      : '';
  } catch {
    return '';
  }
}
export function rememberExplorerSearch(url: URL, search: string) {
  try {
    if (search)
      sessionStorage.setItem(searchKey, JSON.stringify({ url: url.search, search: search.slice(0, 120) }));
    else sessionStorage.removeItem(searchKey);
  } catch {
    /* browsing without storage is supported */
  }
}
