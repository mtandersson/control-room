/** Convert a schematic geographic path or boundary/gap anchor to one projected
 * link contract, shared by arrows, labels and panel positioning. The camera
 * adapter owns projection; this module has no MapLibre or DOM dependency. */
import { screenGlyph } from './flow-anchors.ts';
import type { Coordinate, FlowAnchor, ScreenGlyph } from './flow-anchors.ts';
import { atLeast, halfway } from './flow-layout.ts';
import type { Placed } from './flow-layout.ts';

export type LinkProjection = {
  project: (coordinate: Coordinate) => Coordinate;
  unproject: (pixel: Coordinate) => Coordinate;
};
export type ProjectedLink = {
  midpoint: Coordinate;
  pixel: Coordinate;
  path: Coordinate[];
  head: Coordinate;
  bearing: number;
  kind: ScreenGlyph['kind'];
  placement: 'file' | FlowAnchor['kind'];
};
type ScreenLink = {
  center: Coordinate;
  points: Coordinate[];
  head: Coordinate;
  bearing: number;
  kind: ProjectedLink['kind'];
  placement: ProjectedLink['placement'];
};

/** A hand-placed path has priority. Compute the polygon anchor lazily only
 * when that pair is absent from the editable file. File paths and automatic
 * glyphs intentionally retain their different lengths and head positions. */
export function projectLink(
  { project, unproject }: LinkProjection,
  placed: Placed | null,
  fallback: () => FlowAnchor | null,
  value: number | null,
  display: number,
): ProjectedLink | null {
  let screen: ScreenLink;
  if (placed) {
    const points = atLeast(placed.path.map(project), 34 * display);
    // The pinned file is validated by flow-layout tests. Still do not build
    // a line from an absent segment or non-finite viewport coordinates.
    if (points.length < 2 || !points.every((p) => p.every(Number.isFinite))) return null;
    const center = placed.label ? project(placed.label) : halfway(points);
    if (!center.every(Number.isFinite)) return null;
    const [from, to] = points.slice(-2);
    screen = {
      center,
      points,
      head: to,
      bearing: (Math.atan2(to[1] - from[1], to[0] - from[0]) * 180) / Math.PI,
      kind: value === null ? 'missing' : value === 0 ? 'zero' : 'arrow',
      placement: 'file',
    };
  } else {
    const anchor = fallback();
    if (!anchor) return null;
    const glyph = screenGlyph(anchor, project, value);
    if (!glyph) return null;
    screen = {
      center: glyph.center,
      points: [glyph.start, glyph.end],
      head: glyph.head,
      bearing: glyph.bearing,
      kind: glyph.kind,
      placement: anchor.kind,
    };
  }
  const midpoint = unproject(screen.center);
  // Zero is a dot, not even a short line. The degenerate path reserves its
  // location for label collision avoidance; the renderer draws only the dot.
  const zero = screen.kind === 'zero';
  return {
    midpoint,
    pixel: screen.center,
    path: zero ? [midpoint, midpoint] : screen.points.map(unproject),
    head: zero ? midpoint : unproject(screen.head),
    bearing: screen.bearing,
    kind: screen.kind,
    placement: screen.placement,
  };
}
