import { sums } from './balance.ts';
import type { Balance } from './balance';

export type BalancePart = 'production' | 'imports' | 'load' | 'storage' | 'exports';
const GROUPS = [
  { key: 'in', label: 'In', parts: [
    { key: 'production', label: 'Production' },
    { key: 'imports', label: 'Import' },
  ] },
  { key: 'out', label: 'Out', parts: [
    { key: 'load', label: 'Consumption' },
    { key: 'storage', label: 'Into storage' },
    { key: 'exports', label: 'Export' },
  ] },
] as const satisfies readonly { key: 'in'|'out'; label: string; parts: readonly { key: BalancePart; label: string }[] }[];

const summaryNumbers = new Intl.NumberFormat('en-GB', { maximumFractionDigits: 1 });
/** Presentation only: keep the sign of a nonzero amount that would round to
 * zero at this precision. The panel retains the full measured values. */
export function formatSignedBalanceMw(mw: number): string {
  if (mw === 0) return '0';
  const magnitude = Math.abs(mw);
  return `${mw < 0 ? '-' : '+'}${magnitude < 0.05 ? '<0.1' : summaryNumbers.format(magnitude)}`;
}

/** A single scale and hour for the operator panel. Unknown readings stay
 * absent: a missing border is not a measured zero, nor is missing charging. */
export function balancePanel(balance: Balance, stale: boolean, waiting: boolean, connected: boolean) {
  const total = sums(balance);
  const groups = GROUPS.map(group => ({
    ...group, total: total?.[group.key] ?? null,
    parts: group.parts.map(part => ({ ...part, reading: balance[part.key] })),
  }));
  // A partial sum can be shown as reported, never as the complete total.
  const partial = !!(balance.missing.length || balance.lacks || balance.loadLacks);
  const scale = total ? Math.max(0, total.in, total.out) : null;
  const comparable = scale !== null && groups.every(group => group.parts.every(part =>
    !part.reading || (part.reading.at === balance.at && Number.isFinite(part.reading.mw) && part.reading.mw >= 0)));
  const share = (value: number) => comparable && scale! > 0 ? Math.max(0, value) / scale! * 100 : 0;

  // This is the cross-border exchange for the displayed hour, not local
  // generation minus demand or a sum of the asynchronous newest readings.
  // Never synthesize a net from absent or incomplete flow measurements.
  const flows = balance.at !== null && balance.imports?.at === balance.at && balance.exports?.at === balance.at
    && Number.isFinite(balance.imports.mw) && Number.isFinite(balance.exports.mw)
    && !balance.missing.some(name => name.startsWith('flow '));
  const net = !stale && !waiting && connected && flows ? balance.exports!.mw - balance.imports!.mw : null;
  const netStatus = net !== null ? net > 0 ? 'Net exporter' : net < 0 ? 'Net importer' : 'Balanced exchange'
    : stale ? 'Earlier readings only'
      : waiting ? 'Awaiting data'
        : !connected ? 'No measured connections'
          : balance.at === null ? 'No common hour'
            : 'Incomplete flow readings';
  return { groups, partial, comparable, scale, share, net, netStatus };
}
