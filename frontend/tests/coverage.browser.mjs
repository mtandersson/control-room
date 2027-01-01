// Real top-level nav, empty private API, populated invented fixture and phone layout.
import assert from 'node:assert/strict';
const [debug,app]=process.argv.slice(2).map(s=>new URL(s));
for (const url of [debug,app]) assert.equal(url.hostname,'127.0.0.1');
const target=(await (await fetch(new URL('/json',debug))).json()).find(p=>p.type==='page');
const ws=new WebSocket(target.webSocketDebuggerUrl);
await new Promise((ok,fail)=>{ws.addEventListener('open',ok,{once:true});ws.addEventListener('error',fail,{once:true});});
let id=0, fake=false, requests=0, errors=[],foreign=[],liveRequests=[];
const replies=new Map();
async function call(method,params={}){
  const key=++id;
  const promise=new Promise((ok,fail)=>{
    const timer=setTimeout(()=>{replies.delete(key);fail(Error(method+' timeout'));},15000);
    replies.set(key,m=>{clearTimeout(timer);m.error?fail(Error(JSON.stringify(m.error))):ok(m.result)});
  });
  ws.send(JSON.stringify({id:key,method,params}));return promise;
}
const DAY=86400,to=Date.UTC(2026,11,31,15)/1000,from=to-7*DAY;
const row=(variant,seconds,estimated=0,last=to,legacy=0)=>({variant,unit:'MW',days:Array.from({length:7},(_,i)=>({covered_seconds:seconds,estimated_seconds:estimated,legacy_unverified_seconds:legacy,first:seconds?from+i*DAY:null,last:seconds?from+i*DAY+seconds:null})),latest_end:last,latest_written:last,min_interval_seconds:900,max_interval_seconds:900,latest_interval_seconds:900});
const source=(area,series,configured=true)=>({area,source:'invented',series,configured,note:'Invented coverage',credit:{attribution:'Invented source credit',source:'https://example.invalid/',terms:'https://example.invalid/terms'}});
const profile=(measure,sources=[])=>({measure,sources});
const progressCounts={total:10,completed:3,pending:4,retry_due:1,retry_waiting:2,empty:1,partial:1,failed:1,repair_attempts:1,last_attempt:to-3600,next_retry:to+DAY};
const fixture={from,to,generated_at:to,collection:{offline:true,durable:true,recent_power:false,history:false,history_days:400,flow_days:30},backfill:{availability:'offline',generated_at:to,recent_from:from,to,counts:progressCounts,sources:[{source:'invented',kind:'price',window:'recent',from,to,counts:progressCounts}]},zones:[
  {zone:'SE4',profiles:[profile('day_ahead_price',[source('SE4',[row('',DAY)])]),profile('load',[source('SE4',[row('',DAY/2,3600,to-2*DAY,DAY/2)])]),profile('generation',[source('SE4',[row('solar',DAY),row('wind_onshore',0,0,null)])])]},
  {zone:'SE3',profiles:[profile('day_ahead_price',[source('SE3',[],false)]),profile('load'),profile('generation',[source('SE3',[])])]},
],borders:[{a:'SE3',b:'SE4',flow:profile('physical_flow',[source('SE3',[row('',DAY)])]),forward_capacity:profile('transfer_capacity'),reverse_capacity:profile('transfer_capacity',[source('SE4',[row('ntc',DAY/2)])])}]};
ws.addEventListener('message',event=>{
  const m=JSON.parse(event.data);
  if(m.id){replies.get(m.id)?.(m);replies.delete(m.id);return}
  if(m.method==='Runtime.exceptionThrown'){errors.push(m.params.exceptionDetails);return}
  if(m.method!=='Fetch.requestPaused')return;
  const {requestId,request}=m.params,url=new URL(request.url);
  async function answer(){
    if(url.origin!==app.origin){foreign.push(url.origin);await call('Fetch.failRequest',{requestId,errorReason:'BlockedByClient'});return}
    if(url.pathname.startsWith('/api/v1/live/'))liveRequests.push(url.pathname);
    if(url.pathname==='/api/v1/live/coverage'){
      requests++;
      if(fake){await call('Fetch.fulfillRequest',{requestId,responseCode:200,responseHeaders:[{name:'Content-Type',value:'application/json'}],body:Buffer.from(JSON.stringify(fixture)).toString('base64')});return}
    }
    await call('Fetch.continueRequest',{requestId});
  }
  void answer().catch(e=>{if(!/Invalid InterceptionId|Invalid requestId/i.test(String(e)))errors.push(String(e))});
});
async function evaluate(expression){
  const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});
  if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;
}
async function until(expression){
  for(let i=0;i<120;i++){if(await evaluate(expression))return;await new Promise(ok=>setTimeout(ok,80))}
  throw Error('Timed out: '+expression+'\n'+await evaluate('document.body.innerText.slice(0,2000)'));
}
async function click(expression){await evaluate(expression+'.click()')}
try {
  await call('Page.enable');await call('Runtime.enable');
  await call('Fetch.enable',{patterns:[{urlPattern:'http*',requestStage:'Request'}]});
  await call('Emulation.setDeviceMetricsOverride',{width:1440,height:900,deviceScaleFactor:1,mobile:false});
  await call('Page.navigate',{url:new URL('?view=coverage',app).href});
  await until('document.querySelector(".coverage-view .matrix")!==null');
  assert.equal(await evaluate('location.search'),'?view=coverage');
  assert.ok(await evaluate('document.querySelector(".coverage-view").textContent.includes("No stored series")'));
  assert.ok(await evaluate('document.querySelector(".coverage-view").textContent.includes("Offline")'));
  assert.ok(await evaluate('document.querySelector(".backfill-progress").textContent.includes("Offline — no upstream reads")'));
  assert.ok(await evaluate('document.querySelector(".backfill-progress").textContent.includes("No current durable eligible plan to count")'));
  assert.ok(requests>=1,'real endpoint requested');
  assert.deepEqual(liveRequests,['/api/v1/live/coverage'],'direct audit page does not start other live reads');
  fake=true;await click('document.querySelector(".coverage-head button")');
  await until('document.querySelector(".matrix").textContent.includes("50.0%")');
  assert.ok(await evaluate('document.querySelector(".period").textContent.includes("Last 168 completed hours")'));
  assert.ok(await evaluate('document.querySelector(".period").textContent.includes("2026-12-24 15:00 UTC – 2026-12-31 15:00 UTC")'));
  assert.ok(await evaluate('document.querySelector(".legend").textContent.includes("aggregate proportions")'));
  assert.ok(await evaluate('document.querySelector(".matrix").textContent.includes("100% stored")'));
  assert.ok(await evaluate('document.querySelector(".matrix").textContent.includes("50.0% unverified legacy")'));
  assert.ok(await evaluate('document.querySelector(".matrix").textContent.includes("Missing · 0% stored")'));
  assert.ok(await evaluate('document.querySelector(".matrix").textContent.includes("Not configured")'));
  assert.ok(await evaluate('document.querySelector(".matrix").textContent.includes("stale")'));
  assert.ok(await evaluate('document.querySelector(".backfill-progress").innerText.includes("3 / 10 chunks")'));
  assert.ok(await evaluate('document.querySelector(".backfill-progress").innerText.includes("1 empty, 1 partial and 1 failed")'));
  assert.ok(await evaluate('document.querySelector(".backfill-progress").innerText.includes("Job state is not measured coverage")'));
  await click('document.querySelector(".backfill-progress summary")');
  assert.ok(await evaluate('document.querySelector(".backfill-progress details[open] tbody").innerText.includes("invented")'));
  assert.ok(await evaluate('document.querySelector(".backfill-progress details[open] tbody").innerText.includes("Recent priority")'));
  await evaluate('document.querySelector(".progress-scroll").focus()');
  assert.equal(await evaluate('document.activeElement.getAttribute("aria-label")'),'Historical backfill progress by source and window');

  assert.deepEqual(liveRequests,['/api/v1/live/coverage','/api/v1/live/coverage'],'refresh contacts only the stored audit');
  await evaluate('(()=>{let i=document.querySelector(".filters input[type=search]");i.value="SE4";i.dispatchEvent(new Event("input",{bubbles:true}))})()');
  await until('document.querySelectorAll(".matrix > tbody > tr").length===1');
  await click('document.querySelector(".zone-button")');
  await until('document.querySelector(".detail-body")!==null');
  await click('[...document.querySelectorAll(".profile summary")].find(e=>e.textContent.startsWith("Load"))');
  assert.ok(await evaluate('document.querySelector(".detail-body").innerText.includes("Invented source credit")'));
  assert.ok(await evaluate('document.querySelector(".detail-body").innerText.includes("15m")'));
  const ax=await call('Accessibility.getFullAXTree');
  assert.ok(ax.nodes.some(n=>n.role?.value==='image' && n.name?.value.includes('50.0% stored')),'daily aggregate has an accessible text label');
  await evaluate('document.querySelector(".profile[open] .scroll").focus()');
  assert.ok(await evaluate('document.activeElement.getAttribute("role")==="region"'),'detail table can receive keyboard scroll focus');
  await click('document.querySelector(".profile[open] .day-details summary")');
  assert.ok(await evaluate('document.querySelector(".day-details[open]").innerText.includes("marked estimated")'),'daily data can be opened by keyboard or touch without hover');

  assert.ok(await evaluate('document.querySelector(".detail-body").textContent.includes("SE4 → SE3 capacity")'));
  const storedProgress=fixture.backfill;
  for (const [availability,label] of [['disabled','Disabled — history days set to zero'],['unavailable','Unavailable — no durable eligible plan']]) {
    fixture.backfill={...storedProgress,availability,counts:null,sources:[]};
    await click('document.querySelector(".coverage-head button")');
    await until(`document.querySelector(".backfill-progress")?.innerText.includes(${JSON.stringify(label)})`);
    assert.ok(await evaluate('document.querySelector(".backfill-progress").innerText.includes("No current durable eligible plan to count")'));
  }
  // An older API response has no progress field; measured coverage still works.
  delete fixture.backfill;
  await click('document.querySelector(".coverage-head button")');
  await until('document.querySelector(".backfill-progress")===null && document.querySelector(".matrix")!==null');
  fixture.backfill=storedProgress;
  await click('document.querySelector(".coverage-head button")');
  await until('document.querySelector(".backfill-progress .job-states")!==null');
  await click('document.querySelector(".backfill-progress summary")');
  assert.ok(liveRequests.every(path=>path==='/api/v1/live/coverage'),'every progress refresh remains stored-only');
  await call('Emulation.setDeviceMetricsOverride',{width:320,height:760,deviceScaleFactor:1,mobile:true});
  await until('innerWidth===320 && document.querySelector(".nav-toggle")!==null');
  assert.ok(await evaluate('document.documentElement.scrollWidth<=document.documentElement.clientWidth'),'320px has no page-wide overflow');
  assert.ok(await evaluate('document.querySelector(".progress-scroll").scrollWidth>document.querySelector(".progress-scroll").clientWidth'));
  await call('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:1,mobile:true});
  await until('innerWidth===390 && document.querySelector(".nav-toggle")!==null');
  assert.ok(await evaluate('document.documentElement.scrollWidth<=document.documentElement.clientWidth'),'phone has no page-wide horizontal scroll');
  assert.ok(await evaluate('document.querySelector(".progress-scroll").scrollWidth>document.querySelector(".progress-scroll").clientWidth'),'wide progress table is locally scrollable on phone');

  await click('document.querySelector(".nav-toggle")');
  await until('document.querySelector(".nav-toggle").getAttribute("aria-expanded")==="true"');
  await click('[...document.querySelectorAll(".view-options button")].find(b=>b.textContent==="Map")');
  await until('document.querySelector(".coverage-view")===null');
  await until('performance.getEntriesByType("resource").some(e=>e.name.includes("/api/v1/live/europe"))');
  await click(`document.querySelector('[aria-label="One hour earlier"]')`);
  await until('document.querySelector(".topbar .historical-frequency")!==null');
  const selectedAt=await evaluate(`new URLSearchParams(location.search).get('at')`);assert.ok(selectedAt);
  // Historical Map selections are now navigation entries. Visiting the audit
  // from that state suppresses frequency without changing the saved instant.
  await click('document.querySelector(".nav-toggle")');
  await until('document.querySelector(".nav-toggle").getAttribute("aria-expanded")==="true"');
  await click('[...document.querySelectorAll(".view-options button")].find(b=>b.textContent==="Coverage")');
  await until('document.querySelector(".coverage-view .matrix")!==null');
  assert.equal(await evaluate('document.querySelector(".topbar .historical-frequency, .topbar .hz")===null'),true,'audit suppresses frequency even when map time is historical');
  await evaluate('history.back()');await until('document.querySelector(".topbar .historical-frequency")!==null');
  assert.equal(await evaluate(`new URLSearchParams(location.search).get('at')`),selectedAt);
  await evaluate('history.back()');await until('document.querySelector(".map-stage")!==null && document.querySelector(".past-note")===null');
  assert.equal(await evaluate(`new URLSearchParams(location.search).get('at')`),null);
  await evaluate('history.back()');await until('document.querySelector(".coverage-view .matrix")!==null');
  assert.deepEqual(errors,[]);assert.deepEqual(foreign,[]);
  console.log('NOTE Real empty coverage API and persisted backfill states, populated fixture, drill-down, refresh/filter/navigation and mobile layout passed.');
} finally { ws.close(); }
