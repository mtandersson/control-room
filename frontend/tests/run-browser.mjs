// Run every standalone browser test against the built server, each with its own
// servers and a disposable Chromium profile.
// Usage: node frontend/tests/run-browser.mjs [name ...]
// CI also supports --matrix, --ci-shard <name> <proof-dir> <sha>, and
// --verify-proofs <proof-dir> <sha>.
// Needs `npm run build` and `cargo build` first. CHROMIUM_BIN picks the browser;
// BROWSER_NO_SANDBOX=1 is for isolated CI runners and sandboxes only.
import { spawn } from 'node:child_process';
import { writeSync } from 'node:fs';
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { browserSuites, browserShards, validatePartition, shardProof } from './browser-plan.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));
const server = resolve(root, process.env.CONTROL_ROOM_BIN ?? 'target/debug/control-room');
const fixture = join(root, 'tests/fixtures/synthetic-context.pmtiles');
const args = process.argv.slice(2);
const registry = browserSuites(fixture, undefined);
validatePartition(registry, browserShards);

// CI builds the matrix from the same verified registry that runs each shard.
// These metadata-only modes never start a server or touch a Chromium profile.
if (args.length === 1 && args[0] === '--matrix') {
  writeSync(1, JSON.stringify({ shard: Object.keys(browserShards) }) + '\n');
  process.exit(0);
}
if (args.length === 3 && args[0] === '--verify-proofs') {
  const [, dir, sha] = args;
  const expected = Object.keys(browserShards).map(shard => `${shard}.json`).sort();
  const files = await readdir(dir, { withFileTypes: true });
  if (files.some(file => !file.isFile()) || JSON.stringify(files.map(file => file.name).sort()) !== JSON.stringify(expected)) {
    throw new Error('Missing, duplicate or unexpected browser shard proof');
  }
  for (const shard of Object.keys(browserShards)) {
    if (await readFile(join(dir, `${shard}.json`), 'utf8') !== shardProof(sha, shard)) throw new Error(`Invalid browser shard proof: ${shard}`);
  }
  console.log(`All ${expected.length} browser shards passed for ${sha}.`);
  process.exit(0);
}
let wanted = args, proof = null;
if (args.length === 4 && args[0] === '--ci-shard') {
  const [, shard, dir, sha] = args;
  proof = { dir, file: `${shard}.json`, content: shardProof(sha, shard) };
  wanted = browserShards[shard];
}
const unknown = wanted.filter(name => !registry.some(suite => suite.name === name));
if (unknown.length) throw new Error(`Unknown test: ${unknown.join(', ')}`);
if (new Set(wanted).size !== wanted.length) throw new Error('Duplicate requested browser test');
const work = await mkdtemp(join(tmpdir(), 'control-room-browser-tests-'));

// A valid header and directory with unreadable metadata: the server accepts the
// archive, the browser cannot use it.
const broken = join(work, 'broken.pmtiles');
const bytes = await readFile(fixture);
const metadataStart = Number(bytes.readBigUInt64LE(24));
bytes.fill('x', metadataStart, metadataStart + Number(bytes.readBigUInt64LE(32)));
await writeFile(broken, bytes);
const suites = browserSuites(fixture, broken);

const running = new Set();
function start(command, args, options) {
  // Its own process group, so that stopping it also stops Chromium's children.
  const child = spawn(command, args, { detached: true, ...options });
  child.output = '';
  for (const stream of [child.stdout, child.stderr]) {
    stream?.on('data', data => { child.output = (child.output + data).slice(-8000); });
  }
  child.closed = new Promise(done => {
    child.once('error', error => { child.output += error.message; done(); });
    child.once('close', done);
  });
  running.add(child);
  return child;
}
async function stop(child) {
  try { process.kill(-child.pid, 'SIGKILL'); } catch { /* already gone */ }
  await child.closed;
  running.delete(child);
}
async function waitFor(what, child, probe) {
  for (let attempt = 0; attempt < 400; attempt++) {
    const value = await probe().catch(() => null);
    if (value) return value;
    if (child.exitCode !== null) break;
    await delay(100);
  }
  throw new Error(`${what} did not start:\n${child.output}`);
}

