import { test } from 'node:test';
import assert from 'node:assert/strict';
import { connectionCapacity, connectionMagnitude, observedShare } from '../src/dashboard/connection-capacity.ts';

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

import { commonMwScale, connectionBar } from '../src/dashboard/connection-capacity.ts';

test('common MW scale includes flows lacking a comparable capacity', () => {
  const scale = commonMwScale([4100, -3500, 3200, null, 0]);
  assert.equal(scale, 5000);
  const imp = connectionBar('mw', 'FR', 'ES', 'FR', 3500, undefined, scale, null);
  const exp = connectionBar('mw', 'FR', 'FR', 'CH', 3200, undefined, scale, null);
  assert.equal(imp.direction, 'import');
  assert.equal(imp.width, 35);
  assert.equal(exp.direction, 'export');
  assert.equal(exp.width, 32);
  assert.equal(commonMwScale([0, null]), 1);
  assert.equal(commonMwScale([0.4]), 0.5);
  assert.equal(commonMwScale([0.0001]), 0.001);
});

test('observed reference retains direction, unknowns, and no overload warning', () => {
  const peak = connectionBar('observed', 'FR', 'GB', 'FR', -4200, 99, 5000, 4000);
  assert.equal(peak.direction,'export');
  assert.equal(peak.width,50);
  assert.equal(peak.share,105);
  assert.equal(peak.level,'normal');
  assert.equal(connectionBar('observed', 'FR', 'FR', 'GB', 4100, 98, 5000, 4000).share,103);
  const unknown = connectionBar('observed', 'FR', 'FR', 'CH', 3200, 80, 5000, null);
  assert.equal(unknown.share,undefined);
  assert.equal(unknown.width,0);
  assert.equal(unknown.level,'normal');
});

test('map uses only the observed peak along the unrounded flow', () => {
  const border = {flow:{value:0},rawFlowMw:-0.41,observedPeak:{b_to_a:{mw:0.4}}};
  assert.equal(observedShare(border),103);
  assert.equal(observedShare({...border,rawFlowMw:0.41}),undefined);
  assert.equal(observedShare({...border,rawFlowMw:0}),undefined);
});
