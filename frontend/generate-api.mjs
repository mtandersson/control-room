import { createClient } from '@hey-api/openapi-ts';
import { readFileSync } from 'node:fs';

const [input, output] = process.argv.slice(2);
if (!input || !output) throw new Error('Usage: node frontend/generate-api.mjs <OpenAPI JSON> <output directory>');

await createClient({
  // The checked-in contract is self-contained JSON. Give the generator the
  // document itself so it cannot infer a URL or type from a filesystem path.
  input: JSON.parse(readFileSync(input, 'utf8')),
  output: { path: output, module: { extension: '.ts' } },
  // The app serves its API on the same origin. Do not infer a base URL
  // from the local specification's directory.
  plugins: ['@hey-api/typescript', { name: '@hey-api/client-fetch', baseUrl: false }, '@hey-api/sdk'],
});
