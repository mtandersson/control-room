import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

// Evaluate the actual workflow expression, not a second hand-written gate.
// These GitHub expression primitives have the same semantics in JavaScript for
// the boolean/string values here. Simulate an intentionally skipped ancestor:
// success() is false, whereas cancelled() is false and required is successful.
const yaml = readFileSync(new URL('../../.github/workflows/ci.yml', import.meta.url), 'utf8');
const publish = yaml.match(/^  publish:\n((?:^ {4}[^\n]*\n|^\n)*)/m)?.[1];
assert.ok(publish, 'publish job not found');
const expression = publish.match(/^    if: >-\n((?:^ {6}[^\n]*\n)+)/m)?.[1]?.trim().replace(/\s+/g, ' ');
assert.ok(expression, 'publish job expression not found');
function eligible(options = {}) {
  const { repository = 'mtandersson/control-room', event = 'push', ref = 'refs/heads/main',
    canceled = false, ancestorSuccess = false } = options;
  const gate = Object.hasOwn(options, 'gate') ? options.gate : 'success';
  return runInNewContext(expression, {
    github: { repository, event_name: event, ref },
    needs: { required: { result: gate } },
    cancelled: () => canceled,
    success: () => ancestorSuccess,
    startsWith: (value, prefix) => value.startsWith(prefix),
  }, { timeout: 100 });
}

test('main or version tag publishes after the required gate despite a skipped alternate lane', () => {
  assert.match(publish, /^    needs: required$/m);
  assert.match(expression, /!cancelled\(\)/);
  assert.match(expression, /needs\.required\.result == 'success'/);
  assert.doesNotMatch(expression, /\bsuccess\(\)/);
  assert.equal(eligible(), true);
  assert.equal(eligible({ ref: 'refs/tags/v1.2.3' }), true);
  assert.equal(eligible({ ancestorSuccess: true }), true);
});

test('publish fails closed on non-successful gate, cancellation, fork, PR or unrelated ref', () => {
  for (const gate of ['failure', 'cancelled', 'skipped', '', undefined]) {
    assert.equal(eligible({ gate, ancestorSuccess: true }), false);
    assert.equal(eligible({ gate, ref: 'refs/tags/v1.2.3' }), false);
  }
  assert.equal(eligible({ gate: null, ancestorSuccess: true }), false);
  assert.equal(eligible({ canceled: true, ancestorSuccess: true }), false);
  assert.equal(eligible({ canceled: true, ref: 'refs/tags/v1.2.3' }), false);
  assert.equal(eligible({ repository: 'fork/control-room', ancestorSuccess: true }), false);
  assert.equal(eligible({ event: 'pull_request', ancestorSuccess: true }), false);
  assert.equal(eligible({ event: 'pull_request_target', ancestorSuccess: true }), false);
  assert.equal(eligible({ ref: 'refs/heads/feature', ancestorSuccess: true }), false);
  assert.equal(eligible({ ref: 'refs/tags/release', ancestorSuccess: true }), false);
});

test('publication retains only the exact tested container artifact and its separate push step', () => {
  assert.match(publish, /uses: actions\/download-artifact@v8\n\s+with:\n\s+name: container\n/);
  assert.match(publish, /docker load -i image\.tar\.gz/);
  assert.match(publish, /bash scripts\/publish-container\.sh/);
  assert.match(publish, /^      group: control-room-ghcr-\$\{\{ github\.ref \}\}$/m);
  assert.doesNotMatch(publish, /browser-native|--cache-to|docker build\b/);
});
