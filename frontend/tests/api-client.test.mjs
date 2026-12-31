import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';
import { client } from '../src/api/generated/client.gen.ts';
import { getEurope, getProduction, getZones } from '../src/api/generated/sdk.gen.ts';
import { ApiFailure, dashboardData, reasonOf } from '../src/api/client.ts';

const originalFetch = globalThis.fetch;
const defaultBaseUrl = client.getConfig().baseUrl;
const useNodeOrigin = () => client.setConfig({ baseUrl: 'https://control-room.test' });
afterEach(() => { globalThis.fetch = originalFetch; client.setConfig({ baseUrl: defaultBaseUrl }); });
const freshSignal = () => new AbortController().signal;

test('the production client builds API paths from the current origin', () => {
  // Unlike Node's Request, a browser accepts an origin-relative URL.
  // This checks the actual generated SDK default before adding a Node origin.
  assert.equal(client.buildUrl({ url: '/api/v1/zones' }), '/api/v1/zones');
  assert.equal(client.buildUrl({ url: '/api/v1/live/europe' }), '/api/v1/live/europe');
});

test('generated GET encodes query values and infers the expected JSON data', async () => {
  useNodeOrigin();
  globalThis.fetch = async request => {
    const url = new URL(request.url);
    assert.equal(url.origin, 'https://control-room.test');
    assert.equal(url.pathname, '/api/v1/live/production');
    assert.equal(url.searchParams.get('zone'), 'SE4');
    assert.equal(url.searchParams.get('timeline'), 'true');
    assert.equal(request.method, 'GET');
    assert.equal(request.signal.aborted, false);
    return Response.json({ generated: 0, missing: null });
  };
  assert.deepEqual(await dashboardData(freshSignal(), signal => getProduction({ query: { zone: 'SE4', timeline: true }, signal })), { generated: 0, missing: null });
});
test('empty arrays are successful; bad JSON and empty objects are not', async () => {
  useNodeOrigin();
  globalThis.fetch = async () => Response.json([]);
  assert.deepEqual(await dashboardData(freshSignal(), signal => getZones({ signal })), []);
  globalThis.fetch = async () => new Response('bad json');
  await assert.rejects(dashboardData(freshSignal(), signal => getEurope({ signal })), SyntaxError);
  globalThis.fetch = async () => new Response('');
  await assert.rejects(dashboardData(freshSignal(), signal => getEurope({ signal })), /Data unavailable \(200\)/);
});
test('an error from the server keeps its status and code, and its message is shown', async () => {
  useNodeOrigin();
  const message = 'There are no such figures for this zone.';
  globalThis.fetch = async () => Response.json({ code: 'unknown_zone', message }, { status: 404 });
  const failure = await dashboardData(freshSignal(), signal => getProduction({ query: { zone: 'X' }, signal })).catch(failure => failure);
  assert.ok(failure instanceof ApiFailure);
  assert.deepEqual([failure.status, failure.code, reasonOf(failure)], [404, 'unknown_zone', message]);
  // A proxy in front of the server has errors of its own.
  for (const body of ['', '<h1>Bad gateway</h1>', '{"message":"no code"}', 'null']) {
    globalThis.fetch = async () => new Response(body, { status: 502 });
    const failure = await dashboardData(freshSignal(), signal => getZones({ signal })).catch(failure => failure);
    assert.deepEqual([failure.status, failure.code, reasonOf(failure)], [502, null, 'Data unavailable (502).']);
  }
});
test('a failure without an answer is explained too', async () => {
  useNodeOrigin();
  const reason = async fetch => {
    globalThis.fetch = fetch;
    return reasonOf(await dashboardData(freshSignal(), signal => getZones({ signal })).catch(failure => failure));
  };
  assert.equal(await reason(async () => { throw new TypeError('Failed to fetch'); }), 'The server cannot be reached.');
  assert.equal(await reason(async () => { throw new DOMException('Timed out', 'TimeoutError'); }), 'The server did not answer in time.');
  assert.equal(await reason(async () => new Response('bad json')), 'The server gave an answer that cannot be read.');
  assert.equal(reasonOf(new TypeError('x is undefined')), 'x is undefined', 'a fault in the page is not blamed on the network');
  assert.equal(reasonOf(undefined), 'Data unavailable.');
});
test('plain text HTTP errors, abort and timeout remain distinct', async () => {
  useNodeOrigin();
  globalThis.fetch = async () => new Response('Forbidden', { status: 403 });
  await assert.rejects(dashboardData(freshSignal(), signal => getEurope({ signal })), /Data unavailable \(403\)/);
  globalThis.fetch = async request => { request.signal.throwIfAborted(); throw new Error('unexpected'); };
  const controller = new AbortController();
  controller.abort();
  await assert.rejects(dashboardData(controller.signal, signal => getEurope({ signal })), { name: 'AbortError' });
  globalThis.fetch = async () => { throw new DOMException('Timed out', 'TimeoutError'); };
  await assert.rejects(dashboardData(freshSignal(), signal => getEurope({ signal })), { name: 'TimeoutError' });
});

test('history can request a longer timeout without changing the dashboard default', async t => {
  useNodeOrigin();
  const lengths = [];
  t.mock.method(AbortSignal, 'timeout', milliseconds => {
    lengths.push(milliseconds);
    return freshSignal();
  });
  globalThis.fetch = async () => Response.json([]);
  await dashboardData(freshSignal(), signal => getZones({ signal }));
  await dashboardData(freshSignal(), signal => getZones({ signal }), 180);
  assert.deepEqual(lengths, [60_000, 180_000]);
});
