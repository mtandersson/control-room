import type { TrendDay } from '../api/generated/types.gen';

/** A day or a month; `value` is null where there is nothing. */
export type Row = { id: string; first: string; after: string; value: number|null; min: number|null; max: number|null; partial: boolean;
  /** Who the figures leave out, on some of the days if it is a month. */
  missing: string[] };

const DAY = 86_400_000;
const shift = (date: string, days: number) => new Date(Date.parse(date) + days * DAY).toISOString().slice(0, 10);

/** The last `count` days up to `today`, the missing ones stated. */
export function perDay(days: TrendDay[], today: string, count: number): Row[] {
  const known = new Map(days.map(d => [d.date, d]));
  return Array.from({ length: count }, (_, i) => {
    const date = shift(today, i - count + 1), day = known.get(date);
    return { id: date, first: date, after: shift(date, 1), value: day?.mean ?? null, min: day?.min ?? null, max: day?.max ?? null, partial: day?.partial ?? false, missing: day?.missing ? [day.missing] : [] };
  });
}
/** The last 13 months, so that this month has the same one a year earlier. A
 * month's mean is over its days with values; it is marked where some are
 * missing or incomplete. */
export function perMonth(days: TrendDay[], today: string): Row[] {
  const [year, month] = today.split('-').map(Number);
  return Array.from({ length: 13 }, (_, i) => {
    const first = new Date(Date.UTC(year, month - 13 + i, 1)).toISOString().slice(0, 10);
    const after = new Date(Date.UTC(year, month - 12 + i, 1)).toISOString().slice(0, 10);
    const own = days.filter(d => d.date >= first && d.date < after);
    const length = (Date.parse(after) - Date.parse(first)) / DAY;
    return { id: first.slice(0, 7), first, after,
      value: own.length ? own.reduce((sum, d) => sum + d.mean, 0) / own.length : null,
      min: own.length ? Math.min(...own.map(d => d.min)) : null,
      max: own.length ? Math.max(...own.map(d => d.max)) : null,
      partial: own.length > 0 && (own.length < length || own.some(d => d.partial)), missing: [...new Set(own.flatMap(d => d.missing ?? []))] };
  });
}
/** Who some of the days between leave out: on how many, and the latest. */
export function leftOut(days: TrendDay[], first: string, after: string): { who: string; days: number; last: string }[] {
  const shown = days.filter(d => d.missing && d.date >= first && d.date < after);
  return [...new Set(shown.map(d => d.missing!))].map(who => {
    const own = shown.filter(d => d.missing === who);
    return { who, days: own.length, last: own.at(-1)!.date };
  });
}
