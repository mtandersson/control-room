import { DARK } from './theme.ts';
import type { Theme } from './theme.ts';

export type ColourStop = { value: number; color: string; label: string; position: number };
export type ContinuousScale = { color: (value: number | null | undefined) => string; stops: ColourStop[] };
export type PriceScale = ContinuousScale;
export type ScaleMode = 'relative' | 'fixed';
// Preserve the familiar fixed thresholds as colour anchors; the first
// interval extends equally far below zero. Values outside clamp to the ends.
export const FIXED_LIMITS = [-40, 0, 40, 80, 120, 200];

/** Interpolate exactly the same sRGB channels as the CSS legend. */
function blend(a: string, b: string, fraction: number): string {
  const rgb = (color: string) => [1, 3, 5].map((i) => parseInt(color.slice(i, i + 2), 16));
  const right = rgb(b);
  return (
    '#' +
    rgb(a)
      .map((value, i) =>
        Math.round(value + (right[i] - value) * fraction)
          .toString(16)
          .padStart(2, '0'),
      )
      .join('')
  );
}
function continuous(stops: ColourStop[], missing: string): ContinuousScale {
  return {
    stops,
    color: (value) => {
      if (value == null || !Number.isFinite(value) || !stops.length) return missing;
      if (value <= stops[0].value) return stops[0].color;
      const upper = stops.findIndex((stop) => value <= stop.value);
      if (upper < 0) return stops.at(-1)!.color;
      const a = stops[upper - 1],
        b = stops[upper];
      return blend(a.color, b.color, (value - a.value) / (b.value - a.value));
    },
  };
}

/** Relative anchors retain the whole-euro quantiles on the shown frame, but
 * interpolate continuously between them. Rank spacing in the legend keeps
 * nearby price quantiles legible; fixed spacing is proportional to euros. */
export function priceScale(
  values: number[],
  theme: Pick<Theme, 'prices' | 'noPrice'> = DARK,
  mode: ScaleMode = 'relative',
): PriceScale {
  const all = theme.prices;
  const whole = values
    .filter(Number.isFinite)
    .map(Math.round)
    .sort((a, b) => a - b);
  if (mode === 'relative' && !whole.length)
    return {
      stops: [],
      color: (value) => (value == null || !Number.isFinite(value) ? theme.noPrice : all[2]),
    };
  let anchors =
    mode === 'fixed'
      ? FIXED_LIMITS
      : [
          ...new Set([
            whole[0],
            ...all.slice(1).map((_, i) => whole[Math.floor(((i + 1) * whole.length) / all.length)]),
            whole.at(-1)!,
          ]),
        ];
  // Retain distinct tails even when repeated prices collapse the quantiles.
  if (mode === 'relative' && anchors.length > all.length)
    anchors = [...anchors.slice(0, all.length - 1), anchors.at(-1)!];
  const last = anchors.length - 1;
  return continuous(
    anchors.map((value, i) => ({
      value,
      color: all[last === 0 ? 2 : Math.round((i * (all.length - 1)) / last)],
      label: last === 0 ? String(value) : i === 0 ? `≤${value}` : i === last ? `≥${value}` : String(value),
      position:
        last === 0
          ? 50
          : mode === 'fixed'
            ? ((value - anchors[0]) * 100) / (anchors[last] - anchors[0])
            : (i * 100) / last,
    })),
    theme.noPrice,
  );
}

/** Directional utilization is not price. A comparable reported limit or
 * observed peak supplies the share; unknown reference retains the plain
 * arrow. Retain the 70/90 severity thresholds and clamp only colour, not %.
 */
export function flowScale(theme: Pick<Theme, 'arrow' | 'warn' | 'full'>): ContinuousScale {
  return continuous(
    [
      { value: 0, label: '0%', position: 0, color: theme.arrow },
      { value: 70, label: '70%', position: (70 / 90) * 100, color: theme.warn },
      { value: 90, label: '90%+', position: 100, color: theme.full },
    ],
    theme.arrow,
  );
}
/** Both the solid line and head use the same whole-percent colour. */
export function flowColourIndex(share: number | undefined): number {
  return share === undefined || !Number.isFinite(share) || share < 0 ? 0 : Math.min(90, Math.round(share));
}
/** Existing severity thresholds govern labels/widths, not the colour gradient. */
export const loadLevel = (share: number | undefined): 'normal' | 'warn' | 'full' =>
  share === undefined || share < 70 ? 'normal' : share < 90 ? 'warn' : 'full';
export { shortZone } from './zone-display.ts';
export { gridArea } from './frequency-model.ts';
// Effective zoom accounts for the larger labels on wall displays.
export const ALL_FLOWS_ZOOM = 6;
export function isMinorFlow(mw: number | null, share: number | undefined, zoom: number) {
  if (zoom >= ALL_FLOWS_ZOOM) return false;
  if (mw === null) return true;
  const magnitude = Math.abs(mw);
  if (zoom < 4.5) return magnitude < 1500 && !(magnitude >= 900 && (share ?? 0) >= 90);
  const minimum = zoom < 5.3 ? 700 : 250;
  return magnitude < minimum && !(magnitude > 50 && (share ?? 0) >= 70);
}
