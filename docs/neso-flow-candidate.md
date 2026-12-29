# NESO named interconnector outturn candidate (#57)

The original parser exposes a typed, fixed CKAN request boundary with mock
tests. All shipped registries deny its provisional named-link keys. The
[separate explicit manual typed pilot](neso-import-pilot.md) uses a reviewed
canonical Store scope for only four named links per product. The parser alone
registers no grants, job, writer or public endpoints.
No observed provider values were retained or included in test fixtures.

## Source evidence checked 29 December 2026

The British National Energy System Operator (NESO) publishes
[Historic Demand Data](https://www.neso.energy/data-portal/historic-demand-data)
and [Demand Data Update](https://www.neso.energy/data-portal/daily-demand-update)
with individually named interconnector power outturns. These are signed MW,
not negotiated capacity, scheduled commercial exchanges or settlement MWh.
The portal's source is NESO; [its public data-sharing approach](https://www.neso.energy/corporate-information/data-sharing-approach)
explicitly classes historic demand as open. Its [2026 resource dictionary](https://www.neso.energy/data-portal/historic-demand-data/historic_demand_data_2026)
and [rolling resource dictionary](https://www.neso.energy/data-portal/daily-demand-update/demand_data_update)
define actual versus forecast, half-hour settlement periods, and positive MW
as importing into Great Britain. Negative values denote exports. NESO's own
[operational metering publication](https://bmrs.elexon.co.uk/generation-by-fuel-type)
through Elexon also documents actual, not scheduled, metering; it is a separate
higher-frequency candidate, not an entitlement for an unrelated endpoint.

Both exact CKAN `package_show` results declare author NESO, license ID `ESO`,
license title `NESO Open Data Licence`, and link to that licence. The
[NESO Open Licence v1.0](https://www.neso.energy/data-portal/neso-open-licence)
is based on OGL 3.0 and explicitly permits reuse, adaptation, and redistribution.
Credit **Supported by National Energy SO Open Data**, link to the source and
terms, and avoid implied endorsement. Review licence changes regularly; its
scope excludes third-party rights NESO cannot license. No current grant is
created by a response field or successful parsing. The eventual independent
entitlement review must preserve conditions and exact source identity. Do not
use these informational observations for safety-critical or operational control.

| Exact resource | Package | Resource ID | Quality |
|---|---|---|---|
| Historic Demand Data 2026 | `historic-demand-data` | `8a4a771c-3929-4e56-93ad-cdf13219dea5` | Reported, 21-day publishing lag, later corrections possible |
| Demand Data Update | `daily-demand-update` | `177f6fa4-ae49-4182-81ea-0c6b35f26ca6` | Preliminary reported actual, rolling window, settlement revisions |

A bounded anonymous CKAN check (no retained response bodies) found:

- Archive: 16,416 Actual rows, newest delivery Dec 8 settlement period 48;
  all ten named fields non-null in the four newest returned rows.
- Rolling: 2,817 Actual rows, newest Dec 29 settlement period 33 (16:00 UTC);
  all ten named fields non-null in the four newest returned rows. The publisher
  describes daily publication and settlement data generally lagging about ten
  days, so current preliminary values and eventual settlement updates are not
  equivalent and no freshness guarantee is inferred from this sample. Its
  rolling coverage is the first day of the previous month through the current
  day; the publisher also warns of unresolved data issues on 3–13 October 2026.
  The affected fields were not specified, so do not automatically mark every
  interconnector observation in that interval invalid or missing; verify the
  correction status and exact series before activation.
- Exact date + Actual + single-field projected requests for Dec 7 gave 48
  records, 48 non-null Nemo readings in both resources. Archive March 29 and
  October 25 returned 46 and 50 records respectively, all non-null, confirming
  local settlement-day clock changes. No numerical values were retained.
- The API requires `_id` in the projection (otherwise the filtered count
  operation returned HTTP 409). Returned field schema contains all dataset
  columns, but the projected records contain only `_id`, settlement date and
  period, Actual/Forecast and the exact named flow field. `limit=0` returns
  field descriptions, including unit/sign, without records.

## Contract and scope

The archive candidate is intentionally only the reviewed 2026 resource, not
an arbitrary year lookup or a claim that links were present throughout earlier
history. The rolling candidate is separate, never a silent fallback or revision
of the archive. Keep exact resource and link in the source identity; no per-row
upstream publication timestamp or stable revision was established. Receipt
is local knowledge time, not publication time; updated values are possible.

| Source field | Connection (see [NESO overview](https://www.neso.energy/document/356511/download#page=11)) |
|---|---|
| `IFA_FLOW`, `IFA2_FLOW`, `ELECLINK_FLOW` | GB–France (three separate links) |
| `BRITNED_FLOW` | GB–Netherlands |
| `NEMO_FLOW` | GB–Belgium |
| `NSL_FLOW` | GB–Norway (Elexon reference: NORWAY2; independently confirm mapping before map use) |
| `VIKING_FLOW` | GB–Denmark (Elexon reference: DENMARK1; independently confirm mapping before map use) |
| `MOYLE_FLOW` | GB–Northern Ireland |
| `EAST_WEST_FLOW`, `GREENLINK_FLOW` | GB–Ireland (two separate links) |

Greenlink appears in the rolling dataset but its machine metadata lacks unit
and sign. The candidate rejects that exact daily source before any request;
archive Greenlink has the same documented MW/sign as the other fields. All
other nine daily and ten archive fields meet the metadata contract. The
actual physical connection maps to a named link, **not** to the zone-border
net-flow metric. France's three links and the three links to the island of
Ireland (one all-island SEM market area) cannot each be a whole-zone total.
Do not sum incomplete/misaligned samples, equate a GB-side signed reading with
a remote-end measurement (losses), or double-count overlapping Elexon, Elia,
ENTSO-E or EirGrid records. Future source/metric schema and UI work must bind
explicit named-link identity and optional separately authorized complete
border aggregation; no aggregation is implemented here.

The [Elexon settlement definition](https://www.elexon.co.uk/bsc/settlement/)
uses local London midnight with 46/48/50 elapsed half-hours on clock-change
and ordinary days. Convert midnight to UTC then advance elapsed seconds; do
not resolve local 01:00 times by guessing a daylight-saving offset. Query one
local day, exact typed resource, exact named field, `Actual` only, and a
sentinel of expected native count + 1 (max 51). Range/duplicate/identity/type
errors fail closed. Explicit null and real zero differ; missing intervals are
absent. A partial actual rolling day or gaps never implicitly complete a day
checkpoint. All outputs have a native `[start,end)` interval, signed as GB
import-positive, with quantities exactly scaled from integer MW. Public
source keys remain separate from any domain border observation.

The fixed HTTPS endpoint is `https://api.neso.energy/api/3/action/` with
`package_show`, then a schema-only `datastore_search`, then the bounded records
request. The separate manual pilot implements bounded streaming, fixed HTTPS
without redirects/proxies or retries, five-second start spacing (NESO reserves
throttling; no numerical quota was established), timeouts, current rights
preflight before each request and retention, and safe opaque diagnostics. It
uses documented machine access, not website scraping. Real requests must never
run as required CI calls. All candidate transport tests are mock-only; the
manual client has no credentials, and no live test has been performed.

## Related sources (not enabled)

- [Elexon Insights interconnector flows](https://bmrs.elexon.co.uk/interconnector-flows)
  identifies NESO operational metering and signed five-minute flows. Its
  [API documentation](https://bmrs.elexon.co.uk/api-documentation/endpoint)
  distinguishes raw `FUELINST` from downsampled summary and half-hour data.
  The official [developer portal](https://developer.data.elexon.co.uk/) identifies
  its APIs as public without keys and governed by the BMRS data licence and API
  terms. An anonymous bounded raw FUELINST query returned four non-null records
  each for ten exact link categories, with signed negatives; the official
  reference endpoint `reference/interconnectors/all` identified NORWAY2 and
  DENMARK1 for North Sea Link and Viking respectively. Elexon's [open-data announcement](https://www.elexon.co.uk/bsc/article/bsc-insight-the-insights-solution-puts-data-on-the-wholesale-market-at-your-fingertips/)
  states openness subject to BSC Panel exceptions; verify exact current licence
  and exact current API terms before enabling it: the linked current legal
  pages returned HTTP 403 to direct review. This is a strong
  near-real-time candidate but is not independent of NESO metering.
- [EirGrid real-time system information](https://www.eirgrid.ie/grid/real-time-system-information)
  and [dashboard interconnection](https://www.smartgriddashboard.com/roi/interconnection/)
  describe EWIC, Moyle and Greenlink as **estimated measured GB-end** net
  physical MW, not independent reciprocal Ireland-end observations. The
  [dashboard open data licence](https://www.smartgriddashboard.com/7z0gs3SPnWUJY77Nr54vQ%3D%3D/open-data-license/)
  governs specifically licensed data; a stable documented machine interface,
  native cadence and sign were not established here. Do not scrape dashboard
  presentation or count these alongside NESO links for the same interval.
- [NESO N2EX GB Day-Ahead Price](https://www.neso.energy/data-portal/day-ahead-power-exchange-prices-nordpool/_n2ex_gb_day-ahead_price)
  is a five-year-rolling GBP/MWh **hourly** auction series, distinct from the
  separate half-hour/harmonised products or a daily average. Schema-only CKAN
  request returned 46,249 records available and fields Date, Delivery Period
  (labelled GMT), Price; no price rows requested. NESO lists its open licence
  but specifically identifies Nord Pool as supplier, whose [redistribution
  terms](https://www.nordpoolgroup.com/en/services/power-market-data-services/faq/faq-premium-container/what-kind-of-redistribution-licences-do-you-have/)
  restrict onward reuse under ordinary market-data licences. The exact upstream
  grant for this dataset, including public charts/browser JSON, is unresolved.
  Do not enable it from NESO's general licence alone.
