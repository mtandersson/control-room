import assert from 'node:assert/strict';
import { test } from 'node:test';
import { historyPreview,HISTORY_PREVIEW_LIMIT,intervalChartData } from '../src/dashboard/explorer-preview.ts';
const series=(id,unit='SEK/EUR')=>({id,unit});
const row=(id,start,end,value,estimated=0,legacy=0)=>[id,start,end,value,estimated,100,legacy];

test('no-date preview uses only actual loaded rows, preserves zero and provenance, and sorts a copy',()=>{
  const rows=[row(1,86400*5,86400*6,11.2),row(2,86400*4,86400*5,0,1),row(1,86400,86400*2,11.1,0,1)];
  const original=structuredClone(rows);const preview=historyPreview(rows,[series(1),series(2),series(3)]);
  assert.deepEqual(rows,original);
  assert.deepEqual(preview.points,[rows[2],rows[0],rows[1]]);
  assert.deepEqual(preview.series,[series(1),series(2)]);
  assert.equal(preview.from,86400);assert.equal(preview.to,86400*6);assert.equal(preview.observed,2);assert.equal(preview.estimated,1);assert.equal(preview.legacy,1);assert.equal(preview.capped,false);
});
test('loaded pages extend the exact preview until a deterministic 500-row cap',()=>{
  const rows=Array.from({length:701},(_,i)=>row(1,(700-i)*86400,(701-i)*86400,i));
  const first=historyPreview(rows.slice(0,100),[series(1)]);const expanded=historyPreview(rows.slice(0,200),[series(1)]);const capped=historyPreview(rows,[series(1)]);
  assert.equal(first.points.length,100);assert.equal(expanded.points.length,200);assert.ok(expanded.from<first.from);assert.equal(expanded.to,first.to);
  assert.equal(capped.points.length,HISTORY_PREVIEW_LIMIT);assert.equal(capped.from,rows[HISTORY_PREVIEW_LIMIT-1][1]);assert.equal(capped.to,rows[0][2]);assert.equal(capped.capped,true);
  const asc=historyPreview([...rows].reverse(),[series(1)]);assert.equal(asc.from,0);assert.equal(asc.to,HISTORY_PREVIEW_LIMIT*86400);
});
test('incompatible units, too many series, no readings and missing rows do not produce a misleading chart',()=>{
  const rows=[row(1,0,1,2),row(2,0,1,3)];
  assert.equal(historyPreview(rows,[series(1),series(2,'EUR/GBP')]),null);
  assert.equal(historyPreview(rows,Array.from({length:9},(_,i)=>series(i+1))),null);
  assert.equal(historyPreview([],[series(1)]),null);
  assert.equal(historyPreview([row(1,0,1,null)],[series(1)]),null);
  const legacy=historyPreview([row(1,0,1,10,0,1)],[series(1)]);assert.equal(legacy.observed,0);assert.equal(legacy.legacy,1);
});

test('plot data breaks at missing days and legacy intervals instead of carrying a value',()=>{
  const rows=[row(1,0,86400,11),row(1,3*86400,4*86400,12),row(1,4*86400,5*86400,99,0,1),row(1,5*86400,6*86400,0)];
  const actual=intervalChartData(rows,1,0,6*86400).map(d=>d.value);
  assert.deepEqual(actual,[[0,11],[86400000,11],[86400000,null],[259200000,12],[345600000,12],[345600000,null],[432000000,null],[432000000,0],[518400000,0]]);
});
