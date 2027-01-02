// The actual Svelte view in Chromium; invented catalogue and deferred responses.
// No provider, production data or external requests.
import assert from 'node:assert/strict';
import { setTimeout as delay } from 'node:timers/promises';
const [debug,app]=process.argv.slice(2).map(s=>new URL(s));
for(const url of [debug,app])assert.equal(url.hostname,'127.0.0.1');
const target=(await(await fetch(new URL('/json',debug))).json()).find(p=>p.type==='page');
const ws=new WebSocket(target.webSocketDebuggerUrl);
await new Promise((ok,fail)=>{ws.addEventListener('open',ok,{once:true});ws.addEventListener('error',fail,{once:true});});
let id=0;
const replies=new Map(), errors=[], foreign=[], pages=[], charts=[], histories=[], held=[];
let hold=()=>false, holdCatalog=false, manyHistory=false;
async function call(method,params={}){
  const key=++id;
  const promise=new Promise((ok,fail)=>{
    const timer=setTimeout(()=>{replies.delete(key);fail(Error(method+' timeout'));},15000);
    replies.set(key,m=>{clearTimeout(timer);m.error?fail(Error(JSON.stringify(m.error))):ok(m.result)});
  });
  ws.send(JSON.stringify({id:key,method,params}));return promise;
}
const row=(id,measure,area,source,variant='',unit='MW',to_area=null)=>({id,measure,area_kind:to_area?'border':'zone',area,to_area,source,variant,unit});
const original=[
  row(1,'physical_flow','SE3','a','','MW','SE4'),row(2,'physical_flow','SE3','b','','MW','SE4'),
  row(3,'generation','SE1','b','solar'),row(4,'generation','SE4','a','solar'),
  row(5,'generation','SE4','b','wind'),row(6,'generation','SE4','b','solar'),row(7,'generation','SE4','b','solar','GW'),
];
const day='2026-12-29', oldDay='2026-12-27', newDay='2026-12-28';
const at=(d,time='06:00')=>Date.parse(d+'T'+time+'Z')/1000;
const rate=(id,area,unit,date,source='ecb')=>({...row(id,'exchange_rate',area,source,'',unit),area_kind:'currency',latest_start_s:at(date,'00:00')});
original.push(row(10,'physical_flow','AT','a','','MW','CH'),rate(8,'SEK','SEK/EUR',newDay),rate(9,'GBP','EUR/GBP',newDay),rate(11,'UAH','EUR/UAH',day,'nbu'));
let catalog=original;
const keyFor=(q,r)=>{const s=catalog.find(s=>s.id===r[0]);switch(q.sort??'start'){
 case 'start':return r[1];case 'area':return s.to_area?s.area+' → '+s.to_area:s.area;case 'source':return s.source;case 'variant':return s.variant;case 'value':return r[3];case 'unit':return s.unit;case 'status':return r[4]?'Estimated':'Recorded';case 'written':return r[5];case 'latest':return s.latest_start_s??null; }};
