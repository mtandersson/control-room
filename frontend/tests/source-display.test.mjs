import { test } from 'node:test';
import assert from 'node:assert/strict';
import { sourceCatalog, creditKey, entsoeCredit, compactCreditName, seriesName, sourceName, scopeName, groupSourceContexts } from '../src/dashboard/source-display.ts';

test('registered catalogue keys are distinct, owner-only and contain no runtime state', () => {
  const ids = sourceCatalog.map(row => `${row.provider}|${row.series}|${row.scope}`);
  assert.equal(new Set(ids).size, ids.length);
  assert.ok(sourceCatalog.length>0);
  for (const row of sourceCatalog) {
    assert.deepEqual(Object.keys(row).sort(), ['audience','credit','eligibility','limitation','provider','scope','series']);
    assert.deepEqual(Object.keys(row.credit).sort(), ['attribution','source','terms']);
    assert.equal(row.audience,'owner-only');
    assert.ok(['reviewed','pending-review','conditional-private'].includes(row.eligibility));
    assert.equal(Boolean(row.limitation),row.eligibility!=='reviewed');
    assert.ok(sourceName(row.provider) && seriesName(row.series,row.provider) && scopeName(row.scope));
    assert.ok(row.credit.source.startsWith('https://') && row.credit.terms.startsWith('https://'));
  }
  assert.equal(seriesName('day-ahead-price','elexon'),'Market index price (not day-ahead auction)');
  assert.equal(seriesName('day-ahead-price','neso'),'Day-ahead price');
});

test('only exact ENTSO-E credits are compacted, full distinct details are retained', () => {
  const direct=sourceCatalog.find(row=>row.provider==='entsoe').credit;
  const via=sourceCatalog.find(row=>row.provider==='rebase-entsoe' && row.series==='day-ahead-price').credit;
  assert.equal(entsoeCredit(direct),'direct');
  assert.equal(entsoeCredit(via),'rebase');
  assert.equal(compactCreditName(direct),'ENTSO-E Transparency Platform');
  assert.equal(compactCreditName(via),'ENTSO-E Transparency Platform via Rebase Grid API');
  assert.notEqual(creditKey(direct),creditKey(via));
  for(const credit of [...sourceCatalog.filter(row=>!['entsoe','rebase-entsoe'].includes(row.provider)).map(row=>row.credit),{...direct,terms:'https://example.invalid/terms'},{...direct,attribution:direct.attribution+' Additional condition.'}]) {
    assert.equal(entsoeCredit(credit),null);
    assert.equal(compactCreditName(credit),credit.attribution);
  }
});


test('a card footer groups exact repeated credits without losing component context', () => {
  const credit=sourceCatalog.find(row=>row.provider==='entsoe').credit;
  const other={...credit,source:'https://example.invalid/another-series'};
  assert.deepEqual(groupSourceContexts([{credit,context:'Production'},{credit,context:'Load'},{credit,context:'Production'},{credit:other,context:'Price'}]),[
    {credit,context:'Production, Load'},{credit:other,context:'Price'},
  ]);
});
