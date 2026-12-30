/** Explicit browser-only OpenFreeMap contract. No URL from a request, style,
 * local archive or arbitrary TileJSON field is trusted as a fetch destination. */
export const ONLINE_TILEJSON='https://tiles.openfreemap.org/planet';
const TEMPLATE=/^https:\/\/tiles\.openfreemap\.org\/planet\/[0-9]{8}_[0-9]{6}_pt\/\{z\}\/\{x\}\/\{y\}\.pbf$/;
const REQUIRED=['boundary','building','landcover','landuse','place','transportation','water','waterway'];
export const ONLINE_PREFERENCE='control-room.openfreemap-consent.2026-12-19';
export type OnlineTiles={template:string;minzoom:0;maxzoom:14};
export type PreferenceStorage=Pick<Storage,'getItem'|'setItem'|'removeItem'>;

export function validateOnlineTileJson(value:unknown):OnlineTiles|null {
  if(!value||typeof value!=='object')return null;
  const data=value as Record<string,unknown>;
  if(data.tilejson!=='3.0.0'||data.minzoom!==0||data.maxzoom!==14||
     !Array.isArray(data.tiles)||data.tiles.length!==1||typeof data.tiles[0]!=='string'||!TEMPLATE.test(data.tiles[0])||
     !Array.isArray(data.vector_layers)||data.vector_layers.length>64)return null;
  const ids=new Set(data.vector_layers.map(layer=>layer&&typeof layer==='object'&&'id' in layer?layer.id:null));
  if(!REQUIRED.every(id=>ids.has(id)))return null;
  // Ignore remote attribution HTML, bounds, style, sprite, glyph and other
  // URLs. Only the exact reviewed tile template/schema enters MapLibre.
  return {template:data.tiles[0],minzoom:0,maxzoom:14};
}

export function onlineTileUrl(tiles:OnlineTiles,z:number,x:number,y:number):string|null {
  if(!TEMPLATE.test(tiles.template)||!Number.isInteger(z)||z<0||z>14||
     !Number.isInteger(x)||!Number.isInteger(y)||x<0||y<0||x>=2**z||y>=2**z)return null;
  return tiles.template.replace('{z}',String(z)).replace('{x}',String(x)).replace('{y}',String(y));
}

async function boundedBody(response:Response,limit:number):Promise<ArrayBuffer> {
  if(!response.ok||!response.body)throw new Error('Online map unavailable');
  const size=Number(response.headers.get('content-length'));
  if(Number.isFinite(size)&&size>limit){await response.body.cancel();throw new Error('Online map response too large');}
  const reader=response.body.getReader(),chunks:Uint8Array[]=[];
  let length=0;
  try {
    while(true) {
      const {done,value}=await reader.read();if(done)break;
      if(value.length>limit-length){await reader.cancel();throw new Error('Online map response too large');}
      chunks.push(value);length+=value.length;
    }
  } finally {reader.releaseLock();}
  const out=new Uint8Array(length);let offset=0;
  for(const chunk of chunks){out.set(chunk,offset);offset+=chunk.length;}
  return out.buffer;
}
const options=(signal:AbortSignal):RequestInit=>({signal:AbortSignal.any([signal,AbortSignal.timeout(15000)]),credentials:'omit',redirect:'error',referrerPolicy:'strict-origin'});

/** Called only after operator capability AND explicit browser choice. The
 * stable provider TileJSON points to the current reviewed-format snapshot. */
export async function fetchOnlineTileJson(signal:AbortSignal,fetcher:typeof fetch=fetch):Promise<OnlineTiles> {
  signal.throwIfAborted();
  const response=await fetcher(ONLINE_TILEJSON,options(signal));
  let value:unknown;
  try{value=JSON.parse(new TextDecoder().decode(await boundedBody(response,256*1024)));}
  catch{throw new Error('Online map metadata unavailable');}
  const valid=validateOnlineTileJson(value);if(!valid)throw new Error('Online map metadata incompatible');
  return valid;
}

/** Only MapLibre's normal interactive tile requests; no offline-region fetch. */
export async function fetchOnlineTile(tiles:OnlineTiles,z:number,x:number,y:number,signal:AbortSignal,fetcher:typeof fetch=fetch) {
  const url=onlineTileUrl(tiles,z,x,y);if(!url)throw new Error('Invalid map tile');
  signal.throwIfAborted();
  const response=await fetcher(url,options(signal));
  const data=await boundedBody(response,8*1024*1024);
  return {data,cacheControl:response.headers.get('cache-control')??undefined,expires:response.headers.get('expires')??undefined};
}

export function rememberedOnline(storage:PreferenceStorage|null):boolean {
  try{return storage?.getItem(ONLINE_PREFERENCE)==='yes';}catch{return false;}
}
export function rememberOnline(storage:PreferenceStorage|null,enabled:boolean):void {
  try{if(enabled)storage?.setItem(ONLINE_PREFERENCE,'yes');else storage?.removeItem(ONLINE_PREFERENCE);}catch{/* preference is optional */}
}
