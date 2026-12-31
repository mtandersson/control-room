import assert from 'node:assert/strict';
import { afterEach, beforeEach, mock, test } from 'node:test';
import { FALLBACK_MS, after, repeat, waitOf } from '../src/dashboard/repeat.ts';

const settle = async () => { for (let i = 0; i < 5; i++) await Promise.resolve(); };
beforeEach(() => mock.timers.enable({ apis: ['setTimeout'] }));
afterEach(() => mock.timers.reset());

/** Both clocks and the timers move together, unless told otherwise. */
function clocks() {
  let wall = 1e12, steady = 0;
  return {
    wall: () => wall, steady: () => steady,
    pass(ms) { for (let left = ms; left > 0; left -= 100) { wall += 100; steady += 100; mock.timers.tick(100); } },
    sleep(ms) { wall += ms; },
    setBack(ms) { wall -= ms; },
  };
}

test('waits for the time the server gave, within reason', () => {
  assert.equal(waitOf(240_000), 240_000);
  assert.equal(waitOf(0), 1_000);
  assert.equal(waitOf(1e12), 900_000);
  for (const unknown of [undefined, null, NaN, '5']) assert.equal(waitOf(unknown), FALLBACK_MS);
});
test('runs once, when the time has come', () => {
  const time = clocks(); let runs = 0;
  after(12_000, () => runs++, time);
  time.pass(11_900); assert.equal(runs, 0);
  time.pass(100); assert.equal(runs, 1);
  time.pass(60_000); assert.equal(runs, 1);
});
test('a computer that has slept past the time reads within seconds', () => {
  const time = clocks(); let runs = 0;
  after(600_000, () => runs++, time);
  time.pass(10_000); time.sleep(3_600_000); time.pass(5_000);
  assert.equal(runs, 1);
});
test('a clock that is set back does not lengthen the wait', () => {
  const time = clocks(); let runs = 0;
  after(60_000, () => runs++, time);
  time.setBack(3_600_000); time.pass(60_000);
  assert.equal(runs, 1);
});
test('a cancelled wait never runs', () => {
  const time = clocks(); let runs = 0;
  after(1_000, () => runs++, time)();
  time.pass(10_000); assert.equal(runs, 0);
});
test('a failure is told and read again, and a replaced read is not a failure', async () => {
  const signals = [], failures = [];
  let answer = () => Promise.reject(new Error('gone'));
  const reads = repeat(signal => { signals.push(signal); return answer(); }, failure => failures.push(failure.message));
  await settle();
  assert.deepEqual(failures, ['gone']);
  answer = () => new Promise((_, fail) => signals.at(-1).addEventListener('abort', () => fail(new Error('aborted'))));
  reads.again(); reads.again(); await settle();
  assert.equal(signals.length, 3);
  assert.ok(signals[1].aborted && !signals[2].aborted);
  reads.stop(); await settle();
  assert.ok(signals[2].aborted);
  assert.deepEqual(failures, ['gone']);
});
/** `repeat` on the mocked timers, with the clocks that it looks at itself. */
function reading(answer) {
  mock.timers.reset(); mock.timers.enable({ apis: ['setTimeout', 'Date'] });
  let steady = 0, count = 0;
  const clock = mock.method(performance, 'now', () => steady);
  const reads = repeat(async () => { count++; return answer(); }, () => {});
  return {
    count: () => count,
    async pass(ms) { await settle(); for (let left = ms; left > 0; left -= 1000) { steady += 1000; mock.timers.tick(1000); await settle(); } },
    end() { reads.stop(); clock.mock.restore(); }, stop: reads.stop,
  };
}
test('each answer decides when to read next, until it is stopped', async () => {
  const waits = [20_000, 200_000, 1_000_000];
  const reads = reading(() => waits.shift());
  await reads.pass(19_000); assert.equal(reads.count(), 1);
  await reads.pass(1_000); assert.equal(reads.count(), 2);
  await reads.pass(199_000); assert.equal(reads.count(), 2);
  await reads.pass(1_000); assert.equal(reads.count(), 3);
  reads.stop();
  await reads.pass(2_000_000); assert.equal(reads.count(), 3);
  reads.end();
});
test('without an answer it reads again after a minute, or when back online', async () => {
  const listeners = new Map();
  const add = globalThis.addEventListener, remove = globalThis.removeEventListener;
  globalThis.addEventListener = (name, run) => listeners.set(name, run);
  globalThis.removeEventListener = name => listeners.delete(name);
  try {
    let up = false;
    const reads = reading(() => { if (!up) throw new Error('gone'); return 600_000; });
    await reads.pass(59_000); assert.equal(reads.count(), 1);
    await reads.pass(1_000); assert.equal(reads.count(), 2);
    up = true; listeners.get('online')(); await settle();
    assert.equal(reads.count(), 3);
    // Nothing was wrong, so nothing is asked for.
    listeners.get('online')(); await settle();
    assert.equal(reads.count(), 3);
    reads.end();
    assert.equal(listeners.size, 0);
  } finally { globalThis.addEventListener = add; globalThis.removeEventListener = remove; }
});

/** A repeated read that is told of changes while `up`. */
function told() {
  const asked = [], state = { up: true, reads: 0, asked };
  state.repeated = repeat(() => { state.reads++; return new Promise((resolve, reject) => asked.push({ resolve, reject })); }, () => {}, () => state.up);
  state.answer = async (wait = 1_000) => { asked.at(-1).resolve(wait); await settle(); };
  return state;
}
const pass = async ms => { const { now } = performance; const from = now.call(performance); performance.now = () => from + ms; mock.timers.tick(ms); await settle(); performance.now = now; };
test('while changes are told of, only they lead to a read', async () => {
  const page = told();
  await page.answer(); await pass(2_000);
  assert.equal(page.reads, 1);
  page.repeated.changed(); assert.equal(page.reads, 2);
  await page.answer(); await pass(2_000);
  // The time that has passed counts once nobody tells any more.
  page.up = false; page.repeated.lost(); assert.equal(page.reads, 3);
  await page.answer(); await pass(2_000);
  assert.equal(page.reads, 4);
  page.repeated.stop();
});
test('a change during a read is read after it, and not in place of it', async () => {
  const page = told();
  page.repeated.changed(); page.repeated.changed();
  assert.equal(page.reads, 1);
  await page.answer(); assert.equal(page.reads, 2);
  await page.answer(); assert.equal(page.reads, 2);
  page.repeated.stop();
});
test('a read from before the connection, and one that failed, use the time', async () => {
  const page = told();
  await page.answer(); page.up = false; page.repeated.changed(); page.up = true;
  await page.answer(); await pass(2_000);
  assert.equal(page.reads, 3);
  page.asked.at(-1).reject(new Error('Refused')); await settle(); await pass(FALLBACK_MS + 1_000);
  assert.equal(page.reads, 4);
  page.repeated.stop();
});
