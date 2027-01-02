import type { NormalConfidence, UsualRange } from '../api/generated/types.gen';

/** The confidence refers to the comparison sample, never the source's
 * actual reported/estimated/provisional observation quality. Older servers
 * only returned established ranges; new metadata is additive. */
export type NormalRange = UsualRange;

export function confidenceOf(range: NormalRange, days = range.days): NormalConfidence | null {
  if (days === undefined) return range.confidence ?? 'established';
  if (!Number.isInteger(days) || days < 7 || (range.days !== undefined && range.days !== days)) return null;
  const expected = days < 30 ? 'preliminary' : 'established';
  return range.confidence === undefined || range.confidence === expected ? expected : null;
}

export const preliminary = (range: NormalRange | null | undefined) =>
  range != null && confidenceOf(range) === 'preliminary';

/** Compact honest count (the range of counts, not a pooled sample size). */
export function comparableDays(counts: (number | undefined)[]): string {
  const values = counts.filter((n): n is number => n !== undefined && Number.isInteger(n) && n >= 0);
  if (!values.length) return '';
  const low = Math.min(...values),
    high = Math.max(...values);
  return `${low === high ? low : `${low}–${high}`} comparable days`;
}
