import { townLabels } from '../src/dashboard/place-labels.ts';
import assert from 'node:assert/strict';
import { gridArea, isMinorFlow, loadLevel, priceScale, flowScale, flowColourIndex } from '../src/dashboard/price-scale.ts';
import { DARK, LIGHT, themeFor } from '../src/dashboard/theme.ts';
import { latestMix } from '../src/dashboard/live-power.ts';
import { test } from 'node:test';
import { europeMap, flowValue, orderedBorders, shareOfMaximum } from '../src/dashboard/europe-model.ts';

const border = (a, b, mw) => ({ a, b, flow: mw === null ? null : { at: '2025-01-01T00:00:00Z', mw }, flow_status: 'ok', capacity_kind: 'nordic', capacity_now: null, capacity_at_flow: { a_to_b: 100, b_to_a: 200 } });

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
test('all connection headers use the displayed metric; gaps last and ties by name in both directions', () => {
  const withData = (a, b, mw, spread, forward, reverse) => ({
    ...border(a, b, mw), price_spread: spread,
    capacity_now: { a_to_b: forward, b_to_a: reverse },
  });
  const borders = Object.freeze([
    withData('C', 'NL', -10, -2, 70, 5), withData('B', 'NL', 0, 0, 0, 500),
    withData('D', 'Y', 2, 8, null, 600), withData('A', 'Z', 10, -1, 70, null),
    { ...withData('E', 'NL', null, null, 90, 300), capacity_kind: null },
  ]);
  const expected = {
    connection: ['ABCDE', 'EDCBA'], flow: ['BDACE', 'ACDBE'],
    spread: ['CABDE', 'DBACE'], value: ['CABDE', 'DBACE'],
    then: ['ABDCE', 'CABDE'], latest: ['BACDE', 'ACBDE'],
  };
  const names = (column, direction, zone = null) =>
    orderedBorders(borders, zone, { column, direction }).map(b => b.a).join('');
  for (const [column, [asc, desc]] of Object.entries(expected)) {
    assert.equal(names(column, 'ascending'), asc, column);
    assert.equal(names(column, 'descending'), desc, column);
  }
  assert.equal(names('spread', 'ascending', 'NL'), 'CBE');
  assert.equal(borders.map(b => b.a).join(''), 'CBDAE');
});
test('hourly connection value stays unrounded for exact sorting, including negative, zero and missing', () => {
  const value = (a,mw,spread) => ({...border(a,'SE4',mw),price_spread:spread});
  const low=value('A',2000,308.50176), high=value('B',5000,123.400764);
  const negative=value('C',-120,-10.234), zero=value('D',0,2), missing=value('E',null,2);
  assert.equal(flowValue(low),617003.52);
  assert.equal(flowValue(high),617003.82);
  assert.equal(flowValue(negative),-1228.08);
  assert.equal(flowValue(zero),0);
  assert.equal(flowValue(missing),null);
  assert.deepEqual(orderedBorders([low,high,negative,zero,missing],null,{column:'value',direction:'descending'}).map(b=>b.a),['B','A','D','C','E']);
});
test('price colours follow the prices on screen and never guess', () => {
  const scale = priceScale([10, 20, 30, 40, 50, 60]);
  assert.equal(scale.stops.length, 6);
  assert.notEqual(scale.color(10), scale.color(60));
  assert.equal(scale.color(null), DARK.noPrice);
  assert.equal(priceScale([1, 2], LIGHT).color(null), LIGHT.noPrice);
  assert.equal(priceScale([]).stops.length, 0);
  assert.equal(priceScale([7, 7, 7]).stops.length, 1);
  assert.equal(priceScale([7, 7, 7, 7, 7, 7, 90]).stops.length, 2);
});
test('capacity is absent without a maximum, and its share may exceed 100 %', () => {
  const capacity = (mw, a_to_b, kind = 'nordic', a = 'SE3', b = 'DK_1') =>
    europeMap([], { zones: [], borders: [{ ...border(a, b, mw), capacity_kind: kind, capacity_at_flow: { a_to_b, b_to_a: 100 } }] }).borders[0].capacity;
  assert.deepEqual(capacity(-150, null), { mw: 100, kind: 'nordic', share: 150 });
  assert.equal(capacity(5, null), undefined);
  assert.equal(capacity(5, 0), undefined);
  assert.equal(capacity(5, -5), undefined);
  // Only trade is limited where the current goes its own way.
  assert.deepEqual(capacity(-233, 50, 'ntc', 'CH', 'DE_LU'), { mw: 100, kind: 'ntc' });
  assert.deepEqual(capacity(40, 50, 'offered', 'EE', 'LV'), { mw: 50, kind: 'offered' });
  for (const [a, b] of [['FR', 'GB'], ['GB', 'IE_SEM'], ['GR', 'IT_SUD'], ['IT_CSUD', 'IT_SARD'], ['IT_CSUD', 'ME']]) assert.equal(capacity(40, 50, 'ntc', a, b).share, 80);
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
  assert.deepEqual(low.stops.map(b => b.label), ['≤-40', '0', '40', '80', '120', '≥200']);
  assert.equal(low.color(-40), DARK.prices[0]);
  assert.equal(low.color(-400), DARK.prices[0]);
  assert.equal(low.color(0), DARK.prices[1]);
  assert.notEqual(low.color(-20), low.color(-40));
  assert.notEqual(low.color(20), low.color(40));
  assert.equal(low.color(20), '#3e7695');
  assert.equal(low.color(300), DARK.prices[5]);
  assert.equal(low.color(NaN), DARK.noPrice);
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

test('frequency uses its actual synchronous area, not mainland data for isolated grids',()=>{
  for(const id of ['SE_1','SE_2','SE3','SE4','DK2','FI','NO_2']) assert.equal(gridArea(id),'NSA');
  assert.equal(gridArea('DK_1'),'CESA');
  assert.equal(gridArea('FR'),'CESA');
  assert.equal(gridArea('IT_SICI'),'CESA');
  assert.equal(gridArea('GB'),'GBSA');
  assert.equal(gridArea('IE_SEM'),'ISA');
  for(const id of ['IS','CY','IT_SARD']) assert.equal(gridArea(id),null);
});

test('relative gradient keeps duplicate quantiles, minor differences and empty/one-value frames honest',()=>{
  const scale=priceScale([-10,-10,-10,5,5,200]);
  assert.equal(scale.stops[0].value,-10);assert.equal(scale.stops.at(-1).value,200);
  assert.equal(new Set(scale.stops.map(s=>s.value)).size,scale.stops.length);
  assert.notEqual(scale.color(25),scale.color(100));
  const flat=priceScale([7,7,7]);assert.equal(flat.stops.length,1);assert.equal(flat.color(7),DARK.prices[2]);
  const empty=priceScale([]);assert.equal(empty.color(null),DARK.noPrice);assert.equal(empty.color(12),DARK.prices[2]);
});
test('directional utilisation gradient shares exact anchors and progressive colours across both themes',()=>{
  for(const theme of [LIGHT,DARK]) {
    const scale=flowScale(theme);
    assert.deepEqual(scale.stops.map(s=>s.value),[0,70,90]);
    assert.equal(scale.color(undefined),theme.arrow);assert.equal(scale.color(0),theme.arrow);
    assert.equal(scale.color(70),theme.warn);assert.equal(scale.color(90),theme.full);assert.equal(scale.color(150),theme.full);
    assert.notEqual(scale.color(35),theme.arrow);assert.notEqual(scale.color(80),theme.warn);assert.notEqual(scale.color(80),theme.full);
    assert.equal(flowColourIndex(undefined),0);assert.equal(flowColourIndex(NaN),0);assert.equal(flowColourIndex(-1),0);assert.equal(flowColourIndex(80),80);assert.equal(flowColourIndex(116),90);
  }
});
