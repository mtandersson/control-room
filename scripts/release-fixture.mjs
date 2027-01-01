// Shared lifecycle for same-revision release tests. The only server is the
// supplied executable, configured OFFLINE on an ephemeral loopback port and
// opened with a newly migrated disposable database. No providers or secrets.
import assert from 'node:assert/strict';
import {spawn,spawnSync} from 'node:child_process';
import {mkdtemp,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {DatabaseSync} from 'node:sqlite';

export async function withOfflineReleaseFixture(binaryArg,seed,check){
  const binary=resolve(binaryArg??'target/debug/control-room');
  const work=await mkdtemp(join(tmpdir(),'control-room-release-fixture-'));
  const file=join(work,'invented.sqlite');
  const credentials=new Set(['FINGRID','REBASE_GRID','ENTSOE','EPIAS_USERNAME','EPIAS_PASSWORD']);
  const env=Object.fromEntries(Object.entries(process.env).filter(([k])=>!k.startsWith('CONTROL_ROOM_')&&!credentials.has(k)));
  let server,closed,output='';
  async function cleanup(){
    if(server?.pid)try{process.kill(-server.pid,'SIGKILL');}catch{}
    if(closed)await closed;
    await rm(work,{recursive:true,force:true,maxRetries:5});
  }
  const signals=['SIGINT','SIGTERM','SIGHUP'];
  const interrupted=async()=>{await cleanup();process.exit(1);};
  for(const signal of signals)process.once(signal,interrupted);
  try{
    const migration=spawnSync(binary,[],{cwd:work,env:{...env,CONTROL_ROOM_DATABASE:file,CONTROL_ROOM_MIGRATE_ONLY:'1'},encoding:'utf8',timeout:30000});
    assert.equal(migration.status,0,migration.error?.message??migration.stderr);
    assert.match(migration.stderr,/Database setup\/migration complete; no server or providers started/);
    const db=new DatabaseSync(file);
    let fixture;
    try{fixture=seed(db);}finally{db.close();}
    server=spawn(binary,[],{cwd:work,env:{...env,CONTROL_ROOM_DATABASE:file,CONTROL_ROOM_OFFLINE:'1',CONTROL_ROOM_BIND:'127.0.0.1:0'},detached:true});
    closed=new Promise(done=>server.once('close',done));
    server.on('error',e=>output+=String(e));
    for(const s of [server.stdout,server.stderr])s.on('data',d=>output=(output+d).slice(-6000));
    let origin;
    const until=Date.now()+20000;
    while(Date.now()<until){origin=output.match(/: (http:\/\/127\.0\.0\.1:\d+)/)?.[1];if(origin)break;if(server.exitCode!==null)break;await delay(80);}
    assert.ok(origin,`Offline server did not start: ${output}`);
    return await check({origin,file,fixture});
  }finally{
    for(const signal of signals)process.removeListener(signal,interrupted);
    await cleanup();
  }
}
