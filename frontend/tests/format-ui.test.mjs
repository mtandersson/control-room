import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

test('UI formatting checks only changed handwritten files', (t) => {
  const cwd = mkdtempSync(join(tmpdir(), 'ui-format-'));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const git = (...args) => execFileSync('git', args, { cwd });
  const put = (path, text) => {
    mkdirSync(dirname(join(cwd, path)), { recursive: true });
    writeFileSync(join(cwd, path), text);
  };
  const script = fileURLToPath(new URL('../format-ui.mjs', import.meta.url));
  const run = (mode) => spawnSync(process.execPath, [script, mode], { cwd, encoding: 'utf8' });

  git('init', '-q');
  put('src/untouched.ts', 'const untouched=1');
  put('src/changed.ts', 'const original = 1;\n');
  git('add', 'src');
  git('-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'base');
  put('src/changed.ts', 'const changed=2');
  git('add', 'src');
  put('arrow-editor/With space.svelte', '<script lang="ts">let value:number=1</script><p>{value}</p>');
  for (const dir of ['src/api/generated', 'src/vendor', 'src/dashboard/assets', 'dist']) {
    put(dir + '/invalid.ts', 'this is not TypeScript');
  }
  const check = run('--check');
  assert.equal(check.status, 1);
  assert.match(check.stderr, /src\/changed.ts/);
  assert.match(check.stderr, /With space.svelte/);
  assert.equal(run('--write').status, 0);
  assert.equal(run('--check').status, 0);
  assert.equal(readFileSync(join(cwd, 'src/untouched.ts'), 'utf8'), 'const untouched=1');
});
