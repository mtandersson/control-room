import type { CapacityKind, EuropeBorder, EuropeSnapshot, EuropeZone, ZoneAnchor } from '../api/generated/types.gen';
import type { Capacity, MapSnapshot } from './model';
import { gridArea } from './price-scale.ts';

/** Values that name no source: read there or through Rebase, as the source list
 * says. */
export const ENTSOE = 'entsoe';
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
export type BorderColumn = 'connection' | 'flow' | 'spread' | 'value' | 'then' | 'latest';
export type BorderOrder = { column: BorderColumn; direction: 'ascending' | 'descending' };
export const largestFlows: BorderOrder = { column: 'flow', direction: 'descending' };

export const flowValue = (b: EuropeBorder) =>
  b.flow && b.price_spread != null ? b.price_spread * Math.abs(b.flow.mw) : null;

function metric(b: EuropeBorder, column: Exclude<BorderColumn, 'connection'>): number|null {
  switch (column) {
    case 'flow': return b.flow ? Math.abs(b.flow.mw) : null;
    case 'spread': return b.price_spread;
    case 'value': return flowValue(b);
    case 'then': return maximumAlongFlow(b);
    case 'latest': return b.capacity_kind ? b.capacity_now?.a_to_b ?? null : null;
  }
}

/** Default: largest measured flow first. Missing readings always follow actual
 * values, and ties keep their original alphabetical connection order. */
export function orderedBorders(borders: EuropeBorder[], zone: string|null, order: BorderOrder = largestFlows): EuropeBorder[] {
  const sign = order.direction === 'ascending' ? 1 : -1;
  return borders.filter(b => !zone || b.a === zone || b.b === zone).sort((x, y) => {
    const byName = () => (x.a + x.b).localeCompare(y.a + y.b);
    if (order.column === 'connection') return sign * byName();
    const a = metric(x, order.column), b = metric(y, order.column);
    if (a == null || b == null) return Number(a == null) - Number(b == null) || byName();
    return sign * (a - b) || byName();
  });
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
    borders: (europe?.borders ?? []).flatMap(b => b.flow ? [{ id: b.id ?? `${b.a}-${b.b}`, a: b.a, b: b.b,
      rawFlowMw: b.flow.mw,
      ...(b.observed_peak && { observedPeak: b.observed_peak }),
      flow: { value: Math.round(b.flow.mw), unit: 'MW', start: b.flow.at, end: '', source: b.flow.source ?? ENTSOE, quality: 'reported' },
      capacity: capacityOf(b) }] : []),
  };
}
