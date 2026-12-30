<script lang="ts">
  import type { Snippet } from 'svelte';
  import { onMount, untrack } from 'svelte';
  import maplibregl from 'maplibre-gl';
  import type { GeoJSONSource, Map as GLMap, Marker, StyleSpecification } from 'maplibre-gl';
  import type { FeatureCollection, LineString, Point as GeoPoint } from 'geojson';
  import 'maplibre-gl/dist/maplibre-gl.css';
  import { zones, isGeometryZone, zoneById, europeBounds } from './geometry';
  import { direction, flowWidth, formatValue, priceColor } from './model';
  import { isMinorFlow, loadLevel, shortZone, LARGE_FLOW_MW } from './price-scale';
  import { DARK } from './theme';
  import type { Theme } from './theme';
  import { arrowLayout, atLeast, halfway } from './flow-layout';
  import arrows from './assets/flow-arrows.json';
  import { capacityName } from './europe-model';
  import { pairAnchors, screenGlyph } from './flow-anchors';
  import type { Coordinate } from './flow-anchors';
  import type { MapSnapshot, Border } from './model';
  import { selectLabels } from './marker-layout';
  import type { LabelCandidate } from './marker-layout';
  import { labelCrossesFlow, majorPlaces, roadLabels, MIN_PLACE_ZOOM } from './place-labels';
  import type { ScreenSegment, PlaceLabel } from './place-labels';
  import { attachLocalBasemap, attachOnlineBasemap, colourBasemap, contextCapability, removeBasemap, CONTEXT_SOURCE } from './basemap';
  import { ONLINE_PREFERENCE, rememberedOnline, rememberOnline } from './online-map';
  import type { ContextStatus } from './basemap';

  let { snapshot, selected, onSelect, showPrice, showFlow, initialRegion='nordic', live=false, selectedSeries, onSelectBorder, colorFor=priceColor, theme=DARK, allFlows=false, covered={right:0,bottom:0}, panelOpen=false, display=1, bare=false, overlay }: { snapshot: MapSnapshot | null; selected: string; onSelect: (id: string) => void; showPrice: boolean; showFlow: boolean; initialRegion?:'nordic'|'europe';live?:boolean;selectedSeries?:string; onSelectBorder?:(id:string)=>void; colorFor?:(value:number|null|undefined)=>string; theme?:Theme; allFlows?:boolean; covered?:{right:number;bottom:number}; panelOpen?:boolean; display?:number; bare?:boolean; overlay?:Snippet } = $props();
  let container: HTMLDivElement;
  let map: GLMap | undefined;
  let loaded = $state(false);
  let zoomedOut = $state(true);
  let unavailable = $state(false);
  let contextStatus = $state<ContextStatus>('zones');
  let onlineOffered=$state(false),onlineChosen=$state(false),onlineFailed=$state(false);
  let localAvailable=false,contextController:AbortController|undefined;
  function localPreference():Storage|null {try{return window.localStorage;}catch{return null;}}
  async function selectContext(wantOnline:boolean,failed=false) {
    const currentMap=map;if(!currentMap||unavailable)return;
    contextController?.abort();
    const active=new AbortController();contextController=active;
    removeBasemap(currentMap);discardContextMarkers();
    onlineChosen=wantOnline&&onlineOffered;onlineFailed=failed;
    contextStatus=onlineChosen||localAvailable?'loading':failed?'unavailable':'zones';
    const result=onlineChosen?await attachOnlineBasemap(currentMap,active.signal):
      localAvailable?await attachLocalBasemap(currentMap,active.signal):contextStatus;
    if(active.signal.aborted)return;
    if(onlineChosen&&result!=='online'){
      rememberOnline(localPreference(),false);void selectContext(false,true);return;
    }
    colourBasemap(currentMap,theme.dark);
    contextStatus=result;
    renderContextLabels(currentMap);
  }
  function toggleOnline(){
    const next=!onlineChosen;rememberOnline(localPreference(),next);
    void selectContext(next);
  }
  let markers: Marker[] = [];
  let contextMarkers: Marker[] = [];
  let contextKey = '';
  let contextMeasure:CanvasRenderingContext2D|null|undefined;
  type View = {data:MapSnapshot|null;active:string;withPrice:boolean;withFlow:boolean;activeSeries?:string};
  let lastView:View|undefined;
  let previousActive:string|undefined;
  const getPairAnchor=pairAnchors(new Map(zones.features.map(f=>[f.properties.internalId!,f.geometry])));
  const emptyArrows:FeatureCollection<GeoPoint>={type:'FeatureCollection',features:[]};
  const empty: FeatureCollection<LineString> = { type: 'FeatureCollection', features: [] };
  const style: StyleSpecification = {
    version: 8,
    sources: {
      zones: { type: 'geojson', data: zones, promoteId: 'zone', attribution: '<a href="https://electricity-spot.com/data#the-boundaries-and-why-they-exist">Electricity Spot</a> · <a href="https://www.naturalearthdata.com/">Natural Earth</a> · <a href="https://creativecommons.org/licenses/by/4.0/">CC BY 4.0</a>' },
      flows: { type: 'geojson', data: empty },
      'flow-arrows': { type:'geojson',data:emptyArrows },
    },
    layers: [
      { id: 'sea', type: 'background', paint: { 'background-color': '#0a1a29' } },
      { id: 'zones-fill', type: 'fill', source: 'zones', paint: { 'fill-color': ['coalesce', ['feature-state', 'color'], '#233240'], 'fill-opacity': 0.94 } },
      { id: 'zones-outline', type: 'line', source: 'zones', paint: { 'line-color': ['case', ['boolean', ['feature-state', 'selected'], false], '#f3e1a3', '#49606d'], 'line-width': ['case', ['boolean', ['feature-state', 'selected'], false], 2.8, 0.8] } },
      { id: 'flows-outline', type: 'line', source: 'flows', paint: { 'line-color': '#061421', 'line-width': ['+', ['get', 'width'], 3], 'line-opacity':['get','opacity'] }, layout: { 'line-cap': 'round', 'line-join': 'round' } },
      { id: 'flows-line', type: 'line', source: 'flows', paint: { 'line-color': ['get', 'color'], 'line-width': ['get', 'width'], 'line-opacity':['get','opacity'] }, filter: ['!=', ['get', 'missing'], true], layout: { 'line-cap': 'round', 'line-join': 'round' } },
      { id: 'flows-missing', type: 'line', source: 'flows', paint: { 'line-color': '#91a5b7', 'line-width': 1.8, 'line-dasharray': [2, 4], 'line-opacity':['get','opacity'] }, filter: ['==', ['get', 'missing'], true] },
      // A compact directional line must not silently become headless just
    // because a neighboring symbol collides. Exact overlapping hits stay
    // ambiguous; active/high-magnitude indicators paint on top.
    {id:'flow-heads',type:'symbol',source:'flow-arrows',filter:['==',['get','kind'],'arrow'],layout:{'icon-image':['get','head'],'icon-rotate':['get','rotation'],'icon-rotation-alignment':'map','icon-allow-overlap':true,'symbol-sort-key':['get','priority'],'icon-size':['interpolate',['linear'],['zoom'],2,untrack(()=>live)?0.75:0.6,6,untrack(()=>live)?1:0.85]},paint:{'icon-opacity':['get','opacity']}},
      {id:'flow-zeroes',type:'circle',source:'flow-arrows',filter:['==',['get','kind'],'zero'],paint:{'circle-color':'#a7b6c4','circle-radius':3,'circle-stroke-color':'#061421','circle-stroke-width':1}},
    ],
  };
  function zoom(region: 'nordic' | 'europe') {
    if (!map) return;
    // The live overview leaves Iceland outside the first view to give the
    // zones with prices more room.
    const north:[[number,number],[number,number]] = !live ? [[4, 53], [31, 71]] : container.clientWidth < 680 ? [[5, 53.5], [25, 68.5]] : [[4, 47], [24, 69.5]];
    map.fitBounds(region === 'nordic' ? north : live ? [[-10, 36], [30, 70]] : europeBounds, { padding: live ? 12 : 38, duration: 0 });
  }
  function discardMarkers() { markers.forEach(marker => marker.remove()); markers = []; }
  function discardContextMarkers() { contextMarkers.forEach(marker=>marker.remove()); contextMarkers=[]; contextKey=''; }
  function zoneOffset(id:string):[number,number] { return [id==='DK2'?-17:id==='SE4'?17:0,0]; }
  function isDense(data:MapSnapshot|null) { return (data?.zones.length??0)>12||(data?.borders.length??0)>12||!!data?.borders.some(border=>border.label!==undefined); }
  // Text and arrows grow by `display` on a large screen, and so does the zoom
  // at which the smaller flows find room.
  const allFlowsZoom=()=>4.6+Math.log2(display);
  const placedArrow=arrowLayout(arrows.borders);
  // The live map draws each border's own path from the arrow file.
  // Zoomed out, only the large and the nearly full connections are drawn.
  const tooSmall=(currentMap:GLMap,border:Border)=>live&&!allFlows&&border.id!==selectedSeries&&currentMap.getZoom()<allFlowsZoom()&&isMinorFlow(border.flow.value,border.capacity?.share);
  function placedLink(currentMap:GLMap,a:string,b:string,value:number|null) {
    const placed=placedArrow(a,b,value);if(!placed)return null;
    const points=atLeast(placed.path.map(p=>{const q=currentMap.project(p);return [q.x,q.y] as Coordinate;}),34*display);
    const center=placed.label?(()=>{const q=currentMap.project(placed.label);return [q.x,q.y] as Coordinate;})():halfway(points);
    const at=(p:Coordinate)=>currentMap.unproject(p).toArray() as Coordinate;
    const [from,to]=points.slice(-2);
    const midpoint=currentMap.unproject(center);
    const kind:'arrow'|'zero'|'missing'=value===null?'missing':value===0?'zero':'arrow';
    const path=kind==='zero'?[at(center),at(center)]:points.map(at);
    return {midpoint,bearing:Math.atan2(to[1]-from[1],to[0]-from[0])*180/Math.PI,pixel:center,path,head:at(kind==='zero'?center:to),kind,placement:'file' as 'file'|'boundary'|'gap'};
  }
  function projectedLink(currentMap:GLMap,a:MapSnapshot['zones'][number],b:MapSnapshot['zones'][number],value:number|null,lane=0) {
    if(live){const placed=placedLink(currentMap,a.id,b.id,value);if(placed)return placed;}
    const anchor=getPairAnchor(a.id,b.id);if(!anchor)return null;
    const glyph=screenGlyph(anchor,p=>{const q=currentMap.project(p);return [q.x,q.y];},value,lane);if(!glyph)return null;
    const midpoint=currentMap.unproject(glyph.center);
    // Zero is a dot, not even a short line. A degenerate screen segment is
    // used only for label collision avoidance around the dot.
    const path:Coordinate[]=glyph.kind==='zero'?[midpoint.toArray() as Coordinate,midpoint.toArray() as Coordinate]:[glyph.start,glyph.end].map(p=>currentMap.unproject(p).toArray() as Coordinate);
    return {midpoint,bearing:glyph.bearing,pixel:glyph.center,path,head:currentMap.unproject(glyph.kind==='zero'?glyph.center:glyph.head).toArray() as Coordinate,kind:glyph.kind,placement:anchor.kind as 'file'|'boundary'|'gap'};
  }
  type ProjectedLink=NonNullable<ReturnType<typeof projectedLink>>;
  function createZoneMarker(currentMap:GLMap,zone:MapSnapshot['zones'][number],active:string,withPrice:boolean,focused:string|null,offset:Coordinate) {
    const id=zone.id;
    const element=document.createElement(bare?'div':'button');element.className=`zone-marker${id===active?' active':''}`;element.dataset.zone=id;
    if(element instanceof HTMLButtonElement){element.type='button';element.setAttribute('aria-label',`Select ${zone.label}`);element.setAttribute('aria-pressed',String(id===active));}
    const tag=document.createElement('strong');tag.textContent=live?shortZone(id):id;
    if(live) element.classList.add('live-marker');
    const price=document.createElement('span');price.textContent=withPrice?zone.price?.value==null?'No data':live?String(Math.round(zone.price.value)):`${formatValue(zone.price.value)} €/MWh`:zone.label;
    if(live){element.title=`${zone.label} · ${zone.price?.value==null?'no price':`${formatValue(zone.price.value)} €/MWh`}`;element.setAttribute('aria-label',bare?element.title:`Open ${element.title}`);}
    // Without a role MapLibre would announce the marker as a button.
    if(bare)element.setAttribute('role','img');
    element.append(tag,price);if(!bare)element.addEventListener('click',event=>{event.stopPropagation();onSelect(id);});
    markers.push(new maplibregl.Marker({element,anchor:live?'center':'bottom',offset}).setLngLat([zone.longitude,zone.latitude]).addTo(currentMap));
    if(focused===id) element.focus({preventScroll:true});
  }
  function createFlowMarker(currentMap:GLMap,border:Border,link:ProjectedLink,activeSeries:string|undefined,focused:string|null,shift:Coordinate=[0,0]) {
    const reading=border.flow.value;
    const wrapper=document.createElement(onSelectBorder?'button':'div');wrapper.className='flow-marker';wrapper.dataset.border=border.id;wrapper.dataset.placement=link.placement;if(border.label!==undefined){wrapper.dataset.link=border.label;wrapper.dataset.lane=String(border.parallelLane??0);}
    if(wrapper instanceof HTMLButtonElement){wrapper.type='button';wrapper.classList.add('selectable-flow');wrapper.setAttribute('aria-label',live?`${direction(border)}${reading===null?'':`, ${Math.round(Math.abs(reading))} MW`}${border.capacity?`, ${border.capacity.share} % of capacity`:''}`:`Inspect ${border.label??`${border.a} ↔ ${border.b}`} physical flow`);wrapper.setAttribute('aria-pressed',String(border.id===activeSeries));wrapper.addEventListener('click',event=>{event.stopPropagation();onSelectBorder?.(border.id);});}else wrapper.setAttribute('aria-hidden','true');
    const label=document.createElement('span');label.className='flow-label';
    const value=reading===null?'No data':`${formatValue(Math.abs(reading))} MW`;
    if(border.label!==undefined){
      label.classList.add('named-flow-label');const name=document.createElement('strong');name.textContent=border.label;
      const amount=document.createElement('span');amount.className='flow-value';amount.textContent=value;label.append(name,amount);
    }else if(live){
      // The figure sits on the line: MW, and under it the share of capacity.
      label.classList.add('on-line');label.textContent=reading===null?'–':Math.round(Math.abs(reading)).toLocaleString('en-GB');
      const level=loadLevel(border.capacity?.share);
      if(border.capacity&&level!=='normal'){const share=document.createElement('b');share.textContent=`${border.capacity.share} %`;share.className=level;label.append(share);}
    }else label.textContent=value;
    wrapper.title=`${border.label??`${border.a} ↔ ${border.b}`} · ${direction(border)}${border.capacity?` · ${border.capacity.share}% of ${formatValue(Math.round(border.capacity.mw))} MW (${capacityName[border.capacity.kind]})`:''} · schematic ${link.placement==='boundary'?'boundary':'gap'} indicator`;wrapper.append(label);
    markers.push(new maplibregl.Marker({element:wrapper,anchor:live?'center':'top',offset:live?shift:[shift[0],24+shift[1]]}).setLngLat(link.midpoint).addTo(currentMap));
    if(focused===border.id)wrapper.focus({preventScroll:true});
  }
  function renderContextLabels(currentMap:GLMap) {
    const zoom=currentMap.getZoom(), view=lastView;
    if((contextStatus!=='context'&&contextStatus!=='online')||unavailable||!view||zoom<MIN_PLACE_ZOOM||!currentMap.getSource(CONTEXT_SOURCE)) {
      discardContextMarkers();return;
    }
    // Query only already-loaded local vector tiles after the camera settles.
    // An archive without places is still a valid context map.
    if(currentMap.isMoving()||!currentMap.isSourceLoaded(CONTEXT_SOURCE))return;
    let places:PlaceLabel[];
    try {
      const online=contextStatus==='online';
      places=majorPlaces(currentMap.querySourceFeatures(CONTEXT_SOURCE,{sourceLayer:online?'place':'places'}),zoom,online?'openmaptiles':'protomaps');
      if(zoom>=12)places.push(...roadLabels(currentMap.querySourceFeatures(CONTEXT_SOURCE,{sourceLayer:online?'transportation_name':'roads'}),zoom));
    } catch {discardContextMarkers();return;}
    const width=container.clientWidth,height=container.clientHeight;
    const mapRect=container.getBoundingClientRect();
    const occupied:LabelCandidate[]=[];
    function reserve(element:Element,id:string) {
      const rect=element.getBoundingClientRect();
      if(rect.width&&rect.height)occupied.push({id,x:rect.left-mapRect.left+rect.width/2,y:rect.top-mapRect.top+rect.height/2,width:rect.width,height:rect.height,priority:1});
    }
    for(const [i,marker] of markers.entries())reserve(marker.getElement(),`energy-${i}`);
    // Reserve actual occupied screen rectangles instead of estimating mobile,
    // localized or expanded attribution controls.
    const controls=container.parentElement?.querySelectorAll('.map-buttons,.context-label,.map-reference,.maplibregl-ctrl-top-right,.maplibregl-ctrl-attrib');
    controls?.forEach((element,i)=>reserve(element,`control-${i}`));
    const segments:ScreenSegment[]=[];
    if(view.withFlow) {
      const byId=new Map((view.data?.zones??[]).map(zone=>[zone.id,zone]));
      for(const border of view.data?.borders??[]) {
        const a=byId.get(border.a),b=byId.get(border.b);if(!a||!b)continue;
        const link=projectedLink(currentMap,a,b,border.flow.value,border.parallelLane);if(!link)continue;
        const path=link.path.map(point=>currentMap.project(point));
        for(let i=1;i<path.length;i++)segments.push({ax:path[i-1].x,ay:path[i-1].y,bx:path[i].x,by:path[i].y});
      }
    }
    contextMeasure??=document.createElement('canvas').getContext('2d');
    const measurement=contextMeasure;
    if(!measurement){discardContextMarkers();return;}
    const candidates:LabelCandidate[]=[];
    measurement.font='600 11px system-ui';
    for(const place of places) {
      const p=currentMap.project([place.longitude,place.latitude]);
      const text=place.kind==='country'?place.name.toUpperCase():place.name;
      const letterSpacing=place.kind==='country'?[...text].length*11*0.065:0;
      const labelWidth=Math.min(172,Math.ceil(measurement.measureText(text).width+letterSpacing)+18);
      const candidate={id:place.id,x:p.x,y:p.y,width:labelWidth,height:19,priority:place.priority};
      if(!segments.some(segment=>labelCrossesFlow(candidate,segment)))candidates.push(candidate);
    }
    // Table/flow markers take precedence; even a dense archive can place only
    // a small, viewport-scaled set of contextual labels.
    const limit=Math.min(zoom<5.5?6:zoom<10?14:32,Math.max(1,Math.floor(width*height/(zoom<10?40000:16000))));
    const chosen=selectLabels(candidates,width,height,limit,occupied);
    const byPlace=new Map(places.map(place=>[place.id,place]));
    const key=JSON.stringify(chosen.map(item=>byPlace.get(item.id)));
    if(key===contextKey)return;
    discardContextMarkers();contextKey=key;
    for(const item of chosen) {
      const place=byPlace.get(item.id);if(!place)continue;
      const element=document.createElement('span');
      element.className=`place-marker ${place.kind}`;
      element.setAttribute('aria-hidden','true');element.setAttribute('role','presentation');
      // Treat archive-provided place names as text, never HTML or links.
      element.textContent=place.name;
      contextMarkers.push(new maplibregl.Marker({element,anchor:'center'}).setLngLat([place.longitude,place.latitude]).addTo(currentMap));
    }
  }
  function flowLabelCandidate(border:Border,link:ProjectedLink,selectedPair:boolean):LabelCandidate {
    const named=border.label!==undefined;
    if(live)return {id:border.id,x:link.pixel[0],y:link.pixel[1],width:30*display,height:(loadLevel(border.capacity?.share)!=='normal'?24:13)*display,priority:(selectedPair?1e6:0)+Math.abs(border.flow.value??0)};
    return {id:border.id,x:link.pixel[0],y:link.pixel[1]+(named?39:33),
      width:named?Math.min(144,Math.max(100,border.label!.length*6+14)):80,
      height:named?32:20,priority:(selectedPair?1e6:0)+Math.abs(border.flow.value??0)};
  }
  // A live flow figure that would land on a zone tag or another figure moves to
  // a free spot beside its arrow before it is given up.
  function placeAround(candidates:LabelCandidate[],width:number,height:number,occupied:LabelCandidate[]) {
    const chosen:LabelCandidate[]=[];
    for(const item of [...candidates].sort((a,b)=>b.priority-a.priority)) {
      for(const [dx,dy] of [[0,0],[0,-14],[0,14],[20,0],[-20,0]]) {
        const moved={...item,x:item.x+dx*display,y:item.y+dy*display};
        if(selectLabels([moved],width,height,1,[...occupied,...chosen]).length){chosen.push(moved);break;}
      }
    }
    return chosen;
  }
  function renderMarkers(currentMap:GLMap,view:View) {
    const {data,active,withPrice,withFlow,activeSeries}=view;
    const focused=document.activeElement?.getAttribute('data-zone')??null;
    const focusedFlow=document.activeElement?.getAttribute('data-border')??null;
    discardMarkers();discardContextMarkers();
    const dense=isDense(data);
    const byId=new Map((data?.zones??[]).filter(zone=>isGeometryZone(zone.id)).map(zone=>[zone.id,zone]));
    const width=container.clientWidth,height=container.clientHeight;
    const projected=new Map<string,ProjectedLink>();
    const adjacentGlyphs=new Map<string,LabelCandidate[]>();
    if(withFlow)for(const border of data?.borders??[]) {
      const a=byId.get(border.a),b=byId.get(border.b);if(!a||!b||tooSmall(currentMap,border))continue;
      const link=projectedLink(currentMap,a,b,border.flow.value,border.parallelLane);if(!link)continue;
      projected.set(border.id,link);
      const points=link.path.map(p=>currentMap.project(p));
      const xs=points.map(p=>p.x),ys=points.map(p=>p.y);
      // Compact arrowhead or dot included in a conservative screen box.
      const box:LabelCandidate={id:`glyph:${border.id}`,x:(Math.min(...xs)+Math.max(...xs))/2,y:(Math.min(...ys)+Math.max(...ys))/2,
        width:Math.max(...xs)-Math.min(...xs)+18,height:Math.max(...ys)-Math.min(...ys)+18,priority:1};
      for(const id of [border.a,border.b]){const nearby=adjacentGlyphs.get(id)??[];nearby.push(box);adjacentGlyphs.set(id,nearby);}
    }
    const zoneCandidates:LabelCandidate[]=[];
    for(const zone of byId.values()) {
      if(live && zone.price?.value == null && zone.id !== active) continue;
      const point=currentMap.project([zone.longitude,zone.latitude]);
      const offset=zoneOffset(zone.id).map(n=>n*(live?display:1));
      const bounds=zoneById.get(zone.id)?.bounds;
      const area=bounds?(bounds[2]-bounds[0])*(bounds[3]-bounds[1]):0;
      const base:LabelCandidate={id:zone.id,x:point.x+offset[0],y:point.y-(live?0:21),width:live?38*display:100,height:live?30*display:46,priority:zone.id===active?1e6:zone.id===focused?9e5:area};
      // Prefer the existing representative anchor. If its price tag would
      // obscure an adjacent compact glyph, nudge the tag locally rather than
      // moving the geographic flow. Never force a zone label off the view.
      // Live figures move out of the way of a tag, so the tag stays on its area.
      const occupied=live?[]:adjacentGlyphs.get(zone.id)??[];
      const alternatives=[[0,0],[0,-28],[0,28],[-38,0],[38,0],[-38,-28],[38,-28],[-38,28],[38,28]];
      const candidate=occupied.length?alternatives.map(([dx,dy])=>({...base,x:base.x+dx,y:base.y+dy}))
        .find(item=>selectLabels([item],width,height,1,occupied).length>0)??base:base;
      zoneCandidates.push(candidate);
    }
    const count=Math.max(3,Math.floor(width*height/22000));
    // The actively selected named measurement is the primary reading, not
    // just a border between two zone tags. Reserve its label before nearby
    // context/zone tags (the selected zone polygon remains highlighted).
    let reserved:LabelCandidate[]=[];
    const selectedLink=withFlow?data?.borders.find(border=>border.id===activeSeries):undefined;
    if(selectedLink){const link=projected.get(selectedLink.id);
      if(link)reserved=selectLabels([flowLabelCandidate(selectedLink,link,true)],width,height,1);
    }
    const visibleZones=dense?selectLabels(zoneCandidates,width,height,live?zoneCandidates.length:Math.min(currentMap.getZoom()<4.5?8:18,count),reserved):zoneCandidates;
    for(const marker of visibleZones) {const zone=byId.get(marker.id);if(zone){const point=currentMap.project([zone.longitude,zone.latitude]);
      createZoneMarker(currentMap,zone,active,withPrice,focused,[marker.x-point.x,marker.y+(live?0:21)-point.y]);}}
    if(!withFlow)return;
    const borderCandidates:LabelCandidate[]=[];
    for(const border of data?.borders??[]) {
      const link=projected.get(border.id);if(!link)continue;
      const selectedPair=activeSeries!==undefined?border.id===activeSeries:border.a===active||border.b===active;
      const candidate=flowLabelCandidate(border,link,selectedPair);if(border.id===focusedFlow&&border.id!==activeSeries)candidate.priority+=900000;
      borderCandidates.push(candidate);
    }
    const visibleFlows=live?placeAround(borderCandidates,width,height,visibleZones)
      :dense?selectLabels(borderCandidates,width,height,Math.min(currentMap.getZoom()<4.5?5:12,count),visibleZones):borderCandidates;
    const byBorder=new Map((data?.borders??[]).map(border=>[border.id,border]));
    for(const marker of visibleFlows) {const border=byBorder.get(marker.id),link=projected.get(marker.id);if(border&&link){const base=flowLabelCandidate(border,link,false);createFlowMarker(currentMap,border,link,activeSeries,focusedFlow,[marker.x-base.x,marker.y-base.y]);}}
  }
  function updateMap(data: MapSnapshot | null, active: string, withPrice: boolean, withFlow: boolean,activeSeries?:string) {
    const currentMap=map;if(!currentMap)return;
    lastView={data,active,withPrice,withFlow,activeSeries};
    const byId=new Map((data?.zones??[]).filter(zone=>isGeometryZone(zone.id)).map(zone=>[zone.id,zone]));
    for(const feature of zones.features) {
      const zone=byId.get(feature.properties.internalId!);
      currentMap.setFeatureState({source:'zones',id:feature.id!},{color:withPrice?colorFor(zone?.price?.value):'#233240',selected:feature.properties.internalId===active});
    }
    const activeZone=byId.get(active);
    if(active!==previousActive&&activeZone) {
      previousActive=active;
      const point=currentMap.project([activeZone.longitude,activeZone.latitude]);
      if(point.x<50||point.x>container.clientWidth-50||point.y<70||point.y>container.clientHeight-50) currentMap.jumpTo({center:[activeZone.longitude,activeZone.latitude]});
    }
    const dense=isDense(data);
    const links:FeatureCollection<LineString>={type:'FeatureCollection',features:[]};
    const arrows:FeatureCollection<GeoPoint>={type:'FeatureCollection',features:[]};
    if(withFlow)for(const border of data?.borders??[]) {
      const a=byId.get(border.a),b=byId.get(border.b);if(!a||!b||tooSmall(currentMap,border))continue;
      const reading=border.flow.value,link=projectedLink(currentMap,a,b,reading,border.parallelLane);if(!link)continue;
      const selectedPair=activeSeries!==undefined?border.id===activeSeries:border.a===active||border.b===active;
      const opacity=dense&&!selectedPair&&!live?0.53:1;
      const level=loadLevel(border.capacity?.share);
      const color=live?(reading===null||reading===0?theme.missing:theme[level==='normal'?'arrow':level]):reading===null?'#91a5b7':reading===0?'#a7b6c4':border.id===activeSeries?'#f3e1a3':'#6ff0dc';
      if(link.kind!=='zero')links.features.push({type:'Feature',properties:{id:border.id,width:live?(level==='normal'?1.8:2.7)*display:flowWidth(reading),color,opacity,missing:link.kind==='missing'},geometry:{type:'LineString',coordinates:link.path}});
      if(link.kind!=='missing')arrows.features.push({type:'Feature',properties:{id:border.id,head:live?`head-${level}`:'direction-arrow',kind:link.kind,rotation:link.bearing,opacity:selectedPair||live?1:0.76,priority:border.id===activeSeries?2_000_000:selectedPair?1_000_000:Math.abs(reading??0)},geometry:{type:'Point',coordinates:link.head}});
    }
    (currentMap.getSource('flows') as GeoJSONSource).setData(links);
    (currentMap.getSource('flow-arrows') as GeoJSONSource).setData(arrows);
    renderMarkers(currentMap,lastView);
  }
  function installArrowImage(currentMap:GLMap) {
    // Small local icons pointing right at zero rotation, generated here rather
    // than fetched as a sprite.
    const ratio=live?display:1;
    const draw=(name:string,paint:(ctx:CanvasRenderingContext2D)=>void) => {
      const canvas=document.createElement('canvas');const size=Math.round(20*ratio);canvas.width=size;canvas.height=size;
      const ctx=canvas.getContext('2d');if(!ctx)return;
      ctx.scale(size/20,size/20);paint(ctx);
      const image=ctx.getImageData(0,0,size,size);
      // An image cannot change size in place.
      if(currentMap.hasImage(name))currentMap.removeImage(name);
      currentMap.addImage(name,image);
    };
    if(!live) {
      draw('direction-arrow',ctx=>{
        ctx.beginPath();ctx.moveTo(3,3);ctx.lineTo(17,10);ctx.lineTo(3,17);ctx.lineTo(6,10);ctx.closePath();
        ctx.fillStyle='#b3fff2';ctx.strokeStyle='#061421';ctx.lineWidth=2;ctx.stroke();ctx.fill();
      });
      return;
    }
    // An open head with its tip at the centre, so it ends where the line does.
    for(const [level,colour,line] of [['normal',theme.arrow,2.2],['warn',theme.warn,3],['full',theme.full,3]] as const) {
      draw(`head-${level}`,ctx=>{
        ctx.lineCap='round';ctx.lineJoin='round';
        for(const [stroke,width] of [[theme.casing,line+3],[colour,line]] as const) {
          ctx.beginPath();ctx.moveTo(3,4);ctx.lineTo(10,10);ctx.lineTo(3,16);ctx.strokeStyle=stroke;ctx.lineWidth=width;ctx.stroke();
        }
      });
    }
  }
  function applyTheme(currentMap:GLMap) {
    currentMap.setPaintProperty('sea','background-color',theme.sea);
    currentMap.setPaintProperty('zones-fill','fill-color',['coalesce',['feature-state','color'],theme.noPrice]);
    currentMap.setPaintProperty('zones-outline','line-color',['case',['boolean',['feature-state','selected'],false],theme.selected,theme.edge]);
    currentMap.setPaintProperty('flows-outline','line-color',theme.casing);
    currentMap.setPaintProperty('flows-outline','line-width',['+',['get','width'],3]);
    installArrowImage(currentMap);
    colourBasemap(currentMap,theme.dark);
  }
  // Select an unambiguous nearby rendered path, not an arbitrary link at
  // shared endpoints or crossings. Markers and table buttons always retain the
  // exact series identity even when paths overlap.
  function pickFlow(currentMap:GLMap,point:{x:number;y:number}):string|undefined {
    if(!onSelectBorder||!lastView?.withFlow)return;
    const hits=currentMap.queryRenderedFeatures([[point.x-4,point.y-4],[point.x+4,point.y+4]],{layers:['flows-outline','flow-zeroes','flow-heads']});
    const ids=[...new Set(hits.map(hit=>hit.properties?.id).filter((id):id is string=>typeof id==='string'))];
    if(ids.length===1)return ids[0];
    return undefined;
  }
  $effect(() => { if (loaded && live && map) { void theme; void display; applyTheme(map); } });
  $effect(() => { void theme; void allFlows; void display; if (loaded) updateMap(snapshot, selected, showPrice, showFlow,selectedSeries); });
  // A panel over the map must not hide the zone it describes.
  $effect(() => {
    const id=selected,{right,bottom}=covered,open=panelOpen,ready=!!snapshot?.zones.length;
    if(!loaded||!map||!open||!ready)return;
    untrack(()=>{
      const zone=snapshot?.zones.find(item=>item.id===id);if(!zone||!map)return;
      const point=map.project([zone.longitude,zone.latitude]);
      const width=container.clientWidth-right,height=container.clientHeight-bottom;
      if(point.x<50||point.x>width-50||point.y<50||point.y>height-40) map.panBy([point.x-width/2,point.y-height/2],{duration:0});
    });
  });
  onMount(() => {
    const controller = new AbortController();
    // Revocation propagates to other same-origin tabs when storage supports
    // events. A remote opt-in never starts a session in an already-open tab.
    function onPreference(event:StorageEvent) {
      if((event.key===ONLINE_PREFERENCE||event.key===null)&&onlineChosen&&!rememberedOnline(localPreference()))void selectContext(false);
    }
    window.addEventListener('storage',onPreference);
    try {
      map = new maplibregl.Map({ container, style, center: [15, 58.2], zoom: 4, minZoom: 2, maxZoom: 8, // The full-window live map is wider, so it needs wider bounds to fit all of Europe.
        maxBounds: live ? [[-75, 20], [95, 80]] : [[-37, 26], [57, 78]], dragRotate: false, pitchWithRotate: false, touchPitch: false, maxPitch: 0, attributionControl: { compact: true } });
      map.touchZoomRotate.disableRotation();
      // Keep keyboard pan/zoom accessible, but lock orientation so physical arrow bearings remain valid.
      map.keyboard.disableRotation();
      if(!untrack(()=>bare))map.addControl(new maplibregl.NavigationControl({ showCompass: false }), 'top-right');
      map.on('load', () => {
        if(map)installArrowImage(map);
        loaded = true; zoom(initialRegion);
        if (map && !controller.signal.aborted) void contextCapability(controller.signal).then(capability => {
          if(controller.signal.aborted||unavailable||!capability)return;
          onlineOffered=capability.online;localAvailable=capability.local;
          void selectContext(onlineOffered&&rememberedOnline(localPreference()));
        });
      });
      map.on('movestart',discardContextMarkers);
      // Each settled camera change reprojects the constant-screen-size glyphs.
      // Do not repeatedly rebuild DOM markers or recalculate polygon anchors
      // during MapLibre's own pan/zoom animation.
      map.on('moveend',()=>{if(map)zoomedOut=live&&map.getZoom()<allFlowsZoom();if(map&&lastView)updateMap(lastView.data,lastView.active,lastView.withPrice,lastView.withFlow,lastView.activeSeries);});
      map.on('idle',()=>{if(map)renderContextLabels(map);});
      map.on('click', event => {
        if(!map||!loaded)return;
        const borderId=pickFlow(map,event.point);
        if(borderId){onSelectBorder?.(borderId);return;}
        const zoneId=map.queryRenderedFeatures(event.point,{layers:['zones-fill']})[0]?.properties?.internalId;
        if (typeof zoneId === 'string' && isGeometryZone(zoneId)) onSelect(zoneId);
      });
      map.on('mousemove',event=>{
        if(!map||!loaded)return;
        const hasZone=map.queryRenderedFeatures(event.point,{layers:['zones-fill']}).some(feature=>isGeometryZone(feature.properties?.internalId));
        map.getCanvas().style.cursor=pickFlow(map,event.point)||hasZone?'pointer':'';
      });
      map.on('mouseout',()=>{if(map)map.getCanvas().style.cursor='';});
      map.on('error', event => {
        if (!loaded) { console.warn('Map unavailable', event.error); unavailable = true; }
        else if (map?.getSource(CONTEXT_SOURCE)&&!contextController?.signal.aborted) {
          const currentMap=map,active=contextController;
          const wasOnline=onlineChosen;
          active?.abort();
          contextStatus='unavailable';discardContextMarkers();
          queueMicrotask(()=>{
            if(controller.signal.aborted||active!==contextController)return;
            if(wasOnline){rememberOnline(localPreference(),false);void selectContext(false,true);}
            else removeBasemap(currentMap);
          });
        }
      });
      map.getCanvas().addEventListener('webglcontextlost', () => { unavailable = true;contextController?.abort();discardContextMarkers(); });
    } catch { unavailable = true; }
    const observer = new ResizeObserver(() => {map?.resize();if(bare&&loaded)zoom(initialRegion);if(map&&loaded&&lastView)updateMap(lastView.data,lastView.active,lastView.withPrice,lastView.withFlow,lastView.activeSeries);}); observer.observe(container);
    return () => { window.removeEventListener('storage',onPreference); controller.abort(); contextController?.abort(); observer.disconnect(); discardContextMarkers();discardMarkers(); map?.remove(); };
  });
