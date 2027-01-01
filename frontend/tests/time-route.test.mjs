import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readDashboardRoute, usesLiveReaders, canRefreshEurope } from '../src/dashboard/dashboard-route.ts';
import { readTimeRoute,writeTimeRoute,utcInstant,defaultChart,oldestTime,rangeFor } from '../src/dashboard/time-route.ts';
const now=Date.parse('2026-12-15T12:15:00Z');
const url=query=>new URL('http://localhost/?'+query);
const iso=ms=>new Date(ms).toISOString();
const route=(query,view='area')=>readTimeRoute(url(query),view,now);

test('canonical UTC validates actual dates without normalizing malformed/local times',()=>{
 for(const value of ['2026-02-30T00:00:00Z','2026-12-15T12:15Z','2026-12-15T13:15:00+01:00','2026-12-15T12:15:00.001Z','bad',null])assert.equal(utcInstant(value),null);
 for(const value of ['2026-10-25T00:15:00Z','2026-10-25T01:15:00.000Z'])assert.equal(utcInstant(value),Date.parse(value));
 assert.match(route('at=bad').error,/invalid/);
 assert.match(route('at=2026-10-25T00:15:00Z&at=2026-10-25T01:15:00Z').error,/invalid/);
});
test('exact past instant expands map range; expired and future physical times fail explicitly',()=>{
 const at=Date.parse('2026-10-25T01:15:00Z');
 assert.equal(route('at='+iso(at),'map').at,at);
 assert.equal(route('at='+iso(at),'map').mapDays,90);
 assert.equal(route('at='+iso(oldestTime(now)),'map').at,oldestTime(now));
 assert.match(route('at='+iso(oldestTime(now)-1000),'map').error,/older/);
 const future=now+900_000;assert.match(route('at='+iso(future),'map').error,/future/);
 assert.equal(route('at='+iso(future),'area').at,future);
 assert.match(route('at=2026-12-18T00:00:00Z','area').error,/horizon/);
 assert.equal(rangeFor(at,now,7),90);
});
test('preserve range and exact zoom independently of selected instant and unrelated route settings',()=>{
 const at=Date.parse('2026-11-16T23:15:00Z');
 const chart={days:30,anchor:Date.parse('2026-12-15T12:15:00Z'),zoomed:{from:Date.parse('2026-11-16T23:00:00Z'),to:Date.parse('2026-11-19T23:00:00Z')}};
 const address=url('view=area&zone=SE4&basemap=local&at=bad');writeTimeRoute(address,'area',at,30,chart,now);
 const restored=readTimeRoute(address,'area',now);assert.equal(restored.at,at);assert.equal(restored.mapDays,30);assert.equal(restored.chart.days,30);assert.deepEqual(restored.chart.zoomed,chart.zoomed);assert.equal(address.searchParams.get('basemap'),'local');
 const live=new URL(address);writeTimeRoute(live,'area',null,7,defaultChart(),now);assert.equal(live.searchParams.get('at'),null);assert.equal(live.searchParams.get('range'),null);assert.equal(live.searchParams.get('chartFrom'),null);
 const links=new URL(address);writeTimeRoute(links,'links',at,30,chart,now);assert.equal(links.searchParams.get('at'),null);assert.equal(links.searchParams.get('chartDay'),null);
 const invalid=route('at='+iso(at)+'&range=invalid&chartFrom=bad');assert.equal(invalid.at,at);assert.match(invalid.error,/range/);
});

test('dashboard routes resolve saved and current zones without changing explicit links', () => {
  const cases = [
    ['', 'map', false, null],
    ['view=unknown&zone=', 'map', false, null],
    ['zone=SE4&at=bad', 'map', true, null],
    ['zone=SE4&at=2026-10-25T00:15:00Z', 'map', true, Date.parse('2026-10-25T00:15:00Z')],
    ['zone=SE4&at=2026-10-25T01:15:00Z', 'map', true, Date.parse('2026-10-25T01:15:00Z')],
    ['view=area&zone=SE4&at='+iso(now+900000), 'area', false, now+900000],
    ['view=area&range=30&chartFrom=2026-12-01T00:00:00Z&chartTo=2026-12-02T00:00:00Z', 'area', false, null],
    ['view=wall&zone=SE4', 'wall', false, null],
  ];
  for (const [query,view,panel,at] of cases) {
    const address = url(query);
    const direct = readDashboardRoute(address,now,'SE3');
    const restored = readDashboardRoute(address,now,'FI');
    assert.deepEqual([direct.view,direct.panel,direct.at],[view,panel,at],query);
    assert.equal(direct.invalidTime,query.includes('at=bad'));
    assert.equal(direct.zone,address.searchParams.get('zone') || 'SE3');
    assert.deepEqual(restored,{...direct,zone:address.searchParams.get('zone') || 'FI'});
    if (query.includes('chartFrom')) {
      assert.equal(direct.chart.days,30);
      assert.deepEqual(direct.chart.zoomed,{from:Date.UTC(2026,11,1),to:Date.UTC(2026,11,2)});
    }
  }
});

test('static views stop readers and selected Areas use dedicated queries', () => {
  for (const view of ['sources','coverage']) {
    assert.equal(usesLiveReaders(view),false);
    assert.equal(canRefreshEurope(view,null),false);
  }
  assert.ok(usesLiveReaders('area'));
  assert.ok(canRefreshEurope('area',null));
  for (const instant of [now-900000,now+900000]) {
    assert.equal(canRefreshEurope('area',instant),false);
  }
  assert.ok(canRefreshEurope('map',now-900000));
});
