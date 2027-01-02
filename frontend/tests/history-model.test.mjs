import assert from 'node:assert/strict';
import { test } from 'node:test';
import { checkedHistory, historicalBalance, historicalHour, historicalReadings, uniqueCredits } from '../src/dashboard/history-model.ts';
import { stepPoints } from '../src/dashboard/model.ts';

const h=3_600_000, at=Date.UTC(2026,0,1,12), zone='SE3';
const iso = ms=>new Date(ms).toISOString();
const source={attribution:'Invented source',source:'https://example.invalid/',terms:'https://example.invalid/terms'};
const read=(type,mw,missing=[],estimated=false)=>({type,mw,missing,estimated,source:mw===null?null:source});
const flow=(a,b,mw,estimated=false)=>({a,b,mw,estimated,source:mw===null?null:source});
const hour=(i,changes={})=>({start:iso(at-(24-i)*h),end:iso(at-(23-i)*h),generation:[read('solar',120)],load:read('load',90),
  storage:[read('battery',10)],flows:[flow('FI','SE3',20),flow('SE3','SE4',30)],comparable:true,missing:[],...changes});
const frame=(fn=hour)=>({mode:'private-live-zone-history',zone,at:iso(at),hours:Array.from({length:24},(_,i)=>fn(i))});

test('exact selected instant is the exclusive end of the last completed hour', () => {
  const f=frame();
  assert.equal(checkedHistory(f,{zone,at}),f);
  assert.throws(()=>checkedHistory(f,{zone,at:at+h}),/selected hour/);
  assert.throws(()=>checkedHistory(f,{zone:'FI',at}),/selected hour/);
  assert.throws(()=>checkedHistory({...f,hours:f.hours.slice(1)},{zone,at}),/selected hour/);
  const future=frame(i=>i===23?hour(i,{end:iso(at+h)}):hour(i));
  assert.throws(()=>checkedHistory(future,{zone,at}),/selected hour/);
});

test('selected hour uses measured storage, border directions and separate net and residual', () => {
  const f=historicalBalance(frame());
  assert.equal(f.at,at-h);
  assert.equal(f.production,120);
  assert.equal(f.load,90);
  assert.equal(f.storage,10);
  assert.equal(f.imports,20);
  assert.equal(f.exports,30);
  assert.equal(f.net,10);
  assert.equal(f.difference,10);
  assert.deepEqual(f.panel.groups.map(g=>g.total),[140,130]);
  assert.equal(f.panel.netStatus,'Net exporter');
  assert.equal(f.day.hours,24);
  assert.ok(f.day.percent>0);
});

test('missing borders give no exchange or residual; production partial scope suppresses comparison independently of net', () => {
  const missing=historicalHour(zone,hour(23,{flows:[flow('FI','SE3',null),flow('SE3','SE4',30)],comparable:false,missing:['FI flow']}));
  assert.equal(missing.net,null);
  assert.equal(missing.imports,null);
  assert.equal(missing.exports,null);
  assert.equal(missing.difference,null);
  const partial=historicalBalance(frame(i=>i===23?hour(i,{generation:[read('solar',120,['small plants'])],comparable:false,missing:['solar scope']}):hour(i)));
  assert.equal(partial.production,120); // actual reported subset, not a complete total
  assert.equal(partial.panel.net,10);
  assert.equal(partial.panel.comparable,false);
  assert.equal(partial.difference,null);
  assert.deepEqual(partial.panel.groups.map(g=>g.total),[null,null]);
  assert.equal(partial.day.hours,23);
});

test('zero is measured, no storage series or catalog connection is not measured zero', () => {
  const z=historicalBalance(frame(i=>hour(i,{generation:[read('solar',0)],load:read('load',0),storage:[],flows:[flow('FI','SE3',0)]})));
  assert.equal(z.panel.net,0); assert.equal(z.panel.netStatus,'Balanced exchange');
  assert.equal(z.storage,null);
  assert.equal(z.day.hours,24);
  assert.equal(z.day.percent,null);
  const isolated=historicalBalance(frame(i=>hour(i,{storage:[],flows:[]})));
  assert.equal(isolated.panel.net,null);
  assert.equal(isolated.panel.netStatus,'No catalog connections');
  assert.equal(isolated.reasons.storage,'No reported storage series.');
});

