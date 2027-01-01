import assert from 'node:assert/strict';
import { test } from 'node:test';
import { chooseExplorerSeries, defaultExplorerFilters, resetExplorerFilters, restoreExplorerFilters } from '../src/dashboard/explorer-filters.ts';

const row=(id,measure,area,source,variant='',unit='MW',to_area=null)=>({id,measure,area_kind:to_area?'border':'zone',area,to_area,source,variant,unit});
const catalog=[
  row(1,'physical_flow','SE3','a','','MW','SE4'),
  row(2,'generation','SE4','a','solar'),
  row(3,'generation','SE4','b','wind'),
  row(4,'generation','SE3','b','solar'),
  row(5,'generation','SE4','c','solar','GW'),
];
const now=Date.UTC(2026,11,30,12);
const saved={...chooseExplorerSeries(defaultExplorerFilters(now),catalog,'generation','MW'),areas:['SE4'],sources:['a'],variants:['solar'],
  day:'2026-12-29',start:'06:00',end:'18:00',search:'sample',low:0,high:100,quality:'Recorded',sort:'value',desc:false};

test('restoring all applicable filters keeps the complete query and explicit empty selections',()=>{
  assert.deepEqual(restoreExplorerFilters(saved,catalog),{filters:saved,notice:''});
  const empty={...saved,sources:[]};
  assert.deepEqual(restoreExplorerFilters(empty,catalog),{filters:empty,notice:''});
  assert.deepEqual(restoreExplorerFilters(saved,[]),{filters:saved,notice:''});
});
test('retired option is removed, with a specific notice; no broadened query',()=>{
  const retired=restoreExplorerFilters(saved,catalog.filter(row=>row.source!=='a'));
  assert.deepEqual(retired.filters,{...saved,sources:[]});
  assert.match(retired.notice,/sources: a/);
});
test('retired measure/unit explains fallback, preserves date/window and clears incomparable filters',()=>{
  for(const rows of [catalog.filter(row=>row.measure!=='generation'),catalog.filter(row=>row.measure!=='generation'||row.unit!=='MW')]){
    const next=restoreExplorerFilters(saved,rows);
    assert.match(next.notice,/no longer available/);
    assert.match(next.notice,/no series selected/);
    assert.deepEqual(next.filters.areas,[]);assert.deepEqual(next.filters.sources,[]);assert.deepEqual(next.filters.variants,[]);
    assert.equal(next.filters.day,saved.day);assert.equal(next.filters.start,saved.start);assert.equal(next.filters.end,saved.end);
    assert.equal(next.filters.low,undefined);assert.equal(next.filters.high,undefined);
    assert.equal(next.filters.search,'');assert.equal(next.filters.quality,'');assert.equal(next.filters.sort,'start');
  }
});
test('explicit reset returns to current-day defaults including measure and sort',()=>{
  const reset=resetExplorerFilters(catalog,now);
  assert.deepEqual(reset,{...defaultExplorerFilters(now),initialized:true,areas:['SE3 → SE4'],sources:['a'],variants:['']});
});

test('first opening a long-lived dashboard uses the UTC day at first catalogue load',()=>{
  const first=restoreExplorerFilters(defaultExplorerFilters(now-86400_000),catalog,now);
  assert.equal(first.filters.day,'2026-12-30');
  assert.equal(first.filters.measure,'physical_flow');
});
