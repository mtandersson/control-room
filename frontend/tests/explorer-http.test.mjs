import assert from 'node:assert/strict';
import { test } from 'node:test';

// Use the same on-origin client the view imports; no network or providers.
import { client } from '../src/api/generated/client.gen.ts';
import { readCatalog, readChart, readHistory, readPage } from '../src/dashboard/explorer.ts';
import { contextCapability } from '../src/dashboard/basemap-capability.ts';

const origin = 'http://127.0.0.1:8080';
client.setConfig({baseUrl:origin});

test('explorer GET and both POSTs use the same origin and send the intended JSON', async t => {
  const calls = [];
  t.mock.method(globalThis, 'fetch', async request => {
    const { pathname, origin:actualOrigin } = new URL(request.url);
    assert.equal(actualOrigin, origin);
    const body = request.method === 'POST' ? await request.json() : null;
    calls.push([request.method, pathname, body, request.headers.get('Content-Type')]);
    return Response.json(request.method === 'GET' ? [] : pathname.endsWith('/chart')
      ? { points: [], count: 0, covered: 0 } : { rows: [], next: null });
  });
  const window = { ids: [7], from: 0, to: 3600 }, signal = new AbortController().signal;
  assert.deepEqual(await readCatalog(signal), []);
  assert.deepEqual(await readChart(signal, window), { points: [], count: 0, covered: 0 });
  const page = { ...window, sort: 'value', desc: false, min: 0, after: { key: null, series_id: 7, start_s: 0 } };
  const history={ids:[7],desc:true,after:null};
  assert.deepEqual(await readHistory(signal,history),{rows:[],next:null});
  assert.deepEqual(await readPage(signal, page), { rows: [], next: null });
  assert.deepEqual(calls, [
    ['GET','/api/v1/live/data',null,null],
    ['POST','/api/v1/live/data/chart',window,'application/json'],
    ['POST','/api/v1/live/data/history',history,'application/json'],
    ['POST','/api/v1/live/data',page,'application/json'],
  ]);
});

test('explorer preserves a caller abort and does not display a non-JSON denial', async t => {
  const controller = new AbortController();
  t.mock.method(globalThis, 'fetch', request => new Promise((_resolve,reject) => {
    request.signal.throwIfAborted();
    request.signal.addEventListener('abort', () => reject(request.signal.reason), {once:true});
  }));
  const pending = readCatalog(controller.signal);
  controller.abort();
  await assert.rejects(pending, {name:'AbortError'});
  t.mock.method(globalThis, 'fetch', async () => new Response('private', {status:403}));
  await assert.rejects(readCatalog(new AbortController().signal), {message:'Data unavailable (403).'});
});

test('basemap is never cached, preserves caller abort, and only enables explicit booleans', async t => {
  const controller = new AbortController();
  let reply = Response.json({available:true,online_available:'true'});
  let received;
  t.mock.method(globalThis,'fetch',async request => {
    assert.equal(request.url, new URL('/api/v1/basemap',origin).href);
    assert.equal(request.cache,'no-store');
    received = request.signal;
    return reply;
  });
  assert.deepEqual(await contextCapability(controller.signal), {local:true,online:false});
  controller.abort(); assert.equal(received.aborted,true);
  const signal = new AbortController().signal;
  for (const bad of [Response.json(null), Response.json('invalid'), new Response(''), new Response('refused',{status:403})]) {
    reply = bad;
    assert.equal(await contextCapability(signal),null);
  }
});
