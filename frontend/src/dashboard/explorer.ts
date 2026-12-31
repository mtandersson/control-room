export type Series = {
  id: number; measure: string; area_kind: string; area: string; to_area: string;
  source: string; variant: string; unit: string;
};
export type Interval = [id: number, start: number, end: number, value: number|null, estimated: number|null, written: number|null];
export type Summary = { covered: number; count: number; points: Interval[] };
export type Cursor = { key: number|string|null; series_id: number; start_s: number };
export type Page = { rows: Interval[]; next: Cursor|null };
export const place = (s: Series) => s.to_area ? s.area + ' → ' + s.to_area : s.area;
export const status = (r: Interval) => r[3] === null ? 'Missing' : r[4] ? 'Estimated' : 'Recorded';
export const stamp = (s: number) => new Date(s*1000).toISOString().slice(0,19).replace('T',' ');
export const unique = (values: string[]) => [...new Set(values)].sort();
export const measureLabel = (name: string) => ({
  physical_flow:'Physical flows', load:'Consumption', day_ahead_price:'Day-ahead prices',
  transfer_capacity:'Transfer capacity', generation:'Generation',
}[name] ?? name.charAt(0).toUpperCase()+name.slice(1).replaceAll('_',' '));

export async function read<T>(signal: AbortSignal, body?: object, path = ''): Promise<T> {
  const response = await fetch('/api/v1/live/data'+path, {
    signal, ...(body ? {method:'POST', headers:{'Content-Type':'application/json'}, body:JSON.stringify(body)} : {})
  });
  if (!response.ok) throw new Error('Data unavailable');
  return response.json();
}

export function detail(s: Series, [series_id,start_s,end_s,value,estimated,written_s]: Interval) {
  return {series:s, observation:value===null ? null : {series_id,start_s,end_s,value,estimated,written_s}};
}

function cell(value: string|number|null) {
  if (typeof value !== 'string') return value ?? '';
  const safe = /^\s*[=+@-]/.test(value) ? "'"+value : value;
  return '"'+safe.replaceAll('"','""')+'"';
}

export function csv(rows: Interval[], series: Map<number,Series>) {
  return ['series_id,measure,area_kind,area,to_area,source,variant,unit,start_s,end_s,value,status,written_s',
    ...rows.map(r => {
      const s=series.get(r[0])!;
      return [s.id,s.measure,s.area_kind,s.area,s.to_area,s.source,s.variant,s.unit,r[1],r[2],r[3],status(r),r[5]].map(cell).join(',');
    })].join('\r\n');
}
