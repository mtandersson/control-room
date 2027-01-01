// Actual Area price-graph navigation, no provider calls or production data.
import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';
const [debug,app]=process.argv.slice(2,4).map(s=>new URL(s));
for(const url of [debug,app])assert.equal(url.hostname,'127.0.0.1');
const hour=3600000, quarter=hour/4, day=24*hour, now=Date.parse('2026-12-15T12:15:00Z'), midnight=Date.parse('2026-12-15T00:00:00+01:00');
const iso=ms=>new Date(ms).toISOString();
const prices={SE_1:11,SE_2:12,SE3:43,SE4:84,DK_1:95,DK2:96,DE_LU:101,FI:21,NO_1:55};
const credit={id:'fixture',attribution:'Invented stored source',terms:'https://example.invalid/terms',source:'https://example.invalid/'};
let coarseFuture=false;const futureInstant=now+quarter;
const livePoints=(zone,n)=>Array.from({length:96},(_,i)=>({start:iso(midnight+n*day+i*quarter),end:iso(midnight+n*day+(i+1)*quarter),value:i===5?0:i===7?-17:(zone==='SE4'?100:700)+i+n*100})).filter((p,i)=>i!==6 && !(coarseFuture && Date.parse(p.start)===futureInstant));
const points=value=>Array.from({length:24},(_,i)=>({start:iso(now-(24-i)*hour),end:iso(now-(23-i)*hour),value}));
const series=value=>({status:'ok',source:'svk',points:points(value)});
const euroPrice=at=>Number.isFinite(at)?1234:84;
const europe=q=>{
  const at=q.get('at'),zone=q.get('zone'),time=at?Date.parse(at):now;
  const borders=[{a:'SE3',b:'SE4',flow:{at:iso(time),mw:at?321:3800,source:'svk'},flow_status:at?'stale':'ok',capacity_kind:'nordic',capacity_now:{at:iso(time),a_to_b:at?999:4000,b_to_a:at?999:4000},capacity_at_flow:{at:iso(time),a_to_b:at?999:4000,b_to_a:at?999:4000}}];
  return {mode:'private-live-europe',generated_at:iso(now),next_change_ms:900000,at,progress:{keyed:true,read:9,failed:0,total:9},
    zones:Object.entries(prices).map(([id,value])=>({id,label:id,longitude:0,latitude:0,status:'ok',price:{start:iso(time),end:iso(time+hour),value:at?euroPrice(time):value}})),borders,series_zone:zone,
    series:[...livePoints(zone,0),...livePoints(zone,1)],flow_series:[{a:'SE3',b:'SE4',points:points(3800)}],sources:[credit],rates:[],historical_frequency:at?{at,areas:[{id:'NSA',sample:{at,hz:49.97,source:credit}},{id:'CESA',sample:null},{id:'GBSA',sample:null},{id:'ISA',sample:null}]}:undefined};
};
const stored=(q,{empty=false}={})=>{
  const from=Date.parse(q.get('from')),to=Date.parse(q.get('to')),span=to-from,zone=q.get('zone');
  const resolution=span<=48*hour?'interval':span<=7*day?'hour':'day',step=resolution==='interval'?quarter:resolution==='hour'?hour:day;
  const result=[];for(let start=from,i=0;start<to;start+=step,i++){
    const end=Math.min(to,start+step),missing=empty||i===2;
    result.push({start:iso(start),end:iso(end),value:missing?null:i===1?0:i===3?-12:77+i,source:missing?null:'fixture',partial:missing||i===4,covered_seconds:missing?0:(end-start)/1000,sample_at:missing?null:iso(start+(resolution==='interval'?0:quarter))});
  }
  if(coarseFuture && resolution==='day'){ const last=result.at(-1); if(last && Date.parse(last.start)<=futureInstant && futureInstant<Date.parse(last.end)){last.sample_at=iso(futureInstant);last.value=777;last.partial=true;last.covered_seconds=900;} }
  if(coarseFuture && resolution==='interval' && from===futureInstant){result[0].value=4321;}
  return {zone,from:iso(from),to:iso(to),resolution,points:result,sources:[credit]};
};
const storedReading=(type,mw)=>({type,mw,missing:[],estimated:false,source:credit});
const nedCredit={attribution:'Invented NED contribution',source:'https://ned.nl/',terms:'https://ned.nl/terms'};
const history=q=>({mode:'private-live-zone-history',zone:q.get('zone'),at:q.get('at'),usual:{timezone:'Europe/Stockholm',local_start:'2025-01-15',unavailable:'No samples',types:[]},hours:Array.from({length:24},(_,i)=>{
  const end=Date.parse(q.get('at'))-(23-i)*hour; return {start:iso(end-hour),end:iso(end),comparable:true,generation:[{...storedReading('solar',2222),source:nedCredit}],load:storedReading('load',3582.007),storage:[],flows:[{a:'SE3',b:'SE4',mw:1290.355,source:credit,estimated:false}],missing:[]};})});
