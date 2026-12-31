import assert from 'node:assert/strict';
import { test } from 'node:test';
import { hourly, incomplete, netImport, sums, zoneBalance } from '../src/dashboard/balance.ts';

const T0 = Date.parse('2026-01-01T00:00:00Z'), HOUR = 3_600_000;
const points = (hours, value, minutes = 60) => hours.flatMap(h => Array.from({ length: 60 / minutes }, (_, i) => {
  const start = T0 + h * HOUR + i * minutes * 60_000;
  return { start: new Date(start).toISOString(), end: new Date(start + minutes * 60_000).toISOString(), value };
}));
const four = [0, 1, 2, 3];
const production = (generation, consumption) => ({ zone: 'Z', generation_status: 'ok', consumption_status: 'ok',
  generation: Object.entries(generation).map(([type, points]) => ({ type, points })),
  consumption: Object.entries(consumption).map(([type, points]) => ({ type, points })) });

test('only hours covered in full are averaged', () => {
  const quarters = points([0, 1], 100, 15);
  quarters[1].value = 300;
  assert.deepEqual([...hourly(quarters.slice(0, 7))], [[T0, 150]]);
});
test('the balance uses the newest hour that every steady series covers', () => {
  const flows = [{ a: 'Z', b: 'X', points: points([0, 1, 2], 30, 5) }, { a: 'Y', b: 'Z', points: points(four, 50) }];
  const b = zoneBalance('Z', production({ nuclear: points(four, 100, 15), oil: points([0], 7) },
    { load: points(four, 90, 30), hydro_pumped_storage: points(four, 20) }), flows);
  assert.equal(b.at, T0 + 2 * HOUR);
  assert.deepEqual([b.production.mw, b.imports.mw, b.load.mw, b.storage.mw, b.exports.mw], [100, 50, 90, 20, 30]);
  assert.equal(b.difference, 10);
  assert.deepEqual(sums(b), { in: 150, out: 140 });
  assert.deepEqual(b.missing, ['Oil']);
  assert.equal(incomplete(b), false);
});
test('late charging holds the hour back, occasional charging does not', () => {
  const at = charging => zoneBalance('Z', production({ nuclear: points(four, 100) },
    { load: points(four, 80), hydro_pumped_storage: points(charging, 20) }), []);
  assert.deepEqual([at([0, 1, 2]).at, at([0, 1, 2]).difference], [T0 + 2 * HOUR, 0]);
  assert.deepEqual([at([0]).at, at([0]).missing], [T0 + 3 * HOUR, ['charging of Pumped hydro']]);
});
test('parts without a common hour keep their own time and give no difference', () => {
  const b = zoneBalance('Z', production({ nuclear: points([0, 1], 100) }, { load: points([2, 3], 90) }), []);
  assert.equal(b.at, null);
  assert.equal(b.difference, null);
  assert.equal(sums(b), null);
  assert.deepEqual([b.production.at, b.load.at], [T0 + HOUR, T0 + 3 * HOUR]);
  assert.equal(incomplete(b), false);
});
test('a border without values is named and never counted as zero import', () => {
  const values = production({ nuclear: points(four, 100) }, { load: points(four, 100) });
  const silent = { a: 'SE_1', b: 'Z', points: [] };
  const none = zoneBalance('Z', values, [silent]);
  assert.equal(none.imports, null);
  assert.equal(none.difference, null);
  const some = zoneBalance('Z', values, [silent, { a: 'Y', b: 'Z', points: points(four, 40) }]);
  assert.deepEqual(some.missing, ['flow SE1–Z']);
  assert.equal(some.difference, 40);
  assert.equal(incomplete(some), true);
});
test('a zone without connections still balances', () => {
  assert.equal(zoneBalance('Z', production({ oil: points(four, 100) }, { load: points(four, 90) }), []).difference, 10);
});
test('net import counts a border once and follows its direction', () => {
  const border = (a, b, value, hour) => ({ a, b, flow: { value, start: new Date(T0 + hour * HOUR).toISOString() } });
  const net = netImport('Z', [border('Z', 'X', 30, 2), border('X', 'Z', -30, 1), border('Y', 'Z', 50, 0), border('Z', 'W', null, 3), border('X', 'Y', 9, 3)]);
  assert.equal(net.mw, 20);
  assert.deepEqual([net.from, net.to].map(Date.parse), [T0, T0 + 2 * HOUR]);
  assert.equal(netImport('Z', [border('X', 'Y', 9, 0)]), null);
});
