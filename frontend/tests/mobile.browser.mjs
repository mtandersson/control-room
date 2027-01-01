// Real Chromium geometry and touch checks for mobile map controls. All live
// data are synthetic; run-browser.mjs starts a fresh offline server and browser.
import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';
const [debug, app] = process.argv.slice(2,4).map(s => new URL(s));
const onlineOffer=process.argv[4]==='local-basemap-offer';
const localBasemap=onlineOffer||process.argv[4]==='local-basemap';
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
let id=0, holdFrame=null;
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
    if(holdFrame && url.pathname==='/api/v1/live/europe' && url.searchParams.has('at')) await holdFrame;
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
  await until(`[...document.querySelectorAll('.zone-marker span')].some(e=>/[0-9]/.test(e.textContent)) && document.querySelector('.maplibregl-ctrl-zoom-in')!==null`);
  if(localBasemap)await until(`document.querySelector('.context-credit')?.textContent.includes('OpenStreetMap')`);
  if(onlineOffer)await until(`document.querySelector('.online-choice button')?.getAttribute('aria-pressed')==='false'`);
  await until(`document.querySelector('.map canvas')?.getBoundingClientRect().height>0`);
}
const selectors=['.map-wrap','.map-buttons','.maplibregl-ctrl-top-right','.flow-choice','.past-note','.frame-status','.time-bar button:last-child','.legend','.legend strong','.legend .more','.legend .map-scale','.map-detail-panel','.panel-head button','.panel-head h2','.topbar','.brand','.top-meta','nav[aria-label="Views"]','.time-bar'];
const metrics=()=>evaluate(`(()=>{const box=s=>{const e=document.querySelector(s);if(!e || getComputedStyle(e).display==='none')return null;const r=e.getBoundingClientRect();return {x:r.x,y:r.y,w:r.width,h:r.height,right:r.right,bottom:r.bottom,scroll:e.scrollWidth,client:e.clientWidth,hit:e.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2))}};return {width:innerWidth,height:innerHeight,scroll:document.documentElement.scrollWidth,client:document.documentElement.clientWidth,scrollHeight:document.documentElement.scrollHeight,boxes:Object.fromEntries(${JSON.stringify(selectors)}.map(s=>[s,box(s)]))}})()`);
const capture=async (name)=>{
  const m=await metrics();
  if(process.env.MOBILE_CAPTURE_DIR){
    await writeFile(join(process.env.MOBILE_CAPTURE_DIR,`${name}.png`),Buffer.from((await call('Page.captureScreenshot')).data,'base64'));
    await writeFile(join(process.env.MOBILE_CAPTURE_DIR,`${name}.json`),JSON.stringify(m,null,2));
  }
  return m;
};
const within=(a,b)=>a.x>=b.x-1&&a.right<=b.right+1&&a.y>=b.y-1&&a.bottom<=b.bottom+1;
const disjoint=(a,b)=>a.right<=b.x+1||b.right<=a.x+1||a.bottom<=b.y+1||b.bottom<=a.y+1;
function checkLayout(m,{historical=false,selected=false,portrait=true,mobile=true}={}){
  const b=m.boxes, map=b['.map-wrap'], panel=b['.map-detail-panel'], time=b['.time-bar'], nav=b['nav[aria-label="Views"]'];
  assert.equal(m.scroll,m.client,'no horizontal page overflow');
  assert.ok(nav.scroll<=nav.client+1,'every navigation label fits');
  assert.ok(b['.top-meta'].right<=b['.topbar'].right+1,'header stays inside page');
  assert.ok(disjoint(b['.brand'],b['.top-meta']),'brand and status do not overlap');
  if(portrait){
    assert.ok(time.h<=112,'timeline stays compact');
    assert.ok(map.h>(localBasemap&&!onlineOffer?250:320),'useful map height remains');
    if(!onlineOffer){
      assert.ok(time.bottom<=nav.y+1,'compact timeline stays above bottom navigation');
      assert.ok(m.scrollHeight<=m.height+1,'ordinary portrait does not require scrolling the page');
    }
  }
  if(selected){
    assert.ok(panel&&within(panel,map),'selected drawer remains inside map');
    assert.ok(b['.panel-head button'].hit,'drawer close control receives touch');
    if(portrait){
      assert.ok(panel.h>(localBasemap?150:190)&&panel.bottom<=time.y+1,'drawer remains useful and above timeline');
      assert.ok(b['.panel-head button'].w>=44&&b['.panel-head button'].h>=44,'drawer close touch target');
    }
  }
  if(historical){
    const timestamp=b['.past-note'], back=b['.time-bar button:last-child'];
    assert.ok(within(timestamp,time)&&within(back,time),'one timestamp and return action fit the timeline');
    assert.ok(disjoint(timestamp,back),'timestamp and return action do not overlap');
    assert.ok(back.w>=44&&back.h>=44,'Now touch target');
    if(panel)assert.ok(disjoint(time,panel),'drawer leaves timeline clear');
  }
  if(!selected&&portrait){
    const legend=b['.legend'], title=b['.legend strong'], more=b['.legend .more'], scale=b['.legend .map-scale'];
    assert.ok(within(legend,map)&&within(title,legend)&&within(more,legend),'price legend remains in map');
    assert.ok(disjoint(title,more)&&disjoint(scale,more),'More never covers historical title or price colours');
    assert.ok(more.w>=44&&more.h>=44&&more.hit,'More has an unobstructed touch target');
    if(historical)assert.ok(disjoint(legend,b['.past-note']),'price legend and history note remain separate');
  }
}
const earlierByTouch=async(landscape=false)=>{
  if(landscape||onlineOffer){await evaluate('window.scrollTo(0,document.documentElement.scrollHeight)');await delay(100);}
  await tap(earlier);await until(`document.querySelector('.past-note')!==null`);
  if(landscape||onlineOffer){await evaluate('window.scrollTo(0,0)');await delay(100);}
  await until(`!document.querySelector('.frame-status')`);
};
const backByTouch=async()=>{
  await evaluate('window.scrollTo(0,document.documentElement.scrollHeight)');
  await delay(100);
  await tap('.time-bar button:last-child');
  await evaluate('window.scrollTo(0,0)');
  await delay(100);
  await until(`document.querySelector('.past-note')===null && document.querySelector('.time-bar output').textContent.trim()==='Now'`);};
