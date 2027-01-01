import { execFileSync } from 'node:child_process';
import { lstatSync, readFileSync, writeFileSync } from 'node:fs';
import { format } from 'prettier';
import * as svelte from 'prettier-plugin-svelte';
import options from './.prettierrc.json' with { type: 'json' };

const [mode, base = 'HEAD'] = process.argv.slice(2);
if (!['--check', '--write'].includes(mode)) throw Error('Expected --check or --write');

function paths(...args) {
  return execFileSync('git', [...args, '-z', '--', 'src', 'arrow-editor'], { encoding: 'utf8' }).split('\0');
}

// A move out of an ignored tree must count as a new handwritten file.
const changed = new Set([
  ...paths('diff', '--relative', '--name-only', '--no-renames', '--diff-filter=AMT', base),
  ...paths('ls-files', '--others', '--exclude-standard'),
]);
const excluded = /\/(generated|vendor|third-party|assets|data|dist|node_modules)\//;
for (const file of changed) {
  if (!/\.(ts|svelte)$/.test(file) || excluded.test(file) || !lstatSync(file).isFile()) continue;
  const source = readFileSync(file, 'utf8');
  const parser = file.endsWith('.svelte') ? 'svelte' : 'typescript';
  const formatted = await format(source, { ...options, plugins: [svelte], parser, filepath: file });
  if (source === formatted) continue;
  if (mode === '--write') writeFileSync(file, formatted);
  else {
    console.error(`Format ${file} with npm run format --prefix frontend -- ${base}`);
    process.exitCode = 1;
  }
}
