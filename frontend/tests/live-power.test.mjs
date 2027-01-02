import assert from 'node:assert/strict';
import { test } from 'node:test';
import { blamed, fromNed, lacking, latestMix, listed } from '../src/dashboard/live-power.ts';

const T0 = Date.parse('2026-01-01T12:00:00Z'), HOUR = 3_600_000;
const iso = ms => new Date(ms).toISOString();
const made = (type, value, at = T0) => ({ type, points: [{ start: iso(at - HOUR), end: iso(at), value: 1 }, { start: iso(at), end: iso(at + HOUR / 4), value }] });
const production = (...generation) => ({ zone: 'Z', generation });
const range = (type, low, normal, high, at = T0, silent_since = null) => ({ type, silent_since, hours: [{ start: iso(at), low, normal, high }] });
const usual = (...types) => ({ zone: 'Z', types });

test('a value is compared with what is usual in its own hour', () => {
  const mix = latestMix(production(made('nuclear', 900, T0 + HOUR / 2), made('fossil_gas', 400), made('waste', 100)),
    usual(range('nuclear', 950, 1000, 1050), range('fossil_gas', 100, 200, 300), range('waste', 50, 100, 150, T0 - HOUR)));
  assert.deepEqual(mix.rows.map(r => [r.name, r.level, r.usual?.normal]), [['Nuclear', 'below', 1000], ['Gas', 'above', 200], ['Waste', null, undefined]]);
  assert.equal(mix.total, 1400);
});
test('a difference that is small in the whole is not pointed out', () => {
  const mix = latestMix(production(made('nuclear', 1000), made('geothermal', 9)), usual(range('geothermal', 1, 2, 3)));
  assert.equal(mix.rows[1].level, null);
});
test('what has gone silent is named, never counted as zero', () => {
  const since = iso(T0 - 90 * HOUR);
  const mix = latestMix(production(made('nuclear', 1000)), usual(range('solar', 0, 5, 9, T0, since), range('wind_onshore', 0, 50, 90, T0, since), range('nuclear', 0, 5, 9, T0, since)), T0);
  assert.deepEqual(mix.silent.map(s => [s.name, s.since, s.usual.normal]), [['Wind', since, 50], ['Solar', since, 5]]);
  assert.equal(mix.rows.length, 1);
  assert.equal(listed(['a', 'b', 'c']), 'a, b and c');
  assert.equal(listed(['a']), 'a');
});
test('a type from another time than most is marked', () => {
  const mix = latestMix(production(made('nuclear', 9), made('biomass', 5, T0 - 5 * HOUR), made('waste', 1), made('solar', 1, T0 + HOUR), made('other', 0, T0 + 3 * HOUR)));
  assert.equal(mix.at, iso(T0));
  assert.deepEqual(mix.rows.map(r => r.apart), [false, true, false, false, true]);
});
test('another zone\'s figures are not used', () => {
  const mix = latestMix(production(made('nuclear', 9)), { ...usual(range('nuclear', 1, 2, 3)), zone: 'Y' });
  assert.equal(mix.rows[0].usual, null);
});
test('what is usual passes evenly from hour to hour', () => {
  const hours = [0, 100].map((n, i) => ({ start: iso(T0 + i * HOUR), low: n, normal: n, high: n }));
  const at = ms => latestMix(production(made('solar', 1, ms)), usual({ type: 'solar', silent_since: null, hours })).rows[0].usual?.normal;
  // The middles of the quarters from 12:45 and 12:15.
  assert.deepEqual([at(T0 + HOUR * 3 / 4), at(T0 + HOUR / 4), at(T0 + 3 * HOUR)], [37.5, 0, undefined]);
});
test('silent types are blamed only for what they can explain, and dated if they agree', () => {
  const silent = (name, normal, since = 'x') => ({ type: name, name, since, usual: { low: 0, normal, high: 0 } });
  assert.equal(blamed([silent('Oil', 5)], 1000), null);
  assert.equal(blamed([silent('Wind', 500)], -1000), null);
  assert.deepEqual(blamed([silent('Wind', 500)], 1000), { names: ['wind'], since: 'x' });
  assert.equal(blamed([silent('Wind', 500), silent('Solar', 5, 'y')], 1000).since, null);
});
test('a sum without every operator is shown as incomplete and not compared', () => {
  const partial = { from: iso(T0), missing: ['TenneT'] };
  const values = production(made('nuclear', 100), { ...made('solar', 3), partial }, { ...made('wind_onshore', 500), partial });
  const mix = latestMix(values, usual(range('wind_onshore', 5000, 6000, 7000, T0, iso(T0 - 90 * HOUR))));
  assert.deepEqual(mix.rows.map(r => [r.name, r.mw, r.missing, r.usual, r.level]),
    [['Wind', 500, ['TenneT'], null, null], ['Nuclear', 100, [], null, null], ['Solar', 3, ['TenneT'], null, null]]);
  assert.deepEqual([mix.total, mix.silent], [603, []]);
  assert.equal(lacking(mix.rows), 'wind and solar without TenneT');
  const row = (name, ...missing) => ({ name, missing });
  assert.equal(lacking([row('Wind', 'TenneT'), row('Gas'), row('Solar', 'Amprion', 'TenneT'), row('Offshore wind', 'TenneT')]),
    'wind and offshore wind without TenneT, solar without Amprion and TenneT');
});
test('NED is recognised by its credit', () => {
  const credit = source => ({ attribution: 'x', terms: '', source });
  assert.equal(fromNed([credit('https://a.example/'), credit('https://ned.nl/')]), true);
  assert.equal(fromNed([credit('https://a.example/ned.nl')]), false);
});

