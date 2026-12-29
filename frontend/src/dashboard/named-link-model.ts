/** Typed display metadata for named-link observations. The same-origin server
 * catalog and rights registry remain authoritative; incomplete/unknown
 * metadata cannot activate the named UI or imply cross-zone totals. */
import type {Descriptor} from './history-model.ts';

export type NamedLinkGeometry={kind:'named_link';link_id:string;a:string;b:string;measurement_end:string;label:string};
export type NamedProduct={id:string;label:string;kind:'archive'|'rolling'};
export type NamedPresentation={
  linkId:string;linkLabel:string;product:NamedProduct;group:string;
  a:string;b:string;mapA:string;mapB:string;measurementEnd:string;mapMeasurementEnd:string;
};
const products={
  'neso-archive2026':{id:'neso-archive2026',label:'NESO Historic Demand (2026 archive)',kind:'archive',delay:21*86400},
  'neso-daily':{id:'neso-daily',label:'NESO Daily Demand Update',kind:'rolling',delay:86400},
} as const;

// History-only aliases. These IDs are canonical for the named data source but
// the pinned geographical layer uses the original source geometry IDs.
export const geometryAliasForHistory=(id:string)=>({DK1:'DK_1',NO2:'NO_2'} as Record<string,string>)[id]??id;
// Neutral representative zone positions, not metering stations/cable routes.
// Same public geographic anchors as the existing zone overview; numeric
// market/flow values never originate from the demo in historical mode.
export const namedAnchors:Record<string,{id:string;label:string;longitude:number;latitude:number}>={
  BE:{id:'BE',label:'Belgium',longitude:4.645,latitude:50.631},
  GB:{id:'GB',label:'Great Britain',longitude:-2.491,latitude:53.937},
  NL:{id:'NL',label:'The Netherlands',longitude:5.629,latitude:52.277},
  DK1:{id:'DK_1',label:'Western Denmark (DK1)',longitude:9.378,latitude:56.231},
  NO2:{id:'NO_2',label:'South-west Norway (NO2)',longitude:7.683,latitude:59.104},
  FR:{id:'FR',label:'France',longitude:2.455,latitude:46.612},
};
const validId=(id:unknown):id is string=>typeof id==='string'&&/^[a-zA-Z0-9][a-zA-Z0-9_-]{0,62}$/.test(id);
function validText(text:unknown,limit=96):text is string {
  return typeof text==='string'&&text.trim().length>0&&text.length<=limit&&!/[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/u.test(text);
}
function httpsSource(value:unknown):boolean {
  if(typeof value!=='string')return false;
  try{const u=new URL(value);return u.protocol==='https:'&&!u.username&&!u.password;}catch{return false;}
}
export function namedPresentation(d:Descriptor):NamedPresentation|null {
  const g=d.geometry,p=d.product;
  if(!g||g.kind!=='named_link'||!p||d.provider!=='neso'||!validId(d.id)||!validText(d.upstream_series,256)||
     d.unit!=='MW'||d.currency!==null||d.resolution_seconds!==1800||
     !Number.isInteger(d.expected_delay_seconds)||d.expected_delay_seconds<0||d.expected_delay_seconds>31*86400)return null;
  if(!Object.hasOwn(products,p.id))return null;
  const product=products[p.id as keyof typeof products];
  if(!product||p.label!==product.label||p.kind!==product.kind||
     ('delay' in product&&d.expected_delay_seconds!==product.delay))return null;
  if(!validId(g.link_id)||!validId(g.a)||!validId(g.b)||g.a>=g.b||
     !Object.hasOwn(namedAnchors,g.a)||!Object.hasOwn(namedAnchors,g.b)||g.measurement_end!=='GB'||
     ![g.a,g.b].includes(g.measurement_end)||!validText(g.label)||
     d.scope!==`physical-named-link|${g.link_id}|${g.a}|${g.b}|${g.measurement_end}|1800s`||
     d.id!==`${p.id}-${g.link_id}`)return null;
  if(!validText(d.attribution?.name,2048)||!validText(d.attribution?.licence,512)||!httpsSource(d.attribution?.source_url))return null;
  return {linkId:g.link_id,linkLabel:g.label,product:p,group:`neso|${p.id}`,a:g.a,b:g.b,
    mapA:geometryAliasForHistory(g.a),mapB:geometryAliasForHistory(g.b),measurementEnd:g.measurement_end,mapMeasurementEnd:geometryAliasForHistory(g.measurement_end)};
}
/** Compare every field carrying identity, cadence, rights and product. The
 * selected capability descriptor, not a parsed provider prefix, must agree
 * with following snapshot/series responses. */
export function sameNamedDescriptor(a:Descriptor,b:Descriptor):boolean {
  const left=namedPresentation(a),right=namedPresentation(b);
  return !!left&&!!right&&a.id===b.id&&a.upstream_series===b.upstream_series&&a.scope===b.scope&&
    a.expected_delay_seconds===b.expected_delay_seconds&&left.group===right.group&&left.linkLabel===right.linkLabel&&
    a.attribution.name===b.attribution.name&&a.attribution.licence===b.attribution.licence&&a.attribution.source_url===b.attribution.source_url;
}
export function parallelLanes(edges:readonly {id:string;a:string;b:string}[]):Map<string,number> {
  const pairs=new Map<string,string[]>(),lanes=new Map<string,number>();
  for(const edge of edges) {
    const key=`${edge.a}|${edge.b}`;
    const group=pairs.get(key)??[];group.push(edge.id);pairs.set(key,group);
  }
  for(const group of pairs.values()) {
    group.sort((a,b)=>a.localeCompare(b));
    group.forEach((id,i)=>lanes.set(id,i-(group.length-1)/2));
  }
  return lanes;
}
