import type { StoredSeries } from '../api/generated/types.gen.ts';
import type { Observation } from './explorer.ts';

// The all-dates chart is a view of already loaded raw rows, not a second
// server request, unbounded history query, sample extrapolation or coverage.
export const HISTORY_PREVIEW_LIMIT = 500;
export type HistoryPreview = {
  points: Observation[];
  series: StoredSeries[];
  from: number;
  to: number;
  observed: number;
  legacy: number;
  estimated: number;
  capped: boolean;
};

export function historyPreview(rows: Observation[], selected: StoredSeries[]): HistoryPreview | null {
  // Use only compatible native units and a small set of series. The table
  // itself is never narrowed by this chart policy.
  if (!selected.length || selected.length > 8 || new Set(selected.map((s) => s.unit)).size !== 1) return null;
  const ids = new Set(selected.map((s) => s.id));
  const sample = rows.slice(0, HISTORY_PREVIEW_LIMIT).filter((row) => ids.has(row[0]) && row[3] !== null);
  if (!sample.length) return null;
  const points = sample.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  const represented = new Set(points.map((row) => row[0]));
  const legacy = points.filter((row) => row[6] === 1).length;
  return {
    points,
    series: selected.filter((s) => represented.has(s.id)),
    from: Math.min(...points.map((row) => row[1])),
    to: Math.max(...points.map((row) => row[2])),
    observed: points.length - legacy,
    legacy,
    estimated: points.filter((row) => row[6] !== 1 && row[4] === 1).length,
    capped: rows.length > HISTORY_PREVIEW_LIMIT,
  };
}

// Keep the interval edges and real holes exactly as recorded. Null breaks the
// line, so a weekend, a source outage or an unverified legacy span is never
// drawn as a continuous observation. Works for either a bounded day or preview.
export function intervalChartData(points: Observation[], id: number, from: number, to: number) {
  const data: { value: [number, number | null]; row?: Observation }[] = [];
  let last = from;
  for (const row of points) {
    if (row[0] !== id) continue;
    if (row[1] > last) data.push({ value: [last * 1000, null] });
    data.push({ value: [Math.max(from, row[1]) * 1000, row[6] ? null : row[3]], row });
    last = Math.min(to, row[2]);
    data.push({ value: [last * 1000, row[6] ? null : row[3]], row });
  }
  return data;
}
