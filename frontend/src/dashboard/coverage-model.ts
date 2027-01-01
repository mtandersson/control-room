import type { CoverageProfile, CoverageSeries, CoverageSource, CoverageMeasure } from '../api/generated/types.gen';
export const DAY = 86400;
export const WINDOW = 7 * DAY;
export const covered = (series: CoverageSeries) => series.days.reduce((n, d) => n + d.covered_seconds, 0);
export const estimated = (series: CoverageSeries) => series.days.reduce((n, d) => n + d.estimated_seconds, 0);
export const legacy = (series: CoverageSeries) => series.days.reduce((n, d) => n + (d.legacy_unverified_seconds ?? 0), 0);
export function percentage(seconds: number, total = WINDOW): string {
  if (seconds === total) return '100%';
  if (!seconds) return '0%';
  const p = seconds / total * 100;
  if (p < .1) return '<0.1%';
  // Never round a nonempty gap into an apparently complete period.
  return Math.min(99.9, Math.round(p * 10) / 10).toFixed(1) + '%';
}
export const stamp = (s: number|null) => s === null ? '—' : new Date(s*1000).toISOString().slice(0,16).replace('T',' ') + ' UTC';
export function age(seconds: number): string {
  const hours = Math.max(0,seconds)/3600;
  if (hours < 1) return Math.floor(hours*60)+'m';
  if (hours < 48) return Math.floor(hours)+'h';
  return Math.floor(hours/24)+'d '+Math.floor(hours%24)+'h';
}
export const title: Record<CoverageMeasure,string> = {
  day_ahead_price:'Day-ahead price',market_index_price:'Market index price',load:'Load',generation:'Generation',
  storage_load:'Storage consumption',settled_generation:'Settled generation',physical_flow:'Signed physical flow',transfer_capacity:'Transfer capacity',
};
export type Best = { source: CoverageSource; series: CoverageSeries; seconds: number };
/** A conservative single-source view: the least-covered known component.
 * Different sources or areas are never added, and differing component gaps
 * are not claimed to be simultaneous. */
export function best(profile: CoverageProfile|undefined, area: string): Best|null {
  const candidates = (profile?.sources ?? []).filter(s => s.area === area && s.series.length).map(source => {
    const series = source.series.reduce((a,b) => covered(a) <= covered(b) ? a : b);
    return { source, series, seconds: covered(series) };
  });
  candidates.sort((a,b) => b.seconds-a.seconds
    || Number(b.source.configured)-Number(a.source.configured)
    || (b.series.latest_end ?? -1)-(a.series.latest_end ?? -1));
  return candidates[0] ?? null;
}
export function absent(profile: CoverageProfile|undefined, area: string): string {
  const sources = profile?.sources ?? [];
  if (!sources.length) return 'No supported reader';
  const whole = sources.filter(s => s.area===area);
  if (!whole.length || (whole.every(s=>!s.series.length) && sources.some(s=>s.area!==area && s.series.length))) return 'Partial-area only';
  if (whole.every(s=>!s.configured)) return 'Not configured';
  return 'No stored series';
}
