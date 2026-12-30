/** Production per type and month, grouped for the chart and its table. */
export type Level = 'zone'|'country';
/** `missing` names types and groups that one of several summed areas lacks. */
export type MixMonth = { month: string; estimated: boolean; gwh: Record<string, number>; missing?: Set<string> };
export type Mix = {
  mode: string; zone: string; level: Level; levels: Level[]; country: string; status: 'ok'|'stale'|'unavailable';
  months: MixMonth[]; source: { provider: string; attribution: string; terms: string; source: string }|null;
};
/** Drawn from the bottom up. Neighbours are told apart with any colour vision,
 * so keep the order and the colours in theme.ts together. */
export const GROUPS = [
  { id: 'nuclear', name: 'Nuclear', types: ['nuclear'] },
  { id: 'hydro', name: 'Hydro', types: ['hydro'] },
  { id: 'burned', name: 'Burned fuels', types: ['thermal', 'biomass', 'coal', 'gas', 'oil', 'other_fuel'] },
  { id: 'wind', name: 'Wind', types: ['wind'] },
  { id: 'solar', name: 'Solar', types: ['solar'] },
  { id: 'other', name: 'Other', types: ['geothermal', 'other_renewable', 'storage', 'other', 'unspecified'] },
] as const;
export type GroupId = typeof GROUPS[number]['id'];
export const FUELS = [['biomass', 'Biofuels'], ['coal', 'Coal'], ['gas', 'Gas'], ['oil', 'Oil'], ['other_fuel', 'Waste and other'], ['thermal', 'Not split']] as const;
export type Period = {
  /** A year, or a month as `YYYY-MM`. */
  id: string;
  /** Whole months the figures cover. */
  months: number;
  estimated: boolean;
  /** GWh. A type without a figure is absent. */
  types: Record<string, number>;
  groups: Partial<Record<GroupId, number>>;
  /** Types and groups whose figure covers only some of the months or areas. */
  short: Set<string>;
  total: number;
};
/** Sources give zero for types they did not count yet, such as Swedish wind
 * before 2011. Zeros ahead of a type's first production are therefore unknown. */
export function withoutLeadingZeros(months: MixMonth[]): MixMonth[] {
  const started = new Set<string>();
  return months.map(m => {
    for (const [type, gwh] of Object.entries(m.gwh)) if (gwh !== 0) started.add(type);
    return { ...m, gwh: Object.fromEntries(Object.entries(m.gwh).filter(([type]) => started.has(type))) };
  }).filter(m => Object.keys(m.gwh).length > 0);
}
const groupOf = (type: string): GroupId => GROUPS.find(g => (g.types as readonly string[]).includes(type))?.id ?? 'other';
const keysOf = (month: MixMonth) => Object.keys(month.gwh).flatMap(type => [type, groupOf(type)]);
/** What an area normally produces. Traces in the settlement are left out, and so
 * are remainders a source gives only when it cannot split its figures. */
function usual(months: MixMonth[]): Set<string> {
  const split = months.map(m => ({ ...m, gwh: Object.fromEntries(Object.entries(m.gwh).filter(([type]) => type !== 'unspecified')) }));
  const { types, groups, total } = sum('', split);
  return new Set(Object.entries({ ...types, ...groups }).filter(([key, gwh]) => key !== 'thermal' && gwh >= total / 1000).map(([key]) => key));
}
/** The energy of several areas together, for the months that all of them have.
 * With fewer areas in some months the mix would jump without any real change. */
