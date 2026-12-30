import { formatValue, iso } from './model.ts';
import type { Border, MapSnapshot, Reading } from './model.ts';
import { namedAnchors, namedPresentation, parallelLanes, sameNamedDescriptor } from './named-link-model.ts';
import type { NamedLinkGeometry, NamedProduct } from './named-link-model.ts';

export type Descriptor = { id:string; provider:string; upstream_series:string; scope:string; resolution_seconds:number; expected_delay_seconds:number; unit:string; currency:string|null; attribution:{name:string;licence:string;source_url:string}; geometry?:NamedLinkGeometry; product?:NamedProduct };
export type Point = { start:string; end:string; value_milli:number|null; status:string; quality:string|null; published_at:string|null; first_seen:string|null; source_revision:number|null; adapter_version:string|null; rights_version:string|null; delivery_age_seconds:number; documented_gap?:null|{notice_id:string;evidence_url:string;reviewed_on:string;recorded_at:string;description:string} };
export type LastKnown = {reading:Point; age_at_requested_seconds:number; stale:boolean};
export type SnapshotReading = {series:Descriptor; reading:Point; last_known:LastKnown|null};
export type HistorySnapshot = {mode:'persisted'; at:string; as_of:string; readings:SnapshotReading[]};
export type Coverage = {series:Descriptor; earliest_start:string|null; latest_end:string|null};
export type Capabilities = {mode:'persisted'; as_of:string; series:Coverage[]};
export type HistoryPage = {mode:'persisted'; series:Descriptor; as_of:string; from:string; to:string; next_from:string|null; points:Point[]};

const pilot:Record<string,{provider:string;a:string;b:string;resolution:number}> = {
  'svk-dk2-se4': {provider:'svk',a:'DK2',b:'SE4',resolution:900},
  'svk-se3-se4': {provider:'svk',a:'SE3',b:'SE4',resolution:900},
  'energinet-dk2-se4': {provider:'energinet',a:'DK2',b:'SE4',resolution:300},
};
const mapZones = [
  {id:'SE3',label:'Sweden SE3',longitude:15.6,latitude:59.0},
  {id:'SE4',label:'Sweden SE4',longitude:14.1,latitude:55.8},
  {id:'DK2',label:'Denmark DK2',longitude:12.0,latitude:55.5},
];
export const validTime = (at:unknown): at is string => typeof at==='string' && Number.isFinite(Date.parse(at));
export function borderOf(descriptor:Descriptor) {
  const key=pilot[descriptor.id];
  if(!key || descriptor.geometry!==undefined || descriptor.product!==undefined || descriptor.provider!==key.provider || descriptor.unit!=='MW' || descriptor.currency!==null || descriptor.resolution_seconds!==key.resolution || descriptor.scope!==`physical-flow|${key.a}|${key.b}|${key.resolution}s`) return null;
  return key;
}
export function historyIdentity(descriptor:Descriptor) {
  const named=namedPresentation(descriptor);
  if(named)return {...named,named:true as const};
  const key=borderOf(descriptor);
  return key?{...key,named:false as const,group:key.provider,mapA:key.a,mapB:key.b,linkId:null,linkLabel:null,product:null,measurementEnd:null,mapMeasurementEnd:null}:null;
}
export function usableCoverage(capabilities:Capabilities): Coverage[] {
  if (capabilities.mode !== 'persisted' || !validTime(capabilities.as_of) || !Array.isArray(capabilities.series)) throw new Error('Historical capability response is unavailable.');
  const supported=capabilities.series.filter(entry=>historyIdentity(entry.series)!==null);
  if(new Set(supported.map(entry=>entry.series.id)).size!==supported.length)throw new Error('Duplicate historical capability');
  return supported;
}
/** Bounds include explicit missing readings, not necessarily measured values. */
export function hasRetainedBounds(capabilities:Capabilities):boolean {
  return usableCoverage(capabilities).some(entry=>validTime(entry.earliest_start)&&validTime(entry.latest_end)&&Date.parse(entry.earliest_start)<Date.parse(entry.latest_end));
}
export function providerName(provider:string) { return provider==='svk'?'Svenska kraftnät':provider==='energinet'?'Energinet':provider==='neso'?'NESO':provider; }
export function numberValue(point:Point): number|null {
  return point.status==='available' && typeof point.value_milli==='number' && Number.isSafeInteger(point.value_milli) ? point.value_milli / 1000 : null;
}
export function formatPoint(point:Point) { return formatValue(numberValue(point)); }
export function pointReading(point:Point, descriptor:Descriptor):Reading {
  return {value:numberValue(point), unit:descriptor.unit, start:point.start, end:point.end, source:descriptor.provider, quality:point.quality??point.status};
}
/** Only points from the explicitly chosen source product are mapped. Named
 * link IDs are separate even for equal endpoint pairs and never aggregated.
 * Last-known rows, demo prices and demo flows are not substituted. */
