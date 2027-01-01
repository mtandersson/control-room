import { loadLevel } from './price-scale.ts';
import { formatValue, type Border } from './model.ts';

export type Direction = 'import' | 'export' | 'zero' | 'unknown';

/** A capacity percentage describes the measured direction, not a common MW scale.
 * Positive flow runs from a to b; from the selected zone's perspective exports
 * are positive and imports negative. Each half of the bar represents 100% of
 * that direction's corresponding maximum. The printed share is never clamped. */
export function connectionCapacity(zone: string, a: string, b: string, flow: number|null, share: number|undefined) {
  const signed = flow === null || !Number.isFinite(flow) ? null : zone === a ? flow : zone === b ? -flow : null;
  const direction: Direction = signed === null ? 'unknown' : signed === 0 ? 'zero' : signed < 0 ? 'import' : 'export';
  const known = signed !== null && share !== undefined && Number.isFinite(share) && share >= 0 ? share : undefined;
  return {
    direction,
    fromTo: direction === 'import' ? 'from' : direction === 'export' ? 'to' : 'with',
    // Width as a percentage of the entire diverging track, not of its half.
    width: direction === 'import' || direction === 'export' ? Math.min(100, known ?? 0) / 2 : 0,
    share: known,
    level: loadLevel(known),
  };
}

/** Retain the whole-MW labels for ordinary flows but don't turn a measured
 * sub-MW flow into an apparent zero. */
export function connectionMagnitude(flow: number|null): string {
  if (flow === null || !Number.isFinite(flow)) return '–';
  const mw = Math.abs(flow);
  return mw > 0 && mw < 0.001 ? '<0.001' : formatValue(mw < 1 ? mw : Math.round(mw));
}

export type ConnectionScale = 'mw' | 'observed' | 'capacity';

/** All rows on the displayed panel share one absolute MW denominator,
 * rounded up to a legible 1/2/5 × power of ten. No rated capacity required. */
export function commonMwScale(flows: (number|null)[]): number {
  const max = flows.reduce<number>((peak, mw) => mw !== null && Number.isFinite(mw) ? Math.max(peak, Math.abs(mw)) : peak, 0);
  if (!max) return 1;
  const power = 10 ** Math.floor(Math.log10(max));
  const step = [1, 2, 5, 10].find(step => step * power >= max) ?? 10;
  return Math.max(0.001, step * power);
}

export function connectionBar(mode: ConnectionScale, zone: string, a: string, b: string,
  flow: number|null, capacityShare: number|undefined, maxMw: number, peak: number|null|undefined) {
  const direction = connectionCapacity(zone, a, b, flow, capacityShare);
  if (mode === 'capacity') return direction;
  const magnitude = flow !== null && Number.isFinite(flow) ? Math.abs(flow) : null;
  const denominator = mode === 'mw' ? maxMw : peak;
  const ratio = magnitude !== null && denominator != null && Number.isFinite(denominator) && denominator > 0
    ? magnitude * 100 / denominator : undefined;
  return {
    ...direction,
    width: direction.direction === 'import' || direction.direction === 'export' ? Math.min(100, ratio ?? 0) / 2 : 0,
    share: mode === 'observed' ? ratio === undefined ? undefined : Math.round(ratio) : direction.share,
    // Observed peaks are neither rated limits nor loading alarms.
    level: mode === 'observed' ? 'normal' as const : direction.level,
  };
}

export function observedFor(b: Border) {
  const flow = b.rawFlowMw ?? b.flow.value;
  return flow === null || flow === 0 ? null : flow > 0 ? b.observedPeak?.a_to_b : b.observedPeak?.b_to_a;
}

export function observedShare(b: Border) {
  const peak = observedFor(b)?.mw;
  const flow = b.rawFlowMw ?? b.flow.value;
  return flow != null && peak != null && peak > 0 ? Math.round(Math.abs(flow) * 100 / peak) : undefined;
}