const responses={
 '/api/v1/live/europe':europe,'/api/v1/live/price-chart':stored,'/api/v1/live/zone-history':history,
 '/api/v1/live/se':()=>({refreshing:false,mode:'private-live',generated_at:iso(now),next_change_ms:900000,zones:Object.entries(prices).filter(([id])=>/^SE/.test(id)).map(([id,value])=>({id,price:series(value),load:series(6000)})),flow_status:'ok',fingrid_status:null,energinet_status:'ok',capacity_status:'ok',links:[],settlement:[],monthly_status:'ok',monthly_use:null,sources:[credit]}),
 '/api/v1/live/production':q=>({next_change_ms:900000,zone:q.get('zone'),generation_name:'Invented source',generation_note:null,sources:[credit],generation_status:'ok',consumption_status:'ok',generation:[{type:'nuclear',points:points(6400)}],consumption:[{type:'load',points:points(6000)}]}),
 '/api/v1/live/usual':q=>({mode:'private-live-usual',next_change_ms:900000,zone:q.get('zone'),reading:false,source:null,types:[]}),
 '/api/v1/live/frequency':()=>({next_change_ms:900000,areas:[{id:'NSA',status:'ok',latest:{at:iso(now),hz:50.02},samples:[]}]})
};
const target=(await(await fetch(new URL('/json',debug))).json()).find(p=>p.type==='page');assert.ok(target);
const ws=new WebSocket(target.webSocketDebuggerUrl);await new Promise((ok,fail)=>{ws.addEventListener('open',ok,{once:true});ws.addEventListener('error',fail,{once:true});});
let id=0;const replies=new Map(),requests=[],foreign=[],exceptions=[],held=[];let holdChart=false,holdHistory=false;
async function call(method,params={}){const key=++id;const promise=new Promise((ok,fail)=>{const timeout=setTimeout(()=>{replies.delete(key);fail(Error(`CDP timeout: ${method}`));},15000);replies.set(key,reply=>{clearTimeout(timeout);reply.error?fail(Error(JSON.stringify(reply.error))):ok(reply.result);});});ws.send(JSON.stringify({id:key,method,params}));return promise;}
const reply=(requestId,body,status=200)=>call('Fetch.fulfillRequest',{requestId,responseCode:status,responseHeaders:[{name:'Content-Type',value:'application/json'},{name:'Cache-Control',value:'no-store'}],body:Buffer.from(JSON.stringify(body)).toString('base64')});
ws.addEventListener('message',event=>{const m=JSON.parse(event.data);if(m.id){replies.get(m.id)?.(m);replies.delete(m.id);return;}if(m.method==='Runtime.exceptionThrown'){exceptions.push(m.params.exceptionDetails);return;}if(m.method!=='Fetch.requestPaused')return;
 const {requestId,request}=m.params,url=new URL(request.url);async function intercept(){if(url.origin!==app.origin){foreign.push(url.origin);await call('Fetch.failRequest',{requestId,errorReason:'BlockedByClient'});return;}if(url.pathname.startsWith('/api/v1/'))requests.push({path:url.pathname,q:Object.fromEntries(url.searchParams)});if(url.pathname==='/api/v1/live/changes'){await call('Fetch.fulfillRequest',{requestId,responseCode:503});return;}if(holdChart&&url.pathname==='/api/v1/live/price-chart'||holdHistory&&url.pathname==='/api/v1/live/europe'&&url.searchParams.has('at')){held.push({requestId,path:url.pathname,q:url.searchParams});return;}const f=responses[url.pathname];if(f)await reply(requestId,f(url.searchParams));else await call('Fetch.continueRequest',{requestId});}void intercept().catch(error=>{if(!/Invalid InterceptionId|Invalid requestId/i.test(String(error)))exceptions.push(String(error));});});
