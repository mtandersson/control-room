import { loadLevel } from './price-scale.ts';
import { formatValue } from './model.ts';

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
