import type { Capacity } from './model';

// Cheapest to most expensive. The order also differs in lightness, so it does
// not rely on hue alone.
const COLORS = ['#1f5f8b', '#3f83ad', '#8fb6c9', '#e8d9b0', '#e2a15a', '#b4472f'];
export const NO_PRICE = '#233240';
export type PriceScale = { color: (value: number|null|undefined) => string; bins: { color: string; label: string }[] };

/** Colour steps placed at the quantiles of the prices on screen, so that small
 * differences stay visible on a flat day. The legend shows the limits. */
export function priceScale(values: number[]): PriceScale {
  const sorted = values.filter(Number.isFinite).sort((a, b) => a - b);
  // Compare whole euros, as the tags on the map show them.
  const whole = sorted.map(Math.round);
  let limits = [...new Set(COLORS.slice(1).map((_, i) => whole[Math.floor((i + 1) * whole.length / COLORS.length)]))]
    .filter(limit => limit > whole[0]);
  // Most zones on one price must not hide the ones that differ.
  if (!limits.length) limits = [...new Set(whole)].slice(1, COLORS.length);
  // With fewer limits than colours, keep the ends of the scale.
  const colors = limits.length === 0 ? [COLORS[2]]
    : Array.from({ length: limits.length + 1 }, (_, i) => COLORS[Math.round(i * (COLORS.length - 1) / limits.length)]);
  const color = (value: number|null|undefined) =>
    value == null ? NO_PRICE : colors[limits.filter(limit => Math.round(value) >= limit).length];
  const label = (i: number) => limits.length === 0 ? 'All prices'
    : i === 0 ? `under ${limits[0]}` : i === limits.length ? `${limits[i - 1]}+` : `${limits[i - 1]}–${limits[i]}`;
  return { color, bins: sorted.length ? colors.map((c, i) => ({ color: c, label: label(i) })) : [] };
}

/** Flow against the maximum in its own direction. Undefined when either is
 * missing, so no share is ever guessed. It can exceed 100 %. */
export function capacityOf(flow: { mw: number }|null, maximum: number|null, kind: Capacity['kind']): Capacity|undefined {
  return flow && maximum != null && maximum > 0
    ? { mw: maximum, kind, share: Math.round(Math.abs(flow.mw) / maximum * 100) }
    : undefined;
}
export const loadColor = (share: number) => share >= 90 ? '#ff8a6b' : share >= 70 ? '#f2c14e' : '#9fd0f2';
