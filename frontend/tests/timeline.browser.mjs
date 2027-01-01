// Actual map time scrubber, including native range events, in a disposable
// Chromium. All historical frames are invented and external requests blocked.
import assert from 'node:assert/strict';
const [debug, app] = process.argv.slice(2).map(s => new URL(s));
for (const url of [debug, app]) assert.equal(url.hostname, '127.0.0.1');
const target = (await (await fetch(new URL('/json', debug))).json()).find(p => p.type === 'page');
assert.ok(target);
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((ok, fail) => { ws.addEventListener('open', ok, {once:true}); ws.addEventListener('error', fail, {once:true}); });
let id = 0;
let pauseHistory = null;
const replies = new Map(), historical = [], timelineProduction = [], foreign = [], exceptions = [];
async function call(method, params = {}) {
  const key = ++id;
  const promise = new Promise((ok, fail) => {
    const timeout = setTimeout(() => { replies.delete(key); fail(Error(`CDP timeout: ${method}`)); }, 15000);
    replies.set(key, reply => { clearTimeout(timeout); reply.error ? fail(Error(JSON.stringify(reply.error))) : ok(reply.result); });
  });
  ws.send(JSON.stringify({id:key, method, params}));
  return promise;
}
ws.addEventListener('message', event => {
  const m = JSON.parse(event.data);
  if (m.id) { replies.get(m.id)?.(m); replies.delete(m.id); return; }
  if (m.method === 'Runtime.exceptionThrown') { exceptions.push(m.params.exceptionDetails); return; }
  if (m.method !== 'Fetch.requestPaused') return;
  const {requestId, request} = m.params, url = new URL(request.url);
  async function intercept() {
    if (url.origin !== app.origin) { foreign.push(url.origin); await call('Fetch.failRequest', {requestId, errorReason:'BlockedByClient'}); return; }
    if (url.pathname === '/api/v1/live/production' && url.searchParams.get('timeline') === 'true') timelineProduction.push(url.href);
    if (url.pathname !== '/api/v1/live/europe') { await call('Fetch.continueRequest', {requestId}); return; }
    const at = url.searchParams.get('at');
    if (at) historical.push(at);
    if (at && pauseHistory) {
      const status = await pauseHistory;
      if (status !== 200) {
        await call('Fetch.fulfillRequest', {requestId, responseCode:status});
        return;
      }
    }
    const body = { mode:'private-live-europe', generated_at:new Date().toISOString(), next_change_ms:900000, at,
      progress:{keyed:true,read:0,failed:0,total:0}, zones:[], borders:[], series_zone:url.searchParams.get('zone'), series:[], flow_series:[], sources:[], rates:[] };
    await call('Fetch.fulfillRequest', {requestId, responseCode:200, responseHeaders:[{name:'Content-Type',value:'application/json'}, {name:'Cache-Control',value:'no-store'}], body:Buffer.from(JSON.stringify(body)).toString('base64')});
  }
  void intercept().catch(error => { if (!/Invalid InterceptionId|Invalid requestId/i.test(String(error))) exceptions.push(String(error)); });
});
async function evaluate(expression) {
  const r = await call('Runtime.evaluate', {expression, returnByValue:true, awaitPromise:true});
  if (r.exceptionDetails) throw Error(JSON.stringify(r.exceptionDetails));
  return r.result.value;
}
const delay = ms => new Promise(ok => setTimeout(ok, ms));
async function until(expression) {
  for (let i=0; i<100; i++) { if (await evaluate(expression)) return; await delay(80); }
  throw Error(`Timed out: ${expression}\nPage: ${await evaluate('document.body.innerText.slice(0,1200)')}`);
}
const input = 'document.querySelector(".time-scrubber input")';
const tooltip = 'document.querySelector(".time-tooltip")';
const visible = `getComputedStyle(${tooltip}).visibility === 'visible'`;
const label = () => evaluate(`${tooltip}.textContent`);
const value = () => evaluate(`Number(${input}.value)`);
const assertLabel = async (hours, text) => {
  await until(`Number(${input}.value) === ${-hours} && ${tooltip}.textContent === ${JSON.stringify(text)}`);
  assert.equal(await value(), hours === 0 ? 0 : -hours); assert.equal(await label(), text);
};
const screen = (width,height,mobile=false) => call('Emulation.setDeviceMetricsOverride',{width,height,deviceScaleFactor:1,mobile});
async function point(hours) {
  return evaluate(`(()=>{const e=${input},r=e.getBoundingClientRect();const thumb=parseFloat(getComputedStyle(e).getPropertyValue('--thumb-size'))*r.width/e.offsetWidth;return {x:r.left+thumb/2+(1-${hours}/-Number(e.min))*(r.width-thumb),y:r.top+r.height/2};})()`);
}
async function aligned(hours) {
  const thumb = await point(hours);
  const bounds = await evaluate(`(()=>{const r=${tooltip}.getBoundingClientRect();return {left:r.left,right:r.right,top:r.top,bottom:r.bottom,width:r.width};})()`);
  assert.ok(Math.abs((bounds.left+bounds.right)/2-thumb.x)<2.5, 'label follows the native thumb');
  assert.ok(bounds.bottom < thumb.y, 'label is above the thumb');
  assert.ok(bounds.left >= 0 && bounds.right <= await evaluate('innerWidth'), 'label stays inside viewport');
}
const mouse = (type,p,buttons=0) => call('Input.dispatchMouseEvent',{type,...p,button:type==='mouseMoved' && !buttons?'none':'left',buttons,clickCount:type==='mouseMoved'?0:1});
async function key(key,code=key,windowsVirtualKeyCode) {
  await call('Input.dispatchKeyEvent',{type:'rawKeyDown',key,code,windowsVirtualKeyCode});
  await call('Input.dispatchKeyEvent',{type:'keyUp',key,code,windowsVirtualKeyCode});
}
const touch = (type,p) => call('Input.dispatchTouchEvent',{type,touchPoints:p?[{...p,id:1}]:[]});
try {
  await call('Page.enable'); await call('Runtime.enable');
  await call('Fetch.enable',{patterns:[{urlPattern:'http*',requestStage:'Request'}]});
  await screen(1440,900);
  await call('Emulation.setEmulatedMedia',{features:[{name:'prefers-color-scheme',value:'dark'}]});
  await call('Page.navigate',{url:app.href});
  await until(`${input} !== null`);
  assert.equal(await evaluate(`Number(${input}.min)`),-168,'existing seven-day range');
  await assertLabel(0,'Now');
  assert.equal(await evaluate(visible),false,'not shown at rest');
  await mouse('mouseMoved',await point(0)); await until(visible); await aligned(0);
  await delay(100); assert.deepEqual(historical,[],'hover alone does not read history');
  const darkBackground = await evaluate(`getComputedStyle(${tooltip}).backgroundColor`);

  const preDragEntries=await evaluate('history.length');
  await mouse('mousePressed',await point(0),1);
  await mouse('mouseMoved',await point(27),1);
  await assertLabel(27,'−1d3h'); await until(visible); await aligned(27);
  assert.match(await evaluate(`${input}.getAttribute('aria-valuetext')`),/^1 day 3 hours ago, /);
  const accessible = (await call('Accessibility.getFullAXTree')).nodes.find(node=>node.role?.value==='slider' && node.name?.value==='Hours back in time');
  assert.ok(accessible, 'native slider remains exposed to assistive technology');
  assert.equal(accessible.value?.value,-27,'native accessible value follows the range');
  assert.equal(accessible.properties.find(p=>p.name==='valuemin')?.value.value,-168);
  assert.equal(accessible.properties.find(p=>p.name==='valuemax')?.value.value,0);
  assert.notEqual(await evaluate('document.querySelector(".time-bar output").textContent.trim()'),'Now');
  await mouse('mouseMoved',await point(3),1); await assertLabel(3,'−3h'); await aligned(3);
  assert.match(await evaluate(`${input}.getAttribute('aria-valuetext')`),/^3 hours ago, /);
  const outside = await point(3); outside.y -= 100;
  await mouse('mouseMoved',outside,1); await mouse('mouseReleased',outside);
  await until(`!document.querySelector('.time-scrubber').classList.contains('dragging')`);
  await until(`!(${visible})`);
  assert.ok(historical.length>0,'the existing history loader still runs');
  await until(`new URLSearchParams(location.search).has('at')`);
  assert.equal(await evaluate('history.length'),preDragEntries+1,'native drag creates one navigation entry');

  // Native keyboard focus and the two exact endpoints, independent of pointer state.
  await evaluate('document.querySelector("[aria-label=\\"One hour earlier\\"]").focus()');
  await key('Tab','Tab',9); await until(`${input}===document.activeElement`); await until(visible);
  await key('Home','Home',36); await assertLabel(168,'−7d'); await aligned(168);
  assert.match(await evaluate(`${input}.getAttribute('aria-valuetext')`),/^7 days ago, /);
  await key('End','End',35); await assertLabel(0,'Now'); await aligned(0);
  assert.equal(await evaluate(`${input}.getAttribute('aria-valuetext')`),'Now');
  await key('ArrowLeft','ArrowLeft',37); await assertLabel(1,'−1h');
  await evaluate('document.querySelector("[aria-label=\\"One hour earlier\\"]").click()'); await assertLabel(2,'−2h');
  await evaluate('document.querySelector("[aria-label=\\"One hour later\\"]").click()'); await assertLabel(1,'−1h');
  await evaluate('[...document.querySelectorAll(".time-bar button")].find(b=>b.textContent==="Now").click()'); await assertLabel(0,'Now');

  // The range chooser permits older stored instants without altering the
  // default week's behavior or eagerly walking the whole database.
  const range = 'document.querySelector(".history-range select")';
  const selectRange = days => evaluate(`(()=>{const e=${range};e.value=String(${days});e.dispatchEvent(new Event('change',{bubbles:true}));})()`);
  let resume;
  pauseHistory = new Promise(resolve => { resume = resolve; });
  await selectRange(30);
  await until(`Number(${input}.min)===-720`);
  await evaluate(`${input}.focus()`);
  await key('Home','Home',36); await assertLabel(720,'−30d');
  assert.match(await evaluate('document.querySelector(".time-bar output").textContent'),/stored data only/);
  const old = await evaluate(`new Date(Math.floor(Date.now()/3600000)*3600000-720*3600000).toISOString()`);
  for(let i=0;i<100&&!historical.includes(old);i++) await delay(80);
  assert.ok(historical.includes(old),'real map requests selected thirty-day instant');
  await until(`document.querySelector('.past-note')?.textContent.includes('Map shows live data')`);
  pauseHistory = null;
  resume(200);
  await until(`!document.querySelector('.past-note').textContent.includes('loading')`);
  const previousTime = await evaluate(`document.querySelector('.past-note').firstChild.textContent.trim()`);
  assert.match(previousTime, /GMT/);
  assert.ok(!historical.includes(new Date(Date.parse(old)+3600000).toISOString()),'stored-only range does not prefetch neighbors');
  pauseHistory = new Promise(resolve => { resume = resolve; });
  await selectRange(90); await until(`Number(${input}.min)===-2160`);
  await key('Home','Home',36); await assertLabel(2160,'−90d');
  const oldest = new Date(Date.parse(old)-60*24*3600000).toISOString();
  for(let i=0;i<100&&!historical.includes(oldest);i++) await delay(80);
  assert.ok(historical.includes(oldest),'real map requests selected ninety-day instant');
  assert.ok(await evaluate(`document.querySelector('.past-note').textContent.includes('Map shows ' + ${JSON.stringify(previousTime)})`));
  pauseHistory = null;
  resume(503);
  await until(`document.querySelector('.past-note .error') !== null`);
  assert.ok(await evaluate(`!document.querySelector('.past-note').textContent.includes('Map shows')`));
  const beforeZoom = timelineProduction.length;
  await until("document.querySelector('.maplibregl-ctrl-zoom-in')!==null");
  await evaluate("[...document.querySelectorAll('.map-buttons button')].find(b=>b.textContent==='Nordics').click()");
  for(let i=0;i<3;i++){await evaluate("document.querySelector('.maplibregl-ctrl-zoom-in').click()");await delay(400);}
  await delay(900);
  assert.equal(timelineProduction.length,beforeZoom,'keyed deep map zoom must not request recent production');
  // A narrower range cannot silently change the selected instant.
  assert.equal(await evaluate(`Array.from(${range}.options).find(o=>o.value==='7').disabled`),true);
  await selectRange(7); await assertLabel(2160,'−90d');
  assert.equal(await evaluate(`new URLSearchParams(location.search).get('at')`),oldest);
  await evaluate('[...document.querySelectorAll(".time-bar button")].find(b=>b.textContent==="Now").click()');
  await assertLabel(0,'Now');
  await selectRange(7); await assertLabel(0,'Now');
  await evaluate("[...document.querySelectorAll('.map-buttons button')].find(b=>b.textContent==='Nordics').click()");
  for(let i=0;i<2;i++){await evaluate("document.querySelector('.maplibregl-ctrl-zoom-in').click()");await delay(400);}
  for(let i=0;i<50&&timelineProduction.length===beforeZoom;i++) await delay(100);
  assert.ok(timelineProduction.length>beforeZoom,'keyed recent map still reads visible production');
  await evaluate("[...document.querySelectorAll('.map-buttons button')].find(b=>b.textContent==='Europe').click()");

  // A real touch drag, resized to the phone layout, with readable theme and
  // no collision with the absolute timestamp row or viewport edges.
  await screen(390,844,true); await call('Emulation.setTouchEmulationEnabled',{enabled:true,maxTouchPoints:1});
  await call('Emulation.setEmulatedMedia',{features:[{name:'prefers-color-scheme',value:'light'}]});
  await until('document.querySelector("main.live").dataset.theme === "light"');
  await touch('touchStart',await point(0)); await until(visible);
  await touch('touchMove',await point(168)); await assertLabel(168,'−7d'); await aligned(168);
  assert.notEqual(await evaluate(`getComputedStyle(${tooltip}).backgroundColor`),darkBackground);
  assert.ok(await evaluate(`document.querySelector('.time-bar output').getBoundingClientRect().bottom <= ${tooltip}.getBoundingClientRect().top + 1`),'absolute timestamp remains visible');
  assert.ok(await evaluate('document.documentElement.scrollWidth<=document.documentElement.clientWidth'),'phone does not scroll horizontally');
  await touch('touchEnd'); await until(`!document.querySelector('.time-scrubber').classList.contains('dragging')`);
  await until(`!(${visible})`);
  await screen(320,568,true);
  await selectRange(90);
  assert.equal(await evaluate(`Number(${input}.min)`),-2160);
  await evaluate(`${input}.focus()`); await key('Home','Home',36); await assertLabel(2160,'−90d'); await aligned(2160);
  assert.ok(await evaluate('document.documentElement.scrollWidth<=document.documentElement.clientWidth'),'deep phone range chooser and tooltip still fit');
  await key('End','End',35); await assertLabel(0,'Now'); await aligned(0);
  assert.ok(await evaluate('document.querySelector(\".map-stage\").getBoundingClientRect().height>150'),'small phone still has a useful map viewport');
  // The actual selected-zone drawer and bottom navigation remain usable on
  // narrow phones; the timeline uses two compact rows, not a third blank row.
  await evaluate(`${input}.blur()`);
  await call('Page.navigate',{url:new URL('/?zone=SE4',app).href});
  await until(`${input} !== null && document.querySelector('.zone-panel')!==null`);
  const previous = '.time-bar button[aria-label="One hour earlier"]';
  const next = '.time-bar button[aria-label="One hour later"]';
  const nowButton = '.time-bar button:last-child';
  const mobileBoxes = () => evaluate(`(()=>{const box=s=>{const r=document.querySelector(s).getBoundingClientRect();return {x:r.x,y:r.y,w:r.width,h:r.height,right:r.right,bottom:r.bottom}};return {
    bar:box('.time-bar'),output:box('.time-bar output'),range:box('.history-range select'),slider:box('.time-scrubber input'),
    previous:box(${JSON.stringify(previous)}),next:box(${JSON.stringify(next)}),now:box(${JSON.stringify(nowButton)}),
    map:box('.map-stage'),drawer:box('.zone-panel'),nav:box('nav[aria-label="Views"]'),scroll:document.documentElement.scrollWidth,client:document.documentElement.clientWidth
  }})()`);
  const checkMobile = async (width, historical=false) => {
    const b = await mobileBoxes();
    assert.ok(b.bar.h <= (historical ? 112 : 100), `compact timeline at ${width}px: ${b.bar.h}px`);
    assert.ok(b.output.right <= b.range.x + 1,'exact time and range do not overlap');
    assert.ok(b.range.y < b.slider.y && b.output.bottom <= b.slider.y,'two separate rows');
    for (const control of [b.previous,b.slider,b.next,b.now]) {
      assert.ok(Math.abs(control.y-b.slider.y)<1,'stepping and slider are in one row');
      assert.ok(control.w>=44 && control.h>=44,'minimum 44px touch target');
      assert.ok(control.bottom<=b.nav.y+1,'controls are above fixed navigation');
    }
    assert.ok(b.range.w>=44 && b.range.h>=44,'native range selector remains a 44px target');
    assert.ok(b.drawer.bottom<=b.bar.y+1 && b.map.bottom<=b.bar.y+1,'drawer and map stay above timeline');
    assert.ok(b.drawer.h>190 && b.map.h>320,'even the smallest selected drawer retains useful height');
    assert.equal(b.scroll,b.client,'no horizontal page overflow');
  };
  async function tap(selector) {
    const p = await evaluate(`(()=>{const r=document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2}})()`);
    await touch('touchStart',p); await touch('touchEnd');
  }
  for (const [width,height] of [[320,568],[375,812],[390,844],[430,932]]) {
    await screen(width,height,true);
    await selectRange(7); await assertLabel(0,'Now');
    await until(`document.querySelector('.zone-panel')!==null`);
    await checkMobile(width);
    // Stepping buttons receive real touch taps, including returning to Now.
    await tap(previous); await assertLabel(1,'−1h');
    await tap(next); await assertLabel(0,'Now');
    await tap(previous); await assertLabel(1,'−1h');
    await tap(nowButton); await assertLabel(0,'Now');

    // The full timestamp and the relative label coexist even during a drag.
    await touch('touchStart',await point(0)); await until(visible);
    await touch('touchMove',await point(168)); await assertLabel(168,'−7d'); await aligned(168);
    await until(`!document.querySelector('.time-bar output').textContent.includes('loading')`);
    assert.ok(await evaluate(`document.querySelector('.time-bar output').getBoundingClientRect().bottom <= ${tooltip}.getBoundingClientRect().top + 1`));
    await checkMobile(width,true);
    await touch('touchEnd');

    await selectRange(30); await until(`Number(${input}.min)===-720`);
    await selectRange(90); await until(`Number(${input}.min)===-2160`);
    await evaluate(`${input}.focus()`);
    await key('Home','Home',36); await assertLabel(2160,'−90d'); await aligned(2160);
    await until(`!document.querySelector('.time-bar output').textContent.includes('loading')`);
    assert.match(await evaluate("document.querySelector('.time-bar output').textContent"),/\d{4}, \d{2}:\d{2} GMT[+-]\d+.*stored data only/);
    assert.ok(await evaluate(`document.querySelector('.time-bar output').getBoundingClientRect().bottom <= ${tooltip}.getBoundingClientRect().top + 1`));
    await checkMobile(width,true);
    await key('End','End',35); await assertLabel(0,'Now');
    await evaluate(`${input}.blur()`);
  }
  console.log('NOTE Mobile 320/375/390/430px selected drawer: compact timeline, 44px touch targets, time/range, stepping, drag and keyboard, no nav collision or overflow.');
  assert.deepEqual(foreign,[]); assert.deepEqual(exceptions,[]);
  console.log('PASS: native historical range tooltip follows pointer, keyboard, touch and endpoints; absolute time and existing reads preserved.');
} finally { ws.close(); }