export function historyMap(snapshot:HistorySnapshot|null, group:string, coverage:Coverage[]=[]):MapSnapshot {
  const borders:Border[]=[];
  const seenLegacy=new Set<string>();
  const selected=coverage.map(entry=>historyIdentity(entry.series)).filter(item=>item?.group===group);
  const knownNamed=selected.some(item=>item?.named)||group.startsWith('neso|');
  const anchors=new Map<string,MapSnapshot['zones'][number]>();
  if(knownNamed)for(const item of selected)if(item?.named)for(const id of [item.a,item.b]) {
    const zone=namedAnchors[id];if(zone)anchors.set(zone.id,zone);
  }
  if(snapshot?.mode==='persisted') for(const item of snapshot.readings) {
    const key=historyIdentity(item.series); if(!key || key.group!==group) continue;
    if(key.named)for(const id of [key.a,key.b]){const zone=namedAnchors[id];if(zone)anchors.set(zone.id,zone);}
    const id=key.named?item.series.id:`${key.a}-${key.b}`;
    if(!key.named){if(seenLegacy.has(id))continue;seenLegacy.add(id);}
    borders.push({id,a:key.mapA,b:key.mapB,flow:pointReading(item.reading,item.series),
      ...(key.named?{label:key.linkLabel,canonicalA:key.a,canonicalB:key.b}:{} )});
  }
  const lanes=parallelLanes(borders.filter(border=>border.label!==undefined));
  for(const border of borders)if(border.label!==undefined)border.parallelLane=lanes.get(border.id)??0;
  return {zones:knownNamed?[...anchors.values()]:mapZones,borders};
}
export function latestReported(coverage:Coverage): string|null {
  if(!validTime(coverage.latest_end)) return null;
  return iso(Date.parse(coverage.latest_end)-coverage.series.resolution_seconds*1000);
}
export function defaultCoverage(capabilities:Capabilities, requested:string|null):Coverage|null {
  const entries=usableCoverage(capabilities);
  return entries.find(entry=>entry.series.id===requested) ?? [...entries].sort((a,b)=>(Date.parse(b.latest_end??'')||0)-(Date.parse(a.latest_end??'')||0)||a.series.id.localeCompare(b.series.id))[0] ?? null;
}
export function align(at:string, seconds:number) { return iso(Math.floor(Date.parse(at)/(seconds*1000))*seconds*1000); }
export const HISTORY_EPOCH = '1970-01-01T00:00:00.000Z';
export function windowFor(at:string, seconds:number, hours:6|24):[string,string] {
  const end=Date.parse(align(at,seconds))+seconds*1000;
  // API retention bounds start at the Unix epoch; do not ask for negative
  // timestamps merely because a chart window reaches before the first instant.
  return [iso(Math.max(Date.parse(HISTORY_EPOCH),end-hours*3600000)),iso(end)];
}
export function utcInput(at:string) { return iso(Date.parse(at)).slice(0,16); }
export function inputTime(value:string):string|null {
  if(!/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/.test(value)) return null;
  const ms=Date.parse(`${value}:00Z`);
  if(!Number.isFinite(ms) || utcInput(iso(ms))!==value) return null;
  return iso(ms);
}
export function sourceLink(value:string):string|null {
  try { const url=new URL(value); return url.protocol==='https:' && !url.username && !url.password ? url.href : null; }
  catch { return null; }
}
export function ageLabel(seconds:number) {
  if(!Number.isFinite(seconds)||seconds<0) return 'Unavailable';
  if(seconds<60) return `${seconds} s`;
  if(seconds<3600) return `${Math.floor(seconds/60)} min`;
  if(seconds<86400) return `${Math.floor(seconds/3600)} h ${Math.floor(seconds%3600/60)} min`;
  return `${Math.floor(seconds/86400)} d ${Math.floor(seconds%86400/3600)} h`;
}

