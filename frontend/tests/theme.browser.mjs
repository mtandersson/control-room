// Real Chromium, using an offline server. Hold the built assets to verify
// the pre-mount palette independently of Svelte's first render.
import assert from 'node:assert/strict';
const [debug, app] = process.argv.slice(2, 4).map(s => new URL(s));
for (const url of [debug, app]) assert.equal(url.hostname, '127.0.0.1');
const target = (await (await fetch(new URL('/json', debug))).json()).find(p => p.type === 'page');
assert.ok(target);
assert.equal(target.url, 'about:blank', 'exercise startup from an opaque origin');
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((ok, fail) => {
  ws.addEventListener('open', ok, {once:true}); ws.addEventListener('error', fail, {once:true});
});
const key = 'control-room.choice.theme', ttl = 60 * 60 * 1000;
const t0 = Date.parse('2027-01-01T10:00:00Z');
const page = new URL('/?view=coverage', app).href;
const replies = new Map(), held = [], foreign = [], exceptions = [];
let id = 0, hold = false, clockId, deniedId;
function call(method, params = {}) {
  const requestId = ++id;
  const promise = new Promise((ok, fail) => {
    const timeout = setTimeout(() => { replies.delete(requestId); fail(Error(`CDP timeout: ${method}`)); }, 15000);
    replies.set(requestId, reply => {
      clearTimeout(timeout); reply.error ? fail(Error(JSON.stringify(reply.error))) : ok(reply.result);
    });
  });
  ws.send(JSON.stringify({id:requestId, method, params})); return promise;
}
ws.addEventListener('message', event => {
  const msg = JSON.parse(event.data);
  if (msg.id) { replies.get(msg.id)?.(msg); replies.delete(msg.id); return; }
  if (msg.method === 'Runtime.exceptionThrown') { exceptions.push(msg.params.exceptionDetails); return; }
  if (msg.method !== 'Fetch.requestPaused') return;
  const {requestId, request} = msg.params, url = new URL(request.url);
  async function intercept() {
    if (url.origin !== app.origin) {
      foreign.push(url.origin); await call('Fetch.failRequest', {requestId,errorReason:'BlockedByClient'}); return;
    }
    const kind = /\/assets\/.*\.(js|css)$/.exec(url.pathname)?.[1];
    if (hold && kind) { held.push({requestId,kind}); return; }
    await call('Fetch.continueRequest', {requestId});
  }
  void intercept().catch(error => {
    if (!/Invalid InterceptionId|Invalid requestId/i.test(String(error))) exceptions.push(String(error));
  });
});
async function evaluate(expression) {
  const result = await call('Runtime.evaluate', {expression,returnByValue:true,awaitPromise:true});
  if (result.exceptionDetails) throw Error(JSON.stringify(result.exceptionDetails));
  return result.result.value;
}
const pause = ms => new Promise(ok => setTimeout(ok, ms));
async function waitFor(probe, message) {
  for (let i=0;i<100;i++) {
    if (await probe().catch(() => false)) return;
    await pause(70);
  }
  throw Error(`Timed out: ${message}`);
}
const until = expression => waitFor(() => evaluate(expression), expression);
const media = value => call('Emulation.setEmulatedMedia',{features:[{name:'prefers-color-scheme',value}]});
const screen = (width,height,mobile=false) => call('Emulation.setDeviceMetricsOverride',{width,height,deviceScaleFactor:1,mobile});
async function clock(now) {
  if (clockId) await call('Page.removeScriptToEvaluateOnNewDocument',{identifier:clockId});
  clockId=(await call('Page.addScriptToEvaluateOnNewDocument',{source:`Date.now=()=>${now};`})).identifier;
}
const expected = mode => ({
  background:mode==='light'?'rgb(244, 247, 250)':'rgb(11, 21, 33)',
  scheme:mode, chrome:mode==='light'?'#f4f7fa':'#0e1624',
});
const palette = () => evaluate(`(()=>{const root=getComputedStyle(document.documentElement);
  return {background:root.backgroundColor, scheme:root.colorScheme,
  chrome:document.querySelector('meta[name="theme-color"]').content};})()`);
