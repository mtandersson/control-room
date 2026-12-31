import { test } from 'node:test';
import assert from 'node:assert/strict';
import { priceCue, flowCues, preliminaryFlow } from '../src/dashboard/reading-cues.ts';

test('live price distinguishes valid zero, missing price and failed reads without age heuristics', () => {
  for (const value of [-1, 0, 42]) {
    assert.equal(priceCue('ok', value), '');
    assert.equal(priceCue('stale', value), 'Refresh failed');
  }
  assert.equal(priceCue(undefined, null), '');
  assert.equal(priceCue('pending', null), 'Not read yet');
  for (const status of ['ok', 'stale', 'unavailable', 'none']) {
    assert.equal(priceCue(status, null), 'No current price');
  }
});

test('only the specifically preliminary physical-flow source is identified', () => {
  for (const source of [undefined, null, 'entsoe', 'svk', 'fingrid', 'elexon', 'neso', 'rebase-energinet']) {
    assert.equal(preliminaryFlow(source), false);
    assert.deepEqual(flowCues(source, 'ok', false), []);
  }
  assert.equal(preliminaryFlow('energinet'), true);
  assert.deepEqual(flowCues('energinet', 'ok', false), ['Preliminary']);
  assert.deepEqual(flowCues('energinet', 'stale', false), ['Preliminary', 'Refresh failed']);
  assert.deepEqual(flowCues('svk', 'stale', false), ['Refresh failed']);
});

test('historical context never infers a failed refresh from old stored data', () => {
  assert.deepEqual(flowCues('svk', 'stale', true), []);
  assert.deepEqual(flowCues('energinet', 'stale', true), ['Preliminary']);
  assert.deepEqual(flowCues('svk', 'ok', true), []);
});
