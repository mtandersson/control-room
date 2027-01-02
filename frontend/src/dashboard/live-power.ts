/** The values of the production and frequency routes, as the panels show them. */
import type { Credit, Production, Usual } from '../api/generated/types.gen';
import { confidenceOf, preliminary, typicalRange, type NormalRange } from './normal-range.ts';

const NAMES: Record<string, string> = {
  offshore_wind: 'Offshore wind',
  onshore_wind: 'Onshore wind',
  plants_ge_100mw: 'Plants ≥ 100 MW',
  plants_lt_100mw: 'Plants < 100 MW',
  nuclear: 'Nuclear',
  hydro_water_reservoir: 'Hydro',
  hydro_run_of_river: 'Run of river',
  hydro_run_of_river_and_poundage: 'Run of river',
  hydro_pumped_storage: 'Pumped hydro',
  wind_onshore: 'Wind',
  wind_offshore: 'Offshore wind',
  solar: 'Solar',
  fossil_gas: 'Gas',
  fossil_hard_coal: 'Hard coal',
  fossil_brown_coal_lignite: 'Lignite',
  fossil_oil: 'Oil',
  energy_storage: 'Batteries',
  biomass: 'Biomass',
  waste: 'Waste',
  geothermal: 'Geothermal',
  other: 'Other',
  combined_heat_and_power: 'Heat and power',
  fossil_peat: 'Peat',
  waste_heat: 'Waste heat',
};
export const typeName = (type: string) =>
  NAMES[type] ?? type.replaceAll('_', ' ').replace(/^./, (c) => c.toUpperCase());
type Range = NormalRange;
export type MixRow = {
  type: string;
  name: string;
  mw: number;
  at: string;
  usual: Range | null;
  level: 'above' | 'below' | null;
  apart: boolean;
  /** Who the figure lacks. It is then too low, and not compared with what is usual. */
  missing: string[];
};
export type Silent = { type: string; name: string; since: string; usual: Range | null };
const HOUR = 3_600_000;
/** A smaller difference than this share of all production is not pointed out. */
const NOTABLE = 0.01;

/** What is usual at a moment. An hour's figures hold for the middle of it, and in
 * between they pass evenly into the next, or sunrise would look unusual. */
function usualAt(hours: Usual['types'][number]['hours'], ms: number): Range | null {
  const from = Math.floor((ms - HOUR / 2) / HOUR) * HOUR,
    part = (ms - HOUR / 2 - from) / HOUR;
  const find = (start: number) => hours.find((h) => Date.parse(h.start) === start);
  const own = find(Math.floor(ms / HOUR) * HOUR);
  if (!own || !confidenceOf(own)) return null;
  const usable = (reading: typeof own | undefined) => (reading && confidenceOf(reading) ? reading : own);
  const a = usable(find(from)),
    b = usable(find(from + HOUR));
  const mid = (key: 'low' | 'normal' | 'high') => a[key] + (b[key] - a[key]) * part;
  // Interpolation is no more certain than the contributing ranges; a
  // neighbour with zero interpolation weight cannot reduce confidence.
  const used = part === 0 ? [a] : [a, b];
  const counts = used.map((r) => r.days).filter((n): n is number => n !== undefined);
  const confidence = used.some(preliminary) ? 'preliminary' : 'established';
  const innerA = typicalRange(a),
    innerB = part === 0 ? innerA : typicalRange(b);
  const inner =
    innerA && innerB
      ? {
          q25: innerA.q25 + (innerB.q25 - innerA.q25) * part,
          q75: innerA.q75 + (innerB.q75 - innerA.q75) * part,
        }
      : {};
  return {
    low: mid('low'),
    normal: mid('normal'),
    high: mid('high'),
    ...inner,
    ...(counts.length ? { days: Math.min(...counts), confidence } : {}),
  };
}
/** Every type with who its newest values lack, and from when. */
export function generationOf(production: Production) {
  return production.generation.map((g) => {
    const missing = g.partial?.missing ?? [];
    return { ...g, missing, short: missing.length ? Date.parse(g.partial!.from) : Infinity };
  });
}
/** The newest value of each type, largest first, beside what is usual for its
 * own hour. Types are not all reported for the same quarter: `at` is the time
 * that most of them have, and one that is over an hour from it is `apart`. */
export function latestMix(production: Production, usual: Usual | null = null, now = Date.now()) {
  const known = new Map(usual && usual.zone === production.zone ? usual.types.map((t) => [t.type, t]) : []);
  const last = generationOf(production)
    .flatMap((g) => {
      const point = g.points.at(-1);
      return point
        ? [{ type: g.type, name: typeName(g.type), mw: point.value, at: point.start, missing: g.missing }]
        : [];
    })
    .sort((a, b) => b.mw - a.mw);
  const total = last.reduce((sum, r) => sum + r.mw, 0);
  const count = (at: string) => last.filter((r) => r.at === at).length;
  const at =
    [...new Set(last.map((r) => r.at))].sort(
      (a, b) => count(b) - count(a) || Date.parse(b) - Date.parse(a),
    )[0] ?? null;
  const rows: MixRow[] = last.map((r) => {
    // The middle of its quarter.
    const range = r.missing.length
      ? null
      : usualAt(known.get(r.type)?.hours ?? [], Date.parse(r.at) + HOUR / 8);
    const notable = range && !preliminary(range) && Math.abs(r.mw - range.normal) >= total * NOTABLE;
    return {
      ...r,
      usual: range,
      apart: Math.abs(Date.parse(at!) - Date.parse(r.at)) > HOUR,
      level: notable && r.mw > range.high ? 'above' : notable && r.mw < range.low ? 'below' : null,
    };
  });
  const silent: Silent[] = [...known.values()]
    .flatMap((t) =>
      t.silent_since && !rows.some((r) => r.type === t.type)
        ? [{ type: t.type, name: typeName(t.type), since: t.silent_since, usual: usualAt(t.hours, now) }]
        : [],
    )
    .sort((a, b) => (b.usual?.normal ?? 0) - (a.usual?.normal ?? 0));
  return { rows, silent, total, at };
}
/** What went silent, if it can be why so much production is missing: together
 * it is normally at least a third of that. With the time, if they share it. */
export function blamed(silent: Silent[], missing: number): { names: string[]; since: string | null } | null {
  if (
    silent.reduce((sum, s) => sum + (!preliminary(s.usual) ? (s.usual?.normal ?? 0) : 0), 0) * 3 < missing ||
    missing <= 0 ||
    !silent.length
  )
    return null;
  const eligible = silent.filter((s) => !preliminary(s.usual));
  return {
    names: eligible.map((s) => s.name.toLowerCase()),
    since: eligible.every((s) => s.since === eligible[0].since) ? eligible[0].since : null,
  };
}
/** NED asks for its logo wherever its figures are used. */
export const fromNed = (sources: Credit[]) => sources.some((s) => new URL(s.source).hostname === 'ned.nl');
/** "wind and offshore wind without TenneT, solar without Amprion and TenneT". */
export function lacking(rows: Pick<MixRow, 'name' | 'missing'>[]): string {
  const without = (r: Pick<MixRow, 'missing'>) => listed(r.missing);
  const short = rows.filter((r) => r.missing.length);
  return [...new Set(short.map(without))]
    .map(
      (who) =>
        `${listed(short.filter((r) => without(r) === who).map((r) => r.name.toLowerCase()))} without ${who}`,
    )
    .join(', ');
}
/** "wind, offshore wind and solar". */
export const listed = (names: string[]) =>
  names.length < 2 ? names.join('') : `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`;