async function release(kind) {
  const pending = held.filter(item => !kind || item.kind===kind);
  for (const item of pending) {
    held.splice(held.indexOf(item),1);
    await call('Fetch.continueRequest',{requestId:item.requestId});
  }
}
async function load(mode, reload = true) {
  hold=true;
  if (reload) await call('Page.reload',{ignoreCache:true});
  else await call('Page.navigate',{url:page});
  try {
    await waitFor(async () => held.some(r => r.kind==='js') &&
      await evaluate(`document.querySelector('#app')!==null && !document.querySelector('main.live')`), 'initial DOM with JS held');
    assert.equal(await evaluate('document.documentElement.dataset.startTheme'),mode,'bootstrap chosen before first render');
    assert.deepEqual(await palette(),expected(mode),'root palette and browser chrome before application assets');
    await release('css');
    await until(`[...document.styleSheets].some(s=>s.href&&s.cssRules.length>0)`);
    assert.deepEqual(await palette(),expected(mode),'installed stylesheet must not flash the wrong pre-mount palette');
  } finally { hold=false; await release(); }
  await until(`document.querySelector('main.live')?.dataset.theme===${JSON.stringify(mode)}`);
  assert.deepEqual(await palette(),expected(mode),'root palette agrees with first rendered app');
  const first = await evaluate('window.__firstTheme');
  assert.equal(first,mode,'the main element first appeared with the expected palette');
}
const stored = () => evaluate(`window.__themeGet.call(localStorage,${JSON.stringify(key)})`);
const setStored = value => evaluate(`window.__themeSet.call(localStorage,${JSON.stringify(key)},${JSON.stringify(JSON.stringify(value))})`);
const ops = () => evaluate('window.__themeOps');
const writes = async () => (await ops()).filter(op=>op==='write').length;
async function click(mode) {
  await evaluate(`document.querySelector('.theme-choice').click()`);
  await until(`document.querySelector('main.live')?.dataset.theme===${JSON.stringify(mode)}`);
  assert.deepEqual(await palette(),expected(mode));
}

