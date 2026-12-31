import * as maplibregl from 'maplibre-gl';
import type { LayerSpecification, Map as GLMap } from 'maplibre-gl';
import workerUrl from 'maplibre-gl/dist/maplibre-gl-worker.mjs?worker&url';
import { fetchOnlineTile, fetchOnlineTileJson } from './online-map';
import type { OnlineTiles } from './online-map';

// MapLibre cannot find its worker by itself once Vite has bundled it.
maplibregl.setWorkerUrl(workerUrl);

// Two independently documented vector schemas, one muted geographic palette.
// No externally supplied styles, glyphs, sprites, gazetteers or HTML.
export const CONTEXT_SOURCE='osm-context';
const source=CONTEXT_SOURCE;
const localCredit = '© <a href="https://www.openstreetmap.org/copyright">OpenStreetMap contributors</a> · <a href="https://docs.protomaps.com/basemaps/downloads">Protomaps</a> · <a href="https://opendatacommons.org/licenses/odbl/">ODbL</a> · Natural Earth';
const onlineCredit = '<a href="https://openfreemap.org/">OpenFreeMap</a> · © <a href="https://openmaptiles.org/">OpenMapTiles</a> · © <a href="https://www.openstreetmap.org/copyright">OpenStreetMap contributors</a> · <a href="https://opendatacommons.org/licenses/odbl/">ODbL</a>';
const water='#0a1a29',earth='#37444d',parks='#334c43',urban='#48525b',minorRoad='#b1b8b7',majorRoad='#d4c7a6';
const localLayers:LayerSpecification[]=[
  {id:'osm-earth',type:'fill',source,'source-layer':'earth',paint:{'fill-color':earth}},
  {id:'osm-landcover',type:'fill',source,'source-layer':'landcover',paint:{'fill-color':['match',['get','kind'],'forest',parks,'farmland','#465248','urban_area',urban,'glacier','#68737d','#3c4950'],'fill-opacity':0.7}},
  {id:'osm-landuse',type:'fill',source,'source-layer':'landuse',minzoom:7,paint:{'fill-color':['match',['get','kind'],['forest','wood','park','nature_reserve'],parks,['residential','commercial','industrial'],urban,'#3f4b51'],'fill-opacity':0.65}},
  {id:'osm-water',type:'fill',source,'source-layer':'water',paint:{'fill-color':water}},
  {id:'osm-waterway',type:'line',source,'source-layer':'water',filter:['all',['==',['geometry-type'],'LineString'],['match',['get','kind_detail'],['river','stream','canal'],true,false]],minzoom:7,paint:{'line-color':'#436d82','line-opacity':0.8,'line-width':['interpolate',['linear'],['zoom'],7,0.5,14,2]}},
  {id:'osm-buildings',type:'fill',source,'source-layer':'buildings',minzoom:12,filter:['==',['get','kind'],'building'],paint:{'fill-color':'#64717a','fill-opacity':0.65}},
  {id:'osm-boundaries',type:'line',source,'source-layer':'boundaries',filter:['match',['get','kind'],['country','region'],true,false],paint:{'line-color':'#8297a0','line-opacity':0.7,'line-width':1}},
  {id:'osm-roads',type:'line',source,'source-layer':'roads',minzoom:5,filter:['match',['get','kind'],['highway','major_road'],true,false],paint:{'line-color':majorRoad,'line-opacity':0.75,'line-width':['interpolate',['linear'],['zoom'],5,0.6,8,1.1,14,2.4]}},
  {id:'osm-minor-roads',type:'line',source,'source-layer':'roads',minzoom:10,filter:['match',['get','kind'],['minor_road','other_road','path'],true,false],paint:{'line-color':minorRoad,'line-opacity':0.7,'line-width':['interpolate',['linear'],['zoom'],10,0.6,14,1.8]}},
];
const onlineLayers:LayerSpecification[]=[
  // OpenMapTiles water polygons include oceans; unlike Protomaps there is no
  // earth source-layer. This neutral ground is removed on fallback.
  {id:'online-earth',type:'background',paint:{'background-color':earth}},
  {id:'online-landcover',type:'fill',source,'source-layer':'landcover',paint:{'fill-color':['match',['get','class'],['wood','grass'],parks,'farmland','#465248','ice','#68737d','#3c4950'],'fill-opacity':0.7}},
  {id:'online-landuse',type:'fill',source,'source-layer':'landuse',minzoom:6,paint:{'fill-color':['match',['get','class'],['park','cemetery','forest'],parks,['residential','commercial','industrial'],urban,'#3f4b51'],'fill-opacity':0.6}},
  {id:'online-park',type:'fill',source,'source-layer':'park',minzoom:7,paint:{'fill-color':parks,'fill-opacity':0.55}},
  {id:'online-water',type:'fill',source,'source-layer':'water',paint:{'fill-color':water}},
  {id:'online-waterway',type:'line',source,'source-layer':'waterway',minzoom:6,paint:{'line-color':'#436d82','line-opacity':0.8,'line-width':['interpolate',['linear'],['zoom'],6,0.6,14,2]}},
  {id:'online-buildings',type:'fill',source,'source-layer':'building',minzoom:13,paint:{'fill-color':'#64717a','fill-opacity':0.65,'fill-outline-color':'#59666f'}},
  {id:'online-boundary',type:'line',source,'source-layer':'boundary',filter:['all',['<=',['get','admin_level'],4],['!=',['get','maritime'],1]],paint:{'line-color':'#8297a0','line-width':1,'line-opacity':0.65}},
  {id:'online-major-roads',type:'line',source,'source-layer':'transportation',minzoom:5,filter:['match',['get','class'],['motorway','trunk','primary','secondary','tertiary'],true,false],paint:{'line-color':majorRoad,'line-opacity':0.8,'line-width':['interpolate',['linear'],['zoom'],5,0.6,9,1.2,14,2.7]}},
  {id:'online-minor-roads',type:'line',source,'source-layer':'transportation',minzoom:10,filter:['match',['get','class'],['minor','service','track','path'],true,false],paint:{'line-color':minorRoad,'line-opacity':0.75,'line-width':['interpolate',['linear'],['zoom'],10,0.6,14,1.8]}},
  {id:'online-rail',type:'line',source,'source-layer':'transportation',minzoom:9,filter:['==',['get','class'],'rail'],paint:{'line-color':'#87949a','line-width':1,'line-opacity':0.55,'line-dasharray':[2,2]}},
];
// The light theme uses the same layers with each colour exchanged.
const lightColours:Record<string,string>={
  [water]:'#cfe0ef',[earth]:'#eef0ea',[parks]:'#cfe3cd',[urban]:'#dcdcd8',[minorRoad]:'#a3a8a6',[majorRoad]:'#b08d3c',
  '#465248':'#e4e8d2','#68737d':'#f7fafc','#3c4950':'#e4e8e2','#3f4b51':'#e2e5de','#436d82':'#8db4cf',
  '#64717a':'#c6c7c4','#59666f':'#b0b2af','#8297a0':'#7b8b95','#87949a':'#8b9499',
};
export function recolour(value:unknown,dark:boolean):unknown{
  if(dark)return value;
  return typeof value==='string'?lightColours[value]??value:Array.isArray(value)?value.map(item=>recolour(item,dark)):value;
}
/** Gives the installed context layers the colours of the theme. */
export function colourBasemap(map:GLMap,dark:boolean){
  for(const layer of [...localLayers,...onlineLayers])if(map.getLayer(layer.id))
    for(const [name,value] of Object.entries(layer.paint??{}))if(name.endsWith('color'))map.setPaintProperty(layer.id,name as 'fill-color',recolour(value,dark) as string);
}
const layerIds=[...localLayers,...onlineLayers].map(layer=>layer.id);
export type ContextStatus='zones'|'context'|'online'|'loading'|'unavailable';
export type ContextCapability={local:boolean;online:boolean};

