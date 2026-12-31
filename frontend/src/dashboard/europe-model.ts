import type { Capacity, MapSnapshot } from './model';
import type { FlowSeries } from './balance';
import type { LivePoint, Maximum, ZoneAnchor } from './live-model';
import { gridArea } from './price-scale.ts';

/** Values that name no source: read there or through Rebase, as the source list
 * says. */
export const ENTSOE = 'entsoe';
export type CapacityKind = 'nordic'|'core'|'ntc'|'offered';
export type EuropeBorder = { price_spread?: number|null; a: string; b: string; flow: { at: string; mw: number; source?: string }|null; flow_status: string; capacity_kind: CapacityKind|null; capacity_now: Maximum|null; capacity_at_flow: Maximum|null };
export type EuropeZone = { id: string; label: string; longitude: number; latitude: number; status: 'ok'|'stale'|'pending'|'unavailable'|'none'; price: { start: string; end: string; value: number }|null; source?: string; note?: string };
type Credit = { attribution: string; terms: string; source: string };
export type EuropeSnapshot = {
  mode: 'private-live-europe'; generated_at: string; next_change_ms: number;
  /** Set when an earlier time was asked for. */
  at: string|null;
  progress: { keyed: boolean; read: number; failed: number; total: number };
  zones: EuropeZone[]; borders: EuropeBorder[];
  series_zone: string|null;
  /** Set when the series is not ENTSO-E's. */
  series_source?: string;
  series: LivePoint[];
  /** Flows on each border of `series_zone`. */
  flow_series: FlowSeries[];
  sources: Credit[];
  /** The latest exchange rate of each currency that prices are converted from. */
  rates: { currency: string; per_euro: number; date: string; status: string; source: Credit }[];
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
/** Direct current within one synchronous area. */
const CABLES = ['GR-IT_SUD', 'IT_CSUD-IT_SARD', 'IT_CSUD-ME'];
/** Whether the capacity only limits what may be traded. Power sold between other
 * zones also passes an alternating-current border, so the flow can be several
 * times its NTC without anything being full. Direct current goes where it is
 * sent, and so does all of it between two synchronous areas. */
export const isTradeLimit = (b: EuropeBorder) => (b.capacity_kind === 'ntc' || b.capacity_kind === 'offered')
  && gridArea(b.a) === gridArea(b.b) && !CABLES.includes(`${b.a}-${b.b}`);
/** Flow as a share of that maximum, in percent, where they can be compared. */
export function shareOfMaximum(border: EuropeBorder): number|null {
  if (isTradeLimit(border)) return null;
  const maximum = maximumAlongFlow(border);
  return border.flow && maximum != null && maximum > 0 ? Math.round(Math.abs(border.flow.mw) / maximum * 100) : null;
}
/** The maximum along the flow, unless it is missing or zero. */
function capacityOf(b: EuropeBorder): Capacity|undefined {
  const mw = maximumAlongFlow(b), share = shareOfMaximum(b);
  return b.capacity_kind && mw !== null && mw > 0 ? { mw, kind: b.capacity_kind, ...(share !== null && { share }) } : undefined;
}
/** Largest flows first, then connections without a reading by name. */
export function orderedBorders(borders: EuropeBorder[], zone: string|null): EuropeBorder[] {
  const size = (b: EuropeBorder) => b.flow ? Math.abs(b.flow.mw) : -1;
  return borders.filter(b => !zone || b.a === zone || b.b === zone)
    .sort((x, y) => size(y) - size(x) || (x.a + x.b).localeCompare(y.a + y.b));
}
/** Elexon's index arrives after its half hour, and the server keeps the newest
 * for three hours; every other price stands for the interval it names. */
export const expired = (zone: EuropeZone, now: number) =>
  !!zone.price && Date.parse(zone.price.end) + (zone.source === 'elexon' ? 3 * 3600_000 : 0) <= now;
/** The zones with their prices, and the connections with a measured flow: one
 * without is left off, not drawn as zero. Shown as the present at `now`, a price
 * whose interval has ended is not one: the answer may be old, since the last
 * read failed or the page slept. */
export function europeMap(anchors: ZoneAnchor[], europe: EuropeSnapshot|null, now?: number): MapSnapshot {
  const known = new Map(europe?.zones.map(z => [z.id, z]));
  return {
    zones: anchors.map(({ id, label, longitude, latitude }) => {
      const zone = known.get(id), place = { id, label, longitude, latitude };
      if (!zone?.price || now !== undefined && expired(zone, now)) return place;
      return { ...place, price: { ...zone.price, unit: 'EUR/MWh', source: zone.source ?? ENTSOE, quality: zone.status } };
    }),
    borders: (europe?.borders ?? []).flatMap(b => b.flow ? [{ id: `${b.a}-${b.b}`, a: b.a, b: b.b,
      flow: { value: Math.round(b.flow.mw), unit: 'MW', start: b.flow.at, end: '', source: b.flow.source ?? ENTSOE, quality: 'reported' },
      capacity: capacityOf(b) }] : []),
  };
}
