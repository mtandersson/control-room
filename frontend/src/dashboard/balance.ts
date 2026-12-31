import type { Production } from './live-power';
import { typeName } from './live-power.ts';
import { shortZone } from './price-scale.ts';

type Interval = { start: string; end: string; value: number };
/** Flow on one border, positive a → b. */
export type FlowSeries = { a: string; b: string; points: Interval[] };
type Hours = Map<number, number>;
/** Mean power over the hour that starts at `at`. */
type Reading = { mw: number; at: number };
export type Balance = {
  /** The hour every part is for, or null when they share none. Each part then
   * has its own newest hour and there is no difference to show. */
  at: number|null;
  production: Reading|null; imports: Reading|null; exports: Reading|null;
  load: Reading|null; storage: Reading|null;
  /** Production and import less consumption, storage and export. */
  difference: number|null;
  /** Reported by the zone at times, or expected, but not in the shown hour. */
  missing: string[];
};
const HOUR = 3_600_000;

/** Means of the hours that are covered in full. Sources report per 5, 15, 30
 * or 60 minutes, so an hour is the shortest period they have in common. */
export function hourly(points: Interval[]): Hours {
  const sums = new Map<number, { covered: number; energy: number }>();
  for (const p of points) {
    const start = Date.parse(p.start), length = Date.parse(p.end) - start;
    const hour = Math.floor(start / HOUR) * HOUR;
    const sum = sums.get(hour) ?? { covered: 0, energy: 0 };
    sums.set(hour, { covered: sum.covered + length, energy: sum.energy + p.value * length });
  }
  return new Map([...sums].flatMap(([hour, s]) => s.covered === HOUR ? [[hour, s.energy / HOUR]] : []));
}
/** Series that report most of the time. One that only reports now and then,
 * such as a reserve plant, must not decide which hours can be shown. */
function steady(all: Hours[]): Hours[] {
  const most = Math.max(0, ...all.map(h => h.size));
  return all.filter(h => h.size > 0 && h.size >= most * .75);
}
const newestShared = (all: Hours[]): number|null =>
  all.length ? [...all[0].keys()].filter(hour => all.every(h => h.has(hour))).reduce<number|null>((a, b) => a === null || b > a ? b : a, null) : null;

/** What a zone produced, exchanged and used in the newest hour that all of it
 * is reported for. `flows` holds each of the zone's borders once. */
export function zoneBalance(zone: string, production: Production, flows: FlowSeries[]): Balance {
  const named = (list: Production['generation']) => list.map(s => ({ name: typeName(s.type), type: s.type, hours: hourly(s.points) }));
  const generation = named(production.generation), used = named(production.consumption);
  const load = used.find(s => s.type === 'load')?.hours ?? new Map();
  const stores = used.filter(s => s.type !== 'load');
  const borders = flows.map(f => ({ name: `flow ${shortZone(f.a)}–${shortZone(f.b)}`, sign: f.b === zone ? 1 : -1, hours: hourly(f.points) }));

  const made = steady(generation.map(s => s.hours)), crossed = steady(borders.map(b => b.hours));
  // Charging counts when it is reported as often as production is.
  const charged = steady([...generation, ...stores].map(s => s.hours)).filter(h => stores.some(s => s.hours === h));
  // A zone without connections has nothing to wait for.
  const at = made.length && load.size && (crossed.length || !flows.length) ? newestShared([...made, ...crossed, ...charged, load]) : null;
  const madeAt = at ?? newestShared(made), crossedAt = at ?? newestShared(crossed), loadAt = at ?? newestShared([load]);
  const sum = (hour: number|null, values: (number|undefined)[]): Reading|null => {
    const known = values.filter(v => v !== undefined);
    return hour === null || !known.length ? null : { at: hour, mw: known.reduce((a, b) => a + b, 0) };
  };
  const net = crossedAt === null ? [] : borders.flatMap(b => b.hours.has(crossedAt) ? [b.sign * b.hours.get(crossedAt)!] : []);
  const result = {
    production: sum(madeAt, madeAt === null ? [] : generation.map(s => s.hours.get(madeAt))),
    imports: sum(crossedAt, net.map(mw => Math.max(0, mw))),
    exports: sum(crossedAt, net.map(mw => Math.max(0, -mw))),
    load: sum(loadAt, loadAt === null ? [] : [load.get(loadAt)]),
    storage: sum(loadAt, loadAt === null ? [] : stores.map(s => s.hours.get(loadAt))),
  };
  const mw = (r: Reading|null) => r?.mw ?? 0;
  const absent = (hour: number|null, series: { name: string; hours: Hours }[], prefix = '') =>
    hour === null ? [] : series.filter(s => !s.hours.has(hour)).map(s => prefix + s.name);
  return {
    at, ...result,
    difference: at === null ? null : mw(result.production) + mw(result.imports) - mw(result.load) - mw(result.storage) - mw(result.exports),
    missing: [...absent(madeAt, generation), ...absent(crossedAt, borders), ...absent(loadAt, stores, 'charging of ')],
  };
}
/** The sums of what came in and what went out, when all of it is for one hour. */
export function sums(b: Balance): { in: number; out: number }|null {
  const mw = (r: Reading|null) => r?.mw ?? 0;
  return b.at === null ? null : { in: mw(b.production) + mw(b.imports), out: mw(b.load) + mw(b.storage) + mw(b.exports) };
}
/** The difference is so large that whole series are likely to be missing. */
export function incomplete(b: Balance): boolean {
  const both = sums(b);
  return both !== null && b.difference !== null && Math.abs(b.difference) > Math.max(both.in, both.out) * .15;
}
/** Net import of the latest readings, each border counted once, with the
 * oldest and newest of their times. */
export function netImport(zone: string, borders: { a: string; b: string; flow: { value: number|null; start: string } }[]) {
  const read = new Map<string, { mw: number; at: string }>();
  for (const b of borders) {
    if (b.flow.value === null || b.a !== zone && b.b !== zone) continue;
    const other = b.a === zone ? b.b : b.a;
    if (!read.has(other)) read.set(other, { mw: b.b === zone ? b.flow.value : -b.flow.value, at: b.flow.start });
  }
  if (!read.size) return null;
  const times = [...read.values()].map(r => r.at).sort((a, b) => Date.parse(a) - Date.parse(b));
  return { mw: [...read.values()].reduce((s, r) => s + r.mw, 0), from: times[0], to: times.at(-1)! };
}