try {
  await call('Page.enable'); await call('Runtime.enable'); await call('Network.enable');
  await call('Network.setCacheDisabled',{cacheDisabled:true});
  // The target may advertise its pending URL before the document commits.
  // Explicitly load a non-app page and wait for the real same-origin document
  // before touching localStorage or installing application instrumentation.
  const health = new URL('/health/live', app);
  const navigation = await call('Page.navigate',{url:health.href});
  assert.ok(!navigation.errorText && !navigation.isDownload, `Cannot load theme storage origin: ${navigation.errorText ?? 'unexpected download'}`);
  await until(`location.href===${JSON.stringify(health.href)} && location.origin===${JSON.stringify(app.origin)} && document.readyState==='complete'`);
  await call('Fetch.enable',{patterns:[{urlPattern:'http*',requestStage:'Request'}]});
  await call('Page.addScriptToEvaluateOnNewDocument',{source:`(()=>{
    const key=${JSON.stringify(key)}, get=Storage.prototype.getItem, set=Storage.prototype.setItem;
    window.__themeGet=get;window.__themeSet=set;window.__themeOps=[];window.__firstTheme=null;
    Storage.prototype.getItem=function(k){if(k===key)window.__themeOps.push('read');return get.call(this,k);};
    Storage.prototype.setItem=function(k,v){if(k===key)window.__themeOps.push('write');return set.call(this,k,v);};
    new MutationObserver(()=>{const main=document.querySelector('main.live');
      if(main&&window.__firstTheme===null)window.__firstTheme=main.dataset.theme;
    }).observe(document,{subtree:true,childList:true,attributes:true,attributeFilter:['data-theme']});
  })();`});
  await clock(t0); await screen(1440,900);
  await media('light');
  // Seed the confirmed health document without running the application.
  await evaluate(`localStorage.setItem(${JSON.stringify(key)},JSON.stringify('dark'));
    localStorage.setItem('control-room.choice.zone',JSON.stringify('SE4'));
    localStorage.setItem('control-room.choice.price.scale',JSON.stringify('fixed'));`);
  await load('light',false);
  assert.deepEqual(await ops(),['read'],'legacy theme is read once and ignored without renewal');
  assert.equal(await stored(),JSON.stringify('dark'));
  await media('dark'); await until(`document.querySelector('main.live').dataset.theme==='dark'`);
  assert.deepEqual(await palette(),expected('dark'));
  await media('light'); await until(`document.querySelector('main.live').dataset.theme==='light'`);
  assert.deepEqual(await palette(),expected('light'));
  assert.equal(await writes(),0,'system changes do not persist a manual choice');
  await click('dark');
  const firstRecord=JSON.stringify({version:1,mode:'dark',changedAt:t0});
  assert.equal(await stored(),firstRecord);
  assert.equal(await writes(),1);
  await media('dark'); await media('light'); await pause(100);
  assert.equal(await evaluate(`document.querySelector('main.live').dataset.theme`),'dark','manual choice overrides live device changes');
  assert.equal(await stored(),firstRecord);
  await clock(t0+ttl-1); await load('dark');
  assert.equal(await stored(),firstRecord,'reload within TTL must not extend it');
  assert.equal(await writes(),0);
  // Expiry affects new page loads, not the current user's view.
  await evaluate(`Date.now=()=>${t0+ttl+100};`);
  await media('dark'); await media('light'); await pause(100);
  assert.equal(await evaluate(`document.querySelector('main.live').dataset.theme`),'dark');
  await clock(t0+ttl); await load('light');
  assert.equal(await stored(),firstRecord);
  assert.equal(await writes(),0,'expiry fallback must not persist another choice');
  // A clock moved backwards, a malformed timestamp, and an unknown version
  // cannot preserve a stale manual choice.
  await media('dark');
  for (const invalid of [
    {version:1,mode:'light',changedAt:t0+ttl+1000},
    {version:1,mode:'light',changedAt:'bad'},
    {version:2,mode:'light',changedAt:t0+ttl-1},
  ]) {
    await setStored(invalid); await load('dark'); assert.equal(await writes(),0);
  }
  await evaluate(`window.__themeSet.call(localStorage,${JSON.stringify(key)},'{broken json');`);
  await load('dark'); assert.equal(await writes(),0);
  await evaluate(`localStorage.removeItem(${JSON.stringify(key)});`);
  await load('dark'); assert.equal(await stored(),null); assert.equal(await writes(),0);
  // Another manual toggle starts a fresh hour, even on a phone.
  await screen(390,844,true);
  await call('Emulation.setTouchEmulationEnabled',{enabled:true,maxTouchPoints:1});
  await click('light');
  const secondRecord=JSON.stringify({version:1,mode:'light',changedAt:t0+ttl});
  assert.equal(await stored(),secondRecord);
  await clock(t0+ttl+30*60*1000); await load('light');
  assert.equal(await stored(),secondRecord);
  assert.equal(await writes(),0);
  assert.equal(await evaluate('document.documentElement.scrollWidth>document.documentElement.clientWidth'),false);
  assert.equal(await evaluate(`localStorage.getItem('control-room.choice.zone')`),JSON.stringify('SE4'));
  assert.equal(await evaluate(`localStorage.getItem('control-room.choice.price.scale')`),JSON.stringify('fixed'));
  // An inaccessible storage area must not prevent startup or manual choice;
  // no successful write means the next page follows the device again.
  deniedId=(await call('Page.addScriptToEvaluateOnNewDocument',{source:`Object.defineProperty(window,'localStorage',{configurable:true,get(){throw new DOMException('Refused','SecurityError')}});`})).identifier;
  await load('dark'); await click('light'); await load('dark');
  assert.deepEqual(foreign,[]);
  assert.deepEqual(exceptions,[]);
  console.log('NOTE Pre-mount and rendered system/manual themes, 1h absolute timestamp, reload without renewal, clock guard, expired/legacy/invalid/refused storage, mobile and unrelated preferences passed.');
} finally {
  hold=false;
  await release().catch(()=>{});
  if (deniedId) await call('Page.removeScriptToEvaluateOnNewDocument',{identifier:deniedId}).catch(()=>{});
  ws.close();
}
