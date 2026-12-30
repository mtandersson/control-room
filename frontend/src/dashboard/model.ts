export const ZONE_IDS = ['SE3', 'SE4', 'DK2'] as const;
export type ZoneId = (typeof ZONE_IDS)[number];
export const isZoneId = (value: string | null): value is ZoneId => ZONE_IDS.some(id => id === value);
export type Reading = { value: number | null; unit: string; start: string; end: string; source: string; quality: string };
export type Zone = { id: string; label: string; longitude: number; latitude: number; demo_price_available?: boolean; price: Reading };
export type Capacity = { mw: number; kind: 'nordic'|'core'|'ntc'|'offered'; share: number };
export type Border = { id: string; a: string; b: string; flow: Reading; capacity?: Capacity; label?:string; canonicalA?:string; canonicalB?:string; parallelLane?:number };
export type Snapshot = { mode: 'demo'; at: string; zones: Zone[]; borders: Border[] };
export type MapSnapshot = {zones:(Omit<Zone,'price'>&{price?:Reading})[];borders:Border[]};
export type Series = { mode: 'demo'; series_id: string; points: Reading[] };
export const QUARTER = 15 * 60 * 1000;
export const DEMO_ANCHOR = '2026-01-15T12:00:00Z';
const nordicZone = 'Europe/Stockholm';
// Persisted physical flow is stored in integer thousandths of MW. Never
// round a nonzero native observation to the zero-flow label.
// Zero has no sign, also when it is reported as -0 or rounds to it.
const numbers = new Intl.NumberFormat('en-GB', { maximumFractionDigits: 3, signDisplay: 'negative' });
const days = new Intl.DateTimeFormat('en-GB', {timeZone: nordicZone, dateStyle:'medium'});
const chartDays = new Intl.DateTimeFormat('en-GB', {timeZone: nordicZone, day:'numeric', month:'short'});
const times = new Intl.DateTimeFormat('en-GB', {
  timeZone: nordicZone, hour: '2-digit', minute: '2-digit', timeZoneName: 'shortOffset',
});
export const iso = (ms: number) => new Date(ms).toISOString();
export const formatValue = (n: number | null | undefined) => n == null ? 'Unavailable' : numbers.format(n);
export const formatTime = (at: string) => times.format(Date.parse(at));
export const formatDay = (at:string) => days.format(Date.parse(at));
export const formatInstant = (at:string) => `${formatDay(at)}, ${formatTime(at)}`;
export const formatClockRange = (start:string,end:string) =>
  `${formatTime(start)} – ${formatDay(start)===formatDay(end)?formatTime(end):formatInstant(end)}`;
export const period = (r: Pick<Reading,'start'|'end'>) => `${formatDay(r.start)} · ${formatClockRange(r.start,r.end)}`;
export const chartTick = (ms:number) => `${chartDays.format(ms)}\n${formatTime(iso(ms))}`;
export const direction = (border: Border) => border.flow.value == null ? 'Unavailable' : border.flow.value === 0 ? 'No net flow' : border.flow.value >= 0 ? `${border.canonicalA??border.a} → ${border.canonicalB??border.b}` : `${border.canonicalB??border.b} → ${border.canonicalA??border.a}`;
export const flowWidth = (value: number | null) => value === null ? 1 : value === 0 ? 2 : Math.max(2, Math.min(12, 2 + Math.abs(value) / 300));
export function priceColor(value: number | null | undefined): string {
  if (value == null) return '#233240';
  if (value < 0) return '#5479d5';
  if (value <= 25) return '#296b83';
  if (value <= 75) return '#2b918f';
  if (value <= 150) return '#a18c4b';
  return '#bc6848';
}
const dayFormatter = new Intl.DateTimeFormat('en-CA', {
  timeZone: nordicZone, year: 'numeric', month: '2-digit', day: '2-digit',
});
function localDay(ms:number):string {
  // formatToParts avoids locale-dependent ordering or punctuation.
  const parts=dayFormatter.formatToParts(ms);
  const year=parts.find(part=>part.type==='year')?.value;
  const month=parts.find(part=>part.type==='month')?.value;
  const day=parts.find(part=>part.type==='day')?.value;
  if(!year||!month||!day) throw new Error('Local date could not be resolved.');
  return `${year.padStart(4,'0')}-${month}-${day}`;
}
const midnightCache = new Map<string,number>();
const MAX_CACHED_MIDNIGHTS = 128;
/** Find the first real quarter-hour of a Stockholm local day. Local date is
 * monotonic across today's DST transitions, even when an hour repeats. */
