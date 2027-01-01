import type { FlowSeries, Interval, Production } from '../api/generated/types.gen';
import { generationOf, lacking, listed, typeName } from './live-power.ts';
import { shortZone } from './price-scale.ts';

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
  /** Who the production and the consumption shown lack, or empty. */
  lacks: string; loadLacks: string;
  day: DayBalance;
};
const HOUR = 3_600_000;
/** Stored legacy intervals cannot establish the complete roster for these hours. */
const confirmedHours = (data: Production, points: Interval[]): Hours => {
  const hours = hourly(points);
  for (const start of data.unverified_hours ?? []) hours.delete(start * 1000);
  return hours;
};

/** Means of the hours that are covered in full. Sources report per 5, 15, 30
 * or 60 minutes, so an hour is the shortest period they have in common. */
export function hourly(points: Interval[]): Hours {
  const buckets = new Map<number, { start: number; end: number; value: number }[]>();
  for (const p of points) {
    const start = Date.parse(p.start), end = Date.parse(p.end);
    // These are sub-hourly or hourly power samples, not market-day averages.
    if (!(end > start && end - start <= HOUR) || !Number.isFinite(p.value)) continue;
    for (let h = Math.floor(start / HOUR) * HOUR; h < end; h += HOUR) {
      const bucket = buckets.get(h) ?? [];
      bucket.push({ start: Math.max(h, start), end: Math.min(h + HOUR, end), value: p.value });
      buckets.set(h, bucket);
    }
  }
  const means: Hours = new Map();
  for (const [hour, samples] of buckets) {
    let cursor = hour, energy = 0;
    for (const sample of samples.sort((a, b) => a.start - b.start)) {
      if (sample.start !== cursor) { cursor = NaN; break; } // gap or overlap
      energy += (sample.end - sample.start) * sample.value;
      cursor = sample.end;
    }
    if (cursor === hour + HOUR) means.set(hour, energy / HOUR);
  }
  return means;
}
/** Series that report most of the time. One that only reports now and then,
 * such as a reserve plant, must not decide which hours can be shown. */
function steady(all: Hours[]): Hours[] {
  const most = Math.max(0, ...all.map(h => h.size));
  return all.filter(h => h.size > 0 && h.size >= most * .75);
}
const newestShared = (all: Hours[]): number|null =>
  all.length ? [...all[0].keys()].filter(hour => all.every(h => h.has(hour))).reduce<number|null>((a, b) => a === null || b > a ? b : a, null) : null;

type DayBalance = {
  end: number; hours: number; last: number|null;
  /** In minus out, as a signed percentage of the larger energy total. */
  percent: number|null; estimate: 'production'|'consumption'|null;
};
export const MIN_DAY_HOURS = 18;
const DAY_HOURS = 24, GAP = .05, PERSISTENCE = .75;

/** Compare the last 24 *finished* UTC hours. Each included hour contributes
 * one hour of energy on both sides; never extrapolate a missing interval. */
function dayBalance(now: number, generation: Hours[], load: Hours, storage: Hours[],
  borders: { sign: number; hours: Hours }[]): DayBalance {
  const end = Math.floor(now / HOUR) * HOUR;
  const expected = [...generation, load, ...storage, ...borders.map(b => b.hours)];
  const reported: HourTotals[] = [];
  if (generation.length && load.size) for (let h = end - DAY_HOURS * HOUR; h < end; h += HOUR) {
    if (!expected.every(s => s.has(h))) continue;
    let supply = generation.reduce((sum, s) => sum + s.get(h)!, 0);
    let demand = storage.reduce((sum, s) => sum + s.get(h)!, load.get(h)!);
    for (const b of borders) {
      const netImport = b.sign * b.hours.get(h)!;
      supply += Math.max(netImport, 0); demand += Math.max(-netImport, 0);
    }
    reported.push({ at: h, supply, demand });
  }
  return summarizeBalanceHours(end, reported);
}
type HourTotals = { at: number; supply: number; demand: number };
/** Compare only reported complete hours. The caller establishes the source
 * and time coverage; no missing hour is extrapolated. */
export function summarizeBalanceHours(end: number, reported: HourTotals[]): DayBalance {
  const day: DayBalance = { end, hours: 0, last: null, percent: null, estimate: null };
  let input = 0, output = 0, positive = 0, negative = 0;
  for (const { at, supply, demand } of reported) {
    if (at < end - DAY_HOURS * HOUR || at >= end) continue;
    day.hours++; day.last = Math.max(day.last ?? at, at);
    input += supply; output += demand;
    const scale = Math.max(supply, demand);
    if (scale > 0) {
      if (supply - demand >= GAP * scale) positive++;
      if (demand - supply >= GAP * scale) negative++;
    }
  }
  const scale = Math.max(input, output);
  if (day.hours < MIN_DAY_HOURS || scale <= 0) return day;
  day.percent = 100 * (input - output) / scale;
  if (Math.abs(day.percent) >= GAP * 100
    && (day.percent > 0 ? positive : negative) >= PERSISTENCE * day.hours) {
    day.estimate = day.percent > 0 ? 'consumption' : 'production';
  }
  return day;
}

/** Who the sum of the types lacks in an hour. */
const lackingAt = (types: (ReturnType<typeof generationOf>[number] & { hours: Hours })[], at: number) =>
  lacking(types.filter(s => at + HOUR > s.short && s.hours.has(at)).map(s => ({ name: typeName(s.type), missing: s.missing })));