async function startServer(settings) {
  // Only the named settings, and an empty directory so no .env is read. No source
  // is contacted and nothing is stored: a test brings its own answers.
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith('CONTROL_ROOM_')));
  const child = start(server, [], { cwd: work, env: { ...env, ...settings, CONTROL_ROOM_OFFLINE: '1', CONTROL_ROOM_DATABASE: '', CONTROL_ROOM_BIND: '127.0.0.1:0' } });
  return waitFor('Server', child, async () => child.output.match(/: (http:\/\/127\.0\.0\.1:\d+)/)?.[1]);
}

// Open a page on the app's origin that does not run the app. Every test loads the
// app itself, and a load still in progress would show up in its request counts.
// The theme suite deliberately starts blank to exercise its explicit origin setup.
async function startBrowser(origin, blankStart = false) {
  const url = blankStart ? 'about:blank' : `${origin}/health/live`;
  const profile = await mkdtemp(join(work, 'profile-'));
  const flags = ['--headless=new', '--remote-debugging-address=127.0.0.1', '--remote-debugging-port=0',
    `--user-data-dir=${profile}`, '--no-first-run', '--no-default-browser-check', '--disable-background-networking',
    '--disable-component-update', '--disable-sync', '--disable-dev-shm-usage', '--use-gl=angle',
    '--use-angle=swiftshader', '--enable-unsafe-swiftshader',
    '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE 127.0.0.1'];
  if (process.env.BROWSER_NO_SANDBOX === '1') flags.push('--no-sandbox');
  // Chromium leaves files in TMPDIR; keep them where they get removed.
  const child = start(process.env.CHROMIUM_BIN || 'chromium', [...flags, url], { env: { ...process.env, TMPDIR: work } });
  return waitFor('Chromium', child, async () => {
    const port = (await readFile(join(profile, 'DevToolsActivePort'), 'utf8')).split('\n')[0];
    const debug = `http://127.0.0.1:${port}`;
    const targets = await (await fetch(`${debug}/json`)).json();
    return targets.some(target => target.type === 'page' && target.url.startsWith(url)) && debug;
  });
}

async function run({ name, file = name, servers, args = [], blankStart }) {
  const urls = [];
  for (const settings of servers) urls.push(await startServer(settings));
  const debug = await startBrowser(urls[0], blankStart);
  const test = start(process.execPath, [join(root, `frontend/tests/${file}.browser.mjs`), debug, ...urls, ...args]);
  let timedOut = false;
  const timer = global.setTimeout(() => { timedOut = true; stop(test); }, 180_000);
  await test.closed;
  clearTimeout(timer);
  if (timedOut || test.exitCode !== 0) throw new Error(`${timedOut ? 'Timed out after 180 s\n' : ''}${test.output}`);
  // Lines a test wants in the log even when it passes.
  return test.output.split('\n').filter(line => line.startsWith('NOTE ')).map(line => `     ${line.slice(5)}\n`).join('');
}

const failed = [];
const removeWork = () => rm(work, { recursive: true, force: true, maxRetries: 5 });
for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
  process.once(signal, async () => {
    await Promise.all([...running].map(stop));
    await removeWork();
    process.exit(1);
  });
}
try {
  for (const suite of suites.filter(suite => !wanted.length || wanted.includes(suite.name))) {
    const started = Date.now();
    try {
      const notes = await run(suite);
      console.log(`ok   ${suite.name} (${((Date.now() - started) / 1000).toFixed(1)}s)\n${notes}`.trimEnd());
    } catch (error) {
      failed.push(suite.name);
      console.log(`FAIL ${suite.name}\n${error.message}`);
    } finally {
      await Promise.all([...running].map(stop));
    }
  }
} finally {
  await removeWork();
}
if (failed.length) {
  console.log(`Failed: ${failed.join(', ')}`);
  process.exitCode = 1;
} else if (proof) {
  await mkdir(proof.dir, { recursive: true });
  // Only successful, fully finished shards can produce a passing proof file.
  await writeFile(join(proof.dir, proof.file), proof.content, { flag: 'wx' });
}
