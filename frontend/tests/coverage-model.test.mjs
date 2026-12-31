import test from 'node:test';
import assert from 'node:assert/strict';
import { absent,best,covered,estimated,percentage,WINDOW,DAY } from '../src/dashboard/coverage-model.ts';
const series=(variant,seconds,estimate=0)=>({variant,unit:'MW',days:Array.from({length:7},()=>({covered_seconds:seconds,estimated_seconds:estimate,first:null,last:null})),latest_end:123,latest_written:123,min_interval_seconds:900,max_interval_seconds:900,latest_interval_seconds:900});
const source=(area,source,series,configured=true)=>({area,source,series,configured,credit:{},note:''});
test('coverage never rounds a gap into full and estimates remain a subset',()=>{
  assert.equal(percentage(WINDOW), '100%');
  assert.equal(percentage(WINDOW-1), '99.9%');
  assert.equal(percentage(0), '0%');
  assert.equal(percentage(1), '<0.1%');
  assert.equal(covered(series('solar',DAY)),WINDOW);
  assert.equal(estimated(series('solar',DAY,900)),7*900);
});
test('generation is weakest known type of one source, not a sum or union',()=>{
  const profile={sources:[
    source('SE4','first',[series('solar',DAY),series('wind',DAY/2)]),
    source('SE4','second',[series('solar',DAY/2),series('wind',DAY)]),
    source('SE3','partial-area',[series('solar',DAY)]),
  ]};
  assert.equal(best(profile,'SE4').seconds,WINDOW/2);
  assert.equal(best(profile,'SE4').series.variant,'wind');
  assert.equal(best(profile,'SE4').source.source,'first');
});
test('unsupported, unconfigured, partial area and missing series are distinct',()=>{
  assert.equal(absent({sources:[]},'SE4'),'No supported reader');
  assert.equal(absent({sources:[source('SE4','unconfigured',[],false)]},'SE4'),'Not configured');
  assert.equal(absent({sources:[source('SE4','configured',[])]},'SE4'),'No stored series');
  assert.equal(absent({sources:[source('SE4','configured',[]),source('SE3','partial',[series('solar',DAY)])]},'SE4'),'Partial-area only');
});
