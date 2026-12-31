import assert from 'node:assert/strict';
import { test } from 'node:test';
import { flag, oneOf, recall, remember } from '../src/dashboard/remember.ts';

test('a saved choice comes back, and a bad or missing one falls back', () => {
  const kept = new Map();
  globalThis.localStorage = { getItem: key => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value) };
  assert.equal(recall('x', 'a', oneOf('a', 'b')), 'a');
  remember('x', 'b');
  assert.equal(recall('x', 'a', oneOf('a', 'b')), 'b');
  assert.equal(recall('x', false, flag), false);
  kept.set('control-room.choice.x', '{broken');
  assert.equal(recall('x', 'a', oneOf('a', 'b')), 'a');
  delete globalThis.localStorage;
  assert.equal(recall('x', 'a', oneOf('a', 'b')), 'a');
  remember('x', 'b');
});
