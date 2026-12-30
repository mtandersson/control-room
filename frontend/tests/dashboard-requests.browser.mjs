// Optional Chromium request-count regression for the synthetic dashboard.
// Open the test app in an isolated loopback Chromium with remote debugging.
// Usage: node frontend/tests/dashboard-requests.browser.mjs http://127.0.0.1:9222 http://127.0.0.1:8080 [--baseline]
import assert from 'node:assert/strict';
const debug=new URL(process.argv[2]??'http://127.0.0.1:9222');
const app=new URL(process.argv[3]??'http://127.0.0.1:8080');
const baseline=process.argv.includes('--baseline');
for(const url of [debug,app]) assert.equal(url.hostname,'127.0.0.1');
const targets=await(await fetch(new URL('/json',debug))).json();
const target=targets.find(item=>item.type==='page' && new URL(item.url).origin===app.origin);
assert.ok(target);
const ws=new WebSocket(target.webSocketDebuggerUrl);await new Promise((resolve,reject)=>{ws.addEventListener('open',resolve,{once:true});ws.addEventListener('error',reject,{once:true});});
let id=0;const pending=new Map(),requests=[],paused=[],exceptions=[];
ws.addEventListener('message',e=>{const x=JSON.parse(e.data);if(x.id){pending.get(x.id)?.(x);pending.delete(x.id);}else if(x.method==='Network.requestWillBeSent') requests.push(x.params.request.url);else if(x.method==='Fetch.requestPaused') paused.push(x.params.requestId);else if(x.method==='Runtime.exceptionThrown') exceptions.push(x.params.exceptionDetails);});
async function call(method,params={}){const mid=++id;const p=new Promise(r=>pending.set(mid,r));ws.send(JSON.stringify({id:mid,method,params}));const reply=await p;if(reply.error)throw new Error(JSON.stringify(reply.error));return reply.result;}
async function evaluate(expression){const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw new Error(JSON.stringify(r.exceptionDetails));return r.result.value;}
async function until(expression){for(let i=0;i<100;i++){if(await evaluate(expression))return;await new Promise(r=>setTimeout(r,150));}throw new Error('Timed out: '+expression);}
const count=path=>requests.filter(url=>new URL(url).pathname===path).length;
try {
 await call('Page.enable');await call('Runtime.enable');await call('Network.enable');
 await call('Network.setCacheDisabled',{cacheDisabled:true});
 await call('Emulation.setDeviceMetricsOverride',{width:1440,height:1000,deviceScaleFactor:1,mobile:false});
 await call('Page.navigate',{url:app.href});
 await until(`document.querySelector('.price-table summary')?.textContent.includes('192') && document.querySelector('[data-zone=SE4]')!==null && document.querySelector('.chart svg')!==null`);
 const startup={snapshot:count('/api/v1/snapshot'),series:count('/api/v1/series')};
 const originalChart=await evaluate(`document.querySelector('.chart svg').outerHTML`);
 const originalTime=await evaluate(`Number(document.querySelector('input[type=range]').value)`);
 requests.length=0;
 const elapsed=await evaluate(`(async()=>{const input=document.querySelector('input[type=range]');const value=Number(input.value);const start=performance.now();for(let i=1;i<=24;i++){input.value=String(value-i*900000);input.dispatchEvent(new Event('input',{bubbles:true}));await new Promise(r=>setTimeout(r,20));}return performance.now()-start;})()`);
 await until(`document.querySelector('[data-zone=SE4]')!==null && !document.body.textContent.includes('Loading selected interval') && !document.body.textContent.includes('Loading price series')`);
 await new Promise(r=>setTimeout(r,250));
 const scrub={snapshot:count('/api/v1/snapshot'),series:count('/api/v1/series'),elapsedMs:Math.round(elapsed)};
 console.log(JSON.stringify({baseline,startup,scrub}));
 if(!baseline){
  assert.deepEqual(startup,{snapshot:1,series:1});
  assert.equal(scrub.snapshot,1,'24 rapid changes should request only the final snapshot');
  assert.equal(scrub.series,0,'same local day should never refetch the chart');
  const finalRequest=requests.find(url=>new URL(url).pathname==='/api/v1/snapshot');
  assert.equal(Date.parse(new URL(finalRequest).searchParams.get('at')),originalTime-24*900000);
  assert.equal(await evaluate(`document.querySelector('.chart svg').outerHTML`),originalChart,'the same-day price SVG does not rebuild');
  await call('Fetch.enable',{patterns:[{urlPattern:'*/api/v1/series?*',requestStage:'Request'}]});
  await evaluate(`document.querySelector('.range-buttons button:last-child').click()`);
  await until(`document.body.textContent.includes('Previous chart') && document.querySelector('.price-table summary')?.textContent.includes('192') && document.querySelector('.chart svg')!==null`);
  // The label shows before the browser reports the held request. Wait for the
  // report, then long enough for a second request to appear.
  for(let i=0;i<100&&paused.length===0;i++)await new Promise(r=>setTimeout(r,50));
  await new Promise(r=>setTimeout(r,250));
  assert.equal(paused.length,1,'new range requests once');
  await call('Fetch.continueRequest',{requestId:paused.shift()});
  await call('Fetch.disable');
  await until(`!document.body.textContent.includes('Previous chart') && document.querySelector('.price-table summary')?.textContent.includes('576')`);
  assert.equal(exceptions.length,0);
  console.log('PASS: stable day key, debounced snapshots, retained labeled chart while new range loads.');
 }
} finally { ws.close(); }
