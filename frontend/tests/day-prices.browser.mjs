// Real Chromium: retain the selected zone's day-price histogram across
// delayed, superseded or failed historical frame requests. All values are
// invented and the clock is fixed so tests work around midnight and in CI.
import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';
const [debug,app]=process.argv.slice(2,4).map(s=>new URL(s));
for(const url of [debug,app])assert.equal(url.hostname,'127.0.0.1');
const hour=3600000, day=24*hour, now=Date.parse('2026-12-15T12:15:00Z'), hourNow=Math.floor(now/hour)*hour, midnight=Date.parse('2026-12-15T00:00:00+01:00');
const iso=ms=>new Date(ms).toISOString();
const offset=ms=>Math.floor((ms-midnight)/day);
const dateOf=ms=>new Intl.DateTimeFormat('en-GB',{timeZone:'Europe/Stockholm',dateStyle:'medium'}).format(ms);
const price=(zone,offset)=> (zone==='SE4'?100:700)-offset*40;
const dayPoints=(zone,n)=>Array.from({length:24},(_,i)=>{const start=midnight+n*day+i*hour;return {start:iso(start),end:iso(start+hour),value:i===5?0:price(zone,n)+i};});
const points=value=>Array.from({length:24},(_,i)=>{const start=hourNow+(i-24)*hour;return {start:iso(start),end:iso(start+hour),value};});
const series=value=>({status:'ok',source:'svk',points:points(value)});
const credit={id:'svk',attribution:'Invented test source',terms:'https://example.invalid/terms',source:'https://example.invalid/'};
const prices={SE_1:11,SE_2:12,SE3:43,SE4:84,DK_1:95,DK2:96,DE_LU:101,FI:21,NO_1:55};
const europe=(query,{empty=false,revision=0,priceShift=0}={})=>{
  const at=query.get('at'),selected=query.get('zone'), instant=at?Date.parse(at):hourNow,n=offset(instant);
  let readings=at?dayPoints(selected,n):[...dayPoints(selected,0),...dayPoints(selected,1)];
  if(revision)readings=readings.map((r,i)=>i===0?{...r,value:r.value+revision}:r);
  return {mode:'private-live-europe',generated_at:iso(now),next_change_ms:900000,at,progress:{keyed:true,read:9,failed:0,total:9},
    zones:Object.entries(prices).map(([id,value])=>({id,label:id,longitude:0,latitude:0,status:empty?'none':'ok',price:empty?null:{start:iso(instant),end:iso(instant+hour),value:value+priceShift}})),
    borders:[],series_zone:selected,series:empty?[]:readings,flow_series:[],sources:[credit],rates:[]};
};
const responses={
  '/api/v1/live/europe':europe,
  '/api/v1/live/se':()=>({refreshing:false,mode:'private-live',generated_at:iso(now),next_change_ms:900000,zones:Object.entries(prices).filter(([id])=>/^SE/.test(id)).map(([id,value])=>({id,price:series(value),load:series(6000)})),flow_status:'ok',fingrid_status:null,energinet_status:'ok',capacity_status:'ok',links:[],settlement:[],monthly_status:'ok',monthly_use:null,sources:[credit]}),
  '/api/v1/live/production':query=>({next_change_ms:900000,zone:query.get('zone'),generation_name:'Invented source',generation_note:null,sources:[credit],generation_status:'ok',consumption_status:'ok',generation:[],consumption:[]}),
  '/api/v1/live/usual':query=>({mode:'private-live-usual',next_change_ms:900000,zone:query.get('zone'),reading:false,source:null,types:[]}),
  '/api/v1/live/frequency':()=>({next_change_ms:900000,areas:[{id:'NSA',status:'ok',latest:{at:iso(now),hz:50.02},samples:[]}]}),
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
const held=[], requests=[];
let hold=false;
const reply=async(requestId,body,status=200)=>{
  await call('Fetch.fulfillRequest',{requestId,responseCode:status,responseHeaders:[{name:'Content-Type',value:'application/json'},{name:'Cache-Control',value:'no-store'}],body:Buffer.from(JSON.stringify(body)).toString('base64')});
};
ws.addEventListener('message',event=>{
  const m=JSON.parse(event.data);
  if(m.id){replies.get(m.id)?.(m);replies.delete(m.id);return;}
  if(m.method==='Runtime.exceptionThrown'){exceptions.push(m.params.exceptionDetails);return;}
  if(m.method!=='Fetch.requestPaused')return;
  const {requestId,request}=m.params,url=new URL(request.url);
  async function intercept(){
    if(url.origin!==app.origin){foreign.push(url.origin);await call('Fetch.failRequest',{requestId,errorReason:'BlockedByClient'});return;}
    if(url.pathname.startsWith('/api/v1/'))requests.push({path:url.pathname,at:url.searchParams.get('at'),zone:url.searchParams.get('zone')});
    if(url.pathname==='/api/v1/live/changes'){await call('Fetch.fulfillRequest',{requestId,responseCode:503});return;}
    if(hold&&url.pathname==='/api/v1/live/europe'&&url.searchParams.has('at')){held.push({requestId,query:url.searchParams});return;}
    const response=responses[url.pathname];
    if(!response){await call('Fetch.continueRequest',{requestId});return;}
    await reply(requestId,response(url.searchParams));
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
async function open(path='/?zone=SE4'){
  hold=false;held.length=0;await call('Page.navigate',{url:new URL(path,app).href});
  await until(`document.querySelector('.zone-panel .chart svg')!==null && document.querySelector('.zone-panel .now').textContent.includes('84')`);
}
const range='.time-scrubber input', chart='.zone-panel .chart', widget='.day-prices';
async function setHour(hours){
  await evaluate(`(()=>{const e=document.querySelector(${JSON.stringify(range)});e.value=String(-${hours});e.dispatchEvent(new Event('input',{bubbles:true}));})()`);
  await until(`Number(document.querySelector(${JSON.stringify(range)}).value)===-${hours}`);
}
async function dragTo(hours){
  const point=await evaluate(`(()=>{const e=document.querySelector(${JSON.stringify(range)}),r=e.getBoundingClientRect(),thumb=18*r.width/e.offsetWidth;return {from:{x:r.left+thumb/2+(1+Number(e.value)/-Number(e.min))*(r.width-thumb),y:r.top+r.height/2},to:{x:r.left+thumb/2+(1-${hours}/-Number(e.min))*(r.width-thumb),y:r.top+r.height/2}}})()`);
  await call('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[{...point.from,id:1}]});
  await call('Input.dispatchTouchEvent',{type:'touchMove',touchPoints:[{...point.to,id:1}]});
  await call('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});
  const actual=await evaluate(`-Number(document.querySelector(${JSON.stringify(range)}).value)`);
  assert.ok(Math.abs(actual-hours)<=2,`native touch slider selected ${actual}h near ${hours}h`);
  return actual;
}
const historicalReads=()=>requests.filter(r=>r.path==='/api/v1/live/europe'&&r.at!==null).length;
const europeReads=()=>requests.filter(r=>r.path==='/api/v1/live/europe').length;
async function waitHeld(hours,zone='SE4'){
  const at=iso(hourNow-hours*hour);
  for(let i=0;i<100;i++){const found=held.find(h=>h.query.get('at')===at&&h.query.get('zone')===zone);if(found)return found;await delay(60);}
  throw Error(`Missing held request ${hours}h ${zone}: ${held.map(x=>x.query.toString()).join(';')}`);
}
async function release(h,options={}){
  const i=held.indexOf(h);assert.ok(i>=0);held.splice(i,1);
  if(options.fail)await reply(h.requestId,{code:'database_unavailable',message:'Invented price frame error.'},503);
  else await reply(h.requestId,europe(h.query,options));
}
const chartText=()=>evaluate(`document.querySelector(${JSON.stringify(chart)})?.textContent??''`);
const markerX=label=>evaluate(`(()=>{const root=document.querySelector(${JSON.stringify(chart)}),e=[...root.querySelectorAll('svg text')].find(t=>t.textContent===${JSON.stringify(label)});if(!e)return null;const r=e.getBoundingClientRect();return r.x+r.width/2-root.getBoundingClientRect().x;})()`);
const metric=()=>evaluate(`(()=>{const e=document.querySelector(${JSON.stringify(chart)}),s=document.querySelector('.chart-slot')??e,b=s?.getBoundingClientRect();return {exists:!!e,same:e===window.priceChart,svgSame:e?.querySelector('svg')===window.priceSvg,x:b?.x,y:b?.y,w:b?.width,h:b?.height,chartDay:document.querySelector(${JSON.stringify(widget)})?.dataset.day,zone:document.querySelector(${JSON.stringify(widget)})?.dataset.zone,scroll:document.documentElement.scrollWidth,client:document.documentElement.clientWidth}})()`);
async function capture(name){const m=await metric();if(process.env.PRICE_CAPTURE_DIR){await writeFile(join(process.env.PRICE_CAPTURE_DIR,name+'.png'),Buffer.from((await call('Page.captureScreenshot')).data,'base64'));await writeFile(join(process.env.PRICE_CAPTURE_DIR,name+'.json'),JSON.stringify(m,null,2));}return m;}
// The ECharts SVG renderer paints price bars as filled paths. Compare only
// their shape and fill, not the moving reference line or its text.
const barExpression=`[...document.querySelectorAll('.zone-panel .chart svg path[fill]')].filter(e=>['#1f4e73','#2e6a90','#4d8299','#7d7350','#9c6232','#943a2a','#93bfe0','#b7d6ea','#d9e8ee','#f6e6b4','#f4ba77','#e48a6c'].includes(e.getAttribute('fill'))).map(e=>[e.getAttribute('d'),e.getAttribute('fill')])`;
const bars=()=>evaluate(barExpression);
const remember=()=>evaluate(`window.priceChart=document.querySelector(${JSON.stringify(chart)});window.priceSvg=window.priceChart?.querySelector('svg')`);
const tableValue=()=>evaluate(`document.querySelector('.day-prices tbody tr:first-child td')?.textContent.trim()`);
const overlay=()=>evaluate(`document.querySelector('.day-prices .chart-overlay')?.textContent.replace(/\\s+/g,' ').trim()??''`);
const checkRetained=async(name,hours,sameDay=true,previousDay=0)=>{
  const m=await capture(name);
  assert.ok(m.exists&&m.same&&m.svgSame,'previous chart and SVG instance remain mounted while the selected frame loads');
  assert.equal(m.h,150,'fixed chart height during pending frame');
  assert.equal(m.scroll,m.client,'no horizontal overflow');
  assert.match(await overlay(),new RegExp(`Loading SE4 · ${dateOf(hourNow-hours*hour)}`));
  assert.match(await overlay(),new RegExp(`Previous prices: ${dateOf(midnight+previousDay*day)}`));
  assert.ok(await evaluate(`document.querySelector('.day-prices .chart-slot .retained').inert && document.querySelector('.day-prices .retained .value-table').closest('[aria-hidden="true"]').inert`),'retained values cannot masquerade as interactive current readings');
  assert.match(await chartText(),sameDay?/Requested/:/Previous/,'marker identifies requested same day or previous date');
  return m;
};
async function exact(hours,value){
  await until(`document.querySelector('.day-prices .chart-overlay')===null && document.querySelector('.day-prices tbody tr:first-child td')?.textContent.trim()===${JSON.stringify(String(value))}`);
  assert.match(await chartText(),hours?/Shown/:/Now/);
}
try{
  await call('Page.enable');await call('Runtime.enable');await call('Fetch.enable',{patterns:[{urlPattern:'http*',requestStage:'Request'}]});
  await call('Page.addScriptToEvaluateOnNewDocument',{source:`Date.now=()=>${now}`});
  for(const [w,h,mode] of [[320,568,'dark'],[375,812,'light'],[390,844,'dark'],[430,932,'light'],[1440,900,'dark']]){
    await screen(w,h,w<700);await call('Emulation.setTouchEmulationEnabled',{enabled:w<700,maxTouchPoints:1});
    await call('Emulation.setEmulatedMedia',{features:[{name:'prefers-color-scheme',value:mode},{name:'prefers-reduced-motion',value:'reduce'}]});
    await open();
    // The day selector uses already-published prices in the Europe response;
    // switching the chart's day alone does not read any endpoint.
    const beforeDayChoice=europeReads();
    await evaluate(`document.querySelector('.zone-panel .days button:last-child').click()`);
    await until(`document.querySelector('.day-prices tbody tr:first-child td')?.textContent.trim()==='60'`);
    await evaluate(`document.querySelector('.zone-panel .days button:first-child').click()`);await exact(0,100);
    assert.equal(europeReads(),beforeDayChoice,'Today/Tomorrow uses existing delivered series, no additional Europe request');
    await remember();const before=await capture(`${w}-now`);const initialBars=await bars();assert.ok(initialBars.length>0,'actual histogram bars exist');
    const initialReads=historicalReads();hold=true;await setHour(1);const first=await waitHeld(1);assert.equal(historicalReads(),initialReads+1,'one bundled map request for the selected hour');
    const pending=await checkRetained(`${w}-pending-same-day`,1);const firstMarker=await markerX('Requested');assert.ok(firstMarker!==null);
    await setHour(2);assert.equal(historicalReads(),initialReads+1,'pending scrub does not start another same-day chart request');await release(first,{priceShift:1000});const second=await waitHeld(2);assert.equal(historicalReads(),initialReads+2,'only the second requested map frame starts, no chart-specific request');
    const superseded=await checkRetained(`${w}-superseded-same-day`,2);const secondMarker=await markerX('Requested');assert.ok(secondMarker!==null&&secondMarker<firstMarker,'same-day reference moves to the earlier requested hour');
    assert.deepEqual([superseded.x,superseded.y,superseded.w,superseded.h],[pending.x,pending.y,pending.w,pending.h],'same-day chart stays in the same position and size while scrubbing');
    assert.equal(await tableValue(),'100','superseded response did not replace confirmed data');
    assert.deepEqual(await bars(),initialBars,'intermediate map frame does not recolour or redraw retained bars');
    hold=false;await release(second);await exact(2,100);
    const loaded=await capture(`${w}-same-day-loaded`);
    assert.deepEqual([loaded.x,loaded.y,loaded.w,loaded.h],[pending.x,pending.y,pending.w,pending.h],'exact frame does not change chart bounds');
    assert.ok(loaded.same&&loaded.svgSame,'same-day reply did not recreate histogram');
    assert.deepEqual(await bars(),initialBars,'confirmed identical day preserves bar geometry and colours');
    // The title/header is stable within a few pixels when leaving live mode.
    assert.deepEqual([before.x,before.y,before.w,before.h],[pending.x,pending.y,pending.w,pending.h],'live-to-history chart bounds remain unchanged');
    await delay(250);
    hold=true;const crossHours=w===390?await dragTo(30):(await setHour(30),30);const cross=await waitHeld(crossHours);const crossPending=await checkRetained(`${w}-pending-next-day`,crossHours,false);const previousMarker=await markerX('Previous');assert.ok(previousMarker!==null);
    assert.equal(await tableValue(),'100','old table still contains its own date');
    await setHour(54);await release(cross,{priceShift:500});const latest=await waitHeld(54);
    await checkRetained(`${w}-superseded-next-day`,54,false);assert.equal(await markerX('Previous'),previousMarker,'other-day requests cannot move the retained previous marker');
    assert.equal(await tableValue(),'100','intermediate other day never becomes current');
    hold=false;await release(latest);await exact(54,180);
    const crossLoaded=await capture(`${w}-cross-day-loaded`);
    assert.deepEqual([crossLoaded.x,crossLoaded.y,crossLoaded.w,crossLoaded.h],[crossPending.x,crossPending.y,crossPending.w,crossPending.h],'cross-day answer keeps chart bounds');
    assert.ok(crossLoaded.same&&crossLoaded.svgSame,'cross-day chart updates in place');
    if(w===390){
      // Same date but genuinely changed readings must still update.
      await delay(250);hold=true;await setHour(60);const revised=await waitHeld(60);await checkRetained(`${w}-revised-pending`,60,true,-2);hold=false;await release(revised,{revision:5});await exact(60,185);
      assert.equal(await tableValue(),'185');
      await delay(250);hold=true;await setHour(78);const failed=await waitHeld(78);await checkRetained(`${w}-error-pending`,78,false,-2);hold=false;await release(failed,{fail:true});
      await until(`document.querySelector('.day-prices .chart-empty')?.textContent.includes('Invented price frame error.')`);
      const error=await capture(`${w}-error`);assert.equal(error.h,150);assert.equal(error.exists,false);
      assert.equal(await tableValue(),undefined);
      hold=true;await setHour(102);const missing=await waitHeld(102);hold=false;await release(missing,{empty:true});
      await until(`document.querySelector('.day-prices .chart-empty')?.textContent.includes('No prices kept for this day.')`);
      assert.equal((await capture(`${w}-missing`)).h,150);
      // Return to Now, then leave a historical frame in flight when selecting
      // another zone in the same mounted drawer. A late answer from SE4 must
      // not be shown under the new zone's title.
      await setHour(0);await exact(0,100);await remember();
      hold=true;await setHour(120);const zoneOld=await waitHeld(120);await checkRetained(`${w}-old-zone-pending`,120,false);
      await screen(1440,900,false);await until(`document.querySelector('.zone-marker[data-zone=SE3]')!==null`);
      await evaluate(`document.querySelector('.zone-marker[data-zone=SE3]').click()`);
      await until(`document.querySelector('.day-prices').dataset.zone==='SE3'`);
      assert.equal((await metric()).exists,false,'no SE4 chart under SE3 heading');assert.match(await overlay(),/Loading SE3/);
      await release(zoneOld);const zoneNew=await waitHeld(120,'SE3');hold=false;await release(zoneNew);await exact(120,900);
      await delay(250);hold=true;await setHour(145);const pendingNow=await waitHeld(145,'SE3');await setHour(0);await exact(0,700);
      hold=false;await release(pendingNow).catch(()=>{});await delay(200);assert.equal(await tableValue(),'700','late historical response cannot replace Now');
    }else{await setHour(0);await exact(0,100);}
  }
  assert.deepEqual(foreign,[]);assert.deepEqual(exceptions,[]);
  console.log('NOTE Day-price histogram remains mounted during delayed/superseded frames; 320/375/390/430/mobile + desktop, exact day/zone/marker, revised values, errors/missing, returning Now and reduced motion. Today/Tomorrow: 0 extra requests; two held same-day selections: exactly two required bundled map frames, no separate chart request.');
}finally{ws.close();}
