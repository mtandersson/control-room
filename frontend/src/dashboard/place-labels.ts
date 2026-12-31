import type { LabelCandidate } from './marker-layout.ts';

// Documented Protomaps v4 / OpenMapTiles place and road-name layers from
// already-loaded visible context tiles. No gazetteer, glyph or sprite requests.
export const MIN_PLACE_ZOOM = 4.5;
type PlaceFeature = { geometry?: {type?:unknown;coordinates?:unknown}; properties?:Record<string,unknown>|null };
export type PlaceLabel = {id:string;name:string;kind:'country'|'city'|'town'|'village'|'neighbourhood'|'road';longitude:number;latitude:number;priority:number};

function finite(value:unknown):value is number {return typeof value==='number'&&Number.isFinite(value);}
function validName(value:unknown):value is string {
  return typeof value==='string' && value.trim().length>0 && [...value].length<=48 && !/[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/u.test(value);
}
function nameOf(p:Record<string,unknown>):string|null {
  for(const value of [p['name:en'],p.name_en,p.name,p.ref])if(validName(value))return value.trim();
  return null;
}
function addLabel(result:Map<string,PlaceLabel>,label:PlaceLabel){
  const prior=result.get(label.id);
  if(!prior||label.priority>prior.priority||(label.priority===prior.priority&&
    (label.name.localeCompare(prior.name)<0||(label.name===prior.name&&(label.longitude<prior.longitude||(label.longitude===prior.longitude&&label.latitude<prior.latitude))))))result.set(label.id,label);
}
export function majorPlaces(features:PlaceFeature[],zoom:number,schema:'protomaps'|'openmaptiles'='protomaps'):PlaceLabel[] {
  if(!finite(zoom)||zoom<MIN_PLACE_ZOOM)return [];
  const result=new Map<string,PlaceLabel>();
  for(const feature of features) {
    const p=feature.properties,geometry=feature.geometry;
    if(!p||geometry?.type!=='Point'||!Array.isArray(geometry.coordinates))continue;
    const [longitude,latitude]=geometry.coordinates;
    if(!finite(longitude)||!finite(latitude)||Math.abs(longitude)>180||Math.abs(latitude)>85.1)continue;
    if(finite(p.min_zoom)&&p.min_zoom>zoom)continue;
    const detail=schema==='protomaps'?(p.kind==='country'?'country':p.kind==='locality'?p.kind_detail:p.kind==='macrohood'?'suburb':p.kind==='neighbourhood'?'neighbourhood':null):p.class;
    const country=detail==='country'&&zoom<6.2,city=detail==='city';
    const town=detail==='town'&&zoom>=8,village=['village','hamlet'].includes(String(detail))&&zoom>=11;
    const neighbourhood=['suburb','quarter','neighbourhood'].includes(String(detail))&&zoom>=13;
    if(!country&&!city&&!town&&!village&&!neighbourhood)continue;
    const capital=schema==='protomaps'?p.capital==='yes':finite(p.capital)&&p.capital>0;
    const population=finite(p.population)&&p.population>=0?p.population:0;
    const threshold=zoom<5.5?1_000_000:zoom<6.5?250_000:zoom<8?100_000:0;
    const rank=finite(p.rank)&&p.rank>=0?p.rank:99;
    if(city&&!capital&&(schema==='protomaps'?population<threshold:rank>(zoom<5.5?6:zoom<6.5?10:zoom<8?16:99)))continue;
    const name=nameOf(p);if(!name)continue;
    const kind:PlaceLabel['kind']=country?'country':city?'city':town?'town':village?'village':'neighbourhood';
    const id=typeof p.wikidata==='string'&&/^Q[1-9]\d{0,14}$/.test(p.wikidata)?p.wikidata:`${kind}:${name}:${longitude.toFixed(2)}:${latitude.toFixed(2)}`;
    const priority=(country?(zoom<5.5?300:100):capital?200:city?30:town?20:village?10:0)+Math.log10(Math.max(1,population))+(schema==='openmaptiles'?Math.max(0,20-rank)/20:0);
    addLabel(result,{id,name,kind,longitude,latitude,priority});
  }
  return [...result.values()];
}

/** Short street/road labels at closer zoom, using visible vector segments
 * and local system text only. Bound the candidate work and deduplicate. */
export function roadLabels(features:PlaceFeature[],zoom:number):PlaceLabel[]{
  if(!finite(zoom)||zoom<12)return [];
  const result=new Map<string,PlaceLabel>();
  for(const feature of features.slice(0,2000)){
    const p=feature.properties,geo=feature.geometry;if(!p||!geo||!Array.isArray(geo.coordinates))continue;
    const name=nameOf(p);if(!name)continue;
    const lines=geo.type==='LineString'?[geo.coordinates]:geo.type==='MultiLineString'?geo.coordinates:[];
    for(const line of lines){
      if(!Array.isArray(line)||line.length<2)continue;
      const left=line[Math.floor((line.length-1)/2)],right=line[Math.floor(line.length/2)];if(!Array.isArray(left)||!Array.isArray(right)||![left[0],left[1],right[0],right[1]].every(finite))continue;
      const longitude=(left[0]+right[0])/2,latitude=(left[1]+right[1])/2;if(!finite(longitude)||!finite(latitude)||Math.abs(longitude)>180||Math.abs(latitude)>85.1)continue;
      const priority=['motorway','trunk','primary','highway','major_road'].includes(String(p.class??p.kind))?3:1;
      addLabel(result,{id:`road:${name}:${longitude.toFixed(3)}:${latitude.toFixed(3)}`,name,kind:'road',longitude,latitude,priority});
    }
  }
  return [...result.values()];
}

export type ScreenSegment={ax:number;ay:number;bx:number;by:number};
/** Conservative rectangle/segment intersection including line/arrow padding. */
export function labelCrossesFlow(box:LabelCandidate,line:ScreenSegment):boolean {
  const xMin=box.x-box.width/2-10,xMax=box.x+box.width/2+10;
  const yMin=box.y-box.height/2-10,yMax=box.y+box.height/2+10;
  let low=0,high=1;
  for(const [a,b,min,max] of [[line.ax,line.bx,xMin,xMax],[line.ay,line.by,yMin,yMax]]) {
    const d=b-a;
    if(d===0){if(a<min||a>max)return false;continue;}
    const t1=(min-a)/d,t2=(max-a)/d;
    low=Math.max(low,Math.min(t1,t2));high=Math.min(high,Math.max(t1,t2));
    if(low>high)return false;
  }
  return true;
}

/** The zoom from which finer outlines, lakes and towns are shown. */
export const DETAIL_ZOOM = 5.5;
/** Name, longitude, latitude, population and whether it is a capital. */
export type Town = [string, number, number, number, 0|1];

/** The towns worth naming at a zoom: the closer, the smaller. */
export function townLabels(places: Town[], zoom: number): PlaceLabel[] {
  if (zoom < DETAIL_ZOOM) return [];
  const smallest = zoom < 6 ? 500_000 : zoom < 7 ? 100_000 : zoom < 8 ? 40_000 : 0;
  return places.filter(([, , , population, capital]) => capital || population >= smallest)
    .map(([name, longitude, latitude, population, capital]) => ({ id: `${name}:${longitude}:${latitude}`, name, longitude, latitude,
      kind: 'city', priority: (capital ? 200 : 30) + Math.log10(Math.max(1, population)) }));
}
