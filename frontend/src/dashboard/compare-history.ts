import type { TrendDay } from '../api/generated/types.gen';
import { dayStart } from './model.ts';
import { perDay, perMonth } from './trend-model.ts';

export type CompareRange = 30|90|'months';
export type CompareRow = { id: string; at: number; values: (number|null)[] };
const DAY = 86_400_000;
const dateShift = (date: string, days: number) => new Date(Date.parse(date) + days * DAY).toISOString().slice(0, 10);
const midnight = (date: string) => dayStart(Date.parse(date + 'T12:00:00Z'));

const usable = (d: TrendDay) => !d.partial && !d.missing && Number.isFinite(d.mean);
/** Identical, completed Stockholm-calendar periods for every selected zone.
 * Incomplete/scope-limited days are gaps, and a month requires every day.
 * Monthly means are weighted by actual elapsed time, including clock changes. */
export function compareHistory(series: TrendDay[][], today: string, range: CompareRange): CompareRow[] {
  const end = range === 'months' ? dateShift(today.slice(0, 7) + '-01', -1) : dateShift(today, -1);
  const periods = range === 'months' ? perMonth([], end) : perDay([], end, range);
  const indexed = series.map(days => new Map(days.map(d => [d.date, d])));
  return periods.map(period => {
    const dates: {date:string; duration:number}[] = [];
    for (let date = period.first; date < period.after; date = dateShift(date,1)) dates.push({date,duration:midnight(dateShift(date,1))-midnight(date)});
    const duration = dates.reduce((sum,d)=>sum+d.duration,0);
    return {
      id:period.id,at:midnight(period.first),
      values:indexed.map(known=>{
        let sum=0;
        for(const {date,duration} of dates) {
          const d=known.get(date);
          if(!d||!usable(d)) return null;
          sum+=d.mean*duration;
        }
        return duration>0&&Number.isFinite(sum)?sum/duration:null;
      }),
    };
  });
}
