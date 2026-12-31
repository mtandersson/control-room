import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compareHistory } from '../src/dashboard/compare-history.ts';
const day=(date,mean,extra={})=>({date,mean,min:mean,max:mean,partial:false,...extra});
test('completed calendar days align distinct zones, preserve zero and negative, leave incomplete and unknown as gaps',()=>{
  const rows=compareHistory([
    [day('2026-12-29',0),day('2026-12-30',-20),day('2026-12-31',900)],
    [day('2026-12-29',10,{partial:true}),day('2026-12-30',20,{missing:'region'})],
    [day('2026-12-30',50)]
  ],'2026-12-31',30);
  assert.equal(rows.length,30);
  assert.deepEqual(rows.slice(-2).map(row=>[row.id,row.values]),[
    ['2026-12-29',[0,null,null]],['2026-12-30',[-20,null,50]]
  ]);
  assert.equal(rows.at(-1).at,Date.parse('2026-12-29T23:00:00Z'));
});
test('complete months use actual day durations and do not aggregate a partial month',()=>{
  const march=Array.from({length:31},(_,i)=>day(`2026-03-${String(i+1).padStart(2,'0')}`,i===28?100:0));
  const rows=compareHistory([march,march.slice(0,-1),[...march.slice(0,-1),day('2026-03-31',30,{partial:true})]],'2026-04-15','months');
  assert.equal(rows.length,13);
  assert.equal(rows.at(-1).id,'2026-03');
  assert.ok(Math.abs(rows.at(-1).values[0]-100*23/(31*24-1))<1e-8);
  assert.deepEqual(rows.at(-1).values.slice(1),[null,null]);
});
