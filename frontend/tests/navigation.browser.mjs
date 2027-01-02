// Real Chromium disclosure-navigation checks. Synthetic data only, using the
// local offline server; every foreign request is blocked.
import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';
const [debug, app] = process.argv.slice(2,4).map(s => new URL(s));
for (const url of [debug, app]) assert.equal(url.hostname, '127.0.0.1');
const hour = 3600000, now = Math.floor(Date.now()/hour)*hour;
const iso = ms => new Date(ms).toISOString();
const prices = { SE_1:11, SE_2:12, SE3:43, SE4:84, DK_1:95, DK2:96, DE_LU:101, FI:21, NO_1:55 };
const credit = { id:'invented', attribution:'Invented test source', terms:'https://example.invalid/terms', source:'https://example.invalid/' };
const points = value => Array.from({length:24}, (_,i) => ({start:iso(now+(i-24)*hour),end:iso(now+(i-23)*hour),value}));
const series = value => ({status:'ok',source:'svk',points:points(value)});
const border = (a,b,mw,max,at) => ({a,b,flow:{at,mw,source:'svk'},flow_status:'ok',capacity_kind:'nordic',capacity_now:{at,a_to_b:max,b_to_a:max},capacity_at_flow:{at,a_to_b:max,b_to_a:max}});
const europe = query => {
  const at = query.get('at') ?? iso(now);
  return {mode:'private-live-europe',generated_at:iso(now),next_change_ms:900000,at:query.get('at'),progress:{keyed:true,read:9,failed:0,total:9},
    zones:Object.entries(prices).map(([id,value]) => ({id,label:id,longitude:0,latitude:0,status:'ok',price:{start:at,end:iso(Date.parse(at)+hour),value}})),
    borders:[border('SE_1','SE_2',2000,4000,at),border('SE_2','SE3',5000,6250,at),border('SE3','SE4',3800,4000,at),border('FI','SE3',-120,1200,at)],
    series_zone:query.get('zone'),series:points(84),flow_series:[{a:'SE3',b:'SE4',points:points(3800)}],
    sources:[credit],rates:[],historical_frequency:{at,areas:[{id:'NSA',sample:{at,hz:50.06,source:credit}},{id:'CESA',sample:null},{id:'GBSA',sample:null},{id:'ISA',sample:null}]}};
};
const responses = {
  '/api/v1/live/europe': europe,
  '/api/v1/live/se': () => ({refreshing:false,mode:'private-live',generated_at:iso(now),next_change_ms:900000,zones:Object.entries(prices).filter(([id])=>/^SE/.test(id)).map(([id,value])=>({id,price:series(value),load:series(6000)})),flow_status:'ok',fingrid_status:null,energinet_status:'ok',capacity_status:'ok',links:[],settlement:[],monthly_status:'ok',monthly_use:null,sources:[credit]}),
  '/api/v1/live/production': query => ({next_change_ms:900000,zone:query.get('zone'),generation_name:'Invented source',generation_note:null,sources:[credit],generation_status:'ok',consumption_status:'ok',generation:[{type:'nuclear',points:points(6400)}],consumption:[{type:'load',points:points(6000)}]}),
  '/api/v1/live/usual': query => ({mode:'private-live-usual',next_change_ms:900000,zone:query.get('zone'),reading:false,source:null,types:[]}),
  '/api/v1/live/frequency': () => ({next_change_ms:900000,areas:[{id:'NSA',status:'ok',latest:{at:iso(now),hz:50.02},samples:[]}]}),
};
const target = (await (await fetch(new URL('/json', debug))).json()).find(p => p.type === 'page');
assert.ok(target);
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((ok,fail)=>{ws.addEventListener('open',ok,{once:true});ws.addEventListener('error',fail,{once:true});});
let id=0;
const replies=new Map(), foreign=[], exceptions=[];
async function call(method, params={}) {
  const key=++id;
  const promise=new Promise((ok,fail)=>{
    const timeout=setTimeout(()=>{replies.delete(key);fail(Error(`CDP timeout: ${method}`));},15000);
    replies.set(key, reply=>{clearTimeout(timeout);reply.error?fail(Error(JSON.stringify(reply.error))):ok(reply.result);});
  });
  ws.send(JSON.stringify({id:key,method,params}));return promise;
}
ws.addEventListener('message',event=>{
  const m=JSON.parse(event.data);
  if(m.id){replies.get(m.id)?.(m);replies.delete(m.id);return;}
  if(m.method==='Runtime.exceptionThrown'){exceptions.push(m.params.exceptionDetails);return;}
  if(m.method!=='Fetch.requestPaused')return;
  const {requestId,request}=m.params,url=new URL(request.url);
  async function intercept(){
    if(url.origin!==app.origin){foreign.push(url.origin);await call('Fetch.failRequest',{requestId,errorReason:'BlockedByClient'});return;}
    if(url.pathname==='/api/v1/live/changes'){await call('Fetch.fulfillRequest',{requestId,responseCode:503});return;}
    const response=responses[url.pathname];
    if(!response){await call('Fetch.continueRequest',{requestId});return;}
    await call('Fetch.fulfillRequest',{requestId,responseCode:200,responseHeaders:[{name:'Content-Type',value:'application/json'},{name:'Cache-Control',value:'no-store'}],body:Buffer.from(JSON.stringify(response(url.searchParams))).toString('base64')});
  }
  void intercept().catch(error=>{if(!/Invalid InterceptionId|Invalid requestId/i.test(String(error)))exceptions.push(String(error));});
});
async function evaluate(expression){const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;}
const delay=ms=>new Promise(ok=>setTimeout(ok,ms));
async function until(expression){for(let i=0;i<100;i++){if(await evaluate(expression).catch(()=>false))return;await delay(80);}throw Error(`Timed out: ${expression}\nPage: ${await evaluate('document.body.innerText.slice(0,1200)')}`);}
const screen=(width,height,mobile=true)=>call('Emulation.setDeviceMetricsOverride',{width,height,deviceScaleFactor:1,mobile});
const media=value=>call('Emulation.setEmulatedMedia',{features:[{name:'prefers-color-scheme',value}]});
const earlier='.time-bar button[aria-label="One hour earlier"]';
async function tap(selector){
  const p=await evaluate(`(()=>{const e=document.querySelector(${JSON.stringify(selector)}),r=e.getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2,hit:e.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2))};})()`);
  assert.ok(p.hit,`touch reaches ${selector} at ${JSON.stringify(p)}`);
  await call('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[{x:p.x,y:p.y,id:1}]});
  await call('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});
}
async function open(path='/'){
  await call('Page.navigate',{url:new URL(path,app).href});
  await until(`document.querySelector('main.live')!==null`);
  if(!path.includes('view=')||path.includes('view=map')){
    await until(`[...document.querySelectorAll('.zone-marker span')].some(e=>/[0-9]/.test(e.textContent)) && document.querySelector('.maplibregl-ctrl-zoom-in')!==null`);
  }
}
const names=['Map','Areas','Links','History','Data','Coverage','Sources'];
const ids=[null,'area','links','history','data','coverage','sources'];
const nav='nav[aria-label="Views"]', toggle='.nav-toggle', options='#view-options';
const shown=selector=>evaluate(`!!document.querySelector(${JSON.stringify(selector)})?.getClientRects().length`);
const query=()=>evaluate(`new URLSearchParams(location.search).get('view')`);
const active=()=>evaluate(`document.querySelector('.nav-toggle strong')?.textContent`);
const expanded=()=>evaluate(`document.querySelector('.nav-toggle')?.getAttribute('aria-expanded')==='true'`);
const metrics=()=>evaluate(`(()=>{const box=e=>{if(!e||!e.getClientRects().length)return null;const r=e.getBoundingClientRect();return {x:r.x,y:r.y,w:r.width,h:r.height,right:r.right,bottom:r.bottom,scroll:e.scrollWidth,client:e.clientWidth,hit:e.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2))};};const q=s=>box(document.querySelector(s)),nav=document.querySelector(${JSON.stringify(nav)});return {width:innerWidth,height:innerHeight,scroll:document.documentElement.scrollWidth,client:document.documentElement.clientWidth,nav:box(nav),toggle:q('.nav-toggle'),menu:q('#view-options'),buttons:[...nav.querySelectorAll('.view-options button, :scope > button:not(.nav-toggle)')].map(e=>({label:e.textContent,current:e.getAttribute('aria-current'),box:box(e)})),brand:q('.brand'),header:q('.topbar'),status:q('.top-meta'),time:q('.time-bar'),map:q('.map-stage'),panel:q('.map-detail-panel')};})()`);
const capture=async name=>{const m=await metrics();if(process.env.NAV_CAPTURE_DIR){await writeFile(join(process.env.NAV_CAPTURE_DIR,name+'.png'),Buffer.from((await call('Page.captureScreenshot')).data,'base64'));await writeFile(join(process.env.NAV_CAPTURE_DIR,name+'.json'),JSON.stringify(m,null,2));}return m;};
function compact(m,name){
  assert.ok(m.toggle,'mobile has one visible navigation disclosure');
  assert.ok(m.toggle.w>=44&&m.toggle.h>=44&&m.toggle.hit,'toggle is a reachable touch target');
  assert.ok(m.nav.h<=57.5&&Math.abs(m.nav.bottom-m.height)<1,'bottom bar does not consume extra height');
  assert.ok(m.nav.x>=0&&m.nav.right<=m.width&&m.nav.scroll<=m.nav.client,'nav fits viewport');
  assert.equal(m.scroll,m.client,`no page-level horizontal overflow at ${m.width}px (${name})`);
}
function menuLayout(m,name){
  compact(m,name);
  assert.ok(m.menu&&m.menu.x>=0&&m.menu.right<=m.width&&m.menu.y>=0&&m.menu.bottom<m.nav.y,'menu opens fully above the bar');
  assert.deepEqual(m.buttons.map(b=>b.label),names,'all original views appear');
  for(const b of m.buttons){assert.ok(b.box&&b.box.w>=44&&b.box.h>=44&&b.box.hit,`touchable ${b.label} at ${m.width}px`);}
  assert.equal(m.buttons.filter(b=>b.current==='page').length,1);
  assert.equal(m.buttons.find(b=>b.current==='page')?.label,name);
}
async function openMenu(){await tap(toggle);await until(`document.querySelector('.nav-toggle').getAttribute('aria-expanded')==='true' && !document.querySelector('#view-options').hidden`);}
async function closeByToggle(){await tap(toggle);await until(`document.querySelector('.nav-toggle').getAttribute('aria-expanded')==='false' && document.querySelector('#view-options').hidden`);}
async function choose(name){
  if(!await expanded())await openMenu();
  await tap(`#view-options button:nth-child(${names.indexOf(name)+1})`);
  await until(`document.querySelector('.nav-toggle strong')?.textContent===${JSON.stringify(name)} && document.querySelector('.nav-toggle').getAttribute('aria-expanded')==='false'`);
  assert.equal(await query(),ids[names.indexOf(name)]);
  await until(`document.activeElement===document.querySelector('.nav-toggle')`);
}
async function key(key,code=key,windowsVirtualKeyCode,modifiers=0){
  const event={key,code,windowsVirtualKeyCode,modifiers};
  await call('Input.dispatchKeyEvent',key==='Enter'?{type:'keyDown',...event,text:'\r'}:{type:'rawKeyDown',...event});await call('Input.dispatchKeyEvent',{type:'keyUp',...event});
}
const focused=selector=>evaluate(`document.activeElement===document.querySelector(${JSON.stringify(selector)})`);
try{
  await call('Page.enable');await call('Runtime.enable');await call('Fetch.enable',{patterns:[{urlPattern:'http*',requestStage:'Request'}]});
  await screen(1440,900,false);await call('Emulation.setTouchEmulationEnabled',{enabled:false});await media('dark');await open('/?zone=SE4');
  await until(`document.querySelector('.zone-panel')!==null`);
  // Decode the actual embedded favicon from the HTML link in both themes.
  for (const mode of ['dark','light']) {
    await media(mode);
    assert.deepEqual(await evaluate(`(async()=>{
      const link=document.querySelector('link[rel="icon"]');
      const url=new URL(link.href),image=new Image();
      image.src=url.href;await image.decode();
      const response=await fetch(url.href);
      return {local:url.origin===location.origin,kind:link.type,sizes:link.sizes.value,
        path:/^\\/assets\\/favicon-.+\\.svg$/.test(url.pathname),status:response.status,
        mime:response.headers.get('content-type'),width:image.naturalWidth,height:image.naturalHeight};
    })()`),{local:true,kind:'image/svg+xml',sizes:'any',path:true,status:200,mime:'image/svg+xml',width:32,height:32});
  }
  await media('dark');
  const desktop=await capture('desktop');
  assert.equal(desktop.toggle,null);assert.deepEqual(desktop.buttons.map(b=>b.label),names);assert.ok(desktop.buttons.every(b=>b.box?.h>=36));
  assert.equal(await evaluate(`getComputedStyle(document.querySelector(${JSON.stringify(nav)})).position`),'static');
  await call('Emulation.setTouchEmulationEnabled',{enabled:true,maxTouchPoints:1});
  for(const [w,h,mode] of [[320,568,'dark'],[375,812,'light'],[390,844,'dark'],[430,932,'light'],[568,320,'dark'],[812,375,'light']]){
    await screen(w,h,true);await media(mode);await open('/?zone=SE4');await until(`document.querySelector('.zone-panel')!==null`);
    const closed=await capture(`${w}x${h}-closed`);compact(closed,'Map');assert.equal(await active(),'Map');assert.equal(await expanded(),false);
    assert.ok(closed.buttons.every(b=>b.box===null),'closed options are not visually or keyboard available');
    const ax=await call('Accessibility.getFullAXTree');
    const a= ax.nodes.find(n=>n.role?.value==='button'&&n.name?.value==='Views menu, current view: Map');
    assert.ok(a,'native disclosure button accessible with visible active view');assert.equal(a.properties.find(p=>p.name==='expanded')?.value.value,false);
    await openMenu();menuLayout(await capture(`${w}x${h}-open`),'Map');
    const openedAx=await call('Accessibility.getFullAXTree');
    assert.equal(openedAx.nodes.find(n=>n.name?.value==='Views menu, current view: Map')?.properties.find(p=>p.name==='expanded')?.value.value,true);
    // Real outside touch on a non-interactive header area leaves the map state.
    await tap('.brand');await until(`document.querySelector('.nav-toggle').getAttribute('aria-expanded')==='false'`);
    assert.equal(await active(),'Map');assert.ok(await shown('.zone-panel'));
    await openMenu();await closeByToggle();
    // Keyboard disclosure: Enter, Tab through options, Escape restores toggle
    // without dismissing the underlying selected zone.
    await evaluate(`document.querySelector('.nav-toggle').focus()`);await key('Enter','Enter',13);await until(`document.querySelector('.nav-toggle').getAttribute('aria-expanded')==='true'`);
    await key('Tab','Tab',9);await until(`document.activeElement===document.querySelector('#view-options button')`);
    await key('Escape','Escape',27);await until(`document.activeElement===document.querySelector('.nav-toggle') && document.querySelector('#view-options').hidden`);
    assert.ok(await shown('.zone-panel'),'first Escape dismisses only menu');
    await key('Escape','Escape',27);await until(`document.querySelector('.zone-panel')===null`);
    // Tabbing past the last navigation choice closes the menu without stealing
    // focus from the following page control.
    await evaluate(`document.querySelector('.nav-toggle').focus()`);await key('Enter','Enter',13);await until(`!document.querySelector('#view-options').hidden`);
    await evaluate(`document.querySelector('#view-options button:last-child').focus()`);await key('Tab','Tab',9);
    await until(`document.querySelector('#view-options').hidden && !document.querySelector('nav').contains(document.activeElement)`);
    // Every landscape menu item fits without scrolling. The existing map may
    // still require vertical document scrolling; the compact timeline must
    // remain reachable above the fixed bar when scrolled to its bottom.
    if(w>h){await evaluate('window.scrollTo(0,document.documentElement.scrollHeight)');await delay(100);const m=await metrics();assert.ok(m.time.bottom<=m.nav.y+1,'timeline scrolls fully above the mobile menu bar');await evaluate('window.scrollTo(0,0)');}
    await choose('Areas');assert.equal(await evaluate(`new URLSearchParams(location.search).get('zone')`),'SE4');
    if(w===390){
      // All original destinations use the actual menu, retaining route and back/forward.
      for(const name of names.slice(2))await choose(name);
      assert.ok(await shown('.sources-view'));
      await openMenu();await evaluate('history.back()');await until(`document.querySelector('.nav-toggle strong')?.textContent==='Coverage'`);
      assert.equal(await expanded(),false);assert.equal(await query(),'coverage');assert.ok(await shown('.coverage-view'));
      await evaluate('history.forward()');await until(`document.querySelector('.nav-toggle strong')?.textContent==='Sources'`);
      assert.equal(await query(),'sources');
    }
    await choose('Map');assert.equal(await evaluate('location.search'),'');await until(`document.querySelector('.map-stage')!==null`);
    compact(await capture(`${w}x${h}-return`),'Map');
  }
  // Sources is a direct address and a top-level navigation destination.
  await screen(390,844,true);await open('/?view=sources');await until(`document.querySelector('.nav-toggle strong')?.textContent==='Sources'`);
  await openMenu();menuLayout(await capture('sources-open'),'Sources');await choose('Map');
  // Crossing the breakpoint with a focused option hands focus to the actual
  // navigation control on the other layout. Desktop tabs remain untouched.
  await choose('Areas');await openMenu();await evaluate(`document.querySelector('#view-options button:nth-child(3)').focus()`);
  await call('Emulation.setTouchEmulationEnabled',{enabled:false});await screen(1440,900,false);
  await until(`document.querySelector('.nav-toggle')===null && document.activeElement===document.querySelector('nav button[aria-current="page"]')`);
  assert.equal(await evaluate(`document.activeElement.textContent`),'Areas');
  await screen(390,844,true);await call('Emulation.setTouchEmulationEnabled',{enabled:true,maxTouchPoints:1});
  await until(`document.activeElement===document.querySelector('.nav-toggle')`);assert.equal(await active(),'Areas');
  await call('Emulation.setTouchEmulationEnabled',{enabled:false});await screen(812,375,false);
  await until(`document.querySelector('.nav-toggle')===null`);assert.equal(await evaluate(`document.querySelectorAll('nav > button').length`),7,'short mouse desktop retains tabs');
  await chooseDesktopSources();
  async function chooseDesktopSources(){
    await evaluate(`Array.from(document.querySelectorAll('nav > button')).find(e=>e.textContent==='Sources').click()`);
    await until(`document.querySelector('.sources-view')!==null`);
    const narrow=await metrics();assert.equal(narrow.scroll,narrow.client,'Sources does not overflow a narrow desktop');
    assert.equal(narrow.buttons.find(b=>b.current==='page').label,'Sources');
  }
  assert.deepEqual(foreign,[]);assert.deepEqual(exceptions,[]);
  console.log('NOTE Mobile Views disclosure: 320/375/390/430 portrait, 568/812 landscape, all routes, touch/outside, keyboard/Escape/focus/back/forward, no extra footer height, desktop tabs and compact timeline preserved.');
}finally{ws.close();}
