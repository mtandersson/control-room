// Optional Chromium test against a loopback opted-in server containing the
// invented UI fixture for all pilot sources, plus an unconfigured demo server.
// This must never be run against real provider data or a deployed instance.
// Usage: node frontend/tests/history.browser.mjs http://127.0.0.1:9222 http://127.0.0.1:8081 http://127.0.0.1:8082
import assert from 'node:assert/strict';
const [debug, configured, unconfigured] = process.argv.slice(2).map(value=>new URL(value));
assert.ok(debug&&configured&&unconfigured);
for(const url of [debug,configured,unconfigured]) assert.equal(url.hostname,'127.0.0.1');
const targets=await(await fetch(new URL('/json',debug))).json();
const target=targets.find(item=>item.type==='page' && new URL(item.url).origin===configured.origin);
assert.ok(target);
const ws=new WebSocket(target.webSocketDebuggerUrl);await new Promise((resolve,reject)=>{ws.addEventListener('open',resolve,{once:true});ws.addEventListener('error',reject,{once:true});});
let id=0;const pending=new Map(),requests=[],exceptions=[];
let emptyCapability=false;
ws.addEventListener('message',e=>{const x=JSON.parse(e.data);if(x.id){pending.get(x.id)?.(x);pending.delete(x.id);}else if(x.method==='Network.requestWillBeSent') requests.push(x.params.request.url);else if(x.method==='Runtime.exceptionThrown') exceptions.push(x.params.exceptionDetails);else if(x.method==='Fetch.requestPaused'&&emptyCapability) void call('Fetch.fulfillRequest',{requestId:x.params.requestId,responseCode:200,responseHeaders:[{name:'Content-Type',value:'application/json'}],body:Buffer.from(JSON.stringify({mode:'persisted',as_of:'2026-12-29T12:00:00Z',series:[]})).toString('base64')});});
async function call(method,params={}){const mid=++id;const p=new Promise(r=>pending.set(mid,r));ws.send(JSON.stringify({id:mid,method,params}));const reply=await p;if(reply.error)throw new Error(JSON.stringify(reply.error));return reply.result;}
async function evaluate(expression){const r=await call('Runtime.evaluate',{expression,returnByValue:true});if(r.exceptionDetails)throw new Error(JSON.stringify(r.exceptionDetails));return r.result.value;}
async function until(expression){for(let i=0;i<100;i++){if(await evaluate(expression))return;await new Promise(r=>setTimeout(r,150));}throw new Error('Timed out: '+expression);}
try {
 await call('Page.enable');await call('Runtime.enable');await call('Network.enable');
 await call('Emulation.setDeviceMetricsOverride',{width:1440,height:1000,deviceScaleFactor:1,mobile:false});
 await call('Page.navigate',{url:configured.href});
 await until(`document.querySelector('.demo-chip')!==null && document.querySelector('[data-zone=SE4]')!==null && [...document.querySelectorAll('button')].some(b=>b.textContent==='Historical observations')`);
 requests.length=0;await evaluate(`[...document.querySelectorAll('button')].find(b=>b.textContent==='Historical observations').click()`);
 await until(`document.querySelector('.mode-chip')?.textContent.includes('NOT LIVE') && document.querySelector('.chart svg')!==null && document.querySelectorAll('.flow-marker').length>0 && document.querySelector('.price-table summary')?.textContent.includes('288')`);
 assert.equal(await evaluate(`document.querySelector('.demo-chip')!==null`),false);
 // One date, one start and end clock, explicit offset; no repeated clock in the as-of label.
 assert.match(await evaluate(`document.querySelector('.time-card strong').textContent`),/^\d{1,2} [A-Z][a-z]{2} \d{4}$/);
 assert.match(await evaluate(`document.querySelector('.time-card span').textContent`),/^\d{2}:\d{2} GMT[+-]\d – \d{2}:\d{2} GMT[+-]\d$/);
 const asOfLabel=await evaluate(`[...document.querySelectorAll('.time-card small')].at(-1).textContent`);
 assert.equal(asOfLabel.match(/\d{2}:\d{2}/g)?.length,1);

 assert.ok(await evaluate(`document.querySelector('.metrics').textContent.includes('No authorized price series in this view')`));
 assert.ok(requests.filter(u=>new URL(u).pathname==='/api/v1/persisted/series').length>=2,'288 native intervals require two pages');
 assert.ok(!requests.some(u=>new URL(u).pathname==='/api/v1/series'),'no synthetic history request in persisted mode');
 await evaluate(`(()=>{const el=document.querySelector('.history-input select');el.value='svk-se3-se4';el.dispatchEvent(new Event('change',{bubbles:true}));})()`);
 await until(`document.querySelector('.inspector h2')?.textContent.includes('SE3') && document.querySelectorAll('.flow-marker').length===2 && document.querySelector('.price-table summary')?.textContent.includes('96')`);
 await evaluate(`(()=>{const el=document.querySelector('input[type=datetime-local]');el.value='2026-12-28T00:15';el.dispatchEvent(new Event('change',{bubbles:true}));})()`);
 await until(`document.querySelector('#observations-title')!==null && document.querySelector('.zones-panel table')?.textContent.includes('not used on map') && [...document.querySelectorAll('.flow-label')].every(x=>x.textContent==='No data')`);

 const oldRequestCount=requests.length;
 await evaluate(`(()=>{const el=document.querySelector('input[type=datetime-local]');el.value='1970-01-01T00:00';el.dispatchEvent(new Event('change',{bubbles:true}));})()`);
 await until(`document.querySelector('[aria-label="Previous native interval"]').disabled && document.querySelector('.price-table summary')?.textContent.includes('(1)')`);
 const epochRequests=requests.slice(oldRequestCount).map(u=>new URL(u)).filter(u=>u.pathname==='/api/v1/persisted/series');
 assert.equal(epochRequests.length,1);assert.equal(epochRequests[0].searchParams.get('from'),'1970-01-01T00:00:00.000Z');
 await evaluate(`(()=>{const el=document.querySelector('input[type=datetime-local]');el.value='2026-12-28T00:15';el.dispatchEvent(new Event('change',{bubbles:true}));})()`);
 await until(`!document.querySelector('[aria-label="Previous native interval"]').disabled && document.querySelector('.price-table summary')?.textContent.includes('96')`);
 const href=await evaluate(`location.href`);assert.ok(new URL(href).searchParams.get('mode')==='persisted');
 await call('Page.navigate',{url:href});await until(`document.querySelector('.mode-chip')?.textContent.includes('NOT LIVE') && document.querySelector('.history-input select')?.value==='svk-se3-se4'`);
 await call('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:1,mobile:true});await new Promise(r=>setTimeout(r,350));
 assert.equal(await evaluate(`document.documentElement.scrollWidth>innerWidth`),false);
 await evaluate(`[...document.querySelectorAll('button')].find(b=>b.textContent==='Synthetic demo').click()`);await until(`document.querySelector('.demo-chip')!==null && document.querySelector('[data-zone=SE4]')!==null`);
 assert.ok(!new URL(await evaluate(`location.href`)).searchParams.has('mode'));
 const unavailable=new URL(unconfigured);unavailable.searchParams.set('mode','persisted');await call('Page.navigate',{url:unavailable.href});await until(`document.querySelector('[role=alert]')?.textContent.includes('No synthetic data has been substituted')`);
 const absentMessage=await evaluate(`document.querySelector('[role=alert]').textContent`);
 assert.equal(await evaluate(`document.querySelector('.demo-chip')!==null`),false);assert.equal(await evaluate(`document.querySelector('.chart')!==null`),false);
 await evaluate(`[...document.querySelectorAll('button')].find(b=>b.textContent==='Open synthetic demo').click()`);await until(`document.querySelector('.demo-chip')!==null`);
 assert.ok(!await evaluate(`[...document.querySelectorAll('button')].some(b=>b.textContent==='Historical observations')`));
 emptyCapability=true;await call('Fetch.enable',{patterns:[{urlPattern:'*/api/v1/persisted/capabilities*',requestStage:'Request'}]});
 const denied=new URL(configured);denied.searchParams.set('mode','persisted');await call('Page.navigate',{url:denied.href});await until(`document.querySelector('[role=alert]')?.textContent.includes('No synthetic data has been substituted')`);
 assert.equal(await evaluate(`document.querySelector('[role=alert]').textContent`),absentMessage,'empty authorized catalog must be indistinguishable from unavailable route');
 await evaluate(`[...document.querySelectorAll('button')].find(b=>b.textContent==='Open synthetic demo').click()`);await until(`document.querySelector('.demo-chip')!==null`);
 assert.ok(!await evaluate(`[...document.querySelectorAll('button')].some(b=>b.textContent==='Historical observations')`));
 await call('Fetch.disable');emptyCapability=false;
 assert.equal(exceptions.length,0);
 console.log('PASS: history/demo separation, 5/15-minute pagination, source selection, last-known not mapped, URL restore, mobile, absent-config and empty-authorized-catalog fallback.');
} finally { ws.close(); }
