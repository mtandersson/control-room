import type { MapSnapshot, Border } from './model';

/** Size of text and arrows relative to an ordinary window. The normal map only
 * grows on windows larger than 2560 × 1440; the wall view is read from across a
 * room, so it follows the screen from the start. */
export function displayScale(width: number, height: number, wall: boolean): number {
  const fit = wall ? Math.min(width / 1920, height / 1080) * 1.35 : Math.min(width / 2560, height / 1440);
  return Math.round(Math.min(4, Math.max(1, fit)) * 100) / 100;
}

const HOUR = 3_600_000;
/** Measurements normally trail by up to a couple of hours; past this they no
 * longer describe the present. */
export const isOld = (at: string, now: number, hours = 3) => now - Date.parse(at) > hours * HOUR;

const NORDIC = /^(SE|NO|DK|FI)/;
/** The Nordic connections closest to their capacity, fullest first. Those
 * without a known share are left out rather than guessed. */
export function fullestConnections(map: MapSnapshot, count: number): Border[] {
  return map.borders
    .filter(b => b.flow.value && b.capacity?.share !== undefined && (NORDIC.test(b.a) || NORDIC.test(b.b)))
    .sort((x, y) => y.capacity!.share! - x.capacity!.share! || Math.abs(y.flow.value!) - Math.abs(x.flow.value!))
    .slice(0, count);
}

export type Bar = { x: number; y: number; width: number; height: number; value: number };
/** Today's prices as bars in a box of the given size. The baseline is zero, or
 * the lowest price when that is negative. */
export function priceBars(points: { start: string; end: string; value: number }[], from: number, to: number, width: number, height: number): Bar[] {
  const today = points.filter(p => Date.parse(p.end) > from && Date.parse(p.start) < to);
  const high = Math.max(1, ...today.map(p => p.value)), low = Math.min(0, ...today.map(p => p.value));
  const x = (ms: number) => (Math.min(to, Math.max(from, ms)) - from) / (to - from) * width;
  const y = (value: number) => (high - value) / (high - low) * height;
  return today.map(p => {
    const left = x(Date.parse(p.start)), top = Math.min(y(p.value), y(0)), tall = Math.abs(y(p.value) - y(0));
    return { x: left, y: top, width: x(Date.parse(p.end)) - left, height: Math.max(0.5, tall), value: p.value };
  });
}
