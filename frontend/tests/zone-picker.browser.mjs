// Actual map controls and normal drawer routing; all measurements invented.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';
const [debug,app]=process.argv.slice(2,4).map(s=>new URL(s));
for(const url of [debug,app])assert.equal(url.hostname,'127.0.0.1');
const anchors=JSON.parse(await readFile(new URL('../src/dashboard/zone-catalog.json',import.meta.url),'utf8'));
const hour=3_600_000, now=Math.floor(Date.now()/hour)*hour,iso=ms=>new Date(ms).toISOString();
const credit={attribution:'Invented zone source',source:'https://example.invalid/',terms:'https://example.invalid/terms'};
const price=(id,past)=>id==='MT'?null:10+anchors.findIndex(a=>a.id===id)+(past?100:0);
const points=(at,value)=>value==null?[]:Array.from({length:24},(_,i)=>({start:iso(at+(i-12)*hour),end:iso(at+(i-11)*hour),value}));
const europe=query=>{
 const at=query.get('at'),selected=query.get('zone'),instant=at?Date.parse(at):now;
 return {mode:'private-live-europe',generated_at:iso(now),next_change_ms:900000,at,progress:{keyed:false,read:53,failed:0,total:53},
 zones:anchors.map(a=>({...a,status:price(a.id,at)==null?'none':'ok',price:price(a.id,at)==null?null:{start:iso(instant),end:iso(instant+hour),value:price(a.id,at)},source:'svk'})),
 borders:[],series_zone:selected,series:points(instant,price(selected,at)),flow_series:[],sources:[credit],rates:[],historical_frequency:{at:iso(instant),areas:[]}};
};
const responses={
 '/api/v1/live/europe':europe,
 '/api/v1/live/se':()=>({refreshing:false,mode:'private-live',generated_at:iso(now),next_change_ms:900000,zones:[],flow_status:'ok',fingrid_status:null,energinet_status:'ok',capacity_status:'ok',links:[],settlement:[],monthly_status:'ok',monthly_use:null,sources:[]}),
 '/api/v1/live/production':query=>({next_change_ms:900000,zone:query.get('zone'),generation_name:null,generation_note:null,sources:[],generation_status:'none',consumption_status:'none',generation:[],consumption:[]}),
 '/api/v1/live/usual':query=>({mode:'private-live-usual',next_change_ms:900000,zone:query.get('zone'),reading:false,source:null,types:[]}),
 '/api/v1/live/frequency':()=>({next_change_ms:900000,areas:[]}),
};
const target=(await(await fetch(new URL('/json',debug))).json()).find(p=>p.type==='page');assert.ok(target);
const ws=new WebSocket(target.webSocketDebuggerUrl);
await new Promise((ok,fail)=>{ws.addEventListener('open',ok,{once:true});ws.addEventListener('error',fail,{once:true});});
let id=0;const pending=new Map(),foreign=[],errors=[],requests=[];
async function call(method,params={}){
 const key=++id,promise=new Promise((ok,fail)=>{const timeout=setTimeout(()=>{pending.delete(key);fail(Error('CDP timeout: '+method));},15000);pending.set(key,reply=>{clearTimeout(timeout);reply.error?fail(Error(JSON.stringify(reply.error))):ok(reply.result);});});
 ws.send(JSON.stringify({id:key,method,params}));return promise;
}
ws.addEventListener('message',event=>{
 const m=JSON.parse(event.data);if(m.id){pending.get(m.id)?.(m);pending.delete(m.id);return;}
 if(m.method==='Runtime.exceptionThrown'){errors.push(m.params.exceptionDetails);return;}
 if(m.method!=='Fetch.requestPaused')return;
 const {requestId,request}=m.params,url=new URL(request.url);
 async function intercept(){
  if(url.origin!==app.origin){foreign.push(url.origin);await call('Fetch.failRequest',{requestId,errorReason:'BlockedByClient'});return;}
  if(url.pathname==='/api/v1/live/changes'){await call('Fetch.fulfillRequest',{requestId,responseCode:503});return;}
  if(!responses[url.pathname]){await call('Fetch.continueRequest',{requestId});return;}
  requests.push(url.pathname+url.search);await call('Fetch.fulfillRequest',{requestId,responseCode:200,responseHeaders:[{name:'Content-Type',value:'application/json'},{name:'Cache-Control',value:'no-store'}],body:Buffer.from(JSON.stringify(responses[url.pathname](url.searchParams))).toString('base64')});
 }
 void intercept().catch(error=>{if(!/Invalid InterceptionId|Invalid requestId/i.test(String(error)))errors.push(String(error));});
});
async function evaluate(expression){const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;}
const delay=ms=>new Promise(r=>setTimeout(r,ms));
async function until(expression){const end=Date.now()+15000;while(Date.now()<end){if(await evaluate(expression).catch(()=>false))return;await delay(80);}throw Error(`Timed out: ${expression}\nPage: ${await evaluate('document.body.innerText.slice(0,1000)')}`);}
const trigger='.zone-picker-trigger',input='.zone-search-row input',clear='.zone-search-row button',panel='.zone-panel';
const selected=zone=>`[data-zone="${zone}"]`;
async function screen(width,height,mobile){await call('Emulation.setDeviceMetricsOverride',{width,height,deviceScaleFactor:1,mobile});await call('Emulation.setTouchEmulationEnabled',mobile?{enabled:true,maxTouchPoints:1}:{enabled:false});await until(`innerWidth===${width}&&innerHeight===${height}&&matchMedia('(pointer:coarse)').matches===${mobile}`);}
async function navigate(path='/'){
 await call('Page.navigate',{url:new URL(path,app).href});
 await until(`document.querySelector('${trigger}')!==null&&document.querySelectorAll('.zone-marker').length>5`);
}
const rects=selectors=>evaluate(`(()=>{const box=s=>{const e=document.querySelector(s);if(!e||getComputedStyle(e).display==='none')return null;const r=e.getBoundingClientRect();return {x:r.x,y:r.y,right:r.right,bottom:r.bottom,w:r.width,h:r.height,hit:e.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2))};};return Object.fromEntries(${JSON.stringify(selectors)}.map(s=>[s,box(s)]));})()`);
const disjoint=(a,b)=>!a||!b||a.right<=b.x+1||b.right<=a.x+1||a.bottom<=b.y+1||b.bottom<=a.y+1;
const within=(a,b)=>a&&b&&a.x>=b.x-1&&a.y>=b.y-1&&a.right<=b.right+1&&a.bottom<=b.bottom+1;
async function pointer(selector,mobile){
 await until(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e)return false;const r=e.getBoundingClientRect();return e.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2));})()`);
 const r=(await rects([selector]))[selector],x=r.x+r.w/2,y=r.y+r.h/2;
 if(mobile){await call('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[{x,y,id:1}]});await call('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});}
 else {await call('Input.dispatchMouseEvent',{type:'mousePressed',x,y,button:'left',clickCount:1});await call('Input.dispatchMouseEvent',{type:'mouseReleased',x,y,button:'left',clickCount:1});}
}
async function key(name,code){await call('Input.dispatchKeyEvent',{type:'rawKeyDown',key:name,code:name,windowsVirtualKeyCode:code});await call('Input.dispatchKeyEvent',{type:'keyUp',key:name,code:name,windowsVirtualKeyCode:code});}
async function search(term){await until(`document.activeElement===document.querySelector('${input}')`);await call('Input.insertText',{text:term});}
async function openPicker(mobile){await pointer(trigger,mobile);await until(`document.querySelector('${trigger}').getAttribute('aria-expanded')==='true'&&document.activeElement===document.querySelector('${input}')`);}
async function closeDrawer(mobile){if(mobile)await pointer(`${panel} .panel-head button`,true);else await key('Escape',27);await until(`document.querySelector('${panel}')===null&&document.activeElement===document.querySelector('${trigger}')`);}
async function geometry(zone){
 const marker=selected(zone);
 await until(`document.querySelector('${marker}')?.classList.contains('active')`);
 const list=[marker,'.map',panel,trigger,'.map-buttons','.legend','.time-bar','.maplibregl-ctrl-top-right','nav.mobile-nav'];
 await until(`(()=>{const m=document.querySelector('${marker}')?.getBoundingClientRect(),p=document.querySelector('${panel}')?.getBoundingClientRect();return m&&p&&(m.right<=p.left||m.bottom<=p.top||p.right<=m.left||p.bottom<=m.top);})()`);
 const b=await rects(list);assert.ok(within(b[marker],b['.map']),'revealed zone marker is fully inside map');
 for(const name of [panel,'.map-buttons','.legend','.time-bar','.maplibregl-ctrl-top-right','nav.mobile-nav'])assert.ok(disjoint(b[marker],b[name]),`revealed marker clear of ${name}: ${JSON.stringify(b)}`);
 assert.ok(disjoint(b[trigger],b[panel]),'closed picker remains clear of drawer');
}
async function closedGeometry(mobile){
 const list=[trigger,'.map','.legend','.time-bar','.flow-choice','.maplibregl-ctrl-top-right'];
 const b=await rects(list);assert.ok(within(b[trigger],b['.map'])&&b[trigger].hit,'closed picker is an unobstructed map control');
 for(const name of ['.legend','.time-bar','.flow-choice','.maplibregl-ctrl-top-right'])assert.ok(disjoint(b[trigger],b[name]),`closed picker clear of ${name}: ${JSON.stringify(b)}`);
 if(mobile)assert.ok(b[trigger].h>=44&&b[trigger].w>=44,`closed picker 44px touch target: ${JSON.stringify(b[trigger])}`);
 assert.ok(await evaluate('document.documentElement.scrollWidth<=document.documentElement.clientWidth'),'no horizontal overflow');
}
async function europeView(mobile){
 await pointer('.map-buttons button:nth-child(2)',mobile);
 await until(`document.querySelectorAll('.zone-marker').length>5&&!document.querySelector('.frame-status')`);
 // fitBounds is immediate; wait for its settled DOM marker update.
 await delay(120);
}
async function chooseHidden(mobile){
 // Small priced zones should be missing from the overview due to normal
 // marker packing. Require one actually absent, not a preselected fake ID.
 const small=['DK2','SI','MK','ME','IT_SARD','IT_SICI','AL','XK'];
 const hidden=await evaluate(`(${JSON.stringify(small)}).find(id=>!document.querySelector('[data-zone="'+id+'"]'))`);
 assert.ok(hidden&&price(hidden,false)!=null,'at least one small priced zone actually hidden at overview zoom');
 await openPicker(mobile);await search(anchors.find(a=>a.id===hidden).label);
 await until(`document.querySelector('[data-choice="${hidden}"]')!==null`);
 if(mobile)await pointer(`[data-choice="${hidden}"]`,true);else await key('Enter',13);
 await until(`document.querySelector('${panel} h2')?.textContent===${JSON.stringify(anchors.find(a=>a.id===hidden).label)}`);
 return hidden;
}
async function capture(name){if(process.env.PICKER_CAPTURE_DIR)await writeFile(join(process.env.PICKER_CAPTURE_DIR,name+'.png'),Buffer.from((await call('Page.captureScreenshot')).data,'base64'));}
try{
 await call('Page.enable');await call('Runtime.enable');await call('Fetch.enable',{patterns:[{urlPattern:'*/api/v1/live/*',requestStage:'Request'},{urlPattern:'http*',requestStage:'Request'}]});
 await call('Emulation.setEmulatedMedia',{features:[{name:'prefers-color-scheme',value:'dark'}]});
 await screen(1440,900,false);await navigate();await europeView(false);await closedGeometry(false);
 await pointer('.flow-choice button:nth-child(2)',false);
 await until('document.querySelector(".flow-choice button:nth-child(2)").getAttribute("aria-pressed")==="true"');
 await openPicker(false);await search('not-a-zone');await until('document.querySelector(".zone-search-status").textContent==="No matching zones"');
 assert.equal(await evaluate('document.querySelectorAll(".zone-search-results [role=option]").length'),0);
 await pointer(clear,false);await until('document.querySelector(".zone-search-row input").value===""');
 await search('Sweden');await until('document.querySelectorAll(".zone-search-results [role=option]").length===4');
 await key('ArrowDown',40);await until(`document.querySelector('${input}').getAttribute('aria-activedescendant')==='map-zone-option-SE_2'`);await key('Enter',13);
 await until('document.querySelector(".zone-panel h2")?.textContent==="Sweden SE2"&&new URLSearchParams(location.search).get("zone")==="SE2"');
 await geometry('SE_2');await closeDrawer(false);
 assert.equal(await evaluate('document.querySelector(".flow-choice button:nth-child(2)").getAttribute("aria-pressed")'),'true');
 await openPicker(false);await search('DE-LU');await until('document.querySelector(".zone-search-results [aria-selected=true]")?.dataset.choice==="DE_LU"');await key('Escape',27);
 await until(`document.querySelector('.zone-search-panel')===null&&document.activeElement===document.querySelector('${trigger}')`);
 // Historical route remains at the same exact instant, including when a
 // genuinely hidden zone is chosen; normal drawer uses stored value then.
 await pointer('.time-bar button[aria-label="One hour earlier"]',false);
 await until('new URLSearchParams(location.search).get("at")!==null&&!document.querySelector(".frame-status")');
 const at=await evaluate('new URLSearchParams(location.search).get("at")');
 await europeView(false);const hidden=await chooseHidden(false);await geometry(hidden);
 await until(`document.querySelector('${panel} .now')?.textContent.includes('${price(hidden,true)}')&&document.querySelector('${panel} .now')?.textContent.includes('then')`);
 assert.equal(await evaluate('new URLSearchParams(location.search).get("at")'),at);
 assert.ok(requests.some(r=>{const u=new URL(r,app);return u.pathname==='/api/v1/live/europe'&&u.searchParams.get('zone')===hidden&&u.searchParams.get('at')===at;}),'selected historical zone requested at exact instant');
 await capture('desktop-history-selected');await closeDrawer(false);await closedGeometry(false);
 await evaluate('history.back()');await until(`document.querySelector('${panel} h2')?.textContent===${JSON.stringify(anchors.find(a=>a.id===hidden).label)}`);
 assert.equal(await evaluate('new URLSearchParams(location.search).get("at")'),at);
 await evaluate('history.forward()');await until(`document.querySelector('${panel}')===null`);
 assert.equal(await evaluate('new URLSearchParams(location.search).get("at")'),at);
 // On each touch viewport choose an unpriced, initially absent zone; normal
 // controls remain accessible with the drawer closed, and marker revealed.
 for(const [w,h] of [[320,568],[390,844],[812,375]]){
  // A fresh user preference on each viewport; do not retain the missing
  // selected marker from the preceding successful picker selection.
  await evaluate("localStorage.removeItem('control-room.choice.zone')");
  await screen(w,h,true);await navigate();await europeView(true);await closedGeometry(true);
  assert.equal(await evaluate('document.querySelector(\'[data-zone="MT"]\')===null'),true,'missing price marker initially hidden');
  await openPicker(true);if(w===320){await search('not-a-zone');await until('document.querySelector(".zone-search-status").textContent==="No matching zones"');await pointer(clear,true);await until('document.querySelector(".zone-search-row input").value===""');}
  await search('Malta');await until('document.querySelectorAll(".zone-search-results [role=option]").length===1');await capture(`${w}-picker-open`);
  await pointer('[data-choice="MT"]',true);await until('document.querySelector(".zone-panel h2")?.textContent==="Malta"');
  await geometry('MT');assert.match(await evaluate('document.querySelector(".zone-panel .now").textContent'),/—/);
  assert.equal(await evaluate('new URLSearchParams(location.search).get("zone")'),'MT');await capture(`${w}-missing-selected`);
  if(w===390){
   // Switch directly to another zone while a drawer is already open.
   await openPicker(true);await search('SE4');await pointer('[data-choice="SE4"]',true);
   await until('document.querySelector(".zone-panel h2")?.textContent==="Sweden SE4"');await geometry('SE4');
  }
  await closeDrawer(true);await closedGeometry(true);
  if(w===390){await europeView(true);const small=await chooseHidden(true);await geometry(small);await closeDrawer(true);await closedGeometry(true);}
 }
 assert.deepEqual(foreign,[]);assert.deepEqual(errors,[]);
 console.log('NOTE Search by canonical/display code and label, no-match/clear, keyboard selection/Escape/focus return, touch 320/390/812 landscape, hidden and missing zone reveal clear of drawer/controls, exact historic instant and flow preference preserved.');
}finally{ws.close();}
