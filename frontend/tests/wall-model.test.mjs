import assert from 'node:assert/strict';
import test from 'node:test';
import { displayScale, fullestConnections, isOld, priceBars } from '../src/dashboard/wall-model.ts';

test('ordinary windows keep their size and large ones grow', () => {
  assert.equal(displayScale(1920, 1080, false), 1);
  assert.equal(displayScale(2560, 1440, false), 1);
  assert.equal(displayScale(3840, 2160, false), 1.5);
  assert.equal(displayScale(3840, 1080, false), 1);
  assert.equal(displayScale(1920, 1080, true), 1.35);
  assert.equal(displayScale(3840, 2160, true), 2.7);
  assert.equal(displayScale(390, 844, true), 1);
});

test('fullest connections are Nordic, known and moving', () => {
  const border = (a, b, value, share) => ({ id: `${a}-${b}`, a, b, flow: { value }, capacity: share === undefined ? undefined : { mw: 1, kind: 'ntc', share } });
  const map = { zones: [], borders: [border('SE3', 'SE4', 900, 40), border('LT', 'SE4', -700, 100), border('DE_LU', 'FR', 5000, 120),
    border('SE_1', 'FI', 100), { ...border('FI', 'EE', 900), capacity: { mw: 1, kind: 'ntc' } }, border('NO_1', 'SE3', 0, 0), border('DK_1', 'GB', 1200, 100)] };
  assert.deepEqual(fullestConnections(map, 2).map(b => b.id), ['DK_1-GB', 'LT-SE4']);
  assert.deepEqual(fullestConnections(map, 9).map(b => b.id), ['DK_1-GB', 'LT-SE4', 'SE3-SE4']);
});

test('price bars stay within the day and hang below zero when negative', () => {
  const hour = n => new Date(n * 3_600_000).toISOString();
  const points = [-1, 0, 1, 2].map((n, i) => ({ start: hour(n), end: hour(n + 1), value: [99, 30, -10, 0][i] }));
  const bars = priceBars(points, 0, 2 * 3_600_000, 100, 40);
  assert.deepEqual(bars.map(b => [b.x, b.y, b.width, b.height, b.value]), [[0, 0, 50, 30, 30], [50, 30, 50, 10, -10]]);
  assert.deepEqual(priceBars([], 0, 1, 100, 40), []);
});

test('a measurement counts as old after three hours', () => {
  const now = Date.parse('2026-12-30T16:00:00Z');
  assert.equal(isOld('2026-12-30T13:30:00Z', now), false);
  assert.equal(isOld('2026-12-30T12:30:00Z', now), true);
  assert.equal(isOld('2026-12-30T15:15:00Z', now, 0.5), true);
});