export function combine(areas: MixMonth[][]): MixMonth[] {
  if (areas.length < 2) return areas[0] ?? [];
  const has = areas.map(usual);
  const byMonth = areas.map(months => new Map(months.map(m => [m.month, m])));
  return areas[0].flatMap(({ month }) => {
    const parts = byMonth.map(months => months.get(month));
    if (!parts.every(part => part !== undefined)) return [];
    const gwh: Record<string, number> = {}, missing = new Set<string>();
    parts.forEach((part, i) => {
      for (const [type, value] of Object.entries(part.gwh)) gwh[type] = (gwh[type] ?? 0) + value;
      const seen = new Set(keysOf(part));
      for (const key of has[i]) if (!seen.has(key)) missing.add(key);
    });
    return [{ month, estimated: parts.some(part => part.estimated), gwh, missing }];
  });
}
/** Which areas decide the first and the last month of several together. */
export function limits(areas: { name: string; months: MixMonth[] }[], shared: MixMonth[]) {
  const starts = areas.map(a => a.months[0].month), ends = areas.map(a => a.months.at(-1)!.month);
  const first = starts.reduce((a, b) => a > b ? a : b), last = ends.reduce((a, b) => a < b ? a : b);
  const names = (at: string[], limit: string) => at.every(m => m === limit) ? [] : areas.filter((_, i) => at[i] === limit).map(a => a.name);
  return { first: shared[0].month, last: shared.at(-1)!.month, starts: names(starts, first), ends: names(ends, last) };
}
function sum(id: string, months: MixMonth[]): Period {
  const types: Record<string, number> = {};
  const groups: Period['groups'] = {};
  const covered: Record<string, number> = {};
  for (const m of months) {
    const seen = new Set<string>();
    for (const [type, gwh] of Object.entries(m.gwh)) {
      const group = groupOf(type);
      types[type] = (types[type] ?? 0) + gwh;
      groups[group] = (groups[group] ?? 0) + gwh;
      seen.add(type).add(group);
    }
    for (const key of seen) covered[key] = (covered[key] ?? 0) + (m.missing?.has(key) ? 0 : 1);
  }
  const short = new Set(Object.keys(covered).filter(key => covered[key] < months.length));
  return { id, months: months.length, short, estimated: months.some(m => m.estimated), types, groups, total: Object.values(types).reduce((a, b) => a + b, 0) };
}
/** Every year from the first to the last, also one without figures. */
export function yearsOf(months: MixMonth[]): string[] {
  if (!months.length) return [];
  const first = +months[0].month.slice(0, 4), last = +months.at(-1)!.month.slice(0, 4);
  return Array.from({ length: last - first + 1 }, (_, i) => String(first + i));
}
const before = (month: string, steps: number) => new Date(Date.UTC(+month.slice(0, 4), +month.slice(5) - 1 - steps)).toISOString().slice(0, 7);
export const perYear = (months: MixMonth[]) => yearsOf(months).map(year => sum(year, months.filter(m => m.month.startsWith(year))));
/** One year's months, or the 24 up to the newest. A month without figures in
 * between keeps its place. */
export function perMonth(months: MixMonth[], year: string|null): Period[] {
  const chosen = year === null ? months : months.filter(m => m.month.startsWith(year));
  if (!chosen.length) return [];
  const last = chosen.at(-1)!.month, wanted: string[] = [];
  for (let i = 0; i < (year === null ? 24 : 12); i++) {
    const id = before(last, i);
    if (id < chosen[0].month) break;
    wanted.unshift(id);
  }
  return wanted.map(id => sum(id, chosen.filter(m => m.month === id)));
}
/** Settlement leaves traces of a few kWh for types an area does not have. */
export const present = (gwh: number|undefined) => gwh !== undefined && Math.abs(gwh) >= .01;
/** A year with fewer than twelve months is not comparable with the others. */
export const partial = (p: Period) => p.id.length === 4 && p.months < 12;
export const share = (gwh: number|undefined, total: number) => gwh === undefined || total <= 0 ? null : 100 * gwh / total;
/** Map ids start with the country's ISO code. */
export const countryOf = (zone: string) => zone.slice(0, 2);
/** Only these countries' zones have figures of their own, from eSett. */
export const hasZoneFigures = (zone: string) => ['SE', 'NO', 'FI'].includes(countryOf(zone));
/** Every country on the map by name, with one of its zones to ask for it by. */
export function countriesOf(zones: string[]) {
  const first = new Map<string, string>();
  for (const zone of zones) if (!first.has(countryOf(zone))) first.set(countryOf(zone), zone);
  return [...first].map(([code, zone]) => ({ code, zone, name: countryName(code) })).sort((a, b) => a.name.localeCompare(b.name, 'en'));
}
/** Areas are written `country:SE` or `zone:SE3`. A country already contains its
 * zones, so the two cannot be summed. */
export function overlap(a: string, b: string) {
  const [kindA, idA] = a.split(':'), [kindB, idB] = b.split(':');
  return a === b || kindA !== kindB && countryOf(idA) === countryOf(idB);
}
/** Eurostat's country codes differ from ISO for two countries. */
export function countryName(code: string) {
  return new Intl.DisplayNames(['en'], { type: 'region' }).of({ EL: 'GR', UK: 'GB' }[code] ?? code) ?? code;
}
