import type { CapacityKind, ObservedPeak, ZoneAnchor } from '../api/generated/types.gen';
import { shortZone } from './price-scale.ts';

// Keep Swedish bidding zones together in selectors without reordering the map's
// anchor array (also used to choose a representative zone for whole-country mix).
export function zoneChoices(anchors: readonly ZoneAnchor[]): ZoneAnchor[] {
  const sweden = ['SE_1', 'SE_2', 'SE3', 'SE4'];
  return [...sweden.flatMap(id => anchors.filter(a => a.id === id)), ...anchors.filter(a => !sweden.includes(a.id))];
}

export type Reading = { value: number | null; unit: string; start: string; end: string; source: string; quality: string };
export type Zone = ZoneAnchor & { price?: Reading };
/** `share` is the flow in percent of it, where the two can be compared. */
export type Capacity = { mw: number; kind: CapacityKind; share?: number };
export type Border = { id: string; a: string; b: string; flow: Reading; capacity?: Capacity;
  /** Keep original MW for direction-sensitive details; flow.value is rounded for map labels. */
  rawFlowMw?: number;
  observedPeak?: ObservedPeak;
};
export type MapSnapshot = {zones:Zone[];borders:Border[]};
export const QUARTER = 15 * 60 * 1000;
const nordicZone = 'Europe/Stockholm';
// Three decimals, so that a small flow is not rounded to the zero-flow label.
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
export const direction = ({ a, b, flow: { value } }: Border) => value == null ? 'Unavailable' : value === 0 ? 'No net flow' : value > 0 ? `${shortZone(a)} → ${shortZone(b)}` : `${shortZone(b)} → ${shortZone(a)}`;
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

export const HISTORY_REVISION_NOTE = 'Stored history · latest retained revisions.';
