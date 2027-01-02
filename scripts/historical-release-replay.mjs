// Stored-only seven-day release replay. Real generated SDK and the actual
// dashboard selectors consume an invented, newly migrated scratch database.
// This complements the exhaustive Rust eligible-source coverage matrix and
// fake-source scheduler tests; it is not measured upstream availability.
import assert from 'node:assert/strict';
import {DatabaseSync} from 'node:sqlite';
import {withOfflineReleaseFixture} from './release-fixture.mjs';
import {client} from '../frontend/src/api/generated/client.gen.ts';
import {getDataCoverage,getEurope,getProduction,getZoneHistory} from '../frontend/src/api/generated/sdk.gen.ts';
import {requireData} from '../frontend/src/api/client.ts';
import {checkedHistory,historicalBalance,historicalHour,historicalMix,historicalReadings} from '../frontend/src/dashboard/history-model.ts';
import {gridArea,GRID_AREAS,gridAreas,historicalSample} from '../frontend/src/dashboard/frequency-model.ts';
import {sourceCatalog} from '../frontend/src/dashboard/source-display.ts';

const H=3600,DAY=24*H,zone='SE4';
const now=Math.floor(Date.now()/1000/H)*H,oldest=now-7*DAY,from=oldest-DAY;
const iso=s=>new Date(s*1000).toISOString();
const utc=s=>Date.parse(s)/1000;
const normalAt=utc('2025-01-15T13:00:00Z');
const recentNormalAt=utc('2025-02-20T13:00:00Z');
const dstAt=utc('2025-10-26T01:00:00Z');
const fromHour=i=>from+i*H;
const caseOf=i=>i%7;
const borderNames=['SE3','DE_LU','DK2','LT','PL']; // actual catalog orientation into SE4
const signal=()=>AbortSignal.timeout(20000);
const read=async p=>requireData(await p);
const credit=(provider,series)=>{
  const entry=sourceCatalog.find(r=>r.provider===provider&&r.series===series);
  assert.ok(entry,`${provider}/${series}: registered credit`);return entry.credit;
};
// Independent expected values from the fixture recipe. Values differ by hour,
// including true zeros, reversals, deliberately missing and incomplete hours.
function expected(i){
  const c=caseOf(i),zero=c===0;
  const solar=zero?0:c===5?null:120+i;
  const wind=zero?0:c===3?null:30;
  const load=zero?0:c===4?null:100;
  const storage=zero||c===6?0:5;
  const values=zero?[0,0,0,0,0]:[20+i%3,-10,0,4,-2];
  if(c===3)values[2]=null;
  if(c===4||c===5)values[0]=null;
  const flows=Object.fromEntries(borderNames.map((id,j)=>[id,values[j]]));
  const comparable=solar!==null&&wind!==null&&load!==null&&values.every(v=>v!==null);
  const exchange=values.every(v=>v!==null),imports=exchange?values.reduce((a,v)=>a+Math.max(0,v),0):null;
  const exports=exchange?values.reduce((a,v)=>a+Math.max(0,-v),0):null;
  const production=solar===null?wind:wind===null?solar:solar+wind;
  const price=c===4||c===5?null:zero?0:c===6?-30-i:50+i;
  return {solar,wind,load,storage,flows,comparable,estimated:c===2,production,imports,exports,
    net:exchange?exports-imports:null,difference:comparable?production+imports-load-storage-exports:null,
    price,priceSource:price===null?null:c===6?'elprisetjustnu':'rebase-entsoe'};
}
function snapshot(db){
  // Compare entire scratch contents, not merely row counts. Cast nanoseconds
  // as text so the comparison does not lose the precision of actual times.
  return JSON.stringify([
    db.prepare('SELECT * FROM series ORDER BY id').all(),
    db.prepare('SELECT * FROM observations ORDER BY series_id,start_s').all(),
    db.prepare('SELECT * FROM fetches ORDER BY job').all(),
    db.prepare('SELECT area,source,minute_s,CAST(measured_ns AS TEXT) AS measured_ns,hz FROM frequency_samples ORDER BY area,source,minute_s').all(),
  ]);
}
function seed(db){
  let id=0;
  const insertSeries=db.prepare('INSERT INTO series VALUES(?,?,?,?,?,?,?,?)');
  const series=(measure,area,variant,source,unit='MW',to='')=>{
    insertSeries.run(++id,measure,to?'border':'zone',area,to,variant,source,unit);return id;
  };
  const row=db.prepare('INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s,grid_interval_unverified) VALUES(?,?,?,?,?,?,?)');
  const add=(id,start,value,seconds=H,estimated=false,legacy=false,written=start+seconds)=>
    row.run(id,start,start+seconds,value,Number(estimated),written,Number(legacy));
  const solar=series('generation',zone,'solar','rebase-entsoe'),wind=series('generation',zone,'wind_onshore','rebase-entsoe');
  const load=series('load',zone,'','rebase-entsoe'),storage=series('storage_load',zone,'energy_storage','rebase-entsoe');
  const flowIds=Object.fromEntries(borderNames.map(a=>[a,series('physical_flow',a,'',a==='SE3'?'svk':'rebase-entsoe','MW',zone)]));
  const flowFallback=series('physical_flow','SE3','','rebase-entsoe','MW',zone);
  const mainPrice=series('day_ahead_price',zone,'','rebase-entsoe','EUR/MWh');
  const fallbackPrice=series('day_ahead_price',zone,'','elprisetjustnu','EUR/MWh');
  const hidden=series('generation',zone,'unreviewed-type','unreviewed');
  // Oldest slider boundary has its full preceding 24 actual hours. The last
  // interval at now is exclusively a map value, not part of completed balance.
  for(let i=0;i<=192;i++){
    const t=fromHour(i),c=caseOf(i),e=expected(i);
    // Partial interval and legacy raw interval deliberately remain in storage.
    add(solar,t,e.solar??9999,H,e.estimated,c===5);
    add(wind,t,e.wind??9999,c===3?H/2:H);
    if(e.load!==null)add(load,t,e.load);
    add(storage,t,e.storage);
    for(const a of borderNames){
      const v=e.flows[a];
      if(v!==null)add(flowIds[a],t,v);
      else if(c===3&&a==='DK2')add(flowIds[a],t,800,H/2);
      else if(c===5&&a==='SE3')add(flowIds[a],t,9999,H,false,true);
    }
    if(e.flows.SE3!==null)add(flowFallback,t,9999); // operator wins equal timestamp
    if(c===5)add(mainPrice,t,9999,H,false,true);
    else if(c!==4&&c!==6){add(mainPrice,t,e.price);add(fallbackPrice,t,9999);}
    else if(c===6)add(fallbackPrice,t,e.price); // fill only genuine source gap
    add(hidden,t,9999);
  }
  // Revised values persisted later than the selected time. A historical view
  // must use the newest retained correction of that delivery interval.
  const revI=28,revT=fromHour(revI),rev=expected(revI);
  assert.notEqual(rev.solar,null);assert.notEqual(rev.price,null);assert.notEqual(rev.flows.SE3,null);
  const update=db.prepare('UPDATE observations SET value=?,written_s=? WHERE series_id=? AND start_s=?');
  update.run(rev.solar+77,now,solar,revT);
  update.run(rev.price+55,now,rev.priceSource==='elprisetjustnu'?fallbackPrice:mainPrice,revT);
  update.run(rev.flows.SE3+9,now,flowIds.SE3,revT);
  // Independent historical seasonal fixture (same source, actual complete
  // 45 comparable days; estimated selected wind has no usable comparison).
  add(solar,normalAt-H,100,H,false,false,normalAt+900);
  add(wind,normalAt-H,25,H,true);
  for(const [year,mw] of [[2024,0],[2023,20],[2022,1000]]){
    const start=utc(`${year}-01-01T12:00:00Z`);
    for(let d=0;d<15;d++){
      add(solar,start+d*DAY,mw,H,false,false,normalAt+1);
      add(wind,start+d*DAY,mw,H,false,false,normalAt+1);
    }
  }
  // Fixed same-season comparison: 6 preceding plus 1 subsequent
  // day for preliminary solar, 15 on each side for established wind.
  // This is independent of the wall-clock hour of the seven-day replay.
  const recentStart=recentNormalAt-H;
  add(solar,recentStart,9999);add(wind,recentStart,9999);
  for(let d=-6;d<0;d++)add(solar,recentStart+d*DAY,10);
  add(solar,recentStart+DAY,110);
  for(let d=-15;d<=15;d++)if(d!==0)add(wind,recentStart+d*DAY,20);
  // Repeated Swedish fall-back hour: two distinct UTC intervals, not a
  // doubled comparison hour. Neither can claim a normal civil-hour baseline.
  add(solar,dstAt-H,10);add(solar,dstAt,20);
  add(mainPrice,dstAt-H,31);add(mainPrice,dstAt,32);
  // Partial control area, unsupported and withheld direct routes remain apart.
  const german=series('generation','DE_50HERTZ','wind_offshore','entsoe');
  add(german,oldest-H,11);
  const md=series('day_ahead_price','MD','','opem','MDL/MWh'),tr=series('day_ahead_price','TR','','epias','TRY/MWh');
  const cap=series('transfer_capacity','SE3','nordic','jao','MW',zone);
  for(const id of [md,tr,cap])add(id,oldest,9999);
  // Delivery older than window; fresh write timestamp is not fresh readings.
  const stale=series('physical_flow','AT','','entsoe','MW','CH');
  add(stale,from-H,17,H,false,false,now);
  // Read attempt metadata must not become a measurement or move on replay.
  const marker=db.prepare('INSERT INTO fetches VALUES(?,?,?,?,?,?)');
  marker.run('production/generation/SE4',now,null,1,null,null);
  marker.run('se/price/elprisetjustnu/SE4',now,oldest,1,null,null);
  marker.run('invented-empty-success',now,now,0,null,null);
  // Four real area/publisher identities. For each of eight selected instants
  // rotate measured just-before, exact 60s bound, stale 61s, and future sample.
  // These are point samples; no fictional interval duration or sampling rate.
  const selected=Array.from({length:8},(_,n)=>oldest+n*DAY);
  const freq=db.prepare('INSERT INTO frequency_samples VALUES(?,?,?,?,?)');
  const addHz=(area,source,seconds,hz)=>freq.run(area,source,Math.floor(seconds/60)*60,BigInt(seconds)*1_000_000_000n,hz);
  for(const [n,t] of selected.entries())for(const [j,area] of gridAreas.entries()){
    const k=(n+j)%4,offset=[-5,-60,-61,1][k],hz=49.5+j*.1+n*.01;
    addHz(area,GRID_AREAS[area].provider,t+offset,hz);
    if(k===2)addHz(area,'unreviewed',t-3,60); // wrong publisher must not substitute
  }
  return {before:snapshot(db),revI};
}
// Independent expected normal for this fixture's exact whole-hour rows.
// Derive civil date/time via Intl, rather than copying the Rust SQL/calendar
// enumeration. Count only complete measured intervals of the actual series,
// in the centered recent window or one of the prior annual windows.
const civilClock=new Intl.DateTimeFormat('en-GB',{timeZone:'Europe/Stockholm',year:'numeric',month:'2-digit',day:'2-digit',hour:'2-digit',minute:'2-digit',hourCycle:'h23'});
const localEpoch=s=>{
  const parts=Object.fromEntries(civilClock.formatToParts(new Date(s*1000)).map(p=>[p.type,p.value]));
  return Date.UTC(+parts.year,+parts.month-1,+parts.day,+parts.hour,+parts.minute)/1000;
};
const ordinary=s=>localEpoch(s+H)===localEpoch(s)+H&&localEpoch(s-H)!==localEpoch(s);
const civilDay=s=>Math.floor(localEpoch(s)/DAY)*DAY;
function expectedNormal(before,kind,at,actual){
  if(actual.mw===null||actual.estimated||!ordinary(at-H))return {days:0,counts:[0,0,0,0],range:null};
  const [series,observations]=JSON.parse(before);
  const own=series.find(s=>s.measure==='generation'&&s.area===zone&&s.variant===kind&&s.source==='rebase-entsoe'&&s.unit==='MW');
  assert.ok(own,kind+' fixture series');
  const start=at-H,day=civilDay(start),hour=localEpoch(start)-day,target=new Date(day*1000);
  const anniversaries=[1,2,3].map(years=>{
    const year=target.getUTCFullYear()-years,month=target.getUTCMonth();
    const date=Math.min(target.getUTCDate(),new Date(Date.UTC(year,month+1,0)).getUTCDate());
    return Date.UTC(year,month,date)/1000;
  });
  const values=[],counts=[0,0,0,0];
  for(const p of observations){
    if(p.series_id!==own.id||p.estimated||p.grid_interval_unverified||p.end_s-p.start_s!==H||p.end_s>now||!Number.isFinite(p.value)||!ordinary(p.start_s))continue;
    const candidateDay=civilDay(p.start_s);
    if(candidateDay===day||localEpoch(p.start_s)-candidateDay!==hour)continue;
    const annual=anniversaries.findIndex(centre=>Math.abs(candidateDay-centre)<=15*DAY);
    const season=annual!==-1?annual:Math.abs(candidateDay-day)<=22*DAY?3:-1;
    if(season<0)continue;
    counts[season]++;values.push(p.value);
  }
  values.sort((a,b)=>a-b);
  const quantile=q=>{const x=(values.length-1)*q,i=Math.floor(x);return values[i]+(values[Math.min(i+1,values.length-1)]-values[i])*(x-i);};
  const days=values.length;
  return {days,counts,range:days<7?null:{low:quantile(.05),q25:quantile(.25),normal:quantile(.5),q75:quantile(.75),high:quantile(.95),days,confidence:days<30?'preliminary':'established'}};
}
function assertNormal(base,row,expected,context){
  assert.ok(base,context+' baseline row');
  assert.equal(base.days,expected.days,context+' comparable day count');
  if(base.seasons.length)assert.deepEqual(base.seasons.map(s=>s.comparable_days),expected.counts,context+' season counts');
  assert.deepEqual(base.range,expected.range,context+' range and confidence');
  assert.deepEqual(row.usual,expected.range,context+' matching dashboard range');
  if(expected.range){
    assert.equal(base.seasons.filter(s=>s.used).length,expected.counts.filter(n=>n>0).length,context+' used seasons');
    assert.deepEqual(base.source,row.source,context+' exact baseline source');
    assert.deepEqual(row.normalSource,row.source,context+' dashboard source');
  }else{
    assert.equal(base.source,null,context+' unavailable baseline source');
    assert.equal(row.normalSource,null,context+' unavailable dashboard baseline source');
  }
}
function revisedExpected(i,revI){
  const e=expected(i);
  if(i!==revI)return e;
  e.solar+=77;e.production+=77;e.price+=55;e.flows.SE3+=9;e.imports+=9;e.net-=9;e.difference+=86;
  return e;
}
function rowByType(rows,type){const r=rows.find(r=>r.type===type);assert.ok(r,`known ${type} row`);return r;}
function assertHour(hour,i,revI){
  const e=revisedExpected(i,revI),ctx=`hour ${i} (${hour.start})`;
  assert.equal(utc(hour.start),fromHour(i),ctx);assert.equal(utc(hour.end),fromHour(i+1),ctx);
  for(const [type,value] of [['solar',e.solar],['wind_onshore',e.wind]]){
    const r=rowByType(hour.generation,type);assert.equal(r.mw,value,ctx);assert.equal(r.estimated,type==='solar'&&e.estimated,ctx);
    assert.equal(r.source===null,value===null,ctx);
    if(value!==null)assert.deepEqual(r.source,credit('rebase-entsoe','generation'),ctx+' actual generation credit');
  }
  assert.deepEqual(hour.generation.map(r=>r.type).sort(),['solar','wind_onshore'],ctx+' no unreviewed type');
  assert.equal(hour.load?.mw??null,e.load,ctx);assert.equal(rowByType(hour.storage,'energy_storage').mw,e.storage,ctx);
  assert.equal(hour.flows.length,5,ctx);assert.deepEqual(Object.fromEntries(hour.flows.map(f=>{assert.equal(f.b,zone,ctx);return [f.a,f.mw];})),e.flows,ctx);
  if(e.flows.SE3!==null)assert.match(hour.flows.find(f=>f.a==='SE3').source.attribution,/Svenska kraftnät/i,ctx);
  assert.equal(hour.comparable,e.comparable,ctx);assert.equal(hour.missing.length===0,e.comparable,ctx);
  if(caseOf(i)===5)assert.ok(hour.missing.some(s=>s.includes('Unverified legacy')),ctx);
  const actual=historicalHour(zone,hour);
  for(const k of ['production','load','storage','imports','exports','net','difference','comparable','estimated'])assert.equal(actual[k],e[k],ctx+' '+k);
  return e;
}
await withOfflineReleaseFixture(process.argv[2],seed,async ({origin,file,fixture:{before,revI}})=>{
  client.setConfig({baseUrl:origin});
  const history=async (at,zone='SE4')=>checkedHistory(await read(getZoneHistory({query:{zone,at:iso(at)},signal:signal()})),{zone,at:at*1000});
  const map=async at=>{
    const frame=await read(getEurope({query:{zone,at:iso(at),stored_only:true},signal:signal()}));
    assert.equal(utc(frame.at),at);assert.equal(frame.series_zone,zone);return frame;
  };
  function assertMap(frame,i){
    const e=revisedExpected(i,revI),ctx=`map ${iso(fromHour(i))}`;
    const p=frame.zones.find(z=>z.id===zone);assert.ok(p,ctx);
    assert.equal(p.price?.value??null,e.price,ctx+' exact delivery price');
    if(p.price){assert.equal(utc(p.price.start),fromHour(i),ctx);assert.equal(utc(p.price.end),fromHour(i+1),ctx);}
    if(e.priceSource==='elprisetjustnu')assert.equal(p.source,'elprisetjustnu',ctx);
    else assert.equal(Object.hasOwn(p,'source'),false,ctx);
    const flow=frame.borders.find(b=>b.a==='SE3'&&b.b===zone);assert.ok(flow,ctx);
    assert.equal(flow.flow?.mw??null,e.flows.SE3,ctx+' flow selection (not preceding completed hour)');
    if(flow.flow){assert.equal(utc(flow.flow.at),fromHour(i),ctx);assert.equal(flow.flow.source,'svk',ctx);}
    for(const a of borderNames.filter(a=>a!=='SE3')){
      const border=frame.borders.find(b=>b.a===a&&b.b===zone);assert.ok(border,ctx);
      // A partial interval is valid at its real map instant, but must never
      // become a complete completed-hour balance.
      const expectedFlow=caseOf(i)===3&&a==='DK2'?800:e.flows[a];
      assert.equal(border.flow?.mw??null,expectedFlow,ctx+' '+a+' directional flow');
      if(border.flow)assert.equal(utc(border.flow.at),fromHour(i),ctx+' '+a);
    }
    assert.equal(frame.flow_series.length,5,ctx);
    assert.ok(frame.flow_series.every(b=>b.points.every(v=>utc(v.end)<=fromHour(i))),ctx+' no later delivery in stored chart');
  }
  // The first production read in a fresh process must serve the entire
  // slider from storage, even without a successful rolling fetch marker.
  const timeline=await read(getProduction({query:{zone,timeline:true},signal:signal()}));
  const solarPoints=timeline.generation.find(row=>row.type==='solar').points;
  const loadPoints=timeline.consumption.find(row=>row.type==='load').points;
  for(let i=24;i<192;i++){
    const expectedHour=revisedExpected(i,revI);
    const valueAt=points=>points.find(point=>utc(point.start)===fromHour(i))?.value??null;
    assert.equal(valueAt(solarPoints),expectedHour.solar,'timeline solar '+iso(fromHour(i)));
    assert.equal(valueAt(loadPoints),expectedHour.load,'timeline load '+iso(fromHour(i)));
  }
  console.log('PASS: first production timeline read covers all 168 selected hours including gaps and revisions.');
  const counts=Object.fromEntries(gridAreas.map(area=>[area,{samples:0,gaps:0}]));
  let coveredHours=0,comparableHours=0,estimatedHours=0;
  // Eight window ends: oldest selectable hour and each subsequent day.
  // Their non-overlapping 24h windows cover all 192 completed hours.
  for(let n=0;n<8;n++){
    const at=oldest+n*DAY,i=24+n*24;
    const frame=await history(at),expectedHours=frame.hours.map((hour,j)=>assertHour(hour,i-24+j,revI));
    coveredHours+=frame.hours.length;
    comparableHours+=expectedHours.filter(e=>e.comparable).length;
    estimatedHours+=expectedHours.filter(e=>e.comparable&&e.estimated).length;
    const b=historicalBalance(frame),last=expectedHours.at(-1);
    assert.equal(b.at,(at-H)*1000);assert.equal(b.day.hours,expectedHours.filter(e=>e.comparable).length);
    assert.equal(b.dayEstimated,expectedHours.some(e=>e.comparable&&e.estimated));
    assert.equal(b.net,last.net);assert.equal(b.difference,last.difference);
    for(const metric of ['generation','load','exchange']){
      const points=historicalReadings(frame,metric);
      assert.equal(points.length,24);
      points.forEach((point,j)=>{
        const e=expectedHours[j],value=metric==='generation'?(e.solar===null||e.wind===null?null:e.production):metric==='load'?e.load:e.net;
        assert.equal(utc(point.start),at-DAY+j*H);assert.equal(utc(point.end),at-DAY+(j+1)*H);
        assert.equal(point.value,value,`${iso(at)} ${metric}[${j}]`);
        assert.equal(point.quality,value===null?'missing':metric==='generation'&&e.estimated?'estimated':'reported');
      });
    }
    const mix=historicalMix(frame);
    assert.equal(utc(mix.at),at-H);assert.equal(mix.total,last.production);
    for(const row of mix.rows){
      assert.equal(row.mw,row.type==='solar'?last.solar:last.wind);
      const base=frame.usual.types.find(r=>r.type===row.type);
      assertNormal(base,row,expectedNormal(before,row.type,at,row),iso(at)+' '+row.type);
    }
    const snapshot=await map(at);assertMap(snapshot,i);
    assert.equal(utc(snapshot.historical_frequency.at),at);
    assert.deepEqual(snapshot.historical_frequency.areas.map(a=>a.id),gridAreas);
    for(const [j,area] of gridAreas.entries()){
      const k=(n+j)%4,sample=historicalSample(snapshot,at*1000,area);
      const wire=snapshot.historical_frequency.areas.find(a=>a.id===area).sample;
      assert.deepEqual(wire,sample,`${area} wire/model agreement at ${iso(at)}`);
      if(k<2){
        counts[area].samples++;
        assert.equal(utc(sample.at),at+[-5,-60][k]);assert.equal(sample.hz,49.5+j*.1+n*.01);
        assert.deepEqual(sample.source,credit(GRID_AREAS[area].provider,'frequency'));
      }else{counts[area].gaps++;assert.equal(sample,null,`${area} ${iso(at)} stale/future or wrong provider`);}
    }
    assert.equal(historicalSample(snapshot,(at+H)*1000,'NSA'),null,'another selected map frame never substitutes frequency');
    assert.equal(gridArea('IS'),null);assert.equal(historicalSample(snapshot,at*1000,gridArea('IS')),null,'unsupported independent grid');
    if(n===0){
      for(const id of ['MD','TR'])assert.equal(snapshot.zones.find(z=>z.id===id).price,null,'withheld direct price in raw store');
      const p=await history(at,'DE_LU'),partial=rowByType(p.hours.at(-1).generation,'wind_offshore');
      assert.equal(partial.mw,11);assert.deepEqual(partial.missing,['TenneT']);assert.equal(p.hours.at(-1).comparable,false);
      assert.equal(historicalMix(p).rows.find(r=>r.type==='wind_offshore').usual,null);
    }
  }
  assert.equal(coveredHours,192);assert.equal(comparableHours,111);assert.equal(estimatedHours,28);
  for(const area of gridAreas)assert.deepEqual(counts[area],{samples:4,gaps:4});
  // Explicit map selection through every quality case including the fresh
  // retained revision and the neighboring hour. Missing never uses either.
  for(let i=24;i<=31;i++)assertMap(await map(fromHour(i)),i);
  const corrected=await history(fromHour(revI+1)),e=assertHour(corrected.hours.at(-1),revI,revI);
  assert.equal(historicalBalance(corrected).difference,e.difference);
  assert.equal(rowByType(corrected.hours.at(-1).generation,'solar').mw,77,'later correction of earlier measured zero');
  // Same local 02:00 label with distinct offsets and distinct actual readings.
  const first=await history(dstAt),second=await history(dstAt+H);
  assert.equal(rowByType(first.hours.at(-1).generation,'solar').mw,10);
  assert.equal(rowByType(second.hours.at(-1).generation,'solar').mw,20);
  assert.equal(first.usual.local_start,'2025-10-26 02:00 +02:00');
  assert.equal(second.usual.local_start,'2025-10-26 02:00 +01:00');
  for(const f of [first,second]){
    assert.match(f.usual.unavailable,/clock.change|ambiguous/i);assert.ok(historicalMix(f).rows.every(r=>r.usual===null));
  }
  assert.equal((await map(dstAt-H)).zones.find(z=>z.id===zone).price.value,31);
  assert.equal((await map(dstAt)).zones.find(z=>z.id===zone).price.value,32);
  // Same-source normal from 45 complete prior day-hours across three
  // seasons; no substitution for estimated selected wind despite retained data.
  const normal=await history(normalAt),solar=normal.usual.types.find(r=>r.type==='solar'),wind=normal.usual.types.find(r=>r.type==='wind_onshore');
  assert.deepEqual(solar.range,{low:0,q25:0,normal:20,q75:1000,high:1000,days:45,confidence:'established'});assert.equal(solar.days,45);
  assert.deepEqual(solar.seasons.filter(s=>s.used).map(s=>s.comparable_days),[15,15,15]);
  assert.equal(wind.range,null);assert.match(wind.unavailable,/estimated|provisional/i);
  const normalMix=historicalMix(normal);assert.deepEqual(normalMix.rows.find(r=>r.type==='solar').usual,solar.range);
  assert.equal(normalMix.rows.find(r=>r.type==='wind_onshore').usual,null);
  const recent=await history(recentNormalAt),recentMix=historicalMix(recent);
  for(const [kind,days,confidence] of [['solar',7,'preliminary'],['wind_onshore',30,'established']]){
    const row=recentMix.rows.find(r=>r.type===kind),base=recent.usual.types.find(r=>r.type===kind);
    const expected=expectedNormal(before,kind,recentNormalAt,row);
    assert.deepEqual([expected.days,expected.range?.confidence,expected.counts],[days,confidence,[0,0,0,days]]);
    assertNormal(base,row,expected,'fixed centered '+kind);
  }
  // Audit eligible source/duration denominators independently of visible map
  // values. No entire-world coverage is inferred from this representative
  // fixture; the separate exhaustive Rust matrix verifies all eligible plans.
  const audit=await read(getDataCoverage({signal:signal()}));assert.equal(audit.collection.offline,true);
  assert.equal(audit.to-audit.from,7*DAY);
  // #402 progress counts persisted canonical job attempts, independent of
  // the retained measurements below. Offline durable scratch has a plan but
  // no bulk backfill attempts: stored readings cannot imply completed jobs.
  const progress=audit.backfill;
  assert.equal(progress.availability,'offline');
  assert.equal(progress.to-progress.recent_from,7*DAY);
  assert.ok(progress.counts.total>0);
  assert.equal(progress.counts.pending,progress.counts.total);
  for(const key of ['completed','retry_due','retry_waiting','empty','partial','failed','repair_attempts'])assert.equal(progress.counts[key],0,key);
  assert.equal(progress.counts.last_attempt,null);assert.equal(progress.counts.next_retry,null);
  assert.equal(progress.sources.reduce((n,r)=>n+r.counts.total,0),progress.counts.total);
  assert.ok(progress.sources.every(r=>r.counts.pending===r.counts.total));
  const se=audit.zones.find(z=>z.zone===zone),profile=se.profiles.find(p=>p.measure==='generation');
  const measured=profile.sources.find(s=>s.source==='rebase-entsoe').series.find(s=>s.variant==='solar');
  const expectedDays=[];
  for(let d=0;d<7;d++){
    let covered=0,estimated=0,legacy=0;
    for(let i=0;i<=192;i++){
      const start=fromHour(i),end=start+H,overlap=Math.max(0,Math.min(end,audit.from+(d+1)*DAY)-Math.max(start,audit.from+d*DAY));
      if(caseOf(i)===5)legacy+=overlap;else{covered+=overlap;if(caseOf(i)===2)estimated+=overlap;}
    }
    expectedDays.push([covered,estimated,legacy]);
  }
  assert.deepEqual(measured.days.map(d=>[d.covered_seconds,d.estimated_seconds,d.legacy_unverified_seconds??0]),expectedDays);
  assert.ok(measured.days.some(d=>d.covered_seconds>0),'retained observation duration still exists while canonical progress is all pending');
  assert.equal(measured.min_interval_seconds,H);assert.equal(measured.max_interval_seconds,H);
  const allSources=audit.zones.flatMap(z=>z.profiles.flatMap(p=>p.sources));
  assert.ok(allSources.some(s=>!s.configured),'unconfigured is not missing measurement or zero');
  assert.ok(audit.zones.some(z=>z.profiles.some(p=>p.sources.length===0)),'unsupported profile');
  for(const id of ['MD','TR']){
    const p=audit.zones.find(z=>z.zone===id).profiles.find(p=>p.measure==='day_ahead_price');
    assert.ok(!p?.sources.some(s=>['opem','epias'].includes(s.source)),'withheld direct source not eligible');
  }
  const stale=audit.borders.find(b=>b.a==='AT'&&b.b==='CH').flow.sources.find(s=>s.source==='entsoe').series[0];
  assert.equal(stale.latest_end,from);assert.equal(stale.latest_written,now);
  assert.ok(stale.days.every(d=>d.covered_seconds===0),'new write of old delivery is not fresh coverage');
  const nordic=audit.borders.find(b=>b.a==='SE3'&&b.b===zone);
  assert.ok(!nordic.forward_capacity.sources.some(s=>s.source==='jao'),'withheld direct JAO not counted');
  assert.ok(!allSources.some(s=>s.source==='unreviewed'));
  const db=new DatabaseSync(file,{readOnly:true});
  try{assert.equal(snapshot(db),before,'stored-only replay must not modify observations, frequency or fetch markers');}finally{db.close();}
  console.log(`PASS: synthetic SE4 seven-day historical panels replay: oldest ${iso(oldest)}, preceding 24h starts ${iso(from)}, 8 contiguous windows / ${coveredHours} actual expected completed hours, ${comparableHours} comparable (${estimatedHours} flagged estimates).`);
  console.log('Frequency point selections (expected 4 samples / 4 gaps per area; not continuous cadence):',JSON.stringify(counts));
  console.log(`Backfill progress (offline durable synthetic): ${progress.counts.pending}/${progress.counts.total} pending canonical chunks, 0 completed marks; actual retained interval durations independently verified.`);
  console.log('PASS: exact revised price/flow/production, signed balance + 24h denominators, normal 45 days/3 seasons and centered 7/30 days/1 season, repeated DST hours, partial scope, legacy and missing, unsupported/unconfigured/withheld, fresh-write vs delivery age, unchanged scratch observations and fetch markers.');
});
