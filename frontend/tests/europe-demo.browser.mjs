// Optional real-browser smoke of the 53-zone synthetic demo on loopback.
// Usage: node frontend/tests/europe-demo.browser.mjs http://127.0.0.1:9222 http://127.0.0.1:8080 [screenshot.png]
import assert from 'node:assert/strict';
import {writeFile} from 'node:fs/promises';
const debug=new URL(process.argv[2]??'http://127.0.0.1:9222');
const app=new URL(process.argv[3]??'http://127.0.0.1:8080');
for(const url of [debug,app])assert.equal(url.hostname,'127.0.0.1');
const targets=await(await fetch(new URL('/json',debug))).json();const target=targets.find(item=>item.type==='page'&&new URL(item.url).origin===app.origin);assert.ok(target);
const ws=new WebSocket(target.webSocketDebuggerUrl);await new Promise((resolve,reject)=>{ws.addEventListener('open',resolve,{once:true});ws.addEventListener('error',reject,{once:true});});
let id=0;const pending=new Map(),requests=[],exceptions=[];
ws.addEventListener('message',e=>{const x=JSON.parse(e.data);if(x.id){pending.get(x.id)?.(x);pending.delete(x.id);}else if(x.method==='Network.requestWillBeSent')requests.push(x.params.request.url);else if(x.method==='Runtime.exceptionThrown')exceptions.push(x.params.exceptionDetails);});
async function call(method,params={}){const mid=++id;const p=new Promise(r=>pending.set(mid,r));ws.send(JSON.stringify({id:mid,method,params}));const reply=await p;if(reply.error)throw new Error(JSON.stringify(reply.error));return reply.result;}
async function evaluate(expression){const r=await call('Runtime.evaluate',{expression,returnByValue:true});if(r.exceptionDetails)throw new Error(JSON.stringify(r.exceptionDetails));return r.result.value;}
async function until(expression){for(let i=0;i<100;i++){if(await evaluate(expression))return;await new Promise(r=>setTimeout(r,150));}throw new Error('Timed out: '+expression);}
async function select(id){await evaluate(`(()=>{const el=document.querySelector('#zone-select');el.value=${JSON.stringify(id)};el.dispatchEvent(new Event('change',{bubbles:true}));})()`);}
try {
 await call('Page.enable');await call('Runtime.enable');await call('Network.enable');
 await call('Emulation.setDeviceMetricsOverride',{width:1680,height:1360,deviceScaleFactor:1,mobile:false});await call('Page.navigate',{url:app.href});
 await until(`document.querySelector('[data-zone=SE4]')!==null && document.querySelectorAll('#zones-title').length===1 && document.querySelector('.price-table summary')?.textContent.includes('192') && document.querySelectorAll('.zones-panel table tbody tr').length>=208`);
 const overview=await evaluate(`({zones:document.querySelector('#zones-title').closest('section').querySelectorAll('tbody tr').length,flows:document.querySelector('#all-flows-title').closest('section').querySelectorAll('tbody tr').length,zoneLabels:document.querySelectorAll('.zone-marker').length,flowLabels:document.querySelectorAll('.flow-marker').length,priceOptions:document.querySelector('#zone-select optgroup').querySelectorAll('option').length})`);

 assert.equal(await evaluate(`Date.parse(document.querySelector('.time-actions time').dateTime)`),Date.parse('2026-01-15T12:00:00Z'));
 assert.ok(await evaluate(`document.querySelector('.main-panel .section-header p.notice').textContent.includes('15 Jan 2026 · 13:00 GMT+1 – 13:15 GMT+1')`));
 assert.equal(overview.zones,53);assert.equal(overview.flows,102);assert.equal(overview.priceOptions,50);assert.ok(overview.zoneLabels>0&&overview.zoneLabels<=8);assert.ok(overview.flowLabels<=5);
 await new Promise(r=>setTimeout(r,500));
 if(process.argv[4]){const screenshot=await call('Page.captureScreenshot',{format:'png'});await writeFile(process.argv[4],Buffer.from(screenshot.data,'base64'));}
 console.log('Europe overview',overview);
 // Regression: North Sea and Viking area relationships must exist in the
 // default complete table and GB's exact adjacent flow inspector.
 for(const id of ['GB-NO_2','DK_1-GB'])assert.ok(await evaluate(`document.querySelector('#all-flows-title').closest('section').querySelector('[data-flow-choice=${id}]')!==null`));
 await select('GB');await until(`document.querySelector('.inspector h2')?.textContent.includes('GB · day-ahead')&&document.querySelector('.border-table tbody').querySelectorAll('tr').length===6`);
 for(const id of ['GB-NO_2','DK_1-GB'])assert.ok(await evaluate(`document.querySelector('.border-table [data-flow-choice=${id}]')!==null`));
 await evaluate(`document.querySelector('.border-table [data-flow-choice=GB-NO_2]').click()`);
 await until(`document.querySelector('.inspector h2')?.textContent.includes('GB ↔ NO_2 · synthetic flow')&&document.querySelector('.price-table summary')?.textContent==='Signed flow values · selectable table (192)'&&document.querySelector('.flow-marker[data-border=GB-NO_2]')?.getAttribute('aria-pressed')==='true'`);
 assert.ok(await evaluate(`document.querySelector('.chart-head strong').textContent==='625'`));
 assert.ok(requests.some(value=>new URL(value).searchParams.get('series_id')==='flow:GB-NO_2'));
 await evaluate(`[...document.querySelectorAll('.inspector button')].find(b=>b.textContent==='Zone price').click()`);
 await until(`document.querySelector('#zone-select')?.value==='GB'`);
 await select('FR');await until(`document.querySelector('.inspector h2')?.textContent.includes('FR · day-ahead') && document.querySelector('[data-zone=FR]')!==null && !document.body.textContent.includes('Previous chart') && document.querySelector('.price-table summary')?.textContent.includes('192')`);
 const url=await evaluate(`location.href`);assert.equal(new URL(url).searchParams.get('zone'),'FR');
 await call('Page.navigate',{url});await until(`document.querySelector('#zone-select')?.value==='FR' && document.querySelector('[data-zone=FR]')!==null`);
 assert.ok(requests.every(value=>!/^https?:/.test(value)||new URL(value).origin===app.origin),'no external requests before CY selection');
 requests.length=0;await select('CY');await until(`document.querySelector('.inspector h2')?.textContent.includes('CY · no demo price') && document.querySelector('.price-table summary')?.textContent.includes('(0)')`);
 assert.ok(!requests.some(value=>new URL(value).searchParams.get('series_id')==='price:CY'));
 assert.ok(await evaluate(`document.body.textContent.includes('No demo price series for this zone')`));
 await call('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:1,mobile:true});await new Promise(r=>setTimeout(r,500));
 assert.equal(await evaluate(`document.documentElement.scrollWidth>innerWidth`),false);
 assert.ok(await evaluate(`document.querySelectorAll('.zone-marker').length<=8`));
 await select('SE4');await until(`document.querySelector('[data-zone=SE4]')!==null && document.querySelector('.price-table summary')?.textContent.includes('192')`);
 await evaluate(`[...document.querySelectorAll('.map-buttons button')].find(x=>x.textContent==='Nordics').click()`);await new Promise(r=>setTimeout(r,500));
 assert.ok(await evaluate(`document.querySelectorAll('.zone-marker').length<=18 && document.querySelectorAll('.flow-marker').length<=12`));
 assert.equal(exceptions.length,0);assert.ok(requests.every(value=>!/^https?:/.test(value)||new URL(value).origin===app.origin));
 console.log('PASS: all-zone selection, no-market fallback, URL restoration, label budgets, mobile and no external HTTP requests.');
} finally { ws.close(); }