const closeByTouch=async()=>{
  await evaluate("document.querySelector('.map-detail-panel').scrollTop=10000");
  const boxes=(await metrics()).boxes;
  assert.ok(within(boxes['.panel-head h2'],boxes['.map-detail-panel']),'title remains visible');
  assert.ok(within(boxes['.panel-head button'],boxes['.map-detail-panel']),'close stays inside scrolled drawer');
  await tap('.panel-head button');await until(`document.querySelector('.map-detail-panel')===null`);};
async function openLink(){
  // Zoom to the Nordic flows and touch a visible flow marker.
  await tap('.map-buttons button');
  const visibleFlow=`[...document.querySelectorAll('.flow-marker')].find(e=>{const r=e.getBoundingClientRect();return e.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2));})?.dataset.border`;
  if(localBasemap){
    await tap('.flow-choice button:last-child');
    for(let i=0;i<3;i++){
      await delay(450);
      if(await evaluate(visibleFlow))break;
      await tap('.maplibregl-ctrl-zoom-in');
    }
  }
  await until(visibleFlow);
  await tap(`.flow-marker[data-border="${await evaluate(visibleFlow)}"]`);
  await until(`document.querySelector('.link-panel')!==null`);
}
try {
  await call('Page.enable');await call('Runtime.enable');await call('Fetch.enable',{patterns:[{urlPattern:'http*',requestStage:'Request'}]});
  await call('Emulation.setTouchEmulationEnabled',{enabled:true,maxTouchPoints:1});
  const portraits=[[320,568,'dark'],[375,812,'light'],[390,844,'dark'],[430,932,'light']];
  for(const [w,h,mode] of localBasemap?portraits.slice(0,2):portraits){
    await screen(w,h); await media(mode); await open();
    await until(`document.querySelector('main.live').dataset.theme===${JSON.stringify(mode)}`);
    checkLayout(await capture(`${w}x${h}-now`));
    if(onlineOffer){
      await evaluate('window.scrollTo(0,document.documentElement.scrollHeight)');await delay(100);
      const b=(await metrics()).boxes;
      assert.ok(b['.time-bar'].bottom<=b['nav[aria-label="Views"]'].y+1,'timeline can scroll fully above fixed navigation');
      assert.ok(await evaluate(`(()=>{const e=document.querySelector('.online-choice button'),r=e.getBoundingClientRect();return e.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2));})()`),'optional map choice remains reachable without being activated');
      await evaluate('window.scrollTo(0,0)');await delay(100);
    }
    if(w===320 && !localBasemap){
      let release;
      holdFrame=new Promise(resolve=>{release=resolve;});
      await tap(earlier);
      await until("document.querySelector('.frame-status')!==null");
      await tap('.legend .more');
      await until("document.querySelector('.legend.open')!==null");
      const pending=(await metrics()).boxes;
      assert.ok(pending['.frame-status'].hit && disjoint(pending['.frame-status'],pending['.legend']));
      await tap('.legend .more');
      holdFrame=null;
      release();
      await until("!document.querySelector('.frame-status')");
    }else{
      await earlierByTouch();
    }
    checkLayout(await capture(`${w}x${h}-past`),{historical:true});
    await tap('.legend .more');await until(`document.querySelector('.legend .more').getAttribute('aria-expanded')==='true'`);
    checkLayout(await capture(`${w}x${h}-legend-open`),{historical:true});
    assert.ok(await evaluate(`(()=>{const groups=[...document.querySelectorAll('.legend .scale-choice')];return groups.length===2 && groups.every(g=>[...g.querySelectorAll('button')].every(b=>{const r=b.getBoundingClientRect();return r.width>=44 && r.height>=44 && getComputedStyle(b).borderTopWidth==='0px'}))})()`),'compact text choices have native touch targets');

    await tap('.legend .price-heading button[title="The same price always has the same colour"]');
    await until(`document.querySelector('.legend .price-heading button[aria-pressed=true]').textContent.trim()==='Fixed'`);
    await tap('.legend .price-heading button[title="Compared with the other prices shown"]');
    await until(`document.querySelector('.legend .price-heading button[aria-pressed=true]').textContent.trim()==='Relative'`);
    // The expanded legend may scroll on a short phone, but the history
    // control stays in view and the Sources action remains reachable.
    await evaluate(`document.querySelector('.legend').scrollTop=document.querySelector('.legend').scrollHeight`);
    assert.ok(await evaluate(`(()=>{const e=document.querySelector('.legend .keys button'),r=e.getBoundingClientRect();return e.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2));})()`));
    await evaluate(`document.querySelector('.legend').scrollTop=0`);
    await tap('.legend .more');await until(`document.querySelector('.legend .more').getAttribute('aria-expanded')==='false'`);
    await backByTouch();
    await open('/?zone=SE4');await until(`document.querySelector('.zone-panel')!==null`);
    checkLayout(await capture(`${w}x${h}-zone-now`),{selected:true});
    await earlierByTouch();
    checkLayout(await capture(`${w}x${h}-zone-past`),{historical:true,selected:true});
    assert.ok(await evaluate("document.querySelector('.zone-panel').innerText.includes('latest retained revisions')"));
    if(w===320){
      assert.ok(await evaluate(`(()=>{
        const panel=document.querySelector('.zone-panel');
        panel.scrollTop=panel.scrollHeight;
        return panel.scrollTop>0;
      })()`),'long history scrolls');
      const scrolled=(await metrics()).boxes;
      assert.ok(scrolled['.panel-head button'].hit && scrolled['.panel-head h2'].hit);
      assert.ok(await evaluate(`(()=>{
        const control=document.querySelector('.zone-panel .bar-choice button[aria-pressed=true]');
        control.focus();
        control.scrollIntoView({block:'start'});
        return control.getBoundingClientRect().top >= document.querySelector('.panel-head').getBoundingClientRect().bottom;
      })()`),'focused scale choice clears the sticky header');
    }
    if(w===320 && !localBasemap){
      const previous=await evaluate("document.querySelector('.panel-head h2').textContent");
      const other='.zone-marker:not([data-zone="SE4"])';
      await until(`document.querySelector('${other}') !== null`);
      await evaluate(`document.querySelector('${other}').click()`);
      await until(`document.querySelector('.panel-head h2')?.textContent !== ${JSON.stringify(previous)}`);
      const switched=(await metrics()).boxes;
      assert.ok(switched['.panel-head h2'].hit && switched['.panel-head button'].hit);
      await backByTouch();
      await call('Input.dispatchKeyEvent',{type:'keyDown',key:'Escape',code:'Escape',windowsVirtualKeyCode:27});
      await until("!document.querySelector('.zone-panel') && document.activeElement.matches('.zone-marker,.map canvas')");
      await open('/?zone=SE4');
      await closeByTouch();
    }else{
      await backByTouch();
      await closeByTouch();
    }
    await openLink();
    checkLayout(await capture(`${w}x${h}-link-now`),{selected:true});
    await earlierByTouch();
    checkLayout(await capture(`${w}x${h}-link-past`),{historical:true,selected:true});
    await backByTouch();await closeByTouch();
  }
  if(!localBasemap){
  // In landscape the existing minimum map height allows scrolling the page.
  // The actual timeline buttons remain reachable; returning to the top must
  // not put a history control or the close button behind either kind of drawer.
  for(const [w,h] of [[568,320],[812,375]]){
    await screen(w,h); await media('dark'); await open('/?zone=SE4');
    await until(`document.querySelector('.zone-panel')!==null`);
    checkLayout(await capture(`${w}x${h}-zone-now`),{selected:true,portrait:false});
    await earlierByTouch(true);
    checkLayout(await capture(`${w}x${h}-zone-past`),{historical:true,selected:true,portrait:false});
    await backByTouch(); await closeByTouch();
  }
  // Rotating a phone with an open connection must keep the selection and
  // the history action usable with either landscape drawer geometry.
  await screen(430,932); await open(); await openLink();
  for(const [w,h] of [[568,320],[812,375]]){
    await screen(w,h); await until(`document.querySelector('.link-panel')!==null && innerWidth===${w}`);
    checkLayout(await capture(`${w}x${h}-link-now`),{selected:true,portrait:false});
    await earlierByTouch(true);
    checkLayout(await capture(`${w}x${h}-link-past`),{historical:true,selected:true,portrait:false});
    await backByTouch();
  }
  await closeByTouch();
  // Ordinary desktop rendering retains the original geometry and interaction.
  await call('Emulation.setTouchEmulationEnabled',{enabled:false});
  await screen(1440,900,false);await media('light');await open('/?zone=SE4');await delay(250);
  await capture('desktop-zone-now');await evaluate(`document.querySelector(${JSON.stringify(earlier)}).click()`);await until(`document.querySelector('.past-note')!==null`);await delay(250);const desktop=await capture('desktop-zone-past');
  assert.ok(disjoint(desktop.boxes['.past-note'],desktop.boxes['.time-bar button:last-child']));
  assert.ok(desktop.boxes['.time-bar button:last-child'].hit);
  await evaluate(`document.querySelector('.time-bar button:last-child').focus()`);
  await call('Input.dispatchKeyEvent',{type:'keyDown',key:'Enter',code:'Enter',windowsVirtualKeyCode:13,text:'\r'});
  await call('Input.dispatchKeyEvent',{type:'keyUp',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
  await until(`document.querySelector('.past-note')===null`);
  }
  assert.deepEqual(foreign,[]);assert.deepEqual(exceptions,[]);
  console.log(onlineOffer?'NOTE 320/375px with optional detailed-map privacy notice: map remains useful, timeline reachable by scrolling, no online requests.':localBasemap?'NOTE 320/375px with local detailed map and its attribution: historical timeline, legend and both drawers remain reachable.':'NOTE Mobile (320/375/390/430 portrait, 568/812 landscape): historical timeline, legend, zone and link drawers, navigation and native touch controls fit; desktop keyboard works.');
}finally{ws.close();}
