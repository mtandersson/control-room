import assert from 'node:assert/strict';
import { test } from 'node:test';
import { releaseRelayTarget } from '../../scripts/release-smoke-url.mjs';

const origin='http://127.0.0.1:12345';
test('release fixture relay permits only valid local origin-form paths',()=>{
  assert.equal(releaseRelayTarget('/api/v1/live/europe?zone=SE4',origin).href,`${origin}/api/v1/live/europe?zone=SE4`);
  assert.equal(releaseRelayTarget('/?at=2027-01-01T10%3A00%3A00Z',origin).origin,origin);
  for(const path of ['http://example.invalid/path','https://example.invalid/path','//example.invalid/path','/\\example.invalid/path','//user:password@example.invalid/path','http://127.0.0.1:12345/path','//127.0.0.1:12345/path','/a\n/path','/a#fragment','*','',null]){
    assert.equal(releaseRelayTarget(path,origin),null,String(path));
  }
  for(const base of ['https://127.0.0.1:12345','http://example.invalid','http://user:password@127.0.0.1:12345','file:///tmp/']){
    assert.equal(releaseRelayTarget('/path',base),null,base);
  }
});
