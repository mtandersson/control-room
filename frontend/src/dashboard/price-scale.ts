import type { Capacity } from './model';
import { DARK } from './theme.ts';
import type { Theme } from './theme.ts';

export type PriceScale = { color: (value: number|null|undefined) => string; bins: { color: string; label: string }[] };

export type ScaleMode = 'relative'|'fixed';
/** €/MWh, one limit between each pair of colours. Below zero has a colour of
 * its own, and the top one is left for expensive hours: roughly one in nine of
 * 2026 in Denmark, Germany, SE3, SE4 and NO2. */
export const FIXED_LIMITS = [0, 40, 80, 120, 200];

/** Relative steps are placed at the quantiles of the prices on screen, so that
 * small differences stay visible on a flat day. Fixed ones give one price the
 * same colour at any time. The legend shows the limits. */
export function priceScale(values: number[], theme: Pick<Theme, 'prices'|'noPrice'> = DARK, mode: ScaleMode = 'relative'): PriceScale {
  // Cheapest to most expensive.
  const all = theme.prices;
  if (mode === 'fixed') return stepped(FIXED_LIMITS, all, theme.noPrice);
  const sorted = values.filter(Number.isFinite).sort((a, b) => a - b);
  // Compare whole euros, as the tags on the map show them.
  const whole = sorted.map(Math.round);
  let limits = [...new Set(all.slice(1).map((_, i) => whole[Math.floor((i + 1) * whole.length / all.length)]))]
    .filter(limit => limit > whole[0]);
  // Most zones on one price must not hide the ones that differ.
  if (!limits.length) limits = [...new Set(whole)].slice(1, all.length);
  // With fewer limits than colours, keep the ends of the scale.
  const colors = limits.length === 0 ? [all[2]]
    : Array.from({ length: limits.length + 1 }, (_, i) => all[Math.round(i * (all.length - 1) / limits.length)]);
  const scale = stepped(limits, colors, theme.noPrice);
  return sorted.length ? scale : { ...scale, bins: [] };
}

function stepped(limits: number[], colors: string[], noPrice: string): PriceScale {
  const color = (value: number|null|undefined) =>
    value == null ? noPrice : colors[limits.filter(limit => Math.round(value) >= limit).length];
  const label = (i: number) => limits.length === 0 ? 'All prices'
    : i === 0 ? `under ${limits[0]}` : i === limits.length ? `${limits[i - 1]}+` : `${limits[i - 1]}–${limits[i]}`;
  return { color, bins: colors.map((c, i) => ({ color: c, label: label(i) })) };
}

/** Flow against the maximum in its own direction. Undefined when either is
 * missing, so no share is ever guessed. It can exceed 100 %. */
export function capacityOf(flow: { mw: number }|null, maximum: number|null, kind: Capacity['kind']): Capacity|undefined {
  return flow && maximum != null && maximum > 0
    ? { mw: maximum, kind, share: Math.round(Math.abs(flow.mw) / maximum * 100) }
    : undefined;
}
/** How full a connection is: the arrow takes its colour from this. */
export const loadLevel = (share: number|undefined): 'normal'|'warn'|'full' =>
  share === undefined || share < 70 ? 'normal' : share < 90 ? 'warn' : 'full';
/** SE_1 to SE1, DE_LU to DE, IT_NORD to IT N. */
export const shortZone = (id: string) => id.replace(/^(SE|NO|DK)_/, '$1').replace('DE_LU', 'DE').replace('IE_SEM', 'IE').replace('IT_', 'IT ');
/** The synchronous area a zone's frequency comes from. */
export const gridArea = (zone: string) =>
  // Grids of their own, whose frequency is not read.
  ['IS', 'CY'].includes(zone) ? null : /^(SE|NO|DK2|FI)/.test(zone) ? 'NSA' : zone === 'GB' ? 'GBSA' : zone === 'IE_SEM' ? 'ISA' : 'CESA';
// Effective zoom accounts for the larger labels on wall displays.
export const ALL_FLOWS_ZOOM = 6;
export function isMinorFlow(mw: number|null, share: number|undefined, zoom: number) {
  if (zoom >= ALL_FLOWS_ZOOM) return false;
  if (mw === null) return true;
  const magnitude = Math.abs(mw);
  if (zoom < 4.5) return magnitude < 1500 && !(magnitude >= 900 && (share ?? 0) >= 90);
  const minimum = zoom < 5.3 ? 700 : 250;
  return magnitude < minimum && !(magnitude > 50 && (share ?? 0) >= 70);
}
