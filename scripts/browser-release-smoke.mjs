// Optional independent of Chromium/CDP: installed Firefox (WebDriver BiDi)
// or WebKitGTK (WebKitWebDriver + a display, e.g. xvfb-run). Real application
// binary, synthetic loopback-only observations, no provider credentials/reads.
// See docs/release-acceptance.md for invocations and remaining platform checks.
import assert from 'node:assert/strict';
import catalog from '../frontend/src/dashboard/source-catalog.json' with {type:'json'};
import { releaseRelayTarget } from './release-smoke-url.mjs';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { createServer, request } from 'node:http';
import { mkdtemp, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

const [engine,binary='target/debug/control-room']=process.argv.slice(2);
assert.ok(['firefox','firefox-webgl','webkit'].includes(engine),'Specify firefox, firefox-webgl or webkit');
const headedWebgl=engine==='firefox-webgl';
const isFirefox=engine==='firefox'||headedWebgl;
const work=await mkdtemp(join(tmpdir(),'control-room-release-smoke-'));
const children=[], servers=[];
let browser;
const credentials=new Set(['FINGRID','REBASE_GRID','ENTSOE','EPIAS_USERNAME','EPIAS_PASSWORD']);
const env=Object.fromEntries(Object.entries(process.env).filter(([k])=>!k.startsWith('CONTROL_ROOM_')&&!credentials.has(k)));
function launch(command,args,settings={}) {
  const child=spawn(command,args,{cwd:work,env:{...env,...settings},detached:true});
  children.push(child); child.output='';
  child.closed=new Promise(done=>child.once('close',done));
  child.on('error',e=>child.output+=String(e));
  for(const s of [child.stdout,child.stderr])s.on('data',d=>child.output=(child.output+d).slice(-6000));
  return child;
}
async function until(label,fn,ms=20000) {
  for(const stop=Date.now()+ms;Date.now()<stop;){const v=await fn();if(v)return v;await delay(80);}
  throw Error(`Timed out: ${label}`);
}
async function listen(handler) {
  const s=createServer(handler);servers.push(s);s.listen(0,'127.0.0.1');await once(s,'listening');return s;
}
const origin=s=>`http://127.0.0.1:${s.address().port}`;
const HOUR=3600000, now=Math.floor(Date.now()/HOUR)*HOUR, selected=now-2*HOUR;
const iso=ms=>new Date(ms).toISOString();
const credit={id:'invented',attribution:'Invented test source',terms:'https://example.invalid/terms',source:'https://example.invalid/'};
const prices={SE_1:11,SE_2:12,SE3:43,SE4:84,DK2:96,DE_LU:101,GB:78,IE_SEM:89};
const grids=[['SE4','NSA','Nordic grid','rebase-svk',50.02,50.06],['DE_LU','CESA','Continental grid','rebase-mavir',49.71,49.75],['GB','GBSA','British grid','rebase-bmrs',50.13,50.17],['IE_SEM','ISA','Irish grid','rebase-eirgrid',49.84,49.88]];
const source=id=>catalog.find(row=>row.provider===id&&row.series==='frequency').credit;
let historicalMissingArea=null;
const points=value=>Array.from({length:24},(_,i)=>({start:iso(now+(i-24)*HOUR),end:iso(now+(i-23)*HOUR),value}));
const series=value=>({status:'ok',source:'svk',points:points(value)});
let price=84, next=900000, europeReads=0, historyRequests=[], streams=[], rejectStreams=false, failedStreams=0;
function europe(q){
  const at=q.get('at'),start=at??iso(now);
  if(at)historyRequests.push({at,zone:q.get('zone'),storedOnly:q.get('stored_only')});else europeReads++;
  return {mode:'private-live-europe',generated_at:iso(now),next_change_ms:at?900000:next,at,progress:{keyed:true,read:5,failed:0,total:5},
    zones:Object.entries(prices).map(([id,value])=>({id,label:id,longitude:0,latitude:0,status:'ok',price:{start,end:iso(Date.parse(start)+HOUR),value:id==='SE4'?(at?17:price):value}})),
    borders:[{a:'SE3',b:'SE4',flow:{at:start,mw:3800,source:'svk'},flow_status:'ok',capacity_kind:'nordic',capacity_now:{at:start,a_to_b:4000,b_to_a:4200},capacity_at_flow:{at:start,a_to_b:4000,b_to_a:4200}}],
    series_zone:q.get('zone'),series:points(84),flow_series:[{a:'SE3',b:'SE4',points:points(3800)}],
    sources:[credit],rates:[],...(at?{historical_frequency:{at,areas:grids.map(([,id,,provider,,historicalHz])=>({id,sample:id===historicalMissingArea?null:{at:iso(Date.parse(at)-5000),hz:historicalHz,source:source(provider)}}))}}:{})};
}
const responses={
  '/api/v1/live/europe':europe,
  '/api/v1/live/se':()=>({refreshing:false,mode:'private-live',generated_at:iso(now),next_change_ms:900000,zones:Object.entries(prices).filter(([id])=>id.startsWith('SE')).map(([id,value])=>({id,price:series(value),load:series(6000)})),flow_status:'ok',fingrid_status:null,energinet_status:'ok',capacity_status:'ok',links:[],settlement:[],monthly_status:'ok',monthly_use:null,sources:[credit]}),
  '/api/v1/live/production':q=>({next_change_ms:900000,zone:q.get('zone'),generation_name:'Invented source',generation_note:null,sources:[credit],generation_status:'ok',consumption_status:'ok',generation:[{type:'nuclear',points:points(6400)}],consumption:[{type:'load',points:points(6000)}]}),
  '/api/v1/live/usual':q=>({mode:'private-live-usual',next_change_ms:900000,zone:q.get('zone'),reading:false,source:null,types:[]}),
  '/api/v1/live/frequency':()=>({mode:'private-live-frequency',generated_at:iso(Date.now()),next_change_ms:900000,areas:grids.map(([,id,,,hz])=>({id,status:'ok',latest:{at:iso(Date.now()-1000),hz},samples:[]})),sources:grids.map(([,id,,provider])=>source(provider))}),
};
function writeEvent(stream,data){stream.write(`data: ${JSON.stringify(data)}\n\n`);}

// Native Firefox avoids Chromium-specific CDP, including SSE interception.
async function firefox(proxyOrigin){
  const profile=join(work,'firefox');await (await import('node:fs/promises')).mkdir(profile);
  await writeFile(join(profile,'user.js'),Object.entries({
    'browser.shell.checkDefaultBrowser':false,'browser.startup.homepage_override.mstone':'ignore','app.update.enabled':false,
    'network.captive-portal-service.enabled':false,'network.connectivity-service.enabled':false,'datareporting.healthreport.uploadEnabled':false,
    'browser.safebrowsing.malware.enabled':false,'browser.safebrowsing.phishing.enabled':false,
    'network.proxy.type':1,'network.proxy.http':'127.0.0.1','network.proxy.http_port':9,'network.proxy.ssl':'127.0.0.1','network.proxy.ssl_port':9,
    'network.proxy.no_proxies_on':'localhost, 127.0.0.1','network.trr.mode':5,
    ...((headedWebgl||process.env.FIREFOX_SOFTWARE_WEBGL==='1')?{'webgl.force-enabled':true,'webgl.disable-fail-if-major-performance-caveat':true,'gfx.webrender.software':true}:{}),
  }).map(([k,v])=>`user_pref(${JSON.stringify(k)},${JSON.stringify(v)});`).join('\n'));
  // A real headed window can hang on BiDi setViewport before X11 maps
  // it. For the strict desktop lane use startup dimensions and measure the
  // resulting content viewport, not a requested window size.
  const proc=launch(process.env.FIREFOX_BIN||'firefox',[...(headedWebgl?['--width','1280','--height','900']:['--headless']),'--no-remote','--profile',profile,'--remote-debugging-port','0','about:blank'],headedWebgl?{LIBGL_ALWAYS_SOFTWARE:'1',MOZ_ENABLE_WAYLAND:'0'}:{});
  const endpoint=await until('Firefox BiDi',()=>proc.output.match(/WebDriver BiDi listening on (ws:\/\/127\.0\.0\.1:\d+)/)?.[1],30000);
  const ws=new WebSocket(`${endpoint}/session`);await new Promise((ok,fail)=>{ws.addEventListener('open',ok,{once:true});ws.addEventListener('error',fail,{once:true});});
  let id=0;const pending=new Map(), errors=[], expectedStreamErrors=[];
  ws.addEventListener('message',e=>{
    const m=JSON.parse(e.data);if(m.id){pending.get(m.id)?.(m);pending.delete(m.id);}
    else if(m.method==='log.entryAdded'&&m.params.type==='javascript'&&m.params.level==='error'){
      // Firefox reports deliberately rejected native EventSource requests as
      // JavaScript-level console errors. Count only that exact local transport
      // diagnostic while the fixture is actively rejecting requests; every
      // other JavaScript error must still fail the test.
      const expected=`Firefox can’t establish a connection to the server at ${proxyOrigin}/api/v1/live/changes.`;
      if(rejectStreams&&failedStreams>0&&m.params.text===expected)expectedStreamErrors.push(m.params.text);
      else errors.push(m.params.text);
    }
  });
  function call(method,params={}){return new Promise((ok,fail)=>{const key=++id,t=setTimeout(()=>{pending.delete(key);fail(Error(`${method} timeout`));},30000);pending.set(key,m=>{clearTimeout(t);m.type==='error'?fail(Error(`${method}: ${m.error} ${m.message}`)):ok(m.result);});ws.send(JSON.stringify({id:key,method,params}));});}
  const session=await call('session.new',{capabilities:{alwaysMatch:{}}});
  if(headedWebgl)assert.equal(session.capabilities['moz:headless'],false,'strict Firefox WebGL must be headed');
  const ctx=(await call('browsingContext.getTree')).contexts[0].context;
  await call('session.subscribe',{events:['log.entryAdded']});
  const setSize=(width,height)=>call('browsingContext.setViewport',{context:ctx,viewport:{width,height},devicePixelRatio:1});
  const ev=async expression=>{const r=await call('script.evaluate',{expression,target:{context:ctx},awaitPromise:true});if(r.type==='exception')throw Error(r.exceptionDetails.text);return r.result.value;};
  return {description:`Firefox ${session.capabilities.browserVersion} (${session.capabilities.platformName}, ${session.capabilities['moz:headless']?'headless':'headed'})`,setSize,ev,errors,expectedStreamErrors,
    open:url=>call('browsingContext.navigate',{context:ctx,url,wait:'complete'}),
    async close(){try{await call('session.end');}finally{ws.close();}}};
}
async function webkit(){
  // Use native WebKitGTK's WebDriver. This is not Apple Safari. The port is
  // selected on loopback; release immediately before starting the driver.
  const probe=createServer();probe.listen(0,'127.0.0.1');await once(probe,'listening');const port=probe.address().port;await new Promise(ok=>probe.close(ok));
  const proc=launch(process.env.WEBKIT_WEBDRIVER||'WebKitWebDriver',[`--port=${port}`,'--host=127.0.0.1'],{http_proxy:'http://127.0.0.1:9',https_proxy:'http://127.0.0.1:9',no_proxy:'127.0.0.1,localhost',HTTP_PROXY:'http://127.0.0.1:9',HTTPS_PROXY:'http://127.0.0.1:9',NO_PROXY:'127.0.0.1,localhost',GSETTINGS_BACKEND:'memory',GTK_USE_PORTAL:'0',GIO_USE_VFS:'local',DBUS_SESSION_BUS_ADDRESS:`unix:path=${join(work,'no-dbus')}`,XDG_CACHE_HOME:join(work,'cache'),XDG_CONFIG_HOME:join(work,'config'),XDG_DATA_HOME:join(work,'data')});
  const addr=`http://127.0.0.1:${port}`;
  await until('WebKitWebDriver',()=>fetch(`${addr}/status`).then(r=>r.ok).catch(()=>false));
  async function call(path,body,method=body?'POST':'GET'){
    const r=await fetch(`${addr}${path}`,{method,signal:AbortSignal.timeout(45000),headers:{'Content-Type':'application/json'},...(body?{body:JSON.stringify(body)}:{})});
    const result=await r.json();if(!r.ok||result.value?.error)throw Error(`${path}: ${JSON.stringify(result.value)}`);return result.value;
  }
  const session=await call('/session',{capabilities:{alwaysMatch:{browserName:'MiniBrowser',proxy:{proxyType:'manual',httpProxy:'127.0.0.1:9',sslProxy:'127.0.0.1:9',noProxy:['127.0.0.1','localhost']}}}});
  const base=`/session/${session.sessionId}`;
  const ev=expression=>call(`${base}/execute/sync`,{script:`return (${expression});`,args:[]});
  const setSize=async(width,height)=>{
    await call(`${base}/window/rect`,{x:0,y:0,width,height});
    // WebKit's native browser shell can add decoration; target document width.
    const inset=await ev(`outerWidth-innerWidth`);if(inset)await call(`${base}/window/rect`,{x:0,y:0,width:width+inset,height});
  };
  return {description:`WebKitGTK ${session.capabilities.browserVersion??'version not reported'} (${session.capabilities.platformName??'Linux'}, MiniBrowser; not Safari)`,setSize,ev,errors:[],open:url=>call(`${base}/url`,{url}),close:()=>call(base,undefined,'DELETE')};
}

async function cleanup(){
  for(const child of children)if(child.pid)try{process.kill(-child.pid,'SIGKILL');}catch{}
  for(const server of servers){server.closeAllConnections();server.close();}
  for(const child of children){child.stdout.destroy();child.stderr.destroy();}
  await Promise.race([Promise.all(children.map(child=>child.closed)),delay(2000)]);
  await rm(work,{recursive:true,force:true,maxRetries:5});
}
for(const signal of ['SIGINT','SIGTERM','SIGHUP'])process.once(signal,async()=>{await cleanup();process.exit(1);});

try {
  const app=launch(resolve(binary),[],{CONTROL_ROOM_BIND:'127.0.0.1:0',CONTROL_ROOM_OFFLINE:'1',CONTROL_ROOM_DATABASE:''});
  const upstream=await until('offline Rust server',()=>app.output.match(/: (http:\/\/127\.0\.0\.1:\d+)/)?.[1]);
  const proxy=await listen((req,res)=>{
    const u=releaseRelayTarget(req.url,upstream);
    if(!u){res.writeHead(400).end();return;}
    if(u.pathname==='/api/v1/live/changes'){
      if(rejectStreams){failedStreams++;res.writeHead(503).end();return;}
      res.writeHead(200,{'Content-Type':'text/event-stream','Cache-Control':'no-store','X-Accel-Buffering':'no'});streams.push(res);writeEvent(res,[]);return;
    }
    if(responses[u.pathname]){res.writeHead(200,{'Content-Type':'application/json','Cache-Control':'no-store'}).end(JSON.stringify(responses[u.pathname](u.searchParams)));return;}
    if(u.pathname==='/__smoke_no_webgl.js'){res.writeHead(200,{'Content-Type':'application/javascript'}).end(`const getContext=HTMLCanvasElement.prototype.getContext; HTMLCanvasElement.prototype.getContext=function(type,...args){ return /webgl/.test(type)?null:getContext.call(this,type,...args); };`);return;}
    const relay=request(u,{method:req.method,headers:{...req.headers,host:new URL(upstream).host,'accept-encoding':'identity'}},reply=>{
      if(u.pathname==='/'&&u.searchParams.has('without_webgl')){
        let body='';reply.setEncoding('utf8');reply.on('data',chunk=>body+=chunk);reply.on('end',()=>{const headers={...reply.headers};delete headers['content-length'];res.writeHead(reply.statusCode,headers).end(body.replace('<head>','<head><script src="/__smoke_no_webgl.js"></script>'));});
      }else{res.writeHead(reply.statusCode,reply.headers);reply.pipe(res);}
    });relay.on('error',()=>{if(!res.headersSent)res.writeHead(502);res.end();});res.on('close',()=>relay.destroy());req.pipe(relay);
  });
  browser=await (isFirefox?firefox(origin(proxy)):webkit());console.log(browser.description);
  const {ev,open,setSize}=browser, url=origin(proxy);
  const wait=async(label,expression)=>{try{return await until(label,()=>ev(expression));}catch(e){throw Error(`${e.message}\nPage: ${await ev('document.body?.innerText.slice(0,1200)')}`);}};
  const activate=selector=>ev(`document.querySelector(${JSON.stringify(selector)}).click()||true`);
  const navigate=async label=>ev(`Array.from(document.querySelectorAll('nav[aria-label="Views"] button')).find(e=>e.textContent.trim()===${JSON.stringify(label)}).click()||true`);
  const marker=value=>`document.querySelector('.zone-marker[data-zone=SE4] span')?.textContent===${JSON.stringify(String(value))}`;
  if(!headedWebgl)await setSize(1280,900);
  await open(url+'/');
  const desktopViewport=await ev('JSON.stringify({width:innerWidth,height:innerHeight})');
  const {width:desktopWidth,height:desktopHeight}=JSON.parse(desktopViewport);
  console.log(`Desktop layout: ${desktopWidth}x${desktopHeight}px actual viewport`);
  if(headedWebgl)assert.ok(desktopWidth>=900&&desktopHeight>=600,'strict WebGL lane requires a desktop content viewport');
  await wait('map data or explicit WebGL fallback',`${marker(84)} || document.querySelector('.map-fallback')?.textContent.includes('Map unavailable')`);
  const mapRendered=await ev(`Boolean(document.querySelector('.maplibregl-canvas') && document.querySelector('.zone-marker'))`);
  console.log(`Map WebGL rendering: ${mapRendered?'yes':'no (explicit fallback)'}`);
  if(headedWebgl){
    assert.equal(mapRendered,true,'strict headed Firefox WebGL lane requires a real rendered map');
    const visibleContext=await ev(`(()=>{
      const canvas=document.querySelector('.maplibregl-canvas'),priceMarker=document.querySelector('.zone-marker[data-zone=SE4]');
      const visible=e=>e&&e.getBoundingClientRect().width>0&&e.getBoundingClientRect().height>0&&getComputedStyle(e).visibility==='visible';
      if(!visible(canvas)||!visible(priceMarker))return false;
      const gl=canvas.getContext('webgl2')||canvas.getContext('webgl');
      return Boolean(gl&&!gl.isContextLost()&&gl.drawingBufferWidth>0&&gl.drawingBufferHeight>0);
    })()`);
    assert.equal(visibleContext,true,'strict headed Firefox WebGL requires a visible canvas, price marker and live graphics context');
  }
  await wait('live frequency',`document.querySelector('.topbar')?.innerText.includes('50.02')`);
  await until('native SSE subscription',()=>streams.length>0&&europeReads>=2);
  const previous=europeReads;price=85;writeEvent(streams.at(-1),['europe']);
  await until('SSE refresh',()=>europeReads>previous);if(mapRendered)await wait('updated map price',marker(85));
  const count=streams.length;streams.at(-1).end();price=86;
  await until('native SSE reconnection',()=>streams.length>count,40000);
  if(mapRendered)await wait('catch-up after reconnect',marker(86));
  console.log('Native SSE refresh/reconnect OK');
  // The Area price is observable even when WebGL is unavailable. Use the same
  // announced short refresh and rejected-stream scenario as the Chromium SSE
  // suite, and require a visible update from polling, not merely a request.
  const areaLive=url+'/?view=area&zone=SE4';
  const areaPrice=value=>`document.querySelector('.inspector .chart-head strong')?.textContent===${JSON.stringify(String(value))}`;
  const previousStreams=streams.length;await open(areaLive);
  await wait('live Area price',areaPrice(86));
  await until('Area SSE subscription',()=>streams.length>previousStreams);
  next=1000;price=90;writeEvent(streams.at(-1),['europe']);
  await wait('Area SSE price',areaPrice(90));
  rejectStreams=true;streams.at(-1).end();price=91;
  await wait('polling catches up while SSE fails',areaPrice(91));
  await until('genuine rejected stream attempts',()=>failedStreams>=2,18000);
  // Refresh after the simulated service interruption: matching bundled page
  // and client must read the new snapshot and resume normal event updates.
  rejectStreams=false;next=900000;price=92;
  const reloadStreams=streams.length;await open(areaLive);
  await wait('refreshed matching Area price',areaPrice(92));
  await until('SSE restored after refresh',()=>streams.length>reloadStreams);
  price=93;writeEvent(streams.at(-1),['europe']);
  await wait('SSE after refresh',areaPrice(93));
  console.log('Native polling fallback and refresh recovery OK');
  // Selected-area frequency is local to the correct synchronous grid, with
  // the exact source's returned credit, including on non-Chromium engines.
  const chip='.topbar .frequency-chip';
  const measured=(selector,id,name,hz)=>`document.querySelector(${JSON.stringify(selector)})?.dataset.area===${JSON.stringify(id)} && document.querySelector(${JSON.stringify(selector+' summary .name')})?.textContent===${JSON.stringify(name)} && document.querySelector(${JSON.stringify(selector+' summary strong')})?.textContent.includes(${JSON.stringify(hz.toFixed(2)+' Hz')})`;
  for(const [zone,id,name,provider,hz] of grids){
    await open(url+'/?view=area&zone='+zone);
    await wait(name+' selected-area frequency',measured(chip,id,name,hz));
    await activate(chip+' summary');
    await wait(name+' exact source credit',`document.querySelector(${JSON.stringify(chip+' .frequency-popover')})?.innerText.includes(${JSON.stringify(source(provider).attribution)})`);
  }
  await open(areaLive);await wait('Nordic frequency again',measured(chip,'NSA','Nordic grid',50.02));
  console.log('Four selected synchronous grids and exact source credits OK');
  await wait('Area SVG chart',`Boolean(document.querySelector('.inspector svg'))`);
  await navigate('Links');await wait('physical link',`Array.from(document.querySelectorAll('.live-table tr')).some(r=>r.innerText.includes('SE3')&&r.innerText.includes('SE4')&&r.innerText.includes('3,800'))`);
  console.log('Area SVG chart and Links OK');
  const bookmark=url+'/?zone=SE4&at='+encodeURIComponent(iso(selected));
  for(let i=0;i<2;i++){
    const count=historyRequests.length;await open(bookmark);
    await wait('map historical frequency',`document.querySelector('.topbar .historical-frequency')?.innerText.includes('50.06')`);
    await until('exact stored-time request',()=>historyRequests.slice(count).some(r=>r.at===iso(selected)&&r.zone==='SE4'));
    assert.equal(await ev(`new URLSearchParams(location.search).get('at')`),iso(selected),'map bookmark preserves exact UTC on reload');
    if(mapRendered)await wait('historical price',marker(17));
  }
  const areaBookmark=url+'/?view=area&zone=SE4&at='+encodeURIComponent(iso(selected));
  const areaStart=historyRequests.length;await open(areaBookmark);
  await wait('Area exact historical time',`document.querySelector('.selected-time[data-at]')?.getAttribute('data-at')===${JSON.stringify(iso(selected))}`);
  await until('Area stored-only request',()=>historyRequests.slice(areaStart).some(r=>r.at===iso(selected)&&r.zone==='SE4'&&r.storedOnly==='true'));
  await open(bookmark); await wait('map historical frequency again',measured('.topbar .historical-frequency','NSA','Nordic grid',50.06));
  console.log('Historical selection / frequency OK');
  if(!headedWebgl){
    await setSize(390,844);
    const continental=url+'/?view=area&zone=DE_LU&at='+encodeURIComponent(iso(selected));
    await open(continental);
    const hist='.topbar .historical-frequency';
    await wait('mobile selected historical Continental grid',measured(hist,'CESA','Continental grid',49.75));
    await activate(hist+' summary');
    await wait('mobile historical exact source credit',`document.querySelector(${JSON.stringify(hist+' .frequency-popover')})?.innerText.includes(${JSON.stringify(source('rebase-mavir').attribution)})`);
    assert.equal(await ev(`(()=>{const r=document.querySelector(${JSON.stringify(hist+' .frequency-popover')}).getBoundingClientRect();return r.left>=0&&r.right<=innerWidth+1&&r.width>0})()`),true,'frequency popover remains within the viewport');
    historicalMissingArea='CESA';await open(continental);
    await wait('missing Continental sample does not substitute another area',`document.querySelector(${JSON.stringify(hist)})?.dataset.area==='CESA' && document.querySelector(${JSON.stringify(hist+' .frequency-unavailable')})!==null`);
    historicalMissingArea=null;await open(bookmark);
    await wait('mobile layout',`innerWidth<=680 && Boolean(document.querySelector('.nav-toggle')?.getClientRects().length)`);
    const mobileWidth=await ev('innerWidth'); console.log(`Mobile layout: ${mobileWidth}px actual viewport${mobileWidth!==390?' (native window constrained; 390px not verified)':''}`);
    assert.equal(await ev(`document.documentElement.scrollWidth<=document.documentElement.clientWidth`),true,'no page overflow at mobile width');
    await activate('.nav-toggle');await wait('mobile menu',`document.querySelector('.nav-toggle').getAttribute('aria-expanded')==='true'`);
    await navigate('Sources');await wait('Sources catalogue',`document.body.innerText.includes('Data sources') && document.body.innerText.includes('ENTSO-E')`);
    console.log('Mobile navigation / Sources OK');
    await setSize(1280,900);
  }else{
    // The full headless Firefox lane still proves mobile and fallback.
    // Do not claim a mobile viewport from this fixed-size headed window.
    await navigate('Sources');await wait('Sources catalogue',`document.body.innerText.includes('Data sources') && document.body.innerText.includes('ENTSO-E')`);
    console.log('Headed Firefox desktop map and Sources verified; mobile covered in separate headless Firefox lane');
  }
  await open(url+'/?without_webgl=1');
  await wait('forced WebGL fallback',`document.querySelector('.map-fallback')?.textContent.includes('Map unavailable')`);
  await navigate('Links');await wait('fallback link table',`document.body.innerText.includes('3,800')`);
  // The actual offline server, without any injected measurement fixtures.
  await open(upstream+'/?view=coverage');await wait('real offline coverage',`document.body.innerText.includes('Coverage')&&document.body.innerText.toLowerCase().includes('offline')`);
  if(isFirefox){
    assert.deepEqual(browser.errors,[]);
    console.log(`Firefox intentional rejected-stream diagnostics: ${browser.expectedStreamErrors.length}; unexpected JavaScript errors: 0`);
  }
  console.log(headedWebgl?'PASS: strict real headed Firefox WebGL desktop map, live/history marker updates, navigation, SVG chart, physical link, exact historical Map/Area permalink, four synchronous-grid labels/source credits, native SSE refresh/reconnect, polling fallback, tab reload recovery, Sources, forced WebGL fallback, genuine offline Coverage.':'PASS: navigation, map/fallback, SVG chart, physical link, exact historical Map/Area permalink, four synchronous-grid labels/source credits and missing history, native SSE refresh/reconnect, polling fallback, tab reload recovery, mobile nav/no horizontal overflow, sources, forced WebGL fallback, genuine offline Coverage.');
} finally {
  if(browser) await browser.close().catch(()=>{});
  await cleanup();
}