test('24h chart preserves reversal and estimated readings; incomplete hours are gaps and fewer than 18 cannot estimate', () => {
  const f=frame(i=>i<17?hour(i,{flows:[flow('FI','SE3',20),flow('SE3','SE4',10,true)]}):
    hour(i,{generation:[read('solar',null)],flows:[flow('FI','SE3',null)],comparable:false,missing:['solar','FI flow']}));
  const history=historicalReadings(f,'exchange');
  assert.equal(history[0].value,-10); assert.equal(history[0].quality,'estimated');
  assert.equal(history[17].value,null);
  assert.equal(history.at(-1).end,iso(at));
  assert.ok(stepPoints(history).some(([,v])=>v===null));
  assert.equal(historicalReadings(f,'generation')[17].value,null);
  assert.equal(historicalBalance(f).day.hours,17);
  assert.equal(historicalBalance(f).day.percent,null);
  assert.equal(historicalBalance(f).dayEstimated,true);
});


test('historical attribution follows measured contributors per metric and comparable hour', () => {
  const older={attribution:'Older NED generation',source:'https://ned.nl/',terms:'https://ned.nl/terms'};
  const omitted={attribution:'Not measured',source:'https://example.invalid/omitted',terms:'https://example.invalid/terms'};
  const alternative={...source,terms:'https://example.invalid/other-terms'};
  const f=frame(i=>i===0?hour(i,{generation:[{...read('solar',0),source:older}],load:{...read('load',90),source:alternative}}):
    i===1?hour(i,{comparable:false,missing:['solar'],generation:[{...read('solar',null),source:omitted}]}):hour(i));
  const generation=historicalReadings(f,'generation');
  assert.deepEqual(generation[0].sources,[older]);
  assert.equal(generation[0].source,older.attribution);
  assert.deepEqual(generation[1].sources,[]);
  assert.equal(generation[1].value,null);
  assert.deepEqual(uniqueCredits(generation.flatMap(r=>r.sources)),[older,source]);
  assert.deepEqual(uniqueCredits(historicalReadings(f,'load').flatMap(r=>r.sources)),[alternative,source]);
  assert.deepEqual(uniqueCredits(historicalReadings(f,'exchange').flatMap(r=>r.sources)),[source]);
  const result=historicalBalance(f);
  assert.deepEqual(result.selectedSources,[source]);
  assert.deepEqual(result.dailySources,[older,source,alternative]);
  assert.equal(result.day.hours,23);
});

test('historical mix preserves measured zero, missing and flagged rows, and uses only matching historical normal ranges', async () => {
  const {historicalMix}=await import('../src/dashboard/history-model.ts');
  const alternate={...source,source:'https://example.invalid/another'};
  const f=frame(i=>hour(i,{generation:[
    read('solar',0),read('nuclear',120),read('hydro',80,[],true),
    read('wind',null,['Missing wind interval']),read('gas',60,['small plants']),
    {...read('biomass',40),source:alternate},
  ]}));
  const baseline=(type,n)=>({type,range:{low:n-10,q25:n-5,normal:n,q75:n+5,high:n+10},source,days:30,seasons:[{used:true},{used:true}],unavailable:null});
  f.usual={timezone:'Europe/Stockholm',local_start:'2026-01-01 11:00 +01:00',unavailable:null,
    types:[baseline('solar',0),baseline('nuclear',200),baseline('hydro',60),baseline('wind',20),baseline('gas',100),baseline('biomass',20)]};
  const m=historicalMix(f), by=Object.fromEntries(m.rows.map(r=>[r.type,r]));
  assert.equal(m.at,iso(at-h));
  assert.equal(m.total,300);
  assert.equal(m.incomplete,true);
  assert.equal(m.rows.at(-1).type,'wind');
  assert.equal(by.solar.mw,0);
  assert.equal(by.solar.usual.normal,0);
  assert.deepEqual([by.solar.usual.q25,by.solar.usual.q75],[-5,5]);
  assert.equal(by.solar.level,null);
  assert.equal(by.nuclear.level,'below');
  assert.equal(by.nuclear.usual.normal,200);
  assert.equal(by.nuclear.normalContext,'30 days from 2 seasons');
  f.hours.at(-1).generation.find(r=>r.type==='nuclear').mw=192;
  assert.equal(historicalMix(f).rows.find(r=>r.type==='nuclear').level,null,'outside inner band is not an alarm');
  f.hours.at(-1).generation.find(r=>r.type==='nuclear').mw=120;
  const row=f.usual.types.find(r=>r.type==='nuclear');row.days=7;row.range={...row.range,days:7,confidence:'preliminary'};
  const provisional=historicalMix(f).rows.find(r=>r.type==='nuclear');assert.equal(provisional.usual.confidence,'preliminary');assert.equal(provisional.level,null);
  assert.equal(by.hydro.estimated,true);
  for(const name of ['hydro','wind','gas','biomass'])assert.equal(by[name].usual,null,name);
  assert.equal(by.wind.mw,null);
  assert.deepEqual(by.wind.missing,['Missing wind interval']);
  assert.deepEqual(m.sources,[source,alternate]);
});
