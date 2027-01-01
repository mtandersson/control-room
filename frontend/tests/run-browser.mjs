// Run every standalone browser test against the built server, each with its own
// servers and a disposable Chromium profile.
// Usage: node frontend/tests/run-browser.mjs [name ...]
// Needs `npm run build` and `cargo build` first. CHROMIUM_BIN picks the browser;
// BROWSER_NO_SANDBOX=1 is for isolated CI runners and sandboxes only.
import { spawn } from 'node:child_process';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const server = resolve(root, process.env.CONTROL_ROOM_BIN ?? 'target/debug/control-room');
const fixture = join(root, 'tests/fixtures/synthetic-context.pmtiles');
const work = await mkdtemp(join(tmpdir(), 'control-room-browser-tests-'));

// A valid header and directory with unreadable metadata: the server accepts the
// archive, the browser cannot use it.
const broken = join(work, 'broken.pmtiles');
const bytes = await readFile(fixture);
const metadataStart = Number(bytes.readBigUInt64LE(24));
bytes.fill('x', metadataStart, metadataStart + Number(bytes.readBigUInt64LE(32)));
await writeFile(broken, bytes);

const plain = {};
const local = { CONTROL_ROOM_BASEMAP: fixture };
const suites = [
  { name: 'live', servers: [plain] },
  { name: 'sse', servers: [plain] },
  { name: 'timeline', servers: [plain] },
  { name: 'day-prices', servers: [plain] },
  { name: 'mobile', servers: [plain] },
  { name: 'navigation', servers: [plain] },
  { name: 'area-navigation', servers: [plain] },
  { name: 'mobile-basemap', file: 'mobile', servers: [local], args: ['local-basemap'] },
  { name: 'mobile-basemap-offer', file: 'mobile', servers: [{ ...local, CONTROL_ROOM_ENABLE_OPENFREEMAP: '1' }], args: ['local-basemap-offer'] },
  { name: 'coverage', servers: [plain] },
  { name: 'basemap', servers: [local, plain, { CONTROL_ROOM_BASEMAP: broken }] },
  { name: 'online-basemap', servers: [{ ...local, CONTROL_ROOM_ENABLE_OPENFREEMAP: '1' }, plain] },
  { name: 'theme', servers: [plain] },
];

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
async function startBrowser(origin) {
  const url = `${origin}/health/live`;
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

async function run({ name, file = name, servers, args = [] }) {
  const urls = [];
  for (const settings of servers) urls.push(await startServer(settings));
  const debug = await startBrowser(urls[0]);
  const test = start(process.execPath, [join(root, `frontend/tests/${file}.browser.mjs`), debug, ...urls, ...args]);
  let timedOut = false;
  const timer = global.setTimeout(() => { timedOut = true; stop(test); }, 180_000);
  await test.closed;
  clearTimeout(timer);
  if (timedOut || test.exitCode !== 0) throw new Error(`${timedOut ? 'Timed out after 180 s\n' : ''}${test.output}`);
  // Lines a test wants in the log even when it passes.
  return test.output.split('\n').filter(line => line.startsWith('NOTE ')).map(line => `     ${line.slice(5)}\n`).join('');
}

const wanted = process.argv.slice(2);
const unknown = wanted.filter(name => !suites.some(suite => suite.name === name));
if (unknown.length) throw new Error(`Unknown test: ${unknown.join(', ')}`);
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
}
