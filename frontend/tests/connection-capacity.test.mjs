import { test } from 'node:test';
import assert from 'node:assert/strict';
import { connectionCapacity, connectionMagnitude } from '../src/dashboard/connection-capacity.ts';

import { europeMap } from '../src/dashboard/europe-model.ts';

const cap = (zone, flow, share) => connectionCapacity(zone, 'a', 'b', flow, share);

test('canonical directions become imports or exports relative to the selected endpoint', () => {
  assert.deepEqual(cap('a', 150, 25), { direction: 'export', fromTo: 'to', width: 12.5, share: 25, level: 'normal' });
  assert.deepEqual(cap('b', 150, 25), { direction: 'import', fromTo: 'from', width: 12.5, share: 25, level: 'normal' });
  assert.deepEqual(cap('a', -150, 25), cap('b', 150, 25));
  assert.deepEqual(cap('b', -150, 25), cap('a', 150, 25));
});

test('each side means 100%: over-limit values cap only the bar, not the share or severity', () => {
  assert.equal(cap('a', 20, 100).width, 50);
  assert.deepEqual(cap('b', 120, 120), { direction: 'import', fromTo: 'from', width: 50, share: 120, level: 'full' });
  assert.equal(cap('a', 20, 69).level, 'normal');
  assert.equal(cap('a', 20, 70).level, 'warn');
  assert.equal(cap('a', 20, 90).level, 'full');
});

test('zero flow is neutral, missing/uncomparable shares do not look like measured zero', () => {
  assert.deepEqual(cap('a', -0, 0), { direction: 'zero', fromTo: 'with', width: 0, share: 0, level: 'normal' });
  assert.deepEqual(cap('b', 12, 0), { direction: 'import', fromTo: 'from', width: 0, share: 0, level: 'normal' });
  assert.deepEqual(cap('a', 12, undefined), { direction: 'export', fromTo: 'to', width: 0, share: undefined, level: 'normal' });
  assert.equal(cap('b', -12, NaN).share, undefined);
  assert.equal(cap('b', 12, -1).share, undefined);
  assert.deepEqual(cap('a', null, 90), { direction: 'unknown', fromTo: 'with', width: 0, share: undefined, level: 'normal' });
  assert.equal(cap('not-an-endpoint', 12, 12).direction, 'unknown');
});


test('sub-MW measurement keeps actual direction, percentage and distinction from zero after materializing the map', () => {
  const borders = [-0.4, 0, 0.4].map(mw => ({ a: 'a', b: 'b', flow: { at: '2025-01-01T00:00:00Z', mw },
    flow_status: 'ok', capacity_kind: 'nordic', capacity_at_flow: { a_to_b: 0.5, b_to_a: 0.5 } }));
  const [negative, zero, positive] = europeMap([], { zones: [], borders }).borders;
  for (const [b, mw, direction, width, share] of [[negative, -0.4, 'import', 40, 80], [zero, 0, 'zero', 0, 0], [positive, 0.4, 'export', 40, 80]]) {
    assert.ok(b.flow.value === 0, 'map labels retain their previous whole-MW rounding');
    assert.equal(b.rawFlowMw, mw);
    const result = cap('a', b.rawFlowMw ?? b.flow.value, b.capacity.share);
    assert.equal(result.direction, direction);
    assert.equal(result.width, width);
    assert.equal(result.share, share);
    assert.equal(connectionMagnitude(b.rawFlowMw), mw === 0 ? '0' : '0.4');
  }
  assert.equal(connectionMagnitude(-0.0004), '<0.001');
  assert.equal(connectionMagnitude(120.3), '120');
});
