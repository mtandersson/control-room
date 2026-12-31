// The arrow editor: a page of its own that is never part of the app's build.
// Start it with `just arrows` or `npm run arrows --prefix frontend`.
import type { IncomingMessage } from 'node:http';
import { readFile, writeFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { defineConfig, type Plugin } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { formatLayout, isLayout } from './arrows.ts';

const path = (relative: string) => fileURLToPath(new URL(relative, import.meta.url));
// ARROWS_FILE is for tests, which must not write to the checkout.
const file = process.env.ARROWS_FILE ?? path('../src/dashboard/assets/flow-arrows.json');

/** The zones and borders the app knows, from the files the server compiles in. */
async function catalog() {
  const [places, europe, sweden] = await Promise.all(['places.rs', 'live/europe_catalog.json', 'live/parse.rs']
    .map(name => readFile(path(`../../src/${name}`), 'utf8')));
  const zones = [...places.matchAll(/zone!\(\s*"(\w+)",\s*"([^"]+)",\s*(-?[\d.]+),\s*(-?[\d.]+),?\s*\)/g)]
    .map(([, id, label, longitude, latitude]) => ({ id, label, longitude: Number(longitude), latitude: Number(latitude) }));
  const swedish = [...sweden.split('BORDERS: [')[1].split('];')[0].matchAll(/\("(\w+)", "(\w+)"\)/g)].map(([, a, b]) => ({ a, b }));
  const borders = [...swedish, ...(JSON.parse(europe).borders as { a: string; b: string }[]).map(({ a, b }) => ({ a, b }))];
  return { zones, borders };
}

async function body(request: IncomingMessage) {
  const chunks: Buffer[] = [];
  for await (const chunk of request) chunks.push(chunk as Buffer);
  return Buffer.concat(chunks).toString('utf8');
}

function arrowFile(): Plugin {
  return {
    name: 'arrow-file',
    // Saving must not reload the editor and lose the view.
    handleHotUpdate: context => context.file.endsWith('/flow-arrows.json') ? [] : undefined,
    configureServer(server) {
      server.middlewares.use('/api/layout', async (request, response) => {
        const send = (status: number, value: unknown) => {
          response.statusCode = status;
          response.setHeader('content-type', 'application/json');
          response.setHeader('cache-control', 'no-store');
          response.end(JSON.stringify(value));
        };
        try {
          const text = await readFile(file, 'utf8');
          if (request.method === 'GET') return send(200, { text, ...await catalog() });
          // Another site cannot send this content type without being refused by CORS.
          if (request.method !== 'PUT' || request.headers['content-type'] !== 'application/json') return send(405, { error: 'Not supported.' });
          const { base, layout } = JSON.parse(await body(request));
          if (!isLayout(layout)) return send(400, { error: 'The positions are not valid; nothing was saved.' });
          if (base !== text) return send(409, { error: 'flow-arrows.json was changed by something else. Nothing was saved. Reload to start from the new file.' });
          const next = formatLayout(layout);
          await writeFile(file, next);
          send(200, { text: next });
        } catch (error) { send(500, { error: String(error) }); }
      });
    },
  };
}

export default defineConfig({
  root: path('.'),
  // A 404 for the app's API, rather than this page.
  appType: 'mpa',
  // Not shared with the app's own dev server, which may run at the same time.
  cacheDir: path('../node_modules/.vite-arrows'),
  plugins: [svelte(), arrowFile()],
  server: { host: '127.0.0.1', port: 5174, strictPort: true, open: !process.env.ARROWS_FILE, fs: { allow: [path('..')] } },
});
