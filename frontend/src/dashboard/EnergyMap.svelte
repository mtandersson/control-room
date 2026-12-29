<script lang="ts">
  import { onMount } from 'svelte';
  import maplibregl from 'maplibre-gl';
  import type { GeoJSONSource, Map as GLMap, Marker, StyleSpecification } from 'maplibre-gl';
  import type { FeatureCollection, LineString, Point as GeoPoint } from 'geojson';
  import 'maplibre-gl/dist/maplibre-gl.css';
  import { zones, isGeometryZone, zoneById, europeBounds } from './geometry';
  import { direction, flowWidth, formatValue, priceColor } from './model';
  import type { MapSnapshot, Border } from './model';
  import { selectLabels } from './marker-layout';
  import type { LabelCandidate } from './marker-layout';
  import { labelCrossesFlow, majorPlaces, MIN_PLACE_ZOOM } from './place-labels';
  import type { ScreenSegment, PlaceLabel } from './place-labels';
  import { attachBasemap, removeBasemap } from './basemap';
  import type { ContextStatus } from './basemap';

  let { snapshot, selected, onSelect, showPrice, showFlow, initialRegion='nordic', selectedSeries, onSelectBorder }: { snapshot: MapSnapshot | null; selected: string; onSelect: (id: string) => void; showPrice: boolean; showFlow: boolean; initialRegion?:'nordic'|'europe';selectedSeries?:string; onSelectBorder?:(id:string)=>void } = $props();
  let container: HTMLDivElement;
  let map: GLMap | undefined;
  let loaded = $state(false);
  let unavailable = $state(false);
  let contextStatus = $state<ContextStatus>('zones');
  let markers: Marker[] = [];
  let contextMarkers: Marker[] = [];
  let contextKey = '';
  let contextMeasure:CanvasRenderingContext2D|null|undefined;
  type View = {data:MapSnapshot|null;active:string;withPrice:boolean;withFlow:boolean;activeSeries?:string};
  let lastView:View|undefined;
  let previousActive:string|undefined;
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
      {id:'flow-heads',type:'symbol',source:'flow-arrows',filter:['==',['get','kind'],'arrow'],layout:{'icon-image':'direction-arrow','icon-rotate':['get','rotation'],'icon-rotation-alignment':'map','icon-allow-overlap':false,'symbol-sort-key':['get','priority'],'icon-size':['interpolate',['linear'],['zoom'],2,0.6,6,0.85]},paint:{'icon-opacity':['get','opacity']}},
      {id:'flow-zeroes',type:'circle',source:'flow-arrows',filter:['==',['get','kind'],'zero'],paint:{'circle-color':'#a7b6c4','circle-radius':3,'circle-stroke-color':'#061421','circle-stroke-width':1}},
    ],
  };
  function zoom(region: 'nordic' | 'europe') {
    if (!map) return;
    map.fitBounds(region === 'nordic' ? [[5, 53], [22.8, 63.5]] : europeBounds, { padding: 38, duration: 0 });
  }
  function discardMarkers() { markers.forEach(marker => marker.remove()); markers = []; }
  function discardContextMarkers() { contextMarkers.forEach(marker=>marker.remove()); contextMarkers=[]; contextKey=''; }
  function zoneOffset(id:string):[number,number] { return [id==='DK2'?-17:id==='SE4'?17:0,0]; }
  function isDense(data:MapSnapshot|null) { return (data?.zones.length??0)>12||(data?.borders.length??0)>12||!!data?.borders.some(border=>border.label!==undefined); }
  function projectedLink(currentMap:GLMap,a:MapSnapshot['zones'][number],b:MapSnapshot['zones'][number],value:number|null,lane=0) {
    const start=value!==null&&value<0?b:a,end=value!==null&&value<0?a:b;
    // The perpendicular displacement uses canonical endpoints even when the
    // observed flow reverses; parallel link identity never swaps its lane.
    const canonicalA=currentMap.project([a.longitude,a.latitude]),canonicalB=currentMap.project([b.longitude,b.latitude]);
    const dx=canonicalB.x-canonicalA.x,dy=canonicalB.y-canonicalA.y,norm=Math.hypot(dx,dy)||1;
    const displacement=lane*72;
    const pixel:[number,number]=[(canonicalA.x+canonicalB.x)/2-dy/norm*displacement,(canonicalA.y+canonicalB.y)/2+dx/norm*displacement];
    const midpoint=currentMap.unproject(pixel);
    const p1=currentMap.project([start.longitude,start.latitude]),p2=currentMap.project([end.longitude,end.latitude]);
    const bearing=Math.atan2(p2.y-p1.y,p2.x-p1.x)*180/Math.PI;
    const path:[number,number][]=[[start.longitude,start.latitude],...(lane!==0?[midpoint.toArray() as [number,number]]:[]),[end.longitude,end.latitude]];
    return {start,end,midpoint,bearing,pixel,path};
  }
  function createZoneMarker(currentMap:GLMap,zone:MapSnapshot['zones'][number],active:string,withPrice:boolean,focused:string|null) {
    const id=zone.id;
    const element=document.createElement('button'); element.type='button';element.className=`zone-marker${id===active?' active':''}`;
    element.setAttribute('aria-label',`Select ${zone.label}`);element.setAttribute('aria-pressed',String(id===active));element.dataset.zone=id;
    const tag=document.createElement('strong');tag.textContent=id;
    const price=document.createElement('span');price.textContent=withPrice?zone.price?.value==null?'No data':`${formatValue(zone.price.value)} €/MWh`:zone.label;
    element.append(tag,price);element.addEventListener('click',event=>{event.stopPropagation();onSelect(id);});
    markers.push(new maplibregl.Marker({element,anchor:'bottom',offset:zoneOffset(id)}).setLngLat([zone.longitude,zone.latitude]).addTo(currentMap));
    if(focused===id) element.focus({preventScroll:true});
  }
  function createFlowMarker(currentMap:GLMap,border:Border,link:ReturnType<typeof projectedLink>,dense:boolean,activeSeries:string|undefined,focused:string|null) {
    const reading=border.flow.value;
    const wrapper=document.createElement(onSelectBorder?'button':'div');wrapper.className='flow-marker';wrapper.dataset.border=border.id;if(border.label!==undefined){wrapper.dataset.link=border.label;wrapper.dataset.lane=String(border.parallelLane??0);}
    if(wrapper instanceof HTMLButtonElement){wrapper.type='button';wrapper.classList.add('selectable-flow');wrapper.setAttribute('aria-label',`Inspect ${border.label??`${border.a} ↔ ${border.b}`} physical flow`);wrapper.setAttribute('aria-pressed',String(border.id===activeSeries));wrapper.addEventListener('click',event=>{event.stopPropagation();onSelectBorder?.(border.id);});}else wrapper.setAttribute('aria-hidden','true');
    if(!dense) {
      const arrow=document.createElement('span');arrow.className='flow-arrow';arrow.textContent=reading===null?'?':reading===0?'●':'➤';
      if(reading!==null&&reading!==0) arrow.style.transform=`rotate(${link.bearing}deg)`;
      wrapper.append(arrow);
    }
    const label=document.createElement('span');label.className='flow-label';
    const value=reading===null?'No data':`${formatValue(Math.abs(reading))} MW`;
    if(border.label!==undefined){
      label.classList.add('named-flow-label');const name=document.createElement('strong');name.textContent=border.label;
      const amount=document.createElement('span');amount.className='flow-value';amount.textContent=value;label.append(name,amount);
    }else label.textContent=value;
    wrapper.title=border.label?`${border.label} · ${direction(border)}`:direction(border);wrapper.append(label);
    markers.push(new maplibregl.Marker({element:wrapper,anchor:dense?'top':'center',offset:dense?[0,5]:[0,0]}).setLngLat(link.midpoint).addTo(currentMap));
    if(focused===border.id)wrapper.focus({preventScroll:true});
  }
  function renderContextLabels(currentMap:GLMap) {
    const zoom=currentMap.getZoom(), view=lastView;
    if(contextStatus!=='context'||unavailable||!view||zoom<MIN_PLACE_ZOOM||!currentMap.getSource('osm-context')) {
      discardContextMarkers();return;
    }
    // Query only already-loaded local vector tiles after the camera settles.
    // An archive without places is still a valid context map.
    if(currentMap.isMoving()||!currentMap.isSourceLoaded('osm-context'))return;
    let places:PlaceLabel[];
    try {
      places=majorPlaces(currentMap.querySourceFeatures('osm-context',{sourceLayer:'places',filter:['any',['==',['get','kind'],'country'],['all',['==',['get','kind'],'locality'],['==',['get','kind_detail'],'city']]]}),zoom);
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
        const path=projectedLink(currentMap,a,b,border.flow.value,border.parallelLane).path.map(point=>currentMap.project(point));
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
    const limit=Math.min(zoom<5.5?6:14,Math.max(1,Math.floor(width*height/40000)));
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
  function flowLabelCandidate(border:Border,link:ReturnType<typeof projectedLink>,selectedPair:boolean):LabelCandidate {
    const named=border.label!==undefined;
    return {id:border.id,x:link.pixel[0],y:link.pixel[1]+(named?19:13),
      width:named?Math.min(144,Math.max(100,border.label!.length*6+14)):80,
      height:named?32:20,priority:(selectedPair?1e6:0)+Math.abs(border.flow.value??0)};
  }
  function renderMarkers(currentMap:GLMap,view:View) {
    const {data,active,withPrice,withFlow,activeSeries}=view;
    const focused=document.activeElement?.getAttribute('data-zone')??null;
    const focusedFlow=document.activeElement?.getAttribute('data-border')??null;
    discardMarkers();discardContextMarkers();
    const dense=isDense(data);
    const byId=new Map((data?.zones??[]).filter(zone=>isGeometryZone(zone.id)).map(zone=>[zone.id,zone]));
    const width=container.clientWidth,height=container.clientHeight;
    const zoneCandidates:LabelCandidate[]=[];
    for(const zone of byId.values()) {
      const point=currentMap.project([zone.longitude,zone.latitude]);const offset=zoneOffset(zone.id);
      const bounds=zoneById.get(zone.id)?.bounds;
      const area=bounds?(bounds[2]-bounds[0])*(bounds[3]-bounds[1]):0;
      zoneCandidates.push({id:zone.id,x:point.x+offset[0],y:point.y-21,width:100,height:46,priority:zone.id===active?1e6:zone.id===focused?9e5:area});
    }
    const count=Math.max(3,Math.floor(width*height/22000));
    // The actively selected named measurement is the primary reading, not
    // just a border between two zone tags. Reserve its label before nearby
    // context/zone tags (the selected zone polygon remains highlighted).
    let reserved:LabelCandidate[]=[];
    const selectedLink=withFlow?data?.borders.find(border=>border.id===activeSeries):undefined;
    if(selectedLink){const a=byId.get(selectedLink.a),b=byId.get(selectedLink.b);
      if(a&&b)reserved=selectLabels([flowLabelCandidate(selectedLink,projectedLink(currentMap,a,b,selectedLink.flow.value,selectedLink.parallelLane),true)],width,height,1);
    }
    const visibleZones=dense?selectLabels(zoneCandidates,width,height,Math.min(currentMap.getZoom()<4.5?8:18,count),reserved):zoneCandidates;
    for(const marker of visibleZones) {const zone=byId.get(marker.id);if(zone)createZoneMarker(currentMap,zone,active,withPrice,focused);}
    if(!withFlow)return;
    const projected=new Map<string,ReturnType<typeof projectedLink>>();
    const borderCandidates:LabelCandidate[]=[];
    for(const border of data?.borders??[]) {
      const a=byId.get(border.a),b=byId.get(border.b);if(!a||!b)continue;
      const link=projectedLink(currentMap,a,b,border.flow.value,border.parallelLane);projected.set(border.id,link);
      const selectedPair=activeSeries!==undefined?border.id===activeSeries:border.a===active||border.b===active;
      const candidate=flowLabelCandidate(border,link,selectedPair);if(border.id===focusedFlow&&border.id!==activeSeries)candidate.priority+=900000;
      borderCandidates.push(candidate);
    }
    const visibleFlows=dense?selectLabels(borderCandidates,width,height,Math.min(currentMap.getZoom()<4.5?5:12,count),visibleZones):borderCandidates;
    const byBorder=new Map((data?.borders??[]).map(border=>[border.id,border]));
    for(const marker of visibleFlows) {const border=byBorder.get(marker.id),link=projected.get(marker.id);if(border&&link)createFlowMarker(currentMap,border,link,dense,activeSeries,focusedFlow);}
  }
  function updateMap(data: MapSnapshot | null, active: string, withPrice: boolean, withFlow: boolean,activeSeries?:string) {
    const currentMap=map;if(!currentMap)return;
    lastView={data,active,withPrice,withFlow,activeSeries};
    const byId=new Map((data?.zones??[]).filter(zone=>isGeometryZone(zone.id)).map(zone=>[zone.id,zone]));
    for(const feature of zones.features) {
      const zone=byId.get(feature.properties.internalId!);
      currentMap.setFeatureState({source:'zones',id:feature.id!},{color:withPrice?priceColor(zone?.price?.value):'#233240',selected:feature.properties.internalId===active});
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
      const a=byId.get(border.a),b=byId.get(border.b);if(!a||!b)continue;
      const reading=border.flow.value,link=projectedLink(currentMap,a,b,reading,border.parallelLane),selectedPair=activeSeries!==undefined?border.id===activeSeries:border.a===active||border.b===active;
      const opacity=dense&&!selectedPair?0.53:1;
      const color=reading===null?'#91a5b7':reading===0?'#a7b6c4':border.id===activeSeries?'#f3e1a3':'#6ff0dc';
      links.features.push({type:'Feature',properties:{id:border.id,width:flowWidth(reading),color,opacity,missing:reading===null},geometry:{type:'LineString',coordinates:link.path}});
      if(dense&&reading!==null)arrows.features.push({type:'Feature',properties:{kind:reading===0?'zero':'arrow',rotation:link.bearing,opacity:selectedPair?1:0.76,priority:selectedPair?0:Math.max(1,100000-Math.abs(reading))},geometry:{type:'Point',coordinates:link.midpoint.toArray()}});
    }
    (currentMap.getSource('flows') as GeoJSONSource).setData(links);
    (currentMap.getSource('flow-arrows') as GeoJSONSource).setData(arrows);
    renderMarkers(currentMap,lastView);
  }
  function installArrowImage(currentMap:GLMap) {
    // A small local vector-style icon, pointing right at zero rotation. This is
    // generated once, not a remote sprite or glyph request.
    const canvas=document.createElement('canvas');canvas.width=20;canvas.height=20;
    const ctx=canvas.getContext('2d');if(!ctx)return;
    ctx.beginPath();ctx.moveTo(3,3);ctx.lineTo(17,10);ctx.lineTo(3,17);ctx.lineTo(6,10);ctx.closePath();
    ctx.fillStyle='#b3fff2';ctx.strokeStyle='#061421';ctx.lineWidth=2;ctx.stroke();ctx.fill();
    currentMap.addImage('direction-arrow',ctx.getImageData(0,0,20,20));
  }
  // Select an unambiguous nearby rendered path, not an arbitrary link at
  // shared endpoints or crossings. Markers and table buttons always retain the
  // exact series identity even when paths overlap.
  function pickFlow(currentMap:GLMap,point:{x:number;y:number}):string|undefined {
    if(!onSelectBorder||!lastView?.withFlow)return;
    const hits=currentMap.queryRenderedFeatures([[point.x-4,point.y-4],[point.x+4,point.y+4]],{layers:['flows-outline']});
    const ids=[...new Set(hits.map(hit=>hit.properties?.id).filter((id):id is string=>typeof id==='string'))];
    if(ids.length===1)return ids[0];
    return undefined;
  }
  $effect(() => { if (loaded) updateMap(snapshot, selected, showPrice, showFlow,selectedSeries); });
  onMount(() => {
    const controller = new AbortController();
    try {
      map = new maplibregl.Map({ container, style, center: [15, 58.2], zoom: 4, minZoom: 2, maxZoom: 8, maxBounds: [[-37, 26], [57, 78]], dragRotate: false, pitchWithRotate: false, touchPitch: false, maxPitch: 0, attributionControl: { compact: true } });
      map.touchZoomRotate.disableRotation();
      // Keep keyboard pan/zoom accessible, but lock orientation so physical arrow bearings remain valid.
      map.keyboard.disableRotation();
      map.addControl(new maplibregl.NavigationControl({ showCompass: false }), 'top-right');
      map.on('load', () => {
        if(map)installArrowImage(map);
        loaded = true; zoom(initialRegion);
        if (map && !controller.signal.aborted) void attachBasemap(map, controller.signal).then(status => {
          if (!controller.signal.aborted) {
            contextStatus = status === 'context' && !map?.getSource('osm-context') ? 'unavailable' : status;
            if(map)renderContextLabels(map);
          }
        });
      });
      map.on('movestart',discardContextMarkers);
      map.on('moveend',()=>{if(map&&lastView&&isDense(lastView.data)){
        if(lastView.data?.borders.some(border=>!!border.parallelLane))updateMap(lastView.data,lastView.active,lastView.withPrice,lastView.withFlow,lastView.activeSeries);
        else renderMarkers(map,lastView);
      }});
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
        else if (map?.getSource('osm-context')) {
          const currentMap = map;
          contextStatus = 'unavailable';discardContextMarkers();
          queueMicrotask(() => { if (!controller.signal.aborted) removeBasemap(currentMap); });
        }
      });
      map.getCanvas().addEventListener('webglcontextlost', () => { unavailable = true;discardContextMarkers(); });
    } catch { unavailable = true; }
    const observer = new ResizeObserver(() => map?.resize()); observer.observe(container);
    return () => { controller.abort(); observer.disconnect(); discardContextMarkers();discardMarkers(); map?.remove(); };
  });
