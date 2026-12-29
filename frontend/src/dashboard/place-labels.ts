import type { LabelCandidate } from './marker-layout.ts';

// Only the documented Protomaps v4 places layer, already present in the
// optional local archive. No gazetteer, glyph, sprite or tile requests.
export const MIN_PLACE_ZOOM = 4.5;
type PlaceFeature = { geometry?: {type?:unknown;coordinates?:unknown}; properties?:Record<string,unknown>|null };
export type PlaceLabel = {id:string;name:string;kind:'country'|'city';longitude:number;latitude:number;priority:number};

function finite(value:unknown):value is number {return typeof value==='number'&&Number.isFinite(value);}
function validName(value:unknown):value is string {
  return typeof value==='string' && value.trim().length>0 && [...value].length<=48 && !/[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/u.test(value);
}
export function majorPlaces(features:PlaceFeature[],zoom:number):PlaceLabel[] {
  if(!finite(zoom)||zoom<MIN_PLACE_ZOOM)return [];
  const result=new Map<string,PlaceLabel>();
  for(const feature of features) {
    const p=feature.properties,geometry=feature.geometry;
    if(!p||geometry?.type!=='Point'||!Array.isArray(geometry.coordinates))continue;
    const [longitude,latitude]=geometry.coordinates;
    if(!finite(longitude)||!finite(latitude)||Math.abs(longitude)>180||Math.abs(latitude)>85.1)continue;
    if(finite(p.min_zoom)&&p.min_zoom>zoom)continue;
    const country=p.kind==='country'&&zoom<6.2, city=p.kind==='locality'&&p.kind_detail==='city';
    if(!country&&!city)continue;
    const capital=p.capital==='yes';
    const population=finite(p.population)&&p.population>=0?p.population:0;
    const threshold=zoom<5.5?1_000_000:zoom<6.5?250_000:100_000;
    if(city&&!capital&&population<threshold)continue;
    const name=validName(p['name:en'])?p['name:en'].trim():validName(p.name)?p.name.trim():null;
    if(!name)continue;
    const kind=country?'country':'city';
    const id=typeof p.wikidata==='string'&&/^Q[1-9]\d{0,14}$/.test(p.wikidata)?p.wikidata:`${kind}:${name}:${longitude.toFixed(2)}:${latitude.toFixed(2)}`;
    const priority=(country?(zoom<5.5?300:100):capital?200:0)+Math.log10(Math.max(1,population));
    const label:PlaceLabel={id,name,kind,longitude,latitude,priority};
    const prior=result.get(id);
    // Duplicate buffered/overzoomed tile points are normal. Keep one stable
    // label even when source tile traversal order changes with the camera.
    if(!prior||priority>prior.priority||(priority===prior.priority&&
      (name.localeCompare(prior.name)<0||(name===prior.name&&(longitude<prior.longitude||(longitude===prior.longitude&&latitude<prior.latitude))))))result.set(id,label);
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
