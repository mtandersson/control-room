import type { Credit, EuropeSnapshot, Frequency, FrequencySample } from '../api/generated/types.gen';
import { geometryZone } from './live-model.ts';
import { sourceCatalog, creditKey } from './source-display.ts';

// Frequency describes a synchronous grid, not a bidding zone. Explicitly
// enumerate the known supported areas: unknowns and independently operated
// island grids are not evidence of Continental European frequency.
export const GRID_AREAS = {
  NSA: {name:'Nordic grid',provider:'rebase-svk'},
  CESA: {name:'Continental grid',provider:'rebase-mavir'},
  GBSA: {name:'British grid',provider:'rebase-bmrs'},
  ISA: {name:'Irish grid',provider:'rebase-eirgrid'},
} as const;
export type GridArea=keyof typeof GRID_AREAS;
export const gridAreas=Object.keys(GRID_AREAS) as GridArea[];
export const gridName=(area:GridArea|null)=>area?GRID_AREAS[area].name:'Unsupported grid';
const NORDIC=new Set(['SE_1','SE_2','SE3','SE4','NO_1','NO_2','NO_3','NO_4','NO_5','NO2','NO5','DK2','FI']);
const CONTINENTAL=new Set(['AL','AT','BA','BE','BG','CH','CZ','DE_LU','DK_1','EE','ES','FR','GR','HR','HU','IT_CALA','IT_CNOR','IT_CSUD','IT_NORD','IT_SICI','IT_SUD','LT','LV','MD','ME','MK','NL','PL','PT','RO','RS','SI','SK','TR','UA','XK']);
export function gridArea(zone:string):GridArea|null {
  const id=geometryZone(zone);
  return NORDIC.has(id)?'NSA':CONTINENTAL.has(id)?'CESA':id==='GB'?'GBSA':id==='IE_SEM'?'ISA':null;
}

const clock=new Intl.DateTimeFormat('en-GB',{timeZone:'Europe/Stockholm',year:'numeric',month:'short',day:'numeric',hour:'2-digit',minute:'2-digit',second:'2-digit',timeZoneName:'shortOffset'});
export const formatFrequencyTime=(at:string)=>clock.format(Date.parse(at));
const valid=(sample:FrequencySample|null|undefined,at:number):sample is FrequencySample => !!sample&&Number.isFinite(Date.parse(sample.at))&&Date.parse(sample.at)<=at&&Number.isFinite(sample.hz)&&sample.hz>0;
export function historicalSample(frame:EuropeSnapshot|null,at:number,area:GridArea|null){
  if(!area||!frame?.at||Date.parse(frame.at)!==at||!frame.historical_frequency||Date.parse(frame.historical_frequency.at)!==at)return null;
  const sample=frame.historical_frequency.areas.find(a=>a.id===area)?.sample;
  return valid(sample,at)&&at-Date.parse(sample.at)<=60_000?sample:null;
}

/** Find only the exact registered credit actually returned with this answer.
 * Do not substitute a different area's source or claim unreturned metadata. */
export function frequencyCredit(frequency:Frequency|null,area:GridArea|null):Credit|null {
  if(!area||!frequency?.sources)return null;
  const expected=sourceCatalog.find(row=>row.provider===GRID_AREAS[area].provider&&row.series==='frequency')?.credit;
  if(!expected)return null;
  return frequency.sources.find(credit=>creditKey(credit)===creditKey(expected))??null;
}
export const OLD_SAMPLE_MS=120_000; // normal foreground refresh every minute
export function liveFrequency(frequency:Frequency|null,area:GridArea|null,now:number,future=false,failed=false){
  if(future)return {sample:null,status:'Future',age:null,credit:null,samples:[]};
  if(!area)return {sample:null,status:'Unsupported',age:null,credit:null,samples:[]};
  const reading=frequency?.areas.find(a=>a.id===area);
  if(!reading||reading.status==='unavailable'||reading.status==='none')return {sample:null,status:frequency||failed?'Unavailable':'Reading…',age:null,credit:null,samples:[]};
  // The collector's answer timestamp is authoritative even when the browser
  // clock differs. Never show a sample later than that answer.
  const generated=Date.parse(frequency?.generated_at??'');
  const cutoff=Number.isFinite(generated)?generated:now;
  const sample=valid(reading.latest,cutoff)?reading.latest:null;
  if(!sample)return {sample:null,status:'Unavailable',age:null,credit:null,samples:[]};
  const age=Math.max(0,Math.max(now,cutoff)-Date.parse(sample.at));
  const status=reading.status==='stale'?'Refresh failed':reading.status==='pending'?'Refreshing':age>OLD_SAMPLE_MS?'Old sample':'';
  return {sample,status,age,credit:frequencyCredit(frequency,area),samples:reading.samples.filter(s=>valid(s,cutoff)&&Date.parse(s.at)<=Date.parse(sample.at))};
}
export function frequencyAge(age:number){
  if(age<60_000)return `${Math.floor(age/1000)} s ago`;
  return `${Math.floor(age/60_000)} min ago`;
}

/** The API thins to one real sample per ten-second bucket. Preserve actual
 * timestamp spacing and split at absent buckets rather than join unknowns. */
export function frequencyTrace(samples:readonly FrequencySample[]){
  const buckets=new Map<number,FrequencySample>();
  for(const sample of samples)if(valid(sample,Infinity)){
    const bucket=Math.floor(Date.parse(sample.at)/10_000),old=buckets.get(bucket);
    if(!old||Date.parse(old.at)<=Date.parse(sample.at))buckets.set(bucket,sample);
  }
  const points=[...buckets].sort(([a],[b])=>a-b).slice(-90).map(([bucket,s])=>({bucket,at:Date.parse(s.at),hz:s.hz}));
  if(!points.length)return {segments:[],from:null,to:null,gaps:0};
  const from=points[0].at,to=points.at(-1)!.at,span=Math.max(1,to-from);
  const low=Math.min(49.9,...points.map(p=>p.hz)),high=Math.max(50.1,...points.map(p=>p.hz));
  const segments:{x:number;y:number}[][]=[];let previous=-Infinity;
  for(const p of points){
    if(p.bucket>previous+1)segments.push([]);
    segments.at(-1)!.push({x:points.length===1?30:(p.at-from)*60/span,y:19-(p.hz-low)*18/(high-low)});previous=p.bucket;
  }
  return {segments,from,to,gaps:Math.max(0,segments.length-1)};
}
