// Real Chromium EventSource against a loopback fixture proxy. The page and all
// other routes come from the offline, built Rust server. Prices are invented;
// the stream stays open between writes, including empty heartbeats.
import assert from 'node:assert/strict';
import { createServer, request } from 'node:http';
import { once } from 'node:events';
import { setTimeout as delay } from 'node:timers/promises';
const [debug, upstream] = process.argv.slice(2).map(s => new URL(s));
for (const url of [debug, upstream]) assert.equal(url.hostname, '127.0.0.1');
let price = 84, next = 900_000, europeReads = 0, swedenReads = 0, historyReads = 0;
let streams = [], failedStreams = 0, rejectStreams = false, holdNextEurope;
const hour = 3_600_000, iso = ms => new Date(ms).toISOString();
const frame = (query, value) => {
  const at = query.get('at'), now = at ? Date.parse(at) : Date.now();
  const start = iso(Math.floor(now / hour) * hour), end = iso(Date.parse(start) + hour);
  return { mode:'private-live-europe', generated_at:iso(Date.now()), next_change_ms:at ? 900_000 : next, at,
    progress:{keyed:false,read:1,failed:0,total:1}, zones:[{id:'SE4',label:'SE4',longitude:13,latitude:56,status:'ok',price:{start,end,value:at ? 17 : value}}],
    borders:[], series_zone:query.get('zone'), series:[], flow_series:[], sources:[], rates:[] };
};
const proxy = createServer(async (req, res) => {
  const url = new URL(req.url, 'http://127.0.0.1');
  if (url.pathname === '/api/v1/live/changes') {
    if (rejectStreams) { failedStreams++; res.writeHead(503).end(); return; }
    streams.push(res); return; // Hold the subscription until the test releases it.
  }
  if (url.pathname === '/api/v1/live/europe') {
    const historical = url.searchParams.has('at');
    if (historical) historyReads++; else europeReads++;
    const body = frame(url.searchParams, price);
    if (!historical && holdNextEurope) { const wait = holdNextEurope; holdNextEurope = undefined; await wait; }
    res.writeHead(200, {'Content-Type':'application/json','Cache-Control':'no-store'}).end(JSON.stringify(body)); return;
  }
  if (url.pathname === '/api/v1/live/se') swedenReads++;
  const reqUpstream = request(new URL(req.url, upstream), {method:req.method, headers:{...req.headers,host:upstream.host}}, reply => {
    res.writeHead(reply.statusCode, reply.headers); reply.pipe(res);
  });
  reqUpstream.on('error', () => { if (!res.headersSent) res.writeHead(502); res.end(); });
  res.on('close', () => reqUpstream.destroy());
  req.pipe(reqUpstream);
});
const target = (await (await fetch(new URL('/json', debug))).json()).find(p => p.type === 'page');
assert.ok(target);
// The fixture proxy is the first HTTP origin the browser should ever open.
assert.equal(target.url, 'about:blank', 'SSE must start on a blank document before proxy navigation');
proxy.listen(0, '127.0.0.1'); await once(proxy, 'listening');
const origin = `http://127.0.0.1:${proxy.address().port}`;
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((ok, fail) => { ws.addEventListener('open', ok, {once:true}); ws.addEventListener('error', fail, {once:true}); });
let id = 0; const replies = new Map(), exceptions = [], foreign = [];
async function call(method, params = {}) {
  const key = ++id;
  const answer = new Promise((ok, fail) => {
    const timer = setTimeout(() => { replies.delete(key); fail(Error(`CDP timeout: ${method}`)); }, 15_000);
    replies.set(key, reply => { clearTimeout(timer); reply.error ? fail(Error(JSON.stringify(reply.error))) : ok(reply.result); });
  });
  ws.send(JSON.stringify({id:key,method,params})); return answer;
}
ws.addEventListener('message', event => {
  const m = JSON.parse(event.data);
  if (m.id) { replies.get(m.id)?.(m); replies.delete(m.id); return; }
  if (m.method === 'Runtime.exceptionThrown') exceptions.push(m.params.exceptionDetails);
  if (m.method === 'Fetch.requestPaused') {
    const {requestId,request} = m.params;
    const url = new URL(request.url);
    if (url.origin !== origin) { foreign.push({url:url.href,resourceType:m.params.resourceType}); void call('Fetch.failRequest',{requestId,errorReason:'BlockedByClient'}).catch(()=>{}); }
    else void call('Fetch.continueRequest',{requestId}).catch(()=>{});
  }
});
async function evaluate(expression) {
  const r = await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});
  if (r.exceptionDetails) throw Error(JSON.stringify(r.exceptionDetails));
  return r.result.value;
}
async function until(description, check, timeout = 8_000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) { if (await check()) return; await delay(50); }
  throw Error(`Timed out: ${description}; europe=${europeReads}, sweden=${swedenReads}, streams=${streams.length}, history=${historyReads}`);
}
const shows = value => until(`map shows ${value}`, () => evaluate(`document.querySelector('.zone-marker[data-zone=SE4] span')?.textContent === '${value}'`));
function write(stream, answers) {
  assert.ok(stream && !stream.destroyed);
  if (!stream.headersSent) stream.writeHead(200, {'Content-Type':'text/event-stream','Cache-Control':'no-cache','X-Accel-Buffering':'no'});
  stream.write(`data: ${JSON.stringify(answers)}\n\n`);
}
try {
  await call('Page.enable'); await call('Runtime.enable');
  await call('Fetch.enable',{patterns:[{urlPattern:'http*',requestStage:'Request'}]});
  await call('Emulation.setDeviceMetricsOverride',{width:1440,height:900,deviceScaleFactor:1,mobile:false});
  await call('Page.navigate',{url:origin+'/'});
  await shows(84); await until('first stream',()=>streams.length===1);
  assert.equal(europeReads,1,'ordinary HTTP snapshot is not blocked by SSE');
  price=85; write(streams[0],[]); await shows(85);
  await until('initial catch-up reads Sweden',()=>swedenReads===2);
  assert.equal(europeReads,2,'first heartbeat catches a committed change missed before subscription');
  write(streams[0],[]); write(streams[0],[]); await delay(350);
  assert.equal(europeReads,2); assert.equal(swedenReads,2,'empty heartbeats do not refetch');
  write(streams[0],['sweden']); await until('Sweden-only event',()=>swedenReads===3);
  assert.equal(europeReads,2,'an unrelated event does not refetch the map');

  // While a snapshot is outstanding, many events require only one follow-up.
  let release; holdNextEurope = new Promise(ok=>release=ok);
  price=86; write(streams[0],['europe']); await until('held map request',()=>europeReads===3);
  price=87; write(streams[0],['europe']); write(streams[0],['europe']); await delay(200);
  assert.equal(europeReads,3); release(); await shows(87);
  assert.equal(europeReads,4); assert.equal(swedenReads,3);

  // Current-live invalidation leaves the selected historical frame unchanged.
  await evaluate('document.querySelector("[aria-label=\\"One hour earlier\\"]").click()');
  await shows(17); await delay(800); const stored = historyReads;
  price=88; write(streams[0],['europe']); await until('live update behind history',()=>europeReads===5);
  await delay(350); await shows(17); assert.equal(historyReads,stored,'no history refetch on current-live change');
  await evaluate('[...document.querySelectorAll(".time-bar button")].find(b=>b.textContent==="Now").click()');
  await shows(88);

  streams[0].end(); price=89;
  await until('reconnect',()=>streams.length===2); write(streams[1],[]); await shows(89);
  // Use a short announced refresh interval to exercise actual polling fallback.
  next=1_000; price=90; write(streams[1],['europe']); await shows(90);
  rejectStreams=true; streams[1].end(); price=91;
  await until('polling catches up while SSE fails',()=>evaluate(`document.querySelector('.zone-marker[data-zone=SE4] span')?.textContent === '91'`),18_000);
  assert.ok(failedStreams>=2,'the stream genuinely failed during fallback');
  // Leave the failed stream behind, then traverse the same entries twice.
  const visit = name => evaluate(`[...document.querySelectorAll('nav button')].find(b=>b.textContent===${JSON.stringify(name)}).click()`);
  const visible = selector => until(selector,()=>evaluate(`!!document.querySelector('${selector}')`));
  await visit('Coverage');
  await visible('.coverage-view .matrix');
  rejectStreams=false;
  next=900_000;
  const before=[europeReads,swedenReads,streams.length];
  await visit('Sources');
  await visible('#sources-heading');
  await evaluate('history.back()');
  await visible('.coverage-view .matrix');
  assert.deepEqual([europeReads,swedenReads,streams.length],before,'static navigation starts no live readers');
  await evaluate('history.back()');
  await until('one new subscription',()=>streams.length===3);
  write(streams[2],[]);
  await shows(91);
  await evaluate('history.forward()');
  await visible('.coverage-view .matrix');
  await until('leaving Map closes the active subscription',()=>streams[2].destroyed);
  await evaluate('history.back()');
  await until('one replacement subscription',()=>streams.length===4);
  assert.equal(streams.filter(stream=>!stream.destroyed).length,1);
  assert.deepEqual(foreign,[]); assert.deepEqual(exceptions,[]);
  console.log('NOTE delayed first SSE subscription, no-op heartbeats, unrelated family, in-flight coalescing, fixed history, missed-event reconnect and real polling fallback passed');
} finally { ws.close(); for (const stream of streams) stream.destroy(); proxy.closeAllConnections(); proxy.close(); }
