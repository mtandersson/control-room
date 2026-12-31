import { test } from 'node:test';
import assert from 'node:assert/strict';
import { relativeTime } from '../src/dashboard/relative-time.ts';

test('relative map hours use one minus sign and omit zero units', () => {
  for (const [hours, compact, spoken] of [
    [0, 'Now', 'Now'], [1, '−1h', '1 hour ago'], [3, '−3h', '3 hours ago'],
    [23, '−23h', '23 hours ago'], [24, '−1d', '1 day ago'],
    [25, '−1d1h', '1 day 1 hour ago'], [27, '−1d3h', '1 day 3 hours ago'],
    [49, '−2d1h', '2 days 1 hour ago'], [168, '−7d', '7 days ago'], [720, '−30d', '30 days ago'], [2160, '−90d', '90 days ago'],
  ]) assert.deepEqual(relativeTime(hours), { compact, spoken });
});
