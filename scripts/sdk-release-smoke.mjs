// Exercise the checked-in generated SDK against the exact built server, with
// only invented observations in a newly migrated disposable SQLite database.
// This is a same-revision integration check, not an older-client/schema gate.
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { DatabaseSync } from 'node:sqlite';
import { client } from '../frontend/src/api/generated/client.gen.ts';
import { getBasemap, getDataCoverage, getEurope, getProduction, getStoredPage, getStoredSeries, getStoredSummary, getZones } from '../frontend/src/api/generated/sdk.gen.ts';
import { ApiFailure, requireData } from '../frontend/src/api/client.ts';

const binary=resolve(process.argv[2]??'target/debug/control-room');
const work=await mkdtemp(join(tmpdir(),'control-room-sdk-release-'));
const file=join(work,'invented.sqlite');
const credentials=new Set(['FINGRID','REBASE_GRID','ENTSOE','EPIAS_USERNAME','EPIAS_PASSWORD']);
const env=Object.fromEntries(Object.entries(process.env).filter(([k])=>!k.startsWith('CONTROL_ROOM_')&&!credentials.has(k)));
let server, closed, output='';
async function cleanup(){
  if(server?.pid)try{process.kill(-server.pid,'SIGKILL');}catch{}
  if(closed)await closed;
  await rm(work,{recursive:true,force:true,maxRetries:5});
}
for(const signal of ['SIGINT','SIGTERM','SIGHUP'])process.once(signal,async()=>{await cleanup();process.exit(1);});
const signal=()=>AbortSignal.timeout(10000);
const read=async result=>requireData(await result);
try {
  // Migrate-only explicitly runs without starting the server or any providers.
  const migration=spawnSync(binary,[],{cwd:work,env:{...env,CONTROL_ROOM_DATABASE:file,CONTROL_ROOM_MIGRATE_ONLY:'1'},encoding:'utf8',timeout:30000});
  assert.equal(migration.status,0,migration.error?.message??migration.stderr);
  assert.match(migration.stderr,/Database setup\/migration complete; no server or providers started/);
  const db=new DatabaseSync(file);
  try {
    // Use real catalog identifiers and an eligible publisher; every number is
    // invented. Gaps alternate with reported zero to exercise pagination.
    db.exec(`INSERT INTO series VALUES(1,'physical_flow','border','AT','CH','','entsoe','MW'),
      (2,'day_ahead_price','zone','SE4','','','elprisetjustnu','EUR/MWh');
      WITH RECURSIVE n(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM n WHERE i<101)
      INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s)
      SELECT 1,i*20,i*20+10,0.0,0,1234 FROM n;
      INSERT INTO observations(series_id,start_s,end_s,value,estimated,written_s)
      VALUES(2,unixepoch()-3600,unixepoch()+3600,0.0,0,unixepoch()-4000);
      INSERT INTO fetches VALUES('se/price/elprisetjustnu/SE4',unixepoch(),unixepoch()-4000,1,NULL,NULL);`);
  }finally{db.close();}
  // Offline mode opens the migrated scratch store read-only, with no sources.
  server=spawn(binary,[],{cwd:work,env:{...env,CONTROL_ROOM_DATABASE:file,CONTROL_ROOM_OFFLINE:'1',CONTROL_ROOM_BIND:'127.0.0.1:0'},detached:true});
  closed=new Promise(done=>server.once('close',done));
  server.on('error',e=>output+=String(e));
  for(const s of [server.stdout,server.stderr])s.on('data',d=>output=(output+d).slice(-6000));
  let origin;
  const until=Date.now()+20000;
  while(Date.now()<until){origin=output.match(/: (http:\/\/127\.0\.0\.1:\d+)/)?.[1];if(origin)break;if(server.exitCode!==null)break;await delay(80);}
  assert.ok(origin,`Offline server did not start: ${output}`);
  client.setConfig({baseUrl:origin});
  const html=await (await fetch(origin+'/',{signal:signal()})).text();
  const asset=html.match(/<script[^>]+src="(\/assets\/[^"\s]+\.js)"/i)?.[1];
  assert.ok(asset,'built dashboard serves a revision-matching module asset');
  const module=await fetch(new URL(asset,origin),{signal:signal()});
  assert.equal(module.status,200);assert.match(module.headers.get('content-type'),/javascript/);await module.body.cancel();
  const catalog=await read(getZones({signal:signal()}));assert.ok(catalog.some(z=>z.id==='SE4'));
  const basemap=await read(getBasemap({signal:signal()}));assert.equal(basemap.available,false);assert.equal(basemap.url,null);
  const frame=await read(getEurope({query:{zone:'SE4'},signal:signal()}));
  assert.equal(frame.at,null);assert.ok(Object.hasOwn(frame,'at'));
  const zero=frame.zones.find(z=>z.id==='SE4');assert.equal(zero.price.value,0);assert.equal(zero.source,'elprisetjustnu');
  assert.ok(frame.zones.some(z=>z.price===null&&!Object.hasOwn(z,'source')),'missing null is not a real zero or a named source');
  const at=new Date(Date.now()-7200_000).toISOString();
  const historical=await read(getEurope({query:{zone:'SE4',at,stored_only:true},signal:signal()}));
  assert.equal(Date.parse(historical.at),Date.parse(at));
  assert.equal(historical.zones.find(z=>z.id==='SE4').price,null,'do not substitute live zero for a missing historical interval');
  const coverage=await read(getDataCoverage({signal:signal()}));assert.equal(coverage.collection.offline,true);
  const list=await read(getStoredSeries({signal:signal()}));
  assert.ok(list.some(s=>s.id===1&&s.area==='AT'&&s.to_area==='CH'&&s.source==='entsoe'));
  const window={ids:[1],from:0,to:2040};
  const summary=await read(getStoredSummary({body:window,signal:signal()}));
  assert.equal(summary.count,102);assert.equal(summary.covered,1020);assert.deepEqual(summary.points[0],[1,0,10,0,0,1234]);
  const request={...window,sort:'start',desc:false};
  const rows=[];let after=null;
  do {
    const page=await read(getStoredPage({body:{...request,after},signal:signal()}));
    assert.ok(page.rows.length<=100);rows.push(...page.rows);after=page.next;
    assert.ok(rows.length<=204,'cursor must make progress without repeating rows');
  }while(after!==null);
  const all=await read(getStoredPage({body:{...request,export:true},signal:signal()}));
  assert.equal(all.next,null);assert.deepEqual(rows,all.rows);assert.equal(rows.length,204);
  assert.deepEqual(rows[0],[1,0,10,0,0,1234]);assert.deepEqual(rows[1],[1,10,20,null,null,null]);
  const failure=await read(getProduction({query:{zone:'not-a-zone'},signal:signal()})).catch(e=>e);
  assert.ok(failure instanceof ApiFailure);assert.equal(failure.status,404);assert.equal(failure.code,'unknown_zone');
  // The actual dashboard uses native EventSource. Wire-level SSE from the
  // matching server is not JSON HTTP; the browser suites test reconnection.
  const events=await fetch(origin+'/api/v1/live/changes',{signal:signal()});
  assert.equal(events.status,200);assert.match(events.headers.get('content-type'),/^text\/event-stream/);
  assert.equal(events.headers.get('x-accel-buffering'),'no');
  const reader=events.body.getReader(),decoder=new TextDecoder();let first='';
  try{while(!first.includes('\n\n')){const {value,done}=await reader.read();assert.equal(done,false);first+=decoder.decode(value,{stream:true});}assert.match(first,/^data:\s*\[\]\n\n/);}finally{await reader.cancel();}
  console.log('PASS: matching bundled UI/generated SDK and real offline HTTP, genuine zero/null/omission, stored-only historical gap, typed error, pagination/export, coverage, SSE wire.');
}finally{await cleanup();}
