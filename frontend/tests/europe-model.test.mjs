import assert from 'node:assert/strict';
import { capacityOf, isMinorFlow, loadLevel, priceScale } from '../src/dashboard/price-scale.ts';
import { DARK, LIGHT, nextMode, themeFor } from '../src/dashboard/theme.ts';
import { latestMix } from '../src/dashboard/live-power.ts';
import { test } from 'node:test';
import { orderedBorders, shareOfMaximum, withEurope, zoneConnections } from '../src/dashboard/europe-model.ts';

const border = (a, b, mw) => ({ a, b, flow: mw === null ? null : { at: '2025-01-01T00:00:00Z', mw }, flow_status: 'ok', capacity_kind: 'ntc', capacity_now: null, capacity_at_flow: { a_to_b: 100, b_to_a: 200 } });

test('share of capacity follows the flow direction', () => {
  assert.equal(shareOfMaximum(border('A', 'B', 50)), 50);
  assert.equal(shareOfMaximum(border('A', 'B', -50)), 25);
  assert.equal(shareOfMaximum(border('A', 'B', null)), null);
});
test('missing flows are listed last', () => {
  const borders = [border('A', 'B', null), border('B', 'C', 0), border('C', 'D', -9)];
  assert.deepEqual(orderedBorders(borders, null).map(b => b.a), ['C', 'B', 'A']);
  assert.deepEqual(orderedBorders(borders, 'A').map(b => b.b), ['B']);
});
test('the overview fills gaps without overwriting Swedish readings', () => {
  const reading = value => ({ value, unit: '', start: '', end: '', source: 'se', quality: 'reported' });
  const zone = (id, price) => ({ id, label: id, longitude: 0, latitude: 0, price });
  const map = { zones: [zone('SE3', reading(1)), zone('FR')], borders: [
    { id: 'S', a: 'SE3', b: 'FI', flow: reading(5) }, { id: 'N', a: 'SE4', b: 'DE_LU', flow: reading(null) }] };
  const europe = { zones: [
    { id: 'SE3', status: 'ok', price: { start: '', end: '', value: 2 } },
    { id: 'FR', status: 'ok', price: { start: '', end: '', value: 3 } }],
    borders: [border('FI', 'SE3', 7), border('DE_LU', 'SE4', 8), border('FR', 'GB', 9.4), border('A', 'B', null)] };
  const merged = withEurope(map, europe);
  assert.deepEqual(merged.zones.map(z => z.price.value), [1, 3]);
  assert.deepEqual(merged.borders.map(b => [b.a, b.b, b.flow.value]), [['SE3', 'FI', 5], ['DE_LU', 'SE4', 8], ['FR', 'GB', 9]]);
});
test('a zone abroad keeps the fresher Swedish reading of a shared connection', () => {
  const map = { zones: [], borders: [{ id: 'S', a: 'SE3', b: 'FI', flow: { value: 5, start: 'then', source: 'fingrid' } }] };
  const rows = zoneConnections({ borders: [border('FI', 'SE3', 7), border('EE', 'FI', 2)] }, map, 'FI');
  assert.deepEqual(rows.map(r => [r.a, r.b, r.mw, r.source]), [['SE3', 'FI', 5, 'fingrid'], ['EE', 'FI', 2, 'entsoe']]);
});

test('price colours follow the prices on screen and never guess', () => {
  const scale = priceScale([10, 20, 30, 40, 50, 60]);
  assert.equal(scale.bins.length, 6);
  assert.notEqual(scale.color(10), scale.color(60));
  assert.equal(scale.color(null), DARK.noPrice);
  assert.equal(priceScale([1, 2], LIGHT).color(null), LIGHT.noPrice);
  assert.equal(priceScale([]).bins.length, 0);
  assert.equal(priceScale([7, 7, 7]).bins.length, 1);
  assert.equal(priceScale([7, 7, 7, 7, 7, 7, 90]).bins.length, 2);
});
test('capacity share is absent without a maximum and may exceed 100 %', () => {
  assert.equal(capacityOf({ mw: -150 }, 100, 'ntc').share, 150);
  assert.equal(capacityOf({ mw: 5 }, null, 'ntc'), undefined);
  assert.equal(capacityOf({ mw: 5 }, 0, 'ntc'), undefined);
  assert.equal(capacityOf(null, 100, 'ntc'), undefined);
});

test('arrow colour and overview follow the share of capacity', () => {
  assert.deepEqual([undefined, 69, 70, 89, 90, 116].map(loadLevel), ['normal', 'normal', 'warn', 'warn', 'full', 'full']);
  assert.equal(isMinorFlow(699, undefined), true);
  assert.equal(isMinorFlow(-700, undefined), false);
  assert.equal(isMinorFlow(300, 95), false);
  assert.equal(isMinorFlow(400, 85), false);
  assert.equal(isMinorFlow(400, 69), true);
  assert.equal(isMinorFlow(null, undefined), true);
});
test('the production mix takes each type\'s newest value', () => {
  const mix = latestMix({ generation: [
    { type: 'solar', points: [{ start: '2025-01-01T01:00:00Z', value: 5 }] },
    { type: 'nuclear', points: [{ start: '2025-01-01T00:00:00Z', value: 1 }, { start: '2025-01-01T00:45:00Z', value: 10 }] },
    { type: 'fossil_oil', points: [] }] });
  assert.deepEqual(mix.rows.map(r => r.name), ['Nuclear', 'Solar']);
  assert.equal(mix.total, 15);
  assert.equal(mix.from, '2025-01-01T00:45:00Z');
});
test('an expired overview price is not shown as the present one', () => {
  const map = { zones: [{ id: 'FR', label: 'France', longitude: 2, latitude: 47 }], borders: [] };
  const europe = { borders: [], zones: [{ id: 'FR', status: 'stale', price: { start: '2026-01-01T00:00:00Z', end: '2026-01-01T01:00:00Z', value: 4 } }] };
  assert.equal(withEurope(map, europe, Date.parse('2026-01-01T00:30:00Z')).zones[0].price.value, 4);
  assert.equal(withEurope(map, europe, Date.parse('2026-01-01T01:00:00Z')).zones[0].price, undefined);
  assert.equal(withEurope(map, europe).zones[0].price.value, 4);
  europe.zones[0].source = 'elexon';
  assert.equal(withEurope(map, europe, Date.parse('2026-01-01T03:59:00Z')).zones[0].price.value, 4);
  assert.equal(withEurope(map, europe, Date.parse('2026-01-01T04:00:00Z')).zones[0].price, undefined);
});
test('the theme button starts from auto and its first press changes the look', () => {
  assert.equal(themeFor('auto', LIGHT), LIGHT);
  for (const system of [DARK, LIGHT]) {
    const first = nextMode('auto', system), second = nextMode(first, system);
    assert.notEqual(themeFor(first, system), system);
    assert.equal(themeFor(second, system), system);
    assert.equal(nextMode(second, system), 'auto');
  }
});
