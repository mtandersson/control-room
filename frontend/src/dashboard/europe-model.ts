import type { MapSnapshot } from './model';
import type { FlowSeries } from './balance';
import { liveZone } from './live-model.ts';
import { capacityOf } from './price-scale.ts';

export type CapacityKind = 'nordic'|'core'|'ntc'|'offered';
export type Maximum = { at: string; a_to_b: number|null; b_to_a: number|null };
export type EuropeBorder = { a: string; b: string; flow: { at: string; mw: number; source?: string }|null; flow_status: string; capacity_kind: CapacityKind|null; capacity_now: Maximum|null; capacity_at_flow: Maximum|null };
export type EuropeZone = { id: string; label: string; longitude: number; latitude: number; status: 'ok'|'stale'|'pending'|'unavailable'|'none'; price: { start: string; end: string; value: number }|null; source?: string; note?: string };
export type EuropeSnapshot = {
  mode: 'private-live-europe'; generated_at: string;
  /** Set when an earlier time was asked for. */
  at: string|null;
  progress: { keyed: boolean; read: number; failed: number; total: number };
  zones: EuropeZone[]; borders: EuropeBorder[];
  series_zone: string|null;
  /** Set when the series is not ENTSO-E's. */
  series_source?: string;
  series: { start: string; end: string; value: number }[];
  /** Flows on each border of `series_zone`. */
  flow_series: FlowSeries[];
  sources: { attribution: string; terms: string; source: string }[];
};
export const capacityName: Record<CapacityKind, string> = { nordic: 'Flow-based max, Nordic', core: 'Flow-based max, Core', ntc: 'Day-ahead NTC', offered: 'Offered day-ahead' };

/** Set when the newest capacity is older than the running hour. */
export function outdatedCapacity(border: EuropeBorder, generatedAt: string): string|null {
  const at = border.capacity_now?.at;
  return at && Date.parse(generatedAt) - Date.parse(at) >= 3600_000 ? at : null;
}
/** Maximum in the direction the power moved, at the time it was measured. */
export function maximumAlongFlow(border: EuropeBorder): number|null {
  if (!border.flow || !border.capacity_at_flow) return null;
  return border.flow.mw >= 0 ? border.capacity_at_flow.a_to_b : border.capacity_at_flow.b_to_a;
}
/** Flow as a share of that maximum, in percent. */
export function shareOfMaximum(border: EuropeBorder): number|null {
  const maximum = maximumAlongFlow(border);
  return border.flow && maximum != null && maximum > 0 ? Math.round(Math.abs(border.flow.mw) / maximum * 100) : null;
}
/** Largest flows first, then connections without a reading by name. */
export function orderedBorders(borders: EuropeBorder[], zone: string|null): EuropeBorder[] {
  const size = (b: EuropeBorder) => b.flow ? Math.abs(b.flow.mw) : -1;
  return borders.filter(b => !zone || b.a === zone || b.b === zone)
    .sort((x, y) => size(y) - size(x) || (x.a + x.b).localeCompare(y.a + y.b));
}
/** A zone's connections, preferring a Swedish reading of the same pair, which
 * the map shows too. */
export function zoneConnections(europe: EuropeSnapshot, map: MapSnapshot, zone: string) {
  return orderedBorders(europe.borders, zone).map(b => {
    const se = map.borders.find(m => m.flow.value !== null && (m.a === b.a && m.b === b.b || m.a === b.b && m.b === b.a));
    if (!se) return { a: b.a, b: b.b, mw: b.flow?.mw ?? null, at: b.flow?.at ?? null, source: b.flow?.source ?? 'entsoe' };
    return { a: se.a, b: se.b, mw: se.flow.value, at: se.flow.start, source: se.flow.source };
  });
}
/** Adds the rest of Europe to the Swedish map. A Swedish reading, which is
 * more detailed, wins over the overview for the same zone or connection.
 * Connections without a measured flow are left off, not drawn as zero. */
/** Elexon's index arrives after its half hour, and the server keeps the newest
 * for three hours; every other price stands for the interval it names. */
export const expired = (zone: EuropeZone, now: number) =>
  !!zone.price && Date.parse(zone.price.end) + (zone.source === 'elexon' ? 3 * 3600_000 : 0) <= now;
export function withEurope(map: MapSnapshot, europe: EuropeSnapshot | null, now?: number): MapSnapshot {
  if (!europe) return map;
  // Read from ENTSO-E or through Rebase; the source list says which.
  const source = 'entsoe';
  // Shown as the present, a price whose interval has ended is not one: the
  // overview may be old, since its last refresh failed or the page slept.
  const prices = new Map(europe.zones.flatMap(z => z.price && !(now !== undefined && expired(z, now)) ? [[z.id, { ...z.price, unit: 'EUR/MWh', source: z.source ?? source, quality: z.status }]] : []));
  const pair = (a: string, b: string) => [a, b].sort().join('|');
  const measured = new Set(map.borders.filter(b => b.flow.value !== null).map(b => pair(b.a, b.b)));
  const added = europe.borders.flatMap(b => b.flow && !measured.has(pair(b.a, b.b)) ? [{ id: `${b.a}-${b.b}`, a: b.a, b: b.b,
    canonicalA: liveZone(b.a), canonicalB: liveZone(b.b),
    flow: { value: Math.round(b.flow.mw), unit: 'MW', start: b.flow.at, end: '', source: b.flow.source ?? source, quality: 'reported' },
    capacity: b.capacity_kind ? capacityOf(b.flow, maximumAlongFlow(b), b.capacity_kind) : undefined }] : []);
  const replaced = new Set(added.map(b => pair(b.a, b.b)));
  return {
    zones: map.zones.map(z => z.price?.value != null ? z : { ...z, price: prices.get(z.id) ?? z.price }),
    borders: [...map.borders.filter(b => !replaced.has(pair(b.a, b.b))), ...added],
  };
}