/** A public response may contain explicit gaps, but no invented value or
 * malformed native interval is accepted as an observation. */
export function validNativePoint(point:Point, descriptor:Descriptor):boolean {
  const step=descriptor.resolution_seconds*1000;
  if(!validTime(point.start)||!validTime(point.end)||Date.parse(point.start)%step!==0||Date.parse(point.end)-Date.parse(point.start)!==step) return false;
  return point.status==='available' ? typeof point.value_milli==='number'&&Number.isSafeInteger(point.value_milli) : point.value_milli===null;
}
export function validHistoryPage(page:HistoryPage, descriptor:Descriptor, from:string, to:string, asOf:string):boolean {
  if(page.mode!=='persisted'||page.series.id!==descriptor.id||page.series.scope!==descriptor.scope||!historyIdentity(page.series)||(namedPresentation(descriptor)&&!sameNamedDescriptor(page.series,descriptor))||Date.parse(page.as_of)!==Date.parse(asOf)||Date.parse(page.from)!==Date.parse(from)||!validTime(page.to)||!Array.isArray(page.points))return false;
  const start=Date.parse(from),end=Date.parse(page.to),limit=Date.parse(to),step=descriptor.resolution_seconds*1000;
  if(end>limit||end<=start||page.points.length!==((end-start)/step)||page.points.length>256)return false;
  if(page.next_from===null?end!==limit:Date.parse(page.next_from)!==end||end>=limit)return false;
  return page.points.every((point,i)=>validNativePoint(point,descriptor)&&Date.parse(point.start)===start+i*step);
}
export function acceptedSnapshot(snapshot:HistorySnapshot, at:string, asOf:string, coverage:Coverage[]=[]):HistorySnapshot {
  if(snapshot.mode!=='persisted'||Date.parse(snapshot.at)!==Date.parse(at)||Date.parse(snapshot.as_of)!==Date.parse(asOf)||!Array.isArray(snapshot.readings))throw new Error('Unmatched snapshot');
  const requested=Date.parse(at),seen=new Set<string>();
  for(const item of snapshot.readings){const expected=coverage.find(entry=>entry.series.id===item.series.id);if(expected&&namedPresentation(expected.series)&&!sameNamedDescriptor(item.series,expected.series))throw new Error('Unmatched named-link snapshot');}
  const readings=snapshot.readings.filter(item=>historyIdentity(item.series)!==null).map(item=>{
    if(namedPresentation(item.series)){const expected=coverage.find(entry=>entry.series.id===item.series.id);if(!expected||!sameNamedDescriptor(item.series,expected.series))throw new Error('Unmatched named-link snapshot');}
    const start=Date.parse(item.reading.start),end=Date.parse(item.reading.end);
    if(seen.has(item.series.id)||!validNativePoint(item.reading,item.series)||!(start<=requested&&requested<end))throw new Error('Invalid snapshot interval');
    seen.add(item.series.id);
    // A prior reading is separately licensed and typed; never map it as current.
    if(item.last_known&&(!validNativePoint(item.last_known.reading,item.series)||Date.parse(item.last_known.reading.end)>start))throw new Error('Invalid prior interval');
    return item;
  });
  return {...snapshot,readings};
}
