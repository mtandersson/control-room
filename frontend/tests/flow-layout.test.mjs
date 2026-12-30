import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { arrowLayout, atLeast, halfway } from '../src/dashboard/flow-layout.ts';

const read = path => readFileSync(new URL(path, import.meta.url), 'utf8');
const { zones: tags, borders } = JSON.parse(read('../src/dashboard/assets/flow-arrows.json'));
const geometry = { SE1: 'SE_1', SE2: 'SE_2', NO1: 'NO_1', NO3: 'NO_3', NO4: 'NO_4', DK1: 'DK_1', DE: 'DE_LU' };
const pair = (a, b) => [geometry[a] ?? a, geometry[b] ?? b].sort().join('|');
const swedish = [...read('../../src/live/parse.rs').split('BORDERS: [')[1].split("];")[0].matchAll(/\("(\w+)", "(\w+)"\)/g)];
const known = new Set([
  ...JSON.parse(read('../../src/live/europe_catalog.json')).borders.map(b => pair(b.a, b.b)),
  ...swedish.map(([, a, b]) => pair(a, b)),
]);

test('every placed arrow belongs to a border that exists, once', () => {
  const seen = new Set();
  for (const entry of borders) {
    const key = pair(entry.a, entry.b);
    assert.ok(known.has(key), `no such border: ${entry.a} – ${entry.b}`);
    assert.ok(!seen.has(key), `placed twice: ${entry.a} – ${entry.b}`);
    seen.add(key);
    assert.ok(entry.path.length >= 2, key);
    for (const [lon, lat] of [...entry.path, ...(entry.label ? [entry.label] : [])]) {
      assert.ok(lon > -25 && lon < 45 && lat > 33 && lat < 72, `${key}: [${lon}, ${lat}] is [longitude, latitude]`);
    }
  }
});
test('every moved name belongs to a zone on the map, once', () => {
  const ids = new Set(JSON.parse(read('../src/dashboard/assets/zones.geojson')).features.map(f => f.properties.zone));
  const inApp = { SE_3: 'SE3', SE_4: 'SE4', DK_2: 'DK2' };
  const known = new Set([...ids].map(id => inApp[id] ?? id));
  assert.equal(new Set(tags.map(tag => tag.zone)).size, tags.length);
  for (const { zone, at: [lon, lat] } of tags) {
    assert.ok(known.has(zone), `no such zone: ${zone}`);
    assert.ok(lon > -25 && lon < 45 && lat > 33 && lat < 72, `${zone}: [${lon}, ${lat}] is [longitude, latitude]`);
  }
});
test('each path starts on the side of its first zone', () => {
  const zones = JSON.parse(read('../src/dashboard/assets/zones.geojson')).features;
  // How far a point is from a zone, in rough degrees of latitude; 0 inside it.
  const distance = (id, [lon, lat]) => {
    const rings = zones.filter(z => Object.values(z.properties).includes(geometry[id] ?? id))
      .flatMap(z => z.geometry.coordinates.flat(z.geometry.type === 'Polygon' ? 0 : 1));
    if (!rings.length) return null;
    let inside = false, nearest = Infinity;
    for (const ring of rings) {
      ring.forEach(([x, y], i) => {
        const [u, v] = ring[(i + 1) % ring.length];
        if (y > lat !== v > lat && lon < x + (lat - y) / (v - y) * (u - x)) inside = !inside;
        nearest = Math.min(nearest, Math.hypot((x - lon) * Math.cos(lat * Math.PI / 180), y - lat));
      });
    }
    return inside ? 0 : nearest;
  };
  for (const { a, b, path } of borders) {
    const start = path[0], end = path.at(-1);
    // Great Britain and other zones without an outline are left unchecked.
    const sides = [distance(a, start), distance(b, end), distance(a, end), distance(b, start)];
    if (sides.includes(null)) continue;
    assert.ok(sides[0] + sides[1] <= sides[2] + sides[3], `${a} – ${b} runs the wrong way`);
  }
});
test('the path follows the direction of the flow', () => {
  const place = arrowLayout([{ a: 'A', b: 'B', path: [[0, 0], [1, 1], [2, 0]] }]);
  assert.deepEqual(place('A', 'B', 5).path[0], [0, 0]);
  assert.deepEqual(place('A', 'B', -5).path[0], [2, 0]);
  assert.deepEqual(place('B', 'A', 5).path[0], [2, 0]);
  assert.equal(place('A', 'C', 5), null);
});
test('figures sit halfway and short arrows are stretched', () => {
  assert.deepEqual(halfway([[0, 0], [10, 0], [10, 30]]), [10, 10]);
  assert.deepEqual(atLeast([[0, 0], [10, 0]], 30), [[-10, 0], [20, 0]]);
});
