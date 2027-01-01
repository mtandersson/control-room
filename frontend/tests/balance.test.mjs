import assert from 'node:assert/strict';
import { test } from 'node:test';
import { localNetSeries, localNet as readNet, hourly, incomplete, netImport, sums, zoneBalance } from '../src/dashboard/balance.ts';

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

const day = Array.from({ length: 24 }, (_, i) => i);
const now = T0 + 24.5 * HOUR;
const daily = (generation, consumption, flows = []) => zoneBalance('Z', production(generation, consumption), flows, now).day;

test('daily comparison exposes steady sub-15% gaps in either direction', () => {
  for (const [made, used, percent, estimate] of [[90, 100, -10, 'production'], [100, 90, 10, 'consumption']]) {
    const d = daily({ solar: points(day, made, 15) }, { load: points(day, used, 30) });
    assert.deepEqual(d, { end: T0 + 24 * HOUR, hours: 24, last: T0 + 23 * HOUR, percent, estimate });
  }
});
test('daily sums account for import, export and charging in the same hour', () => {
  const d = daily({ gas: points(day, 100) }, { load: points(day, 90), battery: points(day, 20) },
    [{ a: 'X', b: 'Z', points: points(day, 30, 5) }, { a: 'Y', b: 'Z', points: points(day, -20) }]);
  assert.equal(d.percent, 0); assert.equal(d.estimate, null);
});
test('one spike or alternating gaps do not establish persistent missing generation', () => {
  const check = (demand) => daily({ wind: points(day, 100) }, { load: demand });
  const spike = points(day, 100); spike[23].value = 1000;
  assert.ok(check(spike).percent < -15); assert.equal(check(spike).estimate, null);
  const alternating = points(day, 100).map((p, i) => ({ ...p, value: i % 2 ? 80 : 160 }));
  assert.equal(check(alternating).estimate, null);
});
test('counts measured zeros but excludes every hour missing a reported component', () => {
  const p = points(day, 100), zero = points(day, 0);
  const border = pts => [{ a: 'Z', b: 'Y', points: pts }];
  assert.equal(daily({ gas: p }, { load: p }, border(zero)).hours, 24);
  for (const d of [daily({ gas: p }, { load: p }, border([])), daily({ gas: p }, { load: [] }),
    daily({}, { load: p }), daily({ gas: p, wind: [] }, { load: p }), daily({ gas: p }, { load: p, battery: [] })]) {
    assert.equal(d.hours, 0); assert.equal(d.estimate, null);
  }
  assert.equal(daily({ gas: zero }, { load: zero }).percent, null);
});
test('window is anchored to now; too few hours give no estimate, and future and stale data do not fill holes', () => {
  const hours = [-2, -1, ...day.slice(0, 17), 24, 25];
  const d = daily({ gas: points(hours, 90) }, { load: points(hours, 100) });
  assert.equal(d.hours, 17); assert.equal(d.last, T0 + 16 * HOUR);
  assert.equal(d.percent, null); assert.equal(d.estimate, null);
  const partial = daily({ gas: points(day, 90) }, { load: points(day.slice(1, 19), 100) });
  assert.equal(partial.hours, 18); assert.equal(partial.estimate, 'production');
});
test('overlap never fills a gap, and straddling samples count only their actual duration', () => {
  const q = points([0], 10, 15);
  assert.equal(hourly([q[0], q[0], ...q.slice(2)]).size, 0);
  assert.equal(hourly([{ ...q[0], value: NaN }, ...q.slice(1)]).size, 0);
  const cross = (start, end, value) => ({ start: new Date(T0 + start * HOUR).toISOString(),
    end: new Date(T0 + end * HOUR).toISOString(), value });
  assert.deepEqual([...hourly([cross(.75, 1.25, 30), cross(.25, .75, 20), cross(0, .25, 10)])], [[T0, 20]]);
});

test('map surplus uses a shared hour and counts charging once', () => {
  const data = production({wind: points([0,1], 120, 15)}, {load: points([0], 90), battery: points([0], 10)});
  assert.deepEqual(localNet(data), {at:T0, generated:120, used:100, net:20, lacks:''});
  assert.equal(localNet({...data, consumption_status:'stale'}), null);
  assert.equal(localNet(production({wind:points([0],10)}, {load:points([1],20)})), null);
  assert.equal(localNet(production({wind:points([0],10)}, {load:points([0],20)})).net, -10);
});


function localNet(data) { return readNet(localNetSeries(data)); }

test('timeline reads only the displayed hour and returns to the latest shared hour', () => {
  const series = localNetSeries(production({wind:[...points([0], 20), ...points([168], 5)]}, {load:points([0,1,168], 10)}));
  assert.equal(readNet(series, T0).net, 10);
  assert.equal(readNet(series, T0 + HOUR), null);
  assert.equal(readNet(series, T0 + 168 * HOUR).net, -5);
  assert.equal(readNet(series, null).net, -5);
});

