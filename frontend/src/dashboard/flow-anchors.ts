/** Schematic flow placement for the pinned approximate zone polygons.
 * Nothing here represents a cable route, metering site or power-network topology.
 * Compute the geometric pair once; the current signed reading never changes it.
 */
import type { Polygon, MultiPolygon } from 'geojson';

export type Coordinate = [number, number];
type Shape = Polygon | MultiPolygon;
type Ring = Coordinate[];
type PolygonRings = Ring[];
type Segment = [Coordinate, Coordinate];
export type FlowAnchor = {
  kind: 'boundary' | 'gap';
  center: Coordinate;
  towardA: Coordinate;
  towardB: Coordinate;
};
const minus = (a:Coordinate,b:Coordinate):Coordinate => [a[0]-b[0],a[1]-b[1]];
const dot = (a:Coordinate,b:Coordinate) => a[0]*b[0]+a[1]*b[1];
const cross = (a:Coordinate,b:Coordinate) => a[0]*b[1]-a[1]*b[0];
const length = (v:Coordinate) => Math.hypot(...v);
const middle = (a:Coordinate,b:Coordinate):Coordinate => [(a[0]+b[0])/2,(a[1]+b[1])/2];
const distanceSquared = (a:Coordinate,b:Coordinate) => dot(minus(a,b),minus(a,b));
const compare = (a:Coordinate,b:Coordinate) => a[0]-b[0] || a[1]-b[1];
const key = (s:Segment) => [...s].sort(compare).map(p=>p.join(',')).join('|');
function polygons(shape:Shape):PolygonRings[] {
  const coordinates=shape.type==='Polygon'?[shape.coordinates]:shape.coordinates;
  return coordinates.map(p=>p.map(r=>r.map(([x,y])=>[x,y] as Coordinate)));
}
function segments(polys:PolygonRings[]):Segment[] {
  return polys.flatMap(p=>p.flatMap(r=>r.slice(1).map((b,i)=>[r[i],b] as Segment)
    .filter(([a,b])=>compare(a,b)!==0)));
}
function inRing(ring:Ring,[x,y]:Coordinate):boolean {
  let inside=false;
  for(let i=1;i<ring.length;i++) {
    const [ax,ay]=ring[i-1],[bx,by]=ring[i];
    if((ay>y)!==(by>y) && x<(bx-ax)*(y-ay)/(by-ay)+ax)inside=!inside;
  }
  return inside;
}
function inside(polys:PolygonRings[],p:Coordinate) {
  return polys.some(([outer,...holes])=>outer&&inRing(outer,p)&&!holes.some(r=>inRing(r,p)));
}
function unit(v:Coordinate):Coordinate|null {
  const norm=length(v);return norm>1e-8?[v[0]/norm,v[1]/norm]:null;
}
function pointOnSegment(p:Coordinate,[a,b]:Segment):Coordinate {
  const ab=minus(b,a),t=Math.max(0,Math.min(1,dot(minus(p,a),ab)/(dot(ab,ab)||1)));
  return [a[0]+t*ab[0],a[1]+t*ab[1]];
}
function intersection([a,b]:Segment,[c,d]:Segment):Coordinate|null {
  const u=minus(b,a),v=minus(d,c),w=minus(c,a),k=cross(u,v);
  if(Math.abs(k)<1e-9)return null; // Collinear overlap is handled by the nearest-pair fallback.
  const t=cross(w,v)/k,s=cross(w,u)/k;
  return t>=0&&t<=1&&s>=0&&s<=1?[a[0]+t*u[0],a[1]+t*u[1]]:null;
}
function boxDistanceSquared([a,b]:Segment,[c,d]:Segment) {
  const dx=Math.max(0,Math.min(a[0],b[0])-Math.max(c[0],d[0]),Math.min(c[0],d[0])-Math.max(a[0],b[0]));
  const dy=Math.max(0,Math.min(a[1],b[1])-Math.max(c[1],d[1]),Math.min(c[1],d[1])-Math.max(a[1],b[1]));
  return dx*dx+dy*dy;
}

/** Work in a local equirectangular plane (km) for European schematic geometry.
 * Shared seams use a long common edge; opposite interior probes orient its
 * normal. Simplified intersecting boundaries need the same probes. For
 * genuinely separated geometry, use the closest edge pair (not zone centers).
 * If geometry is degenerate/ambiguous, omit the map glyph, retaining the table.
 */
