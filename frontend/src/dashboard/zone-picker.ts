import type { ZoneAnchor } from '../api/generated/types.gen';
import { zoneChoices } from './model.ts';
import { liveZone } from './live-model.ts';
import { shortZone, zoneDisplayName } from './zone-display.ts';

const normal = (value:string) => value.normalize('NFKD').replace(/\p{M}/gu,'').toLowerCase().replace(/[^a-z0-9]+/g,' ').trim();
const compact = (value:string) => normal(value).replace(/ /g,'');

/** Filter only real map anchors. Match canonical IDs, user-facing codes and
 * display names; an exact code wins over a name containing those letters. */
export function mapZoneChoices(anchors:readonly ZoneAnchor[], query:string):ZoneAnchor[] {
  const term=normal(query),code=compact(query);
  const ordered=zoneChoices(anchors);
  if(!term)return ordered;
  return ordered.map((anchor,index)=>{
    const names=[anchor.label,zoneDisplayName(anchor.id)].map(normal);
    const codes=[anchor.id,shortZone(anchor.id),liveZone(anchor.id)].map(compact);
    const full=[...names,...codes].join(' ');
    const score=codes.includes(code)?0:codes.some(c=>c.startsWith(code))?1:names.some(n=>n===term)?2:
      names.some(n=>n.startsWith(term))?3:term.split(' ').every(word=>full.includes(word))?4:Infinity;
    return {anchor,index,score};
  }).filter(item=>Number.isFinite(item.score)).sort((a,b)=>a.score-b.score||a.index-b.index).map(item=>item.anchor);
}