async function evaluate(expression){const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;}
const delay=ms=>new Promise(ok=>setTimeout(ok,ms));
async function until(expression){for(let i=0;i<120;i++){if(await evaluate(expression).catch(()=>false))return;await delay(80);}throw Error(`Timed out: ${expression}\nPage: ${await evaluate('document.body.innerText.slice(0,2000)')}`);}
async function waitHeld(path,predicate=()=>true){for(let i=0;i<120;i++){const item=held.find(h=>h.path===path&&predicate(h.q));if(item)return item;await delay(50);}throw Error(`Missing held ${path}: ${held.map(h=>h.path+"?"+h.q).join("; ")} ; selected=${await selected()}`);}
async function release(item,result,status=200){held.splice(held.indexOf(item),1);try{await reply(item.requestId,result,status);}catch(e){if(!/Invalid InterceptionId|Invalid requestId/.test(String(e)))throw e;}}
const chart='.area-price-navigator .chart', widget='.area-price-navigator', select='select[aria-label="Select price observation"]';
const text=selector=>evaluate(`document.querySelector(${JSON.stringify(selector)})?.textContent??''`);
const selected=()=>evaluate(`document.querySelector('.selected-time')?.dataset.at??null`);
const chartCalls=()=>requests.filter(r=>r.path==='/api/v1/live/price-chart');
const frameCalls=()=>requests.filter(r=>r.path==='/api/v1/live/europe'&&r.q.at);
const historyCalls=()=>requests.filter(r=>r.path==='/api/v1/live/zone-history');
async function press(el){await evaluate(`document.querySelector(${JSON.stringify(el)}).click()`);}
async function range(days){await evaluate(`[...document.querySelectorAll('${widget} .ranges button')].find(b=>b.textContent===${JSON.stringify(days+'d')}).click()`);await until(`document.querySelector('${widget}').dataset.range===${JSON.stringify(String(days))}`);}
async function action(label){await evaluate(`[...document.querySelectorAll('${widget} button')].find(b=>b.textContent===${JSON.stringify(label)}).click()`);}
async function open(){holdChart=false;holdHistory=false;await call('Page.navigate',{url:new URL('/?zone=SE4&view=area',app).href});await until(`document.querySelector('${chart} svg')!==null && document.querySelector('.inspector .chart-head strong')?.textContent==='84' && document.querySelector('${select}')?.options.length>10`);}
async function screen(w,h,touch){await call('Emulation.setDeviceMetricsOverride',{width:w,height:h,deviceScaleFactor:1,mobile:touch});await call('Emulation.setTouchEmulationEnabled',{enabled:touch,maxTouchPoints:1});}
async function locateBar(index){return evaluate(`(()=>{const e=document.querySelector('${chart}');e.scrollIntoView({block:'center'});const fills=['#1f4e73','#2e6a90','#4d8299','#7d7350','#9c6232','#943a2a','#93bfe0','#b7d6ea','#d9e8ee','#f6e6b4','#f4ba77','#e48a6c'];const bars=[...e.querySelectorAll('svg path[fill]')].filter(p=>fills.includes(p.getAttribute('fill'))).map(p=>p.getBoundingClientRect()).filter(r=>r.width>0&&r.height>0).sort((a,b)=>a.x-b.x);const r=bars[${index}];return {x:r.x+r.width/2,y:r.y+r.height/2,count:bars.length};})()`);}
async function locate(fraction){return evaluate(`(()=>{const e=document.querySelector('${chart}');e.scrollIntoView({block:'center'});const r=e.getBoundingClientRect();return {x:r.x+44+${fraction}*(r.width-56),y:r.y+100};})()`);}
async function tapPoint(p,touch){if(touch){await call('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[{...p,id:1}]});await call('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});}else{await call('Input.dispatchMouseEvent',{type:'mouseMoved',...p});await call('Input.dispatchMouseEvent',{type:'mousePressed',...p,button:'left',clickCount:1});await call('Input.dispatchMouseEvent',{type:'mouseReleased',...p,button:'left',clickCount:1});}}
async function drag(a,b,touch){const start=await locate(a),end=await locate(b);if(touch){await call('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[{...start,id:1}]});for(let i=1;i<=5;i++)await call('Input.dispatchTouchEvent',{type:'touchMove',touchPoints:[{x:start.x+(end.x-start.x)*i/5,y:start.y,id:1}]});await call('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});}else{await call('Input.dispatchMouseEvent',{type:'mouseMoved',...start});await call('Input.dispatchMouseEvent',{type:'mousePressed',...start,button:'left',buttons:1,clickCount:1});for(let i=1;i<=5;i++)await call('Input.dispatchMouseEvent',{type:'mouseMoved',x:start.x+(end.x-start.x)*i/5,y:start.y,button:'left',buttons:1});await call('Input.dispatchMouseEvent',{type:'mouseReleased',...end,button:'left',clickCount:1});}}
async function observe(value){await evaluate(`(()=>{const e=document.querySelector('${select}');e.value=${JSON.stringify(value)};e.dispatchEvent(new Event('change',{bubbles:true}));})()`);}
async function ready(resolution){await until(`document.querySelector('${widget}').dataset.resolution===${JSON.stringify(resolution)} && document.querySelector('${widget} .chart-slot').getAttribute('aria-busy')==='false' && document.querySelector('${select}')!==null`);}
const size=()=>evaluate(`(()=>{const e=document.querySelector('${widget} .chart-slot'),r=e.getBoundingClientRect();return {h:r.height,w:r.width,scroll:document.documentElement.scrollWidth,client:document.documentElement.clientWidth};})()`);
async function capture(name){if(process.env.AREA_CAPTURE_DIR)await writeFile(join(process.env.AREA_CAPTURE_DIR,name+'.png'),Buffer.from((await call('Page.captureScreenshot')).data,'base64'));}
async function nav(name,touch){if(touch){await press('.nav-toggle');await until(`!document.querySelector('#view-options').hidden`);await evaluate(`[...document.querySelectorAll('#view-options button')].find(b=>b.textContent===${JSON.stringify(name)}).click()`);}else await evaluate(`[...document.querySelectorAll('nav button')].find(b=>b.textContent===${JSON.stringify(name)}).click()`);}
try{
 await call('Page.enable');await call('Runtime.enable');await call('Fetch.enable',{patterns:[{urlPattern:'http*',requestStage:'Request'}]});await call('Page.addScriptToEvaluateOnNewDocument',{source:`Date.now=()=>${now}`});
 for(const [w,h,touch] of [[1440,900,false],[320,568,true],[375,812,true],[390,844,true],[430,932,true],[812,375,true]]){
   await screen(w,h,touch);await call('Emulation.setEmulatedMedia',{features:[{name:'prefers-color-scheme',value:w===375?'light':'dark'},{name:'prefers-reduced-motion',value:'reduce'}]});await open();await ready('interval');
   assert.equal(await selected(),null);assert.equal(await evaluate(`document.querySelector('${widget} .ranges button[aria-pressed=true]').textContent`),'1d');assert.ok(await evaluate(`document.querySelector('.time-scrubber')===null`));
   assert.equal((await size()).scroll,(await size()).client,'no horizontal overflow');await capture(`${w}-initial`);
   // A real native click on a 30-day mean selects that bar's first actual
   // sample, not the mean itself. The range request is independent of selection.
   const startCalls=chartCalls().length;holdChart=true;await range(30);const pending=await waitHeld('/api/v1/live/price-chart');
   const before=await size();assert.equal(before.h,230);assert.equal(await evaluate(`document.querySelector('${widget} .chart-interaction').inert`),true);assert.match(await text(`${widget} .chart-overlay`),/Previous range/);
   const replyData=stored(pending.q);holdChart=false;await release(pending,replyData);await ready('day');assert.equal(chartCalls().length,startCalls+1);assert.equal(await selected(),null);
   const coarse=replyData.points[10];const pointIndex=replyData.points.filter(p=>p.value!==null).indexOf(coarse);
   holdHistory=true;const oldHistory=historyCalls().length,beforeHistory=frameCalls().length;const tapAt=await locateBar(pointIndex);assert.equal(tapAt.count,replyData.points.filter(p=>p.value!==null).length);await tapPoint({x:tapAt.x,y:tapAt.y},touch);const frame=await waitHeld('/api/v1/live/europe',q=>q.get('at')===coarse.sample_at);assert.equal(await selected(),coarse.sample_at);assert.equal(frame.q.get('stored_only'),'true','Area history never requests missing-flow provider repair');
   assert.equal(await text('.inspector .chart-head strong'),'—');assert.ok(await evaluate(`document.querySelector('.area-flows')===null && document.querySelector('.area-history')!==null`));
   holdHistory=false;await release(frame,europe(frame.q));await until(`document.querySelector('.inspector .chart-head strong')?.textContent==='1,234' && document.querySelector('.area-flows').textContent.includes('321') && document.querySelector('.area-history').textContent.includes('2,222')`);
   await until(`document.querySelector('.area-history .exchange .net')?.textContent.includes('-1,290.4')`);
   assert.match(await text('.area-history .exchange .net'), /^-1,290\.4\s*MW$/);
   assert.match(await text('.area-history .exchange .residual strong'), /^-69\.7 MW$/);
   assert.match(await text('.area-history .totals'), /Import\s*1,290\.355/);
   assert.ok(await evaluate(`(()=>{const e=document.querySelector('.inspector'),f=e.querySelector('.source-footer');return !!f && e.lastElementChild===f && !e.querySelector('.area-price-navigator .historical-credits')})()`),'price source references at the end of the inspector');
   assert.ok(await evaluate(`(()=>{const e=document.querySelector('.area-history .history-details'),f=e.querySelector('.source-footer');return !!f && e.lastElementChild===f && !!f.querySelector('img[alt="Nationaal Energie Dashboard"]') && !e.querySelector('.history-reading img')})()`),'completed-hour sources and NED logo at the card bottom');
   assert.match(await text('.area-history .source-footer details'),/Production · Solar/);
   assert.match(await text('.area-history .source-footer details'),/Load/);
   assert.match(await text('.area-flows'),/Last source refresh failed/);assert.doesNotMatch(await text('.area-flows'),/showing earlier values/);assert.equal(chartCalls().length,startCalls+1,'selecting a bar never reloads its own chart');assert.ok(frameCalls().slice(beforeHistory).every(r=>r.q.stored_only==='true'),'Area history and any adjacent requests use stored-only');assert.ok(historyCalls().slice(oldHistory).some(r=>r.q.at===iso(Math.floor(Date.parse(coarse.sample_at)/hour)*hour)));assert.match(await text('.topbar'),/49.97 Hz/);assert.match(await text(`${chart} svg`),/Selected/);await capture(`${w}-selected`);
   // Selecting a zoom range does not move the detail selection, and requests
   // native intervals if the user narrows it to less than 48 hours.
   await drag(.25,.42,touch);await until(`document.querySelector('${widget}').dataset.zoomed==='true'`);await ready('hour');await drag(.25,.50,touch);await ready('interval');assert.equal(await selected(),coarse.sample_at);assert.equal((await size()).h,before.h);await capture(`${w}-zoom`);
   // Keyboard-accessible exact observation selection includes actual zero and
   // negative prices and never offers the explicit missing row.
   const options=await evaluate(`[...document.querySelector('${select}').options].map(o=>({value:o.value,text:o.textContent}))`);assert.ok(options.some(o=>o.text.includes('0 €/MWh')));assert.ok(options.some(o=>o.text.includes('-12 €/MWh')));assert.ok(!options.some(o=>o.text.includes('Unavailable')));
   const zero=options.find(o=>o.text.includes('· 0 €/MWh'));assert.ok(zero);await observe(zero.value);await until(`document.querySelector('.selected-time').dataset.at===${JSON.stringify(zero.value)}`);
   // Map and browser navigation retain the exact chosen delivery timestamp.
   if(w===1440){await nav('Map',touch);await until(`document.querySelector('.time-bar output')?.textContent.startsWith(${JSON.stringify(new Intl.DateTimeFormat('en-GB',{timeZone:'Europe/Stockholm',dateStyle:'medium'}).format(Date.parse(zero.value)))})`);await nav('Areas',touch);await until(`document.querySelector('.selected-time')?.dataset.at===${JSON.stringify(zero.value)}`);assert.equal(await selected(),zero.value);await evaluate('history.back()');await until(`document.querySelector('.time-bar output')!==null`);await evaluate('history.forward()');await until(`document.querySelector('.selected-time')?.dataset.at===${JSON.stringify(zero.value)}`);assert.equal(await selected(),zero.value);await nav('Map',touch);await until(`document.querySelector('.time-bar output')!==null`);const beforeMapStep=frameCalls().length;await press('[aria-label="One hour earlier"]');for(let i=0;i<100&&!frameCalls().slice(beforeMapStep).some(r=>!r.q.stored_only);i++)await delay(30);assert.ok(frameCalls().slice(beforeMapStep).some(r=>r.q.stored_only===undefined),'Map retains default history gap repair');await nav('Areas',touch);await until(`document.querySelector('${widget}')!==null`);await action('Now');await until(`!document.querySelector('.selected-time')?.dataset.at && document.querySelector('.inspector .chart-head strong')?.textContent==='84'`);
     await press('[aria-label="Next day"]');await ready('interval');const future=await evaluate(`document.querySelector('${select}').options[1].value`);const beforeFuture=frameCalls().length;await observe(future);await until(`document.querySelector('.selected-time')?.dataset.at===${JSON.stringify(future)} && document.querySelector('.future-note')!==null`);assert.equal(frameCalls().length,beforeFuture);assert.ok(await evaluate(`document.querySelector('.area-history,.area-flows,.live-charts,[aria-label="Energy balance"]')===null`));assert.match(await text('.topbar'),/future/i);await capture('future');await action('Now');}
   assert.equal((await size()).scroll,(await size()).client,`no overflow at ${w}`);
 }
 // Superseded range and zone responses cannot become current. A failed
 // historical instant may still have completed-hour readings, but its price
 // and connection values must never fall back to the live frame.
 await screen(1440,900,false);await open();holdChart=true;await range(30);const staleRange=await waitHeld('/api/v1/live/price-chart');await range(7);const failedRange=await waitHeld('/api/v1/live/price-chart',q=>q.get('from')!==staleRange.q.get('from'));
 await release(staleRange,stored(staleRange.q));assert.ok(await evaluate(`document.querySelector('${widget} .chart-slot').getAttribute('aria-busy')==='true'`));
 holdChart=false;await release(failedRange,{code:'database_unavailable',message:'Invented stored chart failure.'},503);await until(`document.querySelector('${widget} [role=alert]')?.textContent.includes('Invented stored chart failure')`);assert.ok(await evaluate(`document.querySelector('${chart}')===null`));await action('Retry prices');await ready('hour');
 holdChart=true;await range(30);const oldZone=await waitHeld('/api/v1/live/price-chart',q=>q.get('zone')==='SE4');await evaluate(`(()=>{const e=document.querySelector('select[aria-label="Select bidding zone"]');e.value='SE3';e.dispatchEvent(new Event('change',{bubbles:true}));})()`);const newZone=await waitHeld('/api/v1/live/price-chart',q=>q.get('zone')==='SE3');
 await release(oldZone,stored(oldZone.q));assert.ok(await evaluate(`document.querySelector('${chart}')===null`));holdChart=false;await release(newZone,stored(newZone.q));await ready('day');assert.match(await text('.inspector h2'),/SE3/);
 const bars=stored(newZone.q).points.filter(p=>p.value!==null);const sample=bars[9].sample_at;holdHistory=true;const point=await locateBar(9);await tapPoint({x:point.x,y:point.y},false);const failedFrame=await waitHeld('/api/v1/live/europe',q=>q.get('at')===sample);holdHistory=false;await release(failedFrame,{code:'database_unavailable',message:'Invented historical instant failure.'},503);await until(`document.querySelector('.price-note')?.textContent.includes('Invented historical instant failure')`);assert.equal(await text('.inspector .chart-head strong'),'—');assert.ok(await evaluate(`document.querySelector('.area-flows,.live-charts,[aria-label="Energy balance"]')===null`));assert.equal(failedFrame.q.get('stored_only'),'true');
 const beforeZoneChange=requests.length;holdHistory=true;await evaluate(`(()=>{const e=document.querySelector('select[aria-label="Select bidding zone"]');e.value='SE4';e.dispatchEvent(new Event('change',{bubbles:true}));})()`);const historicalZone=await waitHeld('/api/v1/live/europe',q=>q.get('zone')==='SE4'&&q.get('at')===sample);assert.equal(historicalZone.q.get('stored_only'),'true');assert.ok(!requests.slice(beforeZoneChange).some(r=>r.path==='/api/v1/live/europe'&&!r.q.at),'historic area zone change does not eagerly ask for a live frame');holdHistory=false;await release(historicalZone,europe(historicalZone.q));await until(`document.querySelector('.inspector .chart-head strong')?.textContent==='1,234'`);
 // The first actual sample in a partially recorded daily mean can be future,
 // with no corresponding live-series point. Read the native stored price only.
 coarseFuture=true;await open();await range(30);await ready('day');const beforeFutureFrame=frameCalls().length,beforeFutureHistory=historyCalls().length;holdChart=true;await observe(iso(futureInstant));const futureLookup=await waitHeld('/api/v1/live/price-chart',q=>q.get('from')===iso(futureInstant));assert.equal(futureLookup.q.get('to'),iso(futureInstant+quarter));assert.match(await text('.price-note'),/Reading the published price/);assert.equal(await selected(),iso(futureInstant));holdChart=false;await release(futureLookup,stored(futureLookup.q));await until(`document.querySelector('.inspector .chart-head strong')?.textContent==='4,321'`);assert.equal(frameCalls().length,beforeFutureFrame);assert.equal(historyCalls().length,beforeFutureHistory);assert.ok(await evaluate(`document.querySelector('.area-history,.area-flows,.live-charts,[aria-label="Energy balance"]')===null`));assert.equal(await evaluate(`document.querySelector('${widget}').dataset.resolution`),'day','future lookup never replaces the mean-chart resolution');
 // Historical URLs restore the same actual sample, chart window and zone on
 // reload and in another navigation. Current and historical values deliberately differ.
 coarseFuture=false;
 const param=name=>evaluate(`new URLSearchParams(location.search).get(${JSON.stringify(name)})`);
 const urlNow=()=>evaluate('location.href');
 const chartReady=()=>until(`document.querySelector('${widget} .chart-slot')?.getAttribute('aria-busy')==='false'`);
 async function openRoute(url){await call('Page.navigate',{url});await until(`document.querySelector('.selected-time')!==null`);}
 for(const [w,h,touch] of [[1440,900,false],[390,844,true]]){
   await screen(w,h,touch);await open();await range(30);await ready('day');
   const first=await evaluate(`document.querySelector('${select}').options[2].value`);await observe(first);
   await until(`document.querySelector('.selected-time')?.dataset.at===${JSON.stringify(first)}&&document.querySelector('.inspector .chart-head strong')?.textContent==='1,234'`);
   assert.equal(await param('at'),first);assert.equal(await param('range'),'30');assert.ok(await param('chartDay'));
   await drag(.25,.42,touch);await ready('hour');const copied=await urlNow(),from=await param('chartFrom'),to=await param('chartTo');assert.ok(from&&to);assert.equal(await param('at'),first);
   await call('Page.reload',{ignoreCache:true});await until(`document.querySelector('.selected-time')?.dataset.at===${JSON.stringify(first)}&&document.querySelector('.inspector .chart-head strong')?.textContent==='1,234'`);await ready('hour');
   assert.equal(await param('chartFrom'),from);assert.equal(await param('chartTo'),to);assert.equal(await evaluate(`document.querySelector('${widget}').dataset.range`),'30');
   await action('Now');await until(`!document.querySelector('.selected-time')?.dataset.at&&document.querySelector('.inspector .chart-head strong')?.textContent==='84'`);
   assert.equal(await param('at'),null);assert.equal(await param('chartFrom'),null);
   await evaluate('history.back()');await until(`document.querySelector('.selected-time')?.dataset.at===${JSON.stringify(first)}`);await ready('hour');assert.equal(await param('chartFrom'),from);
   await evaluate('history.forward()');await until(`!document.querySelector('.selected-time')?.dataset.at`);assert.equal(await param('at'),null);
   await openRoute(copied);await until(`document.querySelector('.selected-time')?.dataset.at===${JSON.stringify(first)}`);await ready('hour');assert.equal(await param('chartFrom'),from);
   await nav('Map',touch);await until(`document.querySelector('.past-note')!==null`);assert.equal(await param('at'),first);assert.equal(await param('range'),null);
   await nav('Areas',touch);await until(`document.querySelector('.selected-time')?.dataset.at===${JSON.stringify(first)}`);await chartReady();
   const before=await param('at');await evaluate(`(()=>{const e=document.querySelector('select[aria-label="Select bidding zone"]');e.value='SE3';e.dispatchEvent(new Event('change',{bubbles:true}));})()`);await until(`document.querySelector('.inspector h2')?.textContent.includes('SE3') && document.querySelector('.inspector .chart-head strong')?.textContent==='1,234'`);assert.equal(await param('at'),before);assert.equal(await param('zone'),'SE3');
   await evaluate('history.back()');await until(`document.querySelector('.inspector h2')?.textContent.includes('SE4')`);assert.equal(await param('at'),before);
   // Repeated local hour is not ambiguous: the two UTC instants display their
   // different offsets and are requested verbatim.
   for(const [at,offset] of [['2026-10-25T00:15:00.000Z','GMT+2'],['2026-10-25T01:15:00.000Z','GMT+1']]){
      await openRoute(new URL('/?view=area&zone=SE4&at='+encodeURIComponent(at),app).href);
      await until(`document.querySelector('.selected-time')?.dataset.at===${JSON.stringify(at)} && document.querySelector('.inspector .chart-head strong')?.textContent==='1,234'`);assert.match(await text('.selected-time'),new RegExp(offset.replace('+','\\+')));assert.ok(frameCalls().some(r=>r.q.at===at&&r.q.stored_only==='true'));
   }
   for(const [bad,message] of [['not-a-time','invalid'],['2026-02-30T00:00:00Z','invalid'],['2026-01-01T00:00:00Z','older']]){
      const count=frameCalls().length;await openRoute(new URL('/?view=area&zone=SE4&at='+encodeURIComponent(bad),app).href);await until(`document.querySelector('.route-notice')?.textContent.includes(${JSON.stringify(message)}) && document.querySelector('.inspector .chart-head strong')?.textContent==='84'`);assert.equal(await selected(),null);assert.equal(frameCalls().length,count);assert.match(await text('.route-notice'),/Showing live readings instead/);await press('.route-notice button');assert.equal(await param('at'),null);
   }
   const tomorrow=iso(futureInstant);await openRoute(new URL('/?view=area&zone=SE4&at='+encodeURIComponent(tomorrow),app).href);await until(`document.querySelector('.selected-time')?.dataset.at===${JSON.stringify(tomorrow)}&&document.querySelector('.future-note')!==null`);assert.ok(await evaluate(`document.querySelector('.area-history,.area-flows')===null`));
   await call('Page.navigate',{url:new URL('/?zone=SE4&at='+encodeURIComponent(tomorrow),app).href});await until(`document.querySelector('.route-notice')?.textContent.includes('cannot show future')`);assert.equal(await evaluate(`document.querySelector('.past-note')`),null);
   assert.ok(await evaluate('document.documentElement.scrollWidth<=document.documentElement.clientWidth'));
   // Map direct links retain exact non-hour Area samples and an open drawer.
   const mapped='2026-10-25T01:15:00.000Z',mapURL=new URL('/?zone=SE4&at='+encodeURIComponent(mapped)+'&mapDays=90',app).href;
   const mapReady=()=>until(`document.querySelector('.zone-panel .now')?.textContent.startsWith('1,234') && document.querySelector('.past-note')?.textContent.includes('GMT+1')`);
   await call('Page.navigate',{url:mapURL});await mapReady();assert.equal(await param('at'),mapped);assert.equal(await param('mapDays'),'90');
   assert.equal(await evaluate(`document.querySelector('.history-range select').value`),'90');assert.equal(await evaluate(`document.querySelector('.history-range select option[value="7"]').disabled`),true);
   await call('Page.reload',{ignoreCache:true});await mapReady();assert.equal(await param('at'),mapped);assert.ok(frameCalls().some(r=>r.q.at===mapped));
   await press('.time-bar button:last-child');await until(`document.querySelector('.past-note')===null && document.querySelector('.zone-panel .now')?.textContent.startsWith('84')`);assert.equal(await param('at'),null);
   await evaluate('history.back()');await mapReady();assert.equal(await param('at'),mapped);
   await evaluate('history.forward()');await until(`document.querySelector('.past-note')===null`);assert.equal(await param('at'),null);
   await call('Page.navigate',{url:mapURL});await mapReady();await nav('Areas',touch);await until(`document.querySelector('.selected-time')?.dataset.at===${JSON.stringify(mapped)}`);
   await nav('Links',touch);await until(`new URLSearchParams(location.search).get('view')==='links'`);assert.equal(await param('at'),null);
   await evaluate('history.back()');await until(`document.querySelector('.selected-time')?.dataset.at===${JSON.stringify(mapped)}`);assert.equal(await param('at'),mapped);
 }
 assert.deepEqual(foreign,[]);assert.deepEqual(exceptions,[]);console.log('NOTE Area graph: six real viewports, native mouse/touch bar selection and drag-to-zoom; coarse sample, exact stored readings, loading retention, zero/missing, shared Map selection and Back/Forward, future price only, no duplicate range request, superseded range/zone, failed instant handling, Area stored-only vs Map default and coarse future native lookup; historical UTC link reload/copy, chart range+zoom, Back/Forward, DST repeated hours, invalid/out-of-range/future semantics.');
} finally { ws.close(); }