export function dayStart(ms: number, daysOffset = 0): number {
  const [y, m, d] = localDay(ms).split('-').map(Number);
  const utcMidnight = Date.UTC(y, m - 1, d + daysOffset);
  const target = iso(utcMidnight).slice(0, 10);
  const cached=midnightCache.get(target);
  if(cached!==undefined) return cached;
  // Binary search quarter-hour instants around UTC midnight. Stockholm's
  // offset is comfortably within +/-14h for the app's supported dates.
  let low=utcMidnight-14*3600000, high=utcMidnight+14*3600000;
  while(high-low>QUARTER) {
    const middle=low+Math.floor((high-low)/(2*QUARTER))*QUARTER;
    if(localDay(middle)<target) low=middle; else high=middle;
  }
  if(localDay(high)!==target) throw new Error('Local midnight could not be resolved.');
  if(midnightCache.size>=MAX_CACHED_MIDNIGHTS) {
    const oldest=midnightCache.keys().next().value;
    if(oldest!==undefined) midnightCache.delete(oldest);
  }
  midnightCache.set(target,high);
  return high;
}
export function rangeFor(at: string, range: 'two-days' | 'week'): [string, string] {
  const ms = Date.parse(at);
  return range === 'two-days' ? [iso(dayStart(ms)), iso(dayStart(ms, 2))] : [iso(dayStart(ms, -5)), iso(dayStart(ms, 1))];
}
export const historyLimit = (latest: string) => Date.parse(latest) - 6 * 24 * 3600000;
export function parseSelection(search: string, latest: string, allowed: (value:string|null)=>boolean = isZoneId): {zone: string; at: string} {
  const params = new URLSearchParams(search);
  const zone = params.get('zone');
  const parsed = Date.parse(params.get('at') ?? '');
  return { zone: zone!==null&&allowed(zone) ? zone : 'SE4', at: Number.isFinite(parsed) && parsed >= historyLimit(latest) && parsed <= Date.parse(latest) ? iso(Math.floor(parsed / QUARTER) * QUARTER) : iso(Date.parse(latest)) };
}
export async function getJson<T>(path: string, params: Record<string, string>, signal: AbortSignal): Promise<T> {
  const query = new URLSearchParams(params);
  // A stalled connection must fail, or the page would never ask again.
  const result = await fetch(`${path}?${query}`, { signal: AbortSignal.any([signal, AbortSignal.timeout(60_000)]) })
    .catch(failure => { throw failure?.name === 'TimeoutError' ? new Error('The server did not answer in time.') : failure; });
  if (!result.ok) throw new Error(`Data unavailable (${result.status}).`);
  return await result.json() as T;
}
/** Build a stepped series in real UTC time. Explicit nulls prevent connecting gaps. */
export function stepPoints(readings: Reading[]): [number, number | null][] {
  const rows = [...readings].sort((a, b) => Date.parse(a.start) - Date.parse(b.start));
  const points: [number, number | null][] = [];
  let previousEnd: number | null = null;
  for (const row of rows) {
    const start = Date.parse(row.start), end = Date.parse(row.end);
    if (previousEnd != null && previousEnd < start) points.push([previousEnd, null]);
    points.push([start, row.value], [end, row.value]);
    previousEnd = end;
  }
  return points;
}
/** Readings in time order with every uncovered stretch of the range as one row
 * without a value, so that missing prices are stated rather than left out. */
export function withGaps(readings: Reading[], from: string, to: string): Reading[] {
  const rows: Reading[] = [];
  let covered = Date.parse(from);
  const gap = (end: number) => {
    if (covered < end) rows.push({ start: iso(covered), end: iso(end), value: null, unit: readings[0]?.unit ?? '', source: '', quality: 'missing' });
  };
  for (const row of [...readings].sort((a, b) => Date.parse(a.start) - Date.parse(b.start))) {
    gap(Date.parse(row.start));
    rows.push(row);
    covered = Math.max(covered, Date.parse(row.end));
  }
  gap(Date.parse(to));
  return rows;
}
