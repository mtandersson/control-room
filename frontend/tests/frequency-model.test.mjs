import {test} from 'node:test';
import assert from 'node:assert/strict';
import {gridArea,gridName,frequencyTrace,frequencyCredit,liveFrequency,historicalSample} from '../src/dashboard/frequency-model.ts';
import catalog from '../src/dashboard/source-catalog.json' with {type:'json'};
const now=Date.parse('2027-01-01T10:00:00Z');
const sample=(at,hz=50.02)=>({at:new Date(at).toISOString(),hz});
const credit=id=>catalog.find(row=>row.provider===id&&row.series==='frequency').credit;
const areas=[['NSA','rebase-svk'],['CESA','rebase-mavir'],['GBSA','rebase-bmrs'],['ISA','rebase-eirgrid']];
const frame={generated_at:new Date(now).toISOString(),areas:areas.map(([id],i)=>({id,status:'ok',latest:sample(now-1000,50+i/100),samples:[]})),sources:areas.map(([,id])=>credit(id))};

test('known bidding zones resolve typed grids, unknown and unsupported areas do not default to continental',()=>{
 for(const id of ['SE1','SE_2','SE3','SE4','NO2','NO_5','FI','DK2'])assert.equal(gridArea(id),'NSA');
 for(const id of ['DE','DE_LU','DK1','LT','IT_SICI','UA','TR'])assert.equal(gridArea(id),'CESA');
 assert.equal(gridArea('GB'),'GBSA');assert.equal(gridArea('IE_SEM'),'ISA');
 for(const id of ['IS','CY','MT','IT_SARD','unknown','SE99'])assert.equal(gridArea(id),null);
 assert.equal(gridName('CESA'),'Continental grid');
});
test('live measurement matches one grid and exact returned registry credit; never substitute other credit',()=>{
 for(const [id,provider] of areas){assert.deepEqual(frequencyCredit(frame,id),credit(provider));assert.equal(liveFrequency(frame,id,now).sample.hz,frame.areas.find(a=>a.id===id).latest.hz);}
 assert.equal(frequencyCredit({...frame,sources:[credit('rebase-svk')]},'CESA'),null);
 assert.equal(liveFrequency(frame,null,now).sample,null);assert.equal(liveFrequency(frame,'NSA',now,true).sample,null);
 assert.equal(liveFrequency({...frame,areas:[]},'NSA',now).status,'Unavailable');assert.equal(liveFrequency(null,'NSA',now).status,'Reading…');assert.equal(liveFrequency(null,'NSA',now,false,true).status,'Unavailable');
 const stale={...frame,areas:[{...frame.areas[0],status:'stale'}]};assert.equal(liveFrequency(stale,'NSA',now).status,'Refresh failed');
 assert.equal(liveFrequency(frame,'NSA',now+121_000).status,'Old sample');
 assert.equal(liveFrequency({...frame,areas:[{...frame.areas[0],status:'pending'}]},'NSA',now).status,'Refreshing');
 assert.equal(liveFrequency({...frame,areas:[{...frame.areas[0],latest:sample(now+1000,50.9)}]},'NSA',now).sample,null);
 // Server's exact answer timestamp is authoritative under client clock skew.
 assert.ok(liveFrequency(frame,'NSA',now-2000).sample);
});
test('sparkline respects timestamps and missing ten-second buckets, sorts and deduplicates',()=>{
 const t=frequencyTrace([sample(now-9_000),sample(now-49_000,50),sample(now-41_000,49.99),sample(now-38_000,50.03),sample(now-39_000,49.9)]);
 assert.equal(t.gaps,1);assert.equal(t.segments.length,2);assert.equal(t.segments[0].length,2);assert.equal(t.segments[1].length,1);
 assert.equal(t.segments[0][0].x,0);assert.equal(t.segments[0][1].x,5.625);assert.equal(t.segments[1][0].x,60);
 assert.equal(frequencyTrace([sample(now)]).segments[0][0].x,30);
 assert.equal(frequencyTrace([sample(now,NaN)]).segments.length,0);
});
test('historical sample is at or before exact selected instant and within preceding minute, for matching grid only',()=>{
 const at=new Date(now).toISOString();const historic={at,historical_frequency:{at,areas:[{id:'CESA',sample:{...sample(now-5000,49.91),source:credit('rebase-mavir')}}]}};
 assert.equal(historicalSample(historic,now,'CESA').hz,49.91);assert.equal(historicalSample(historic,now,'NSA'),null);
 assert.equal(historicalSample(historic,now-1000,'CESA'),null);
 const later={...historic,historical_frequency:{at,areas:[{id:'CESA',sample:{...sample(now+1000),source:credit('rebase-mavir')}}]}};assert.equal(historicalSample(later,now,'CESA'),null);
 const older={...historic,historical_frequency:{at,areas:[{id:'CESA',sample:{...sample(now-61_000),source:credit('rebase-mavir')}}]}};assert.equal(historicalSample(older,now,'CESA'),null);
});
