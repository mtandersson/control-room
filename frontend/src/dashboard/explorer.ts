import { requireData } from '../api/client.ts';
import { getStoredPage, getStoredSeries, getStoredSummary } from '../api/generated/sdk.gen.ts';
import type { GetStoredPageData, GetStoredSummaryData } from '../api/generated/types.gen.ts';
import type { Observation, StoredSeries } from '../api/generated/types.gen.ts';

export const place = (s: StoredSeries) => s.to_area ? s.area + ' → ' + s.to_area : s.area;
export const status = (r: Observation) => r[3] === null ? 'Missing' : r[4] ? 'Estimated' : 'Recorded';
export const stamp = (s: number) => new Date(s*1000).toISOString().slice(0,19).replace('T',' ');
export const unique = (values: string[]) => [...new Set(values)].sort();
export const measureLabel = (name: string) => ({
  physical_flow:'Physical flows', load:'Consumption', day_ahead_price:'Day-ahead prices',
  transfer_capacity:'Transfer capacity', generation:'Generation',
}[name] ?? name.charAt(0).toUpperCase()+name.slice(1).replaceAll('_',' '));

export async function readCatalog(signal: AbortSignal) {
  return requireData(await getStoredSeries({signal}), 'Data unavailable');
}

export async function readPage(signal: AbortSignal, body: GetStoredPageData['body']) {
  return requireData(await getStoredPage({signal, body}), 'Data unavailable');
}

export async function readChart(signal: AbortSignal, body: GetStoredSummaryData['body']) {
  return requireData(await getStoredSummary({signal, body}), 'Data unavailable');
}

export function detail(s: StoredSeries, [series_id,start_s,end_s,value,estimated,written_s]: Observation) {
  return {series:s, observation:value===null ? null : {series_id,start_s,end_s,value,estimated,written_s}};
}

function cell(value: string|number|null) {
  if (typeof value !== 'string') return value ?? '';
  const safe = /^\s*[=+@-]/.test(value) ? "'"+value : value;
  return '"'+safe.replaceAll('"','""')+'"';
}

export function csv(rows: Observation[], series: Map<number,StoredSeries>) {
  return ['series_id,measure,area_kind,area,to_area,source,variant,unit,start_s,end_s,value,status,written_s',
    ...rows.map(r => {
      const s=series.get(r[0])!;
      return [s.id,s.measure,s.area_kind,s.area,s.to_area,s.source,s.variant,s.unit,r[1],r[2],r[3],status(r),r[5]].map(cell).join(',');
    })].join('\r\n');
}