export async function contextCapability(signal:AbortSignal):Promise<ContextCapability|null>{
  try{
    const response=await fetch('/api/v1/basemap',{signal,cache:'no-store'});
    if(!response.ok)return null;
    const value:unknown=await response.json();
    if(!value||typeof value!=='object')return null;
    const cap=value as Record<string,unknown>;
    return {local:cap.available===true,online:cap.online_available===true};
  }catch{return null;}
}

// A custom protocol restricts every viewport tile to our validated snapshot
// and prevents a stale worker from fetching after the user turns online off.
// No remote style JSON, redirect, application proxy or offline download.
type OnlineSession={tiles:OnlineTiles;controller:AbortController};
const sessions=new Map<string,OnlineSession>();
const onlineByMap=new WeakMap<GLMap,string>();
let nextSession=0,onlineProtocol=false;
function ensureOnlineProtocol(){
  if(onlineProtocol)return;
  maplibregl.addProtocol('cr-online',async (request,abort)=>{
    const match=/^cr-online:\/\/([0-9]+)\/([0-9]+)\/([0-9]+)\/([0-9]+)\.pbf$/.exec(request.url);
    const session=match?sessions.get(match[1]):undefined;
    if(!match||!session||session.controller.signal.aborted)throw new Error('Online map not enabled');
    return fetchOnlineTile(session.tiles,Number(match[2]),Number(match[3]),Number(match[4]),AbortSignal.any([abort.signal,session.controller.signal]));
  });
  onlineProtocol=true;
}
function releaseOnline(map:GLMap){
  const id=onlineByMap.get(map);if(id){sessions.get(id)?.controller.abort();sessions.delete(id);onlineByMap.delete(map);}
}
export function removeBasemap(map:GLMap){
  releaseOnline(map);
  for(const id of layerIds)if(map.getLayer(id))map.removeLayer(id);
  if(map.getSource(source))map.removeSource(source);
  if(map.getLayer('zones-fill'))map.setPaintProperty('zones-fill','fill-opacity',0.94);
  map.setMaxZoom(8);
}
function installLayers(map:GLMap,layers:LayerSpecification[],ids?:Set<string>){
  for(const layer of layers){
    if(ids&&'source-layer' in layer&&!ids.has(layer['source-layer']!))continue;
    map.addLayer(layer,'zones-fill');
  }
  // Macro-scale thematic color, progressively transparent geographic detail.
  map.setPaintProperty('zones-fill','fill-opacity',['interpolate',['linear'],['zoom'],2,0.65,7,0.4,11,0.18,14,0.1]);
}

