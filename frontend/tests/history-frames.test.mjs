import assert from 'node:assert/strict';
import { test } from 'node:test';
import { setTimeout as delay } from 'node:timers/promises';
import { historyFrames } from '../src/dashboard/history-frames.ts';

function setup(max = 24, ttl = 60_000) {
  const calls = [], shown = []; let clock = 0;
  const read = (key,signal) => new Promise((resolve,reject) => calls.push({key,signal,resolve,reject}));
  const frames = historyFrames(read,(state,key)=>shown.push({state,key}),()=>clock,max,ttl);
  const want = (at,zone='SE3') => frames.want({at,zone});
  const done = async i => {calls[i].resolve(calls[i].key);await delay(0);};
  return {calls,shown,frames,want,done,time:ms=>clock=ms};
}

test('drag coalesces one in-flight request and never publishes another chosen hour', async () => {
  const {calls,shown,frames,want,done} = setup();
  want(4); want(3); want(2,'FI'); want(1,'DE_LU');
  assert.equal(calls.length,1);
  await done(0);
  assert.equal(calls.length,2);
  assert.deepEqual(calls[1].key,{at:1,zone:'DE_LU'});
  assert.equal(shown.filter(s=>s.state.frame).length,0);
  await done(1);
  assert.deepEqual(shown.at(-1),{key:{at:1,zone:'DE_LU'},state:{frame:{at:1,zone:'DE_LU'},pending:false,error:null}});
  // The earlier completed answer was cached by its exact zone/time, not
  // shown until that frame really became the user's selection.
  want(4);
  assert.equal(calls.length,2);
  assert.equal(shown.at(-1).state.frame.at,4);
  frames.close();
});

test('same instant in another zone is distinct; same in-flight query coalesces', async () => {
  const {calls,shown,frames,want,done} = setup();
  want(4); want(4); want(4,'FI'); want(4,'FI');
  assert.equal(calls.length,1);
  await done(0);
  assert.deepEqual(calls[1].key,{at:4,zone:'FI'});
  await done(1);
  assert.equal(shown.at(-1).state.frame.zone,'FI');
  want(4,'SE3'); assert.equal(shown.at(-1).state.frame.zone,'SE3');
  frames.close();
});

test('cache is bounded, expires, and an error can be retried', async () => {
  const {calls,shown,frames,want,done,time} = setup(2,100);
  want(1); await done(0); want(2); await done(1); want(3); await done(2);
  want(1); assert.equal(calls.length,4); // least recently used was evicted
  calls[3].reject(new Error('store unavailable')); await delay(0);
  assert.equal(shown.at(-1).state.error.message,'store unavailable');
  frames.refresh(); assert.equal(calls.length,5); await done(4);
  time(101); want(1); assert.equal(calls.length,6);
  frames.close();
  assert.equal(calls[5].signal.aborted,true);
  const count=shown.length; await done(5); assert.equal(shown.length,count);
});

test('forced refresh while the same frame is held discards the old result and reads once more', async () => {
  const {calls,shown,frames,want} = setup();
  const key={at:4,zone:'SE3'};
  want(4); frames.want(key,true); frames.refresh(); want(4);
  assert.equal(calls.length,1,'no parallel request');
  calls[0].resolve({days:6}); await delay(0);
  assert.equal(calls.length,2,'one forced successor, not one per repeated request');
  assert.deepEqual(calls[1].key,key);
  assert.ok(shown.every(s=>s.state.frame===null),'old-cutoff frame not shown');
  calls[1].resolve({days:7}); await delay(0);
  assert.deepEqual(shown.at(-1),{key,state:{frame:{days:7},pending:false,error:null}});
  want(4);
  assert.equal(calls.length,2,'only the successor may populate the cache');
  assert.equal(shown.at(-1).state.frame.days,7);
  frames.close();
});

test('forcing refresh then choosing another frame discards completion without caching or publishing stale data', async () => {
  const {calls,shown,frames,want,done} = setup();
  want(4); frames.refresh(); want(2,'FI');
  calls[0].reject(new Error('old cutoff failed')); await delay(0);
  assert.equal(calls.length,2);
  assert.deepEqual(calls[1].key,{at:2,zone:'FI'});
  assert.ok(shown.every(s=>s.state.error===null),'discarded old errors are not displayed');
  await done(1); want(4);
  assert.equal(calls.length,3,'invalidated prior result cannot answer a later selection');
  await done(2); frames.close();
});
