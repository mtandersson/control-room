import assert from 'node:assert/strict';
import { test } from 'node:test';
import { combine, limits, overlap, countriesOf, hasZoneFigures, GROUPS, countryName, partial, perMonth, perYear, share, withoutLeadingZeros } from '../src/dashboard/mix-model.ts';
import { DARK, LIGHT } from '../src/dashboard/theme.ts';

const month = (id, gwh, estimated = false) => ({ month: id, estimated, gwh });
const year = (y, gwh) => Array.from({ length: 12 }, (_, i) => month(`${y}-${String(i + 1).padStart(2, '0')}`, gwh));

test('years sum their months and say when they are not whole', () => {
  const [whole, part] = perYear([...year(2024, { hydro: 10, coal: 5, gas: 5 }), month('2025-01', { hydro: 30 }, true)]);
  assert.equal(whole.total, 240);
  assert.deepEqual(whole.groups, { hydro: 120, burned: 120 });
  assert.equal(whole.types.coal, 60);
  assert.equal(partial(whole), false);
  assert.equal(partial(part), true);
  assert.equal(part.estimated, true);
});
test('zeros before the first production are unknown, later ones are real', () => {
  const months = withoutLeadingZeros([month('2010-12', { hydro: 5, wind: 0 }), month('2011-01', { hydro: 5, wind: 2 }), month('2011-02', { hydro: 5, wind: 0 })]);
  assert.deepEqual(months.map(m => m.gwh.wind), [undefined, 2, 0]);
  assert.deepEqual(withoutLeadingZeros([month('2008-01', { wind: 0 }), month('2008-02', { wind: 1 })]).map(m => m.month), ['2008-02']);
});
test('a type nobody has grouped still counts', () => {
  const [p] = perMonth([month('2025-01', { hydro: 1, fusion: 3 })], null);
  assert.equal(p.groups.other, 3);
  assert.equal(p.total, 4);
  assert.equal(partial(p), false);
});
test('months are the newest 24 or one year', () => {
  const months = [2022, 2023, 2024].flatMap(y => year(y, { hydro: 1 }));
  assert.equal(perMonth(months, null)[0].id, '2023-01');
  assert.equal(perMonth(months, '2022').at(-1).id, '2022-12');
});
test('a figure for only some of the months is marked', () => {
  const [p] = perYear([month('2024-01', { coal: 1, hydro: 1 }), month('2024-02', { thermal: 1, hydro: 1 })]);
  assert.deepEqual([...p.short].sort(), ['coal', 'thermal']);
});
test('years and months without figures keep their place', () => {
  const months = [month('2015-12', { hydro: 1 }), month('2017-02', { hydro: 1 })];
  assert.deepEqual(perYear(months).map(p => [p.id, p.months, p.groups.hydro]), [['2015', 1, 1], ['2016', 0, undefined], ['2017', 1, 1]]);
  assert.equal(perMonth(months, null).length, 15);
  assert.equal(perMonth(months, null)[1].id, '2016-01');
  assert.deepEqual(perMonth(months, '2016'), []);
});
test('a missing type has no share', () => {
  assert.equal(share(undefined, 10), null);
  assert.equal(share(1, 0), null);
  assert.equal(share(5, 20), 25);
});
test('every group has a colour in both themes, and countries a name', () => {
  for (const { id } of GROUPS) assert.ok(DARK.mix[id] && LIGHT.mix[id]);
  assert.equal(countryName('EL'), 'Greece');
  assert.equal(countryName('UK'), 'United Kingdom');
  assert.equal(countryName('SE'), 'Sweden');
});

test('a country with several zones is listed once, by name', () => {
  assert.deepEqual(countriesOf(['SE_3', 'NO_1', 'SE_4', 'DE_LU', 'FI']), [
    { code: 'FI', zone: 'FI', name: 'Finland' }, { code: 'DE', zone: 'DE_LU', name: 'Germany' },
    { code: 'NO', zone: 'NO_1', name: 'Norway' }, { code: 'SE', zone: 'SE_3', name: 'Sweden' }]);
  assert.deepEqual(['SE_3', 'FI', 'DK_1', 'DE_LU'].map(hasZoneFigures), [true, true, false, false]);
});

test('several areas are summed as energy over the months they share', () => {
  const a = [month('2024-01', { hydro: 90, wind: 10 }), month('2024-02', { hydro: 90 }), month('2024-03', { hydro: 90, wind: 10 })];
  const b = [month('2024-02', { nuclear: 900, wind: 10 }, true), month('2024-03', { nuclear: 900, wind: 90 }), month('2024-04', { nuclear: 1 })];
  const both = combine([a, b]);
  assert.deepEqual(both.map(m => [m.month, m.estimated, m.gwh]), [
    ['2024-02', true, { hydro: 90, nuclear: 900, wind: 10 }], ['2024-03', false, { hydro: 90, nuclear: 900, wind: 100 }]]);
  const [year] = perYear(both);
  assert.equal(share(year.groups.hydro, year.total).toFixed(2), '8.61', 'not the average of 95 and 0');
  assert.deepEqual([...year.short], ['wind'], 'one area has wind but no figure for February');
  assert.deepEqual(limits([{ name: 'A', months: a }, { name: 'B', months: b }], both), { first: '2024-02', last: '2024-03', starts: ['B'], ends: ['A'] });
  assert.deepEqual(combine([a, []]), []);
  // Unsplit fuel before the split, and a trace of nuclear, are not gaps.
  const split = [month('2024-01', { thermal: 100, nuclear: .001 }), month('2024-02', { gas: 100 })];
  const [, later] = combine([split, [month('2024-01', { thermal: 5, nuclear: 900 }), month('2024-02', { thermal: 5, nuclear: 900 })]]);
  assert.ok(!later.missing.has('thermal') && !later.missing.has('nuclear') && !later.missing.has('burned'));
});

test('a country is never summed with its own zones', () => {
  assert.ok(overlap('country:SE', 'zone:SE3') && overlap('zone:FI', 'country:FI') && overlap('zone:SE3', 'zone:SE3'));
  assert.ok(!overlap('zone:SE3', 'zone:SE4') && !overlap('country:SE', 'zone:NO_1'));
});
