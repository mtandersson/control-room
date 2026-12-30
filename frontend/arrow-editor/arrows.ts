/** Edits to flow-arrows.json, without the map. See docs/flow-arrows.md. */
import type { Coordinate } from '../src/dashboard/flow-anchors.ts';
import type { ArrowEntry, MapLayout, ZoneEntry } from '../src/dashboard/flow-layout.ts';

export type Move = (point: Coordinate) => Coordinate;
export const borderId = (a: string, b: string) => [a, b].sort().join('-');
const limit = (value: number, low: number, high: number) => Math.round(Math.min(high, Math.max(low, value)) * 1000) / 1000;
/** Three decimals is about 100 m. The limits are those of flow-layout.test.mjs. */
export const tidy = ([lon, lat]: number[]): Coordinate => [limit(lon, -24.9, 44.9), limit(lat, 33.1, 71.9)];
const at = (point: number[]) => [point[0], point[1]] as Coordinate;

export function moveArrow(entry: ArrowEntry, move: Move): ArrowEntry {
  const moved = { ...entry, path: entry.path.map(p => tidy(move(at(p)))) };
  return entry.label ? { ...moved, label: tidy(move(at(entry.label))) } : moved;
}
export const movePoint = (entry: ArrowEntry, index: number, to: Coordinate): ArrowEntry =>
  ({ ...entry, path: entry.path.map((p, i) => i === index ? tidy(to) : p) });
/** A new bend, before the point that has this index now. */
export const addPoint = (entry: ArrowEntry, index: number, point: Coordinate): ArrowEntry =>
  ({ ...entry, path: [...entry.path.slice(0, index), tidy(point), ...entry.path.slice(index)] });
/** Only bends can go; the two ends always stay. */
export const removePoint = (entry: ArrowEntry, index: number): ArrowEntry =>
  index <= 0 || index >= entry.path.length - 1 ? entry : { ...entry, path: entry.path.filter((_, i) => i !== index) };
export const moveLabel = (entry: ArrowEntry, to: Coordinate): ArrowEntry => ({ ...entry, label: tidy(to) });
export function centreLabel({ label: _, ...entry }: ArrowEntry): ArrowEntry { return entry; }

const order = (x: ArrowEntry, y: ArrowEntry) => x.a < y.a ? -1 : x.a > y.a ? 1 : x.b < y.b ? -1 : x.b > y.b ? 1 : 0;
export const moveZone = (zones: ZoneEntry[], zone: string, to: Coordinate): ZoneEntry[] =>
  [...zones.filter(e => e.zone !== zone), { zone, at: tidy(to) }];
/** One line per zone and border, in the order of the zone ids, so that a diff
 * shows only what moved. */
export function formatLayout({ zones, borders }: MapLayout): string {
  const tags = [...zones].sort((x, y) => x.zone < y.zone ? -1 : 1).map(({ zone, at }) => `    ${JSON.stringify({ zone, at })}`);
  const lines = [...borders].sort(order).map(({ a, b, path, label }) => `    ${JSON.stringify({ a, b, path, label })}`);
  return `{\n  "zones": ${tags.length ? `[\n${tags.join(',\n')}\n  ]` : '[]'},\n  "borders": [\n${lines.join(',\n')}\n  ]\n}\n`;
}

const isPoint = (value: unknown) => Array.isArray(value) && value.length === 2 && value.every(Number.isFinite);
export function isLayout(value: any): value is MapLayout {
  return Array.isArray(value?.zones) && value.zones.every((e: any) => typeof e?.zone === 'string' && e.zone !== '' && isPoint(e.at))
    && Array.isArray(value.borders) && value.borders.length > 0 && value.borders.every((e: any) => typeof e?.a === 'string' && typeof e.b === 'string'
    && Array.isArray(e.path) && e.path.length >= 2 && e.path.every(isPoint) && (e.label === undefined || isPoint(e.label)));
}