const compare=(a,b,desc)=>a===b?0:a===null?1:b===null?-1:(a<b?-1:1)*(desc?-1:1);
const sortHistory=(q,rows)=>rows.sort((a,b)=>compare(keyFor(q,a),keyFor(q,b),q.desc)||a[0]-b[0]||a[1]-b[1]);
const valueFor=q=>q.from===at(oldDay)?777:q.from===at(newDay)?888:q.from===at(day)?42:17;
const answer=(requestId,value)=>call('Fetch.fulfillRequest',{requestId,responseCode:200,responseHeaders:[{name:'Content-Type',value:'application/json'}],body:Buffer.from(JSON.stringify(value)).toString('base64')});
ws.addEventListener('message',event=>{
  const m=JSON.parse(event.data);
  if(m.id){replies.get(m.id)?.(m);replies.delete(m.id);return;}
  if(m.method==='Runtime.exceptionThrown'){errors.push(m.params.exceptionDetails);return;}
  if(m.method!=='Fetch.requestPaused')return;
  const {requestId,request}=m.params,url=new URL(request.url);
  async function respond(){
    if(url.origin!==app.origin){foreign.push(url.origin);await call('Fetch.failRequest',{requestId,errorReason:'BlockedByClient'});return;}
    if(url.pathname==='/api/v1/live/data'&&request.method==='GET'){
      if(holdCatalog){held.push({kind:'catalog',requestId,result:catalog});return;}
      await answer(requestId,catalog);return;
    }
    const kind=url.pathname==='/api/v1/live/data/chart'?'chart':url.pathname==='/api/v1/live/data'?'page':url.pathname==='/api/v1/live/data/history'?'history':null;
    if(kind){
      const q=JSON.parse(request.postData);
      (kind==='chart'?charts:kind==='history'?histories:pages).push(q);
      const value=valueFor(q), observation=[q.ids[0],q.from,Math.min(q.to,q.from+900),value,0,q.from];
      let result=kind==='chart'?{covered:900,legacy_unverified:0,count:value===777?2:1,points:[observation]}:{rows:[observation],legacy_rows:[],next:null};
      if(kind==='history'){
        if(manyHistory && q.ids.every(id=>[8,9,11,12].includes(id))){
          const all=q.ids.flatMap(id=>Array.from({length:601},(_,i)=>{const latest=catalog.find(s=>s.id===id).latest_start_s;const start=latest-(i+Math.floor(i/5)*2)*86400;return [id,start,start+86400,(id===8?11.33:id===9?1.19:0.007)-i*0.0001,i%10===1?1:0,start];}));
          sortHistory(q,all);
          const offset=q.after?all.findIndex(r=>r[0]===q.after.series_id&&r[1]===q.after.start_s)+1:0, rows=all.slice(offset,offset+100), last=rows.at(-1);
          await answer(requestId,{rows,legacy_rows:[],next:offset+100<all.length?{key:keyFor(q,last),series_id:last[0],start_s:last[1]}:null});return;
        }
        const rates=q.ids.every(id=>[8,9,11,12].includes(id));
        const rows=rates?q.ids.map(id=>{const series=catalog.find(s=>s.id===id);const start=series.latest_start_s;return [id,start,start+86400,id===8?11.33:id===9?1.19:0.007,0,start];}):[[q.ids[0],at(day),at(day)+900,17,0,at(day)]];
        sortHistory(q,rows);
        await answer(requestId,{rows,legacy_rows:[],next:null});return;
      }
      if(q.ids.every(id=>[8,9,11,12].includes(id))){
        const rates=q.ids.map(id=>{const series=catalog.find(s=>s.id===id);const recorded=q.from===series.latest_start_s;return [id,q.from,q.to,recorded?(id===8?11.33:id===9?1.19:0.007):null,recorded?0:null,recorded?q.from:null];});
        const points=rates.filter(r=>r[3]!==null);
        result=kind==='chart'?{covered:points.length*86400,legacy_unverified:0,count:points.length,points}:{rows:rates,next:null};
      }
      if(hold(kind,q)){held.push({kind,q,requestId,result});return;}
      await answer(requestId,result);return;
    }
    await call('Fetch.continueRequest',{requestId});
  }
  void respond().catch(e=>{if(!/Invalid InterceptionId|Invalid requestId/i.test(String(e)))errors.push(String(e));});
});
async function evaluate(expression){
  const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});
  if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;
}
async function waitFor(predicate,message){
  for(let i=0;i<150;i++){if(await predicate())return;await delay(60);}
  throw Error('Timed out: '+message+'\n'+await evaluate('document.body.innerText.slice(0,2200)'));
}
const until=expression=>waitFor(()=>evaluate(expression),expression);
const click=(expression)=>evaluate(expression+'.click()');
const text=selector=>evaluate(`document.querySelector(${JSON.stringify(selector)})?.textContent.trim()`);
const nav=name=>evaluate(`[...document.querySelectorAll('nav[aria-label="Views"] button')].find(e=>e.textContent.trim()===${JSON.stringify(name)}).click()`);
const set=async(selector,value,event='input')=>evaluate(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});e.value=${JSON.stringify(value)};e.dispatchEvent(new Event(${JSON.stringify(event)},{bubbles:true}));})()`);
async function seriesOnly(label,selection){
  await click(`[...document.querySelectorAll('.explorer details summary')].find(e=>e.textContent.startsWith(${JSON.stringify(label)}))`);
  const all=`[...document.querySelectorAll('.explorer details[open] label')].find(e=>e.textContent.trim()==='All')`;
  if(!await evaluate(all+".querySelector('input').checked"))await click(all);
  await click(all);
  await click(`[...document.querySelectorAll('.explorer details[open] label')].find(e=>e.textContent.trim()===${JSON.stringify(selection)})`);
}
const dateSelector='.explorer input[type=date]';
const field=(type,i=0)=>`document.querySelectorAll('.explorer input[type=${type}]')[${i}]`;
async function inputAt(type,i,value){
  await evaluate(`(()=>{const e=${field(type,i)};e.value=${JSON.stringify(value)};e.dispatchEvent(new Event('input',{bubbles:true}));})()`);
}
const valueText=()=>text('.explorer tbody td:nth-child(5)');
const btn=name=>`[...document.querySelectorAll('.explorer button')].find(e=>e.textContent.trim()===${JSON.stringify(name)})`;
const rowReady=value=>until(`document.querySelector('.explorer tbody td:nth-child(5)')?.textContent.trim()===${JSON.stringify(String(value))}`);
const key=(key,code,vk)=>call('Input.dispatchKeyEvent',{type:key==='Enter'?'keyDown':'rawKeyDown',key,code,windowsVirtualKeyCode:vk,...(key==='Enter'?{text:'\r'}:{})}).then(()=>call('Input.dispatchKeyEvent',{type:'keyUp',key,code,windowsVirtualKeyCode:vk}));
async function releaseHeld(){
  for(const entry of held.splice(0)){
    try{await answer(entry.requestId,entry.result);}catch(error){if(!/Invalid InterceptionId|Invalid requestId/i.test(String(error)))throw error;}
  }
}
async function assertSaved(date=day){
  await rowReady(valueFor({from:at(date)}));
  const q=pages.at(-1), chart=charts.at(-1);
  assert.deepEqual(q,{ids:[6],from:at(date),to:at(date,'18:00'),sort:'value',desc:true,status:'Recorded',min:0,max:100,search:'sample',after:null});
  assert.deepEqual(chart,{ids:[6],from:q.from,to:q.to});
  assert.equal(await evaluate(`document.querySelector('${dateSelector}').value`),date);
  assert.equal(await evaluate(`${field('time',0)}.value`),'06:00');
  assert.equal(await evaluate(`${field('time',1)}.value`),'18:00');
  assert.match(await text('.active-filters'),/Generation · MW/);
  assert.match(await text('.active-filters'),/min 0\s*· max 100\s*· Search: sample/);
  const params=new URLSearchParams(await evaluate('location.search'));
  assert.equal(params.get('view'),'data');assert.equal(params.get('measure'),'generation');assert.equal(params.get('unit'),'MW');assert.deepEqual(params.getAll('dataArea'),['SE4']);assert.deepEqual(params.getAll('source'),['b']);assert.deepEqual(params.getAll('variant'),['solar']);assert.equal(params.get('date'),date);assert.equal(params.get('dataFrom'),'06:00');assert.equal(params.get('dataUntil'),'18:00');assert.equal(params.get('min'),'0');assert.equal(params.get('max'),'100');assert.equal(params.get('status'),'Recorded');assert.equal(params.get('sort'),'value');assert.ok(!params.toString().includes('sample'),'search stays in tab, not shared URL');
  assert.equal(await evaluate(`JSON.stringify(history.state)?.includes('sample')??false`),false);
}
try{
  await call('Page.enable');await call('Runtime.enable');
  await call('Fetch.enable',{patterns:[{urlPattern:'http*',requestStage:'Request'}]});
  // Model an adapter which completes an abandoned request despite cancellation.
  // The actual AbortController and request-identity guard still run in the view.
  await call('Page.addScriptToEvaluateOnNewDocument',{source:`(()=>{
    const real=window.fetch;
    window.fetch=(request,init)=>{
      if(request instanceof Request && new URL(request.url).pathname.startsWith('/api/v1/live/data'))
        return real(new Request(request,{signal:new AbortController().signal}),{...init,signal:undefined});
      return real(request,init);
    };
  })()`});
  await call('Emulation.setDeviceMetricsOverride',{width:1440,height:900,deviceScaleFactor:1,mobile:false});
  await call('Page.navigate',{url:new URL('?view=data',app).href});
  await rowReady(17);
  assert.deepEqual(histories.at(-1),{ids:[1,2,10],desc:true,after:null},'default all flows, no date');
  assert.equal(charts.length,0);assert.equal(pages.length,0);
  assert.equal(await evaluate('location.search'),'?view=data');
  await set('.explorer .filters select','exchange_rate','change');
  await until(`document.querySelector('.active-filters')?.textContent.includes('All units') && document.querySelectorAll('.explorer tbody tr').length===3`);
  assert.deepEqual(histories.at(-1),{ids:[8,9,11],desc:true,after:null});
  assert.equal(await evaluate(`document.querySelector('${dateSelector}').value`),'','no implicit date even for rates');
  assert.equal(charts.length,0);assert.equal(pages.length,0);
  assert.match(await text('.explorer details:first-of-type summary'),/CurrenciesAll/);
  assert.match(await text('.explorer tbody tr:first-child'),/UAH.*0\.007.*EUR\/UAH.*Recorded/);
  assert.match(await text('.explorer tbody tr:nth-child(2)'),/SEK.*11\.33.*SEK\/EUR.*Recorded/);
  assert.match(await text('.explorer tbody tr:last-child'),/GBP.*1\.19.*EUR\/GBP.*Recorded/);
  assert.equal(new URLSearchParams(await evaluate('location.search')).get('measure'),'exchange_rate');
  // Every displayed header is a real server-side sort across all dates. The
  // mixed-unit value column is explicitly raw, not a converted comparison.
  const sortHeader=label=>`[...document.querySelectorAll('.explorer th button')].find(e=>e.textContent.trim().startsWith(${JSON.stringify(label)}))`;
  async function sortBy(label,sort,desc){
    const count=histories.length;await click(sortHeader(label));await waitFor(()=>histories.length>count,'all-history sort request');
    await until(`${sortHeader(label)}.parentElement.getAttribute('aria-sort')===${JSON.stringify(desc?'descending':'ascending')}`);
    assert.equal(histories.at(-1).sort??'start',sort);assert.equal(histories.at(-1).desc,desc);assert.equal(histories.at(-1).after,null);
    const params=new URLSearchParams(await evaluate('location.search'));assert.equal(params.get('sort')??'start',sort);assert.equal(params.get('order')??'desc',desc?'desc':'asc');
  }
  for(const [label,sort] of [['Area','area'],['Source','source'],['Variant','variant'],['Value (raw)','value'],['Unit','unit'],['Status','status'],['Written','written'],['Latest recorded date','latest']]){await sortBy(label,sort,false);await sortBy(label,sort,true);}
  await sortBy('Value (raw)','value',false);await until(`document.querySelector('.explorer tbody td:nth-child(5)')?.textContent.trim()==='0.007'`);
  await call('Page.reload',{ignoreCache:true});await until(`document.querySelector('.explorer tbody td:nth-child(5)')?.textContent.trim()==='0.007'`);assert.equal(histories.at(-1).sort,'value');assert.equal(histories.at(-1).desc,false);
  await sortBy('Interval','start',false);await sortBy('Interval','start',true);
  // Tall desktop fills the remaining viewport, even with no comparable
  // chart; a single currency restores a genuine chart from the loaded page.
  const tableGeometry=()=>evaluate(`(()=>{const s=document.querySelector('.explorer .scroll'),r=s.getBoundingClientRect(),m=document.querySelector('main').getBoundingClientRect(),h=s.querySelector('th');return{top:r.top+scrollY,height:r.height,bottom:m.bottom+scrollY,viewport:innerHeight,max:parseFloat(getComputedStyle(s).maxHeight),tableScroll:s.scrollHeight,sticky:getComputedStyle(h).position,headTop:h.getBoundingClientRect().top-r.top,docWidth:document.documentElement.scrollWidth,client:document.documentElement.clientWidth};})()`);
  async function tallFit(){await waitFor(async()=>{const g=await tableGeometry();return Math.abs(g.bottom-g.viewport)<12&&g.height>800&&g.tableScroll>g.height;},'remaining viewport filled');const g=await tableGeometry();assert.equal(g.sticky,'sticky');assert.equal(g.docWidth,g.client);return g;}
  manyHistory=true;
  await call('Emulation.setDeviceMetricsOverride',{width:1315,height:1875,deviceScaleFactor:1,mobile:false});
  await click(btn('Refresh'));
  await until(`document.querySelectorAll('.explorer tbody tr').length===100 && document.querySelector('.history-preview')?.textContent.includes('Choose one unit')`);
  const mixed=await tallFit();assert.equal(await evaluate(`document.querySelector('.history-preview svg')===null`),true);
  await seriesOnly('Currencies','SEK');
  await until(`document.querySelectorAll('.explorer tbody tr').length===100 && document.querySelector('.history-preview svg')?.textContent.includes('2026-') && document.querySelector('.history-preview')?.textContent.includes('100 plotted intervals')`);
  assert.match(await text('.history-preview h2'),/SEK\/EUR/);
  assert.equal(await evaluate(`document.querySelector('${dateSelector}').value`),'');
  assert.equal(new URLSearchParams(await evaluate('location.search')).get('dataArea'),'SEK');
  assert.equal(new URLSearchParams(await evaluate('location.search')).has('date'),false);
  const plot=await tallFit();assert.ok(plot.top>mixed.top&&plot.height<mixed.height,'graph consumes its actual height, table fills remaining');
  const caption=await text('.history-preview .section-header span');
  await evaluate(`document.querySelector('.explorer .scroll').scrollTop=999999`);
  await until(`document.querySelectorAll('.explorer tbody tr').length===200 && document.querySelector('.history-preview')?.textContent.includes('200 plotted intervals')`);
  assert.notEqual(await text('.history-preview .section-header span'),caption,'older page extends the actual preview range');
  // Sort a long series by value then request a second page. The mock returns
  // the globally sorted page, with its typed numeric key; the UI must append
  // in server order and not reuse the previous chronological cursor.
  await sortBy('Value','value',false);await until(`document.querySelectorAll('.explorer tbody tr').length===100`);
  await evaluate(`document.querySelector('.explorer .scroll').scrollTop=999999`);
  await until(`document.querySelectorAll('.explorer tbody tr').length===200`);
  const sorted=await evaluate(`[...document.querySelectorAll('.explorer tbody td:nth-child(5)')].map(e=>Number(e.textContent))`);
  assert.ok(sorted.every((v,i)=>!i||v>=sorted[i-1]));assert.equal(histories.at(-1).sort,'value');assert.equal(histories.at(-1).after.key,sorted[99]);
  await sortBy('Interval','start',false);await sortBy('Interval','start',true);
  await until(`document.querySelectorAll('.explorer tbody tr').length===100`);
  await evaluate(`document.querySelector('.explorer .scroll').scrollTop=999999`);await until(`document.querySelectorAll('.explorer tbody tr').length===200`);
  const scrolled=await tableGeometry();assert.ok(Math.abs(scrolled.headTop)<3,'sticky header stays in scroll viewport');
  assert.equal(charts.length,0,'preview only consumes raw loaded history pages, no chart API');
  await call('Emulation.setDeviceMetricsOverride',{width:1440,height:900,deviceScaleFactor:1,mobile:false});
  await waitFor(async()=>{const g=await tableGeometry();return g.viewport===900&&g.max>=240&&g.docWidth===g.client&&(Math.abs(g.bottom-g.viewport)<12||Math.abs(g.height-240)<2);},'ordinary desktop fits or scrolls at the minimum height');
  const ordinary=await tableGeometry();
  await evaluate(`${btn('Load more')}.scrollIntoView({block:'center'})`);
  assert.ok(await evaluate(`(()=>{const b=${btn('Load more')},r=b.getBoundingClientRect();return r.top>=0&&r.bottom<=innerHeight&&b.contains(document.elementFromPoint(r.left+r.width/2,r.top+r.height/2));})()`),'Load more remains reachable on the outer page');
  await evaluate('window.scrollTo(0,0)');
  await call('Emulation.setDeviceMetricsOverride',{width:320,height:800,deviceScaleFactor:1,mobile:true});
  await waitFor(async()=>{const g=await tableGeometry();return g.client===320&&g.docWidth===g.client&&Math.abs(g.height-240)<2&&g.max===240&&g.bottom>g.viewport;},'mobile has minimum table height and outer scroll');
  assert.equal(await evaluate(`document.querySelector('.explorer .scroll').tabIndex`),0);
  console.log('NOTE viewport geometry '+JSON.stringify({mixed,plot,ordinary,mobile:await tableGeometry()}));
  await call('Emulation.setDeviceMetricsOverride',{width:1440,height:900,deviceScaleFactor:1,mobile:false});
  manyHistory=false;
  const currencies=`[...document.querySelectorAll('.explorer details summary')].find(e=>e.textContent.startsWith('Currencies'))`;
  if(!await evaluate(currencies+'.parentElement.open'))await click(currencies);
  const allCurrency=`[...document.querySelectorAll('.explorer details[open] label')].find(e=>e.textContent.trim()==='All')`;
  if(!await evaluate(allCurrency+".querySelector('input').checked"))await click(allCurrency);
  await until(`document.querySelectorAll('.explorer tbody tr').length===3`);

  await click(`document.querySelector('.explorer button[aria-label="Show UAH on ${day}"]')`);
  await until(`document.querySelector('.explorer tbody tr:last-child')?.textContent.includes('0.007')`);
  assert.deepEqual(pages.at(-1).ids,[8,9,11],'jumping to a rate date does not narrow other currencies');
  assert.equal(await evaluate(`document.querySelector('${dateSelector}').value`),day);
  assert.match(await text('.explorer tbody tr:first-child'),/SEK.*—.*SEK\/EUR.*Missing/);
  await click(`document.querySelector('.explorer button[aria-label="Show SEK on ${newDay}"]')`);
  await until(`document.querySelector('.explorer tbody tr:first-child')?.textContent.includes('11.33')`);
  await evaluate(`(()=>{const e=document.querySelectorAll('.explorer .filters select')[1];e.value='SEK/EUR';e.dispatchEvent(new Event('change',{bubbles:true}));})()`);
  await until(`document.querySelectorAll('.explorer tbody tr').length===1 && document.querySelector('.explorer tbody')?.textContent.includes('11.33')`);
  assert.deepEqual(pages.at(-1).ids,[8]);
  await evaluate(`(()=>{const e=document.querySelectorAll('.explorer .filters select')[1];e.value='';e.dispatchEvent(new Event('change',{bubbles:true}));})()`);
  await until(`document.querySelectorAll('.explorer tbody tr').length===3`);
  catalog=[...original,rate(12,'ISK','EUR/ISK',day)];
  await click(btn('Refresh'));
  await until(`document.querySelectorAll('.explorer tbody tr').length===4`);
  assert.deepEqual(pages.at(-1).ids,[8,9,11,12],'all selection includes newly discovered currencies on refresh');
  assert.equal(await evaluate(`document.querySelector('${dateSelector}').value`),newDay,'explicit chosen day is retained on refresh');
  // Clearing via native date input always restores raw all-history with no chart request.
  const chartCount=charts.length;
  await set(dateSelector,'');
  await until(`document.querySelector('.active-filters')?.textContent.includes('All dates') && document.querySelectorAll('.explorer tbody tr').length===4`);
  assert.deepEqual(histories.at(-1),{ids:[8,9,11,12],desc:true,after:null});
  assert.equal(charts.length,chartCount);assert.equal(new URLSearchParams(await evaluate('location.search')).has('date'),false);
  await call('Page.reload',{ignoreCache:true});
  await until(`document.querySelector('.active-filters')?.textContent.includes('All dates') && document.querySelectorAll('.explorer tbody tr').length===4`);
  assert.deepEqual(histories.at(-1).ids,[8,9,11,12]);
  catalog=original;
  await set('.explorer .filters select','generation','change');
  await set(dateSelector,day);
  await until(`document.querySelectorAll('.explorer .filters select').length===3 && document.querySelector('.active-filters')?.textContent.includes('All units') && document.querySelector('.active-filters')?.textContent.includes('5 series')`);
  await waitFor(()=>pages.at(-1).ids.join(',')==='3,4,5,6,7','all mixed-unit generation rows requested');
  await evaluate(`(()=>{const e=document.querySelectorAll('.explorer .filters select')[1];e.value='MW';e.dispatchEvent(new Event('change',{bubbles:true}));})()`);
  await until(`document.querySelectorAll('.explorer details').length===3 && document.querySelectorAll('.explorer .filters select')[1].value==='MW'`);
  await seriesOnly('Areas','SE4');await seriesOnly('Sources','b');await seriesOnly('Variants','solar');
  await set(dateSelector,day);
  await inputAt('time',0,'06:00');await inputAt('time',1,'18:00');
  await inputAt('number',0,'0');await inputAt('number',1,'100');await set('.explorer input[type=search]','sample');
  await set('.explorer section:nth-of-type(2) select','Recorded','change');
  await click(`[...document.querySelectorAll('.explorer th button')].find(e=>e.textContent.trim().startsWith('Value'))`);
  await click(`[...document.querySelectorAll('.explorer th button')].find(e=>e.textContent.trim().startsWith('Value'))`);
  await assertSaved();
  await call('Page.reload',{ignoreCache:true});
  await assertSaved();
  // Four full remounts: browser Back and menu routing from both destinations.
  for(const destination of ['Sources','Coverage']){
    for(const back of [true,false]){
      const before=pages.length;
      await nav(destination);
      await until(`document.querySelector('.explorer')===null && document.querySelector('.${destination.toLowerCase()}-view')!==null`);
      if(back)await evaluate('history.back()');else await nav('Data');
      await waitFor(()=>pages.length>before,'restored query was requested anew');
      await assertSaved();
    }
  }
  // The abandoned catalogue load completes after a later Data mount. Its
  // obsolete choices must not overwrite the parent-owned saved filters.
  await nav('Sources');await until('document.querySelector(".sources-view")!==null');
  catalog=original.filter(s=>s.measure==='physical_flow');holdCatalog=true;
  await nav('Data');await waitFor(()=>held.some(r=>r.kind==='catalog'),'abandoned catalog held');
  await nav('Coverage');await until('document.querySelector(".coverage-view")!==null');
  catalog=original;holdCatalog=false;await nav('Data');await assertSaved();
  await releaseHeld();await delay(200);await assertSaved();
  // Old chart and page complete out of order after new values are visible.
  hold=(_,q)=>q.from===at(oldDay);
  await set(dateSelector,oldDay);
  await waitFor(()=>held.some(r=>r.kind==='chart')&&held.some(r=>r.kind==='page'),'old chart and page held');
  assert.equal(await evaluate(`${btn('Export CSV')}.disabled`),true);
  assert.equal(await evaluate('document.querySelectorAll(".explorer tbody tr").length'),0);
  await set(dateSelector,newDay);await assertSaved(newDay);
  hold=()=>false;await releaseHeld();await delay(250);
  assert.equal(await valueText(),'888');assert.match(await text('.explorer section:first-of-type .section-header'),/1 observations/);
  // A stale export response must not trigger a download or affect the new query.
  await evaluate(`(()=>{const real=HTMLAnchorElement.prototype.click;window.downloads=[];HTMLAnchorElement.prototype.click=function(){if(this.download){window.downloads.push({name:this.download,text:fetch(this.href).then(r=>r.text())});return;}return real.call(this);};})()`);
  hold=(kind,q)=>kind==='page'&&q.export===true;
  await click(btn('Export CSV'));await waitFor(()=>held.some(r=>r.q.export),'held export');
  await set(dateSelector,day);await assertSaved();
  hold=()=>false;await releaseHeld();await delay(250);
  assert.equal(await evaluate('window.downloads.length'),0);
  await click(btn('Export CSV'));await until('window.downloads.length===1');
  assert.equal(await evaluate('window.downloads[0].name'),'generation-'+day+'.csv');
  assert.match(await evaluate('window.downloads[0].text'),/,42,"Recorded",/);
  // Clear a real narrowed date selection: preserve series controls, remove
  // only incompatible day controls and prevent an abandoned day response.
  const savedLink=await evaluate('location.href');
  hold=(_,q)=>q.from===at(oldDay);
  await set(dateSelector,oldDay);
  await waitFor(()=>held.some(r=>r.kind==='chart')&&held.some(r=>r.kind==='page'),'held day before clear');
  await click(btn('All dates'));
  await rowReady(17);
  assert.deepEqual(histories.at(-1),{ids:[6],desc:true,sort:'value',after:null});
  let clearedParams=new URLSearchParams(await evaluate('location.search'));
  assert.equal(clearedParams.get('measure'),'generation');assert.equal(clearedParams.get('unit'),'MW');assert.equal(clearedParams.get('dataArea'),'SE4');assert.equal(clearedParams.get('source'),'b');assert.equal(clearedParams.get('variant'),'solar');assert.equal(clearedParams.get('sort'),'value');
  for(const key of ['date','dataFrom','dataUntil','status','min','max'])assert.equal(clearedParams.has(key),false);
  hold=()=>false;await releaseHeld();await delay(200);assert.equal(await valueText(),'17');
  await call('Page.reload',{ignoreCache:true});await rowReady(17);
  assert.deepEqual(histories.at(-1),{ids:[6],desc:true,sort:'value',after:null});
  await call('Page.navigate',{url:savedLink});await until(`document.querySelector('${dateSelector}')?.value===${JSON.stringify(day)}`);
  await set('.explorer input[type=search]','sample');await assertSaved();
  // The selected source disappears while another view is open. Do not broaden
  // the query automatically or expose old rows.
  await nav('Sources');await until('document.querySelector(".sources-view")!==null');
  catalog=original.filter(s=>s.measure==='physical_flow'||s.source!=='b');
  const before=pages.length;
  await nav('Data');await until(`document.querySelector('.filter-notice')?.textContent.includes('sources: b')`);
  assert.equal(await valueText(),undefined);assert.equal(await evaluate(`${btn('Export CSV')}.disabled`),true);
  assert.match(await text('.explorer section:first-of-type'),/No matching series/);
  await delay(250);assert.equal(pages.length,before,'removed selection did not silently broaden query');
  // Retiring a whole unit or measure changes the selector only. A new
  // unrelated query is never issued until the user deliberately chooses series.
  for(const [fixture,notice] of [
    [original.filter(s=>s.measure!=='generation'||s.unit==='GW'),'saved unit MW'],
    [original.filter(s=>s.measure!=='generation'),'saved measure Generation'],
  ]){
    await nav('Sources');await until('document.querySelector(".sources-view")!==null');
    catalog=fixture;
    const beforePage=pages.length,beforeChart=charts.length;
    await nav('Data');await until(`document.querySelector('.filter-notice')?.textContent.includes(${JSON.stringify(notice)})`);
    assert.match(await text('.filter-notice'),/no series selected/);
    assert.equal(await valueText(),undefined);
    assert.equal(await evaluate(`${btn('Export CSV')}.disabled`),true);
    assert.equal(await evaluate(`document.querySelector('${dateSelector}').value`),day);
    assert.equal(await evaluate(`${field('time',0)}.value`),'06:00');
    await delay(250);
    assert.equal(pages.length,beforePage);assert.equal(charts.length,beforeChart);
  }
  // Narrow geometry, visible selected controls, touch-sized Reset and keyboard.
  await call('Emulation.setDeviceMetricsOverride',{width:320,height:568,deviceScaleFactor:1,mobile:true});
  await call('Emulation.setTouchEmulationEnabled',{enabled:true,maxTouchPoints:1});
  await until('innerWidth===320 && document.querySelector(".nav-toggle")!==null');
  const geometry=await evaluate(`(()=>{const b=${btn('Reset filters')};b.scrollIntoView({block:'center'});const r=b.getBoundingClientRect();const active=document.querySelector('.active-filters').getBoundingClientRect();return {w:r.width,h:r.height,x:r.left,right:r.right,hit:b.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2)),activeRight:active.right,scroll:document.documentElement.scrollWidth,client:document.documentElement.clientWidth};})()`);
  assert.ok(geometry.w>=44&&geometry.h>=44&&geometry.x>=0&&geometry.right<=320&&geometry.hit,JSON.stringify(geometry));
  assert.ok(geometry.activeRight<=320);assert.equal(geometry.scroll,geometry.client);
  await evaluate(`${btn('Reset filters')}.focus()`);await key('Enter','Enter',13);await rowReady(17);
  const reset=histories.at(-1);
  assert.deepEqual(reset,{ids:[1,2,10],desc:true,after:null});
  assert.equal(await evaluate(`document.querySelector('${dateSelector}').value`),'');
  assert.equal(await evaluate('document.querySelector(".filter-notice")===null'),true);
  assert.match(await text('.active-filters'),/Physical flows · MW/);
  // A native touch can sort a horizontally scrolled all-date column.
  const touch=await evaluate(`(()=>{const b=${sortHeader('Value')};b.scrollIntoView({block:'center',inline:'center'});const r=b.getBoundingClientRect();return{x:r.x+r.width/2,y:r.y+r.height/2,hit:b.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2))};})()`);
  assert.ok(touch.hit&&touch.x>=0&&touch.x<320&&touch.y>=0&&touch.y<568,JSON.stringify(touch));
  await call('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[{x:touch.x,y:touch.y,id:1}]});await call('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});
  await until(`${sortHeader('Value')}.parentElement.getAttribute('aria-sort')==='ascending'`);await rowReady(17);assert.equal(histories.at(-1).sort,'value');assert.equal(histories.at(-1).desc,false);
  await click(btn('Reset filters'));await rowReady(17);assert.deepEqual(histories.at(-1),reset);
  // Return using the actual mobile Views disclosure and ensure Reset persists.
  await click('document.querySelector(".nav-toggle")');await nav('Coverage');
  await until('document.querySelector(".coverage-view")!==null');
  await click('document.querySelector(".nav-toggle")');await nav('Data');await rowReady(17);
  assert.deepEqual(histories.at(-1),reset);
  assert.equal(await evaluate('location.search'),'?view=data');
  // A malformed explicit shared date is not a request for all history. It
  // preserves selected measure/unit/source across canonical reload and lets
  // the user intentionally select All dates to recover.
  const beforeInvalid=histories.length, beforeDay=pages.length, beforeCharts=charts.length;
  await call('Page.navigate',{url:new URL('?view=data&measure=exchange_rate&unit=SEK%2FEUR&source=ecb&date=2026-02-31',app).href});
  await until(`document.querySelector('.explorer [role=alert]')?.textContent.includes('Invalid date')`);
  await delay(250);assert.equal(histories.length,beforeInvalid);assert.equal(pages.length,beforeDay);assert.equal(charts.length,beforeCharts);
  let invalidParams=new URLSearchParams(await evaluate('location.search'));
  assert.equal(invalidParams.get('date'),'~invalid');assert.equal(invalidParams.get('unit'),'SEK/EUR');assert.equal(invalidParams.get('source'),'ecb');
  await call('Page.reload',{ignoreCache:true});await until(`document.querySelector('.explorer [role=alert]')?.textContent.includes('Invalid date')`);
  await delay(250);assert.equal(histories.length,beforeInvalid);
  await click(btn('All dates'));await rowReady(11.33);
  assert.deepEqual(histories.at(-1),{ids:[8],desc:true,after:null});
  invalidParams=new URLSearchParams(await evaluate('location.search'));assert.equal(invalidParams.has('date'),false);assert.equal(invalidParams.get('unit'),'SEK/EUR');assert.equal(invalidParams.get('source'),'ecb');
  assert.deepEqual(foreign,[]);assert.deepEqual(errors,[]);
  console.log('NOTE Explorer globally sorts all visible columns in all-date history, native mobile touch, typed keyset paging and persisted sort; draws loaded all-date history, extends on paging, fills tall desktop and supports narrow outer scroll without extra chart calls; clears and reloads all history, restores structured URL and tab-local search on Reload/Back/Views, rejects stale selections/responses/exports and has reachable 320px Reset.');
}finally{ws.close();}
