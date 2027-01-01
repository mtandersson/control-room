import { readTimeRoute } from './time-route.ts';

export const VIEWS = [
  ['map', 'Map'], ['area', 'Areas'], ['links', 'Links'], ['history', 'History'],
  ['data', 'Data'], ['coverage', 'Coverage'], ['sources', 'Sources'],
] as const;
export type View = typeof VIEWS[number][0] | 'wall';

export function readDashboardRoute(url: URL, now: number, fallbackZone: string) {
  const requested = url.searchParams.get('view');
  const view: View = requested === 'wall' ? 'wall' : VIEWS.find(([id]) => id === requested)?.[0] ?? 'map';
  const zone = url.searchParams.get('zone');
  const time = readTimeRoute(url, view, now);
  return {
    ...time, view,
    zone: zone || fallbackZone,
    explicitZone: !!zone,
    panel: view === 'map' && !!zone,
    invalidTime: !!time.error && time.at === null && url.searchParams.has('at'),
  };
}

// Coverage is stored-only and Sources is static. A selected Area instant
// still needs the dashboard readers but uses a separate price/history query.
export function usesLiveReaders(view: View) {
  return view !== 'coverage' && view !== 'sources';
}

export function canRefreshEurope(view: View, instant: number | null) {
  return usesLiveReaders(view) && (view !== 'area' || instant === null);
}
