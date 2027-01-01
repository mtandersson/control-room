import { AREA_RANGES, HOUR, type AreaDays, type ChartWindow } from './area-chart.ts';
import { dayStart, iso, QUARTER } from './model.ts';

export const HISTORY_RANGES = [7, 30, 90] as const;
export type HistoryDays = typeof HISTORY_RANGES[number];
export type AreaChartState = { days: AreaDays; anchor: number|null; zoomed: ChartWindow|null };
export const defaultChart = (): AreaChartState => ({ days: 1, anchor: null, zoomed: null });
export const oldestTime = (now:number) => Math.floor(now/HOUR)*HOUR-HISTORY_RANGES.at(-1)!*24*HOUR;
export const rangeFor = (at:number|null, now:number, preferred:HistoryDays=7):HistoryDays => {
  const age = at === null ? 0 : Math.floor(now/HOUR)*HOUR-at;
  return HISTORY_RANGES.find(days => days>=preferred && age<=days*24*HOUR) ?? 90;
};

// The URL uses UTC, not the browser's locale. Date.parse accepts normalized
// invalid dates (e.g. February 30); round-trip to reject them explicitly.
export function utcInstant(value:string|null):number|null {
  if (!value || !/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.000)?Z$/.test(value)) return null;
  const at=Date.parse(value);
  return Number.isFinite(at) && iso(at)===(value.endsWith('.000Z')?value:value.slice(0,-1)+'.000Z') ? at : null;
}

export type TimeRoute = { at:number|null; mapDays:HistoryDays; chart:AreaChartState; error:string };
export const timeView = (view:string) => view==='map' || view==='area';
const timeParams = ['at','mapDays','range','chartDay','chartFrom','chartTo'] as const;
export function readTimeRoute(url:URL, view:string, now:number):TimeRoute {
  const result:TimeRoute={at:null,mapDays:7,chart:defaultChart(),error:''};
  if(!timeView(view))return result;
  const p=url.searchParams;
  if(p.has('at')){
    const at=utcInstant(p.get('at'));
    if(p.getAll('at').length!==1 || at===null)result.error='The linked time is invalid. Use an ISO 8601 UTC timestamp ending in Z.';
    else if(at<oldestTime(now))result.error='The linked time is older than the supported 90-day history.';
    else if(at>now && (view!=='area' || at>=dayStart(now,2)))result.error=view==='map'?'The map cannot show future physical readings.':'The linked delivery time is beyond the available price-chart horizon.';
    else result.at=at;
  }
  const mapDays=HISTORY_RANGES.find(days=>String(days)===p.get('mapDays'))??7;
  result.mapDays=rangeFor(result.at,now,mapDays);
  if(view==='area'){
    result.chart.days=AREA_RANGES.find(days=>String(days)===p.get('range'))??1;
    const anchor=utcInstant(p.get('chartDay'));
    if(anchor!==null && anchor>=dayStart(now,-90) && anchor<dayStart(now,2))result.chart.anchor=anchor;
    else if(result.at!==null)result.chart.anchor=dayStart(result.at);
    const from=utcInstant(p.get('chartFrom')),to=utcInstant(p.get('chartTo'));
    if(from!==null&&to!==null&&to-from>=QUARTER&&from>=oldestTime(now)&&to<=dayStart(now,2)&&to-from<=91*24*HOUR)
      result.chart.zoomed={from,to};
    // A bad graph window never replaces the selected reading. Make any
    // fallback explicit independently of the selected instant.
    if((p.has('range')&&!AREA_RANGES.some(days=>String(days)===p.get('range')))||
       (p.has('chartDay')&&(anchor===null||anchor<dayStart(now,-90)||anchor>=dayStart(now,2)))||
       ((p.has('chartFrom')||p.has('chartTo'))&&!result.chart.zoomed))
      result.error ||= 'The linked chart range is invalid or no longer available. Showing a supported chart range.';
  }
  return result;
}

/** Write only the route controls owned here; preserve map options and unknown
 * parameters. Keep exact instants, even when selected in a coarse chart. */
export function writeTimeRoute(url:URL,view:string,at:number|null,mapDays:HistoryDays,chart:AreaChartState,now:number) {
  const p=url.searchParams;
  for(const name of timeParams)p.delete(name);
  if(!timeView(view))return;
  if(at!==null)p.set('at',iso(at));
  if(mapDays!==7)p.set('mapDays',String(mapDays));
  if(view!=='area')return;
  if(chart.days!==1)p.set('range',String(chart.days));
  // Pin the displayed calendar day for a selected reading, not necessarily
  // the day containing that reading (a 30-day bar may select the first day).
  const anchor=chart.anchor??(at!==null?dayStart(now):null);
  if(anchor!==null)p.set('chartDay',iso(dayStart(anchor)));
  if(chart.zoomed){p.set('chartFrom',iso(chart.zoomed.from));p.set('chartTo',iso(chart.zoomed.to));}
}
