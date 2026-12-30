import type { MapSnapshot, Zone } from './model';
import { capacityOf } from './price-scale.ts';

export type LivePoint = { start: string; end: string; value: number };
export type LiveSeries = { fallback_starts?: string[]; status: 'ok'|'stale'|'pending'|'unavailable'; fetched_at: string|null; source: string|null; points: LivePoint[] };
export type Maximum = { at: string; a_to_b: number|null; b_to_a: number|null };
export type LiveBorder = { a: string; b: string; link: string|null; flow: { at: string; mw: number }|null; flow_source: string|null; capacity_now: Maximum|null; capacity_at_flow: Maximum|null };
export type LiveSnapshot = {
  refreshing: boolean;
  mode: 'private-live'; generated_at: string;
  zones: { id: string; price: LiveSeries; load: LiveSeries }[];
  flow_status: LiveSeries['status']; fingrid_status: LiveSeries['status']|null; capacity_status: LiveSeries['status'];
  borders: LiveBorder[];
  energinet_status: LiveSeries['status'];
  settlement: { id: string; status: LiveSeries['status']; days: { date: string; gwh: number }[] }[];
  monthly_status: LiveSeries['status'];
  monthly_use: { months: string[]; gwh: (number|null)[][] }|null;
  sources: { id: string; attribution: string; terms: string; source: string }[];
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
/** Maximum exchange in the direction the power actually moved. */
export function maximumInFlowDirection(border: LiveBorder): number | null {
  if (!border.flow || !border.capacity_at_flow) return null;
  return border.flow.mw >= 0 ? border.capacity_at_flow.a_to_b : border.capacity_at_flow.b_to_a;
}

export type ZoneAnchor = Pick<Zone, 'id' | 'label' | 'longitude' | 'latitude'>;

// Geometry IDs predate the private feed. Only SE3, SE4 and DK2 already match.
const mapIds: Record<string, string> = {
  SE1: 'SE_1', SE2: 'SE_2', NO1: 'NO_1', NO3: 'NO_3', NO4: 'NO_4',
  DK1: 'DK_1', DE: 'DE_LU'
};
export const geometryZone = (id: string) => mapIds[id] ?? id;
export const liveZone = (id: string) =>
  Object.keys(mapIds).find(key => mapIds[key] === id) ?? id;

export function priceSource(series: LiveSeries, start: string) {
  return series.fallback_starts?.includes(start) ? 'elprisetjustnu' : series.source;
}

export function liveMap(anchors: ZoneAnchor[], snapshot: LiveSnapshot | null, now: number): MapSnapshot {
  const zones = anchors.map(({ id, label, longitude, latitude }) => {
    const zone = snapshot?.zones.find(z => geometryZone(z.id) === id);
    const point = zone && at(zone.price, now);
    const price = point && zone ? {
      ...point, unit: 'EUR/MWh', source: priceSource(zone.price, point.start) ?? '', quality: zone.price.status
    } : undefined;
    return { id, label, longitude, latitude, price };
  });
  const borders = (snapshot?.borders ?? []).filter(b => !b.link).map(b => ({
    id: b.a + '-' + b.b, a: geometryZone(b.a), b: geometryZone(b.b),
    canonicalA: b.a, canonicalB: b.b,
    capacity: capacityOf(b.flow, maximumInFlowDirection(b), 'nordic'),
    flow: {
      value: b.flow?.mw ?? null, unit: 'MW', start: b.flow?.at ?? '', end: '',
      source: b.flow_source ?? '', quality: b.flow ? 'reported' : 'missing'
    }
  }));
  return { zones, borders };
}
