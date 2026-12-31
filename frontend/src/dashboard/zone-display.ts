import zones from './zone-catalog.json' with { type: 'json' };
import { geometryZone } from './live-model.ts';

const byId = new Map(zones.map(zone => [zone.id, zone]));
/** Full name for headings and selections; legacy URL/market IDs are resolved
 * without changing their meaning or the IDs used for data requests. */
export const zoneDisplayName = (id: string) => byId.get(geometryZone(id))?.label ?? id;
/** Compact label for maps, directional arrows and narrow tables. */
export const shortZone = (id: string) => byId.get(geometryZone(id))?.shortLabel ?? id;
