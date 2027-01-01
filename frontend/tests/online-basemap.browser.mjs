// Optional exact embedded browser regression. Chromium on a disposable
// profile, two loopback instances (enabled + local fixture, disabled).
// ALL would-be external requests intercepted; invented geometry, no network.
// Usage: node frontend/tests/online-basemap.browser.mjs DEBUG ENABLED DISABLED
import assert from 'node:assert/strict';
const [debug,enabled,disabled]=process.argv.slice(2).map(s=>new URL(s));
for(const url of [debug,enabled,disabled])assert.equal(url.hostname,'127.0.0.1');
const target=(await(await fetch(new URL('/json',debug))).json()).find(p=>p.type==='page');
assert.ok(target);const ws=new WebSocket(target.webSocketDebuggerUrl);
await new Promise((ok,fail)=>{ws.addEventListener('open',ok,{once:true});ws.addEventListener('error',fail,{once:true});});
let id=0;const pending=new Map(),remote=[],unexpected=[],exceptions=[];
const origin='https://tiles.openfreemap.org',metadataUrl=origin+'/planet',template=origin+'/planet/20260101_000000_pt/{z}/{x}/{y}.pbf';
const layerIds=['boundary','building','landcover','landuse','place','transportation','transportation_name','water','waterway','park'];
const metadata={tilejson:'3.0.0',minzoom:0,maxzoom:14,tiles:[template],vector_layers:layerIds.map(id=>({id}))};
// Tiny invented MVT world. Every requested tile has a synthetic settlement,
// road, park/water/building: exercises actual vector parsing and zoom render.
const variable=n=>{const a=[];while(n>127){a.push((n&127)|128);n>>>=7;}a.push(n);return Buffer.from(a);};
const num=(n,v)=>Buffer.concat([variable(n<<3),variable(v)]);
const bytes=(n,v)=>{v=Buffer.from(v);return Buffer.concat([variable(n<<3|2),variable(v.length),v]);};
const packed=values=>Buffer.concat(values.map(variable));
const zig=n=>(n<<1)^(n>>31);
function layer(name,type,coords,properties){
 const keys=Object.keys(properties),values=Object.values(properties),tags=keys.flatMap((_,i)=>[i,i]);
 const geom=[9,zig(coords[0][0]),zig(coords[0][1])];
 if(coords.length>1){geom.push((coords.length-1)<<3|2);for(let i=1;i<coords.length;i++)geom.push(zig(coords[i][0]-coords[i-1][0]),zig(coords[i][1]-coords[i-1][1]));}
 if(type===3)geom.push(15);
 const feature=Buffer.concat([bytes(2,packed(tags)),num(3,type),bytes(4,packed(geom))]);
 return bytes(3,Buffer.concat([bytes(1,name),bytes(2,feature),...keys.map(k=>bytes(3,k)),...values.map(v=>bytes(4,typeof v==='number'?num(4,v):bytes(1,v))),num(5,4096),num(15,2)]));
}
const square=[[400,400],[1800,400],[1800,1800],[400,1800]],road=[[450,2100],[3650,2100]];
const tile=Buffer.concat([
 layer('landcover',3,square,{class:'wood'}),
 layer('landuse',3,square,{class:'residential'}),
 layer('water',3,[[2400,600],[3600,600],[3600,1800],[2400,1800]],{class:'lake'}),
 layer('building',3,[[2500,2500],[2700,2500],[2700,2700],[2500,2700]],{}),
 layer('transportation',2,road,{class:'primary'}),
 layer('transportation_name',2,road,{class:'primary',name:'Invented Road'}),
 layer('waterway',2,[[600,400],[1000,3500]],{class:'stream'}),
 layer('place',1,[[2200,2700]],{class:'city',rank:4,name:'Invented City'}),
]);
let forceFailure=false,capDisabled=false;
async function call(method,params={}){
 const key=++id,promise=new Promise((ok,fail)=>{const timeout=setTimeout(()=>{pending.delete(key);fail(Error('CDP timeout: '+method));},15000);pending.set(key,reply=>{clearTimeout(timeout);reply.error?fail(Error(JSON.stringify(reply.error))):ok(reply.result);});});
 ws.send(JSON.stringify({id:key,method,params}));return promise;
}
async function fulfill(request,body,contentType,status=200){
 await call('Fetch.fulfillRequest',{requestId:request,responseCode:status,responseHeaders:[{name:'Content-Type',value:contentType},{name:'Access-Control-Allow-Origin',value:'*'},{name:'Cache-Control',value:'no-store'}],body:Buffer.from(body).toString('base64')});
}
ws.addEventListener('message',event=>{
 const m=JSON.parse(event.data);
 if(m.id){pending.get(m.id)?.(m);pending.delete(m.id);return;}
 if(m.method==='Runtime.exceptionThrown'){exceptions.push(m.params.exceptionDetails);return;}
 if(m.method!=='Fetch.requestPaused')return;
 const {requestId,request}=m.params,url=new URL(request.url);
 async function intercept(){
  if(capDisabled&&url.origin===enabled.origin&&url.pathname==='/api/v1/basemap'){
    await fulfill(requestId,JSON.stringify({available:true,online_available:'true',url:'/assets/basemap.pmtiles'}),'application/json');return;
  }
  if([enabled.origin,disabled.origin].includes(url.origin)){await call('Fetch.continueRequest',{requestId});return;}
  if(request.url===metadataUrl){remote.push({metadata:true});await fulfill(requestId,JSON.stringify(metadata),'application/json',forceFailure?503:200);return;}
  const match=/^https:\/\/tiles\.openfreemap\.org\/planet\/20260101_000000_pt\/(\d+)\/(\d+)\/(\d+)\.pbf$/.exec(request.url);
  if(match){remote.push({zoom:Number(match[1])});await fulfill(requestId,tile,'application/vnd.mapbox-vector-tile');return;}
  unexpected.push(url.origin);await call('Fetch.failRequest',{requestId,errorReason:'BlockedByClient'});
 }
 void intercept().catch(error=>{if(!/Invalid InterceptionId|Invalid requestId/i.test(String(error)))unexpected.push('interception error');});
});
async function evaluate(expression){const r=await call('Runtime.evaluate',{expression,returnByValue:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;}
async function until(expression,timeout=20000){const end=Date.now()+timeout;while(Date.now()<end){if(await evaluate(expression))return;await new Promise(r=>setTimeout(r,150));}throw Error('Timed out: '+expression);}
const delay=ms=>new Promise(r=>setTimeout(r,ms));
const choice='document.querySelector(".online-choice button")';
const status=context=>until('document.querySelector(".map-wrap")?.dataset.context==='+JSON.stringify(context));
try{
 await call('Page.enable');await call('Runtime.enable');
 await call('Fetch.enable',{patterns:[{urlPattern:'http*',requestStage:'Request'}]});
 await call('Network.setCacheDisabled',{cacheDisabled:true});
 await call('Emulation.setDeviceMetricsOverride',{width:1440,height:1000,deviceScaleFactor:1,mobile:false});
 await call('Page.navigate',{url:enabled.href});
 await status('context');await until(choice+'?.textContent==="Online detailed map"');
 await delay(700);assert.equal(remote.length,0,'No external requests without browser opt-in');
 assert.ok(await evaluate('document.querySelector(".online-choice").textContent.includes("your IP, map area and site origin")'));
 await evaluate(choice+'.click()');await status('online');
 await until('document.querySelector(".context-credit")?.textContent.includes("OpenFreeMap")');
 // The zones stay on top of the geographic context.
 assert.ok(await evaluate('document.querySelector("[data-zone=SE3]")!==null'));
 // The zoom control eases from the current camera position. Do not send
 // another fixed-delay click while a slow software-rendered frame is still
 // at the preceding zoom. Wait for actual native vector tile progress.
 const highestTileZoom=()=>Math.max(-1,...remote.map(r=>r.zoom??-1));
 async function waitForTileZoom(minimum){
  const end=Date.now()+20000;
  while(highestTileZoom()<minimum&&Date.now()<end)await delay(100);
  assert.ok(highestTileZoom()>=minimum,`Expected intercepted tile zoom >= ${minimum}, reached ${highestTileZoom()}`);
 }
 await waitForTileZoom(0);
 for(let clicks=0;highestTileZoom()<13&&clicks<14;clicks++){
  const next=highestTileZoom()+1;
  await evaluate('document.querySelector(".maplibregl-ctrl-zoom-in").click()');
  await waitForTileZoom(next);
 }
 assert.ok(highestTileZoom()>=13,'native zoom progressed to street scale');
 await until('[...document.querySelectorAll(".place-marker.road")].some(e=>e.textContent==="Invented Road")');
 await delay(500);
 assert.ok(remote.some(r=>r.zoom>=12),'native street zoom requests after consent');
 assert.ok(remote.some(r=>r.metadata),'stable metadata discovery');
 assert.ok(await evaluate('document.querySelector(".map").querySelector("canvas")!==null'));
 await evaluate(choice+'.click()');await status('context');
 const offCount=remote.length;await delay(800);assert.equal(remote.length,offCount,'off stops new external requests');
 await call('Page.reload',{ignoreCache:true});await status('context');await until(choice+'?.textContent==="Online detailed map"');await delay(700);
 assert.equal(remote.length,offCount,'revocation survives reload');
 // A browser storage event from another same-origin tab revokes an
 // already-active session. Simulate only the browser-local preference event.
 await evaluate(choice+'.click()');await status('online');
 await evaluate('localStorage.removeItem("control-room.openfreemap-consent.2026-12-19");window.dispatchEvent(new StorageEvent("storage",{key:"control-room.openfreemap-consent.2026-12-19",oldValue:"yes",newValue:null,storageArea:localStorage}))');
 await status('context');await until(choice+'?.textContent==="Online detailed map"');
 // Consent survives reload on this origin. Then force metadata failure,
 // which clears the preference, renders trusted local fallback and stops.
 await evaluate(choice+'.click()');await status('online');
 const consentCount=remote.length;await call('Page.reload',{ignoreCache:true});await status('online');await delay(600);assert.ok(remote.length>consentCount);
 await evaluate(choice+'.click()');await status('context');
 forceFailure=true;await evaluate(choice+'.click()');await status('context');
 await until('document.querySelector(".online-choice [role=status]")?.textContent.includes("Online context unavailable")');
 const fallbackCount=remote.length;await delay(800);assert.equal(remote.length,fallbackCount);
 // Malformed truthy strings do not grant the online capability.
 // Same-origin remembered YES must not bypass operator revocation on reload.
 // Intercept only the capability response; all other same-origin resources
 // are served by the exact embedded binary.
 forceFailure=false;await evaluate(choice+'.click()');await status('online');
 await until('localStorage.getItem("control-room.openfreemap-consent.2026-12-19")==="yes"');
 // Leave the page first: tiles it is still loading must not count as requests
 // made after the revocation.
 await call('Page.navigate',{url:'about:blank'});await delay(800);
 capDisabled=true;const disabledCount=remote.length;await call('Page.navigate',{url:enabled.href});await status('context');await delay(1000);
 assert.equal(await evaluate('document.querySelector(".online-choice")'),null);
 assert.equal(remote.length,disabledCount,'same-origin remembered consent cannot bypass disabled capability');
 await call('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:1,mobile:true});await delay(500);
 assert.equal(await evaluate('document.documentElement.scrollWidth>innerWidth'),false);
 await call('Page.navigate',{url:disabled.href});await status('zones');await delay(700);
 assert.equal(await evaluate('document.querySelector(".online-choice")'),null);assert.equal(remote.length,disabledCount);
 assert.deepEqual(unexpected,[]);assert.equal(exceptions.length,0);
 console.log('PASS: online map opt-in, exact intercepted vector tiles through native z12+, labels, local fallback, remembered consent/revocation, no unexpected requests, mobile layout.');
}finally{ws.close();}
