import assert from 'node:assert/strict';
import { test } from 'node:test';
import { arrowLayout } from '../src/dashboard/flow-layout.ts';
import { projectFlow } from '../src/dashboard/flow-projection.ts';

const project = ([x, y]) => [2 * x + 100, 80 - 4 * y];
const unproject = ([x, y]) => [(x - 100) / 2, (80 - y) / 4];
const noFallback = () => assert.fail('a file path takes precedence');
const path = [[0, 0], [20, 0], [20, 5]];
const placed = arrowLayout([{ a: 'A', b: 'B', path, label: [7, 3] }]);
const file = value => projectFlow(placed('A', 'B', value), noFallback, value, 1, project, unproject);

test('file paths preserve bends, custom label and terminal bearing in either direction', () => {
  const forward = file(5);
  assert.deepEqual(forward, {
    placement: 'file', kind: 'arrow', bearing: -90, path,
    pixel: [114, 68], midpoint: [7, 3], head: [20, 5],
  });
  const reverse = file(-5);
  assert.deepEqual(reverse.path, [...path].reverse());
  assert.deepEqual(reverse.head, [0, 0]);
  assert.equal(reverse.bearing, 180);
  assert.deepEqual(reverse.midpoint, forward.midpoint);
});

test('unlabelled paths use screen distance and short file arrows scale around their center', () => {
  const link = projectFlow({ path, label: null }, noFallback, 1, 1, project, unproject);
  assert.deepEqual(link.midpoint, [15, 0]);
  const short = projectFlow({ path: [[0, 0], [2, 0]], label: null }, noFallback, 1, 2, project, unproject);
  assert.deepEqual(short.path, [[-16, 0], [18, 0]]);
  assert.deepEqual(short.midpoint, [1, 0]);
});

const anchor = { kind: 'boundary', center: [0, 0], towardA: [-1, 0], towardB: [1, 0] };
const automatic = (value, at = anchor) => projectFlow(null, () => at, value, 2, project, unproject);

test('automatic links preserve fixed screen length, inset heads and ambiguous anchors', () => {
  const forward = automatic(8);
  assert.equal(forward.placement, 'boundary');
  assert.deepEqual(forward.path, [[-8, 0], [8, 0]]);
  assert.deepEqual(forward.head, [5.5, 0]);
  const reverse = automatic(-8, { ...anchor, kind: 'gap' });
  assert.equal(reverse.placement, 'gap');
  assert.deepEqual(reverse.path, [[8, 0], [-8, 0]]);
  assert.deepEqual(reverse.head, [-5.5, 0]);
  assert.equal(automatic(8, null), null);
  assert.equal(automatic(8, { ...anchor, towardB: anchor.towardA }), null);
});

for (const [name, makeLink] of [['file', file], ['automatic', automatic]]) {
  test(name + ' distinguishes a zero dot from a missing line', () => {
    const zero = makeLink(0);
    assert.equal(zero.kind, 'zero');
    assert.deepEqual(zero.path, [zero.midpoint, zero.midpoint]);
    assert.deepEqual(zero.head, zero.midpoint);
    const missing = makeLink(null);
    assert.equal(missing.kind, 'missing');
    assert.deepEqual(missing.path, makeLink(1).path);
  });
}
