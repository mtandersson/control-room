export type LivePoint = { start: string; end: string; value: number };
export type LiveSeries = { status: 'ok'|'stale'|'unavailable'; fetched_at: string|null; source: string|null; points: LivePoint[] };
export type Maximum = { at: string; a_to_b: number|null; b_to_a: number|null };
export type LiveBorder = { a: string; b: string; link: string|null; flow: { at: string; mw: number }|null; flow_source: string|null; capacity_now: Maximum|null; capacity_at_flow: Maximum|null };
export type LiveSnapshot = {
  refreshing: boolean;
  mode: 'private-live'; generated_at: string;
  zones: { id: string; price: LiveSeries; load: LiveSeries }[];
  flow_status: LiveSeries['status']; fingrid_status: LiveSeries['status']|null; capacity_status: LiveSeries['status'];
  borders: LiveBorder[];
  energinet_status: LiveSeries['status'];
  settlement: { id: string; status: LiveSeries['status']; days: { date: string; gwh: number }[] }[];
  monthly_status: LiveSeries['status'];
  monthly_use: { months: string[]; gwh: (number|null)[][] }|null;
  sources: { id: string; attribution: string; terms: string; source: string }[];
};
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
/** The newest quarter differs sharply from the one an hour and a half before:
 * upstream values this recent are sometimes corrected later. */
export function suspectLatest(load: LiveSeries): boolean {
  const newest = load.points.at(-1), earlier = load.points.at(-7);
  return !!newest && !!earlier && earlier.value > 0 && Math.abs(newest.value / earlier.value - 1) > 0.15;
}
/** Maximum exchange in the direction the power actually moved. */
export function maximumInFlowDirection(border: LiveBorder): number | null {
  if (!border.flow || !border.capacity_at_flow) return null;
  return border.flow.mw >= 0 ? border.capacity_at_flow.a_to_b : border.capacity_at_flow.b_to_a;
}
