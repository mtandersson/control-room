import assert from 'node:assert/strict';
import { test } from 'node:test';
import { zoneBalance } from '../src/dashboard/balance.ts';
import { balancePanel, formatSignedBalanceMw } from '../src/dashboard/balance-panel.ts';

const hour = 3_600_000, start = Date.UTC(2026, 0, 1);
const hours = Array.from({ length: 24 }, (_, i) => i);
const points = (value, times = hours) => times.map(i => ({
  start: new Date(start + i * hour).toISOString(),
  end: new Date(start + (i + 1) * hour).toISOString(), value,
}));
const power = (generated, used, stored) => ({
  zone: 'Z', generation_status: 'ok', consumption_status: 'ok',
  generation: [{ type: 'nuclear', points: points(generated) }],
  consumption: [{ type: 'load', points: points(used) },
    ...(stored == null ? [] : [{ type: 'battery', points: points(stored) }])],
});
const border = (a, b, value, times) => ({ a, b, points: points(value, times) });
const panel = (production, flows, stale = false, waiting = false) => {
  const b = zoneBalance('Z', production, flows, start + 24 * hour);
  return [b, balancePanel(b, stale, waiting, !!flows.length)];
};

test('bars share one MW scale; storage counts only on out and net is export less import', () => {
  const [b, p] = panel(power(120, 85, 10), [border('A', 'Z', 20), border('Z', 'B', 35)]);
  assert.deepEqual(p.groups.map(g => g.total), [140, 130]);
  assert.deepEqual(p.groups.map(g => g.parts.map(part => part.reading.mw)), [[120, 20], [85, 10, 35]]);
  assert.equal(p.comparable, true);
  assert.equal(p.scale, 140);
  assert.ok(Math.abs(p.share(120) + p.share(20) - 100) < 1e-10);
  assert.ok(Math.abs(p.share(85) + p.share(10) + p.share(35) - p.share(130)) < 1e-10);
  assert.equal(p.net, 15);
  assert.equal(p.netStatus, 'Net exporter');
  assert.equal(b.difference, 10); // a separate reporting residual
  assert.equal(b.day.hours, 24);
  assert.notEqual(b.day.percent, 0);
});

test('importer and measured balanced exchange have distinct signed statuses', () => {
  const [, importer] = panel(power(80, 95, 0), [border('A', 'Z', 25), border('Z', 'B', 10)]);
  assert.equal(importer.net, -15);
  assert.equal(importer.netStatus, 'Net importer');
  const [, balanced] = panel(power(0, 0, 0), [border('A', 'Z', 0)]);
  assert.equal(balanced.net, 0);
  assert.equal(balanced.netStatus, 'Balanced exchange');
  assert.equal(balanced.scale, 0);
  assert.equal(balanced.share(0), 0);
  assert.equal(balanced.groups[1].parts[1].reading.mw, 0);
});

test('missing border, absent storage and partial hour remain unknown rather than measured zero', () => {
  const [b, missing] = panel(power(120, 100, null), [border('A', 'Z', 20), border('Z', 'B', 35, [])]);
  assert.equal(missing.net, null);
  assert.equal(missing.netStatus, 'Incomplete flow readings');
  assert.equal(missing.partial, true);
  assert.equal(missing.groups[1].parts[1].reading, null);
  assert.equal(b.day.hours, 0);
  const [, unmatched] = panel(power(120, 100, 10), [border('A', 'Z', 20, [25])]);
  assert.equal(unmatched.net, null);
  assert.equal(unmatched.comparable, false);
  assert.deepEqual(unmatched.groups.map(g => g.total), [null, null]);
  const [, isolated] = panel(power(100, 100, null), []);
  assert.equal(isolated.net, null);
  assert.equal(isolated.netStatus, 'No measured connections');
  assert.equal(isolated.groups[0].parts[1].reading, null);
});

test('stale or pending data never assert a current exchange; keep reported values', () => {
  const flows = [border('Z', 'A', 25)];
  const [, stale] = panel(power(120, 95, 0), flows, true);
  assert.equal(stale.net, null);
  assert.equal(stale.netStatus, 'Earlier readings only');
  assert.deepEqual(stale.groups.map(g => g.total), [120, 120]);
  const [, pending] = panel(power(120, 95, 0), flows, false, true);
  assert.equal(pending.net, null);
  assert.equal(pending.netStatus, 'Awaiting data');
});


test('signed balance summary rounds only for display and never turns a nonzero into zero', () => {
  const cases = [
    [-1290.355, '-1,290.4'], [-69.652, '-69.7'], [1290.355, '+1,290.4'], [10, '+10'],
    [1.04, '+1'], [1.05, '+1.1'], [-1.05, '-1.1'], [0.049, '+<0.1'], [-0.049, '-<0.1'],
    [0.0004, '+<0.1'], [-0.0004, '-<0.1'], [0.05, '+0.1'], [-0.05, '-0.1'], [0, '0'], [-0, '0'],
    [999.95, '+1,000'],
  ];
  for (const [value, expected] of cases) assert.equal(formatSignedBalanceMw(value), expected);
  const [b, p] = panel(power(2000, 1000, 0), [border('A', 'Z', 1290.355)]);
  assert.equal(p.net, -1290.355);
  assert.equal(p.groups[0].parts[1].reading.mw, 1290.355);
  assert.ok(Math.abs(b.difference - 2290.355) < 1e-9);
  assert.equal(formatSignedBalanceMw(p.net), '-1,290.4');
  assert.equal(p.net, -1290.355);
});
