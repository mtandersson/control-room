// Run against an isolated synthetic loopback Chromium and app. Pass --no-webgl to force unavailable WebGL before application initialization.
import assert from 'node:assert/strict';
const [debug,app]=process.argv.slice(2,4).map(s=>new URL(s));const noGl=process.argv.includes('--no-webgl');
for(const u of [debug,app])assert.equal(u.hostname,'127.0.0.1');
const target=(await(await fetch(new URL('/json',debug))).json()).find(x=>x.type==='page' && new URL(x.url).origin===app.origin);assert(target);
const ws=new WebSocket(target.webSocketDebuggerUrl);await new Promise((resolve,reject)=>{ws.addEventListener('open',resolve,{once:true});ws.addEventListener('error',reject,{once:true});});
let id=0;const pending=new Map(),requests=[],exceptions=[];
ws.addEventListener('message',e=>{const x=JSON.parse(e.data);if(x.id){pending.get(x.id)?.(x);pending.delete(x.id);}else if(x.method==='Network.requestWillBeSent')requests.push(x.params.request.url);else if(x.method==='Runtime.exceptionThrown')exceptions.push(x.params.exceptionDetails);});
async function call(method,params={}){const mid=++id;const p=new Promise(r=>pending.set(mid,r));ws.send(JSON.stringify({id:mid,method,params}));const reply=await p;if(reply.error)throw new Error(JSON.stringify(reply.error));return reply.result;}
async function evaluate(expression){const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw new Error('Runtime failure: '+expression);return r.result.value;}
const delay=ms=>new Promise(r=>setTimeout(r,ms));
async function until(expression){for(let i=0;i<100;i++){if(await evaluate(expression))return;await delay(150);}throw new Error('Timed out: '+expression);}
const ready=`document.querySelector('.demo-chip')?.textContent==='DEMO · SYNTHETIC DATA' && document.querySelector('.price-table summary')?.textContent.includes('192') && document.querySelector('#zones-title').closest('section').querySelectorAll('tbody tr').length===53`;
async function key(key,code,modifiers=0){await call('Input.dispatchKeyEvent',{type:'keyDown',key,code:code,windowsVirtualKeyCode:code==='KeyC'?67:13,nativeVirtualKeyCode:code==='KeyC'?67:13,...(code==='Enter'?{text:'\r',unmodifiedText:'\r'}:{}),modifiers});await call('Input.dispatchKeyEvent',{type:'keyUp',key,code,windowsVirtualKeyCode:code==='KeyC'?67:13,modifiers});}
try{
 await call('Page.enable');await call('Runtime.enable');await call('Network.enable');await call('Emulation.setEmulatedMedia',{features:[{name:'prefers-reduced-motion',value:'reduce'}]});
 if(noGl)await call('Page.addScriptToEvaluateOnNewDocument',{source:`(()=>{const original=HTMLCanvasElement.prototype.getContext;HTMLCanvasElement.prototype.getContext=function(type,...args){if(['webgl','webgl2','experimental-webgl'].includes(type))return null;return original.call(this,type,...args);};})()`});
 await call('Emulation.setDeviceMetricsOverride',{width:1440,height:1080,deviceScaleFactor:1,mobile:false});await call('Page.navigate',{url:app.href});await until(ready);
 assert.equal(await evaluate(`matchMedia('(prefers-reduced-motion: reduce)').matches`),true);
 assert.ok(await evaluate(`(()=>{const s=getComputedStyle(document.querySelector('.mode-chip'));return s.animationName==='none'&&s.transitionDuration==='0s';})()`));
 if(noGl){await until(`document.querySelector('.map-fallback')?.textContent.includes('Map unavailable')`);assert.equal(await evaluate(`document.querySelector('#all-flows-title').closest('section').querySelectorAll('tbody tr').length`),102);assert.ok(await evaluate(`document.querySelector('.chart svg')!==null`));}
 else {await until(`document.querySelector('[data-zone=SE4]')!==null`);}
 // Keyboard focus plus native button activation from the actual zone text table.
 await evaluate(`(()=>{const b=[...document.querySelector('#zones-title').closest('section').querySelectorAll('button')].find(e=>e.textContent.startsWith('FR '));if(!b)throw Error('Missing FR row');b.focus();})()`);
 assert.ok(await evaluate(`document.activeElement?.textContent.startsWith('FR ')`));await key('Enter','Enter');await until(`document.querySelector('#zone-select').value==='FR' && !document.body.textContent.includes('Previous chart') && document.querySelector('.price-table summary')?.textContent.includes('192')`);
 const selected=await evaluate(`(()=>{const r=document.createRange(),e=document.querySelector('#zones-title').closest('section').querySelector('tbody tr td');r.selectNodeContents(e);const sel=getSelection();sel.removeAllRanges();sel.addRange(r);return [sel.toString(),e.textContent,getComputedStyle(e).userSelect];})()`);
 assert.equal(selected[0],selected[1]);assert.notEqual(selected[2],'none');assert.ok(/\d/.test(selected[0]));
 await call('Browser.grantPermissions',{origin:app.origin,permissions:['clipboardReadWrite','clipboardSanitizedWrite']});await key('c','KeyC',2);
 assert.equal(await evaluate(`navigator.clipboard.readText()`),selected[0]);
 if(!noGl){
  // Hold a real older synthetic fetch response after it resolves, deliberately
  // ignoring its aborted signal to exercise the UI's generation guard.
  const first='2026-01-15T11:45:00.000Z',second='2026-01-15T11:30:00.000Z';
  await evaluate(`(()=>{const original=window.fetch;window.__held=false;window.__released=false;window.fetch=async (input,init)=>{const u=new URL(String(input),location.origin);if(u.pathname==='/api/v1/snapshot'&&u.searchParams.get('at')==='${first}'){const response=await original(input,{...init,signal:undefined});window.__held=true;await new Promise(r=>window.__release=r);window.__released=true;return response;}return original(input,init);};})()`);
  await evaluate(`document.querySelector('button[aria-label="Previous 15 minutes"]').click()`);await until(`window.__held===true`);
  await evaluate(`document.querySelector('button[aria-label="Previous 15 minutes"]').click()`);await until(`document.querySelector('.time-actions time').dateTime==='${second}' && document.querySelector('#zones-title').closest('section').querySelectorAll('tbody tr').length===53 && !document.body.textContent.includes('Loading selected interval')`);
  const readings=await evaluate(`document.querySelector('#zones-title').closest('section').querySelector('tbody').textContent`);
  await evaluate(`window.__release()`);await until(`window.__released`);await delay(500);
  assert.equal(await evaluate(`document.querySelector('#zones-title').closest('section').querySelector('tbody').textContent`),readings);
  const url=await evaluate(`location.href`);assert.equal(new URL(url).searchParams.get('zone'),'FR');assert.equal(new URL(url).searchParams.get('at'),second);
  await evaluate(`document.querySelector('.time-actions button').click()`);await until(`document.querySelector('.time-actions button').textContent==='Copied'`);assert.equal(await evaluate(`navigator.clipboard.readText()`),url);
  await call('Page.navigate',{url});await until(`document.querySelector('#zone-select')?.value==='FR' && document.querySelector('.time-actions time').dateTime==='${second}' && document.querySelector('#zones-title').closest('section').querySelectorAll('tbody tr').length===53 && !document.body.textContent.includes('Loading selected interval')`);
  assert.equal(await evaluate(`document.querySelector('#zones-title').closest('section').querySelector('tbody').textContent`),readings);
 }
 // Every physical pair is keyboard-selectable even without WebGL. Use the
 // same published synthetic API series and inspect its explicit signed units.
 await evaluate(`document.querySelector('#all-flows-title').closest('details').open=true;document.querySelector('#all-flows-title').closest('section').querySelector('[data-flow-choice=SE3-SE4]').focus()`);
 await key('Enter','Enter');
 await until(`document.querySelector('.inspector h2')?.textContent.includes('SE3 ↔ SE4 · synthetic flow')&&document.querySelector('.price-table summary')?.textContent.includes('Signed flow values · selectable table (192)')`);
 assert.equal(await evaluate(`new URL(location.href).searchParams.get('border')`),'SE3-SE4');
 assert.ok(await evaluate(`document.querySelector('.price-table thead').textContent.includes('Signed MW')&&document.querySelector('.inspector').textContent.includes('signed positive SE3 → SE4')`));
 assert.ok(requests.some(u=>new URL(u).searchParams.get('series_id')==='flow:SE3-SE4'));
 const flowHref=await evaluate(`location.href`);await call('Page.navigate',{url:flowHref});
 await until(`document.querySelector('.inspector h2')?.textContent.includes('SE3 ↔ SE4 · synthetic flow')&&document.querySelector('.price-table summary')?.textContent.includes('(192)')`);
 if(!noGl){
  // Use native pointer input, not a synthetic event on the map component.
  await evaluate(`[...document.querySelectorAll('.map-buttons button')].find(b=>b.textContent==='Nordics').click();window.scrollTo(0,0)`);
  await until(`document.querySelector('.flow-marker[data-border=SE3-SE4]')!==null`);
  const marker=await evaluate(`(()=>{const e=[...document.querySelectorAll('.flow-marker[data-border]')].find(el=>el.dataset.border!=='SE3-SE4');if(!e)return null;const r=e.getBoundingClientRect();return {id:e.dataset.border,x:r.x+r.width/2,y:r.y+r.height/2};})()`);
  assert.ok(marker,'another visible physical link marker can be selected');
  await call('Input.dispatchMouseEvent',{type:'mousePressed',x:marker.x,y:marker.y,button:'left',clickCount:1});
  await call('Input.dispatchMouseEvent',{type:'mouseReleased',x:marker.x,y:marker.y,button:'left',clickCount:1});
  await until(`new URL(location.href).searchParams.get('border')===${JSON.stringify(marker.id)}&&document.querySelector('.price-table summary')?.textContent==='Signed flow values · selectable table (192)'`);
  assert.ok(requests.some(u=>new URL(u).searchParams.get('series_id')==='flow:'+marker.id));
  // Switch back to a zone price with no cross-unit substitution.
  await evaluate(`[...document.querySelectorAll('.inspector button')].find(b=>b.textContent==='Zone price').click()`);
  await until(`!new URL(location.href).searchParams.has('border')&&document.querySelector('.price-table summary')?.textContent==='Price values · selectable table (192)'`);
  assert.ok(await evaluate(`document.querySelector('.price-table thead').textContent.includes('EUR/MWh')`));
  // Schematic boundary indicator hit target, not its DOM label. The
  // label is top-anchored 24 px below the compact geographic indicator.
  // Decluttering can legitimately hide any particular unselected label;
  // use the actual visible boundary markers, not zone-center geometry.
  await evaluate(`(()=>{const z=document.querySelector('#zone-select');z.value='SE4';z.dispatchEvent(new Event('change',{bubbles:true}));[...document.querySelectorAll('.map-buttons button')].find(b=>b.textContent==='Nordics').click();window.scrollTo(0,0);})()`);
  await until(`document.querySelector('.flow-marker[data-placement=boundary]')!==null`);
  async function pickBoundary(){
   const targets=await evaluate(`(()=>{const active=new URL(location.href).searchParams.get('border');return [...document.querySelectorAll('.flow-marker[data-placement=boundary]')].filter(e=>e.dataset.border!==active).map(e=>{const r=e.getBoundingClientRect(),x=r.x+r.width/2,y=r.y-24;return {id:e.dataset.border,points:[[x,y],[x-3,y],[x+3,y],[x,y-3],[x,y+3]].filter(([x,y])=>document.elementFromPoint(x,y)?.tagName==='CANVAS')};}).filter(t=>t.points.length);})()`);
   assert.ok(targets.length>0,'uncovered boundary indicator point exists');
   for(const target of targets)for(const [x,y] of target.points){
    await call('Input.dispatchMouseEvent',{type:'mousePressed',x,y,button:'left',clickCount:1});await call('Input.dispatchMouseEvent',{type:'mouseReleased',x,y,button:'left',clickCount:1});await delay(200);
    if(await evaluate(`new URL(location.href).searchParams.get('border')===${JSON.stringify(target.id)}`))return target.id;
   }
   assert.fail('native pointer on a unique short boundary indicator must select its exact pair');
  }
  const firstBoundary=await pickBoundary();
  await until(`document.querySelector('.price-table summary')?.textContent==='Signed flow values · selectable table (192)'`);
  // Zoom and exercise another compact boundary indicator at the new camera.
  // A selected tag may relocate but the geographic anchor does not.
  await evaluate(`document.querySelector('.maplibregl-ctrl-zoom-in').click()`);await delay(800);
  await until(`[...document.querySelectorAll('.flow-marker[data-placement=boundary]')].some(e=>e.dataset.border!==${JSON.stringify(firstBoundary)})`);
  const secondBoundary=await pickBoundary();assert.notEqual(firstBoundary,secondBoundary);
  await evaluate(`document.querySelector('#all-flows-title').closest('details').open=true;document.querySelector('#all-flows-title').closest('section').querySelector('[data-flow-choice=SE3-SE4]').click()`);
  await until(`new URL(location.href).searchParams.get('border')==='SE3-SE4' && document.querySelector('.price-table summary')?.textContent==='Signed flow values · selectable table (192)'`);
  await evaluate(`(()=>{const original=window.fetch;window.__heldFlow=false;window.__releasedFlow=false;window.fetch=async (input,init)=>{const u=new URL(String(input),location.origin);if(u.pathname==='/api/v1/series'&&u.searchParams.get('series_id')==='flow:DK2-SE4'){const response=await original(input,{...init,signal:undefined});window.__heldFlow=true;await new Promise(r=>window.__releaseFlow=r);window.__releasedFlow=true;return response;}return original(input,init);};})()`);
  await evaluate(`document.querySelector('#all-flows-title').closest('details').open=true;document.querySelector('#all-flows-title').closest('section').querySelector('[data-flow-choice=DK2-SE4]').click()`);await until(`window.__heldFlow===true`);
  await evaluate(`document.querySelector('#all-flows-title').closest('section').querySelector('[data-flow-choice=SE3-SE4]').click()`);
  await until(`new URL(location.href).searchParams.get('border')==='SE3-SE4' && document.querySelector('.price-table summary')?.textContent==='Signed flow values · selectable table (192)'`);
  const flowRows=await evaluate(`document.querySelector('.price-table tbody').textContent`);
  await evaluate(`window.__releaseFlow()`);await until(`window.__releasedFlow`);await delay(400);
  assert.equal(await evaluate(`document.querySelector('.price-table tbody').textContent`),flowRows,'late previous border response never overwrites active pair');


 }
 await call('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:1,mobile:true});await delay(500);assert.equal(await evaluate(`document.documentElement.scrollWidth>innerWidth`),false);
 assert.equal(exceptions.length,0);assert.ok(requests.every(u=>!/^https?:/.test(u)||new URL(u).origin===app.origin));
 console.log('PASS physical flow inspector selection and replay; '+(noGl?'WebGL disabled,':'late response cannot override newer replay, UTC copied link roundtrip,')+' actual keyboard selection, clipboard numeric text, reduced motion CSS and responsive desktop/mobile.');
}finally{ws.close();}
