import assert from 'node:assert/strict';
import { test } from 'node:test';
import { chooseExplorerSeries, clearExplorerDay, defaultExplorerFilters, includesExplorerFilter, latestRateDay, resetExplorerFilters, restoreExplorerFilters } from '../src/dashboard/explorer-filters.ts';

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
test('explicit reset returns to all dates with default measure and sort',()=>{
  const reset=resetExplorerFilters(catalog,now);
  assert.deepEqual(reset,{...defaultExplorerFilters(now),initialized:true,areas:null,sources:null,variants:null});
});

test('first opening a long-lived dashboard has no implicit date',()=>{
  const first=restoreExplorerFilters(defaultExplorerFilters(now-86400_000),catalog,now);
  assert.equal(first.filters.day,'');
  assert.equal(first.filters.measure,'physical_flow');
});

const rate=(id,area,unit,date,source='ecb')=>({...row(id,'exchange_rate',area,source,'',unit),area_kind:'currency',latest_start_s:date?Date.parse(date+'T00:00:00Z')/1000:undefined});
const rates=[rate(10,'SEK','SEK/EUR','2026-12-29'),rate(11,'GBP','EUR/GBP','2026-12-30'),rate(12,'UAH','EUR/UAH','2026-12-31','nbu')];
test('all-first measures include every unit, area, source and variant; latest date is real',()=>{
  const all=chooseExplorerSeries(defaultExplorerFilters(Date.UTC(2027,0,2)),[...catalog,...rates],'exchange_rate');
  assert.equal(all.unit,'');assert.equal(all.areas,null);assert.equal(all.sources,null);assert.equal(all.variants,null);
  assert.equal(all.day,'');assert.equal(latestRateDay([rates[0]]),'2026-12-29');assert.equal(latestRateDay([rates[2]]),'2026-12-31');assert.equal(latestRateDay([rate(14,'MDL','EUR/MDL',undefined,'bnm')]),undefined);
  const later=rate(13,'ISK','EUR/ISK','2026-12-30');
  const restored=restoreExplorerFilters(all,[...rates,later]);
  assert.equal(restored.filters.areas,null);assert.ok(includesExplorerFilter(restored.filters.areas,later.area));
  assert.equal(includesExplorerFilter([],later.area),false);
  const narrowed={...all,areas:['SEK']};assert.deepEqual(restoreExplorerFilters(narrowed,[...rates,later]).filters,narrowed);
  const explicit={...all,day:'2027-01-02'};assert.equal(chooseExplorerSeries(explicit,rates,'exchange_rate').day,explicit.day);
  assert.equal(chooseExplorerSeries(defaultExplorerFilters(now),catalog,'generation').unit,'');
});

test('clearing a date retains series filters and resets incompatible day-only filters',()=>{
  const cleared=clearExplorerDay(saved);
  assert.deepEqual(cleared,{...saved,day:'',start:'',end:'',quality:'',search:'',low:undefined,high:undefined,sort:'start',desc:true});
});
