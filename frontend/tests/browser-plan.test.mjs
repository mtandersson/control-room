import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync, rmSync, symlinkSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import { browserSuites, browserShards, validatePartition, shardProof } from './browser-plan.mjs';

const runner = fileURLToPath(new URL('./run-browser.mjs', import.meta.url));
const sha = 'a'.repeat(40);
const suites = browserSuites('fixture', 'broken');
const run = (...args) => spawnSync(process.execPath, [runner, ...args], { encoding: 'utf8' });

test('all browser suites are assigned exactly once and drive the CI matrix', () => {
  validatePartition(suites, browserShards);
  const matrix = run('--matrix');
  assert.equal(matrix.status, 0, matrix.stderr);
  assert.deepEqual(JSON.parse(matrix.stdout), { shard: Object.keys(browserShards) });
  assert.deepEqual(Object.values(browserShards).flat().sort(), suites.map(s => s.name).sort());
});

test('partition validation rejects empty, missing, duplicate and unknown suites', () => {
  assert.throws(() => validatePartition(suites, { ...browserShards, empty: [] }), /Invalid browser shard/);
  assert.throws(() => validatePartition(suites, { ...browserShards, live: ['bogus'] }), /Unknown browser suite/);
  assert.throws(() => validatePartition(suites, { ...browserShards, live: ['live', 'sse'] }), /Duplicate browser suite/);
  assert.throws(() => validatePartition([...suites, {name:'new'}], browserShards), /Unassigned browser suites/);
  assert.throws(() => validatePartition([...suites, suites[0]], browserShards), /duplicate browser suite registry/);
  assert.throws(() => shardProof(sha, '../bad'), /Unknown browser shard/);
  assert.throws(() => shardProof('wrong', 'live'), /Git SHA/);
});

test('proof verification fails closed on skipped, wrong revision, altered and extra proof files', () => {
  const dir = mkdtempSync(join(tmpdir(), 'browser-proof-unit-'));
  try {
    for (const shard of Object.keys(browserShards)) writeFileSync(join(dir, `${shard}.json`), shardProof(sha, shard));
    assert.equal(run('--verify-proofs', dir, sha).status, 0);
    assert.notEqual(run('--verify-proofs', dir, 'b'.repeat(40)).status, 0);
    rmSync(join(dir, 'live.json'));
    assert.notEqual(run('--verify-proofs', dir, sha).status, 0);
    writeFileSync(join(dir, 'live.json'), '{}');
    assert.notEqual(run('--verify-proofs', dir, sha).status, 0);
    writeFileSync(join(dir, 'live.json'), shardProof(sha, 'live'));
    writeFileSync(join(dir, 'extra.json'), shardProof(sha, 'live'));
    assert.notEqual(run('--verify-proofs', dir, sha).status, 0);
    rmSync(join(dir, 'extra.json'));
    rmSync(join(dir, 'live.json'));
    symlinkSync('basemap.json', join(dir, 'live.json'));
    assert.notEqual(run('--verify-proofs', dir, sha).status, 0);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});
