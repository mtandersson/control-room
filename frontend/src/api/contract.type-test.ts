// Compiled by svelte-check. This file is not imported by the application.
import { getEurope, getProduction, getMix, getStoredPage, getStoredSummary, getZones } from './generated/sdk.gen.ts';
import { dashboardData } from './client.ts';
import type { EuropeSnapshot, Production, ZoneAnchor } from './generated/types.gen.ts';
import type * as Legacy from '../dashboard/api';
import type * as Generated from './generated/types.gen.ts';

// Transition guard: bidirectional assignability for every legacy DTO. This
// checks nullable/optional fields, tuple lengths, discriminants and value
// types before the old generator is retired.
type Equivalent<A, B> = [A] extends [B] ? [B] extends [A] ? true : false : false;
type Assert<T extends true> = T;
type Parity = [
  Assert<Equivalent<Legacy.CapacityKind, Generated.CapacityKind>>,
  Assert<Equivalent<Legacy.Changed, Generated.Changed>>,
  Assert<Equivalent<Legacy.Credit, Generated.Credit>>,
  Assert<Equivalent<Legacy.Cursor, Generated.Cursor>>,
  Assert<Equivalent<Legacy.EuropeBorder, Generated.EuropeBorder>>,
  Assert<Equivalent<Legacy.EuropeSnapshot, Generated.EuropeSnapshot>>,
  Assert<Equivalent<Legacy.EuropeZone, Generated.EuropeZone>>,
  Assert<Equivalent<Legacy.ExchangeRate, Generated.ExchangeRate>>,
  Assert<Equivalent<Legacy.FlowReading, Generated.FlowReading>>,
  Assert<Equivalent<Legacy.FlowSeries, Generated.FlowSeries>>,
  Assert<Equivalent<Legacy.Frequency, Generated.Frequency>>,
  Assert<Equivalent<Legacy.FrequencyArea, Generated.FrequencyArea>>,
  Assert<Equivalent<Legacy.FrequencySample, Generated.FrequencySample>>,
  Assert<Equivalent<Legacy.Interval, Generated.Interval>>,
  Assert<Equivalent<Legacy.LiveLink, Generated.LiveLink>>,
  Assert<Equivalent<Legacy.LivePoint, Generated.LivePoint>>,
  Assert<Equivalent<Legacy.LiveSeries, Generated.LiveSeries>>,
  Assert<Equivalent<Legacy.LiveSnapshot, Generated.LiveSnapshot>>,
  Assert<Equivalent<Legacy.LiveZone, Generated.LiveZone>>,
  Assert<Equivalent<Legacy.Maximum, Generated.Maximum>>,
  Assert<Equivalent<Legacy.Mix, Generated.Mix>>,
  Assert<Equivalent<Legacy.MixLevel, Generated.MixLevel>>,
  Assert<Equivalent<Legacy.MixMonth, Generated.MixMonth>>,
  Assert<Equivalent<Legacy.MixSource, Generated.MixSource>>,
  Assert<Equivalent<Legacy.MonthlyUse, Generated.MonthlyUse>>,
  Assert<Equivalent<Legacy.Observation, Generated.Observation>>,
  Assert<Equivalent<Legacy.PartialFrom, Generated.PartialFrom>>,
  Assert<Equivalent<Legacy.Production, Generated.Production>>,
  Assert<Equivalent<Legacy.ProductionDay, Generated.ProductionDay>>,
  Assert<Equivalent<Legacy.Progress, Generated.Progress>>,
  Assert<Equivalent<Legacy.SettledDay, Generated.SettledDay>>,
  Assert<Equivalent<Legacy.Settlement, Generated.Settlement>>,
  Assert<Equivalent<Legacy.Status, Generated.Status>>,
  Assert<Equivalent<Legacy.StoredPage, Generated.StoredPage>>,
  Assert<Equivalent<Legacy.StoredSeries, Generated.StoredSeries>>,
  Assert<Equivalent<Legacy.StoredSummary, Generated.StoredSummary>>,
  Assert<Equivalent<Legacy.Trend, Generated.Trend>>,
  Assert<Equivalent<Legacy.TrendDay, Generated.TrendDay>>,
  Assert<Equivalent<Legacy.TrendSeries, Generated.TrendSeries>>,
  Assert<Equivalent<Legacy.TypeSeries, Generated.TypeSeries>>,
  Assert<Equivalent<Legacy.Usual, Generated.Usual>>,
  Assert<Equivalent<Legacy.UsualHour, Generated.UsualHour>>,
  Assert<Equivalent<Legacy.UsualType, Generated.UsualType>>,
  Assert<Equivalent<Legacy.ZoneAnchor, Generated.ZoneAnchor>>,
];
export type VerifiedDtoParity = Parity;

// @ts-expect-error a required query cannot be missing
getProduction({});
// @ts-expect-error the timeline flag is boolean, not a string
getProduction({ query: { zone: 'SE4', timeline: 'true' } });
// @ts-expect-error unknown query parameters
getEurope({ query: { area: 'SE4' } });
// @ts-expect-error unknown level
getMix({ query: { zone: 'SE4', level: 'region' } });
// @ts-expect-error GET does not take a body
getZones({ body: {} });
// @ts-expect-error the explorer page needs a complete request
getStoredPage({ body: {} });
// @ts-expect-error the explorer summary needs a complete window
getStoredSummary({ body: {} });

async function inferred(signal: AbortSignal) {
  const europe: EuropeSnapshot = await dashboardData(signal, signal => getEurope({ signal }));
  const production: Production = await dashboardData(signal, signal => getProduction({ signal, query: { zone: 'SE4' } }));
  const zones: ZoneAnchor[] = await dashboardData(signal, signal => getZones({ signal }));
  // @ts-expect-error response shapes cannot be selected by the caller
  const wrong: Production = await dashboardData(signal, signal => getEurope({ signal }));
  // Keep the type assertions above visible to the compiler only.
  return { europe, production, zones, wrong };
}
void inferred;