let protocol:import('pmtiles').Protocol|undefined;
export async function attachLocalBasemap(map:GLMap,signal:AbortSignal):Promise<ContextStatus>{
  try{
    const url=new URL('/assets/basemap.pmtiles',window.location.origin).href;
    const {Protocol,PMTiles}=await import('pmtiles');
    const archive=new PMTiles(url);
    const header=await archive.getHeader(),metadata=await archive.getMetadata();
    const ids=protomapsLayers(metadata);
    if(header.tileType!==1||header.minLon>=header.maxLon||header.minLat>=header.maxLat||!ids)return 'unavailable';
    if(signal.aborted)return 'zones';
    if(!protocol){protocol=new Protocol({metadata:false});maplibregl.addProtocol('pmtiles',protocol.tile);}
    protocol.add(archive);
    map.addSource(source,{type:'vector',url:`pmtiles://${url}`,attribution:localCredit});
    installLayers(map,localLayers,ids);
    map.setMaxZoom(Math.max(8,Math.min(16,header.maxZoom+2)));
    return 'context';
  }catch{if(!signal.aborted)removeBasemap(map);return 'unavailable';}
}
function protomapsLayers(value:unknown):Set<string>|null{
  if(!value||typeof value!=='object'||!('vector_layers' in value)||!Array.isArray(value.vector_layers))return null;
  const ids=new Set<string>(value.vector_layers.flatMap(layer=>layer&&typeof layer==='object'&&typeof layer.id==='string'?[layer.id]:[]));
  return ids.has('earth')&&ids.has('water')?ids:null;
}

export async function attachOnlineBasemap(map:GLMap,signal:AbortSignal):Promise<ContextStatus>{
  try{
    const tiles=await fetchOnlineTileJson(signal);if(signal.aborted)return 'zones';
    ensureOnlineProtocol();
    const id=String(++nextSession),controller=new AbortController();
    signal.addEventListener('abort',()=>{controller.abort();sessions.delete(id);},{once:true});
    sessions.set(id,{tiles,controller});onlineByMap.set(map,id);
    map.addSource(source,{type:'vector',tiles:[`cr-online://${id}/{z}/{x}/{y}.pbf`],minzoom:tiles.minzoom,maxzoom:tiles.maxzoom,attribution:onlineCredit});
    installLayers(map,onlineLayers);
    map.setMaxZoom(16);
    return 'online';
  }catch{if(!signal.aborted)removeBasemap(map);return 'unavailable';}
}