</script>

<div class={["map-wrap", bare && "bare"]} style:--s={live?display:undefined}>
  <div class={ ["map", unavailable && "unavailable"] } bind:this={container} aria-label="Approximate European electricity bidding zones" role="region"></div>
  {#if unavailable}
    <div class="map-fallback" role="status"><strong>Map unavailable</strong><p>WebGL could not be opened. All readings remain available in the text tables.</p></div>
  {:else if !bare}
    <div class="map-buttons"><button type="button" onclick={() => zoom('nordic')}>Nordics</button><button type="button" onclick={() => zoom('europe')}>Europe</button></div>
    <span class="map-reference">{live&&zoomedOut&&!allFlows?`ZOOM IN FOR FLOWS UNDER ${LARGE_FLOW_MW} MW`:'SCHEMATIC FLOW · NOT CABLE ROUTES'}</span>
    <span class="context-label" role="status">{contextStatus === 'context' ? 'LOCAL OSM CONTEXT' : contextStatus === 'online' ? 'ONLINE OSM CONTEXT' : contextStatus === 'loading' ? 'LOADING MAP CONTEXT' : contextStatus === 'unavailable' ? 'CONTEXT UNAVAILABLE · ZONES ONLY' : 'APPROXIMATE ZONES'}</span>
  {/if}
  {@render overlay?.()}
</div>
{#if contextStatus === 'context' && !unavailable}
  <div class="context-credit">Map context: © <a href="https://www.openstreetmap.org/copyright">OpenStreetMap contributors</a> · <a href="https://docs.protomaps.com/basemaps/downloads">Protomaps</a> · <a href="https://opendatacommons.org/licenses/odbl/">ODbL</a> · Natural Earth. Coverage depends on the archive.</div>
{/if}
{#if contextStatus === 'online' && !unavailable}
  <div class="context-credit">Map context: <a href="https://openfreemap.org/">OpenFreeMap</a> · © <a href="https://openmaptiles.org/">OpenMapTiles</a> · © <a href="https://www.openstreetmap.org/copyright">OpenStreetMap contributors</a> · <a href="https://opendatacommons.org/licenses/odbl/">ODbL</a>. Geographic context is not electricity infrastructure.</div>
{/if}
{#if onlineOffered && !unavailable && !bare}
  <div class="online-choice">
    <button type="button" aria-pressed={onlineChosen} onclick={toggleOnline}>{onlineChosen?'Use offline map':'Online detailed map'}</button>
    <p>Optional detailed OpenStreetMap context. Enabling sends your IP, map area and site origin to OpenFreeMap; your choice is saved on this browser. <a href="https://openfreemap.org/tos/">Terms</a> · <a href="https://openfreemap.org/privacy/">Privacy</a>.</p>
    {#if onlineFailed}<p role="status">Online context unavailable. Using offline fallback; try again when ready.</p>{/if}
  </div>
{/if}
<style>
  .online-choice {display:flex;align-items:center;gap:8px;flex-wrap:wrap;font-size:12px;color:#bcd3de;padding-top:8px;}
  .online-choice p {margin:0;flex:1;min-width:160px;}
  .context-credit { font-size:11px; color:#bcd3de; padding:6px 0 0; }
  .map-wrap { position:relative; min-height: 430px; height: var(--overview-map-height, clamp(430px, 60vh, 690px)); overflow: hidden; background:#0a1a29; border-radius: 12px; }
  .map { width:100%; height:100%; }
  .map.unavailable { visibility:hidden; }
  .map-fallback { position:absolute; inset:0; display:grid; place-content:center; text-align:center; padding:24px; color:#d5e0ea; }
  .map-buttons { position:absolute; left:12px; top:12px; display:flex; gap:5px; }
  .map-buttons, .map-reference, .map-wrap :global(.maplibregl-ctrl) { zoom:var(--s,1); }
  .map-wrap.bare :global(.maplibregl-ctrl) { zoom:calc(var(--s,1) * .7); }
  .map-buttons button { padding: 7px 10px; }
  .context-label { position:absolute; top:51px; left:12px; font-size:10px; font-weight:700; letter-spacing:.08em; color:#d5e5e9; background:#071624e8; padding:5px 7px; border-radius:4px; pointer-events:none; }
  .map-reference { position:absolute; bottom:34px; left:12px; font-size:10px; font-weight:700; letter-spacing:.1em; background:#071624e8; padding:6px; border-radius:4px; color:#bcd3de; pointer-events:none; }
  :global(.zone-marker) { padding: 6px 9px; display:grid; text-align:center; min-width:64px; background:#102333e8; border:1px solid #698394; color:#f0f8ff; box-shadow:0 3px 8px #0006; border-radius:8px; cursor:pointer; }
  :global(.zone-marker.live-marker) { display:flex; align-items:center; gap:6px; padding:4px 7px; min-height:28px; }
  :global(.zone-marker.active) { outline:2px solid #f3e1a3; }
  :global(.zone-marker strong) { font-size:12px; letter-spacing:.1em; }
  :global(.zone-marker span) { font-size:10px; color:#e4edf0; white-space:nowrap; }
  :global(.place-marker) {font:600 11px system-ui,sans-serif;line-height:15px;max-width:172px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;pointer-events:none!important;color:#c2d0d5;text-shadow:0 1px 3px #071521,0 0 4px #071521;z-index:0;}
  :global(.place-marker.country) {letter-spacing:.065em;text-transform:uppercase;color:#b1c2cb;}
  :global(.place-marker.road) {font-size:10px;font-weight:450;color:#d4c7a6;}
  :global(.place-marker.city)::before {content:'·';margin-right:4px;color:#c2d0d5;}
  :global(.flow-marker) { pointer-events:none; display:grid; justify-items:center; gap:0; color:#b3fff2; }
  :global(.selectable-flow) { pointer-events:auto; background:transparent!important; border:0!important; padding:0; cursor:pointer; border-radius:4px; }
  :global(.selectable-flow[aria-pressed=true] .flow-label) { outline:2px solid #f3e1a3; }
  :global(.named-flow-label) {display:grid;justify-items:center;max-width:144px;white-space:nowrap;}
  :global(.named-flow-label strong) {font-size:10px;font-weight:650;overflow:hidden;text-overflow:ellipsis;max-width:134px;}
  :global(.zone-marker.live-marker) { display:grid; justify-items:center; gap:0; padding:0 3px; min-width:0; min-height:0; background:transparent; border:0; box-shadow:none; color:var(--map-ink,#fff); line-height:1.05; text-shadow:var(--map-halo); }
  :global(.zone-marker.live-marker:hover) { background:transparent; }
  :global(.zone-marker.live-marker strong) { font-size:calc(10px * var(--s,1)); font-weight:700; letter-spacing:.04em; }
  :global(.zone-marker.live-marker span) { font-size:calc(16px * var(--s,1)); font-weight:800; color:var(--map-ink,#fff); }
  :global(.zone-marker.live-marker.active) { outline:0; }
  :global(.zone-marker.live-marker.active span) { text-decoration:underline; text-underline-offset:2px; }
  :global(.flow-label.on-line) { display:grid; justify-items:center; line-height:1.05; padding:0 1px; background:none; color:var(--map-ink,#fff); font:750 calc(11.5px * var(--s,1)) system-ui; text-shadow:var(--map-halo); }
  :global(.flow-label.on-line b) { font-size:calc(10.5px * var(--s,1)); }
  :global(.flow-label.on-line b.warn) { color:var(--map-warn,#ffb347); }
  :global(.flow-label.on-line b.full) { color:var(--map-full,#ff6464); }
  :global(.selectable-flow[aria-pressed=true] .flow-label.on-line) { outline:2px solid var(--map-ink,#fff); }
  :global(.flow-label) { font:bold 10px system-ui; padding:3px 5px; border-radius:4px; background:#061421e8; white-space:nowrap; }
  :global(.maplibregl-ctrl-attrib) { background:#0e2230e8!important; color:#e2edf2!important; }
  :global(.maplibregl-ctrl-attrib a) { color:#e2edf2!important; }
  @media(max-width:600px) {.map-wrap { min-height: 360px; height: var(--overview-map-height, 52vh); }}
</style>
