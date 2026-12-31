import assert from 'node:assert/strict';
import { afterEach, beforeEach, mock, test } from 'node:test';
import { BREAK_MS, SILENCE_MS, push } from '../src/dashboard/push.ts';

beforeEach(() => mock.timers.enable({ apis: ['setTimeout'] }));
afterEach(() => mock.timers.reset());
const wait = (ms, run) => { const timer = setTimeout(run, ms); return () => clearTimeout(timer); };

function page(tab) {
  const sources = [], told = []; let lost = 0;
  const connection = push(answers => told.push(answers), () => lost++, () => { const source = { close() { this.closed = true; } }; sources.push(source); return source; }, wait, tab);
  return { sources, told, connection, lost: () => lost, says: answers => sources.at(-1).onmessage({ data: JSON.stringify(answers) }), breaks: () => sources.at(-1).onerror() };
}

test('passes on what has changed, and nothing for a sign of life', () => {
  const { told, says, connection, sources } = page();
  assert.equal(connection.up(), false);
  says([]); assert.equal(connection.up(), true);
  assert.deepEqual(told, [null], 'the initial connection catches up once');
  says([]); says([]);
  says(['europe']); assert.deepEqual(told, [null, ['europe']]);
  says([]); assert.deepEqual(told, [null, ['europe']], 'later heartbeats do not refetch');
  connection.stop(); assert.ok(sources[0].closed);
});
test('a short break is not a loss, but everything is read again after it', () => {
  const { told, says, breaks, connection, sources, lost } = page();
  says([]); breaks();
  assert.ok(sources[0].closed);
  mock.timers.tick(1_000); assert.equal(sources.length, 2);
  says([]); assert.deepEqual(told, [null, null]);
  mock.timers.tick(BREAK_MS);
  assert.equal(lost(), 0); assert.equal(connection.up(), true);
  connection.stop();
});
test('a longer break is told of once, and it keeps trying ever more seldom', () => {
  const { says, breaks, connection, sources, lost, told } = page();
  says([]);
  for (let i = 0; i < 300; i++) { if (!sources.at(-1).closed) breaks(); mock.timers.tick(1_000); }
  assert.equal(lost(), 1); assert.equal(connection.up(), false);
  assert.ok(sources.length > 8 && sources.length < 18, `${sources.length}`);
  while (sources.at(-1).closed) mock.timers.tick(1_000);
  says([]); assert.equal(connection.up(), true); assert.deepEqual(told, [null, null]);
  connection.stop(); const tried = sources.length;
  mock.timers.tick(100_000); assert.equal(sources.length, tried);
});
test('a connection that has gone silent is replaced', () => {
  const { says, connection, sources } = page();
  says([]);
  mock.timers.tick(SILENCE_MS - 1); assert.equal(sources.length, 1);
  mock.timers.tick(1); mock.timers.tick(1_000); assert.equal(sources.length, 2);
  assert.ok(sources[0].closed); connection.stop();
});
test('a hidden tab gives its connection up, and reads everything when shown', () => {
  const tab = Object.assign(new EventTarget(), { hidden: true });
  const turn = hidden => { tab.hidden = hidden; tab.dispatchEvent(new Event('visibilitychange')); };
  const { told, says, connection, sources, lost } = page(tab);
  assert.equal(sources.length, 0);
  turn(false); says([]); assert.equal(connection.up(), true);
  turn(true); assert.ok(sources[0].closed);
  mock.timers.tick(SILENCE_MS + BREAK_MS);
  assert.equal(sources.length, 1); assert.equal(lost(), 1); assert.equal(connection.up(), false);
  told.length = 0;
  turn(false); assert.equal(sources.length, 2); says([]); assert.deepEqual(told, [null]);
  connection.stop(); turn(true); turn(false); assert.equal(sources.length, 2);
});


test('malformed messages do not acknowledge a healthy connection', () => {
  const { says, sources, told, connection } = page();
  for (const bad of ['not json', '{}', '["other"]', '[null]', 'null']) {
    sources.at(-1).onmessage({ data: bad });
    assert.ok(sources.at(-1).closed);
    assert.deepEqual(told, []);
    mock.timers.tick(30_000);
    assert.equal(connection.up(), false);
  }
  says(['europe']);
  assert.equal(connection.up(), true);
  assert.deepEqual(told, [null]);
  connection.stop();
});


test('closed connections cannot invalidate data, reconnect, or revive polling', () => {
  const { says, breaks, sources, told, connection } = page();
  says([]); breaks();
  const retired = sources[0];
  mock.timers.tick(1_000); says([]);
  retired.onmessage({ data: '["sweden"]' }); retired.onerror();
  assert.deepEqual(told, [null, null]); assert.equal(connection.up(), true);
  assert.equal(sources[1].closed, undefined);
  says(['sweden']); assert.deepEqual(told, [null, null, ['sweden']]);
  connection.stop();
  sources[1].onmessage({ data: '["europe"]' }); sources[1].onerror();
  mock.timers.tick(100_000);
  assert.equal(sources.length, 2); assert.equal(connection.up(), false);
  assert.deepEqual(told, [null, null, ['sweden']]);
});
