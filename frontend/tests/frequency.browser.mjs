// Actual Chromium synchronous-grid frequency checks; synthetic values and registered metadata only. Every foreign request is blocked.
import assert from 'node:assert/strict';
import catalog from '../src/dashboard/source-catalog.json' with {type:'json'};
const [debug, app] = process.argv.slice(2,4).map(s => new URL(s));
for (const url of [debug, app]) assert.equal(url.hostname, '127.0.0.1');
const hour = 3600000, now = Date.parse('2027-01-01T10:00:00Z');
const iso = ms => new Date(ms).toISOString();
const prices = { SE_1:11, SE_2:12, SE3:43, SE4:84, DK_1:95, DK2:96, DE_LU:101, FI:21, NO_1:55, GB:78, IE_SEM:89, IS:66 };
const credit = { id:'invented', attribution:'Invented test source', terms:'https://example.invalid/terms', source:'https://example.invalid/' };
const readings=[['NSA','Nordic grid','rebase-svk',50.02],['CESA','Continental grid','rebase-mavir',49.71],['GBSA','British grid','rebase-bmrs',50.13],['ISA','Irish grid','rebase-eirgrid',49.84]];
const source=id=>catalog.find(row=>row.provider===id&&row.series==='frequency').credit;
const liveSamples=(hz)=>[43,31,9,1].map((s,i)=>({at:iso(now-s*1000),hz:hz+i*.001}));
let mode='fresh',frequencyRequests=0;
const frequency=()=>{frequencyRequests++;return {mode:'private-live-frequency',generated_at:iso(now),next_change_ms:900000,areas:readings.map(([id,,provider,hz])=>{let samples=liveSamples(hz),latest={at:iso(now-1000),hz};if(id==='CESA'&&mode==='missing')return {id,status:'unavailable',samples:[],latest:null};if(id==='CESA'&&mode==='old')return {id,status:'ok',samples:[{at:iso(now-300000),hz}],latest:{at:iso(now-300000),hz}};return {id,status:id==='CESA'&&mode==='stale'?'stale':'ok',samples,latest};}),sources:readings.filter(([id])=>!(mode==='missing'&&id==='CESA')).map(([,,provider])=>source(provider))};};
const points = value => Array.from({length:24}, (_,i) => ({start:iso(now+(i-24)*hour),end:iso(now+(i-23)*hour),value}));
const series = value => ({status:'ok',source:'svk',points:points(value)});
const border = (a,b,mw,max,at) => ({a,b,flow:{at,mw,source:'svk'},flow_status:'ok',capacity_kind:'nordic',capacity_now:{at,a_to_b:max,b_to_a:max},capacity_at_flow:{at,a_to_b:max,b_to_a:max}});
const europe = query => {
  const at = query.get('at') ?? iso(now);
  return {mode:'private-live-europe',generated_at:iso(now),next_change_ms:900000,at:query.get('at'),progress:{keyed:true,read:9,failed:0,total:9},
    zones:Object.entries(prices).map(([id,value]) => ({id,label:id,longitude:0,latitude:0,status:'ok',price:{start:at,end:iso(Date.parse(at)+hour),value}})),
    borders:[border('SE_1','SE_2',2000,4000,at),border('SE_2','SE3',5000,6250,at),border('SE3','SE4',3800,4000,at),border('FI','SE3',-120,1200,at)],
    series_zone:query.get('zone'),series:points(84),flow_series:[{a:'SE3',b:'SE4',points:points(3800)}],
    sources:[credit],rates:[],historical_frequency:{at,areas:readings.map(([id,,provider,hz])=>({id,sample:id==='CESA'&&mode==='historic-missing'?null:{at:iso(Date.parse(at)+(mode==='historic-future'?1000:-5000)),hz:hz-.1,source:source(provider)}}))}};
};
const responses = {
  '/api/v1/live/europe': europe,
  '/api/v1/live/se': () => ({refreshing:false,mode:'private-live',generated_at:iso(now),next_change_ms:900000,zones:Object.entries(prices).filter(([id])=>/^SE/.test(id)).map(([id,value])=>({id,price:series(value),load:series(6000)})),flow_status:'ok',fingrid_status:null,energinet_status:'ok',capacity_status:'ok',links:[],settlement:[],monthly_status:'ok',monthly_use:null,sources:[credit]}),
  '/api/v1/live/production': query => ({next_change_ms:900000,zone:query.get('zone'),generation_name:'Invented source',generation_note:null,sources:[credit],generation_status:'ok',consumption_status:'ok',generation:[{type:'nuclear',points:points(6400)}],consumption:[{type:'load',points:points(6000)}]}),
  '/api/v1/live/usual': query => ({mode:'private-live-usual',next_change_ms:900000,zone:query.get('zone'),reading:false,source:null,types:[]}),
  '/api/v1/live/frequency': frequency,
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
    if(url.pathname==='/api/v1/live/frequency'&&mode==='failed'){await call('Fetch.fulfillRequest',{requestId,responseCode:503,responseHeaders:[{name:'Content-Type',value:'application/json'}],body:Buffer.from(JSON.stringify({code:'database_unavailable',message:'Invented frequency failure'})).toString('base64')});return;}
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
const chip='.topbar .frequency-chip';
const hist='.topbar .historical-frequency';
const local='.inspector .frequency-chip';
const text=selector=>evaluate(`document.querySelector(${JSON.stringify(selector)})?.textContent??''`);
async function measured(selector,id,hz){
  await until(`document.querySelector(${JSON.stringify(selector)})?.dataset.area===${JSON.stringify(id)} && document.querySelector(${JSON.stringify(selector+' summary strong')})?.textContent.includes(${JSON.stringify(hz.toFixed(2)+' Hz')})`);
  assert.ok(await evaluate(`(()=>{const e=document.querySelector(${JSON.stringify(selector+' .name')});return e.getClientRects().length&&getComputedStyle(e).display!=='none';})()`),'grid name always visible');
}
async function choose(selector,id){await evaluate(`(()=>{const t=document.querySelector(${JSON.stringify(selector+' select')});t.value=${JSON.stringify(id)};t.dispatchEvent(new Event('change',{bubbles:true}));})()`);}
async function toggleChip(selector,touch){if(touch)await tap(selector+' summary');else await evaluate(`document.querySelector(${JSON.stringify(selector+' summary')}).click()`);}
const selectZone=id=>evaluate(`(()=>{const e=document.querySelector('select[aria-label="Select bidding zone"]');e.value=${JSON.stringify(id)};e.dispatchEvent(new Event('change',{bubbles:true}));})()`);
const zoneAreas=[['SE4','NSA',50.02],['DE_LU','CESA',49.71],['GB','GBSA',50.13],['IE_SEM','ISA',49.84]];
try{
 await call('Page.enable');await call('Runtime.enable');await call('Fetch.enable',{patterns:[{urlPattern:'http*',requestStage:'Request'}]});await call('Page.addScriptToEvaluateOnNewDocument',{source:`Date.now=()=>${now}`});
 for(const [w,h,touch] of [[1440,900,false],[320,568,true],[390,844,true]]){
   await screen(w,h,touch);await call('Emulation.setTouchEmulationEnabled',{enabled:touch,maxTouchPoints:1});await media(w===320?'light':'dark');
   mode='fresh';await open('/');await measured(chip,'NSA',50.02);
   // Overview can choose all four grids without more provider/API reads.
   const reads=frequencyRequests;
   if(touch)await toggleChip(chip,touch);else {
     await evaluate(`document.querySelector('${chip} summary').focus()`);
     await call('Input.dispatchKeyEvent',{type:'keyDown',key:'Enter',code:'Enter',windowsVirtualKeyCode:13,text:'\r'});
     await call('Input.dispatchKeyEvent',{type:'keyUp',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
   }
   await until(`document.querySelector('${chip}').open`);
   assert.ok(await evaluate(`(()=>{const e=document.querySelector('${chip} select'),r=e.getBoundingClientRect();return e.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2));})()`),'overview picker is reachable, not hidden under map');
   for(const [id,name,provider,hz] of readings){await choose(chip,id);await measured(chip,id,hz);assert.match(await text(chip+' .frequency-popover'),new RegExp(source(provider).attribution.slice(0,12)));assert.match(await text(chip+' .frequency-popover'),/Measured.*s ago/);assert.ok(await evaluate(`document.querySelector('${chip} .frequency-popover svg')?.dataset.gaps==='1'`));}
   assert.equal(frequencyRequests,reads,'changing overview grid reuses the already-loaded four-area response');
   const bounds=await evaluate(`(()=>{const r=document.querySelector('${chip} .frequency-popover').getBoundingClientRect();return {left:r.left,right:r.right,width:innerWidth};})()`);assert.ok(bounds.left>=0&&bounds.right<=bounds.width+1);
   const ax=await call('Accessibility.getFullAXTree');assert.ok(ax.nodes.some(n=>n.name?.value.includes('Irish grid frequency 49.84 Hz measured')));
   // Each selected Areas zone immediately follows its own grid while the
   // overview remains independent. No extra frequency requests on selection.
   await open('/?view=area&zone=SE4');await measured(chip,'NSA',50.02);await measured(local,'NSA',50.02);
   await until(`document.querySelector('select[aria-label="Select bidding zone"]')?.options.length>10`);
   const byZoneReads=frequencyRequests;
   for(const [zone,id,hz] of zoneAreas){await selectZone(zone);await measured(chip,id,hz);await measured(local,id,hz);assert.match(await text(local+' summary'),/Measured/);assert.equal(await evaluate(`document.querySelector('${chip} select')`),null);}
   assert.equal(frequencyRequests,byZoneReads);
   await selectZone('IS');await until(`document.querySelector('${chip}')?.dataset.area==='unsupported' && document.querySelector('${local}')?.dataset.area==='unsupported'`);assert.match(await text(chip+' summary'),/— HzUnsupported/);assert.doesNotMatch(await text(chip+' summary'),/50.02/);
   // A selected map drawer follows the same scope as its header.
   await open('/?zone=DE_LU');await measured(chip,'CESA',49.71);await measured('.zone-panel .frequency-chip','CESA',49.71);
   assert.ok(await evaluate('document.documentElement.scrollWidth<=document.documentElement.clientWidth'));
   for(const [state,label] of [['old','Old sample'],['stale','Refresh failed'],['missing','Unavailable']]){
      mode=state;await open('/?view=area&zone=DE_LU');await until(`document.querySelector('${chip}')?.dataset.frequencyState===${JSON.stringify(label)}`);
      assert.match(await text(chip+' summary'),new RegExp(label));
      if(state==='missing')assert.match(await text(chip+' summary'),/— Hz/);else {assert.match(await text(chip+' summary'),/49.71 Hz/);assert.match(await text(local+' summary'),/Measured/);}
      assert.doesNotMatch(await text(chip+' summary'),/50.02 Hz/);
      await toggleChip(chip,touch);await until(`document.querySelector('${chip}').open`);
      if(state==='old')assert.match(await text(chip+' .frequency-popover'),/5 min ago.*older than two minutes/s);
      if(state==='missing')assert.match(await text(chip+' .frequency-popover'),/No usable measured sample/);
   }
   mode='failed';await open('/?view=area&zone=DE_LU');await until(`document.querySelector('${chip}')?.dataset.frequencyState==='Unavailable'`);await toggleChip(chip,touch);await until(`document.querySelector('${chip}').open`);assert.match(await text(chip+' .frequency-popover'),/Frequency refresh failed. No measured sample/);
   mode='fresh';const at=iso(now-hour);
   for(const [zone,id,hz] of zoneAreas){await open('/?view=area&zone='+zone+'&at='+encodeURIComponent(at));await measured(hist,id,hz-.1);await until(`document.querySelector('.inspector .historical-frequency')?.textContent.includes(${JSON.stringify((hz-.1).toFixed(2)+' Hz')})`);assert.match(await text(hist+' summary'),/then/);}
   for(const failure of ['historic-missing','historic-future']){mode=failure;await open('/?view=area&zone=DE_LU&at='+encodeURIComponent(at));await until(`document.querySelector('${hist} .frequency-unavailable')!==null`);assert.doesNotMatch(await text(hist+' summary'),/49.71 Hz|49.61 Hz|50.02 Hz/);}
   mode='fresh';await open('/?view=area&zone=GB&at='+encodeURIComponent(iso(now+900000)));await until(`document.querySelector('${chip}')?.dataset.frequencyState==='Future'`);assert.match(await text(chip+' summary'),/British grid.*— HzFuture/s);assert.equal(await evaluate(`document.querySelector('${local}')`),null);
 }
 await screen(1440,900,false);await call('Emulation.setTouchEmulationEnabled',{enabled:false});await open('/?view=history&zone=IE_SEM');await measured(chip,'ISA',49.84);
 await open('/?view=wall');await measured('.wall-panel .frequency-chip','NSA',50.02);
 assert.deepEqual(foreign,[]);assert.deepEqual(exceptions,[]);console.log('NOTE Frequency: four actual grid labels (including narrow touch), overview selection, selected Areas/Map/History/wall scope, no extra reads, exact source and sample timestamps, sparse gaps, stale/old/missing/unsupported, historical and future non-substitution.');
}finally{ws.close();}
