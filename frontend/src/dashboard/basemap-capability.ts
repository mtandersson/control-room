import { requireData } from '../api/client.ts';
import { getBasemap } from '../api/generated/sdk.gen.ts';

export type ContextCapability={local:boolean;online:boolean};

export async function contextCapability(signal:AbortSignal):Promise<ContextCapability|null>{
  try{
    const data=requireData(await getBasemap({signal,cache:'no-store'}));
    // Only a literal true from the server can enable either context source.
    if(!data||typeof data!=='object'||!('available' in data || 'online_available' in data))return null;
    return {local:data.available===true,online:data.online_available===true};
  }catch{return null;}
}