</script>

<div class="map-wrap">
  <div class={ ["map", unavailable && "unavailable"] } bind:this={container} aria-label="Approximate European electricity bidding zones" role="region"></div>
  {#if unavailable}
    <div class="map-fallback" role="status"><strong>Map unavailable</strong><p>WebGL could not be opened. All readings remain available in the text tables.</p></div>
  {:else}
    <div class="map-buttons"><button type="button" onclick={() => zoom('nordic')}>Nordics</button><button type="button" onclick={() => zoom('europe')}>Europe</button></div>
    <span class="map-reference">SCHEMATIC FLOW · NOT CABLE ROUTES</span>
    <span class="context-label" role="status">{contextStatus === 'context' ? 'LOCAL OSM CONTEXT' : contextStatus === 'unavailable' ? 'CONTEXT UNAVAILABLE · ZONES ONLY' : 'APPROXIMATE ZONES'}</span>
  {/if}
</div>
{#if contextStatus === 'context' && !unavailable}
  <div class="context-credit">Map context: © <a href="https://www.openstreetmap.org/copyright">OpenStreetMap contributors</a> · <a href="https://docs.protomaps.com/basemaps/downloads">Protomaps</a> · <a href="https://opendatacommons.org/licenses/odbl/">ODbL</a> · Natural Earth. Coverage depends on the archive.</div>
{/if}
<style>
  .context-credit { font-size:11px; color:#bcd3de; padding:6px 0 0; }
  .map-wrap { position:relative; min-height: 430px; height: clamp(430px, 60vh, 690px); overflow: hidden; background:#0a1a29; border-radius: 12px; }
  .map { width:100%; height:100%; }
  .map.unavailable { visibility:hidden; }
  .map-fallback { position:absolute; inset:0; display:grid; place-content:center; text-align:center; padding:24px; color:#d5e0ea; }
  .map-buttons { position:absolute; left:12px; top:12px; display:flex; gap:5px; }
  .map-buttons button { padding: 7px 10px; }
  .context-label { position:absolute; top:51px; left:12px; font-size:10px; font-weight:700; letter-spacing:.08em; color:#d5e5e9; background:#071624e8; padding:5px 7px; border-radius:4px; pointer-events:none; }
  .map-reference { position:absolute; bottom:34px; left:12px; font-size:10px; font-weight:700; letter-spacing:.1em; background:#071624e8; padding:6px; border-radius:4px; color:#bcd3de; pointer-events:none; }
  :global(.zone-marker) { padding: 6px 9px; display:grid; text-align:center; min-width:64px; background:#102333e8; border:1px solid #698394; color:#f0f8ff; box-shadow:0 3px 8px #0006; border-radius:8px; cursor:pointer; }
  :global(.zone-marker.active) { outline:2px solid #f3e1a3; }
  :global(.zone-marker strong) { font-size:12px; letter-spacing:.1em; }
  :global(.zone-marker span) { font-size:10px; color:#e4edf0; white-space:nowrap; }
  :global(.place-marker) {font:600 11px system-ui,sans-serif;line-height:15px;max-width:172px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;pointer-events:none!important;color:#c2d0d5;text-shadow:0 1px 3px #071521,0 0 4px #071521;z-index:0;}
  :global(.place-marker.country) {letter-spacing:.065em;text-transform:uppercase;color:#b1c2cb;}
  :global(.place-marker.city)::before {content:'·';margin-right:4px;color:#c2d0d5;}
  :global(.flow-marker) { pointer-events:none; display:grid; justify-items:center; gap:0; color:#b3fff2; }
  :global(.selectable-flow) { pointer-events:auto; background:transparent!important; border:0!important; padding:0; cursor:pointer; border-radius:4px; }
  :global(.selectable-flow[aria-pressed=true] .flow-label) { outline:2px solid #f3e1a3; }
  :global(.flow-arrow) { display:inline-block; font-size:23px; line-height:22px; text-shadow:0 0 3px #001c24, 0 0 6px #001c24; }
  :global(.named-flow-label) {display:grid;justify-items:center;max-width:144px;white-space:nowrap;}
  :global(.named-flow-label strong) {font-size:10px;font-weight:650;overflow:hidden;text-overflow:ellipsis;max-width:134px;}
  :global(.flow-label) { font:bold 10px system-ui; padding:3px 5px; border-radius:4px; background:#061421e8; white-space:nowrap; }
  :global(.maplibregl-ctrl-attrib) { background:#0e2230e8!important; color:#e2edf2!important; }
  :global(.maplibregl-ctrl-attrib a) { color:#e2edf2!important; }
  @media(max-width:600px) {.map-wrap { min-height: 360px; height: 52vh; }}
</style>