export function boundaryAnchor(shapeA:Shape,shapeB:Shape):FlowAnchor|null {
  const rawA=polygons(shapeA),rawB=polygons(shapeB);
  const all=[...rawA,...rawB].flat(2);
  if(!all.length||all.some(p=>!p.every(Number.isFinite)))return null;
  const center=all.reduce<Coordinate>((sum,p)=>[sum[0]+p[0],sum[1]+p[1]],[0,0]).map(x=>x/all.length) as Coordinate;
  const xScale=111.2*Math.cos(center[1]*Math.PI/180),yScale=111.2;
  if(xScale<1e-6)return null;
  const project=([x,y]:Coordinate):Coordinate=>[(x-center[0])*xScale,(y-center[1])*yScale];
  const unproject=([x,y]:Coordinate):Coordinate=>[x/xScale+center[0],y/yScale+center[1]];
  const scale=(p:PolygonRings[])=>p.map(q=>q.map(r=>r.map(project)));
  const a=scale(rawA),b=scale(rawB),as=segments(a),bs=segments(b);
  if(!as.length||!bs.length)return null;
  const result=(kind:FlowAnchor['kind'],center:Coordinate,towardA:Coordinate,towardB:Coordinate):FlowAnchor=>
    ({kind,center:unproject(center),towardA:unproject(towardA),towardB:unproject(towardB)});
  // Probe at several small geometric scales. Requiring exclusive opposite
  // interiors avoids ambiguous overlaps and actual direction guesses.
  function probe(center:Coordinate,normal:Coordinate):FlowAnchor|null {
    for(const radius of [2,5,10,20,40]) {
      const p:Coordinate=[center[0]-radius*normal[0],center[1]-radius*normal[1]];
      const q:Coordinate=[center[0]+radius*normal[0],center[1]+radius*normal[1]];
      const pa=inside(a,p),pb=inside(b,p),qa=inside(a,q),qb=inside(b,q);
      if(pa&&!pb&&qb&&!qa)return result('boundary',center,p,q);
      if(pb&&!pa&&qa&&!qb)return result('boundary',center,q,p);
    }
    return null;
  }
  const bKeys=new Set(bs.map(key));
  const shared=as.filter(s=>bKeys.has(key(s))).sort((a,b)=>length(minus(...b))-length(minus(...a))||key(a).localeCompare(key(b)));
  for(const [p,q] of shared) {
    const v=unit(minus(q,p));if(!v)continue;
    const anchor=probe(middle(p,q),[-v[1],v[0]]);if(anchor)return anchor;
  }
  // When the approximate polygons do not share identical vertices, collect
  // actual segment intersections and the Euclidean nearest edge points. The
  // bounding box lower bound prunes separated segment pairs.
  let best=Infinity,closest:Segment|null=null;
  const intersections:Coordinate[]=[];
  for(const sa of as)for(const sb of bs) {
    const lower=boxDistanceSquared(sa,sb);
    if(lower===0){const p=intersection(sa,sb);if(p)intersections.push(p);}
    if(lower>best)continue;
    for(const pair of [
      [sa[0],pointOnSegment(sa[0],sb)], [sa[1],pointOnSegment(sa[1],sb)],
      [pointOnSegment(sb[0],sa),sb[0]], [pointOnSegment(sb[1],sa),sb[1]],
    ] as Segment[]) {
      const d=distanceSquared(...pair);
      if(d<best){best=d;closest=pair;}
    }
  }
  if(intersections.length||best<1e-10) {
    // Avoid selecting a corner simply because it was visited first: prefer
    // intersections near the center of the shared intersection candidates.
    if(closest&&best<1e-10)intersections.push(middle(...closest));
    const mean=intersections.reduce<Coordinate>((s,p)=>[s[0]+p[0],s[1]+p[1]],[0,0]).map(x=>x/intersections.length) as Coordinate;
    intersections.sort((a,b)=>distanceSquared(a,mean)-distanceSquared(b,mean)||compare(a,b));
    for(const point of intersections)for(let i=0;i<16;i++) {
      const theta=i*Math.PI/8,anchor=probe(point,[Math.cos(theta),Math.sin(theta)]);
      if(anchor)return anchor;
    }
    return null;
  }
  // No edge crossings does not imply a gap: a polygon could be wholly
  // contained in another's occupied interior. Holes count as empty space.
  // Refuse ambiguous overlap instead of portraying nested geometry as sea.
  if(a.some(([outer])=>outer.some(p=>inside(b,p)))||b.some(([outer])=>outer.some(p=>inside(a,p))))return null;
  return closest&&Number.isFinite(best)?result('gap',middle(...closest),...closest):null;
}

/** Shared immutable polygon cache for both demo and historical map views.
 * A reversed lookup returns the same center, with orientation re-ordered. */
export function pairAnchors(geometries:ReadonlyMap<string,Shape>) {
  const cache=new Map<string,FlowAnchor|null>();
  return (a:string,b:string):FlowAnchor|null=>{
    const reversed=a>b,[first,second]=reversed?[b,a]:[a,b];
    if(first===second)return null;
    const id=JSON.stringify([first,second]);
    if(!cache.has(id)) {
      const ga=geometries.get(first),gb=geometries.get(second);
      cache.set(id,ga&&gb?boundaryAnchor(ga,gb):null);
    }
    const anchor=cache.get(id);
    return !anchor?null:reversed?{...anchor,towardA:anchor.towardB,towardB:anchor.towardA}:anchor;
  };
}

export const GLYPH_LENGTH_PX=32;
export const GLYPH_LANE_PX=22;
export type ScreenGlyph={center:Coordinate;start:Coordinate;end:Coordinate;head:Coordinate;bearing:number;kind:'arrow'|'zero'|'missing'};
/** The arrow is a constant-size screen glyph, not a geographically scaled
 * path. Lane displacement remains canonical on sign reversal. */
export function screenGlyph(anchor:FlowAnchor,project:(p:Coordinate)=>Coordinate,value:number|null,lane=0):ScreenGlyph|null {
  const base=project(anchor.center),a=project(anchor.towardA),b=project(anchor.towardB);
  const u=unit(minus(b,a));if(!u||![...base,...a,...b,lane].every(Number.isFinite))return null;
  const center:Coordinate=[base[0]-u[1]*lane*GLYPH_LANE_PX,base[1]+u[0]*lane*GLYPH_LANE_PX];
  const sign=value!==null&&value<0?-1:1,dir:Coordinate=[u[0]*sign,u[1]*sign],half=GLYPH_LENGTH_PX/2;
  const start:Coordinate=[center[0]-dir[0]*half,center[1]-dir[1]*half];
  const end:Coordinate=[center[0]+dir[0]*half,center[1]+dir[1]*half];
  const head:Coordinate=[end[0]-dir[0]*5,end[1]-dir[1]*5];
  return {center,start,end,head,bearing:Math.atan2(dir[1],dir[0])*180/Math.PI,
    kind:value===null?'missing':value===0?'zero':'arrow'};
}
