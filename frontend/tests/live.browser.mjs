// The app in a real browser, fed with invented answers: every
// /api/v1/live/ request is answered here, so no source is ever contacted.
// Also prints the time to the first useful map, with cold and warm cache.
// Usage: node frontend/tests/live.browser.mjs http://127.0.0.1:9222 http://127.0.0.1:8080 [screenshot.png]
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { writeFile } from 'node:fs/promises';
const debug = new URL(process.argv[2] ?? 'http://127.0.0.1:9222');
const app = new URL(process.argv[3] ?? 'http://127.0.0.1:8080');
for (const url of [debug, app]) assert.equal(url.hostname, '127.0.0.1');

// Invented values, placed around the current time.
const QUARTER = 900_000, HOUR = 4 * QUARTER;
const quarter = Math.floor(Date.now() / QUARTER) * QUARTER;
const iso = ms => new Date(ms).toISOString();
const points = value => Array.from({ length: 192 }, (_, i) => quarter + (i - 96) * QUARTER)
  .map(start => ({ start: iso(start), end: iso(start + QUARTER), value }));
const series = (value, status = 'ok') => ({ status, source: 'entsoe', points: points(value) });
const pending = { status: 'pending', source: null, points: [] };
const maximum = mw => ({ at: iso(quarter), a_to_b: mw, b_to_a: mw });
const PRICES = { SE1: 11, SE2: 12, SE3: 43, SE4: 84 };
const credit = (id, attribution) => ({ id, attribution, terms: 'https://example.invalid/terms', source: 'https://example.invalid/' });
const sweden = {
  refreshing: false, mode: 'private-live', generated_at: iso(quarter), next_change_ms: 60_000,
  zones: Object.entries(PRICES).map(([id, value]) => ({ id, price: series(value), load: series(value * 100) })),
  flow_status: 'ok', fingrid_status: null, energinet_status: 'stale', capacity_status: 'ok',
  links: [{ name: 'SouthWest Link', a: 'SE3', b: 'SE4', capacity_now: maximum(1200) }],
  settlement: Object.keys(PRICES).map(id => ({ id, status: 'ok', days: [{ date: '2026-01-14', gwh: 61.5 }] })),
  monthly_status: 'ok', monthly_use: { months: ['2025M11'], gwh: [[901], [902], [903], [904]] },
  sources: [credit('esett', 'Invented settlement'), credit('entsoe', 'Invented exchange')],
};
const place = (id, value) => ({ id, label: id, longitude: 0, latitude: 0, status: value === null ? 'none' : 'ok',
  price: value === null ? null : { start: iso(quarter), end: iso(quarter + HOUR), value } });
const placed = JSON.parse(await readFile(new URL('../src/dashboard/assets/flow-arrows.json', import.meta.url), 'utf8')).zones;
const mapPrices = { SE_1: 11, SE_2: 12, SE3: 43, SE4: 84, DK_1: 95, DK2: 96, DE_LU: 101, FI: 21, NO_1: 55 };
const flow = (a, b, mw, max, kind = 'nordic', source = 'svk') => ({ a, b, flow: { at: iso(quarter), mw, ...(source && { source }) }, flow_status: 'ok',
  capacity_kind: kind, capacity_now: maximum(max), capacity_at_flow: maximum(max) });
const hourNow = Math.floor(quarter / HOUR) * HOUR;
const measured = value => Array.from({ length: 24 }, (_, i) => hourNow + (i - 24) * HOUR)
  .map(start => ({ start: iso(start), end: iso(start + HOUR), value }));
const linkHistory = end => [
  { start: iso(end - 5*HOUR), end: iso(end - 4*HOUR), value: -250 },
  { start: iso(end - 4*HOUR), end: iso(end - 3*HOUR), value: 0 },
  { start: iso(end - 2*HOUR), end: iso(end - HOUR), value: 2000 },
];
const europe = zone => ({
  mode: 'private-live-europe', generated_at: iso(quarter), next_change_ms: 60_000, at: null, progress: { keyed: true, read: 9, failed: 0, total: 9 },
  zones: Object.entries(mapPrices).map(([id, value]) => place(id, value)),
  borders: [{ ...flow('SE_1', 'SE_2', 2000, 4000), price_spread: 308.50176 }, { ...flow('SE_2', 'SE3', 5000, 6250), price_spread: 123.400764 }, { ...flow('SE3', 'SE4', 3800, 4000), price_spread: 15 }, { ...flow('FI', 'SE3', -120, 1200), price_spread: -10.234 },
    { ...flow('DE_LU', 'DK_1', -1500, 2500, 'core', null), price_spread: 0 }],
  series_zone: zone, series: points(mapPrices[zone] ?? 1), flow_series: zone === 'DE_LU' ? [{ a: 'DE_LU', b: 'DK_1', points: measured(20.789) }] : ['SE3','SE4'].includes(zone) ? [{ a: 'SE3', b: 'SE4', source:'svk', points: linkHistory(hourNow) }] : [], sources: [credit('svk', 'Invented grid operator'), credit('entsoe', 'Invented exchange')],
  rates: [{ currency: 'GBP', per_euro: 0.8, date: '2026-01-14', status: 'ok', source: credit('ecb', 'Invented bank') },
    { currency: 'SEK', per_euro: 11.25, date: '2026-01-14', status: 'ok', source: credit('ecb', 'Invented bank') }],
});
// What the server sends when some sources have not answered yet.
const partial = { ...sweden, refreshing: true, next_change_ms: 2000, capacity_status: 'pending', monthly_status: 'pending', monthly_use: null,
  zones: sweden.zones.map(z => ({ ...z, load: pending })),
  settlement: sweden.settlement.map(z => ({ ...z, status: 'pending', days: [] })) };
const partialMap = zone => { const all = europe(zone); return { ...all, next_change_ms: 1000, progress: { keyed: true, read: 4, failed: 0, total: 9 },
  borders: all.borders.map(b => ({ ...b, capacity_now: null, capacity_at_flow: null })) }; };
const production = zone => ({ next_change_ms: 900_000, zone, generation_name: 'Invented source', generation_note: null, sources: [], generation_status: 'ok', consumption_status: 'ok', ...(zone === 'DE_LU' ? { consumption: [{ type: 'load', points: measured(90) }, { type: 'battery', points: measured(10) }], generation: [{ type: 'solar', points: measured(108.71009) }] } : { consumption: [], generation: [{ type: 'wind_offshore', partial: { from: iso(quarter), missing: ['TenneT'] }, points: [{ start: iso(quarter), value: 512 }] }, { type: 'nuclear', points: [{ start: iso(quarter), value: 6400 }] }, { type: 'solar', points: [{ start: iso(quarter), value: 90 }] }] }) });
const usual = zone => ({ mode: 'private-live-usual', next_change_ms: 900_000, zone, reading: false, source: null, types: [
  { type: 'nuclear', silent_since: null, hours: [{ start: iso(hourNow), low: 6600, q25: 6800, normal: 6900, q75: 7000, high: 7100, days:35, confidence:'established' }] },
  { type: 'wind_onshore', silent_since: iso(quarter - 90 * HOUR), hours: [{ start: iso(hourNow), low: 100, q25: 400, normal: 800, q75: 1200, high: 2000, days:8, confidence:'preliminary' }] }] });
const frequency = { next_change_ms: 60_000, areas: ['NSA', 'CESA'].map(id => ({ id, status: 'ok', latest: { at: iso(Date.now()), hz: 50.02 }, samples: [{ at: iso(Date.now()), hz: 50.02 }] })) };
// Ordinary synthetic refreshes represent a fresh answer, independently of
// total suite runtime. Explicit stale/unavailable cases set their own status.
const freshFrequency = () => {
  const at=iso(Date.now());
  return {...frequency,generated_at:at,areas:frequency.areas.map(a=>{
    const sample={...a.latest,at};
    return {...a,latest:sample,samples:[sample]};
  })};
};
// A whole year, then a month in which only one fuel is known.
const mix = (zone, level) => ({
  mode: 'private-live-mix', zone, level: level ?? 'zone', levels: ['zone', 'country'], country: 'SE', status: 'ok',
  months: [...Array.from({ length: 12 }, (_, i) => ({ month: `2024-${String(i + 1).padStart(2, '0')}`, estimated: false, gwh: { nuclear: 750, hydro: 250, wind: 0 } })),
    { month: '2025-01', estimated: true, gwh: { nuclear: 600, hydro: 200, wind: 200 } }],
  source: { provider: 'esett', ...credit('esett', 'Invented settlement') },
});

// The API's trend days are Stockholm calendar labels. Shift those labels,
// not local instants: Stockholm may already be on the next calendar date,
// and successive local midnights are not always 24 hours apart.
const stockholmDate = new Intl.DateTimeFormat('sv-SE', { timeZone: 'Europe/Stockholm' });
const calendarDay = (ago, instant = Date.now()) =>
  iso(Date.parse(stockholmDate.format(instant)) - ago * 24 * HOUR).slice(0, 10);
assert.equal(calendarDay(0, Date.parse('2026-12-31T23:30:00Z')), '2027-01-01');
assert.equal(calendarDay(1, Date.parse('2026-12-31T23:30:00Z')), '2026-12-31');
assert.equal(calendarDay(0, Date.parse('2026-03-29T22:30:00Z')), '2026-03-30');
assert.equal(calendarDay(1, Date.parse('2026-03-29T22:30:00Z')), '2026-03-29');
// Two days with a gap between them, the older one incomplete and negative.
const day = (ago, mean, partial) => ({ date: calendarDay(ago), mean, min: mean - 1, max: mean + 1, partial });
const trend = zone => ({ mode: 'private-live-trend', zone,
  price: { status: 'ok', days: [day(4, -2, true), day(3, 0, false), day(2, 40, false)], note: null, sources: [credit('entsoe', 'Invented exchange')] },
  load: { status: 'ok', days: [{ ...day(3, 7000, false), missing: 'an invented region' }, day(2, 9000, false)], note: null, sources: [credit('entsoe', 'Invented exchange')] } });
const normalFlow = query => {
  const at = Date.parse(query.get('at'));
  const partial=query.get('partial')==='true';
  return {a:'SE3',b:'SE4',at:iso(at),partial,source_id:query.get('source'),source:credit('svk','Invented normal flow'),timezone:'Europe/Stockholm',
    hours:Array.from({length:24+Number(partial)},(_,i)=>({start:iso(at+(i-24)*HOUR),end:iso(at+(i-23)*HOUR),
      range:i===20?null:{low:-800+i*10,q25:-200+i*10,normal:0+i*10,q75:200+i*10,high:800+i*20,days:i<2?8:32,confidence:i<2?'preliminary':'established'},days:i===20?6:i<2?8:32,seasons:i===20||i<2?1:2}))};
};
// Tests replace an entry to delay, fail or change that answer.
const normal = {
  '/api/v1/live/se': () => ({ body: sweden }),
  // Without a connection, the page goes by the times in the answers.
  '/api/v1/live/changes': () => ({ status: 503 }),
  '/api/v1/live/europe': query => ({ body: europe(query.get('zone')) }),
  '/api/v1/live/links/SE3-SE4/normal': query => ({body:normalFlow(query)}),
  '/api/v1/live/production': query => ({ body: production(query.get('zone')) }),
  '/api/v1/live/usual': query => ({ body: usual(query.get('zone')) }),
  '/api/v1/live/frequency': () => ({ body: freshFrequency() }),
  '/api/v1/live/trend': query => ({ body: trend(query.get('zone')) }),
  '/api/v1/live/mix': query => ({ body: mix(query.get('zone'), query.get('level')) }),
};
let answers = { ...normal };
const failing = (status, code, message) => () => ({ status, body: { code, message } });
const never = () => new Promise(() => {});

