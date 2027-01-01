import { screenGlyph, type Coordinate, type FlowAnchor, type ScreenGlyph } from './flow-anchors.ts';
import { atLeast, halfway, type Placed } from './flow-layout.ts';

type Projection = (point: Coordinate) => Coordinate;

export type ProjectedLink = {
  placement: 'file' | FlowAnchor['kind'];
  kind: ScreenGlyph['kind'];
  bearing: number;
  pixel: Coordinate;
  midpoint: Coordinate;
  path: Coordinate[];
  head: Coordinate;
};

export function projectFlow(
  placed: Placed | null,
  fallback: () => FlowAnchor | null,
  value: number | null,
  display: number,
  project: Projection,
  unproject: Projection,
): ProjectedLink | null {
  let placement: ProjectedLink['placement'];
  let kind: ProjectedLink['kind'];
  let points: Coordinate[];
  let center: Coordinate;
  let head: Coordinate;
  let bearing: number;

  if (placed) {
    // arrowLayout already oriented the whole path. Only its last leg sets the bearing.
    placement = 'file';
    points = atLeast(placed.path.map(project), 34 * display);
    center = placed.label ? project(placed.label) : halfway(points);
    const [from, to] = points.slice(-2);
    head = to;
    bearing = (Math.atan2(to[1] - from[1], to[0] - from[0]) * 180) / Math.PI;
    kind = value === null ? 'missing' : value === 0 ? 'zero' : 'arrow';
  } else {
    const anchor = fallback();
    if (!anchor) return null;
    const glyph = screenGlyph(anchor, project, value);
    if (!glyph) return null;
    placement = anchor.kind;
    points = [glyph.start, glyph.end];
    ({ center, head, bearing, kind } = glyph);
  }

  // Zero is a dot. Keep a degenerate segment for label collision checks.
  const midpoint = unproject(center);
  return {
    placement,
    kind,
    bearing,
    pixel: center,
    midpoint,
    path: kind === 'zero' ? [midpoint, midpoint] : points.map(unproject),
    head: kind === 'zero' ? midpoint : unproject(head),
  };
}
