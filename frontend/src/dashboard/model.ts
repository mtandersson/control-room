export const ZONE_IDS = ['SE3', 'SE4', 'DK2'] as const;
export type ZoneId = (typeof ZONE_IDS)[number];
export const isZoneId = (value: string | null): value is ZoneId => ZONE_IDS.some(id => id === value);
export type Reading = { value: number | null; unit: string; start: string; end: string; source: string; quality: string };
export type Zone = { id: string; label: string; longitude: number; latitude: number; price: Reading };
export type Border = { id: string; a: string; b: string; flow: Reading };
export type Snapshot = { mode: 'demo'; at: string; zones: Zone[]; borders: Border[] };
export type Series = { mode: 'demo'; series_id: string; points: Reading[] };
export const QUARTER = 15 * 60 * 1000;
export const DEMO_ANCHOR = '2026-01-15T12:00:00Z';
const nordicZone = 'Europe/Stockholm';
const numbers = new Intl.NumberFormat('en-GB', { maximumFractionDigits: 2 });
const dates = new Intl.DateTimeFormat('en-GB', {
  timeZone: nordicZone, dateStyle: 'medium', timeStyle: 'short',
});
const times = new Intl.DateTimeFormat('en-GB', {
  timeZone: nordicZone, hour: '2-digit', minute: '2-digit', timeZoneName: 'shortOffset',
});
export const iso = (ms: number) => new Date(ms).toISOString();
export const formatValue = (n: number | null | undefined) => n == null ? 'Unavailable' : numbers.format(n);
export const formatDate = (at: string) => dates.format(Date.parse(at));
export const formatTime = (at: string) => times.format(Date.parse(at));
export const period = (r: Reading) => `${formatDate(r.start)} · ${formatTime(r.start)}–${formatTime(r.end)}`;
export const direction = (border: Border) => border.flow.value == null ? 'Unavailable' : border.flow.value === 0 ? 'No net flow' : border.flow.value >= 0 ? `${border.a} → ${border.b}` : `${border.b} → ${border.a}`;
export const flowWidth = (value: number | null) => value === null ? 1 : value === 0 ? 2 : Math.max(2, Math.min(12, 2 + Math.abs(value) / 300));
export function priceColor(value: number | null | undefined): string {
  if (value == null) return '#233240';
  if (value < 0) return '#5479d5';
  if (value <= 25) return '#296b83';
  if (value <= 75) return '#2b918f';
  if (value <= 150) return '#a18c4b';
  return '#bc6848';
}
const localDay = (ms: number) => new Intl.DateTimeFormat('en-CA', {
  timeZone: nordicZone, year: 'numeric', month: '2-digit', day: '2-digit',
}).format(new Date(ms));
/** Search quarter-hour instants around UTC midnight, including DST changes. */
export function dayStart(ms: number, daysOffset = 0): number {
  const [y, m, d] = localDay(ms).split('-').map(Number);
  const utcMidnight = Date.UTC(y, m - 1, d + daysOffset);
  const target = new Date(utcMidnight).toISOString().slice(0, 10);
  for (let instant = utcMidnight - 14 * 3600000; instant < utcMidnight + 14 * 3600000; instant += QUARTER) {
    if (localDay(instant) === target) return instant;
  }
  throw new Error('Local midnight could not be resolved.');
}
export function rangeFor(at: string, range: 'two-days' | 'week'): [string, string] {
  const ms = Date.parse(at);
  return range === 'two-days' ? [iso(dayStart(ms)), iso(dayStart(ms, 2))] : [iso(dayStart(ms, -5)), iso(dayStart(ms, 1))];
}
export const historyLimit = (latest: string) => Date.parse(latest) - 6 * 24 * 3600000;
export function parseSelection(search: string, latest: string): {zone: ZoneId; at: string} {
  const params = new URLSearchParams(search);
  const zone = params.get('zone');
  const parsed = Date.parse(params.get('at') ?? '');
  return { zone: isZoneId(zone) ? zone : 'SE4', at: Number.isFinite(parsed) && parsed >= historyLimit(latest) && parsed <= Date.parse(latest) ? iso(Math.floor(parsed / QUARTER) * QUARTER) : iso(Date.parse(latest)) };
}
export async function getJson<T>(path: string, params: Record<string, string>, signal: AbortSignal): Promise<T> {
  const query = new URLSearchParams(params);
  const result = await fetch(`${path}?${query}`, { signal });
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
