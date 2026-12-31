import assert from 'node:assert/strict';
import { test } from 'node:test';
import { leftOut, perDay, perMonth } from '../src/dashboard/trend-model.ts';

const day = (date, mean, partial = false) => ({ date, mean, min: mean - 1, max: mean + 1, partial });

test('days without figures are stated, not filled in', () => {
  const rows = perDay([day('2026-10-24', 0), day('2026-10-26', -3)], '2026-10-26', 4);
  assert.deepEqual(rows.map(r => [r.id, r.value]), [['2026-10-23', null], ['2026-10-24', 0], ['2026-10-25', null], ['2026-10-26', -3]]);
});

test('a month is the mean of its days and marked when some are missing', () => {
  const whole = Array.from({ length: 28 }, (_, i) => day(`2026-02-${String(i + 1).padStart(2, '0')}`, i < 14 ? 10 : 20));
  const rows = perMonth([...whole, day('2026-03-01', -5)], '2026-03-10');
  assert.equal(rows.length, 13);
  assert.equal(rows[0].id, '2025-03');
  assert.deepEqual([rows[11].value, rows[11].partial, rows[11].min, rows[11].max], [15, false, 9, 21]);
  assert.deepEqual([rows[12].value, rows[12].partial], [-5, true]);
  assert.equal(rows[10].value, null);
});

test('days that lack someone are counted and say who', () => {
  const short = date => ({ ...day(date, 1), missing: 'X' });
  const days = [short('2026-02-01'), short('2026-03-01'), short('2026-03-02'), day('2026-03-03', 9)];
  assert.deepEqual(leftOut(days, '2026-03-01', '2026-03-04'), [{ who: 'X', days: 2, last: '2026-03-02' }]);
  assert.deepEqual(leftOut(days, '2026-03-03', '2026-03-04'), []);
  assert.deepEqual(perDay(days, '2026-03-03', 2).map(r => r.missing), [['X'], []]);
  assert.deepEqual(perMonth(days, '2026-03-03')[12].missing, ['X']);
});
