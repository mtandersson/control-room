import assert from 'node:assert/strict';
import { test } from 'node:test';
import { setTimeout as delay } from 'node:timers/promises';
import { pastFrames } from '../src/dashboard/past-frames.ts';

const HOUR = 3_600_000;
function setup(policy) {
  const requests = [], shown = [];
  const read = wanted => new Promise((done, fail) => requests.push({ ...wanted, done: () => done({ hour: wanted.at / HOUR, next_change_ms: 60_000, progress: { read: 1, total: 1 } }), fail }));
  const frames = pastFrames(read, (frame, failure) => shown.push(frame ? frame.hour : failure.message), () => 100 * HOUR, policy);
  const want = hour => frames.want({ at: hour * HOUR, zone: 'SE3' });
  return { requests, shown, frames, want };
}

test('a drag keeps one request running and ends on the last hour', async () => {
  const { requests, shown, frames, want } = setup();
  for (const hour of [50, 49, 48, 47]) want(hour);
  assert.equal(requests.length, 1);
  requests[0].done(); await delay(0);
  assert.equal(requests.length, 2);
  assert.equal(requests[1].at, 47 * HOUR);
  requests[1].done(); await delay(0);
  assert.deepEqual(shown, [50, 47]);
  frames.stop();
});
test('a kept hour shows at once and a late answer does not replace it', async () => {
  const { requests, shown, frames, want } = setup();
  want(50); requests[0].done(); await delay(0);
  // The neighbours are read ahead.
  assert.equal(requests[1].at, 49 * HOUR);
  requests[1].done(); await delay(0);
  want(30); want(49);
  assert.deepEqual(shown, [50, 49]);
  requests.at(-1).done(); await delay(0);
  assert.deepEqual(shown.slice(0, 2), [50, 49]);
  assert.ok(!shown.includes(30));
  frames.stop();
});
test('a failed re-read leaves a kept hour on the map', async () => {
  const { requests, shown, frames, want } = setup();
  want(50); requests[0].done(); await delay(0);
  requests[1].done(); await delay(0);
  want(49); requests.at(-1).done(); await delay(0);
  want(50); requests.at(-1).fail(new Error('gone')); await delay(0);
  assert.ok(!shown.includes('gone'));
  frames.stop();
});
test('a failed hour is reported', async () => {
  const { requests, shown, frames, want } = setup();
  want(50); requests[0].fail(new Error('gone')); await delay(0);
  assert.deepEqual(shown, ['gone']);
  frames.stop();
});

test('deep stored-only frames do not prefetch neighbors, while recent frames still do', async () => {
  const { requests, frames, want } = setup({near: w => w.at >= 90 * HOUR, wait: (_, delay) => delay});
  want(20); requests[0].done(); await delay(0);
  assert.equal(requests.length, 1);
  want(90); requests[1].done(); await delay(0);
  assert.equal(requests[2].at, 91 * HOUR, 'prefetch never crosses into deep range');
  frames.stop();
});
