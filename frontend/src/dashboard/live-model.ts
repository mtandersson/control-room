import type { LiveSeries, LiveSnapshot } from '../api/generated/types.gen';

export const at = (series: LiveSeries, ms: number) =>
  series.points.find(p => Date.parse(p.start) <= ms && ms < Date.parse(p.end)) ?? null;
export const latest = (series: LiveSeries) => series.points.at(-1) ?? null;
/** Wholesale value of one hour of the latest load, at the price of that same
 * interval. Null when either is missing; never a household bill. */
export function spotValuePerHour(price: LiveSeries, load: LiveSeries): number | null {
  const reading = latest(load);
  if (!reading) return null;
  const cost = at(price, Date.parse(reading.start));
  return cost ? reading.value * cost.value : null;
}
/** Settled days, newest first; a zone without that day is null. */
export function settledDays(zones: LiveSnapshot['settlement']) {
  const dates = [...new Set(zones.flatMap(z => z.days.map(d => d.date)))].sort().reverse();
  return dates.map(date => ({ date, gwh: zones.map(z => z.days.find(d => d.date === date)?.gwh ?? null) }));
}

// The map's ids where they are not the zone's market name.
const mapIds: Record<string, string> = {
  SE1: 'SE_1', SE2: 'SE_2', NO1: 'NO_1', NO3: 'NO_3', NO4: 'NO_4',
  DK1: 'DK_1', DE: 'DE_LU'
};
export const geometryZone = (id: string) => mapIds[id] ?? id;
export const liveZone = (id: string) =>
  Object.keys(mapIds).find(key => mapIds[key] === id) ?? id;
