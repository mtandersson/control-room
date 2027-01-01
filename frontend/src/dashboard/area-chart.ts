import { dayStart, iso, QUARTER, type Reading } from './model.ts';

export const AREA_RANGES = [1, 7, 30, 90] as const;
export type AreaDays = typeof AREA_RANGES[number];
export type ChartWindow = { from: number; to: number };
export const HOUR = 3_600_000;

/** A local-calendar window including the selected day. DST days are not 24h. */
export function calendarWindow(anchor: number, days: AreaDays): ChartWindow {
  return { from: dayStart(anchor, 1-days), to: dayStart(anchor, 1) };
}

/** Round outward only to the actual quarter-hour grid, inside the displayed
 * window. A drag changes the view, not the selected observation. */
export function brushedWindow(window: ChartWindow, a:number, b:number): ChartWindow|null {
  if (!Number.isFinite(a) || !Number.isFinite(b)) return null;
  const from = Math.max(window.from, Math.floor(Math.min(a,b) / QUARTER) * QUARTER);
  const to = Math.min(window.to, Math.ceil(Math.max(a,b) / QUARTER) * QUARTER);
  return to - from >= QUARTER && (from > window.from || to < window.to) ? { from,to } : null;
}

/** A live price is only a selection if it covers the selected time. */
export function readingAt<T extends Pick<Reading,'start'|'end'>>(readings: readonly T[], at:number): T|undefined {
  return readings.find(row => Date.parse(row.start) <= at && at < Date.parse(row.end));
}

export const windowKey = (zone:string, {from,to}:ChartWindow) => `${zone}|${iso(from)}|${iso(to)}`;

/** A live cached series uses the same explicit gaps/sample metadata as the
 * stored chart. Native delivery boundaries remain uncut for attribution. */
export function livePricePoints(readings: readonly Reading[], window: ChartWindow) {
  const points: import('../api/generated/types.gen').PriceChartPoint[]=[];
  let covered=window.from;
  const gap=(to:number)=>{if(to>covered) points.push({start:iso(covered),end:iso(to),value:null,source:null,partial:true,covered_seconds:0,sample_at:null});};
  for(const r of [...readings].sort((a,b)=>Date.parse(a.start)-Date.parse(b.start))) {
    const start=Date.parse(r.start),end=Date.parse(r.end);
    if(!Number.isFinite(start)||!Number.isFinite(end)||end<=start||end<=window.from||start>=window.to||r.value===null||!Number.isFinite(r.value)) continue;
    const insideStart=Math.max(start,window.from),insideEnd=Math.min(end,window.to);
    gap(insideStart);
    points.push({start:r.start,end:r.end,value:r.value,source:r.source||null,partial:false,
      covered_seconds:Math.round((insideEnd-insideStart)/1000),sample_at:iso(insideStart)});
    covered=Math.max(covered,insideEnd);
  }
  gap(window.to);
  return points;
}
