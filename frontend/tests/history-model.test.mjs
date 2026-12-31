import assert from 'node:assert/strict';
import { test } from 'node:test';
import { checkedHistory, historicalBalance, historicalHour, historicalReadings } from '../src/dashboard/history-model.ts';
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
