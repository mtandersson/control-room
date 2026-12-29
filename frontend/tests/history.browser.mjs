// Browser regression launched only against the integration test's three
// ephemeral loopback servers with invented observations. No deployed instance,
// real provider rows, interactive profile, browser extension or remote target.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
const [configured, unconfigured, denied] = process.argv.slice(2).map(value=>new URL(value));
assert.ok(configured&&unconfigured&&denied);
for(const url of [configured,unconfigured,denied]) assert.equal(url.hostname,'127.0.0.1');
const origins=new Set([configured.origin,unconfigured.origin,denied.origin]);
const profile=await mkdtemp(join(tmpdir(),'control-room-invented-browser-'));
const flags=['--headless=new','--remote-debugging-address=127.0.0.1','--remote-debugging-port=0',`--user-data-dir=${profile}`,'--no-first-run','--no-default-browser-check','--disable-background-networking','--disable-component-update','--disable-sync','--disable-dev-shm-usage','--use-gl=angle','--use-angle=swiftshader','--enable-unsafe-swiftshader','--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE 127.0.0.1'];
// Isolated CI runner/local sandbox only, never the owner's browser profile.
if(process.env.HISTORY_CHROME_NO_SANDBOX==='1') flags.push('--no-sandbox');
// Own a separate process group on Unix so teardown can signal Chromium's
// descendants too, without touching another browser or a shared profile.
const ownsProcessGroup=process.platform!=='win32';
const browser=spawn(process.env.CHROMIUM_BIN||'chromium',[...flags,'about:blank'],{detached:ownsProcessGroup,stdio:['ignore','ignore','pipe']});
let launchError=null, browserLog='';browser.on('error',e=>{launchError=e;});browser.stderr.on('data',data=>{browserLog=(browserLog+data.toString()).slice(-8000);});
// Register close immediately; unlike exit, it also waits for stdio to close,
// and a Promise cannot miss a close event that occurred before teardown.
const browserClosed=new Promise(resolve=>browser.once('close',resolve));
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
const browserRunning=()=>browser.exitCode===null&&browser.signalCode===null;
function signalOwnedBrowser(signal){
 if(!browser.pid)return;
 try {
  if(ownsProcessGroup)process.kill(-browser.pid,signal);
  else if(browserRunning())browser.kill(signal);
 }catch(error){if(error.code!=='ESRCH')throw error;}
}
async function waitForBrowserClose(ms){
 let timer;
 try{return await Promise.race([browserClosed.then(()=>true),new Promise(resolve=>{timer=setTimeout(()=>resolve(false),ms);})]);}
 finally{clearTimeout(timer);}
}
async function stopBrowser(){
 if(browser.pid&&browserRunning())signalOwnedBrowser('SIGTERM');
 if(!await waitForBrowserClose(3000)){
  // The group is ours; terminate descendants holding inherited stdio only
  // if graceful shutdown failed to close it within the bounded wait.
  signalOwnedBrowser('SIGKILL');
  if(!await waitForBrowserClose(3000))throw new Error('Chromium test process did not close');
 }
 // Detached helpers can finish filesystem cleanup just after stdio closes.
 // Retry transient ENOTEMPTY/EBUSY/EPERM only on this unique test profile;
 // a persistent cleanup error still fails CI rather than being ignored.
 await rm(profile,{recursive:true,force:true,maxRetries:10,retryDelay:100});
}
let ws;
try {
 let debug;
 for(let i=0;i<100;i++) {
  if(launchError) throw launchError;
  if(!browserRunning()) throw new Error('Chromium exited before CDP ready');
  try {const [port]= (await readFile(join(profile,'DevToolsActivePort'),'utf8')).split('\n'); if(/^\d+$/.test(port)){debug=new URL(`http://127.0.0.1:${port}`);break;}} catch {}
  await sleep(100);
 }
 assert.ok(debug,'Chromium CDP unavailable');
 let target;
 for(let i=0;i<100;i++){const targets=await(await fetch(new URL('/json',debug),{signal:AbortSignal.timeout(3000)})).json();target=targets.find(item=>item.type==='page' && item.url==='about:blank');if(target)break;await sleep(100);}
 assert.ok(target,'Chromium missing fresh test tab');
 ws=new WebSocket(target.webSocketDebuggerUrl);await once(ws,'open',{signal:AbortSignal.timeout(10000)});
let id=0;const pending=new Map(),requests=[],exceptions=[];
ws.addEventListener('message',e=>{const x=JSON.parse(e.data);if(x.id){pending.get(x.id)?.(x);pending.delete(x.id);}else if(x.method==='Network.requestWillBeSent') requests.push(x.params.request.url);else if(x.method==='Runtime.exceptionThrown') exceptions.push(x.params.exceptionDetails);else if(x.method==='Fetch.requestPaused'){const url=new URL(x.params.request.url);const method= /^https?:$/.test(url.protocol)&&!origins.has(url.origin)?'Fetch.failRequest':'Fetch.continueRequest';void call(method,{requestId:x.params.requestId,...(method==='Fetch.failRequest'?{errorReason:'BlockedByClient'}:{})}).catch(error=>exceptions.push(String(error)));}});
async function call(method,params={}){const mid=++id;let timer;const p=new Promise((resolve,reject)=>{pending.set(mid,resolve);timer=setTimeout(()=>{pending.delete(mid);reject(new Error('CDP command timeout: '+method));},15000);});ws.send(JSON.stringify({id:mid,method,params}));try{const reply=await p;if(reply.error)throw new Error(JSON.stringify(reply.error));return reply.result;}finally{clearTimeout(timer);}}
async function evaluate(expression){const r=await call('Runtime.evaluate',{expression,returnByValue:true});if(r.exceptionDetails)throw new Error(JSON.stringify(r.exceptionDetails));return r.result.value;}
async function until(expression){for(let i=0;i<100;i++){if(await evaluate(expression))return;await new Promise(r=>setTimeout(r,150));}throw new Error('Timed out: '+expression);}
 await call('Page.enable');await call('Runtime.enable');await call('Network.enable');await call('Fetch.enable',{patterns:[{urlPattern:'*',requestStage:'Request'}]});
 await call('Emulation.setDeviceMetricsOverride',{width:1440,height:1000,deviceScaleFactor:1,mobile:false});
 await call('Page.navigate',{url:configured.href});
 await until(`document.querySelector('.demo-chip')!==null && document.querySelector('[data-zone=SE4]')!==null && document.querySelector('.chart svg')!==null && [...document.querySelectorAll('button')].some(b=>b.textContent==='Historical observations')`);
 assert.ok(!requests.some(u=>['/api/v1/persisted/snapshot','/api/v1/persisted/series'].includes(new URL(u).pathname)),'demo must not request retained observations');
 const requestStart=requests.length;await evaluate(`[...document.querySelectorAll('button')].find(b=>b.textContent==='Historical observations').click()`);
 await until(`document.querySelector('.mode-chip')?.textContent.includes('NOT LIVE') && document.querySelector('.chart svg')!==null && document.querySelectorAll('.flow-marker').length>0 && document.querySelector('.price-table summary')?.textContent.includes('288')`);
 assert.equal(await evaluate(`document.querySelector('.demo-chip')!==null`),false);
 // One date, one start and end clock, explicit offset; no repeated clock in the as-of label.
 assert.match(await evaluate(`document.querySelector('.time-card strong').textContent`),/^\d{1,2} [A-Z][a-z]{2} \d{4}$/);
 assert.match(await evaluate(`document.querySelector('.time-card span').textContent`),/^\d{2}:\d{2} GMT[+-]\d – \d{2}:\d{2} GMT[+-]\d$/);
 const asOfLabel=await evaluate(`[...document.querySelectorAll('.time-card small')].at(-1).textContent`);
 assert.equal(asOfLabel.match(/\d{2}:\d{2}/g)?.length,1);
 assert.ok(await evaluate(`document.querySelector('.metrics').textContent.includes('No authorized price series in this view')`));
 assert.ok(requests.filter(u=>new URL(u).pathname==='/api/v1/persisted/series').length>=2,'288 native intervals require two pages');
 assert.ok(!requests.slice(requestStart).some(u=>['/api/v1/series','/api/v1/snapshot'].includes(new URL(u).pathname)),'no synthetic snapshot or history request in persisted mode');
 assert.ok(await evaluate(`document.body.textContent.includes('Invented browser fixture (TEST ONLY; not provider readings)')`));
 assert.ok(await evaluate(`Array.from(document.querySelectorAll('.price-table tbody tr')).some(row=>row.cells[1].textContent==='0' && row.cells[2].textContent.includes('preliminary'))`),'reported zero must not be blank');
 assert.ok(await evaluate(`Array.from(document.querySelectorAll('.price-table tbody tr')).some(row=>row.cells[1].textContent==='-200.5')`),'signed fractional MW survives normalization');
 assert.ok(await evaluate(`Array.from(document.querySelectorAll('.price-table tbody tr')).some(row=>row.cells[1].textContent==='Unavailable' && row.cells[2].textContent.includes('missing'))`),'missing quantity remains unavailable');
 await evaluate(`(()=>{const el=document.querySelector('input[type=datetime-local]');el.value='2026-10-25T00:15';el.dispatchEvent(new Event('change',{bubbles:true}));})()`);
 await until(`document.querySelector('.zones-panel table')?.textContent.includes('documented gap') && document.querySelector('.zones-panel table')?.textContent.includes('not used on map') && [...document.querySelectorAll('.flow-label')].length>0 && [...document.querySelectorAll('.flow-label')].every(x=>x.textContent==='No data')`);
 assert.ok(await evaluate(`Array.from(document.querySelectorAll('.zones-panel a')).some(a=>a.textContent==='Evidence' && a.href==='https://api.energidataservice.dk/meta/dataset/ElectricityProdex5MinRealtime')`));
 await until(`document.querySelector('.price-table')?.textContent.includes('documented gap')`);
 await evaluate(`(()=>{const el=document.querySelector('input[type=datetime-local]');el.value='2026-10-25T23:45';el.dispatchEvent(new Event('change',{bubbles:true}));})()`);
 await evaluate(`(()=>{const el=document.querySelector('.history-input select');el.value='svk-se3-se4';el.dispatchEvent(new Event('change',{bubbles:true}));})()`);
 await until(`document.querySelector('.inspector h2')?.textContent.includes('SE3') && document.querySelectorAll('.flow-marker').length===2 && document.querySelector('.price-table summary')?.textContent.includes('96')`);
 await evaluate(`(()=>{const el=document.querySelector('input[type=datetime-local]');el.value='2026-10-26T00:15';el.dispatchEvent(new Event('change',{bubbles:true}));})()`);
 await until(`document.querySelector('#observations-title')!==null && document.querySelector('.zones-panel table')?.textContent.includes('not used on map') && [...document.querySelectorAll('.flow-label')].length===2 && [...document.querySelectorAll('.flow-label')].every(x=>x.textContent==='No data')`);
 const oldRequestCount=requests.length;
 await evaluate(`(()=>{const el=document.querySelector('input[type=datetime-local]');el.value='1970-01-01T00:00';el.dispatchEvent(new Event('change',{bubbles:true}));})()`);
 await until(`document.querySelector('[aria-label="Previous native interval"]').disabled && document.querySelector('.price-table summary')?.textContent.includes('(1)')`);
 const epochRequests=requests.slice(oldRequestCount).map(u=>new URL(u)).filter(u=>u.pathname==='/api/v1/persisted/series');
 assert.equal(epochRequests.length,1);assert.equal(epochRequests[0].searchParams.get('from'),'1970-01-01T00:00:00.000Z');
 await evaluate(`(()=>{const el=document.querySelector('input[type=datetime-local]');el.value='2026-10-26T00:15';el.dispatchEvent(new Event('change',{bubbles:true}));})()`);
 await until(`!document.querySelector('[aria-label="Previous native interval"]').disabled && document.querySelector('.price-table summary')?.textContent.includes('96')`);
 const href=await evaluate(`location.href`);assert.ok(new URL(href).searchParams.get('mode')==='persisted');
 await call('Page.navigate',{url:href});await until(`document.querySelector('.mode-chip')?.textContent.includes('NOT LIVE') && document.querySelector('.history-input select')?.value==='svk-se3-se4'`);
 await call('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:1,mobile:true});await new Promise(r=>setTimeout(r,350));
 assert.equal(await evaluate(`document.documentElement.scrollWidth>innerWidth`),false);
 assert.ok(!requests.slice(requestStart).some(u=>['/api/v1/series','/api/v1/snapshot'].includes(new URL(u).pathname)),'all persisted interactions remain free of synthetic requests');
 await evaluate(`[...document.querySelectorAll('button')].find(b=>b.textContent==='Synthetic demo').click()`);await until(`document.querySelector('.demo-chip')!==null && document.querySelector('[data-zone=SE4]')!==null`);
 assert.ok(!new URL(await evaluate(`location.href`)).searchParams.has('mode'));
 const unavailable=new URL(unconfigured);unavailable.searchParams.set('mode','persisted');await call('Page.navigate',{url:unavailable.href});await until(`document.querySelector('[role=alert]')?.textContent.includes('No synthetic data has been substituted')`);
 const absentMessage=await evaluate(`document.querySelector('[role=alert]').textContent`);
 assert.equal(await evaluate(`document.querySelector('.demo-chip')!==null`),false);assert.equal(await evaluate(`document.querySelector('.chart')!==null`),false);
 await evaluate(`[...document.querySelectorAll('button')].find(b=>b.textContent==='Open synthetic demo').click()`);await until(`document.querySelector('.demo-chip')!==null`);
 assert.ok(!await evaluate(`[...document.querySelectorAll('button')].some(b=>b.textContent==='Historical observations')`));
 // The denied endpoint actually uses an empty rights registry, not a
 // client-side interception or fake 200 payload.
 const deniedCapability=await(await fetch(new URL('/api/v1/persisted/capabilities',denied))).json();
 assert.deepEqual(deniedCapability.series,[]);
 const deniedSnapshot=await(await fetch(new URL('/api/v1/persisted/snapshot',denied))).json();
 assert.deepEqual(deniedSnapshot.readings,[]);
 const deniedSeries=new URL('/api/v1/persisted/series',denied);deniedSeries.search=new URLSearchParams({series_id:'energinet-dk2-se4',from:'2026-10-25T00:00:00Z',to:'2026-10-25T00:15:00Z'}).toString();
 assert.equal((await fetch(deniedSeries)).status,404,'a known denied series is not addressable');
 const deniedLink=new URL(denied);deniedLink.searchParams.set('mode','persisted');await call('Page.navigate',{url:deniedLink.href});await until(`document.querySelector('[role=alert]')?.textContent.includes('No synthetic data has been substituted')`);
 assert.equal(await evaluate(`document.querySelector('[role=alert]').textContent`),absentMessage,'empty authorized catalog must be indistinguishable from unavailable route');
 assert.equal(await evaluate(`document.querySelector('.chart')!==null`),false);
 await evaluate(`[...document.querySelectorAll('button')].find(b=>b.textContent==='Open synthetic demo').click()`);await until(`document.querySelector('.demo-chip')!==null`);
 assert.ok(!await evaluate(`[...document.querySelectorAll('button')].some(b=>b.textContent==='Historical observations')`));
 await call('Fetch.disable');
 assert.ok(requests.every(u=>{const url=new URL(u);return !/^https?:$/.test(url.protocol)||origins.has(url.origin);}), 'browser attempted a non-loopback network request');
 assert.equal(exceptions.length,0);
 } catch(error) {console.error(browserLog);throw error;}
 finally {
  ws?.close();
  await stopBrowser();
 }
 console.log('PASS: history/demo separation, 5/15-minute pagination, source selection, documented gap / evidence and last-known not mapped, URL restore, mobile, absent-config and denied-catalog fallback, no external requests; test browser and profile closed.');