/** Consumption, apart from the values that lack someone. */
function loadOf(production: Production) {
  const load = production.consumption.find(s => s.type === 'load');
  const points = load?.points ?? [], missing = load?.partial?.missing ?? [];
  const from = missing.length ? Date.parse(load!.partial!.from) : Infinity;
  return { whole: points.filter(p => Date.parse(p.start) < from), short: { missing, points: points.filter(p => Date.parse(p.start) >= from) } };
}
/** What a zone produced, exchanged and used in the newest hour that all of it
 * is reported for. `flows` holds each of the zone's borders once. */
export function zoneBalance(zone: string, production: Production, flows: FlowSeries[], now = Date.now()): Balance {
  const named = (list: Production['generation']) => list.map(s => ({ name: typeName(s.type), type: s.type, hours: confirmedHours(production,s.points) }));
  const types = generationOf(production).map(s => ({ ...s, name: typeName(s.type), hours: confirmedHours(production,s.points) }));
  const generation = types, used = named(production.consumption);
  const { whole, short } = loadOf(production), load = confirmedHours(production,whole);
  const stores = used.filter(s => s.type !== 'load');
  const borders = flows.map(f => ({ name: `flow ${shortZone(f.a)}–${shortZone(f.b)}`, sign: f.b === zone ? 1 : -1, hours: confirmedHours(production,f.points) }));

  const made = steady(generation.map(s => s.hours)), crossed = steady(borders.map(b => b.hours));
  // Charging counts when it is reported as often as production is.
  const charged = steady([...generation, ...stores].map(s => s.hours)).filter(h => stores.some(s => s.hours === h));
  // A zone without connections has nothing to wait for.
  const at = made.length && load.size && (crossed.length || !flows.length) ? newestShared([...made, ...crossed, ...charged, load]) : null;
  // Consumption that lacks someone is shown when there is no other, but never
  // compared with production that does not.
  const part = !load.size && short.points.length > 0;
  const shownLoad = part ? confirmedHours(production,short.points) : load;
  const madeAt = at ?? newestShared(made), crossedAt = at ?? newestShared(crossed), loadAt = at ?? newestShared([shownLoad]);
  const sum = (hour: number|null, values: (number|undefined)[]): Reading|null => {
    const known = values.filter(v => v !== undefined);
    return hour === null || !known.length ? null : { at: hour, mw: known.reduce((a, b) => a + b, 0) };
  };
  const net = crossedAt === null ? [] : borders.flatMap(b => b.hours.has(crossedAt) ? [b.sign * b.hours.get(crossedAt)!] : []);
  const result = {
    production: sum(madeAt, madeAt === null ? [] : generation.map(s => s.hours.get(madeAt))),
    imports: sum(crossedAt, net.map(mw => Math.max(0, mw))),
    exports: sum(crossedAt, net.map(mw => Math.max(0, -mw))),
    load: sum(loadAt, loadAt === null ? [] : [shownLoad.get(loadAt)]),
    storage: sum(loadAt, loadAt === null ? [] : stores.map(s => s.hours.get(loadAt))),
  };
  const mw = (r: Reading|null) => r?.mw ?? 0;
  const absent = (hour: number|null, series: { name: string; hours: Hours }[], prefix = '') =>
    hour === null ? [] : series.filter(s => !s.hours.has(hour)).map(s => prefix + s.name);
  return {
    at, ...result, loadLacks: part ? listed(short.missing) : '',
    lacks: madeAt === null ? '' : lackingAt(types, madeAt),
    day: dayBalance(now, generation.map(s => s.hours), load, stores.map(s => s.hours), borders),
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

/** Index complete hours once so scrubbing never triggers a production request. */
function netHours(data: Production) {
  const values = new Map<number, {at:number; generated:number; used:number; net:number; lacks:string}>();
  if (data.generation_status !== 'ok' || data.consumption_status !== 'ok') return values;
  const types = generationOf(data).map(s => ({ ...s, hours: confirmedHours(data,s.points) })), made = types.map(s => s.hours);
  const load = loadOf(data).whole;
  const stores = data.consumption.filter(s => s.type !== 'load').map(s => confirmedHours(data,s.points));
  // Match zoneBalance: intermittent plants and charging only count when reported.
  const required = steady(made);
  if (!required.length) return values;
  // One that stopped being reported nationally is not a plant that ran now and
  // then: without it an hour would look like a shortage.
  const stopped = new Set(data.generation.filter(g => g.partial).map(g => g.type));
  required.push(...types.filter(s => stopped.has(s.type)).map(s => s.hours));
  required.push(...steady([...made, ...stores]).filter(h => stores.includes(h)));
  for (const [at, demand] of confirmedHours(data,load)) {
    if (!required.every(series => series.has(at))) continue;
    const sum = (series: Hours[]) => series.reduce((total, hours) => total + (hours.get(at) ?? 0), 0);
    const generated = sum(made), used = demand + sum(stores);
    // Who the sum lacks in this hour. The net is then higher than it says.
    const lacks = lackingAt(types, at);
    values.set(at, {at, generated, used, net: generated - used, lacks});
  }
  return values;
}

/** The last 30 hours are what a live value is taken from, so one from a day
 * before is not shown as the present. Sparse production types can report at
 * different rates over a full week. */
export function localNetSeries(data: Production) {
  const history = netHours(data);
  const cutoff = data.generated_at ? Date.parse(data.generated_at) - 30 * HOUR : -Infinity;
  const recent = (series: Production['generation']) => series.map(s => ({
    ...s, points: s.points.filter(p => Date.parse(p.start) >= cutoff)
  }));
  const live = netHours({...data, generation:recent(data.generation), consumption:recent(data.consumption)});
  return {history, latest: live.get(Math.max(...live.keys())) ?? null};
}

/** Never substitute an adjacent hour for missing historical measurements. */
export function localNet(series: ReturnType<typeof localNetSeries>, at: number|null = null) {
  return at === null ? series.latest : series.history.get(at) ?? null;
}
