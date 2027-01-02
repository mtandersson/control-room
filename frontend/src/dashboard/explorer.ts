import { requireData } from '../api/client.ts';
import {
  getStoredHistory,
  getStoredPage,
  getStoredSeries,
  getStoredSummary,
} from '../api/generated/sdk.gen.ts';
import type {
  GetStoredHistoryData,
  GetStoredPageData,
  GetStoredSummaryData,
} from '../api/generated/types.gen.ts';
import type { Observation as WireObservation, StoredSeries, LegacyRow } from '../api/generated/types.gen.ts';

export type Observation = [...WireObservation, number | null];
const withProvenance = (rows: WireObservation[], legacy: LegacyRow[] | null | undefined): Observation[] => {
  const keys = new Set((legacy ?? []).map((r) => r.series_id + ':' + r.start_s));
  return rows.map((r) => [...r, r[3] === null ? null : keys.has(r[0] + ':' + r[1]) ? 1 : 0]);
};

export const place = (s: StoredSeries) => (s.to_area ? s.area + ' → ' + s.to_area : s.area);
export const status = (r: Observation) =>
  r[3] === null ? 'Missing' : r[6] ? 'Unverified legacy' : r[4] ? 'Estimated' : 'Recorded';
export const stamp = (s: number) => new Date(s * 1000).toISOString().slice(0, 19).replace('T', ' ');
export const unique = (values: string[]) => [...new Set(values)].sort();
export const measureLabel = (name: string) =>
  ({
    physical_flow: 'Physical flows',
    load: 'Consumption',
    day_ahead_price: 'Day-ahead prices',
    transfer_capacity: 'Transfer capacity',
    generation: 'Generation',
  })[name] ?? name.charAt(0).toUpperCase() + name.slice(1).replaceAll('_', ' ');

export async function readCatalog(signal: AbortSignal) {
  return requireData(await getStoredSeries({ signal }));
}

export async function readPage(signal: AbortSignal, body: GetStoredPageData['body']) {
  const data = requireData(await getStoredPage({ signal, body }));
  return { ...data, rows: withProvenance(data.rows, data.legacy_rows) };
}

export async function readHistory(signal: AbortSignal, body: GetStoredHistoryData['body']) {
  const data = requireData(await getStoredHistory({ signal, body }));
  return { ...data, rows: withProvenance(data.rows, data.legacy_rows) };
}

export async function readChart(signal: AbortSignal, body: GetStoredSummaryData['body']) {
  const data = requireData(await getStoredSummary({ signal, body }));
  return { ...data, points: withProvenance(data.points, data.legacy_rows) };
}

export function detail(
  s: StoredSeries,
  [series_id, start_s, end_s, value, estimated, written_s, grid_interval_unverified]: Observation,
) {
  return {
    series: s,
    observation:
      value === null
        ? null
        : { series_id, start_s, end_s, value, estimated, written_s, grid_interval_unverified },
  };
}

function cell(value: string | number | null) {
  if (typeof value !== 'string') return value ?? '';
  const safe = /^\s*[=+@-]/.test(value) ? "'" + value : value;
  return '"' + safe.replaceAll('"', '""') + '"';
}

export function csv(rows: Observation[], series: Map<number, StoredSeries>) {
  return [
    'series_id,measure,area_kind,area,to_area,source,variant,unit,start_s,end_s,value,status,written_s,estimated,grid_interval_unverified',
    ...rows.map((r) => {
      const s = series.get(r[0])!;
      return [
        s.id,
        s.measure,
        s.area_kind,
        s.area,
        s.to_area,
        s.source,
        s.variant,
        s.unit,
        r[1],
        r[2],
        r[3],
        status(r),
        r[5],
        r[4],
        r[6],
      ]
        .map(cell)
        .join(',');
    }),
  ].join('\r\n');
}
