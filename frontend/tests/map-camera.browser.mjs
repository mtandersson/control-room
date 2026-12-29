// Optional real-browser regression test.
// Start the app and an isolated Chromium with remote debugging enabled on loopback.
// Usage: node frontend/tests/map-camera.browser.mjs http://127.0.0.1:9222 http://127.0.0.1:8080
import assert from 'node:assert/strict';

const debugUrl = new URL(process.argv[2] ?? 'http://127.0.0.1:9222');
const appUrl = new URL(process.argv[3] ?? 'http://127.0.0.1:8080');
for (const url of [debugUrl, appUrl]) assert.equal(url.hostname, '127.0.0.1', 'Use an isolated local test browser and synthetic server.');
const targets = await (await fetch(new URL('/json', debugUrl))).json();
const target = targets.find(item => item.type === 'page' && new URL(item.url).origin === appUrl.origin);
assert.ok(target, 'Open the local synthetic dashboard in the isolated Chromium first.');
const socket = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((resolve, reject) => {
  socket.addEventListener('open', resolve, { once: true });
  socket.addEventListener('error', reject, { once: true });
});
let nextId = 0;
const pending = new Map();
socket.addEventListener('message', event => {
  const message = JSON.parse(event.data);
  if (message.id) {
    pending.get(message.id)?.(message);
    pending.delete(message.id);
  }
});
async function call(method, params = {}) {
  const id = ++nextId;
  const response = new Promise(resolve => pending.set(id, resolve));
  socket.send(JSON.stringify({ id, method, params }));
  const reply = await response;
  if (reply.error) throw new Error(JSON.stringify(reply.error));
  return reply.result;
}
async function evaluate(expression) {
  const response = await call('Runtime.evaluate', { expression, returnByValue: true });
  if (response.exceptionDetails) throw new Error(JSON.stringify(response.exceptionDetails));
  return response.result.value;
}
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
async function until(expression) {
  for (let attempt = 0; attempt < 80; attempt++) {
    if (await evaluate(expression)) return;
    await delay(150);
  }
  throw new Error('Timed out waiting for map: ' + expression);
}
async function positions() {
  return evaluate(`Array.from(document.querySelectorAll('.zone-marker')).map(marker => {
    const r=marker.getBoundingClientRect();return [marker.dataset.zone,r.x,r.y];
  })`);
}
async function key(key, code, modifiers) {
  await call('Input.dispatchKeyEvent', { type: 'rawKeyDown', key, code: key, windowsVirtualKeyCode: code, nativeVirtualKeyCode: code, modifiers });
  await call('Input.dispatchKeyEvent', { type: 'keyUp', key, code: key, windowsVirtualKeyCode: code, nativeVirtualKeyCode: code, modifiers });
  await delay(500);
}
try {
  await call('Page.enable');
  await call('Emulation.setDeviceMetricsOverride', { width: 1440, height: 1000, deviceScaleFactor: 1, mobile: false });
  await call('Page.navigate', { url: appUrl.href });
  await until(`document.querySelector('[data-zone=SE4]') !== null`);
  // Whole-Europe fit may be constrained by geographic maxBounds. Test panning
  // inside the closer Nordic view where ordinary pan has room to move.
  await evaluate(`[...document.querySelectorAll('.map-buttons button')].find(button=>button.textContent==='Nordics').click()`);
  await delay(500);
  await evaluate(`document.querySelector('.map canvas').focus({preventScroll:true})`);
  const northUp = await positions();
  const arrowTransform = await evaluate(`(()=>{const arrow=[...document.querySelectorAll('.flow-arrow')].find(item=>item.textContent==='➤');return arrow?getComputedStyle(arrow).transform:null;})()`);
  if(arrowTransform!==null) assert.notEqual(arrowTransform, 'none', 'A directional nonzero legacy flow arrow is present');
  // Shift+arrow must not change bearing or pitch: marker positions and arrow direction are fixed.
  for (const [arrow, code] of [['ArrowRight', 39], ['ArrowUp', 38], ['ArrowLeft', 37], ['ArrowDown', 40]]) {
    await key(arrow, code, 8);
    const current = await positions();
    assert.ok(current.length===northUp.length&&current.every(p=>{const before=northUp.find(item=>item[0]===p[0]);return before&&Math.abs(p[1]-before[1])<1&&Math.abs(p[2]-before[2])<1;}), `${arrow} must not rotate or pitch the map`);
    assert.equal(await evaluate(`(()=>{const arrow=[...document.querySelectorAll('.flow-arrow')].find(item=>item.textContent==='➤');return arrow?getComputedStyle(arrow).transform:null;})()`), arrowTransform);
  }
  await key('ArrowRight',39,0);
  const panned = await positions();
  assert.ok(panned.some(p=>{const before=northUp.find(item=>item[0]===p[0]);return before&&Math.abs(p[1]-before[1])>5;}), 'Regular ArrowRight still pans the map');
  console.log('PASS: north-up keyboard orientation and accessible keyboard panning.');
} finally { socket.close(); }
