import assert from 'node:assert/strict';
import { test } from 'node:test';
import { flowHistory, flowHistorySource, findLink, linkFrame, linkId, linkMeasures, seriesZoneForLink, linkNormalBands } from '../src/dashboard/link-model.ts';
import { stepPoints, withGaps } from '../src/dashboard/model.ts';

const hour = 3_600_000, now = Date.UTC(2026, 0, 1, 12);
const iso = ms => new Date(ms).toISOString();
const link = { a: 'SE3', b: 'FI' };
const cap = (at = now) => ({ at: iso(at), a_to_b: 400, b_to_a: 800 });
const border = (mw, options = {}) => ({ ...link, flow: mw === null ? null : { mw, at: iso(now), source: 'fingrid' },
  flow_status: 'ok', capacity_kind: 'nordic', capacity_at_flow: cap(), capacity_now: cap(now - hour), price_spread: -4, ...options });
const snapshot = (b, zone='SE3', at=null, points=[]) => ({ at, series_zone: zone, borders: [b], flow_series: [{ ...link, points }] });
const point = (begin, end, value) => ({ start: iso(now+begin*hour), end: iso(now+end*hour), value });

test('history ownership reuses an endpoint without replacing the selected area', () => {
  assert.equal(linkId(link), 'SE3-FI');
  assert.equal(seriesZoneForLink(link, 'SE3'), 'SE3');
  assert.equal(seriesZoneForLink(link, 'FI'), 'FI');
  assert.equal(seriesZoneForLink(link, 'SE1'), 'SE3');
  const current = snapshot(border(1));
  assert.equal(findLink(current, 'SE3-FI').flow.mw, 1);
  assert.equal(findLink(current, 'FI-SE3'), null);
  const then = snapshot(border(2), 'FI', iso(now-hour));
  assert.equal(linkFrame(current, then, null), current);
  assert.equal(linkFrame(current, then, now-hour), then);
  assert.equal(linkFrame(current, then, now-2*hour), null);
});

test('24-hour chart clips actual measurements, preserves zero and reversals, marks missing intervals', () => {
  const b = border(20);
  const frame = snapshot(b, 'FI', null, [point(-25,-23,10), point(-22,-21,-15), point(-21,-20,0), point(-1,1,7), point(2,3,200)]);
  const history = flowHistory(frame, link, now);
  assert.deepEqual(history.map(p => [p.start,p.end,p.value]), [
    [iso(now-24*hour),iso(now-23*hour),10],
    [iso(now-22*hour),iso(now-21*hour),-15],
    [iso(now-21*hour),iso(now-20*hour),0],
    [iso(now-hour),iso(now),7],
  ]);
  assert.equal(history[0].source, 'fingrid');
  assert.ok(stepPoints(history).some(([,v])=>v===null));
  assert.ok(withGaps(history, iso(now-24*hour), iso(now)).some(p=>p.value===null));
  assert.equal(flowHistory(null, link, now), null);
  assert.equal(flowHistory(snapshot(b,'SE4'),link,now), null);
  assert.deepEqual(flowHistory(snapshot(b),link,now), []);
  const reverse = { ...frame, flow_series: [{ a:'FI',b:'SE3',points: [point(-1,0,30)] }] };
  assert.equal(flowHistory(reverse,link,now)[0].value,-30);
});

test('directional max and market estimates use the same measured flow timestamp', () => {
  assert.deepEqual(linkMeasures(border(200)), {
    flow: border(200).flow, maximum:400, share:50, tradeLimit:false, spread:-4, value:-800, directional:cap(now-hour),
  });
  const reverse = linkMeasures(border(-600));
  assert.equal(reverse.maximum,800);
  assert.equal(reverse.share,75);
  assert.equal(reverse.value,-2400);
  const missing = linkMeasures(border(-600,{capacity_at_flow:cap(now-hour),price_spread:null}));
  assert.equal(missing.maximum,null);
  assert.equal(missing.share,null);
  assert.equal(missing.value,null);
  assert.equal(missing.directional.at, iso(now-hour));
  assert.equal(linkMeasures(border(200),now).directional,null);
  assert.equal(linkMeasures(border(200),now-hour).directional.at,iso(now-hour));
  const trade = linkMeasures(border(200,{capacity_kind:'ntc'}));
  assert.equal(trade.maximum,400);
  assert.equal(trade.share,null);
  assert.equal(trade.tradeLimit,true);
});

test('zero flow has no sending direction; missing values are never invented', () => {
  const zero = linkMeasures(border(0));
  assert.equal(zero.flow.mw,0);
  assert.equal(zero.maximum,null);
  assert.equal(zero.share,null);
  assert.equal(zero.spread,null);
  assert.equal(zero.value,null);
  const missing = linkMeasures(border(null,{flow_status:'pending',capacity_now:null,capacity_kind:null}));
  assert.equal(missing.flow,null);
  assert.equal(missing.share,null);
  assert.equal(missing.directional,null);
  assert.equal(linkMeasures(null).value,null);
});

test('normal flow bands require exact link, source, completed frame and qualified hourly ranges', () => {
  const b = border(20);
  const known = {...snapshot(b,'FI'),flow_series:[{...link,source:'fingrid',points:[point(-1,0,20)]}]};
  assert.equal(flowHistorySource(known,link),'fingrid');
  assert.equal(flowHistorySource(snapshot(b,'FI'),link),null);
  assert.equal(flowHistorySource({...known,series_zone:'SE4'},link),null);
  const hourRecord = (n,range,days=32,seasons=2) => ({start:iso(now+n*hour),end:iso(now+(n+1)*hour),range,days,seasons});
  const answer = {...link,source_id:'fingrid',at:iso(now),partial:false,hours:[
    hourRecord(-5,{low:-100,q25:-40,normal:-20,q75:5,high:35}),
    hourRecord(-4,{low:0,normal:0,high:0},6,1),
    hourRecord(-3,{low:0,q25:0,normal:0,q75:0,high:0}),
    hourRecord(-2,{low:1,q25:1.5,normal:2,q75:2.5,high:3},29),
    hourRecord(-1,{low:1,q25:9,normal:2,q75:2.5,high:3},32,1),
    hourRecord(0,{low:1,normal:2,high:3}),
    hourRecord(-25,{low:1,normal:2,high:3}),
  ]};
  assert.deepEqual(linkNormalBands(answer,link,'fingrid',now), [
    {start:iso(now-5*hour),end:iso(now-4*hour),low:-100,q25:-40,normal:-20,q75:5,high:35,days:32,confidence:'established'},
    {start:iso(now-3*hour),end:iso(now-2*hour),low:0,q25:0,normal:0,q75:0,high:0,days:32,confidence:'established'},
    {start:iso(now-2*hour),end:iso(now-hour),low:1,q25:1.5,normal:2,q75:2.5,high:3,days:29,confidence:'preliminary'},
    {start:iso(now-hour),end:iso(now),low:1,normal:2,high:3,days:32,confidence:'established'},
  ]);
  assert.deepEqual(linkNormalBands({...answer,partial:true},link,'fingrid',now,true).at(-1),
    {start:iso(now),end:iso(now+hour),low:1,normal:2,high:3,days:32,confidence:'established'});
  assert.deepEqual(linkNormalBands({...answer,partial:true},link,'fingrid',now),[]);
  assert.deepEqual(linkNormalBands(answer,link,'svk',now),[]);
  assert.deepEqual(linkNormalBands(answer,link,'fingrid',now-hour),[]);
  assert.deepEqual(linkNormalBands(answer,{a:'FI',b:'SE3'},'fingrid',now),[]);
});
