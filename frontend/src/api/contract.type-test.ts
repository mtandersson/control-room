// Compiled by svelte-check. This file is not imported by the application.
import { getEurope, getProduction, getMix, getStoredPage, getStoredSummary, getZones } from './generated/sdk.gen.ts';
import { dashboardData } from './client.ts';
import type { EuropeSnapshot, Production, ZoneAnchor } from './generated/types.gen.ts';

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
