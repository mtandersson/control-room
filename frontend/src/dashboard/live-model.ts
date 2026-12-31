import type { Zone } from './model';

/** `source` is set where it is not from the source of the series. */
export type LivePoint = { start: string; end: string; value: number; source?: string };
export type LiveSeries = { status: 'ok'|'stale'|'pending'|'unavailable'; source: string|null; points: LivePoint[] };
export type Maximum = { at: string; a_to_b: number|null; b_to_a: number|null };
/** Sweden in more detail than the map has. */
export type LiveSnapshot = {
  refreshing: boolean;
  mode: 'private-live'; generated_at: string; next_change_ms: number;
  zones: { id: string; price: LiveSeries; load: LiveSeries }[];
  flow_status: LiveSeries['status']; fingrid_status: LiveSeries['status']|null; capacity_status: LiveSeries['status'];
  /** Published apart from the zones, and part of the flow between them. */
  links: { name: string; a: string; b: string; capacity_now: Maximum|null }[];
  energinet_status: LiveSeries['status'];
  settlement: { id: string; status: LiveSeries['status']; days: { date: string; gwh: number }[] }[];
  monthly_status: LiveSeries['status'];
  monthly_use: { months: string[]; gwh: (number|null)[][] }|null;
  sources: { attribution: string; terms: string; source: string }[];
};
export const at = (series: LiveSeries, ms: number) =>
  series.points.find(p => Date.parse(p.start) <= ms && ms < Date.parse(p.end)) ?? null;
export const latest = (series: LiveSeries) => series.points.at(-1) ?? null;
/** Wholesale value of one hour of the latest load, at the price of that same
 * interval. Null when either is missing; never a household bill. */
export function spotValuePerHour(price: LiveSeries, load: LiveSeries): number | null {
  const reading = latest(load);
  if (!reading) return null;
  const cost = at(price, Date.parse(reading.start));
  return cost ? reading.value * cost.value : null;
}
/** Settled days, newest first; a zone without that day is null. */
export function settledDays(zones: LiveSnapshot['settlement']) {
  const dates = [...new Set(zones.flatMap(z => z.days.map(d => d.date)))].sort().reverse();
  return dates.map(date => ({ date, gwh: zones.map(z => z.days.find(d => d.date === date)?.gwh ?? null) }));
}
/** The newest quarter differs sharply from the one an hour and a half before:
 * upstream values this recent are sometimes corrected later. */
export function suspectLatest(load: LiveSeries): boolean {
  const newest = load.points.at(-1), earlier = load.points.at(-7);
  return !!newest && !!earlier && earlier.value > 0 && Math.abs(newest.value / earlier.value - 1) > 0.15;
}

export type ZoneAnchor = Pick<Zone, 'id' | 'label' | 'longitude' | 'latitude'>;

// The map's ids where they are not the zone's market name.
const mapIds: Record<string, string> = {
  SE1: 'SE_1', SE2: 'SE_2', NO1: 'NO_1', NO3: 'NO_3', NO4: 'NO_4',
  DK1: 'DK_1', DE: 'DE_LU'
};
export const geometryZone = (id: string) => mapIds[id] ?? id;
export const liveZone = (id: string) =>
  Object.keys(mapIds).find(key => mapIds[key] === id) ?? id;
