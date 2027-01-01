// The runner and CI matrix share one canonical list. Suites remain independently
// isolated by run-browser.mjs (ports, profiles, server and temp directories).
export function browserSuites(fixture, broken) {
  const plain = {};
  const local = { CONTROL_ROOM_BASEMAP: fixture };
  return [
    { name: 'live', servers: [plain] },
    // SSE builds its own origin; don't load the upstream health page first.
    { name: 'sse', servers: [plain], blankStart: true },
    { name: 'timeline', servers: [plain] },
    { name: 'day-prices', servers: [plain] },
    { name: 'mobile', servers: [plain] },
    { name: 'navigation', servers: [plain] },
    { name: 'area-navigation', servers: [plain] },
    { name: 'frequency', servers: [plain] },
    { name: 'zone-picker', servers: [plain] },
    { name: 'mobile-basemap', file: 'mobile', servers: [local], args: ['local-basemap'] },
    { name: 'mobile-basemap-offer', file: 'mobile', servers: [{ ...local, CONTROL_ROOM_ENABLE_OPENFREEMAP: '1' }], args: ['local-basemap-offer'] },
    { name: 'coverage', servers: [plain] },
    { name: 'explorer', servers: [plain] },
    { name: 'basemap', servers: [local, plain, { CONTROL_ROOM_BASEMAP: broken }] },
    { name: 'online-basemap', servers: [{ ...local, CONTROL_ROOM_ENABLE_OPENFREEMAP: '1' }, plain] },
    { name: 'theme', servers: [plain], blankStart: true },
  ];
}

// Balanced using the observed CI timings: live ~45-51s; remaining suites
// ~40-55s per shard. Every new suite MUST be assigned exactly once.
export const browserShards = Object.freeze({
  live: ['live'],
  interaction: ['sse', 'mobile', 'area-navigation', 'frequency'],
  basemap: ['online-basemap', 'mobile-basemap-offer', 'coverage', 'theme'],
  navigation: ['timeline', 'day-prices', 'navigation', 'mobile-basemap', 'basemap', 'zone-picker', 'explorer'],
});

export function validatePartition(suites, shards) {
  const names = suites.map(suite => suite.name);
  if (!names.length || new Set(names).size !== names.length) throw new Error('Empty or duplicate browser suite registry');
  const seen = new Set();
  for (const [shard, assigned] of Object.entries(shards)) {
    if (!/^[a-z][a-z-]*$/.test(shard) || !Array.isArray(assigned) || !assigned.length) throw new Error(`Invalid browser shard: ${shard}`);
    for (const name of assigned) {
      if (!names.includes(name)) throw new Error(`Unknown browser suite: ${name}`);
      if (seen.has(name)) throw new Error(`Duplicate browser suite: ${name}`);
      seen.add(name);
    }
  }
  const missing = names.filter(name => !seen.has(name));
  if (missing.length) throw new Error(`Unassigned browser suites: ${missing.join(', ')}`);
}

export function validateRevision(sha) {
  if (!/^[0-9a-f]{40}$/.test(sha)) throw new Error('Expected a full lowercase Git SHA');
}

export function shardProof(sha, shard) {
  validateRevision(sha);
  if (!Object.hasOwn(browserShards, shard)) throw new Error(`Unknown browser shard: ${shard}`);
  return JSON.stringify({ sha, shard, suites: browserShards[shard] }) + '\n';
}
