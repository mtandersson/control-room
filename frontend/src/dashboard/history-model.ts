import { confidenceOf } from './normal-range.ts';
import type { Credit, HistoryHour, HistoryReading, ZoneHistory } from '../api/generated/types.gen';
import type { HistoryKey } from './history-frames';
import type { Reading } from './model';
import type { Balance } from './balance';
import type { BalancePart } from './balance-panel';
import { summarizeBalanceHours } from './balance.ts';
import { balancePanel } from './balance-panel.ts';
import { typeName } from './live-power.ts';

const HOUR = 3_600_000;
export const HISTORY_HOURS = 24;
const finite = (value: number | null | undefined): value is number => value != null && Number.isFinite(value);

/** The selected map instant is the end of the last completed hour. Verify
 * exact identity and all 24 consecutive intervals before showing any frame. */
export function checkedHistory(frame: ZoneHistory, key: HistoryKey): ZoneHistory {
  if (
    frame.mode !== 'private-live-zone-history' ||
    frame.zone !== key.zone ||
    Date.parse(frame.at) !== key.at ||
    !Array.isArray(frame.hours) ||
    frame.hours.length !== HISTORY_HOURS ||
    frame.hours.some(
      (hour, i) =>
        !hour ||
        Date.parse(hour.start) !== key.at - (HISTORY_HOURS - i) * HOUR ||
        Date.parse(hour.end) !== key.at - (HISTORY_HOURS - 1 - i) * HOUR,
    )
  )
    throw new Error('Stored history does not match the selected hour.');
  return frame;
}

/** Signed from the selected zone's perspective: positive is an export. */
export function borderNet(zone: string, flow: HistoryHour['flows'][number]): number | null {
  if (!finite(flow.mw) || (flow.a !== zone && flow.b !== zone)) return null;
  return flow.a === zone ? flow.mw : -flow.mw;
}
const reported = (rows: HistoryReading[]): number | null => {
  const values = rows.flatMap((r) => (finite(r.mw) ? [r.mw] : []));
  return values.length ? values.reduce((a, b) => a + b, 0) : null;
};
const complete = (r: HistoryReading) => finite(r.mw) && r.missing.length === 0;
const sum = (values: number[]) => values.reduce((a, b) => a + b, 0);

/** Keep exact individual reported values even when the whole-zone comparison
 * is unavailable. The server's comparable flag applies only to known series. */
export function historicalHour(zone: string, hour: HistoryHour) {
  const at = Date.parse(hour.start);
  const production = reported(hour.generation),
    storage = reported(hour.storage);
  const load = finite(hour.load?.mw) ? hour.load.mw : null;
  const productionComplete = hour.generation.length > 0 && hour.generation.every(complete);
  const loadComplete = !!hour.load && complete(hour.load);
  const storageComplete = hour.storage.every(complete);
  const flows = hour.flows.map((flow) => borderNet(zone, flow));
  const flowComplete = flows.every(finite);
  const exchangeKnown = flowComplete && flows.length > 0;
  const imports = exchangeKnown ? sum(flows.map((v) => Math.max(0, -v!))) : null;
  const exports = exchangeKnown ? sum(flows.map((v) => Math.max(0, v!))) : null;
  const net = exchangeKnown ? exports! - imports! : null;
  const comparable =
    hour.comparable &&
    hour.missing.length === 0 &&
    productionComplete &&
    loadComplete &&
    storageComplete &&
    flowComplete;
  // Empty storage or connection lists are not measured zeros. For a comparison
  // of known scopes, omit them from the reported sum and identify that caveat.
  const supply = comparable ? production! + (imports ?? 0) : null;
  const demand = comparable ? load! + (storage ?? 0) + (exports ?? 0) : null;
  const difference = supply !== null && demand !== null ? supply - demand : null;
  const estimated =
    hour.generation.some((r) => r.estimated) ||
    !!hour.load?.estimated ||
    hour.storage.some((r) => r.estimated) ||
    hour.flows.some((f) => f.estimated);
  const reasons: Partial<Record<BalancePart, string>> = {
    production: hour.generation.length
      ? 'No generation reading for this hour.'
      : 'No reported generation series.',
    load: 'No load reading for this hour.',
    storage: hour.storage.length ? 'No storage reading for this hour.' : 'No reported storage series.',
    imports: hour.flows.length ? 'One or more border readings are missing.' : 'No catalog connections.',
    exports: hour.flows.length ? 'One or more border readings are missing.' : 'No catalog connections.',
  };
  return {
    at,
    production,
    storage,
    load,
    imports,
    exports,
    net,
    supply,
    demand,
    difference,
    comparable,
    productionComplete,
    loadComplete,
    estimated,
    reasons,
    exchangeKnown,
  };
}

/** Deduplicate full attribution + source + terms, not just provider name.
 * A source belongs only to a measured component (including measured zero). */
export function uniqueCredits(credits: Credit[]): Credit[] {
  return [...new Map(credits.map((c) => [JSON.stringify([c.attribution, c.source, c.terms]), c])).values()];
}
function measuredCredits(readings: { mw: number | null; source: Credit | null }[]): Credit[] {
  return uniqueCredits(readings.flatMap((r) => (finite(r.mw) && r.source ? [r.source] : [])));
}
function hourCredits(hour: HistoryHour, flows = true): Credit[] {
  return measuredCredits([
    ...hour.generation,
    ...hour.storage,
    ...(hour.load ? [hour.load] : []),
    ...(flows ? hour.flows : []),
  ]);
}

/** Reuse the live operator presentation, but permit totals/residual only for
 * a comparable stored hour. Known complete border exchange is independent of
 * gaps in production/load and is never derived from a production surplus. */
