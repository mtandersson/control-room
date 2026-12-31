import type { FeatureCollection, Polygon, MultiPolygon } from 'geojson';
import raw from './assets/zones.geojson?raw';
export type ZoneProperties = { zone: string; name: string; status?: string; internalId?: string };

/** Retain the source zone ID and map only our pilot IDs to canonical API IDs. */
export const readZones = (json: string): FeatureCollection<Polygon | MultiPolygon, ZoneProperties> => ({
  type: 'FeatureCollection',
  features: (JSON.parse(json) as FeatureCollection<Polygon | MultiPolygon, ZoneProperties>).features.map(feature => ({
    ...feature,
    properties: {
      ...feature.properties,
      internalId: ({ SE_3: 'SE3', SE_4: 'SE4', DK_2: 'DK2' } as Record<string, string>)[feature.properties.zone] ?? feature.properties.zone,
    },
    id: feature.properties.zone,
  })),
});
export const zones = readZones(raw);

export const zoneList = zones.features.map(feature => {
  const polygons = feature.geometry.type === 'Polygon' ? [feature.geometry.coordinates] : feature.geometry.coordinates;
  const coordinates = polygons.flat(2);
  const xs = coordinates.map(point => point[0]), ys = coordinates.map(point => point[1]);
  return { id: feature.properties.internalId!, sourceId: feature.properties.zone, label: feature.properties.name, marketStatus: feature.properties.status, bounds: [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)] as const };
}).sort((a,b) => a.id.localeCompare(b.id));
export const isGeometryZone = (id: string | null) => zoneList.some(item => item.id === id);

export const zoneById = new Map(zoneList.map(zone=>[zone.id,zone]));
