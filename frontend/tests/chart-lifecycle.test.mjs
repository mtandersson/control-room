import assert from 'node:assert/strict';
import { test } from 'node:test';
import { watchChart } from '../src/dashboard/chart-lifecycle.ts';

test('chart resize observes its own container; cleanup disconnects and disposes once', () => {
  const before=globalThis.ResizeObserver, calls=[], container={};
  let callback;
  globalThis.ResizeObserver=class {
    constructor(fn){callback=fn;}
    observe(target){assert.equal(target,container);calls.push('observe');}
    disconnect(){calls.push('disconnect');}
  };
  try {
    const dispose=watchChart(container,{resize(){calls.push('resize');},dispose(){calls.push('dispose');}},()=>calls.push('afterResize'));
    callback(); callback(); dispose(); callback(); dispose();
    assert.deepEqual(calls,['observe','resize','afterResize','resize','afterResize','disconnect','dispose']);
  } finally {globalThis.ResizeObserver=before;}
});
