import type { StoredSeries, StoredSort } from '../api/generated/types.gen.ts';
import { place, stamp, unique, measureLabel } from './explorer.ts';

export type ExplorerSortKey = StoredSort;

// Only these controls survive a view transition. Catalogues, observations,
// cursor, export state and in-flight requests stay in the mounted DataView.
export type ExplorerFilters = {
  initialized: boolean;
  measure: string;
  unit: string;
  day: string;
  areas: string[];
  sources: string[];
  variants: string[];
  low?: number;
  high?: number;
  start: string;
  end: string;
  search: string;
  quality: string;
  sort: ExplorerSortKey;
  desc: boolean;
};

export function defaultExplorerFilters(now = Date.now()): ExplorerFilters {
  return {
    initialized:false, measure:'physical_flow', unit:'MW', day:stamp(now/1000).slice(0,10),
    areas:[], sources:[], variants:[], low:undefined, high:undefined,
    start:'', end:'', search:'', quality:'', sort:'start', desc:true,
  };
}

function preferredMeasure(catalog: StoredSeries[]) {
  const measures=unique(catalog.map(s=>s.measure));
  return measures.includes('physical_flow')?'physical_flow':measures[0];
}

export function chooseExplorerSeries(filters: ExplorerFilters, catalog: StoredSeries[], measure: string, requestedUnit?: string): ExplorerFilters {
  const units=unique(catalog.filter(s=>s.measure===measure).map(s=>s.unit));
  const unit=requestedUnit && units.includes(requestedUnit)?requestedUnit:units.includes('EUR/MWh')?'EUR/MWh':units[0];
  const options=catalog.filter(s=>s.measure===measure && s.unit===unit);
  const places=unique(options.map(place));
  const sweden=places.find(a=>a.replaceAll('_','')==='SE3 → SE4');
  return {...filters, initialized:true, measure, unit,
    areas:sweden?[sweden]:places.slice(0,1), sources:unique(options.map(s=>s.source)), variants:unique(options.map(s=>s.variant)),
    low:undefined, high:undefined, start:'', end:'', search:'', quality:'', sort:'start', desc:true};
}

export function resetExplorerFilters(catalog: StoredSeries[], now = Date.now()): ExplorerFilters {
  const filters=defaultExplorerFilters(now);
  return catalog.length?chooseExplorerSeries(filters,catalog,preferredMeasure(catalog)):filters;
}

export function restoreExplorerFilters(filters: ExplorerFilters, catalog: StoredSeries[], now = Date.now()): {filters:ExplorerFilters; notice:string} {
  // A transient empty result must not silently overwrite the user’s selection.
  if(!catalog.length)return {filters,notice:''};
  if(!filters.initialized)return {filters:resetExplorerFilters(catalog,now),notice:''};
  // A retired measure/unit is not an implicit request for unrelated data.
  // Set a valid selector for display, but require a deliberate new selection.
  const measures=unique(catalog.map(s=>s.measure));
  if(!measures.includes(filters.measure)){
    const next=chooseExplorerSeries(filters,catalog,preferredMeasure(catalog));
    return {filters:{...next,areas:[],sources:[],variants:[],start:filters.start,end:filters.end},notice:`The saved measure ${measureLabel(filters.measure)} is no longer available. Showing ${measureLabel(next.measure)} with no series selected. Choose new series or Reset filters; date and time window were retained.`};
  }
  const units=unique(catalog.filter(s=>s.measure===filters.measure).map(s=>s.unit));
  if(!units.includes(filters.unit)){
    const next=chooseExplorerSeries(filters,catalog,filters.measure);
    return {filters:{...next,areas:[],sources:[],variants:[],start:filters.start,end:filters.end},notice:`The saved unit ${filters.unit} is no longer available. Showing ${next.unit} with no series selected. Choose new series or Reset filters; date and time window were retained.`};
  }
  const options=catalog.filter(s=>s.measure===filters.measure && s.unit===filters.unit);
  const available={areas:unique(options.map(place)),sources:unique(options.map(s=>s.source)),variants:unique(options.map(s=>s.variant))};
  const next={...filters};
  const removed: string[]=[];
  for(const key of ['areas','sources','variants'] as const){
    const missing=filters[key].filter(value=>!available[key].includes(value));
    if(missing.length)removed.push(`${key}: ${missing.map(value=>value||'Unspecified').join(', ')}`);
    next[key]=filters[key].filter(value=>available[key].includes(value));
  }
  return {filters:next,notice:removed.length?`Some saved choices are no longer available (${removed.join('; ')}). Available selections were retained; check your series filters.`:''};
}