const target = (await (await fetch(new URL('/json', debug))).json()).find(item => item.type === 'page');
assert.ok(target);
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((resolve, reject) => { ws.addEventListener('open', resolve, { once: true }); ws.addEventListener('error', reject, { once: true }); });
let id = 0;
const replies = new Map(), requests = [], foreign = [], exceptions = [], unanswered = [];
let holdWallZones = false, wallZoneRequest = null;
ws.addEventListener('message', event => {
  const message = JSON.parse(event.data);
  if (message.id) { replies.get(message.id)?.(message); replies.delete(message.id); }
  else if (message.method === 'Runtime.exceptionThrown') exceptions.push(message.params.exceptionDetails);
  else if (message.method === 'Network.requestWillBeSent') {
    const url = new URL(message.params.request.url);
    if (/^(https?|wss?):$/.test(url.protocol) && url.origin !== app.origin) foreign.push(url.href);
  } else if (message.method === 'Fetch.requestPaused') void answer(message.params);
});
async function answer({ requestId, request }) {
  const url = new URL(request.url);
  // The actual zone catalogue normally passes through to the local server.
  // The wall-view regression deliberately holds just this independent read.
  if (url.pathname === '/api/v1/zones') {
    if (holdWallZones) { wallZoneRequest = requestId; return; }
    await call('Fetch.continueRequest', { requestId }).catch(() => {});
    return;
  }
  requests.push(url.pathname + url.search);
  const respond = answers[url.pathname];
  if (!respond) unanswered.push(url.pathname);
  const { status = 200, body, events, settled } = respond ? await respond(url.searchParams, request) : { status: 404 };
  // The page may have moved on and dropped the request.
  await call('Fetch.fulfillRequest', { requestId, responseCode: status, responseHeaders: [{ name: 'Content-Type', value: events ? 'text/event-stream' : 'application/json' }],
    ...(events && { body: Buffer.from(events.map(answers => `data: ${JSON.stringify(answers)}\n\n`).join('')).toString('base64') }),
    ...(body && { body: Buffer.from(JSON.stringify(body)).toString('base64') }) }).catch(() => {});
  settled?.(); // Also when the page already cancelled this held answer.
}
async function call(method, params = {}) {
  const key = ++id;
  const reply = await new Promise(resolve => { replies.set(key, resolve); ws.send(JSON.stringify({ id: key, method, params })); });
  if (reply.error) throw new Error(`${method}: ${JSON.stringify(reply.error)}`);
  return reply.result;
}
async function evaluate(expression) {
  const result = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
  if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
  return result.result.value;
}
async function until(expression) {
  for (let i = 0; i < 200; i++) {
    if (await evaluate(expression).catch(() => false)) return;
    await new Promise(resolve => setTimeout(resolve, 100));
  }
  throw new Error(`Timed out: ${expression}\nPage: ${await evaluate('document.body.innerText.slice(0,1500)')}`);
}
const text = selector => evaluate(`document.querySelector(${JSON.stringify(selector)})?.textContent.replace(/\\s+/g,' ').trim() ?? null`);
const click = (selector, label = '') => evaluate(`(()=>{const e=[...document.querySelectorAll(${JSON.stringify(selector)})].find(e=>e.textContent.includes(${JSON.stringify(label)}));if(!e)throw Error('Nothing to click: '+${JSON.stringify(`${selector} ${label}`)});e.click();})()`);
const priceOf = zone => text(`.zone-marker[data-zone=${zone}] span`);
const shows = (zone, value) => until(`document.querySelector('.zone-marker[data-zone=${zone}] span')?.textContent===${JSON.stringify(String(value))}`);
const query = name => evaluate(`new URLSearchParams(location.search).get(${JSON.stringify(name)})`);
async function open(path = '/') {
  requests.length = 0;
  await call('Page.navigate', { url: new URL(path, app).href });
  await until(`document.querySelector('main.live')!==null`);
}
const screen = (width, height, mobile = false) => call('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile });
const theme = value => call('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value }] });

try {
  await call('Page.enable'); await call('Runtime.enable'); await call('Network.enable');
  await call('Fetch.enable', { patterns: [{ urlPattern: '*/api/v1/live/*', requestStage: 'Request' }, { urlPattern: '*/api/v1/zones', requestStage: 'Request' }] });
  // The first useful map: at least one price and one flow on it.
  await call('Page.addScriptToEvaluateOnNewDocument', { source: `new MutationObserver((_,o)=>{
    if([...document.querySelectorAll('.zone-marker span')].some(e=>/\\d/.test(e.textContent))&&document.querySelector('.flow-marker')){window.usefulAt=performance.now();o.disconnect();}
  }).observe(document,{childList:true,subtree:true});` });
  await screen(1440, 900); await theme('dark');

  // Only reported, since the time depends on the machine.
  const useful = async () => { await open(); await until('window.usefulAt>0'); return Math.round(await evaluate('window.usefulAt')); };
  await call('Network.clearBrowserCache');
  const cold = await useful(), warm = await useful();
  console.log(`NOTE First useful map: ${cold} ms with cold and ${warm} ms with warm browser cache`);

  // The map: Sweden and the rest in one answer.
  await shows('SE_1', 11); await shows('SE4', 84); await shows('DE_LU', 101);
  assert.equal(await priceOf('SE3'), '43');
  await until(`document.querySelector('.flow-marker[data-border=SE3-SE4]')!==null`);
  assert.match(await evaluate(`document.querySelector('.flow-marker[data-border=SE3-SE4]').getAttribute('aria-label')`), /3800 MW, 95 % of capacity$/);
  assert.match(await evaluate(`document.querySelector('.flow-marker[data-border=SE_2-SE3]').getAttribute('aria-label')`), /5000 MW, 80 % of capacity$/);
  assert.equal(await text('.flow-marker[data-border=SE3-SE4] b.full'), '95 %');
  assert.equal(await text('.flow-marker[data-border=SE_2-SE3] b.warn'), '80 %');
  assert.ok(await evaluate(`(()=>{const group=document.querySelector('.flow-choice'), legend=document.querySelector('.legend .scale');return getComputedStyle(group).position==='absolute' && group.getAttribute('aria-label')==='Which flows to draw' && legend.lastElementChild.textContent==='no price' && getComputedStyle(legend.querySelector('i')).height==='10px';})()`));
  assert.ok(await evaluate(`(()=>{const p=document.querySelector('.legend .map-scale .gradient'),f=document.querySelector('.legend .flow-scale .gradient');return getComputedStyle(p).backgroundImage.startsWith('linear-gradient') && getComputedStyle(f).backgroundImage.startsWith('linear-gradient') && p.closest('.range').getAttribute('aria-label').includes('Price colour gradient') && f.closest('.range').getAttribute('aria-label').includes('reported directional capacity');})()`));
  assert.ok(await evaluate(`(()=>{const groups=[...document.querySelectorAll('.legend .scale-choice')];return groups.length===2 && groups.every(g=>{const b=g.querySelector('button[aria-pressed=true]'),style=getComputedStyle(b);return g.closest('.legend-heading') && style.borderTopWidth==='0px' && style.textDecorationLine.includes('underline')})})()`));

  // Actual keyboard activation changes the palette without replacing the
  // focused button; the same control retains its accessible toggle state.
  const chooseKey = async label => {
    await evaluate(`([...document.querySelectorAll('.legend .price-heading button')].find(e=>e.textContent.trim()===${JSON.stringify(label)})).focus()`);
    await call('Input.dispatchKeyEvent', {type:'keyDown',key:'Enter',code:'Enter',windowsVirtualKeyCode:13,text:'\r'});
    await call('Input.dispatchKeyEvent', {type:'keyUp',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
    await until(`document.activeElement?.textContent.trim()===${JSON.stringify(label)} && document.activeElement.getAttribute('aria-pressed')==='true'`);
  };
  await chooseKey('Fixed');
  await until(`document.querySelector('.legend .map-scale .range').getAttribute('aria-label').includes('≤-40')`);
  await chooseKey('Relative');
  if (process.argv[4]) await writeFile(process.argv[4], Buffer.from((await call('Page.captureScreenshot')).data, 'base64'));

  // Small flows are drawn on request.
  assert.equal(await text('.flow-marker[data-border=FI-SE3]'), null);
  await click('.flow-choice button', 'All flows');
  await until(`document.querySelector('.flow-marker[data-border=FI-SE3]')?.textContent.includes('120')`);
  await click('.flow-choice button', 'Largest flows');
  await until(`document.querySelector('.flow-marker[data-border=FI-SE3]')===null`);

  // A flow opens a history-first drawer, a zone its matching drawer, and Escape closes either.
  await evaluate(`document.querySelector('.flow-marker[data-border=SE3-SE4]').focus()`);
  await call('Input.dispatchKeyEvent', {type:'keyDown',key:'Enter',code:'Enter',windowsVirtualKeyCode:13,text:'\r'});
  await call('Input.dispatchKeyEvent', {type:'keyUp',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
  await until(`document.querySelector('.link-panel')?.textContent.includes('95 % of 4,000 MW')`);
  assert.match(await text('.link-panel'), /Flow-based max, Nordic/);
  assert.match(await text('.link-panel h2'), /SE3 ↔ SE4/);
  await until(`document.activeElement === document.querySelector('.link-panel h2') && document.querySelector('.link-panel .history svg') !== null`);
  assert.equal(await evaluate(`document.querySelector('.zone-panel')===null`), true);
  assert.match(await text('.link-panel .reading'), /\+3,800\s*MW\s*SE3 → SE4/);
  assert.match(await text('.link-panel .market'), /\+15 €\/MWh.*\+57,000 €\/h/);
  const panelRect = selector => evaluate(`(() => {const e=document.querySelector(${JSON.stringify(selector)}),r=e.getBoundingClientRect();return [r.x,r.y,r.width,r.height,getComputedStyle(e).backgroundColor]})()`);
  await until(`['23/24 hours','24/25 hours'].some(s=>document.querySelector('.link-panel .normal-caption')?.textContent.includes(s))`);
  assert.match(await text('.link-panel .normal-caption'), /Normal.*middle 50% \(25th–75th\).*outer 5th–95th, faint.*median dashed.*8–32 comparable days.*2 preliminary hours.*Europe\/Stockholm/);
  assert.match(await text('.link-panel'), /Normal flow source: Invented normal flow/);
  // The actual SVG shades the narrow inner band more strongly than the outer
  // band, retaining separate confidence styles and the median.
  await until(`['0.24','0.06','0.12','0.035'].every(op=>[...document.querySelectorAll('.link-panel .history svg path, .link-panel .history svg rect')].some(p=>p.getAttribute('fill-opacity')===op || p.getAttribute('opacity')===op))`);

  assert.ok(requests.some(r=>r.startsWith('/api/v1/live/links/SE3-SE4/normal?') && new URL(r,app).searchParams.get('historical')==='false'));
  await until(`[...document.querySelectorAll('.link-panel .history svg path')].some(p=>p.getAttribute('stroke-dasharray')==='3,3') && [...document.querySelectorAll('.link-panel .history svg path')].some(p=>p.getAttribute('stroke-dasharray')==='1,3')`);
  const linkDesktop = await panelRect('.link-panel');
  await click('.link-panel summary', 'Flow values as a table');
  assert.match(await text('.link-panel table'), /-250.*0.*No value.*2,000/s);
  await click('.link-panel summary', 'Flow values as a table');
  await click('.link-panel summary', 'Normal percentiles by hour');
  assert.match(await text('.link-panel .normal-values table'),/Middle 50%.*Median.*Outer 5–95%.*-200 to 200.*0.*-800 to 800/s);
  await click('.link-panel summary', 'Normal percentiles by hour');

  // The scrubber changes the measured hour, not just the caption; a missing
  // historical flow preserves the drawer without substituting the latest value.
  let firstPastAt;
  answers = { ...normal, '/api/v1/live/europe': async query => {
    const body = europe(query.get('zone')), at = query.get('at');
    if (!at) return {body};
    firstPastAt ??= Date.parse(at);
    await new Promise(resolve => setTimeout(resolve,250));
    const read = Math.round((firstPastAt-Date.parse(at))/HOUR);
    const updated = read === 0 ? { ...flow('SE3','SE4',-500,4000), flow: {mw:-500,at,source:'svk'},
      capacity_at_flow: {...maximum(4000),at}, flow_status:'stale', price_spread: -2 }
      : read === 1 ? { ...flow('SE3','SE4',0,4000), flow:null, capacity_at_flow:null, flow_status:'unavailable', price_spread:null }
        : { ...flow('SE3','SE4',0,4000), flow:{mw:0,at,source:'svk'}, capacity_at_flow:{...maximum(4000),at}, price_spread:null };
    return {body:{ ...body,at,borders:body.borders.map(b=>b.a==='SE3'&&b.b==='SE4'?{...updated,capacity_now:{...maximum(4000),at}}:b),
      flow_series: [{a:'SE3',b:'SE4',...(read===0&&{source:'svk'}),points:linkHistory(Date.parse(at))}] }};
  }};
  await evaluate(`document.querySelector('[aria-label="One hour earlier"]').click()`);
  await until(`document.querySelector('.link-panel .reading')?.textContent.includes('SE4 → SE3')`);
  assert.match(await text('.link-panel .reading'), /-500\s*MW.*SE4 → SE3/);
  assert.match(await text('.link-panel'), /Last source refresh failed\./);
  await until(`['23/24 hours','24/25 hours'].some(s=>document.querySelector('.link-panel .normal-caption')?.textContent.includes(s))`);
  assert.ok(requests.some(r=>r.startsWith('/api/v1/live/links/SE3-SE4/normal?') && new URL(r,app).searchParams.get('at')===iso(Math.floor(firstPastAt/HOUR)*HOUR) && new URL(r,app).searchParams.get('historical')==='true'));
  assert.match(await text('.link-panel .normal-caption'), /centered on selected date/);

  await evaluate(`document.querySelector('[aria-label="One hour earlier"]').click()`);
  await until(`document.querySelector('.link-panel .reading')?.textContent.includes('Physical flow unavailable for this time')`);
  assert.match(await text('.link-panel .market'), /Unavailable.*Unavailable/);
  assert.equal(await text('.link-panel h2'),'SE3 ↔ SE4');
  await until(`document.querySelector('.link-panel .normal-caption')?.textContent.includes('no single comparable source')`);
  assert.equal(await evaluate(`[...document.querySelectorAll('.link-panel .history svg path')].some(p=>p.getAttribute('stroke-dasharray')==='3,3')`),false);

  await evaluate(`document.querySelector('[aria-label="One hour earlier"]').click()`);
  await until(`document.querySelector('.link-panel .reading')?.textContent.includes('No net physical flow')`);
  assert.match(await text('.link-panel .reading'), /0\s*MW\s*No net physical flow/);
  assert.match(await text('.link-panel .reading'), /unavailable \(no flow direction\)/);
  assert.match(await text('.link-panel .market'), /Unavailable.*Unavailable/);
  answers = {...normal};
  await click('.time-bar button','Now');
  await until(`document.querySelector('.link-panel .reading')?.textContent.includes('+3,800')`);

  // Same drawer on a phone, with the system theme and no horizontal overflow.
  await screen(390,844,true); await theme('light');
  await until(`document.querySelector('main.live')?.dataset.theme==='light'`);
  await until(`document.querySelector('.link-panel').getBoundingClientRect().width<390`);
  await until(`document.querySelector('.flow-marker[data-border=SE3-SE4]')!==null`);
  const linkMobile = await panelRect('.link-panel');
  assert.notEqual(linkMobile[4],linkDesktop[4]);
  assert.ok(linkMobile[3] < 844 && linkMobile[2] > 300);
  assert.ok(await evaluate(`document.querySelector('.link-panel').scrollWidth <= document.querySelector('.link-panel').clientWidth+1`));
  await screen(1440,900); await theme('dark');
  await until(`document.querySelector('main.live')?.dataset.theme==='dark'`);
  const escape = () => evaluate(`dispatchEvent(new KeyboardEvent('keydown',{key:'Escape'}))`);
  await escape(); await until(`document.querySelector('.link-panel')===null`);
  await until(`document.activeElement?.dataset.border==='SE3-SE4' || document.activeElement?.tagName==='CANVAS'`);

  // A link unrelated to the remembered area selects its own series only.
  const linkStart = requests.length;
  await click('.map-buttons button','Nordics');
  await click('.flow-choice button','All flows');
  await until(`document.querySelector('.flow-marker[data-border=SE_1-SE_2]')!==null`);
  await click('.flow-marker[data-border=SE_1-SE_2]');
  await until(`document.querySelector('.link-panel h2')?.textContent==='SE1 ↔ SE2'`);
  for(let tries=0; tries<100&&!requests.slice(linkStart).includes('/api/v1/live/europe?zone=SE_1');tries++) await new Promise(r=>setTimeout(r,50));
  assert.ok(requests.slice(linkStart).includes('/api/v1/live/europe?zone=SE_1'));
  await click('.link-panel button','×'); await until(`document.querySelector('.link-panel')===null`);
  await click('.flow-choice button','Largest flows');
  // Production must render immediately while the independent normal request
  // is genuinely pending. Control each response so a slow map can't skip the
  // state we want to inspect.
  let baselineReads = 0, releaseMissing, releaseReading, releaseNormal;
  const missingBaseline = new Promise(resolve => { releaseMissing = resolve; });
  const readingBaseline = new Promise(resolve => { releaseReading = resolve; });
  const validBaseline = new Promise(resolve => { releaseNormal = resolve; });
  answers = {...normal, '/api/v1/live/usual': async query=>{
    const zone=query.get('zone');
    if (++baselineReads===1) { await missingBaseline; return {body:{...usual(zone),types:[],next_change_ms:1000}}; }
    if (baselineReads===2) { await readingBaseline; return {body:{...usual(zone),types:[],reading:true,next_change_ms:1000}}; }
    await validBaseline; return {body:usual(zone)};
  }};
  await click('.zone-marker[data-zone=SE4]');
  await until(`document.querySelector('.zone-panel')?.textContent.includes('Nuclear') && document.querySelector('.zone-panel svg')!==null`);
  assert.equal(await query('zone'), 'SE4');
  const areaDesktop = await panelRect('.zone-panel');
  assert.deepEqual(areaDesktop.slice(0,4).map(Math.round),linkDesktop.slice(0,4).map(Math.round));
  assert.match(await text('.zone-panel .now'), /^84 /);
  assert.match(await text('.zone-panel .connections'), /from SE3\s*3,800\s*95 %/);
  assert.ok(requests.includes('/api/v1/live/production?zone=SE4'));
  const normalIndicator='.zone-panel .production-head .normal-indicator';
  const normalHeading='.zone-panel .production-head';
  const normalMarkers='.zone-panel .production-bars .track b';
  const barsReading=()=>evaluate(`Array.from(document.querySelectorAll('.zone-panel .production-bars li')).map(li=>[li.querySelector('.name').textContent.trim(),li.querySelector('strong').textContent.trim()])`);
  await until(`document.querySelector('${normalIndicator}').classList.contains('waiting') && document.querySelector('${normalHeading} [role=status]').textContent.includes('Reading normal production data')`);
  assert.equal(await evaluate(`document.querySelectorAll('${normalMarkers}').length`),0);
  const actualWhileWaiting=await barsReading();
  assert.ok(actualWhileWaiting.some(([type,mw])=>type==='Nuclear'&&mw==='6,400'));
  const headerWhileWaiting=await panelRect(normalHeading);
  releaseMissing();
  await until(`!document.querySelector('${normalIndicator}').classList.contains('waiting') && document.querySelector('${normalHeading} [role=status]').textContent.includes('No comparable normal production data')`);
  assert.deepEqual(await barsReading(),actualWhileWaiting);
  assert.deepEqual((await panelRect(normalHeading)).slice(0,4),headerWhileWaiting.slice(0,4));
  assert.equal(await evaluate(`document.querySelectorAll('${normalMarkers}').length`),0);
  releaseReading();
  await until(`document.querySelector('${normalIndicator}').classList.contains('waiting') && document.querySelector('${normalHeading} [role=status]').textContent.includes('Reading earlier years')`);
  assert.deepEqual((await panelRect(normalHeading)).slice(0,4),headerWhileWaiting.slice(0,4));
  // The compact heading reserves identical geometry and fits a phone. Reduced
  // motion turns the waiting glyph into a visible static dotted circle.
  await screen(320,568,true);
  await until(`innerWidth===320 && document.querySelector('${normalIndicator}').classList.contains('waiting')`);
  const mobileHeader=await panelRect(normalHeading);
  assert.ok(await evaluate(`document.querySelector('${normalHeading}').scrollWidth<=document.querySelector('${normalHeading}').clientWidth+1`));
  await call('Emulation.setEmulatedMedia',{features:[{name:'prefers-color-scheme',value:'dark'},{name:'prefers-reduced-motion',value:'reduce'}]});
  assert.equal(await evaluate(`getComputedStyle(document.querySelector('${normalIndicator}')).animationName`),'none');
  assert.equal(await evaluate(`getComputedStyle(document.querySelector('${normalIndicator}')).borderTopStyle`),'dotted');
  await theme('dark');
  releaseNormal();
  // Available real normal markers replace the waiting glyph without moving the
  // actual production heading; values still use their original actual MW.
  await until(`/Nuclear.*below normal, 6,400/s.test(document.querySelector('.zone-panel').textContent)`);
  assert.ok(await evaluate(`Array.from(document.querySelectorAll('.zone-panel .production-bars li')).some(li=>li.textContent.includes('Nuclear')&&li.querySelector('.track b')&&li.title.includes('Normal for the hour: 6,900 MW'))`));
  assert.ok(await evaluate(`Array.from(document.querySelectorAll('.zone-panel .production-bars li')).some(li=>li.textContent.includes('Nuclear') && li.title.includes('Middle 50%: 6,800 to 7,000 MW') && Number.parseFloat(li.querySelector('.typical-band').style.width)<Number.parseFloat(li.querySelector('.outer-band').style.width) && li.querySelector('.track i').style.width!==li.querySelector('.typical-band').style.width)`));

  assert.match(await text('.zone-panel .key'),/Preliminary normal.*8 comparable days/);
  assert.ok(await evaluate(`document.querySelector('.zone-panel .production-bars .track b.preliminary')!==null`));
  assert.equal(await evaluate(`document.querySelector('${normalIndicator}').classList.contains('waiting')`),false);
  assert.deepEqual((await panelRect(normalHeading)).slice(0,4),mobileHeader.slice(0,4));
  await screen(1440,900); await until(`innerWidth===1440`);
  answers = {...normal};
  // What is below normal is said in words too, and what is missing is not zero.
  assert.match(await text('.zone-panel'), /Wind\s*—\s*Not reported since/);
  assert.match(await text('.zone-panel'), /Offshore wind\s*512\s*Incomplete, without TenneT/);
  await escape(); await until(`document.querySelector('.zone-panel')===null`);
  assert.equal(await query('zone'), null);
  await evaluate('history.back()');
  await until(`document.querySelector('.zone-panel h2')?.textContent.includes('SE4')`);

  // A link to a zone abroad opens it, with prices from the overview.
  await open('/?zone=DE_LU');
  await until(`document.querySelector('.zone-panel .now')?.textContent.startsWith('101') && document.querySelector('.zone-panel svg')!==null`);
  assert.ok(requests.includes('/api/v1/live/europe?zone=DE_LU'));
  assert.equal(await text('.zone-panel h2'), 'Germany and Luxembourg');
  assert.match(await text('.zone-panel .connections'), /from DK1\s*1,500\s*60 %/);

  const dailyWarning = `document.querySelector('[aria-label="Energy balance"]')?.textContent.includes('Reported production may be too low')`;
  await until(dailyWarning);
  assert.match(await text('[aria-label="Energy balance"]'), /24\/24 complete hours compared.*In minus out: -10%/s);
  // The aligned hour exported 20.789 MW, although the newest border reading
  // was an import. Storage belongs to the outflow, not the exchange.
  const balance = '[aria-label="Energy balance"]';
  assert.match(await text(balance + ' .exchange'), /Net exchange\s*\+20\.8\s*MW\s*Net exporter/);
  // The shared KPI rounds its signed amount for display with explicit status, rather
  // than using color alone. Verify the computed theme token and actual right
  // edge, not just a class name. The balance residual is a different quantity.
  const exchangeVisual = async (selector, direction, amount, status) => {
    const card = await evaluate(`(()=>{
      const e=document.querySelector(${JSON.stringify(selector)}), net=e.querySelector('.net'), state=e.querySelector('.net-status'), residual=e.querySelector('.residual strong');
      const probe=document.createElement('span'); e.append(probe);
      const token=name=>{probe.style.color=name;return getComputedStyle(probe).color;};
      const color=getComputedStyle(net).color;
      const right=node=>{const r=document.createRange();r.selectNodeContents(node);return r.getBoundingClientRect().right;};
      const edge=net.getBoundingClientRect().right;
      const result={direction:e.dataset.direction, amount:net.textContent.trim(),status:state.textContent.trim(),color,
        stateColor:getComputedStyle(state).color,importColor:token('var(--map-full)'),exportColor:token('var(--map-positive,var(--accent))'),neutral:token('var(--normal)'),muted:token('var(--muted)'),
        aligned:getComputedStyle(net).textAlign==='right'&&Math.abs(edge-right(net))<2,
        tabular:getComputedStyle(net).fontVariantNumeric.includes('tabular-nums'),
        residualAligned:!residual||(getComputedStyle(residual).textAlign==='right'&&Math.abs(edge-right(residual))<2),
        residualColor:residual?getComputedStyle(residual).color:null,
        overflow:e.scrollWidth>e.clientWidth+1,label:e.getAttribute('aria-label')};
      probe.remove();return result;
    })()`);
    assert.equal(card.direction,direction);
    assert.match(card.amount,amount);
    assert.equal(card.status,status);
    assert.equal(card.color,({import:card.importColor,export:card.exportColor,balanced:card.neutral,missing:card.muted})[direction]);
    assert.equal(card.stateColor,card.color);
    assert.equal(card.label,'Net exchange');
    assert.ok(card.aligned&&card.tabular&&card.residualAligned&&!card.overflow,JSON.stringify(card));
    if(card.residualColor!==null)assert.equal(card.residualColor,card.neutral);
    assert.notEqual(card.importColor,card.exportColor);
    return card;
  };
  const darkExport = await exchangeVisual(balance+' .exchange','export',/^\+20\.8\s*MW$/,'Net exporter');
  assert.match(await text(balance + ' .totals'), /Into storage\s*10.*Export\s*20\.789/s, 'component measurements retain their precision');
  assert.match(await text(balance + ' .residual'), /-12\.1 MW/);

  // The other views, reached by button and by address.
  await click('nav button', 'Areas'); await until(`document.querySelector('.inspector')!==null`);
  assert.equal(await query('view'), 'area');
  const swedishChoices = [['SE_1', 'Sweden SE1'], ['SE_2', 'Sweden SE2'], ['SE3', 'Sweden SE3'], ['SE4', 'Sweden SE4']];
  const choices = selector => evaluate(`Array.from(document.querySelector(${JSON.stringify(selector)}).options, o => [o.value, o.textContent])`);
  await until(`document.querySelector('.inspector select')?.options.length===53`);
  const allZones = await evaluate(`fetch('/api/v1/zones').then(r=>r.json())`);
  const authoredZones = JSON.parse(await readFile(new URL('../src/dashboard/zone-catalog.json', import.meta.url), 'utf8'));
  assert.deepEqual(allZones, authoredZones.map(({ id, label, longitude, latitude }) => ({ id, label, longitude, latitude })));
  const rawZones = allZones.map(z => [z.id, z.label]);
  const expectedChoices = [...swedishChoices, ...rawZones.filter(([id]) => !swedishChoices.some(([se]) => se === id))];
  assert.deepEqual(await choices('.inspector select'), expectedChoices);
  await until(dailyWarning);
  const panelLayout = () => evaluate(`(() => {
    const panel = document.querySelector('[aria-label="Energy balance"]');
    const tracks = [...panel.querySelectorAll('.track')].map(e => e.getBoundingClientRect());
    const totals = panel.querySelector('.totals').getBoundingClientRect();
    const exchange = panel.querySelector('.exchange').getBoundingClientRect();
    return { tracks: tracks.map(r => [r.x, r.width]), right: exchange.left >= totals.right - 1,
      stacked: exchange.top >= totals.bottom - 1, overflow: panel.scrollWidth > panel.clientWidth + 1,
      fill: getComputedStyle(panel.querySelector('.track .production')).backgroundColor };
  })()`);
  const wideBalance = await panelLayout();
  assert.equal(wideBalance.right, true);
  assert.equal(wideBalance.overflow, false);
  assert.ok(Math.abs(wideBalance.tracks[0][0] - wideBalance.tracks[1][0]) < 1);
  assert.ok(Math.abs(wideBalance.tracks[0][1] - wideBalance.tracks[1][1]) < 1);
  await screen(390, 844, true); await theme('light');
  await until(`document.querySelector('main.live')?.dataset.theme==='light'`);
  await until(`document.querySelector('[aria-label="Energy balance"]')?.clientWidth < 480`);
  const phoneBalance = await panelLayout();
  assert.equal(phoneBalance.stacked, true);
  assert.equal(phoneBalance.overflow, false);
  assert.notEqual(phoneBalance.fill, wideBalance.fill);
  assert.match(await text(balance), /24\/24 complete hours compared/);
  const lightExport = await exchangeVisual(balance+' .exchange','export',/^\+20\.8\s*MW$/,'Net exporter');
  assert.notEqual(lightExport.color,darkExport.color);
  assert.match(await text(balance + ' .residual'), /-12\.1 MW/, 'Area uses the same rounded live summary');
  await screen(1440, 900); await theme('dark');
  await until(`document.querySelector('main.live')?.dataset.theme==='dark'`);
  await evaluate(`(()=>{const s=document.querySelector('.inspector select');s.value='SE_2';s.dispatchEvent(new Event('change',{bubbles:true}));})()`);
  await until(`document.querySelector('.inspector h2')?.textContent==='Sweden SE2' && document.querySelector('.inspector .chart-head')?.textContent.includes('12')`);
  assert.equal(await query('zone'), 'SE2');
  assert.match(await text('.live-charts h2'), /Sweden SE2 consumption/);
  await until(`document.querySelector('.area-flows tbody tr')?.textContent.includes('SE2 – SE3')`);
  assert.match(await text('.area-flows'), /5,000.*SE2 → SE3.*Svenska kraftnät.*80 %/s);
  assert.match(await text('.inspector .net'), /Net export.*3,000 MW/s);
  const fields = selector => evaluate(`[...document.querySelectorAll('${selector} tbody tr')].map(r=>[...r.cells].map(c=>c.textContent))`);
  const titles = selector => evaluate(`[...document.querySelectorAll('${selector} thead button')].map(c=>c.textContent)`);
  assert.equal((await titles('.area-flows')).length, 6);
  await click('.area-flows th button', 'Connection');
  await click('.area-flows th button', 'Connection');
  assert.equal(await evaluate(`document.querySelector('.area-flows th[aria-sort]').ariaSort`), 'descending');
  const areaTitles = await titles('.area-flows');
  const areaRows = await fields('.area-flows');
  assert.match(await text('.inspector .net'), /Net export.*3,000 MW/s);
  await click('nav button', 'Links');
  await until(`[...document.querySelectorAll('.live-table tr')].some(r=>/SE3 – SE4.*3,800.*Svenska kraftnät.*95 %/s.test(r.textContent))`);
  assert.ok(await evaluate(`[...document.querySelectorAll('.live-table tr')].some(r=>/SouthWest Link.*1,200/s.test(r.textContent))`));
  assert.match(await text('section[aria-labelledby=borders-title]'), /Energinet: Last refresh failed/);
  // The Europe table changes order without losing its selection to the zone filter.
  const table = '.europe-flows table';
  const names = () => evaluate(`[...document.querySelectorAll('${table} tbody th')].map(e=>e.textContent)`);
  const heading = async () => evaluate(`[...document.querySelectorAll('${table} th[aria-sort]')].map(e=>[e.cellIndex,e.ariaSort])`);
  assert.equal(await evaluate(`document.querySelectorAll('${table} thead button').length`), 6);
  assert.deepEqual(await heading(), [[1, 'descending']]);
  assert.equal((await names())[0], 'SE2 – SE3');
  await click(`${table} th button`, 'Connection');
  assert.deepEqual(await heading(), [[0, 'ascending']]);
  assert.equal((await names())[0], 'DE – DK1');
  await evaluate(`document.querySelector('${table} thead button').focus()`);
  const enter = { key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 };
  await call('Input.dispatchKeyEvent', { type: 'keyDown', ...enter, text: '\r' });
  await call('Input.dispatchKeyEvent', { type: 'keyUp', ...enter });
  assert.deepEqual(await heading(), [[0, 'descending']]);
  assert.equal((await names())[0], 'SE3 – SE4');
  await click('.europe-flows input');
  assert.deepEqual(await names(), ['SE2 – SE3', 'SE1 – SE2']);
  assert.deepEqual(await titles(table), areaTitles, 'Area and Links have identical sortable headings');
  assert.deepEqual(await fields(table), areaRows, 'Area and the filtered Links table show identical measurements');
  await click('.europe-flows input');
  assert.deepEqual(await heading(), [[0, 'descending']]);
  assert.equal((await names()).length, 5);
  // Only the hourly value display rounds to whole euros: keep signed/grouped
  // values, exact price-spread precision and unrounded numeric sorting.
  const marketCells = Object.fromEntries((await fields(table)).map(c => [c[0], c.slice(2, 4)]));
  assert.deepEqual(marketCells['SE1 – SE2'], ['+308.5', '+617,004']); // actual 617003.52
  assert.deepEqual(marketCells['SE2 – SE3'], ['+123.4', '+617,004']); // actual 617003.82
  assert.deepEqual(marketCells['FI – SE3'], ['-10.23', '-1,228']);
  assert.deepEqual(marketCells['DE – DK1'], ['0', '0']);
  await click(`${table} th button`, 'Flow value');
  assert.deepEqual(await heading(), [[3, 'descending']]);
  assert.deepEqual((await names()).slice(0, 2), ['SE2 – SE3', 'SE1 – SE2'], 'same rounded display but exact raw value order');
  await click(`${table} th button`, 'Flow value');
  assert.deepEqual(await heading(), [[3, 'ascending']]);
  assert.deepEqual(await names(), ['FI – SE3', 'DE – DK1', 'SE3 – SE4', 'SE1 – SE2', 'SE2 – SE3']);
  // The zone chosen last is remembered, and a link that names another wins.
  await open('/?view=history');
  await until(`document.querySelector('#trend-title')?.textContent.includes('SE2')`);
  const trendSelect = 'section[aria-labelledby=trend-title] select';
  await until(`document.querySelector(${JSON.stringify(trendSelect)})?.options.length===53`);
  assert.deepEqual(await choices(trendSelect), expectedChoices);
  assert.equal(await evaluate(`document.querySelector(${JSON.stringify(trendSelect)}).value`), 'SE_2');
  for (const [id, label] of swedishChoices.slice(0, 2)) {
    const before = requests.length;
    await evaluate(`(()=>{const s=document.querySelector(${JSON.stringify(trendSelect)});s.value=${JSON.stringify(id)};s.dispatchEvent(new Event('change',{bubbles:true}));})()`);
    await until(`document.querySelector('#trend-title')?.textContent.endsWith(${JSON.stringify(label)})`);
    await until(`new URLSearchParams(location.search).get('zone')===${JSON.stringify(id.replace('_', ''))}`);
    await until(`document.querySelector(${JSON.stringify(trendSelect)})?.value===${JSON.stringify(id)}`);
    // The real browser must exercise the canonical ID, not merely display the option.
    for (let tries = 0; !requests.slice(before).includes('/api/v1/live/trend?zone=' + id) && tries < 100; tries++) await new Promise(resolve => setTimeout(resolve, 50));
    assert.ok(requests.slice(before).includes('/api/v1/live/trend?zone=' + id));
  }
  await open('/?view=history&zone=SE3');
  await until(`/2026-01-14/.test(document.body.textContent) && /2025-11/.test(document.body.textContent)`);

  // Price and consumption per day: a stepped chart, and a table that states gaps.
  const trendRows = () => evaluate(`[...document.querySelectorAll('section[aria-labelledby=trend-title] tbody tr')].map(r => r.textContent)`);
  await until(`document.querySelector('section[aria-labelledby=trend-title] .chart svg path')!==null`);
  let rows = await trendRows();
  assert.equal(rows.length, 30);
  assert.ok(rows.some(r => /40.*39.*41/.test(r)) && rows.some(r => /-2.*-3.*-1.*Part of the day/.test(r)) && rows.some(r => /No value/.test(r)));
  // Hover actual custom interval SVG bars and check the reported zero bar.
  // Missing days have no bar and must not become zeros.
  const chartTexts = section => evaluate(`[...document.querySelectorAll('${section} .chart svg text')].map(e=>e.textContent)`);
  const barSelector = (section, fill) => `${section} .chart svg :is(path,rect)[fill="${fill}"]`;
  const barCount = (section, fill) => evaluate(`[...document.querySelectorAll(${JSON.stringify(barSelector(section,fill))})].filter(e=>{const r=e.getBoundingClientRect();return r.width>0&&r.height>0;}).length`);
  const hoverBar = async (section, fill, index, expectedCount) => {
    const selector = JSON.stringify(barSelector(section,fill));
    const svgSelector = JSON.stringify(`${section} .chart svg`);
    // Do not rely on a global pointer-leave notification when jumping to a
    // fixed screen coordinate. Move inside the actual chart to an empty SVG
    // margin, so ZRender receives a real move over no data item.
    await evaluate(`document.querySelector(${svgSelector}).scrollIntoView({block:'center',inline:'nearest'})`);
    const blankMargin = `(()=>{const svg=document.querySelector(${svgSelector});const r=svg.getBoundingClientRect();
      for(const [dx,dy] of [[4,4],[12,4],[4,12],[12,12]]){
        const x=r.left+dx,y=r.top+dy;if(document.elementFromPoint(x,y)===svg)return [x,y];
      }return null;})()`;
    await until(`${blankMargin}!==null`);
    const [blankX,blankY] = await evaluate(blankMargin);
    await call('Input.dispatchMouseEvent',{type:'mouseMoved',x:blankX,y:blankY});
    // ECharts can restore a hovered bar before its rich-text tooltip is gone.
    // Require all expected fixture bars and no tooltip, then prove the intended
    // next bar really is the pointer hit target instead of an overlay.
    await until(`[...document.querySelectorAll(${selector})].filter(e=>{const r=e.getBoundingClientRect();return r.width>0&&r.height>0;}).length===${expectedCount} && !document.querySelector(${JSON.stringify(`${section} .chart svg [fill="#14283a"]`)})`);
    const barTarget = `(()=>{const bars=[...document.querySelectorAll(${selector})].filter(e=>{const r=e.getBoundingClientRect();return r.width>0&&r.height>0;}).sort((a,b)=>a.getBoundingClientRect().x-b.getBoundingClientRect().x);
      const bar=bars[${index}];if(!bar)return null;const r=bar.getBoundingClientRect();
      for(const [fx,fy] of [[.5,.5],[.25,.25],[.75,.25],[.25,.75],[.75,.75]]){
        const x=r.left+r.width*fx,y=r.top+r.height*fy;if(document.elementFromPoint(x,y)===bar)return [x,y];
      }return null;})()`;
    await until(`${barTarget}!==null`);
    const [x,y] = await evaluate(barTarget);
    await call('Input.dispatchMouseEvent',{type:'mouseMoved',x,y});
  };
  const trendSection = 'section[aria-labelledby=trend-title]';
  assert.equal(await barCount(trendSection, '#a9bfcd'),3, 'one custom bar per real value, including zero');
  assert.ok(rows.some(r => /0.*-1.*1/.test(r)), 'measured zero stays in the table');
  for (const [index, ago, value] of [[0,4,'-2'],[2,2,'40']]) {
    const date = new Intl.DateTimeFormat('en-GB',{timeZone:'Europe/Stockholm',dateStyle:'medium'}).format(new Date(day(ago,0,false).date+'T12:00Z'));
    await hoverBar(trendSection,'#a9bfcd',index,3);
    await until(`(()=>{const labels=[...document.querySelectorAll('${trendSection} .chart svg text')].map(e=>e.textContent);return labels.includes(${JSON.stringify(date)})&&labels.includes(${JSON.stringify(value)})})()`);
  }
  await call('Input.dispatchMouseEvent',{type:'mouseMoved',x:1,y:1});
  await click('section[aria-labelledby=trend-title] button', 'Consumption');
  await until(`document.querySelector('section[aria-labelledby=trend-title] tbody').textContent.includes('9,000')`);
  assert.match(await evaluate(`document.querySelector('section[aria-labelledby=trend-title]').textContent`), /Incomplete on 1 day, the latest [\d-]+: without an invented region/);
  // The shared disclosure remains keyboard-operable and its named scroll
  // region can be focused and scrolled without changing the table's facts.
  const trendSummary='section[aria-labelledby=trend-title] details > summary';
  await evaluate(`document.querySelector(${JSON.stringify(trendSummary)}).focus()`);
  await call('Input.dispatchKeyEvent',{type:'keyDown',key:'Enter',code:'Enter',windowsVirtualKeyCode:13,text:'\r'});
  await call('Input.dispatchKeyEvent',{type:'keyUp',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
  await until(`document.querySelector('section[aria-labelledby=trend-title] details').open`);
  assert.ok(await evaluate(`(()=>{const e=document.querySelector('[aria-label="History values"]');e.focus();e.scrollTop=e.scrollHeight;return e===document.activeElement&&e.tabIndex===0&&getComputedStyle(e).maxHeight==='380px'&&e.scrollTop>0;})()`));

  // Compare explicitly chosen zones on aligned completed periods. No eager
  // request for other zones; measure/range switches reuse the loaded series.
  const comparisonRequests = () => requests.filter(r=>r.startsWith('/api/v1/live/trend?'));
  const beforeCompare = comparisonRequests().length;
  assert.ok(await evaluate("document.querySelector('.comparison-chart')===null"));
  await new Promise(resolve=>setTimeout(resolve,200));
  assert.equal(comparisonRequests().length,beforeCompare,'no extra history requests until adding a zone');
  const addCompare = id => evaluate(`(()=>{const s=document.querySelector('.comparison select[aria-label="Add comparison zone"]');s.value=${JSON.stringify(id)};s.dispatchEvent(new Event('change',{bubbles:true}));})()`);
  const selectCompare = (label,value) => evaluate(`(()=>{const s=document.querySelector('.comparison select[aria-label="'+${JSON.stringify(label)}+'"]');s.value=String(${JSON.stringify(value)});s.dispatchEvent(new Event('change',{bubbles:true}));})()`);
  answers = {...normal, '/api/v1/live/trend': q=>{
    const zone=q.get('zone'), result=trend(zone);
    const value=zone==='SE3'?0:zone==='SE4'?-12:zone==='FI'?30:50;
    return {body:{...result,price:{...result.price,days:[day(4,value+2,true),day(3,value+1,false),day(2,value,false),day(0,9999,false)]},load:{...result.load,sources:zone==='NL'?[{attribution:'Invented NED contribution',source:'https://ned.nl/',terms:'https://ned.nl/terms'}]:result.load.sources}}};
  }};
  await addCompare('SE4');
  await until("document.querySelector('.comparison .comparison-chart svg')!==null");
  await until("document.querySelector('.comparison tbody').textContent.includes('-12')");
  assert.ok(comparisonRequests().slice(beforeCompare).includes('/api/v1/live/trend?zone=SE4'));
  const comparisonCells = () => evaluate("[...document.querySelectorAll('.comparison tbody tr')].map(r=>[...r.cells].map(c=>c.textContent.trim()))");
  let comparedRows = await comparisonCells();
  assert.equal(comparedRows.length,90);
  assert.ok(comparedRows.some(r=>r[1]==='0'&&r[2]==='-12'));
  assert.ok(comparedRows.every(r=>!r.includes('9999')&&!r.includes('9,999')));
  assert.ok(comparedRows.some(r=>r.slice(1).every(v=>v==='Unavailable')));
  await addCompare('FI');
  await until("[...document.querySelectorAll('.comparison tbody td:nth-child(4)')].some(c=>c.textContent.trim()==='30')");
  await addCompare('NL');
  await until("document.querySelector('.comparison select[aria-label=\"Add comparison zone\"]').disabled");
  await until("[...document.querySelectorAll('.comparison tbody td:nth-child(5)')].some(c=>c.textContent.trim()==='50')");
  assert.equal(await evaluate("document.querySelectorAll('.comparison thead th').length"),5);
  const loadedCompare=comparisonRequests().length;
  await selectCompare('Comparison measure','load');
  await until("document.querySelector('.comparison h3').textContent.includes('MW')");
  assert.ok(await evaluate(`(()=>{const card=document.querySelector('.comparison'),foot=card.querySelector('.source-footer');return card.lastElementChild===foot && foot.textContent.includes('Netherlands') && foot.querySelector('a[href="https://ned.nl"] img[alt="Nationaal Energie Dashboard"]')!==null && !card.querySelector('.compare-legend img')})()`));
  assert.match(await text('.comparison'),/trend API provides up to 400 preceding days/);
  await selectCompare('Comparison range','30');
  await until("document.querySelectorAll('.comparison tbody tr').length===30");
  assert.equal(comparisonRequests().length,loadedCompare);
  await screen(320,800,true);
  await evaluate("document.querySelector('.comparison details').open=true");
  await until("innerWidth<=320 && document.documentElement.scrollWidth<=document.documentElement.clientWidth");
  assert.ok(await evaluate("document.documentElement.scrollWidth<=document.documentElement.clientWidth"),JSON.stringify(await evaluate("[...document.querySelectorAll('body *')].map(e=>({tag:e.tagName,c:e.className?.baseVal??e.className,x:e.getBoundingClientRect().left,r:e.getBoundingClientRect().right,w:e.clientWidth,s:e.scrollWidth})).filter(e=>e.r>innerWidth+1&&e.x<innerWidth).slice(0,30)")));
  await screen(1440,900);
  await evaluate("document.querySelector('.comparison button[aria-label=\"Remove Sweden SE4\"]').click()");
  await until("document.querySelectorAll('.comparison thead th').length===4");
  answers=normal;

  // The production mix: chart and table per year and month, zone and country.
  const mixRow = n => text(`section[aria-labelledby=mix-title] tbody tr:nth-child(${n})`);
  await until(`document.querySelector('section[aria-labelledby=mix-title] .chart svg path')!==null`);
  assert.match(await mixRow(1), /^2025\* e\s*60\.0 %\s*20\.0 %\s*20\.0 %\s*1\.0$/);
  assert.match(await mixRow(2), /^2024\s*75\.0 %\s*25\.0 %\s*–\s*12\.0$/, 'zeros before the first wind power are unknown');
  const mixSection = 'section[aria-labelledby=mix-title]';
  assert.equal(await barCount(mixSection,'#00a888'),1,'missing wind year has no bar');
  const mixLabels = await chartTexts(mixSection);
  assert.ok(mixLabels.includes('60 %') && mixLabels.includes('75 %'));
  assert.ok(mixLabels.every(label=>!/NaN|undefined/.test(label)));
  await hoverBar(mixSection,'#e24d8b',1,2);
  await until(`(()=>{const labels=[...document.querySelectorAll('${mixSection} .chart svg text')].map(e=>e.textContent).join(' ');return labels.includes('2025 (1 months), includes estimates')&&/Nuclear\\s+60\\.0 %\\s+0\\.60 TWh/.test(labels)&&/Total\\s+1\\.00 TWh/.test(labels)})()`);
  await call('Input.dispatchMouseEvent',{type:'mouseMoved',x:1,y:1});
  await click('section[aria-labelledby=mix-title] button', 'Months');
  await click('section[aria-labelledby=mix-title] button', 'Energy');
  await until(`/^2025-01 e\\s*0\\.60/.test(document.querySelector('section[aria-labelledby=mix-title] tbody tr')?.textContent.trim())`);
  await evaluate(`(()=>{const s=document.querySelector('section[aria-labelledby=mix-title] select');s.value='country:SE';s.dispatchEvent(new Event('change',{bubbles:true}));})()`);
  await until(`document.querySelector('#mix-title')?.textContent.endsWith('Sweden')`);
  assert.ok(requests.includes('/api/v1/live/mix?zone=SE3&level=country'));
  // SE3 replaces Sweden, which contains it, and SE4 is added to it.
  const addArea = area => evaluate(`(()=>{const s=document.querySelector('section[aria-labelledby=mix-title] select[aria-label^=Add]');s.value='${area}';s.dispatchEvent(new Event('change',{bubbles:true}));})()`);
  await addArea('zone:SE3');
  await addArea('zone:SE4');
  await until(`/SE3 and .*SE4$/.test(document.querySelector('#mix-title')?.textContent)`);
  assert.match(await mixRow(1), /^2025-01 e\s*1\.20\s*0\.40\s*0\.40\s*2\.00$/);
  await addArea('country:SE');
  await until(`document.querySelector('#mix-title')?.textContent.endsWith('· Sweden')`);
  // Choices are still there on the next visit, until they are changed back.
  await open('/?view=history');
  await until(`document.querySelector('#mix-title')?.textContent.endsWith('· Sweden') && /^2025-01/.test(document.querySelector('section[aria-labelledby=mix-title] tbody tr')?.textContent.trim()) && [...document.querySelector('section[aria-labelledby=trend-title] select').options].some(o=>o.value==='SE4')`);
  // Another zone on the page replaces the country, also after going back.
  for (const [id, name] of [['SE4', 'SE4'], ['SE3', 'SE3']]) {
    await evaluate(`(()=>{const s=document.querySelector('section[aria-labelledby=trend-title] select');s.value='${id}';s.dispatchEvent(new Event('change',{bubbles:true}));})()`);
    await until(`document.querySelector('#mix-title')?.textContent.includes('${name}')`);
  }
  // Static catalogue: internal navigation retains already loaded exchange rates
  // but does not refresh them; a fresh direct visit needs no data requests.
  const sourceCatalog=JSON.parse(await readFile(new URL('../src/dashboard/source-catalog.json',import.meta.url),'utf8'));
  const providerIds=[...new Set(sourceCatalog.map(row=>row.provider))].sort();
  await click('nav button','Sources');
  await until(`document.querySelector('.sources-view')!==null`);
  assert.equal(await query('view'),'sources');
  assert.match(await evaluate(`document.querySelector('[aria-labelledby=sources-heading]').textContent`), /All current live grants restrict display to the local owner/);
  assert.deepEqual(await evaluate(`[...document.querySelectorAll('.provider-card')].map(e=>e.dataset.provider).sort()`),providerIds);
  assert.match(await text('[data-provider="elexon"]'),/Market index price \(not day-ahead auction\)/);
  assert.doesNotMatch(await text('[data-provider="elexon"]'),/Day-ahead price/);
  assert.match(await text('[data-provider="entsoe"]'),/Private use; not licensed for republication/);
  assert.match(await text('[data-provider="rebase-svk"]'),/not confirmed at source/);
  assert.ok(await evaluate(`[...document.querySelectorAll('.provider-card a')].every(a=>a.href.startsWith('https://') && a.target==='_blank' && a.rel==='noreferrer')`));
  assert.ok(await evaluate(`document.querySelector('[data-provider="rebase-ned"] img[alt="Nationaal Energie Dashboard"]')!==null`));
  assert.match(await evaluate(`document.querySelector('[aria-labelledby=rates-title]').textContent`), /GBP\s*0\.8\s*2026-01-14\s*Invented bank/);
  assert.match(await evaluate(`document.querySelector('[aria-labelledby=rates-title]').textContent`), /SEK\s*11\.25\s*2026-01-14\s*Invented bank/);
  assert.ok(await evaluate(`(()=>{const links=[...document.querySelectorAll('[aria-labelledby=rates-title] a')];return links.length===4 && links.every((a,i)=>a.target==='_blank'&&a.rel==='noreferrer'&&(i%2===0?a.textContent==='Invented bank':a.href==='https://example.invalid/terms'));})()`));
  await evaluate(`(()=>{const e=document.querySelector('.catalogue-search input');e.value='litgrid';e.dispatchEvent(new Event('input',{bubbles:true}));})()`);
  await until(`document.querySelectorAll('.provider-card').length===1 && document.querySelector('.provider-card').dataset.provider==='rebase-litgrid'`);
  await screen(320,800,true);await until(`document.documentElement.scrollWidth===document.documentElement.clientWidth`);
  await open('/?view=sources');
  await until(`document.querySelectorAll('.provider-card').length===${providerIds.length}`);
  await new Promise(resolve=>setTimeout(resolve,250));
  assert.deepEqual(requests,[],'direct Sources visit makes no live data requests');
  assert.equal(await evaluate(`document.querySelector('[aria-labelledby=rates-title]')`),null);
  assert.ok(await evaluate(`document.documentElement.scrollWidth<=document.documentElement.clientWidth`));
  await screen(1440,900);
  // The same legend and utilization components preserve the wall's single
  // bar and scale (no map-only "no price" item) rather than a diverging bar.
  // Capacity can arrive before the zone catalogue that supplies the prices
  // and hence the relative scale. Force that ordering instead of relying on
  // network timing; wait for both pieces before measuring their styles.
  await call('Network.setCacheDisabled', { cacheDisabled: true });
  holdWallZones = true;
  await open('/?view=wall');
  await until(`document.querySelector('.wall-panel .link .track i')!==null`);
  assert.ok(wallZoneRequest, 'the independent zone catalogue request is held');
  assert.equal(await evaluate(`document.querySelector('.wall-panel .scale i')===null`), true, 'the measured capacity can appear before the relative-price legend');
  holdWallZones = false;
  await call('Fetch.continueRequest', { requestId: wallZoneRequest });
  wallZoneRequest = null;
  await until(`document.querySelector('.wall-panel .link .track i')!==null && document.querySelector('.wall-panel .scale i')!==null`);
  await call('Network.setCacheDisabled', { cacheDisabled: false });
  const wallBar=await evaluate(`(()=>{const track=document.querySelector('.wall-panel .link .track'), i=track.querySelector('i'), legend=document.querySelector('.wall-panel .scale');return {share:track.parentElement.querySelector('b').textContent,ratio:i.getBoundingClientRect().width/track.getBoundingClientRect().width,level:i.className,legend:legend.textContent,height:getComputedStyle(legend.querySelector('i')).height};})()`);
  assert.ok(Math.abs(wallBar.ratio-.95)<.01 && wallBar.level.includes('full') && !wallBar.legend.includes('no price') && Math.abs(parseFloat(wallBar.height)-10)<.1,JSON.stringify(wallBar));

  // The wall has no interactive drawer. Its flow markers must still follow
  // the projected lines when the map refits the Nordic viewport.
  const wallFlow = `(() => {
    const marker = document.querySelector('.wall-map .flow-marker[data-border=SE3-SE4]');
    if (!marker || !marker.textContent.includes('3,800')) return null;
    const map = document.querySelector('.wall-map .map').getBoundingClientRect();
    const box = marker.getBoundingClientRect();
    const x = box.left + box.width / 2, y = box.top + box.height / 2;
    if (!box.width || !box.height || x < map.left || x > map.right || y < map.top || y > map.bottom) return null;
    return { width: map.width, x, y };
  })()`;
  await until(wallFlow);
  const originalFlow = await evaluate(wallFlow);
  await screen(1680, 1050);
  await until(`(() => {
    const resized = ${wallFlow};
    return resized && resized.width !== ${originalFlow.width} &&
      (resized.x !== ${originalFlow.x} || resized.y !== ${originalFlow.y});
  })()`);
  await screen(1440, 900);

  // Towns are named once the map is zoomed in, and not before.
  await open(); await until(`document.querySelector('.maplibregl-ctrl-zoom-in')!==null && document.querySelector('.zone-marker')!==null`);
  assert.equal(await evaluate(`document.querySelectorAll('.place-marker').length`), 0);
  // Every tag keeps its place on the map: one step in doubles all distances.
  const middles = () => evaluate(`Object.fromEntries([...document.querySelectorAll('.zone-marker')].map(e=>{const s=e.querySelector('strong').getBoundingClientRect(),p=e.querySelector('span').getBoundingClientRect();return [e.dataset.zone,[(s.left+s.right+p.left+p.right)/4,(s.top+p.bottom)/2]];}))`);
  const middle = () => evaluate(`(()=>{const r=document.querySelector('.map').getBoundingClientRect();return [r.left+r.width/2,r.top+r.height/2];})()`);
  let compared = 0;
  for (let i = 0; i < 2; i++) {
    const before = await middles();
    await click('.maplibregl-ctrl-zoom-in'); await new Promise(done => setTimeout(done, 800));
    const after = await middles(), centre = await middle();
    for (const zone of Object.keys(after).filter(z => before[z])) {
      const off = [0, 1].map(k => Math.abs(after[zone][k] - centre[k] - 2 * (before[zone][k] - centre[k])));
      assert.ok(Math.max(...off) <= 2.5, `the tag of ${zone} moved by ${off} px`);
      compared++;
    }
    // A map's width is even, so the longitudes tell where each belongs.
    if (i === 0) {
      const x = Object.fromEntries((await evaluate(`fetch('/api/v1/zones').then(r=>r.json())`)).map(z => [z.id, z.longitude]));
      for (const { zone, at } of placed) x[zone] = at[0];
      const scale = (after.SE3[0] - after.DK_1[0]) / (x.SE3 - x.DK_1);
      assert.ok(Math.abs(after.DK2[0] - after.DK_1[0] - scale * (x.DK2 - x.DK_1)) <= 2.5, 'DK2 is centred on its place');
    }
  }
  assert.ok(compared >= 4, `${compared} tags compared`);
  await until(`document.querySelector('.place-marker.city')!==null`);

  // A first answer without every source is shown, then completed.
  let reads = 0, details = 0, completePartial;
  const completedPartial = new Promise(resolve => { completePartial = resolve; });
  answers = { ...normal, '/api/v1/live/europe': async query => {
    if (reads++ === 0) return {body:partialMap(query.get('zone'))};
    // The app still schedules the second read. Hold its answer until the
    // first incomplete frame is actually visible, even on a slow renderer.
    await completedPartial;
    return {body:europe(query.get('zone'))};
  }, '/api/v1/live/se': () => ({ body: details++ ? sweden : partial }) };
  await open();
  await until(`document.querySelector('.legend')?.textContent.includes('Read 4 of 9 series') && document.querySelector('.zone-marker[data-zone=SE4] span')?.textContent==='84'`);
  assert.equal(await text('.flow-marker[data-border=SE3-SE4] b'), null, 'no share before the capacity is read');
  completePartial();
  await until(`document.querySelector('.flow-marker[data-border=SE3-SE4] b')?.textContent==='95 %' && !document.querySelector('.legend').textContent.includes('Read 4')`);
  assert.equal(reads, 2);

  // A change that the server tells of is read at once, and only that.
  let tell, price = 84; const told = new Promise(resolve => { tell = resolve; });
  answers = { ...normal, '/api/v1/live/changes': async () => { await told; return { events: [[], ['europe']] }; },
    '/api/v1/live/europe': query => { const all = europe(query.get('zone')); return { body: { ...all, next_change_ms: 900_000, zones: all.zones.map(z => z.id === 'SE4' ? place('SE4', price) : z) } }; } };
  await open(); await shows('SE4', 84);
  price = 85; tell(); await shows('SE4', 85);

  // Loading, missing and stale readings in Area remain distinct, including the
  // net summary: the sorting table must not turn a missing reading into zero.
  let ready;
  const readiness = new Promise(resolve => { ready = resolve; });
  answers = { ...normal, '/api/v1/live/europe': async query => {
    await readiness;
    const data = europe(query.get('zone'));
    data.borders.find(b => b.a === 'FI').flow_status = 'stale';
    data.borders.push(
      { ...flow('NO_1', 'SE3', 0, 100), price_spread: 0 },
      { a:'NO_2', b:'SE3', flow:null, flow_status:'pending', capacity_now:null, capacity_at_flow:null, capacity_kind:'nordic', price_spread:null },
      { a:'NO_3', b:'SE3', flow:null, flow_status:'none', capacity_now:null, capacity_at_flow:null, capacity_kind:null, price_spread:null }
    );
    return { body: data };
  } };
  await open('/?view=area&zone=SE3');
  await until(`document.querySelector('.inspector')?.textContent.includes('Loading observations')`);
  assert.equal(await text('.area-flows'), null);
  ready();
  await until(`document.querySelector('.area-flows tbody')?.textContent.includes('Not read yet')`);
  assert.match(await text('.area-flows tbody'), /Last refresh failed; showing earlier values/);
  assert.match(await text('.area-flows tbody'), /NO1 – SE3.*0.*NO1 ↔ SE3/s);
  assert.match(await text('.area-flows tbody'), /NO3 – SE3.*Not reported.*No capacity series/s);
  const sparseMarket = Object.fromEntries((await fields('.area-flows')).map(c => [c[0], c.slice(2, 4)]));
  assert.deepEqual(sparseMarket['NO1 – SE3'], ['0', '0'], 'measured zero remains a value');
  assert.deepEqual(sparseMarket['NO2 – SE3'], ['—', '—'], 'missing flow value remains missing');
  assert.deepEqual(sparseMarket['NO3 – SE3'], ['—', '—'], 'unsupported flow value remains missing');
  await click('.area-flows th button', 'Latest flow');
  assert.equal(await text('.area-flows tbody tr:first-child th'), 'NO1 – SE3');
  assert.match(await text('.inspector .net'), /Net import.*not included.*1,080 MW/s);

  // New readings reorder an already-sorted table without resetting the header.
  let update, forward = 20;
  const changed = new Promise(resolve => { update = resolve; });
  answers = { ...normal, '/api/v1/live/changes': async () => { await changed; return { events: [[], ['europe']] }; },
    '/api/v1/live/europe': query => { const data = europe(query.get('zone'));
      data.borders.find(b => b.a === 'FI').capacity_now.a_to_b = forward;
      return { body: data }; } };
  await open('/?view=links&zone=SE3');
  await until(`document.querySelector('${table} tbody tr') !== null`);
  await click(`${table} th button`, 'Latest capacity');
  assert.equal((await names())[0], 'SE2 – SE3');
  forward = 9000; update();
  await until(`document.querySelector('${table} tbody th')?.textContent === 'FI – SE3'`);
  assert.deepEqual(await heading(), [[5, 'descending']]);

  // The map waits for nothing but its own answer.
  answers = { ...normal, '/api/v1/live/se': never, '/api/v1/live/frequency': never };
  await open(); await shows('SE4', 84); await shows('DE_LU', 101);

  // The historical zone drawer uses only the stored completed-hour route.
  // Hold the first request while dragging: only the newest selection may show.
  const historyCalls = [], storedCredit = credit('fixture','Invented stored source');
  const olderNed = {attribution:'Invented earlier NED contribution',source:'https://ned.nl/',terms:'https://ned.nl/terms'};
  let firstHistoryAt, firstFrequencyAt, releaseHistory, holdNextHistory=null, historyActive=0, maxHistoryActive=0;
  const heldHistory = new Promise(resolve=>releaseHistory=resolve);
  const storedReading = (type,mw,missing=[],estimated=false)=>({type,mw,missing,estimated,source:mw===null?null:storedCredit});
  const storedEntsoe=sourceCatalog.find(row=>row.provider==='entsoe' && row.series==='physical-flow').credit;
  const storedFlow = (a,b,mw)=>({a,b,mw,source:mw===null?null:a==='FI'?storedEntsoe:storedCredit,estimated:false});
  const storedFrame = (zone,at,off) => ({
    mode:'private-live-zone-history',zone,at,
    usual:{timezone:'Europe/Stockholm',local_start:'2025-01-15 13:00 +01:00',unavailable:null,
      types:off===3?[{type:'solar',range:{low:-10,q25:-5,normal:0,q75:5,high:20},source:storedCredit,days:44,
        seasons:[{year:2024,eligible_days:31,comparable_days:15,used:true},{year:2023,eligible_days:31,comparable_days:15,used:true},{year:2022,eligible_days:31,comparable_days:0,used:false},{year:2025,eligible_days:30,comparable_days:14,used:true}],unavailable:null},
        {type:'wind',range:null,source:null,days:0,seasons:[],unavailable:'No complete selected-hour production reading.'}]:
        off===6?[{type:'solar',range:{low:150,q25:175,normal:200,q75:225,high:250},source:storedCredit,days:30,
          seasons:[{year:2024,eligible_days:31,comparable_days:15,used:true},{year:2023,eligible_days:31,comparable_days:15,used:true}],unavailable:null}]:
        [{type:'solar',range:null,source:null,days:0,seasons:[],unavailable:'Selected-hour production is flagged as estimated or provisional.'}]},

    hours:Array.from({length:24},(_,i)=>{
      const complete = off!==3 || i<17;
      const start = Date.parse(at)-(24-i)*HOUR;
      const other = zone==='SE4'?'SE3':'SE4';
      return {start:iso(start),end:iso(start+HOUR),comparable:complete,
        generation:complete?[{...storedReading('solar',off===0?888:off===5||off===6||zone==='SE4'?120:300,[],i===23&&off!==6),source:i===0?olderNed:storedCredit}]:[storedReading('solar',0),storedReading('wind',null,['No stored wind interval'])],
        load:complete?storedReading('load',off===5?172.796:90):storedReading('load',90,['invented omitted region']),
        storage:complete?[storedReading('battery',10)]:[],
        flows:complete?[storedFlow('FI',zone,off===5?82.789:20),storedFlow(zone,other,off===5||off===6?20:off===7?20.0004:off===8?19.9996:i===0?10:30)]:[storedFlow('FI',zone,null),storedFlow(zone,other,0)],
        missing:complete?[]:['wind', 'FI flow']};
    }),
  });
  answers = {...normal,
    '/api/v1/live/europe':query=>{
      const body=europe(query.get('zone')),at=query.get('at');
      if(!at)return {body};
      firstFrequencyAt??=Date.parse(at);
      const offset=Math.round((firstFrequencyAt-Date.parse(at))/HOUR);
      const measured=offset===2?{at:iso(Date.parse(at)-5000),hz:50.06,source:storedCredit}:offset===3?{at:iso(Date.parse(at)+1000),hz:51.99,source:storedCredit}:null;
      const historical_frequency={at,areas:[{id:'NSA',sample:measured},{id:'CESA',sample:{at:iso(Date.parse(at)-3000),hz:49.91,source:storedCredit}},{id:'GBSA',sample:null},{id:'ISA',sample:null}]};
      return {body:{...body,at,historical_frequency,zones:body.zones.map(z=>({...z,price:z.price&&{...z.price,start:at,end:iso(Date.parse(at)+HOUR)}})),borders:body.borders.map(b=>({...b,flow:b.flow&&{...b.flow,at}}))}};
    },
    '/api/v1/live/zone-history':async query=>{
      const at=query.get('at'),zone=query.get('zone'),first=firstHistoryAt===undefined;
      firstHistoryAt??=Date.parse(at);
      const off=Math.round((firstHistoryAt-Date.parse(at))/HOUR);
      historyCalls.push({at,zone}); historyActive++; maxHistoryActive=Math.max(maxHistoryActive,historyActive);
      if(first)await heldHistory;
      else if(holdNextHistory)await holdNextHistory;
      historyActive--;
      return off===4?{status:503,body:{code:'database_unavailable',message:'Invented stored-history error.'}}:{body:storedFrame(zone,at,off)};
    },
  };
  await open('/?zone=SE4');
  await until("document.querySelector('.zone-panel .production-bars')?.textContent.includes('Nuclear') && document.querySelector('.zone-panel .connection-slot .capacity-track')!==null");
  const powerSlot='.zone-panel .power-slot', energy=powerSlot+' [aria-label="Energy balance"]', historicExchange=energy+' .exchange';
  const powerLayout = () => evaluate(`(()=>{const d=document.querySelector('.zone-panel'), b=d.getBoundingClientRect();
    const box=s=>{const r=d.querySelector(s).getBoundingClientRect();return [Math.round(r.left-b.left),Math.round(r.top-b.top+d.scrollTop),Math.round(r.width),Math.round(r.height)]};
    return {drawer:[Math.round(b.width),Math.round(b.height)],price:box('.day-prices'),connections:box('.connection-slot'),power:box('.power-slot'),balance:box('[aria-label="Energy balance"]'),production:box('.production-head')};
  })()`);
  const captureHistory = async name=>{if(process.argv[4])await writeFile(process.argv[4].replace(/\.png$/,'')+'-drawer-'+name+'.png',Buffer.from((await call('Page.captureScreenshot')).data,'base64'));};
  const noExtras=()=>evaluate("document.querySelectorAll('.zone-panel .connections').length===1 && document.querySelector('.zone-panel [aria-label=\"Energy balance\"]')!==null && document.querySelector('.zone-panel .production-head')!==null && !document.querySelector('.zone-panel .history-details,.zone-panel .more-history,.zone-panel [aria-label=\"Historical physical connections\"]')");
  const liveLayout = await powerLayout();
  assert.ok(await noExtras());
  await captureHistory('live');
  const earlier = () => evaluate(`document.querySelector('[aria-label="One hour earlier"]').click()`);
  const usualBeforeHistory=requests.filter(r=>r.startsWith('/api/v1/live/usual?')).length;
  await earlier();
  await until("document.querySelector('.power-slot .status-overlay')?.textContent.includes('Reading completed hour') && document.querySelector('.power-slot .retained')?.textContent.includes('Production now')");
  for(let tries=0; tries<100&&!historyCalls.length;tries++)await new Promise(resolve=>setTimeout(resolve,20));
  assert.equal(historyCalls.length,1);
  assert.match(await text('.power-slot .status-overlay'),/Previous live readings/);
  assert.equal(await evaluate("document.querySelector('.power-slot .retained').inert && document.querySelector('.power-slot .retained').getAttribute('aria-hidden')==='true'"),true);
  assert.equal(await evaluate("document.querySelector('.power-slot .retained .normal-indicator.waiting')===null"),true,'old retained values do not spin for the newly selected hour');
  const loadingLayout=await powerLayout();
  assert.deepEqual(loadingLayout.drawer,liveLayout.drawer);
  assert.equal(loadingLayout.power[3],liveLayout.power[3],'pending history retains the previous power slot height');
  assert.equal(loadingLayout.balance[3],liveLayout.balance[3]);
  assert.ok(Math.abs(loadingLayout.production[1]-liveLayout.production[1])<=8,'same production heading position during loading');
  await captureHistory('loading');
  await earlier(); await earlier();
  assert.equal(historyCalls.length,1);
  assert.ok(await evaluate("!document.querySelector('.power-slot')?.textContent.includes('888')"));
  releaseHistory();
  await until(`document.querySelector('.power-slot .exchange .net')?.textContent.includes('+10') && !document.querySelector('.power-slot .retained')`);
  assert.equal(historyCalls.length,2);
  assert.equal(Date.parse(historyCalls[1].at),firstHistoryAt-2*HOUR);
  assert.equal(maxHistoryActive,1);
  assert.match(await text(powerSlot),/Energy balance.*Hour from.*24\/24 comparable hours/s);
  assert.match(await evaluate("document.querySelector('.power-slot [aria-label=\"Energy balance\"] .head span').title"),/end exclusive/);
  assert.match(await text(energy+' .residual'),/\+10 MW/);
  await exchangeVisual(historicExchange,'export',/^\+10\s*MW$/,'Net exporter');
  await until("document.querySelector('.zone-panel .connections .capacity-track')!==null");
  assert.ok(await noExtras(),'same connection table, balance and production slots; no duplicate historical section');
  assert.match(await text(powerSlot+' .production-head'),/Production then.*120 MW/);
  assert.match(await text(powerSlot+' .production-bars'),/Solar.*120.*Estimated \/ provisional.*Normal unavailable/s);
  assert.equal(await evaluate("document.querySelector('.power-slot .production-bars .track b')===null"),true);
  assert.match(await text(powerSlot+' .production-bars li'),/Source: Invented stored source/);
  assert.match(await text(powerSlot),/Normal uses the latest stored readings/);
  const storedSources='.zone-panel .source-footer [aria-label="Stored balance, production and normal sources"]';
  assert.ok(await evaluate("document.querySelector('.zone-panel').lastElementChild.classList.contains('source-footer') && !document.querySelector('.power-slot .historical-credits')"));
  assert.match(await text(storedSources),/Invented stored source.*Invented earlier NED contribution/s);
  assert.match(await evaluate(`document.querySelector(${JSON.stringify(storedSources)}).innerText`), /ENTSO-E Transparency Platform/);
  assert.doesNotMatch(await evaluate(`document.querySelector(${JSON.stringify(storedSources)}).innerText`), /Private use; not licensed for republication/);
  assert.match(await text(storedSources+' details'),/Private use; not licensed for republication/);
  assert.equal(await evaluate(`document.querySelector(${JSON.stringify(storedSources+' details')}).open`),false);
  assert.equal(await evaluate(`document.querySelectorAll(${JSON.stringify(storedSources)}).length`),1);
  assert.ok(await evaluate(`(()=>{const root=document.querySelector(${JSON.stringify(storedSources)});const logo=root.querySelector('img[alt="Nationaal Energie Dashboard"]');return !!logo && logo.complete && logo.naturalWidth>0 && root.querySelector('a[href="https://ned.nl/terms"]')!==null})()`));
  await captureHistory('historical');
  await until("document.querySelector('.zone-panel .historical-frequency')?.textContent.includes('50.06 Hz')");
  assert.match(await text('.zone-panel .historical-frequency'),/Nordic grid.*50.06 Hz.*Measured.*Invented stored source/s);
  assert.match(await evaluate("document.querySelector('.zone-panel .historical-frequency summary').getAttribute('aria-label')"),/50.06 Hz measured/);
  await evaluate("document.querySelector('.zone-panel .historical-frequency summary').click()");
  assert.ok(await evaluate("document.querySelector('.zone-panel .historical-frequency').open"));
  assert.match(await text('.zone-panel .frequency-popover'),/Invented stored source.*terms/);
  await evaluate("document.querySelector('.zone-panel .historical-frequency summary').click()");
  assert.match(await text('.topbar .historical-frequency'),/50.06 Hz.*then/s);
  await evaluate("document.querySelector('.topbar details.historical-frequency summary').focus()");
  await call('Input.dispatchKeyEvent',{type:'keyDown',key:'Enter',code:'Enter',windowsVirtualKeyCode:13,text:'\r'});
  await call('Input.dispatchKeyEvent',{type:'keyUp',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
  assert.ok(await evaluate("document.querySelector('.topbar details.historical-frequency').open"));
  assert.match(await evaluate("document.querySelector('.topbar details.historical-frequency summary').getAttribute('aria-label')"),/50.06 Hz measured/);
  assert.match(await text('.topbar .frequency-popover'),/Invented stored source.*terms/s);
  assert.ok(await evaluate("document.querySelector('.topbar .frequency-popover a[href=\"https://example.invalid/terms\"]').rel==='noreferrer'"));
  await screen(320,800,true);
  await until("document.documentElement.scrollWidth<=document.documentElement.clientWidth");
  assert.ok(await evaluate("document.querySelector('.frequency-popover').getBoundingClientRect().left>=0"));
  await screen(1440,900);
  await evaluate("document.querySelector('.topbar details.historical-frequency summary').click()");
  assert.doesNotMatch(await text('.zone-panel .historical-frequency'),/49.91 Hz|50.02 Hz/);

  await earlier();
  await until("document.querySelector('.zone-panel .historical-frequency .frequency-unavailable')!==null && document.querySelector('.zone-panel .connections')!==null && document.querySelector('.time-bar output').getAttribute('aria-busy')==='false'");
  assert.doesNotMatch(await text('.zone-panel .historical-frequency'),/51.99 Hz|49.91 Hz|50.02 Hz/);
  await until(`document.querySelector('.power-slot')?.textContent.includes('17/24 comparable hours') && !document.querySelector('.power-slot .retained')`);
  assert.match(await text(powerSlot+' .production-head'),/0 MW, incomplete/);
  assert.match(await text(powerSlot+' .production-bars'),/Solar.*0.*Normal for the hour: 0 MW.*44 days from 3 seasons.*Wind.*—.*No stored wind interval/s);
  assert.match(await text(powerSlot),/22 days on either side of the selected date/);
  assert.ok(await evaluate("Math.abs(parseFloat(document.querySelector('.power-slot .production-bars li:first-child .track b')?.style.left)-100/3)<0.001"));
  assert.equal(await evaluate("document.querySelector('.power-slot .production-bars li:last-child .track i')===null"),true);
  assert.equal(requests.filter(r=>r.startsWith('/api/v1/live/usual?')).length,usualBeforeHistory,'no live baseline reads while inspecting history');
  assert.match(await text(energy),/No reported storage series/);
  assert.match(await text(energy),/Incomplete flow readings.*Not accounted for.*Unavailable/s);
  assert.match(await text(energy),/Not enough matching production, consumption and flow data for a daily estimate/);
  await exchangeVisual(historicExchange,'missing',/^—\s*MW$/,'Incomplete flow readings');
  await earlier();
  await until("document.querySelector('.power-slot [role=alert]')?.textContent.includes('Invented stored-history error') && !document.querySelector('.power-slot .retained')");
  assert.ok(await evaluate("!document.querySelector('.power-slot')?.textContent.includes('120 MW')"));
  assert.doesNotMatch(await text(powerSlot),/44 days from 3 seasons/);
  assert.equal(await evaluate("document.querySelector('.power-slot .production-head h3').textContent"),'Production then');
  assert.ok(await noExtras());

  // Return to a cached frame, and then choose another zone at the same instant.
  await evaluate(`document.querySelector('[aria-label="One hour later"]').click()`);
  await until("document.querySelector('.power-slot')?.textContent.includes('17/24 comparable hours') && !document.querySelector('.power-slot .retained')");
  await evaluate(`document.querySelector('[aria-label="One hour later"]').click()`);
  await until("document.querySelector('.power-slot .exchange .net')?.textContent.includes('+10') && !document.querySelector('.power-slot .retained')");
  const beforeZone=historyCalls.length;
  await click('.map-buttons button','Nordics'); await click('.zone-marker[data-zone=SE3]');
  await until("document.querySelector('.power-slot .production-head')?.textContent.includes('300 MW') && !document.querySelector('.power-slot .retained')");
  assert.equal(historyCalls[beforeZone].zone,'SE3');
  assert.equal(historyCalls[beforeZone].at,historyCalls[1].at);
  assert.equal(maxHistoryActive,1);
  await screen(390,844,true); await theme('light');
  await until("document.querySelector('main.live')?.dataset.theme==='light' && document.querySelector('.zone-panel').getBoundingClientRect().width<390");
  assert.ok(await evaluate("document.querySelector('.zone-panel').scrollWidth <= document.querySelector('.zone-panel').clientWidth+1"));
  assert.ok(await noExtras());
  assert.match(await text(powerSlot),/24\/24 comparable hours/);
  await exchangeVisual(historicExchange,'export',/^\+10\s*MW$/,'Net exporter');
  // Exercise an exact fractional import and a real measured zero at phone
  // width. The residual's sign is unrelated to exchange direction.
  await earlier();
  await until("document.querySelector('.power-slot .exchange')?.dataset.direction==='missing' && !document.querySelector('.power-slot .retained')");
  await exchangeVisual(historicExchange,'missing',/^—\s*MW$/,'Incomplete flow readings');
  await earlier();
  await until("document.querySelector('.power-slot [role=alert]')?.textContent.includes('Invented stored-history error')");
  await earlier();
  await until("document.querySelector('.power-slot .exchange .net')?.textContent.includes('-62.8') && !document.querySelector('.power-slot .retained')");
  const lightImport=await exchangeVisual(historicExchange,'import',/^-62\.8\s*MW$/,'Net importer');
  assert.match(await text(energy+' .residual'),/-<0\.1 MW/);
  assert.ok(await evaluate("document.querySelector('.zone-panel').scrollWidth<=document.querySelector('.zone-panel').clientWidth+1"));
  await screen(1440,900); await theme('dark');
  await until("document.querySelector('main.live')?.dataset.theme==='dark'");
  const darkImport=await exchangeVisual(historicExchange,'import',/^-62\.8\s*MW$/,'Net importer');
  assert.notEqual(lightImport.color,darkImport.color);
  await earlier();
  await until("document.querySelector('.power-slot .exchange')?.dataset.direction==='balanced' && !document.querySelector('.power-slot .retained')");
  await exchangeVisual(historicExchange,'balanced',/^0\s*MW$/,'Balanced exchange');
  assert.match(await text(powerSlot+' .production-bars'),/Solar.*below normal.*120.*Normal for the hour: 200 MW.*Middle 50%: 175 to 225 MW/s);
  assert.ok(await evaluate(`document.querySelector(${JSON.stringify(powerSlot+' .production-bars .typical-band')})!==null`));
  assert.ok(await evaluate("document.querySelector('.power-slot .production-bars .track b')?.style.left==='80%'"));
  await screen(375,812,true);
  await until("document.querySelector('.zone-panel').getBoundingClientRect().width<375");
  assert.ok(await noExtras());
  await evaluate("document.querySelector('.power-slot .production-head').scrollIntoView({block:'start'})");
  await captureHistory('mobile-normal');
  await screen(1440,900);
  await earlier();
  await until("document.querySelector('.power-slot .exchange .net')?.textContent.includes('+<0.1') && !document.querySelector('.power-slot .retained')");
  await exchangeVisual(historicExchange,'export',/^\+<0\.1\s*MW$/,'Net exporter');
  await earlier();
  await until("document.querySelector('.power-slot .exchange .net')?.textContent.includes('-<0.1') && !document.querySelector('.power-slot .retained')");
  await exchangeVisual(historicExchange,'import',/^-<0\.1\s*MW$/,'Net importer');
  await click('.time-bar button','Now');
  await until("document.querySelector('.power-slot .production-head')?.textContent.includes('Production now') && !document.querySelector('.power-slot .retained')");
  assert.ok(await noExtras());
  assert.equal(await evaluate("document.querySelector('.zone-panel .frequency-unavailable')===null"),true);
  // Re-enter history with the same stable slots, never an appended alternate
  // details section.
  await earlier();
  await until("document.querySelector('.power-slot .exchange')!==null && !document.querySelector('.power-slot .retained')");
  assert.ok(await noExtras());
  await click('.time-bar button','Now');
  await until("document.querySelector('.power-slot .production-head')?.textContent.includes('Production now') && !document.querySelector('.power-slot .retained')");

  // A real native range drag (not a synthetic change event) on a phone holds
  // the existing narrow power layout during the stored query.
  await screen(390,844,true);
  async function heldMobileDrag() {
    // Desktop clientWidth can be <390 with a scrollbar; the visual viewport
    // and fixed footer can also settle a frame after the layout viewport.
    // Wait for two animation frames and require two identical hit-tested
    // layouts, not simply a guessed CSS breakpoint or an artificial input event.
    const dragLayout=()=>evaluate(`(async()=>{await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));
      const e=document.querySelector('.time-scrubber input'),nav=document.querySelector('.mobile-nav'),drawer=document.querySelector('.zone-panel');
      if(!e||!nav||!drawer)return null;
      const r=e.getBoundingClientRect(),n=nav.getBoundingClientRect(),style=getComputedStyle(e);
      const thumb=parseFloat(style.getPropertyValue('--thumb-size'))*r.width/e.offsetWidth;
      const y=r.top+(r.height+parseFloat(style.paddingTop)*r.height/e.offsetHeight)/2;
      const start={x:r.right-thumb/2,y,id:1},end={x:r.left+r.width/2,y,id:1};
      const hits=[start,end].map(p=>document.elementFromPoint(p.x,p.y));
      const v=visualViewport,visual=v?[v.width,v.height,v.offsetTop,v.scale]:null;
      return {viewport:[innerWidth,innerHeight],visual,main:document.querySelector('main.live').getBoundingClientRect().toJSON(),
        range:r.toJSON(),nav:n.toJSON(),drawer:drawer.getBoundingClientRect().toJSON(),start,end,
        hits:hits.map(h=>h?.tagName+':'+h?.className),valid:innerWidth===390&&innerHeight===844&&
          drawer.getBoundingClientRect().width<390&&r.height>=44&&r.bottom<=n.top+1&&
          (!visual||(Math.abs(visual[1]-innerHeight)<1&&Math.abs(visual[2])<1&&Math.abs(visual[3]-1)<.01))&&hits.every(h=>h===e)};
    })()`);
    await until("document.querySelector('.power-slot .production-bars')?.textContent.includes('Nuclear') && !document.querySelector('.power-slot .retained')");
    let last=null,stable=null;
    for(let i=0;i<100;i++){
      const read=await dragLayout();
      if(read?.valid&&last?.valid&&JSON.stringify(read)===JSON.stringify(last)){stable=read;break;}
      last=read;await new Promise(r=>setTimeout(r,25));
    }
    assert.ok(stable,'Mobile slider must settle fully above the footer and be hit-testable: '+JSON.stringify(last));
    const touchLive=await powerLayout();
    let releaseTouch;holdNextHistory=new Promise(resolve=>releaseTouch=resolve);
    const callsBeforeDrag=historyCalls.length;
    await call('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[stable.start]});
    await until("document.querySelector('.time-scrubber.dragging')!==null");
    await call('Input.dispatchTouchEvent',{type:'touchMove',touchPoints:[stable.end]});
    await until("Number(document.querySelector('.time-scrubber input').value)<0");
    await call('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});
    await until("document.querySelector('.power-slot .status-overlay')?.textContent.includes('Previous live readings')");
    assert.deepEqual((await powerLayout()).drawer,touchLive.drawer);
    assert.equal((await powerLayout()).power[3],touchLive.power[3]);
    assert.ok(await evaluate("document.querySelector('.power-slot .retained').inert"));
    for(let tries=0;tries<100&&historyCalls.length===callsBeforeDrag;tries++)await new Promise(r=>setTimeout(r,20));
    assert.ok(historyCalls.length>callsBeforeDrag);
    holdNextHistory=null;releaseTouch();
    await until("document.querySelector('.power-slot .production-head')?.textContent.includes('Production then') && !document.querySelector('.power-slot .retained') && document.querySelector('.time-bar output').getAttribute('aria-busy')==='false'");
    assert.ok(await noExtras());
    await click('.time-bar button','Now');
    await until("document.querySelector('.power-slot .production-head')?.textContent.includes('Production now') && !document.querySelector('.power-slot .retained')");
  }
  await heldMobileDrag(); // after repeated desktop/phone resizes
  await open('/?zone=SE3');
  await heldMobileDrag(); // genuine mobile page load, not a resize
  await screen(1440,900);
  // A new document must open the oldest slider instant without warming up
  // a live zone first. Pin the clock to keep the endpoint stable at rollover.
  const clock = Math.floor(Date.now()/HOUR)*HOUR + HOUR/2;
  const oldest = iso(clock - HOUR/2 - 168*HOUR);
  const pinned = await call('Page.addScriptToEvaluateOnNewDocument',{source:`Date.now=()=>${clock}`});
  const firstOpen = [];
  let releaseFirstHistory;
  const firstHistory = new Promise(resolve=>{releaseFirstHistory=resolve;});
  answers = {
    ...normal,
    '/api/v1/live/zone-history': async query => {
      const zone = query.get('zone'), at = query.get('at');
      firstOpen.push({zone,at});
      if(at===oldest) await firstHistory;
      return {body:storedFrame(zone,at,at===oldest ? 6 : 3)};
    },
    '/api/v1/live/europe': query => {
      const body = europe(query.get('zone')), at = query.get('at');
      if(!at)return {body};
      const sample = at===oldest ? {at:iso(Date.parse(at)-5000),hz:49.97,source:storedCredit} : null;
      return {body:{...body,at,historical_frequency:{at,areas:[{id:'NSA',sample}]}}};
    },
  };
  await open('/?zone=SE4&at='+encodeURIComponent(oldest));
  await call('Page.removeScriptToEvaluateOnNewDocument',{identifier:pinned.identifier});
  await until(`document.querySelector('.power-slot .production-head h3')?.textContent.includes('Production then') && document.querySelector('.power-slot .normal-indicator.waiting') && document.querySelector('.power-slot .production-head [role=status]').textContent.includes('Reading stored production history')`);
  releaseFirstHistory();
  await until("document.querySelector('.zone-panel .historical-frequency')?.textContent.includes('49.97 Hz') && document.querySelector('.power-slot')?.textContent.includes('24/24 comparable hours')");
  assert.equal(await evaluate("document.querySelector('.power-slot .normal-indicator.waiting')===null"),true);
  assert.deepEqual(firstOpen,[{zone:'SE4',at:oldest}]);
  assert.equal(await evaluate("document.querySelector('.time-scrubber input').value"),'-168');
  assert.match(await text(energy),/Last 24 hours.*24\/24 comparable hours/s);
  assert.match(await text(powerSlot+' .production-bars'),/Solar.*120.*Normal for the hour: 200 MW/s);
  assert.match(await text('.topbar .historical-frequency'),/49.97 Hz/);
  assert.ok(!requests.some(r=>r.startsWith('/api/v1/live/usual?') || (r.startsWith('/api/v1/live/production?') && !r.includes('timeline=true'))));
  await evaluate(`document.querySelector('[aria-label="One hour later"]').click()`);
  await until("document.querySelector('.zone-panel .frequency-unavailable') && document.querySelector('.power-slot')?.textContent.includes('17/24 comparable hours') && !document.querySelector('.power-slot .retained')");
  assert.match(await text(powerSlot+' .production-bars'),/Solar.*0.*Wind.*No stored wind interval/s);
  assert.doesNotMatch(await text('.zone-panel'),/49.97 Hz|Normal for the hour: 200 MW/);
  assert.ok(await evaluate("document.querySelector('.topbar .frequency-unavailable')!==null"));
  answers={...normal};

  // A slow normal response for the old area cannot clear the new area's
  // waiting state or lend it old ticks. A failed new-area read stops waiting.
  let releaseOldNormal, releaseFailedNormal, oldStarted, oldSettled;
  const oldNormal = new Promise(resolve=>{releaseOldNormal=resolve;});
  const failedNormal = new Promise(resolve=>{releaseFailedNormal=resolve;});
  const oldRequestStarted = new Promise(resolve=>{oldStarted=resolve;});
  const oldRequestSettled = new Promise(resolve=>{oldSettled=resolve;});
  answers = {...normal, '/api/v1/live/usual': async query=>{
    const zone=query.get('zone');
    if(zone==='SE4') {oldStarted();await oldNormal;return {body:usual(zone),settled:oldSettled};}
    await failedNormal;return {status:503,body:{code:'database_unavailable',message:'Invented normal failure.'}};
  }};
  await open('/?zone=SE4');
  await until(`document.querySelector('.zone-panel .production-bars') && document.querySelector('.zone-panel .normal-indicator.waiting')`);
  await oldRequestStarted;
  await click('.map-buttons button','Nordics');
  await until(`document.querySelector('.zone-marker[data-zone=SE3]')!==null`);
  await click('.zone-marker[data-zone=SE3]');
  await until(`document.querySelector('.zone-panel h2')?.textContent.includes('SE3') && document.querySelector('.zone-panel .normal-indicator.waiting') && document.querySelector('.zone-panel .production-bars')`);
  releaseOldNormal();
  await oldRequestSettled;
  await evaluate('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(()=>resolve(true))))');
  assert.equal(await evaluate(`document.querySelectorAll('${normalMarkers}').length`),0);
  assert.ok(await evaluate(`document.querySelector('${normalIndicator}').classList.contains('waiting')`));
  releaseFailedNormal();
  await until(`document.querySelector('.zone-panel .normal-notice')?.textContent.includes('Normal production data unavailable.') && !document.querySelector('${normalIndicator}').classList.contains('waiting')`);
  assert.match(await text('.zone-panel .production-bars'),/Nuclear\s*6,400/);
  assert.equal(await evaluate(`document.querySelectorAll('${normalMarkers}').length`),0);
  assert.doesNotMatch(await text('.zone-panel .production-head'),/Reading normal production data/);

  // Failures are stated and nothing is made up.
  answers = { ...normal, '/api/v1/live/se': () => ({ status: 500 }) };
  await open(); await shows('SE4', 84);
  await until(`document.querySelector('[role=alert]')!==null`);
  answers = { ...normal, '/api/v1/live/europe': failing(403, 'access_denied', 'Invented reason.') };
  await open();
  await until(`document.querySelector('.legend .error')?.textContent === 'Prices and flows: Invented reason.'`);
  assert.equal(await priceOf('SE4'), null);
  answers = { ...normal, '/api/v1/live/production': failing(404, 'unknown_zone', 'Invented reason.'), '/api/v1/live/trend': failing(503, 'database_unavailable', 'Invented reason.'), '/api/v1/live/mix': failing(503, 'database_unavailable', 'Invented mix reason.') };
  await open('/?view=area&zone=SE4');
  await until(`document.body.textContent.includes('Production is unavailable. Invented reason.')`);
  await open('/?view=history&zone=SE4');
  await until(`document.body.textContent.includes('The history is unavailable. Invented reason.')`);
  await until(`document.querySelector('section[aria-labelledby=mix-title] [role=alert]')?.textContent.includes('Invented mix reason.')`);
  answers={...normal};
  await click('section[aria-labelledby=trend-title] [role=alert] button','Try again');
  await click('section[aria-labelledby=mix-title] [role=alert] button','Try again');
  await until(`document.querySelector('section[aria-labelledby=trend-title] .chart svg')!==null && document.querySelector('section[aria-labelledby=mix-title] .chart svg')!==null`);
  // Successful but empty series are not zero values or broken charts.
  answers={...normal,
    '/api/v1/live/trend': q=>{const body=trend(q.get('zone'));return {body:{...body,price:{...body.price,days:[]},load:{...body.load,days:[]}}};},
    '/api/v1/live/mix': q=>({body:{...mix(q.get('zone'),q.get('level')),months:[]}}),
  };
  await open('/?view=history&zone=SE4');
  await until(`document.querySelector('section[aria-labelledby=trend-title] .notice')?.textContent.includes('There are no values')&&document.querySelector('section[aria-labelledby=mix-title] .notice')?.textContent.includes('no monthly figures')`);
  assert.equal(await evaluate(`document.querySelector('section[aria-labelledby=trend-title] .chart,section[aria-labelledby=mix-title] .chart')`),null);
  answers = { ...normal, '/api/v1/live/se': () => ({ body: { ...sweden, mode: 'synthetic' } }) };
  await open(); await until(`document.querySelector('[role=alert]')?.textContent.includes('Unexpected mode')`);
  answers = { ...normal };

  // Follows the system theme without a reload.
  await open(); await shows('SE4', 84);
  const background = () => evaluate(`getComputedStyle(document.querySelector('.legend')).backgroundColor`);
  const dark = await background();
  await theme('light');
  await until(`getComputedStyle(document.querySelector('.legend')).backgroundColor!==${JSON.stringify(dark)}`);

  await screen(320, 568, true);
  await open(); await shows('SE4', 84);
  assert.equal(await evaluate('document.documentElement.scrollWidth>document.documentElement.clientWidth'), false, 'the header fits the smallest phone');
  await screen(390, 844, true);
  for (const path of ['/', '/?zone=SE4', '/?view=area', '/?view=links', '/?view=history']) {
    await open(path); await until(`document.querySelector('.zone-marker, .live-table')!==null`);
    if (path === '/?view=area') {
      await until(`document.querySelector('.area-flows tbody tr') !== null`);
      assert.ok(await evaluate(`(()=>{const e=document.querySelector('.area-flows .table-scroll'); e.scrollLeft=e.scrollWidth; return e.scrollLeft>0;})()`),
        'the Area table can scroll horizontally without widening the page');
    }
    assert.equal(await evaluate('document.documentElement.scrollWidth>document.documentElement.clientWidth'), false, `${path} fits a phone`);
  }
  // The south of Sweden is not under the legend, which opens on request.
  // A failed read is told without opening it.
  await screen(360, 640, true);
  answers = { ...normal, '/api/v1/live/europe': query => ({ body: { ...europe(query.get('zone')), progress: { keyed: true, read: 9, failed: 3, total: 9 } } }) };
  await open(); await shows('SE4', 84);
  await until(`[...document.querySelectorAll('.legend p')].some(p=>p.textContent.startsWith('3 series')&&p.getClientRects().length===1)`);
  const covers = () => evaluate(`(()=>{const a=document.querySelector('.legend').getBoundingClientRect(),b=document.querySelector('.zone-marker[data-zone=SE4]').getBoundingClientRect();return a.top<b.bottom;})()`);
  await until(`document.querySelector('.legend .keys').getClientRects().length===0`);
  assert.equal(await covers(), false, 'SE4 is above the legend');
  assert.ok(await evaluate(`document.querySelector('.topbar').getBoundingClientRect().height`) <= 56, 'the header is one row');
  await evaluate(`document.querySelector('.legend .more').click()`);
  await until(`document.querySelector('.legend .keys').getClientRects().length===1`);
  // A fixed scale can be chosen there, and is kept for the next visit.
  await click('.legend .scale-choice button', 'Fixed');
  await until(`document.querySelector('.legend .scale').textContent.includes('≤-40')`);
  await open(); await until(`document.querySelector('.legend .scale')?.textContent.includes('≤-40') && document.querySelector('.legend .more')?.textContent==='Less'`);
  await click('.legend .scale-choice button', 'Relative');
  await evaluate(`document.querySelector('.legend .more').click()`);

  // The map answers to the keyboard and the mouse, and never turns: the arrows
  // would point the wrong way.
  answers = { ...normal };
  await screen(1440, 900);
  await call('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] });
  await open(); await shows('SE4', 84);
  await until(`document.querySelector('.flow-marker[data-border=SE3-SE4] b')!==null`);
  assert.equal(await evaluate(`getComputedStyle(document.querySelector('.topbar button')).transitionDuration`), '0s');
  const placeOf = selector => evaluate(`(()=>{const r=document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2];})()`);
  const places = async () => [await placeOf('[data-zone=SE4]'), await placeOf('[data-zone=SE_1]'), await placeOf('[data-border=SE3-SE4]')];
  const press = async (key, code, modifiers = 0) => {
    const event = { key, code: key, windowsVirtualKeyCode: code, nativeVirtualKeyCode: code, modifiers };
    await call('Input.dispatchKeyEvent', { type: 'rawKeyDown', ...event }); await call('Input.dispatchKeyEvent', { type: 'keyUp', ...event });
    await new Promise(resolve => setTimeout(resolve, 500));
  };
  const moved = (from, to) => Math.max(...from.flat().map((n, i) => Math.abs(n - to.flat()[i])));
  await evaluate(`document.querySelector('.map canvas').focus({preventScroll:true})`);
  const still = await places(), SHIFT = 8;
  for (const [key, code] of [['ArrowRight', 39], ['ArrowUp', 38], ['ArrowLeft', 37], ['ArrowDown', 40]]) {
    await press(key, code, SHIFT);
    assert.ok(moved(still, await places()) < 1, `Shift+${key} neither turns nor tilts the map`);
  }
  await press('ArrowRight', 39);
  assert.ok(moved(still, await places()) > 5, 'ArrowRight pans the map');
  const mouse = async ([x, y]) => { for (const type of ['mousePressed', 'mouseReleased']) await call('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1 }); };
  await mouse(await placeOf('.flow-marker[data-border=SE3-SE4]'));
  await until(`document.querySelector('.link-panel')?.textContent.includes('95 % of 4,000 MW')`);
  await escape();
  // Beside its tag, the area itself opens too.
  const [x, y] = await placeOf('[data-zone=SE_1]');
  await mouse([x, y - 40]);
  await until(`document.querySelector('.zone-panel h2')?.textContent.includes('SE1')`);

  // Without WebGL the page says so, and every reading is still in the tables.
  const { identifier } = await call('Page.addScriptToEvaluateOnNewDocument', { source: `(()=>{const original=HTMLCanvasElement.prototype.getContext;
    HTMLCanvasElement.prototype.getContext=function(type,...args){return /webgl/.test(type)?null:original.call(this,type,...args);};})()` });
  await open();
  await until(`document.querySelector('.map-fallback')?.textContent.includes('Map unavailable')`);
  await click('nav button', 'Links');
  await until(`[...document.querySelectorAll('.live-table tr')].some(r=>/SE3 – SE4.*3,800.*95 %/s.test(r.textContent))`);
  assert.notEqual(await evaluate(`getComputedStyle(document.querySelector('.live-table td')).userSelect`), 'none', 'readings can be copied');
  await click('nav button', 'Areas'); await until(`document.querySelector('.inspector svg')!==null`);
  await call('Page.removeScriptToEvaluateOnNewDocument', { identifier });

  // The explorer sends a fresh query for each sort/filter and uses the
  // server cursor only when extending the same result.
  const calls = [], chartCalls = [];
  let denyPage=false, denyChart=false, completeExport=false, chartHasValues=false;
  const catalog = ['a','b'].map((source,i) => ({ id:i+1, measure:'physical_flow', area_kind:'border',
    area:'SE3', to_area:'SE4', source, variant:'', unit:'MW' }));
  answers = { ...normal,
    '/api/v1/live/data/chart': (_,request) => {
      const q=JSON.parse(request.postData);chartCalls.push(q);
      return denyChart ? failing(503,'database_unavailable','Invented fault.')() : chartHasValues ? {body:{covered:60,legacy_unverified:60,legacy_rows:[{series_id:q.ids[0],start_s:q.from+120}],count:2,points:[[q.ids[0],q.from,q.from+60,0,0,q.from],[q.ids[0],q.from+120,q.from+180,12,1,q.from+120]]}} : {body:{covered:0,legacy_unverified:0,count:0,points:[]}};
    },
    '/api/v1/live/data': (_,request) => {
      if (request.method === 'GET') return {body:catalog};
      const q=JSON.parse(request.postData);
      calls.push(q);
      if (denyPage) return {status:403};
      const rows=Array.from({length:q.after?1:100},(_,i)=>{
        const start=q.from+(q.after?100:i)*60;
        return q.status==='Unverified legacy' ? [1,start,start+60,-42,1,start] : [1,start,start+60,q.status?null:i,q.status?null:0,q.status?null:start];
      });
      return {body:{rows,legacy_rows:q.status==='Unverified legacy'?rows.map(r=>({series_id:r[0],start_s:r[1]})):[],next:q.after||(q.export&&completeExport)?null:{key:99,series_id:1,start_s:q.from+99*60}}};
    },
  };
  await click('nav button','Data');
  // Day-bounded chart, filters and exports are now opt-in. The raw all-history
  // entry is covered independently by explorer.browser.mjs.
  await until("document.querySelector('.explorer input[type=date]')!==null");
  assert.equal(await evaluate("document.querySelector('.explorer input[type=date]').value"),'');
  await evaluate("(()=>{const e=document.querySelector('.explorer input[type=date]');e.value='2026-12-29';e.dispatchEvent(new Event('input',{bubbles:true}));})()");
  await until("document.querySelectorAll('.explorer tbody tr').length===100");
  assert.deepEqual(calls.at(-1).ids,[1,2]);
  assert.deepEqual(chartCalls.at(-1),{ids:[1,2],from:calls.at(-1).from,to:calls.at(-1).to});
  assert.equal(await text('.explorer tbody tr td:nth-child(5)'),'0','zero is a recorded value');
  assert.match(await text('.explorer section:first-of-type'),/No stored observations overlap this window/);
  chartHasValues=true;
  await click('.explorer button','Refresh');
  await until(`document.querySelector('.explorer section:first-of-type svg')!==null`);
  const explorerChartWidth=()=>evaluate(`document.querySelector('.explorer section:first-of-type svg')?.getBoundingClientRect().width`);
  const explorerWide=await explorerChartWidth();
  await screen(390,844,true); await theme('light');
  await until(`document.querySelector('.explorer section:first-of-type svg')?.getBoundingClientRect().width < ${explorerWide/2}`);
  assert.ok(await evaluate(`document.querySelector('.explorer .scroll').scrollWidth>document.querySelector('.explorer .scroll').clientWidth && getComputedStyle(document.querySelector('.explorer th')).position==='sticky'`));
  await screen(1440,900); await theme('dark');
  await until(`document.querySelector('.explorer section:first-of-type svg')?.getBoundingClientRect().width >= ${explorerWide*.8}`);
  assert.ok(await evaluate(`(()=>{const svg=document.querySelector('.explorer section:first-of-type svg');const container=svg.parentElement.parentElement;return Math.abs(svg.getBoundingClientRect().width-container.clientWidth)<3;})()`), 'chart resizes to its actual container rather than the old viewport');
  await click('.explorer summary','Sources');
  await click('.explorer details[open] label','b');
  await until("document.querySelectorAll('.explorer tbody tr').length===100");
  assert.deepEqual(calls.at(-1).ids,[1]);
  await click('.explorer th button','Value');
  await until("document.querySelectorAll('.explorer tbody tr').length===100");
  assert.equal(calls.at(-1).sort,'value');
  await evaluate("document.querySelector('.explorer .scroll').scrollTop=99999");
  await until("document.querySelectorAll('.explorer tbody tr').length===101");
  assert.equal(calls.at(-1).after.key,99);
  await evaluate("(()=>{const s=document.querySelector('.explorer section select');s.value='Missing';s.dispatchEvent(new Event('change',{bubbles:true}))})()");
  await until("document.querySelector('.explorer td.missing')");
  assert.equal(calls.at(-1).after,null);
  await click('.explorer tbody button');
  await until("document.querySelector('.explorer dialog[open] pre')?.textContent.includes('null')");
  await click('.explorer dialog button','Close');

  // A truncated export is refused, rather than silently downloading a partial CSV.
  await click('.explorer button','Export CSV');
  await until("document.querySelector('.explorer [role=alert]')?.textContent.includes('complete the export')");
  assert.equal(calls.at(-1).export,true);
  assert.equal(calls.at(-1).status,'Missing');
  assert.equal('after' in calls.at(-1),false);
  // Capture the real CSV blob as the view activates its download link, without writing a file.
  completeExport=true;
  await evaluate(`(() => {
    const original = HTMLAnchorElement.prototype.click;
    HTMLAnchorElement.prototype.click = function() {
      if (!this.download) return original.call(this);
      HTMLAnchorElement.prototype.click = original;
      window.exportedCsv = {name:this.download, text:fetch(this.href).then(r=>r.text())};
    };
  })()`);
  await click('.explorer button','Export CSV');
  await until("!!window.exportedCsv");
  assert.match(await evaluate("window.exportedCsv.name"),/^physical_flow-\d{4}-\d{2}-\d{2}\.csv$/);
  const csv=await evaluate("window.exportedCsv.text");
  assert.match(csv,/^series_id,measure,area_kind,area,/);
  assert.match(csv,/,"Missing",/);
  await evaluate("(()=>{const s=document.querySelector('.explorer section select');s.value='Unverified legacy';s.dispatchEvent(new Event('change',{bubbles:true}))})()");
  await until("document.querySelector('.explorer tbody')?.textContent.includes('Unverified legacy')");
  await evaluate(`(() => {
    const original = HTMLAnchorElement.prototype.click;
    window.exportedCsv = null;
    HTMLAnchorElement.prototype.click = function() {
      if (!this.download) return original.call(this);
      HTMLAnchorElement.prototype.click = original;
      window.exportedCsv = {name:this.download, text:fetch(this.href).then(r=>r.text())};
    };
  })()`);
  await click('.explorer button','Export CSV');
  await until("!!window.exportedCsv");
  assert.match(await evaluate("window.exportedCsv.text"), /,"Unverified legacy",[^,]+,1,1/);
  await evaluate("(()=>{const s=document.querySelector('.explorer section select');s.value='Missing';s.dispatchEvent(new Event('change',{bubbles:true}))})()");
  await until("document.querySelector('.explorer td.missing')");

  // A refresh repeats the existing window; failures without JSON are not empty results.
  denyPage=denyChart=true;
  await click('.explorer button','Refresh');
  await until("[...document.querySelectorAll('.explorer [role=alert]')].some(e=>e.textContent.includes('Could not load coverage. Invented fault.'))");
  await until("[...document.querySelectorAll('.explorer [role=alert]')].some(e=>e.textContent.includes('Could not load observations. Data unavailable (403).'))");
  denyPage=denyChart=false;
  await click('.explorer button','Refresh');
  await until("document.querySelector('.explorer td.missing')");
  assert.equal(await text('.explorer [role=alert]'),null);
  await click('nav button','Links');
  await until(`document.querySelector('.explorer')===null && document.querySelector('.live-table')!==null`);

  // Capacity bars split about a common 0; each half is 100% of the measured
  // direction's own maximum (NOT a common MW scale). Use invented readings
  // exercising both canonical endpoints, reversal, measured zero, a missing
  // maximum, an incomparable trade limit and a share greater than 100%.
  answers = { ...normal, '/api/v1/live/europe': query => {
    const data = europe(query.get('zone'));
    return { body: { ...data, borders: [flow('SE3', 'SE4', 120, 200), flow('DE_LU', 'SE4', -75, 100),
      flow('SE4', 'LT', 45, 30), flow('DK2', 'SE4', 0, 100), flow('PL', 'SE4', 15, 0),
      flow('SE4', 'NO_2', 20, 100, 'ntc'), flow('SE4', 'FI', -100, 200), flow('SE4', 'GB', -0.4, 0.5)] } };
  } };
  const connectionRows = () => evaluate(`Object.fromEntries([...document.querySelectorAll('.zone-panel .connections li')].map(row => {
    const track = row.querySelector('.capacity-track'), fill = track.querySelector('i');
    const t = track.getBoundingClientRect(), f = fill?.getBoundingClientRect();
    return [row.firstElementChild.textContent.trim(), { direction:track.dataset.direction, mw:row.querySelector('.mw').textContent,
      share:row.querySelector('.share').textContent.trim(), title:row.querySelector('.share').title,
      side:f ? (f.right<=t.left+t.width/2+1 ? 'left' : f.left>=t.left+t.width/2-1 ? 'right' : 'crosses') : null,
      percent:f ? f.width/t.width*100 : 0, colour:fill && getComputedStyle(fill).backgroundColor,
      decorative:track.getAttribute('aria-hidden') === 'true' && track.tabIndex === -1 }];
  }))`);
  const expectBars = async () => {
    const rows = await connectionRows();
    assert.equal(rows['from SE3'].direction, 'import'); assert.equal(rows['from SE3'].mw, '120');
    assert.equal(rows['from SE3'].share, '60 %'); assert.equal(rows['from SE3'].side, 'left');
    assert.ok(Math.abs(rows['from SE3'].percent-30)<0.2);
    assert.equal(rows['from FI'].side,'left'); assert.ok(Math.abs(rows['from FI'].percent-25)<0.2);
    assert.equal(rows['to DE'].direction, 'export'); assert.equal(rows['to DE'].side,'right');
    assert.match(rows['to DE'].share,/75 %.*High capacity share/); assert.ok(Math.abs(rows['to DE'].percent-37.5)<0.2);
    assert.equal(rows['to LT'].side,'right'); assert.match(rows['to LT'].share,/150 %.*Near or above capacity/);
    assert.ok(Math.abs(rows['to LT'].percent-50)<0.2, 'over-limit share is printed, only visual width is capped');
    assert.equal(rows['with DK2'].direction,'zero'); assert.equal(rows['with DK2'].mw,'0');
    assert.equal(rows['with DK2'].share,'0 %'); assert.equal(rows['with DK2'].side,null);
    assert.equal(rows['from PL'].share,'–'); assert.equal(rows['from PL'].side,null);
    assert.equal(rows['to NO2'].share,'–'); assert.equal(rows['to NO2'].side,null);
    assert.match(rows['to NO2'].title,/Trading limit.*not comparable/);
    assert.equal(rows['from GB'].mw,'0.4', 'sub-MW measurement is not displayed as zero');
    assert.equal(rows['from GB'].direction,'import'); assert.equal(rows['from GB'].side,'left');
    assert.match(rows['from GB'].share,/80 %.*High capacity share/);
    assert.ok(Math.abs(rows['from GB'].percent-40)<0.2);
    assert.notEqual(rows['from SE3'].colour,rows['to DE'].colour);
    assert.ok(Object.values(rows).every(row=>row.decorative), 'readable direction/share text, decorative non-focusable bars');
    return rows;
  };
  await theme('dark'); await screen(1440,900); await open('/?zone=SE4');
  await until("document.querySelectorAll('.zone-panel .capacity-track').length===8");
  const setScale = value => click('.zone-panel .bar-choice button', {mw:'MW',observed:'Observed',capacity:'Reported'}[value]);
  const defaultBars = await connectionRows();
  assert.equal(defaultBars['from PL'].side,'left','default MW bar does not need rated capacity');
  assert.equal(defaultBars['to NO2'].side,'right','default MW bar includes noncomparable trading capacity');
  await setScale('observed');
  await until("document.querySelector('.scale-note').textContent.includes('not a capacity limit')");
  const noReference = await connectionRows();
  assert.match(noReference['with DK2'].share,/No net flow; no direction to compare/);
  assert.doesNotMatch(noReference['with DK2'].share,/No corroborated/);
  await setScale('capacity');
  await until("document.querySelector('.scale-note').textContent.includes('reported capacity in that direction')");
  const darkBars = await expectBars();
  await screen(320,800,true); await theme('light');
  await until("document.querySelector('main.live')?.dataset.theme==='light' && document.querySelector('.zone-panel')?.clientWidth<=320");
  const lightBars = await expectBars();
  assert.notEqual(lightBars['from SE3'].colour,darkBars['from SE3'].colour);
  assert.notEqual(lightBars['to DE'].colour,darkBars['to DE'].colour);
  assert.ok(await evaluate(`(()=>{const e=document.querySelector('.zone-panel'), t=e.querySelector('.capacity-track').getBoundingClientRect(),
    [i,z,o]=[...e.querySelectorAll('.capacity-legend span')].map(s=>s.getBoundingClientRect());
    return e.scrollWidth<=e.clientWidth+1 && i.right<=z.left && z.right<=o.left && Math.abs((z.left+z.right)/2-(t.left+t.right)/2)<1;})()`), 'narrow panel has no horizontal overflow and a legible aligned zero');

  const ref = (mw, source = 'entsoe') => mw == null ? null : ({ mw, source: sourceCatalog.find(row=>row.provider===source && row.series==='physical-flow')?.credit ?? credit(source, 'Invented observed peak ' + source), at: iso(quarter-HOUR), corroborated_at: iso(quarter-2*HOUR) });
  // A France-like example: some links have comparable ratings, others have
  // trading limits or no capacity. All six MUST be visible in MW mode.
  answers = { ...normal, '/api/v1/live/europe': query => {
    const data = europe(query.get('zone'));
    return { body: { ...data, borders: [
      {...flow('GB','FR',-4100,4200), observed_peak:{a_to_b:ref(2333),b_to_a:ref(4000, 'rebase-entsoe')}},
      {...flow('ES','FR',3500,0), observed_peak:{a_to_b:ref(4500),b_to_a:ref(600, 'svk')}},
      {...flow('CH','FR',-3200,0), observed_peak:{a_to_b:ref(800),b_to_a:ref(null, 'svk')}},
      {...flow('DE_LU','FR',-3100,3400), observed_peak:{a_to_b:ref(900),b_to_a:ref(4000, 'rebase-entsoe')}},
      {...flow('FR','IT_NORD',2700,5000,'ntc'), observed_peak:{a_to_b:ref(3000),b_to_a:ref(null, 'svk')}},
      {...flow('BE','FR',-2400,4600), observed_peak:{a_to_b:ref(null),b_to_a:ref(4800, 'svk')}}] } };
  } };
  await setScale('mw');
  await screen(1440,900);
  await open('/?zone=FR');
  await until("document.querySelectorAll('.zone-panel .capacity-track').length===6");
  assert.match(await text('.scale-note'), /Shared scale: ±5,000 MW/);
  const france = await connectionRows();
  assert.equal(france['from ES'].side,'left');
  assert.ok(Math.abs(france['from ES'].percent-35)<0.2);
  assert.equal(france['to CH'].side,'right');
  assert.ok(Math.abs(france['to CH'].percent-32)<0.2);
  assert.ok(Object.values(france).every(row=>row.percent>0));
  await click('.legend .scale-choice button', 'Observed');
  await until("document.querySelector('.scale-note').textContent.includes('not a capacity limit')");
  assert.equal(await evaluate("JSON.parse(localStorage.getItem('control-room.choice.flows.scale'))"), 'observed');
  const observed = await connectionRows();
  assert.match(observed['to GB'].share,/103 %.*observed peak 4,000 MW/);
  assert.doesNotMatch(observed['to GB'].share,/Near or above capacity|High capacity share/);
  assert.equal(observed['to GB'].side,'right');
  assert.ok(Math.abs(observed['to GB'].percent-50)<0.2);
  assert.match(observed['from ES'].share,/78 %.*observed peak 4,500 MW/);
  assert.match(observed['to CH'].share,/–.*No corroborated historical reference/);
  assert.equal(observed['to CH'].side,null);
  assert.ok(await evaluate("document.querySelector('.zone-panel').lastElementChild.classList.contains('source-footer') && !document.querySelector('.connection-slot .peak-sources')"));
  assert.match(await evaluate("document.querySelector('.peak-sources').innerText"), /ENTSO-E Transparency Platform \(direct and via Rebase Grid API\)/);
  assert.doesNotMatch(await evaluate("document.querySelector('.peak-sources').innerText"), /Private use; not licensed for republication/);
  assert.match(await evaluate("document.querySelector('.peak-sources').innerText"), /Source: Svenska kraftnät/); // preserve unshortened non-ENTSO-E credit
  assert.equal(await evaluate("document.querySelector('.peak-sources details').open"),false);
  await evaluate("document.querySelector('.peak-sources summary').focus()");
  await call('Input.dispatchKeyEvent',{type:'keyDown',key:'Enter',code:'Enter',windowsVirtualKeyCode:13,text:'\r'});
  await call('Input.dispatchKeyEvent',{type:'keyUp',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
  assert.equal(await evaluate("document.querySelector('.peak-sources details').open"),true);
  assert.match(await evaluate("document.querySelector('.peak-sources').innerText"), /GB.*ENTSO-E Transparency Platform, via Rebase Grid API/s);
  assert.match(await evaluate("document.querySelector('.peak-sources').innerText"), /ES.*ENTSO-E Transparency Platform. Private use; not licensed for republication/s);
  assert.ok(await evaluate("Array.from(document.querySelectorAll('.peak-sources a[target]')).every(a=>a.href.startsWith('https://') && a.rel==='noreferrer' && a.target==='_blank')"));
  // The same native disclosure is reachable at phone widths, and the central
  // link navigates without discarding the normal browser Back route.
  await screen(390,844,true);await until("window.innerWidth===390 && document.querySelector('.zone-panel').getBoundingClientRect().width<390");
  assert.ok(await evaluate("document.querySelector('.zone-panel').scrollWidth<=document.querySelector('.zone-panel').clientWidth+1"));
  async function tapPeakSummary() {
    await evaluate("document.querySelector('.peak-sources summary').scrollIntoView({block:'center'})");
    await until("(()=>{const e=document.querySelector('.peak-sources summary'),r=e.getBoundingClientRect();return e.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2));})()");
    const point=await evaluate("(()=>{const r=document.querySelector('.peak-sources summary').getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2};})()");
    await call('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[point]});
    await call('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});
  }
  await tapPeakSummary();await until("!document.querySelector('.peak-sources details').open");
  await tapPeakSummary();await until("document.querySelector('.peak-sources details').open");
  await click('.peak-sources a','All data sources');await until("document.querySelector('.sources-view')!==null && document.activeElement?.id==='sources-heading'");
  const catalogueRequests=requests.length;await new Promise(resolve=>setTimeout(resolve,250));assert.equal(requests.length,catalogueRequests,'catalogue link starts no live read');
  await evaluate('history.back()');await until("document.querySelector('.zone-panel .peak-sources')!==null");
  assert.equal(await query('zone'),'FR');await screen(1440,900);

  await setScale('mw');
  await until("document.querySelector('.scale-note').textContent.includes('Shared scale')");
  assert.equal((await connectionRows())['to CH'].side,'right');

  // The live NED logo is at the bottom of the map card, not repeated in
  // the production block. The ordinary Area production card retains it there.
  const nedLive=sourceCatalog.find(row=>row.provider==='rebase-ned' && row.series==='generation').credit;
  answers={...normal,'/api/v1/live/production':query=>({body:{...production(query.get('zone')),sources:[nedLive]}})};
  await open('/?zone=NL');
  await until(`document.querySelector('.zone-panel .source-footer img[alt="Nationaal Energie Dashboard"]')!==null`);
  assert.ok(await evaluate(`document.querySelector('.zone-panel').lastElementChild.classList.contains('source-footer') && !document.querySelector('.power-slot img[alt="Nationaal Energie Dashboard"]')`));
  await click('nav button','Areas');
  await until(`document.querySelector('section.panel .production-head')?.textContent.includes('Production now')`);
  await until(`document.querySelector('section.panel img[alt="Nationaal Energie Dashboard"]')!==null`);
  assert.ok(await evaluate(`(()=>{const card=document.querySelector('section.panel img[alt="Nationaal Energie Dashboard"]').closest('section.panel');return card.lastElementChild?.querySelector('img[alt="Nationaal Energie Dashboard"]')!==null})()`));

  // Sardinia has its own synchronous grid; even a known continental sample
  // cannot be reassigned to the island in a historical zone drawer.
  answers={...normal,'/api/v1/live/europe':q=>{
    const body=europe(q.get('zone')),at=q.get('at');
    return {body:at?{...body,at,historical_frequency:{at,areas:[{id:'CESA',sample:{at:iso(Date.parse(at)-3000),hz:49.91,source:storedCredit}}]}}:body};
  },'/api/v1/live/zone-history':q=>({body:storedFrame(q.get('zone'),q.get('at'),3)})};
  await open('/?zone=IT_SARD');
  await until("document.querySelector('.zone-panel')!==null");
  await earlier();
  await until("document.querySelector('.zone-panel .frequency-unavailable')?.getAttribute('aria-label')?.includes('unavailable for this synchronous area') && document.querySelector('.power-slot .exchange')!==null && document.querySelector('.zone-panel .connections')!==null && document.querySelector('.time-bar output').getAttribute('aria-busy')==='false'");
  assert.doesNotMatch(await text('.zone-panel .historical-frequency'),/49.91 Hz/);


  // Contextual quality cues only for explicit provider status or the flow
  // source documented as preliminary. The same fresh readings, including zero,
  // don't get decoration; no daily data or numeric readings change.
  const qualityCases = mode => ({...normal,
    '/api/v1/live/europe': q => {
      const body = europe(q.get('zone')), at = q.get('at');
      const issue = mode === 'issues';
      const zones = body.zones.map(z => z.id !== 'SE4' ? z : {
        ...z, status: issue && !at ? 'stale' : 'ok',
        price: mode === 'missing' ? null : { start: at ?? iso(quarter), end: at ? iso(Date.parse(at)+HOUR) : iso(quarter+HOUR), value: 0 },
      });
      const borders = [
        {...flow('SE3','SE4',0,4000), flow_status:issue?'stale':'ok'},
        flow('DK2','SE4',1100,1500,'nordic',issue?'energinet':'svk'),
        flow('DK_1','SE3',1700,2500,'nordic',issue?'energinet':'svk'),
      ].map(b => at ? {...b,flow:{...b.flow,at}} : b);
      return {body:{...body,at,zones,borders,series:points(0),
        ...(at && {historical_frequency:{at,areas:[{id:'NSA',sample:null}]}})}};
    },
    '/api/v1/live/frequency': () => {
      const fresh=freshFrequency();
      return {body:{...fresh,areas:fresh.areas.map(a=>a.id!=='NSA'?a:
        mode==='missing'?{...a,status:'unavailable',latest:null,samples:[]}:
        {...a,status:mode==='issues'?'stale':'ok'})}};
    },
    '/api/v1/live/zone-history':q=>({body:storedFrame(q.get('zone'),q.get('at'),3)}),
  });
  const qualityRows = () => evaluate(`Array.from(document.querySelectorAll('.zone-panel .connections li'), li=>({
    label:li.firstElementChild.textContent.trim(), mw:li.querySelector('.mw').textContent.trim(),
    cue:li.querySelector('.reading-cue')?.textContent ?? null
  }))`);
  const captureQuality = async name => {
    if(process.argv[4]) {
      await until("document.querySelector('.zone-marker')!==null");
      await new Promise(resolve=>setTimeout(resolve,300));
      await writeFile(process.argv[4].replace(/\.png$/,'')+'-quality-'+name+'.png', Buffer.from((await call('Page.captureScreenshot')).data,'base64'));
    }
  };
  await screen(1440,900); await theme('dark');
  answers=qualityCases('fresh'); await open('/?zone=SE4');
  await until("document.querySelector('.zone-panel .now')?.textContent.startsWith('0 ') && document.querySelectorAll('.zone-panel .connections .mw').length===2 && document.querySelector('.topbar .hz strong')?.textContent==='50.02 Hz'");
  assert.equal(await text('.zone-panel .now'),'0 €/MWh now');
  const normalRows = await qualityRows();
  assert.ok(normalRows.every(row=>row.cue===null));
  assert.ok(normalRows.some(row=>row.mw==='0'));
  await captureQuality('fresh-desktop');
  answers=qualityCases('issues'); await open('/?zone=SE4');
  await until("document.querySelector('.zone-panel .now')?.textContent.includes('Refresh failed') && document.querySelectorAll('.zone-panel .reading-cue').length===2 && document.querySelector('.topbar .hz small')?.textContent==='Refresh failed'");
  assert.equal(await text('.zone-panel .now'),'0 €/MWh now · Refresh failed');
  const markedRows = await qualityRows();
  assert.deepEqual(markedRows.map(row=>row.mw),normalRows.map(row=>row.mw));
  assert.equal(markedRows.find(row=>row.mw==='0').cue,'Refresh failed');
  assert.equal(markedRows.find(row=>row.mw==='1,100').cue,'Preliminary');
  await captureQuality('issues-desktop');
  // The added cues must remain subtle and fit the narrowest supported drawer.
  for(const width of [320,375,390,430]){
    await screen(width,812,true); await theme('light');
    await until(`document.querySelector('main.live')?.dataset.theme==='light' && document.querySelector('.zone-panel').clientWidth<=${width}`);
    assert.ok(await evaluate(`['.topbar','.zone-panel'].every(s=>{const e=document.querySelector(s);return e.scrollWidth<=e.clientWidth+1})`),'quality cues must fit '+width+'px');
    if(width===375) {
      await captureQuality('issues-mobile');
      if(process.argv[4]) {
        await evaluate("document.querySelector('.zone-panel .connections').scrollIntoView({block:'center'})");
        await captureQuality('issues-mobile-connections');
        await evaluate("document.querySelector('.zone-panel').scrollTop=0");
      }
    }
  }
  await screen(1440,900); await theme('dark');
  // The selected historical hour remains a historical value, not stale just
  // because the live flow's last read failed. The true preliminary source is
  // still preliminary even when selecting a past hour.
  await earlier();
  await until("document.querySelector('.zone-panel .now')?.textContent.includes('then') && document.querySelector('.zone-panel .connections .reading-cue')?.textContent==='Preliminary' && document.querySelector('.time-bar output').getAttribute('aria-busy')==='false'");
  assert.equal(await text('.zone-panel .now'),'0 €/MWh then');
  assert.deepEqual((await qualityRows()).map(row=>row.cue),['Preliminary',null]);
  await captureQuality('historical-desktop');
  await click('.time-bar button','Now');
  await until("document.querySelector('.zone-panel .now')?.textContent.includes('Refresh failed')");
  await click('.zone-panel button','×');
  await click('.map-buttons button','Nordics');
  await click('.flow-choice button','All flows');
  await until("document.querySelector('.flow-marker[data-border=DK_1-SE3]')!==null");
  await click('.flow-marker[data-border=DK_1-SE3]');
  await until("document.querySelector('.link-panel .reading')?.textContent.includes('Energinet · Preliminary')");
  assert.match(await text('.link-panel .reading'),/1,700/);
  await captureQuality('preliminary-link');
  await open('/?view=area&zone=SE4');
  await until("document.querySelector('.area-flows tbody tr')?.textContent.includes('Energinet · Preliminary')");
  assert.match(await text('.area-flows tbody tr'),/1,100.*Energinet · Preliminary/);
  assert.match(await text('.area-flows'),/0.*Svenska kraftnät\s*Last refresh failed/);
  // Missing (even if other daily prices exist) is not rendered as zero.
  answers=qualityCases('missing'); await open('/?zone=SE4');
  await until("document.querySelector('.zone-panel .now')?.textContent.includes('No current price') && document.querySelector('.topbar .hz small')?.textContent==='Unavailable'");
  assert.equal(await text('.zone-panel .now'),'— €/MWh now · No current price');
  assert.match(await text('.topbar .hz'),/— HzUnavailable/);
  await captureQuality('missing-desktop');

  assert.deepEqual(unanswered, []); assert.deepEqual(foreign, []); assert.deepEqual(exceptions, []);
  console.log('PASS: live map, flows, panel, views, partial and failed answers, theme, phone width, keyboard and mouse, no WebGL, no external requests.');
} finally { ws.close(); }
