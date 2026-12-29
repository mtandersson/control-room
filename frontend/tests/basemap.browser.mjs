// Optional real-browser smoke test of local-only PMTiles and fallback.
// Open a fresh isolated Chromium on the first of three local demo instances:
// configured with synthetic-context.pmtiles, unconfigured, and with invalid metadata.
// Usage: node frontend/tests/basemap.browser.mjs http://127.0.0.1:9222 http://127.0.0.1:8081 http://127.0.0.1:8082 http://127.0.0.1:8083 [--real-places]
// The optional flag expects a local reviewed Protomaps archive with a populated places layer.
import assert from 'node:assert/strict';
const [debug, good, absent, bad] = process.argv.slice(2,6).map(value => new URL(value));
const realPlaces=process.argv[6]==='--real-places';
assert.ok(debug && good && absent && bad);
for (const url of [debug, good, absent, bad]) assert.equal(url.hostname, '127.0.0.1');
const targets = await (await fetch(new URL('/json', debug))).json();
const target = targets.find(item => item.type === 'page' && new URL(item.url).origin === good.origin);
assert.ok(target);
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((resolve, reject) => { ws.addEventListener('open',resolve,{once:true}); ws.addEventListener('error',reject,{once:true}); });
let id=0;
const pending=new Map(), requests=[], responses=[], exceptions=[];
ws.addEventListener('message', event => {
  const message=JSON.parse(event.data);
  if(message.id) { pending.get(message.id)?.(message); pending.delete(message.id); }
  else if(message.method==='Network.requestWillBeSent') requests.push(message.params.request.url);
  else if(message.method==='Network.responseReceived') responses.push(message.params.response);
  else if(message.method==='Runtime.exceptionThrown') exceptions.push(message.params.exceptionDetails);
});
async function call(method, params={}) {
  const requestId=++id;
  const promise=new Promise(resolve=>pending.set(requestId,resolve));
  ws.send(JSON.stringify({id:requestId,method,params}));
  const reply=await promise; if(reply.error) throw new Error(JSON.stringify(reply.error)); return reply.result;
}
async function evaluate(expression) {
  const response=await call('Runtime.evaluate',{expression,returnByValue:true});
  if(response.exceptionDetails) throw new Error(JSON.stringify(response.exceptionDetails)); return response.result.value;
}
async function until(expression) {
  for(let n=0;n<100;n++) { if(await evaluate(expression)) return; await new Promise(resolve=>setTimeout(resolve,150)); }
  throw new Error('Timed out: '+expression);
}
async function navigate(url, status) {
  requests.length=0; responses.length=0;
  await call('Page.navigate',{url:url.href});
  await until(`document.querySelector('.context-label')?.textContent.includes(${JSON.stringify(status)}) && document.querySelector('[data-zone=SE4]')!==null`);
  await new Promise(resolve=>setTimeout(resolve,1200));
  assert.ok(requests.every(value => !/^https?:/.test(value) || new URL(value).origin===url.origin),'No external HTTP assets');
  return responses.filter(response=>new URL(response.url).pathname==='/assets/basemap.pmtiles');
}
try {
  await call('Page.enable'); await call('Network.enable'); await call('Runtime.enable');
  await call('Network.setCacheDisabled',{cacheDisabled:true});
  await call('Emulation.setDeviceMetricsOverride',{width:1440,height:1000,deviceScaleFactor:1,mobile:false});
  let ranges=await navigate(good,'LOCAL OSM CONTEXT');
  assert.ok(ranges.length>=2,'Protocol and metadata issue local range reads');
  assert.ok(ranges.every(response=>response.status===206));
  assert.ok(await evaluate(`document.querySelector('.maplibregl-ctrl-attrib').textContent.includes('OpenStreetMap')`));
  assert.ok(await evaluate(`document.querySelector('.context-credit').textContent.includes('OpenStreetMap')`));
  assert.equal(await evaluate(`document.querySelector('.context-label').textContent`),'LOCAL OSM CONTEXT');
  assert.equal(await evaluate(`document.querySelectorAll('.place-marker').length`),0,'Whole-Europe overview remains uncluttered');
  await evaluate(`[...document.querySelectorAll('.map-buttons button')].find(button=>button.textContent==='Nordics').click()`);
  await new Promise(resolve=>setTimeout(resolve,300));
  await evaluate(`document.querySelector('.maplibregl-ctrl-zoom-in').click()`);
  await new Promise(resolve=>setTimeout(resolve,1000));
  const assertPlaces=async(requirePositive=true)=>{
    assert.ok(await evaluate(`(()=>{const labels=[...document.querySelectorAll('.place-marker')],energy=[...document.querySelectorAll('.zone-marker,.flow-marker,.map-buttons,.context-label,.map-reference,.maplibregl-ctrl-top-right,.maplibregl-ctrl-attrib')];const overlap=(a,b)=>a.left<b.right&&a.right>b.left&&a.top<b.bottom&&a.bottom>b.top;return labels.every((el,i)=>el.getAttribute('aria-hidden')==='true'&&el.getAttribute('role')==='presentation'&&el.tabIndex!==0&&getComputedStyle(el).pointerEvents==='none'&&[...energy,...labels.slice(i+1)].every(other=>!overlap(el.getBoundingClientRect(),other.getBoundingClientRect())));})()`),'place names never cover energy labels or each other and never intercept keyboard/pointer input');
    const count=await evaluate(`document.querySelectorAll('.place-marker').length`);
    assert.ok(count<=14,'Place labels are bounded');
    if(realPlaces&&requirePositive)assert.ok(count>0,'Local major places rendered at closer zoom');
    if(!realPlaces)assert.equal(count,0,'Fixture without places renders no fake place names');
  };
  if(realPlaces)await until(`document.querySelectorAll('.place-marker').length>0`);
  await assertPlaces();
  // Ordinary keyboard panning still works; decorative names never take focus.
  await evaluate(`document.querySelector('.map canvas').focus({preventScroll:true})`);
  const before=await evaluate(`document.querySelector('.map canvas')===document.activeElement`);
  assert.equal(before,true);
  await call('Input.dispatchKeyEvent',{type:'rawKeyDown',key:'ArrowRight',code:'ArrowRight',windowsVirtualKeyCode:39,nativeVirtualKeyCode:39,modifiers:0});
  await call('Input.dispatchKeyEvent',{type:'keyUp',key:'ArrowRight',code:'ArrowRight',windowsVirtualKeyCode:39,nativeVirtualKeyCode:39,modifiers:0});
  await new Promise(resolve=>setTimeout(resolve,1400));
  if(realPlaces)await until(`document.querySelectorAll('.place-marker').length>0`);
  assert.equal(await evaluate(`document.querySelector('.map canvas')===document.activeElement`),true);
  await assertPlaces();
  assert.ok(requests.every(value=>!/^https?:/.test(value)||new URL(value).origin===good.origin),'No external place/glyph requests');
  await call('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:1,mobile:true});
  await new Promise(resolve=>setTimeout(resolve,300));
  assert.equal(await evaluate(`document.documentElement.scrollWidth>innerWidth`),false);
  await new Promise(resolve=>setTimeout(resolve,800));await assertPlaces(false);
  ranges=await navigate(absent,'APPROXIMATE ZONES');
  assert.equal(ranges.length,0);
  assert.ok(!await evaluate(`document.querySelector('.maplibregl-ctrl-attrib').textContent.includes('OpenStreetMap')`));
  assert.ok(!await evaluate(`document.querySelector('.context-credit')`));
  assert.equal(await evaluate(`document.querySelectorAll('.place-marker').length`),0);
  ranges=await navigate(bad,'CONTEXT UNAVAILABLE');
  assert.ok(ranges.length>=1);
  assert.ok(!await evaluate(`document.querySelector('.maplibregl-ctrl-attrib').textContent.includes('OpenStreetMap')`));
  assert.ok(!await evaluate(`document.querySelector('.context-credit')`));
  assert.equal(await evaluate(`document.querySelectorAll('.place-marker').length`),0);
  assert.equal(exceptions.length,0);
  console.log('PASS: local-only 206 context, visible attribution, 390/1440 layout, absent/corrupt fallback, existing zone and flow markers.');
} finally { ws.close(); }