test('IT NORD can discharge batteries while no charging is reported', () => {
  const data = production({gas:points(four, 10000), battery:points([3], 784)},
    {load:points(four, 14363), battery:points([1], 500), pumped:points([0], 300)});
  const series = localNetSeries(data);
  assert.equal(readNet(series).net, -3579);
  assert.equal(readNet(series).net, zoneBalance('Z', data, []).difference);
  assert.equal(readNet(series, T0 + HOUR).net, -4863);
  assert.equal(readNet(series, T0 + 2 * HOUR).net, -4363);
});

test('historic production does not appear on live tags', () => {
  const data = production({wind:points([0], 20)}, {load:points([0], 10)});
  const series = localNetSeries({...data, generated_at:new Date(T0 + 72 * HOUR).toISOString()});
  assert.equal(readNet(series), null);
  assert.equal(readNet(series, T0).net, 10);
});
/** The same with values of a type after its own, which others report. */
const then = (values, list, type, missing, hours, value) => ({ ...values, [list]: [
  ...values[list].filter(s => s.type !== type),
  { type, points: [...values[list].find(s => s.type === type)?.points ?? [], ...points(hours, value)], partial: { from: points(hours, 0)[0].start, missing } }] });
test('what only some operators report counts as production, and the map says so', () => {
  const values = then(production({ nuclear: points(four, 100), solar: points([0, 1], 40) }, { load: points(four, 150) }),
    'generation', 'solar', ['X'], [2, 3], 30);
  assert.equal(zoneBalance('Z', values, []).difference, -20);
  const series = localNetSeries(values);
  assert.deepEqual([readNet(series, T0).net, readNet(series, T0).lacks], [-10, '']);
  assert.deepEqual([readNet(series).net, readNet(series).lacks], [-20, 'solar without X']);
});
test('hours between the national figure and the sum have no net, however long the outage', () => {
  const week = Array.from({ length: 168 }, (_, i) => i);
  const values = then(production({ gas: points(week, 100), wind: points(week.slice(0, 90), 50) }, { load: points(week, 150) }),
    'generation', 'wind', ['X'], week.slice(140, 166), 20);
  const series = localNetSeries(values);
  assert.equal(readNet(series, T0 + 89 * HOUR).net, 0);
  for (const hour of [100, 167]) assert.equal(readNet(series, T0 + hour * HOUR), null);
  assert.deepEqual([readNet(series).at, readNet(series).net], [T0 + 165 * HOUR, -30]);
});
test('hours before a source that lacks someone takes over are compared in full', () => {
  // The Netherlands: NED until hour 1, then ENTSO-E without most small plants.
  const values = then(then(production({ wind_onshore: points([0, 1], 400), combined_heat_and_power: points([0, 1], 100) }, { load: points([0, 1], 500) }),
    'generation', 'wind_onshore', ['most small plants'], [2, 3], 90), 'consumption', 'load', ['what most small plants supply'], [2, 3], 200);
  const b = zoneBalance('Z', values, []);
  assert.deepEqual([b.at, b.difference, b.lacks, b.loadLacks], [T0 + HOUR, 0, '', '']);
  assert.deepEqual([...localNetSeries(values).history.keys()], [T0, T0 + HOUR]);
});
test('consumption without a part of the zone is shown but never compared', () => {
  const values = then(production({ wind: points(four, 100) }, {}), 'consumption', 'load', ['Northern Ireland'], four, 80);
  const b = zoneBalance('Z', values, []);
  assert.deepEqual([b.at, b.load.mw, b.difference, b.loadLacks], [null, 80, null, 'Northern Ireland']);
  assert.equal(b.day.hours, 0);
  assert.equal(localNetSeries(values).latest, null);
});
test('the net of a source that is late is from its own last hour', () => {
  const values = { ...then(then(production({ nuclear: points([0, 1], 100) }, { load: points([0, 1], 150) }), 'generation', 'nuclear', [], [2, 3], 100),
    'consumption', 'load', ['x'], [2, 3], 120), generated_at: new Date(T0 + 12 * HOUR).toISOString() };
  const { latest } = localNetSeries(values);
  assert.deepEqual([latest.at, latest.net, latest.lacks], [T0 + HOUR, -50, '']);
});

test('legacy Grid hours cannot establish aligned energy totals even with otherwise complete samples', () => {
  const values=production({gas:points(day,100)}, {load:points(day,100)});
  values.unverified_hours=[(T0+23*HOUR)/1000,(T0+5*HOUR)/1000];
  const b=zoneBalance('Z',values,[{a:'X',b:'Z',points:points(day,0)}],now);
  assert.equal(b.at,T0+22*HOUR);
  assert.equal(b.day.hours,22);
});