test('preliminary range shows median and honest count without below/above alarm or false blamed silence', () => {
  const hour = (days,normal) => ({start:iso(T0),low:normal-10,normal,high:normal+10,days,confidence:days<30?'preliminary':'established'});
  for(const days of [6,7,29,30]) {
    const compare=usual({type:'nuclear',silent_since:null,hours:[hour(days,100)]});
    const row=latestMix(production(made('nuclear',20)),compare).rows[0];
    assert.equal(row.usual?.days,days>=7?days:undefined);
    assert.equal(row.level,days>=30?'below':null);
  }
  const mixed={type:'nuclear',silent_since:null,hours:[hour(30,100),{...hour(7,150),start:iso(T0+HOUR)}]};
  const row=latestMix(production(made('nuclear',20,T0+HOUR/2)),usual(mixed)).rows[0];
  assert.equal(row.usual.confidence,'preliminary');
  assert.equal(row.usual.days,7);
  assert.equal(row.level,null);
  assert.equal(blamed([{name:'Nuclear',since:'x',usual:hour(7,100)}],20),null);
});

test('typical quartiles interpolate with the median without changing outer alarm thresholds', () => {
  const hour=(n,days=30) => ({start:iso(T0+n*HOUR),low:n*100-50,q25:n*100-10,normal:n*100,q75:n*100+10,high:n*100+50,days,confidence:days<30?'preliminary':'established'});
  const data = (hours,mw=60, shifted=T0+HOUR*3/4) => latestMix(production(made('solar',mw,shifted)),usual({type:'solar',silent_since:null,hours})).rows[0];
  const a=hour(0),b=hour(1);
  const x=data([a,b]);
  assert.deepEqual([x.usual.low,x.usual.q25,x.usual.normal,x.usual.q75,x.usual.high],[-12.5,27.5,37.5,47.5,87.5]);
  assert.equal(x.level,null,'outside the middle half, still inside the outer range');
  assert.equal(data([a,b],100).level,'above');
  assert.equal(data([a,hour(1,7)],100).level,null,'preliminary is never an alarm');
  const {q25,q75,...old}=b;
  assert.equal(data([a,old]).usual.q25,undefined);
  assert.equal(data([a,old],60,T0+HOUR*3/8).usual.q25,-10,'zero weight legacy neighbour does not hide exact quartiles');
  assert.equal(data([a,{...b,q25:500}]).usual.q25,undefined);
});
