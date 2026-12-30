/** Hand-placed flow arrows for the live map. The file to edit is
 * assets/flow-arrows.json; see docs/flow-arrows.md. */
import type { Coordinate } from './flow-anchors';

export type ArrowEntry = { a: string; b: string; path: number[][]; label?: number[] };
/** Where a zone's name and price sit, when not at the zone's own point. */
export type ZoneEntry = { zone: string; at: number[] };
export type MapLayout = { zones: ZoneEntry[]; borders: ArrowEntry[] };
export type Placed = { path: Coordinate[]; label: Coordinate|null };
const pair = (a: string, b: string) => [a, b].sort().join('|');

export function arrowLayout(entries: ArrowEntry[]) {
  const byPair = new Map(entries.map(e => [pair(e.a, e.b), e]));
  /** The path in the direction the power moves, or null for the automatic glyph.
   * A negative value means from b to a, as the border is named by the caller. */
  return (a: string, b: string, value: number|null): Placed|null => {
    const entry = byPair.get(pair(a, b));
    if (!entry) return null;
    const from = value !== null && value < 0 ? b : a;
    const path = entry.path.map(p => [p[0], p[1]] as Coordinate);
    if (from !== entry.a) path.reverse();
    return { path, label: entry.label ? [entry.label[0], entry.label[1]] : null };
  };
}

/** Zones with their tag moved to the place given in the file. */
export function placeZones<Z extends { id: string; longitude: number; latitude: number }>(zones: Z[], entries: ZoneEntry[]): Z[] {
  const byZone = new Map(entries.map(e => [e.zone, e.at]));
  return zones.map(zone => {
    const at = byZone.get(zone.id);
    return at ? { ...zone, longitude: at[0], latitude: at[1] } : zone;
  });
}

/** The point halfway along a screen path, where the figure sits. */
export function halfway(points: Coordinate[]): Coordinate {
  const lengths = points.slice(1).map((p, i) => Math.hypot(p[0] - points[i][0], p[1] - points[i][1]));
  let left = lengths.reduce((sum, l) => sum + l, 0) / 2;
  for (let i = 0; i < lengths.length; i++) {
    if (left <= lengths[i] && lengths[i] > 0) {
      const t = left / lengths[i];
      return [points[i][0] + (points[i + 1][0] - points[i][0]) * t, points[i][1] + (points[i + 1][1] - points[i][1]) * t];
    }
    left -= lengths[i];
  }
  return points[0];
}

/** Stretch a path that would be too short to read when zoomed out. */
export function atLeast(points: Coordinate[], minimum: number): Coordinate[] {
  if (points.length !== 2) return points;
  const [[ax, ay], [bx, by]] = points, length = Math.hypot(bx - ax, by - ay);
  if (length === 0 || length >= minimum) return points;
  const grow = (minimum / length - 1) / 2, dx = (bx - ax) * grow, dy = (by - ay) * grow;
  return [[ax - dx, ay - dy], [bx + dx, by + dy]];
}