export function historicalBalance(history: ZoneHistory) {
  const hour = history.hours.at(-1)!;
  const all = history.hours.map((h) => historicalHour(history.zone, h));
  const shown = all.at(-1)!;
  const read = (mw: number | null) => (mw === null ? null : { mw, at: shown.at });
  const day = summarizeBalanceHours(
    Date.parse(history.at),
    all
      .filter((h) => h.supply !== null && h.demand !== null)
      .map((h) => ({ at: h.at, supply: h.supply!, demand: h.demand! })),
  );
  const balance: Balance = {
    at: shown.comparable ? shown.at : null,
    production: read(shown.production),
    load: read(shown.load),
    storage: read(shown.storage),
    imports: read(shown.imports),
    exports: read(shown.exports),
    difference: shown.difference,
    missing: hour.missing,
    lacks: '',
    loadLacks: '',
    day,
  };
  const parts = balancePanel(balance, false, false, !!hour.flows.length);
  const netStatus =
    shown.net !== null
      ? shown.net > 0
        ? 'Net exporter'
        : shown.net < 0
          ? 'Net importer'
          : 'Balanced exchange'
      : hour.flows.length
        ? 'Incomplete flow readings'
        : 'No catalog connections';
  return {
    ...shown,
    hour,
    day,
    panel: { ...parts, net: shown.net, netStatus },
    dayEstimated: all.some((h) => h.comparable && h.estimated),
    selectedSources: hourCredits(hour, shown.exchangeKnown),
    dailySources: uniqueCredits(history.hours.flatMap((h, i) => (all[i].comparable ? hourCredits(h) : []))),
  };
}

export type HistoryMetric = 'generation' | 'load' | 'exchange';
/** A chart point is one actual completed UTC hour. Incomplete known scope
 * is a gap; measured zero is retained, and border exchange is signed. */
export function historicalReadings(
  history: ZoneHistory,
  metric: HistoryMetric,
): (Reading & { sources: Credit[] })[] {
  return history.hours.map((hour) => {
    const f = historicalHour(history.zone, hour);
    const value =
      metric === 'generation'
        ? f.productionComplete
          ? f.production
          : null
        : metric === 'load'
          ? f.loadComplete
            ? f.load
            : null
          : f.net;
    const estimated =
      metric === 'generation'
        ? hour.generation.some((r) => r.estimated)
        : metric === 'load'
          ? !!hour.load?.estimated
          : hour.flows.some((r) => r.estimated);
    const sources =
      value === null
        ? []
        : measuredCredits(
            metric === 'generation'
              ? hour.generation
              : metric === 'load'
                ? hour.load
                  ? [hour.load]
                  : []
                : hour.flows,
          );
    return {
      start: hour.start,
      end: hour.end,
      value,
      unit: 'MW',
      source: sources.map((c) => c.attribution).join(', '),
      sources,
      quality: value === null ? 'missing' : estimated ? 'estimated' : 'reported',
    };
  });
}

/** One completed-hour mix, rather than a synthetic live Production response.
 * A missing known type remains a row, and a baseline applies only to the
 * complete, non-estimated same-source reading it was calculated for. */
export function historicalMix(frame: ZoneHistory) {
  const hour = frame.hours.at(-1)!;
  const normal = new Map(frame.usual.types.map((t) => [t.type, t]));
  const total = reported(hour.generation);
  const sameCredit = (a: Credit | null, b: Credit | null) =>
    !!a && !!b && a.attribution === b.attribution && a.source === b.source && a.terms === b.terms;
  const rows = hour.generation
    .map((r) => {
      const baseline = normal.get(r.type);
      const range = baseline?.range;
      const valid =
        range &&
        finite(range.low) &&
        finite(range.normal) &&
        finite(range.high) &&
        range.low <= range.normal &&
        range.normal <= range.high &&
        confidenceOf(range, baseline?.days);
      const usual =
        !frame.usual.unavailable &&
        complete(r) &&
        !r.estimated &&
        valid &&
        sameCredit(r.source, baseline?.source ?? null)
          ? range
          : null;
      const mw = finite(r.mw) ? r.mw : null;
      const notable =
        mw !== null &&
        usual &&
        confidenceOf(usual, baseline?.days) === 'established' &&
        Math.abs(mw - usual.normal) >= Math.abs(total ?? 0) * 0.01;
      const level: 'above' | 'below' | null =
        notable && mw! > usual!.high ? 'above' : notable && mw! < usual!.low ? 'below' : null;
      return {
        type: r.type,
        name: typeName(r.type),
        mw,
        at: hour.start,
        apart: false,
        usual,
        level,
        missing: r.missing,
        estimated: r.estimated,
        source: mw === null ? null : r.source,
        normalSource: usual ? baseline!.source : null,
        normalContext: usual
          ? `${baseline!.days} days from ${baseline!.seasons.filter((s) => s.used).length} seasons`
          : null,
        normalUnavailable: usual
          ? null
          : (frame.usual.unavailable ?? baseline?.unavailable ?? 'No comparable baseline for this reading.'),
      };
    })
    .sort((a, b) => (a.mw === null ? Number(b.mw !== null) : b.mw === null ? -1 : b.mw - a.mw));
  return {
    rows,
    silent: [],
    total,
    at: hour.start,
    incomplete: !hour.generation.length || hour.generation.some((r) => !complete(r)),
    sources: uniqueCredits(
      rows.flatMap((r) => [r.source, r.normalSource].filter((c): c is Credit => c !== null)),
    ),
  };
}
