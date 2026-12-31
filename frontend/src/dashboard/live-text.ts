import type { LiveSeries } from '../api/generated/types.gen';
import { formatValue } from './model';

const sourceNames: Record<string, string> = {
  svk: 'Svenska kraftnät', fingrid: 'Fingrid', energinet: 'Energinet',
  entsoe: 'ENTSO-E', 'rebase-entsoe': 'ENTSO-E via Rebase', elprisetjustnu: 'Elpriset just nu',
  neso: 'Nord Pool via NESO', elexon: 'Elexon', opem: 'OPEM', elma: 'Elma', epias: 'EPİAŞ'
};
export const provider = (id: string | null) => id ? sourceNames[id] ?? id : 'Unavailable';
export const rounded = (value: number|null|undefined) => formatValue(value == null ? null : Math.round(value));
export const note = (status: LiveSeries['status']) => status === 'ok' ? '' : status === 'stale' ? 'Last refresh failed; showing earlier values.' : status === 'pending' ? 'Not read yet.' : 'Source unavailable.';
/** The points of a series as the charts and tables take them. */
export const readings = (series: LiveSeries, unit: string) =>
  series.points.map(p => ({ ...p, unit, source: p.source ?? series.source ?? '', quality: 'reported' }));
