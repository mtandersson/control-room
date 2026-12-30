// Browser regression launched only against the integration test's isolated
// ephemeral loopback servers with invented observations. No deployed instance,
// real provider rows, interactive profile, browser extension or remote target.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { setTimeout as delay } from 'node:timers/promises';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
const [configured, unconfigured, denied, union, namedOnly, refreshable, empty] = process.argv.slice(2).map(value=>new URL(value));
assert.ok(configured&&unconfigured&&denied&&union&&namedOnly&&refreshable&&empty);
for(const url of [configured,unconfigured,denied,union,namedOnly,refreshable,empty]) assert.equal(url.hostname,'127.0.0.1');
const origins=new Set([configured.origin,unconfigured.origin,denied.origin,union.origin,namedOnly.origin,refreshable.origin,empty.origin]);
const profile=await mkdtemp(join(tmpdir(),'control-room-invented-browser-'));
const flags=['--headless=new','--remote-debugging-address=127.0.0.1','--remote-debugging-port=0',`--user-data-dir=${profile}`,'--no-first-run','--no-default-browser-check','--disable-background-networking','--disable-component-update','--disable-sync','--disable-dev-shm-usage','--use-gl=angle','--use-angle=swiftshader','--enable-unsafe-swiftshader','--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE 127.0.0.1'];
// Isolated CI runner/local sandbox only, never the owner's browser profile.
if(process.env.HISTORY_CHROME_NO_SANDBOX==='1') flags.push('--no-sandbox');
// Own a separate process group on Unix so teardown can signal Chromium's
// descendants too, without touching another browser or a shared profile.
const ownsProcessGroup=process.platform!=='win32';
let browser;
try {browser=spawn(process.env.CHROMIUM_BIN||'chromium',[...flags,'about:blank'],{detached:ownsProcessGroup,stdio:['ignore','ignore','pipe']});}
catch{await rm(profile,{recursive:true,force:true});throw new Error('Chromium failed to spawn (invalid launch configuration)');}
// A single monotonic deadline covers the port file, target discovery and
// WebSocket handshake. A loaded CI worker may take longer than ten seconds
// to start Chromium; do not extend the budget on each transient probe.
const STARTUP_MS=40_000;
const startup=new AbortController();
const deadline=performance.now()+STARTUP_MS;
let stage='DevToolsActivePort', browserLog='', ready=false;
const startupExpired=()=>startup.abort(new Error(`Chromium startup timed out after ${STARTUP_MS/1000}s (${stage})`));
const startupTimer=setTimeout(startupExpired,STARTUP_MS);
const stopped=(kind,code,signal)=>{
 if(!ready)startup.abort(new Error(`Chromium ${kind} before CDP ready (${stage}; code=${code??'none'}, signal=${signal??'none'})`));
};
browser.on('error',error=>{
 // A spawn error message may include an executable or local path; use its
 // bounded OS category only, never the full command, arguments or environment.
 const code=typeof error.code==='string'&&/^[A-Z0-9_]{1,32}$/.test(error.code)?error.code:'unknown';
 if(!ready)startup.abort(new Error(`Chromium failed to spawn (${code})`));
});
browser.once('exit',(code,signal)=>stopped('exited',code,signal));
browser.stderr.on('data',data=>{browserLog=(browserLog+data.toString()).slice(-8000);});
// Register close immediately; unlike exit, it also waits for stdio to close,
// and a Promise cannot miss a close event that occurred before teardown.
const browserClosed=new Promise(resolve=>browser.once('close',(code,signal)=>{stopped('closed',code,signal);resolve();}));
async function probe(stageName,attempt) {
 stage=stageName;
 for(;;) {
  if(performance.now()>=deadline)startupExpired();
  startup.signal.throwIfAborted();
  const value=await attempt();
  if(performance.now()>=deadline)startupExpired();
  startup.signal.throwIfAborted();
  if(value)return value;
  await delay(100,undefined,{signal:startup.signal});
 }
}
function openSocket(socket) {
 return new Promise((resolve,reject)=>{
  const clean=()=>{socket.removeEventListener('open',opened);socket.removeEventListener('error',failed);socket.removeEventListener('close',failed);startup.signal.removeEventListener('abort',aborted);};
  const opened=()=>{clean();resolve();};
  const failed=()=>{clean();reject(new Error('Chromium DevTools WebSocket could not open'));};
  const aborted=()=>{clean();reject(startup.signal.reason);};
  socket.addEventListener('open',opened);
  socket.addEventListener('error',failed);
  socket.addEventListener('close',failed);
  startup.signal.addEventListener('abort',aborted);
  if(startup.signal.aborted)aborted();
 });
}
function safeBrowserLog(){
 // The browser has an invented-data-only profile, but diagnostics can still
 // contain random profile names, local paths and URLs. Keep a bounded tail,
 // remove control characters and redact those components before logging.
 return browserLog.replaceAll(profile,'[test-profile]')
   .replace(/(?:https?|wss?):\/\/[^\s]+/gi,'[url]')
   .replace(/(?:\/[^\s:;,'"<>()[\]{}]+)+/g,'[path]')
   .replace(/(?:token|secret|password|api[-_]?key|authorization)\s*[=:]\s*[^\s,;]+/gi,'[credential]')
   .replace(/[\x00-\x08\x0b-\x1f\x7f]/g,'?').slice(-8000);
}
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
 const debug=await probe('DevToolsActivePort',async()=>{
  try {
   const [firstLine]=(await readFile(join(profile,'DevToolsActivePort'),{encoding:'utf8',signal:startup.signal})).split('\n');
   const port=Number(firstLine);
   return /^\d+$/.test(firstLine)&&Number.isInteger(port)&&port>=1&&port<=65535?new URL(`http://127.0.0.1:${port}`):null;
  }catch(error){
   startup.signal.throwIfAborted();
   if(error.code==='ENOENT'||error.code==='EBUSY')return null;
   throw new Error('Cannot read Chromium DevTools readiness file');
  }
 });
 const targetUrl=await probe('fresh DevTools tab',async()=>{
  try {
   // The port file can appear before the HTTP listener is ready. Retry only
   // this local probe until the original startup deadline, never a provider.
   const signal=AbortSignal.any([startup.signal,AbortSignal.timeout(Math.max(1,Math.min(3000,Math.ceil(deadline-performance.now()))))]);
   const response=await fetch(new URL('/json',debug),{signal,redirect:'error'});
   if(!response.ok)return null;
   const targets=await response.json();
   if(!Array.isArray(targets))return null;
   const target=targets.find(item=>item.type==='page' && item.url==='about:blank');
   if(!target||typeof target.webSocketDebuggerUrl!=='string')return null;
   const url=new URL(target.webSocketDebuggerUrl);
   // Never connect CDP outside the profile's freshly assigned loopback port.
   if(url.protocol!=='ws:'||url.hostname!=='127.0.0.1'||url.port!==debug.port)return null;
   return url;
  }catch(error){startup.signal.throwIfAborted();return null;}
 });
 stage='DevTools WebSocket';
 ws=new WebSocket(targetUrl);await openSocket(ws);
 if(performance.now()>=deadline)startupExpired();
 startup.signal.throwIfAborted();
 ready=true;clearTimeout(startupTimer);
 console.log(`Chromium CDP ready in ${Math.round(STARTUP_MS-(deadline-performance.now()))} ms`);
let id=0;const pending=new Map(),requests=[],exceptions=[];
ws.addEventListener('message',e=>{const x=JSON.parse(e.data);if(x.id){pending.get(x.id)?.(x);pending.delete(x.id);}else if(x.method==='Network.requestWillBeSent') requests.push(x.params.request.url);else if(x.method==='Runtime.exceptionThrown') exceptions.push(x.params.exceptionDetails);else if(x.method==='Fetch.requestPaused'){const url=new URL(x.params.request.url);const method= /^https?:$/.test(url.protocol)&&!origins.has(url.origin)?'Fetch.failRequest':'Fetch.continueRequest';void call(method,{requestId:x.params.requestId,...(method==='Fetch.failRequest'?{errorReason:'BlockedByClient'}:{})}).catch(error=>exceptions.push(String(error)));}});
async function call(method,params={}){const mid=++id;let timer;const p=new Promise((resolve,reject)=>{pending.set(mid,resolve);timer=setTimeout(()=>{pending.delete(mid);reject(new Error('CDP command timeout: '+method));},15000);});ws.send(JSON.stringify({id:mid,method,params}));try{const reply=await p;if(reply.error)throw new Error(JSON.stringify(reply.error));return reply.result;}finally{clearTimeout(timer);}}
async function evaluate(expression){const r=await call('Runtime.evaluate',{expression,returnByValue:true});if(r.exceptionDetails)throw new Error(JSON.stringify(r.exceptionDetails));return r.result.value;}
async function until(expression){for(let i=0;i<100;i++){if(await evaluate(expression))return;await new Promise(r=>setTimeout(r,150));}throw new Error('Timed out: '+expression);}
 await call('Page.enable');await call('Runtime.enable');await call('Network.enable');await call('Fetch.enable',{patterns:[{urlPattern:'*',requestStage:'Request'}]});
 // Accelerate only the 15-second availability timer on the isolated empty
 // test origins. Requests and mutable Store observations remain actual Rust
 // responses. This verifies the hard polling budget without a five-minute CI wait.
 await call('Page.addScriptToEvaluateOnNewDocument',{source:`(()=>{if(!${JSON.stringify([refreshable.origin,empty.origin,denied.origin,unconfigured.origin])}.includes(location.origin))return;const original=window.setTimeout;window.__availabilityTimers=0;window.setTimeout=function(fn,ms,...rest){if(ms===15000){window.__availabilityTimers++;return original.call(this,fn,250,...rest);}return original.call(this,fn,ms,...rest);};})()`});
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
 assert.equal(await evaluate(`document.querySelector('.demo-chip')!==null`),false);assert.equal(await evaluate(`document.querySelector('.chart')!==null`),false);assert.equal(await evaluate(`window.__availabilityTimers`),0);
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
 assert.equal(await evaluate(`document.querySelector('.chart')!==null`),false);assert.equal(await evaluate(`window.__availabilityTimers`),0);
 await evaluate(`[...document.querySelectorAll('button')].find(b=>b.textContent==='Open synthetic demo').click()`);await until(`document.querySelector('.demo-chip')!==null`);
 assert.ok(!await evaluate(`[...document.querySelectorAll('button')].some(b=>b.textContent==='Historical observations')`));
 // Named-only source products: default geography covers Europe, not Nordic
 // placeholders. All quantities and parallel link names below are invented.
 await call('Emulation.setDeviceMetricsOverride',{width:1440,height:1000,deviceScaleFactor:1,mobile:false});
 const namedUrl=new URL(namedOnly);namedUrl.search=new URLSearchParams({mode:'persisted',series:'neso-archive2026-fixture-one',at:'2026-09-10T12:00:00Z'}).toString();
 const namedStart=requests.length;
 await call('Page.navigate',{url:namedUrl.href});
 await until(`document.querySelector('#map-title')?.textContent.includes('named-link') && document.querySelector('[data-zone=GB]')!==null && document.querySelector('.price-table summary')?.textContent.includes('(48)') && document.querySelectorAll('.zones-panel tbody tr[data-series]').length===5`);
 assert.equal(await evaluate(`document.querySelector('.demo-chip')!==null || document.querySelector('[data-zone=SE4]')!==null`),false);
 assert.ok(await evaluate(`document.querySelector('.metrics').textContent.includes('21 d') && document.querySelector('.metrics').textContent.includes('NAMED LINK SERIES') && document.querySelector('.inspector').textContent.includes('Not a border total') && document.querySelector('.inspector').textContent.includes('GB') && document.querySelector('.inspector').textContent.includes('Invented browser fixture (TEST ONLY; not provider readings)')`));
 assert.equal(await evaluate(`document.querySelector('.history-input input').step`),'1800');
 const extractRows=()=>evaluate(`Object.fromEntries([...document.querySelectorAll('.zones-panel tbody tr[data-series]')].map(tr=>[tr.dataset.series,tr.cells[1].textContent.trim()]))`);
 assert.deepEqual(await extractRows(),{'neso-archive2026-fixture-dk':'Unavailable','neso-archive2026-fixture-nl':'-98.765','neso-archive2026-fixture-no':'123.456','neso-archive2026-fixture-one':'-1.001','neso-archive2026-fixture-two':'0'});
 assert.ok(await evaluate(`document.querySelector('.zones-panel tr[data-series="neso-archive2026-fixture-one"]').textContent.includes('GB → BE') && document.querySelector('.zones-panel tr[data-series="neso-archive2026-fixture-two"]').textContent.includes('No net flow') && document.querySelector('.zones-panel').textContent.includes('GB metered')`));
 assert.deepEqual(await evaluate(`[...document.querySelectorAll('.history-input optgroup')].map(g=>g.label).sort()`),['NESO Daily Demand Update','NESO Historic Demand (2026 archive)']);
 assert.ok(!await evaluate(`document.querySelector('[data-zone="DK1"],[data-zone="NO2"]')`),'history-only geometry aliases retain source geometry IDs');
 await until(`document.querySelector('.flow-marker[data-border="neso-archive2026-fixture-one"]')?.dataset.lane==='-0.5'`);
 assert.ok(await evaluate(`document.querySelector('.flow-marker[data-border="neso-archive2026-fixture-one"]').textContent.includes('Invented Link A') && document.querySelector('.flow-marker[data-border="neso-archive2026-fixture-one"]').dataset.placement==='gap'`));
 async function chooseSeries(id){
   await evaluate(`(()=>{const el=document.querySelector('.history-input select');el.value=${JSON.stringify(id)};el.dispatchEvent(new Event('change',{bubbles:true}));})()`);
 }
 // Accessible table selection preserves exact distinct link identity, native
 // cadence and active product. The selected map label is also a native button.
 await evaluate(`document.querySelector('[data-history-choice="neso-archive2026-fixture-two"]').focus()`);
 await call('Input.dispatchKeyEvent',{type:'keyDown',key:'Enter',code:'Enter',windowsVirtualKeyCode:13,nativeVirtualKeyCode:13,text:'\r',unmodifiedText:'\r'});
 await call('Input.dispatchKeyEvent',{type:'keyUp',key:'Enter',code:'Enter',windowsVirtualKeyCode:13,nativeVirtualKeyCode:13});
 try { await until(`document.querySelector('.inspector h2')?.textContent.includes('Invented Link B') && document.querySelector('.price-table summary')?.textContent.includes('(48)') && document.querySelector('.flow-marker[data-border="neso-archive2026-fixture-two"]')?.dataset.lane==='0.5'`);}catch(error){console.error('Invented named fixture marker diagnostics',JSON.stringify(await evaluate(`({heading:document.querySelector('.inspector h2')?.textContent,series:document.querySelector('.history-input select')?.value,points:document.querySelector('.price-table summary')?.textContent,markers:[...document.querySelectorAll('.flow-marker')].map(e=>[e.dataset.border,e.dataset.lane,e.textContent]),zones:[...document.querySelectorAll('.zone-marker')].map(e=>e.dataset.zone)})`)));throw error;}
 assert.equal((await extractRows())['neso-archive2026-fixture-two'],'0');
 assert.ok(await evaluate(`document.querySelector('.flow-marker[data-border="neso-archive2026-fixture-two"]').tagName==='BUTTON' && document.querySelector('.flow-marker[data-border="neso-archive2026-fixture-two"]').getAttribute('aria-pressed')==='true' && document.querySelector('.flow-marker[data-border="neso-archive2026-fixture-two"]').dataset.placement==='gap'`));
 // The selected exact link remains an accessible pointer target; clicking it
 // must not change its product or substitute a neighboring parallel link.
 await evaluate(`window.scrollTo(0,0)`);
 const mark=await evaluate(`(()=>{const r=document.querySelector('.flow-marker[data-border="neso-archive2026-fixture-two"]').getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2];})()`);
 await call('Input.dispatchMouseEvent',{type:'mousePressed',x:mark[0],y:mark[1],button:'left',clickCount:1});
 await call('Input.dispatchMouseEvent',{type:'mouseReleased',x:mark[0],y:mark[1],button:'left',clickCount:1});
 assert.equal(await evaluate(`document.querySelector('.history-input select').value`),'neso-archive2026-fixture-two');

 const dailyStart=requests.length;
 await chooseSeries('neso-daily-fixture-one');
 await until(`document.querySelector('.inspector').textContent.includes('NESO Daily Demand Update') && document.querySelector('.inspector').textContent.includes('preliminary rolling product') && document.querySelector('.price-table summary')?.textContent.includes('(48)') && document.querySelectorAll('.zones-panel tbody tr[data-series]').length===3`);
 assert.deepEqual(await extractRows(),{'neso-daily-fixture-dk':'Unavailable','neso-daily-fixture-one':'5','neso-daily-fixture-two':'Unavailable'});
 assert.ok(await evaluate(`document.querySelector('.zones-panel').textContent.includes('preliminary') && document.querySelector('.metrics').textContent.includes('1 d')`));
 const typedCoverage=await(await fetch(new URL('/api/v1/persisted/capabilities',namedOnly))).json();
 for(const id of ['neso-daily-fixture-two','neso-daily-fixture-dk']){
   const entry=typedCoverage.series.find(item=>item.series.id===id);
   assert.ok(entry&&entry.earliest_start===null&&entry.latest_end===null,'authorized empty named product remains visible as no observations');
 }
 assert.ok(await evaluate(`[...document.querySelectorAll('.metrics article strong')].some(el=>el.textContent.replace(/\\s+/g,'')==='1/3')`),'first partial import is one measured individual link, not all links');
 const dailyRequests=requests.slice(dailyStart).map(u=>new URL(u)).filter(u=>u.pathname==='/api/v1/persisted/series');
 assert.equal(dailyRequests.length,1);assert.equal(dailyRequests[0].searchParams.get('series_id'),'neso-daily-fixture-one');
 await evaluate(`document.querySelector('.maplibregl-ctrl-zoom-in').click()`);await new Promise(r=>setTimeout(r,500));
 await evaluate(`document.querySelector('.map canvas').focus({preventScroll:true})`);
 await call('Input.dispatchKeyEvent',{type:'rawKeyDown',key:'ArrowRight',code:'ArrowRight',windowsVirtualKeyCode:39,nativeVirtualKeyCode:39,modifiers:0});
 await call('Input.dispatchKeyEvent',{type:'keyUp',key:'ArrowRight',code:'ArrowRight',windowsVirtualKeyCode:39,nativeVirtualKeyCode:39,modifiers:0});
 await new Promise(r=>setTimeout(r,800));
 assert.equal(await evaluate(`document.querySelector('.map canvas')===document.activeElement`),true);
 await call('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:1,mobile:true});await new Promise(r=>setTimeout(r,500));
 assert.equal(await evaluate(`document.documentElement.scrollWidth>innerWidth`),false);
 // Union server supports both catalogs and region changes without merging
 // their rows. Same selected interval is preserved, rather than filled.
 const combined=new URL(union);combined.search=namedUrl.search;
 await call('Page.navigate',{url:combined.href});
 await until(`document.querySelector('#map-title')?.textContent.includes('named-link') && document.querySelector('.history-input select')?.value==='neso-archive2026-fixture-one' && document.querySelector('.price-table summary')?.textContent.includes('(48)')`);
 await chooseSeries('svk-se3-se4');
 await until(`document.querySelector('#map-title')?.textContent.includes('bidding-zone') && document.querySelector('.inspector h2')?.textContent.includes('SE3') && document.querySelector('[data-zone=SE4]')!==null && document.querySelector('.price-table summary')?.textContent.includes('(96)')`);
 assert.equal(await evaluate(`document.querySelector('.zones-panel tbody tr[data-series^="neso-"]')!==null`),false);
 await chooseSeries('neso-daily-fixture-one');
 await until(`document.querySelector('#map-title')?.textContent.includes('named-link') && document.querySelector('.inspector').textContent.includes('NESO Daily Demand Update') && document.querySelector('[data-zone=GB]')!==null && document.querySelector('.price-table summary')?.textContent.includes('(48)')`);
 assert.deepEqual(await extractRows(),{'neso-daily-fixture-dk':'Unavailable','neso-daily-fixture-one':'5','neso-daily-fixture-two':'Unavailable'});
 const namedHref=await evaluate(`location.href`);assert.equal(new URL(namedHref).searchParams.get('series'),'neso-daily-fixture-one');
 await call('Page.navigate',{url:namedHref});await until(`document.querySelector('.history-input select')?.value==='neso-daily-fixture-one' && document.querySelector('.price-table summary')?.textContent.includes('(48)')`);
 assert.ok(!requests.slice(namedStart).some(u=>['/api/v1/series','/api/v1/snapshot'].includes(new URL(u).pathname)),'named-only and union historical interactions never request demo readings');
 // An explicit source which is no longer authorized cannot silently select
 // the latest alternative, including a URL preserved after refresh failure.
 for(const retainedTime of ['2026-10-25T00:00:00Z',null]) {
  const removedUrl=new URL(configured);removedUrl.search=new URLSearchParams({mode:'persisted',series:'neso-daily-fixture-one',...(retainedTime?{at:retainedTime}:{})}).toString();
  const removedStart=requests.length;await call('Page.navigate',{url:removedUrl.href});
  await until(`document.querySelector('[role=alert]')?.textContent.includes('No other series has been substituted')`);
  assert.equal(await evaluate(`document.querySelector('.chart')!==null||document.querySelector('.demo-chip')!==null`),false);
  const view=new URL(await evaluate(`location.href`));assert.equal(view.searchParams.get('series'),'neso-daily-fixture-one');if(retainedTime)assert.equal(Date.parse(view.searchParams.get('at')),Date.parse(retainedTime));
  assert.ok(!requests.slice(removedStart).some(u=>['/api/v1/persisted/snapshot','/api/v1/persisted/series','/api/v1/snapshot','/api/v1/series'].includes(new URL(u).pathname)));
  await evaluate(`(()=>{const el=document.querySelector('.history-input select');el.value='svk-se3-se4';el.dispatchEvent(new Event('change',{bubbles:true}));})()`);
  await until(`document.querySelector('.history-input select')?.value==='svk-se3-se4'&&document.querySelector('.price-table summary')?.textContent.includes('(96)')`);
  assert.equal(Date.parse(new URL(await evaluate(`location.href`)).searchParams.get('at')),Date.parse(retainedTime??'2026-10-25T23:45:00Z'));
 }
 // Actual mutable initially-empty test store: no retained chart until a
 // loopback-only test mutation stages the first invented observation.
 // The ordinary entry point advertises the authorized archive even before
 // the writer has retained its first observation; the demo remains labelled.
 await call('Page.navigate',{url:refreshable.href});
 await until(`document.querySelector('.demo-chip')!==null&&[...document.querySelectorAll('button')].some(b=>b.textContent==='Historical observations')`);
 await evaluate(`[...document.querySelectorAll('button')].find(b=>b.textContent==='Historical observations').click()`);
 await until(`document.querySelector('[role=status]')?.textContent.includes('Waiting for retained observations')`);
 assert.equal(await evaluate(`document.querySelector('.demo-chip')!==null||document.querySelector('.chart')!==null`),false);
 const refreshStart=requests.length;
 const freshUrl=new URL(refreshable);freshUrl.search=new URLSearchParams({mode:'persisted',series:'svk-se3-se4',at:'2026-10-25T00:00:00Z'}).toString();
 await call('Page.navigate',{url:freshUrl.href});
 await until(`document.querySelector('[role=status]')?.textContent.includes('Waiting for retained observations')`);
 assert.equal(await evaluate(`document.querySelector('.chart')!==null||document.querySelector('.demo-chip')!==null`),false);
 assert.ok(!requests.slice(refreshStart).some(u=>['/api/v1/persisted/snapshot','/api/v1/persisted/series'].includes(new URL(u).pathname)));
 assert.equal((await fetch(new URL('/__fixture/retain',refreshable),{method:'POST'})).status,204);
 const retainedRow=()=>evaluate(`document.querySelector('.zones-panel tr[data-series="svk-se3-se4"] td')?.textContent.trim()`);
 await until(`document.querySelector('.mode-chip')?.textContent.includes('NOT LIVE')&&document.querySelector('.history-input select')?.value==='svk-se3-se4'&&document.querySelector('.zones-panel tr[data-series="svk-se3-se4"] td')?.textContent.trim()==='10'&&document.querySelector('.price-table summary')?.textContent.includes('(96)')`);
 assert.equal(new URL(await evaluate(`location.href`)).searchParams.get('at'),'2026-10-25T00:00:00.000Z');
 const countCapabilities=()=>requests.slice(refreshStart).filter(u=>new URL(u).origin===refreshable.origin&&new URL(u).pathname==='/api/v1/persisted/capabilities').length;
 const afterFirst=countCapabilities();assert.ok(afterFirst>=2,'automatic check discovers retained observations');await delay(600);assert.equal(countCapabilities(),afterFirst,'polling stops when retained bounds appear');
 const refreshButton=`[...document.querySelectorAll('button')].find(b=>b.textContent==='Refresh retained observations')`;
 // Hold the first refresh's real snapshot and series after HTTP success,
 // ignoring the aborted signal so we can deliver them after a later refresh.
 await evaluate(`(()=>{const original=window.fetch;window.__heldRefresh=[];window.__releaseRefresh=[];window.__refreshHold=true;window.fetch=async(input,init)=>{const u=new URL(String(input),location.origin);if(window.__refreshHold&&['/api/v1/persisted/snapshot','/api/v1/persisted/series'].includes(u.pathname)){const response=await original(input,{...init,signal:undefined});window.__heldRefresh.push(u.pathname);await new Promise(r=>window.__releaseRefresh.push(r));return response;}return original(input,init);};})()`);
 const initialCutoff=await evaluate(`document.querySelector('.knowledge-cutoff').dateTime`);
 await evaluate(`${refreshButton}.click()`);await until(`window.__heldRefresh.length===2`);
 const heldCutoff=await evaluate(`document.querySelector('.knowledge-cutoff').dateTime`);
 assert.notEqual(heldCutoff,initialCutoff);
 assert.equal(await evaluate(`document.querySelector('.zones-panel tr[data-series="svk-se3-se4"]')!==null`),false,'old retained values never appear under newer cutoff while loading');
 await evaluate(`window.__refreshHold=false`);
 assert.equal((await fetch(new URL('/__fixture/retain',refreshable),{method:'POST'})).status,204);
 await evaluate(`${refreshButton}.click()`);
 await until(`document.querySelector('.zones-panel tr[data-series="svk-se3-se4"] td')?.textContent.trim()==='25'&&document.querySelector('.price-table summary')?.textContent.includes('(96)')&&document.querySelector('.price-table tbody tr:last-child td')?.textContent.trim()==='25'`);
 const newCutoff=await evaluate(`document.querySelector('.knowledge-cutoff').dateTime`);assert.notEqual(newCutoff,heldCutoff);
 assert.equal(new URL(await evaluate(`location.href`)).searchParams.get('at'),'2026-10-25T00:00:00.000Z');
 assert.equal(await evaluate(`document.querySelector('.history-input select').value`),'svk-se3-se4');
 await evaluate(`window.__releaseRefresh.forEach(release=>release());window.__releaseRefresh=[]`);await delay(400);
 assert.equal(await retainedRow(),'25');assert.equal(await evaluate(`document.querySelector('.price-table tbody tr:last-child td').textContent.trim()`),'25');assert.equal(await evaluate(`document.querySelector('.knowledge-cutoff').dateTime`),newCutoff);
 await evaluate(`[...document.querySelectorAll('button')].find(b=>b.textContent==='Latest reported interval').click()`);
 await until(`document.querySelector('.zones-panel tr[data-series="svk-se3-se4"] td')?.textContent.trim()==='80'`);
 assert.equal(new URL(await evaluate(`location.href`)).searchParams.get('at'),'2026-10-25T02:00:00.000Z');
 assert.ok(!requests.slice(refreshStart).some(u=>['/api/v1/series','/api/v1/snapshot'].includes(new URL(u).pathname)),'refresh history never requests generated data');
 // A permanently empty authorized store stops at the documented hard budget,
 // remains manually refreshable and never starts a chart or synthetic mode.
 const emptyStart=requests.length;const emptyUrl=new URL(empty);emptyUrl.searchParams.set('mode','persisted');await call('Page.navigate',{url:emptyUrl.href});
 await until(`document.body?.textContent.includes('Automatic availability checks paused')`);
 const emptyCount=()=>requests.slice(emptyStart).filter(u=>new URL(u).origin===empty.origin&&new URL(u).pathname==='/api/v1/persisted/capabilities').length;
 assert.equal(emptyCount(),21);assert.equal(await evaluate(`window.__availabilityTimers`),20);
 await delay(600);assert.equal(emptyCount(),21);
 await evaluate(`${refreshButton}.click()`);await until(`document.body?.textContent.includes('Automatic availability checks paused')`);assert.equal(emptyCount(),22);
 assert.equal(await evaluate(`document.querySelector('.chart')!==null||document.querySelector('.demo-chip')!==null`),false);
 assert.ok(!requests.slice(emptyStart).some(u=>['/api/v1/persisted/series','/api/v1/persisted/snapshot','/api/v1/series','/api/v1/snapshot'].includes(new URL(u).pathname)));
 await call('Fetch.disable');
 assert.ok(requests.every(u=>{const url=new URL(u);return !/^https?:$/.test(url.protocol)||origins.has(url.origin);}), 'browser attempted a non-loopback network request');
 assert.equal(exceptions.length,0);
 } catch(error) {const log=safeBrowserLog();if(log)console.error(log);throw (!ready&&startup.signal.aborted)?startup.signal.reason:error;}
 finally {
  clearTimeout(startupTimer);
  try{ws?.close();}finally{await stopBrowser();}
 }
 console.log('PASS: history/demo separation, 5/15-minute pagination, source selection, documented gap / evidence and last-known not mapped, URL restore, mobile, absent-config and denied-catalog fallback, named-only/union products, separate parallel link lanes/signs, GB measurement end, mobile/keyboard, bounded initially empty collection refresh, retained selected time and stale cutoff protection, no external requests; test browser and profile closed.');
