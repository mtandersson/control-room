import { townLabels } from '../src/dashboard/place-labels.ts';
import assert from 'node:assert/strict';
import { capacityOf, isMinorFlow, loadLevel, priceScale } from '../src/dashboard/price-scale.ts';
import { DARK, LIGHT, themeFor } from '../src/dashboard/theme.ts';
import { latestMix } from '../src/dashboard/live-power.ts';
import { test } from 'node:test';
import { europeMap, orderedBorders, shareOfMaximum } from '../src/dashboard/europe-model.ts';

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
  assert.equal(isMinorFlow(699, undefined, 4.8), true);
  assert.equal(isMinorFlow(-700, undefined, 4.8), false);
  assert.equal(isMinorFlow(300, 95, 4.8), false);
  assert.equal(isMinorFlow(400, 85, 4.8), false);
  assert.equal(isMinorFlow(400, 69, 4.8), true);
  assert.equal(isMinorFlow(null, undefined, 4.8), true);
});
test('the production mix takes each type\'s newest value', () => {
  const mix = latestMix({ generation: [
    { type: 'solar', points: [{ start: '2025-01-01T01:00:00Z', value: 5 }] },
    { type: 'nuclear', points: [{ start: '2025-01-01T00:00:00Z', value: 1 }, { start: '2025-01-01T00:45:00Z', value: 10 }] },
    { type: 'fossil_oil', points: [] }] });
  assert.deepEqual(mix.rows.map(r => r.name), ['Nuclear', 'Solar']);
  assert.equal(mix.total, 15);
  assert.equal(mix.at, '2025-01-01T01:00:00Z');
});
test('an expired overview price is not shown as the present one', () => {
  const anchors = [{ id: 'FR', label: 'France', longitude: 2, latitude: 47 }];
  const europe = { borders: [], zones: [{ id: 'FR', status: 'stale', price: { start: '2026-01-01T00:00:00Z', end: '2026-01-01T01:00:00Z', value: 4 } }] };
  assert.equal(europeMap(anchors, europe, Date.parse('2026-01-01T00:30:00Z')).zones[0].price.value, 4);
  assert.equal(europeMap(anchors, europe, Date.parse('2026-01-01T01:00:00Z')).zones[0].price, undefined);
  assert.equal(europeMap(anchors, europe).zones[0].price.value, 4);
  europe.zones[0].source = 'elexon';
  assert.equal(europeMap(anchors, europe, Date.parse('2026-01-01T03:59:00Z')).zones[0].price.value, 4);
  assert.equal(europeMap(anchors, europe, Date.parse('2026-01-01T04:00:00Z')).zones[0].price, undefined);
});
test('the theme follows the device until the button chooses one', () => {
  assert.equal(themeFor(null, LIGHT), LIGHT);
  assert.equal(themeFor(null, DARK), DARK);
  assert.equal(themeFor('light', DARK), LIGHT);
  assert.equal(themeFor('dark', LIGHT), DARK);
});

test('the fixed price scale gives one price one colour whatever else is shown', () => {
  const low = priceScale([1, 2], DARK, 'fixed'), high = priceScale([300, 400], DARK, 'fixed');
  assert.equal(low.color(90), high.color(90));
  assert.deepEqual(low.bins.map(b => b.label), ['under 0', '0–40', '40–80', '80–120', '120–200', '200+']);
  assert.equal(low.color(-1), DARK.prices[0]);
  assert.equal(low.color(200), DARK.prices[5]);
  assert.equal(low.color(null), DARK.noPrice);
});

test('towns appear as the map is zoomed in, capitals first', () => {
  const places = [['Capital', 18, 59, 40_000, 1], ['City', 12, 57, 600_000, 0], ['Town', 13, 56, 15_000, 0]];
  const names = zoom => townLabels(places, zoom).map(p => p.name);
  assert.deepEqual(names(5), []);
  assert.deepEqual(names(5.6), ['Capital', 'City']);
  assert.deepEqual(names(8.5), ['Capital', 'City', 'Town']);
});

test('zoom progressively reveals smaller flows and finally zeroes and gaps', () => {
  const flows = [[1500], [-900, 90], [899, 100], [700], [250], [249], [0], [null]];
  const visible = zoom => flows.filter(([mw, share]) => !isMinorFlow(mw, share, zoom));
  for (const [zoom, count] of [[4.49, 2], [4.5, 4], [5.3, 5], [6, 8]]) {
    assert.deepEqual(visible(zoom), flows.slice(0, count));
  }
});
