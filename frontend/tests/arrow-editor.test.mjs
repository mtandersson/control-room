import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { addPoint, centreLabel, formatLayout, isLayout, moveArrow, moveLabel, movePoint, moveZone, removePoint } from '../arrow-editor/arrows.ts';
import { placeZones } from '../src/dashboard/flow-layout.ts';

const text = readFileSync(new URL('../src/dashboard/assets/flow-arrows.json', import.meta.url), 'utf8');
const arrow = { a: 'A', b: 'B', path: [[1, 50], [2, 51], [3, 52]] };

test('saving without a change leaves the file as it is', () => {
  const layout = JSON.parse(text);
  assert.ok(isLayout(layout));
  assert.equal(formatLayout(layout), text);
  assert.equal(formatLayout({ ...layout, borders: layout.borders.toReversed() }), text);
});
test('saved zone tags are read back in order', () => {
  const zones = moveZone(moveZone([], 'SE4', [14, 56]), 'SE3', [15.12345, 59]);
  const layout = { zones: moveZone(zones, 'SE4', [13, 56]), borders: [arrow] };
  assert.deepEqual(JSON.parse(formatLayout(layout)), { zones: [{ zone: 'SE3', at: [15.123, 59] }, { zone: 'SE4', at: [13, 56] }], borders: [arrow] });
  const places = placeZones([{ id: 'SE3', longitude: 1, latitude: 2 }, { id: 'FI', longitude: 3, latitude: 4 }], layout.zones);
  assert.deepEqual(places, [{ id: 'SE3', longitude: 15.123, latitude: 59 }, { id: 'FI', longitude: 3, latitude: 4 }]);
});
test('an arrow moves as a whole, with its figure', () => {
  const east = ([lon, lat]) => [lon + 1, lat];
  assert.deepEqual(moveArrow({ ...arrow, label: [2, 50] }, east), { a: 'A', b: 'B', path: [[2, 50], [3, 51], [4, 52]], label: [3, 50] });
});
test('points are moved, added and removed, but the ends stay', () => {
  assert.deepEqual(movePoint(arrow, 1, [9, 60]).path, [[1, 50], [9, 60], [3, 52]]);
  assert.deepEqual(addPoint(arrow, 1, [1.5, 49]).path, [[1, 50], [1.5, 49], [2, 51], [3, 52]]);
  assert.deepEqual(removePoint(arrow, 1).path, [[1, 50], [3, 52]]);
  assert.equal(removePoint(arrow, 0), arrow);
  assert.equal(removePoint(arrow, 2), arrow);
});
test('the figure can go back to the middle, and nothing leaves the map', () => {
  assert.deepEqual(centreLabel(moveLabel(arrow, [2, 50])), arrow);
  assert.deepEqual(moveLabel(arrow, [-80, 90]).label, [-24.9, 71.9]);
});
test('a broken list is refused', () => {
  for (const borders of [[], [{ a: 'A', b: 'B', path: [[1, 2]] }], [{ a: 'A', b: 'B', path: [[1, 2], [3, null]] }], null]) assert.ok(!isLayout({ zones: [], borders }));
  assert.ok(!isLayout({ zones: [{ zone: 'SE3' }], borders: [arrow] }));
  assert.ok(!isLayout({ zones: [{ zone: '', at: [1, 50] }], borders: [arrow] }));
});
