import type { FeatureCollection, MultiPolygon, Polygon } from 'geojson';
import { readZones } from './geometry';
import type { Town } from './place-labels';

export type MapDetail = { zones: ReturnType<typeof readZones>; lakes: FeatureCollection<Polygon|MultiPolygon>; places: Town[] };

let loading: Promise<MapDetail>|undefined;
/** Fetched on the first close look, as it is larger than the overview. */
export function loadDetail(): Promise<MapDetail> {
  loading ??= Promise.all([import('./assets/zones-detail.geojson?raw'), import('./assets/map-detail.json?raw')])
    .then(([zones, rest]) => ({ zones: readZones(zones.default), ...JSON.parse(rest.default) as Omit<MapDetail, 'zones'> }))
    .catch(error => { loading = undefined; throw error; });
  return loading;
}
