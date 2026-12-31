# Price data: release decision (issue #8)

*The synthetic price demo mentioned below was removed on 31 December 2026; the app
is private and shows real prices to its owner only.*

**Research date:** 29 December 2026. **Decision:** conditional GO for an
attributed, unmodified Iberian day-ahead price view using OMIE's own public
files. NO-GO for default real-price display in Sweden or a Europe-wide price
feed until appropriate rights are established. The Nordic vertical slice can
still show licensed physical flows, with a separate, clearly identified
synthetic price demo. This is a conservative engineering assessment of
published terms, not legal advice. No account, payment or provider contact was
made during this investigation.

## What the UI needs

- Current, historical, and already published future delivery intervals of the
  **wholesale day-ahead clearing price**, linked to the bidding zone, not the
  retail tariff or an intraday trade. Keep original currency and unit;
  EUR/MWh is the preferred original where supplied. Tomorrow's published
  auction results are known future delivery prices, not predictions.
- Preserve source, series, entitlement, delivery interval, native resolution,
  file/document revision, publication time when supplied and fetch time.
  Publication time and delivery time are different. Unknown/late values are
  unavailable, not zero. Negative and zero prices are legitimate.
- A public repository, anonymous API access and a private API token are not
  evidence of permission to redistribute data. Internal processing, storing
  history, public graphs and downloadable/raw APIs are separate permissions.

## Direct price-owner candidate: OMIE (Spain and Portugal)

[OMIE legal warning](https://www.omie.es/en/legal-warning) allows free use of
public information offered without charge, subject to preserving its original
contents and citing OMIE for use of the original format. The [Spanish
original](https://www.omie.es/es/aviso-legal) has the same condition. This is
direct evidence from the Iberian market operator, not a downstream assertion
about ENTSO-E. It is not a blanket CC BY licence for transformations or
redistribution of a derived database. OMIE does not guarantee its data format
will remain unchanged.

The [operator's day-ahead price page](https://www.omie.es/en/market-results/daily/daily-market/day-ahead-price)
identifies the native Spanish and Portuguese clearing prices. The [official
public file repository](https://www.omie.es/en/file-access-list) offers a
rolling six-year archive. Its [file-format specification, v1.38, §5.1.1.1,
page 14](https://www.omie.es/sites/default/files/2026-09/formato_ficheros_inf_pub_138.pdf#page=14)
documents the same data in `marginalpdbc_YYYYMMDD.version` and
`marginalpdbcpt_YYYYMMDD.version`; use only one, avoiding duplicate imports.
The Spain file contains both Portugal and Spain price columns, in that order
according to this specification. File values are EUR/MWh. Published files
have a version suffix; select the latest listed revision rather than assuming
that `.1` is forever final. The repository title still says hourly, but
quarter-hour trading began 30 September 2025 for next-day delivery.

**Conditional GO (display):** use directly sourced original public files to
present the unmodified values, zones, intervals, unit and attribution together.
Because the terms allow use of original public information, a faithful chart
and exact-value table are a reasonable limited interpretation, *not an
explicitly enumerated chart/API redistribution licence*. Keep the original
file and time labels for provenance. A read-only chart data endpoint may
transport only those intact values needed for a bounded requested view, with
all provenance and the source link; do not expose a general-purpose replay
feed or bulk API. Do not equate transport with an unrestricted data-export
right. If a rights reviewer cannot establish that the graph/data transport
preserves the original content, instead provide a link to OMIE's original
published results and leave real prices disabled. The issue's research
recommendation does not enable any source in production by itself.

**Conditional GO (internal retrieval and history):** retrieve the public
files using modest, documented, non-abusive HTTP requests; retain original
files and the lossless normalized records only for the published view.
Original content includes its zone, market, time interval, unit, value and
version; time-zone normalization must preserve the instant and original label.
Retain complete source files rather than altering the retained original, with
a hash to identify revisions. Keep retention within the published rolling
archive unless separately cleared. Attribute to `OMIE` and link to the
original results/file and legal warning; make clear the chart is independent.
No signup or key is needed for these public files. No third-party data may be
added under OMIE's grant.

**NO-GO by default (beyond the narrow display):** no new derived/adapted price
series, currency conversion, interpolation, averages/downsampling, arbitrary
external API, CSV bulk download, source-file mirror, repository fixture with
real market data, or model training with stored market data without separate
review and explicit evidence of permitted use. Do not silently interpret
OMIE's free-use language as an open database licence. Direct users to OMIE
for original downloads. Before enabling the limited public view, record the
reviewed entitlement, exact audience/use/zone/series, terms evidence date,
retention limit and re-check policy in the rights registry. An operator using
an otherwise entitled private instance still needs an applicable grant for
the desired operations.

### Anonymous access evidence (no raw prices included)

The public file index showed tomorrow's delivery file for 30 December,
listed with modification time 29 December 13:30:54. This demonstrates next-day
availability, not a guaranteed publication time. Individual GET tests used
`https://www.omie.es/en/file-download?filename=marginalpdbc_YYYYMMDD.1&parents=marginalpdbc`.
Every response had `Content-Type: application/octet-stream`, a `MARGINALPDBC;`
header, six semicolon-delimited row fields and a trailing delimiter. The
following were observed; hashes identify retrieved bytes without exposing data:

| Delivery date | HTTP | Price rows | Bytes | SHA-256 |
|---|---:|---:|---:|---|
| 2026-12-29 | 200 | 96 | 2691 | `5f3f292e4e3fdbc4f66fe68c535bb1b6ea54fb00808af0d98261b2f50bd3fc84` |
| 2026-12-30 | 200 | 96 | 2649 | `5b4759d8cff619216a6547606c45e1db6497743b60ba70336b255d47d86ff23d` |
| 2026-10-25 (fall DST) | 200 | 100 | 2734 | `763aebcdccc9ed1b94aba4be4de4d73ac76376a2c8660f87424b1dee1dd0f79e` |
| 2026-03-29 (spring DST) | 200 | 92 | 2279 | `9159169cd6b18c158ee7c3a0cc1c9c588dc42282617ce697dc9f3c670c1b8f95` |
| 2025-09-29 (hourly era) | 200 | 24 | 625 | `fcbb2f3ccacd8dddf85228451212c8a52d3e2888df152fabfa27ca887af7cded` |

These are access and structural checks, not verification of the individual
price values or the interpretation of their columns. Validate asymmetric
PT/ES prices against the official market display and compare the reported
intervals against Madrid market local-day boundaries (not Lisbon midnight or
fixed UTC+1 throughout the year). Do not rely on row count alone to infer
resolution or assume a shortened file is a complete day. Historic formats may
vary; reject unknown schema or incomplete periods rather than filling gaps.

## Alternatives evaluated

| Source | Coverage / access | Public price history + current + published future decision |
|---|---|---|
| [ENTSO-E Transparency Platform](https://transparencyplatform.zendesk.com/hc/en-us/articles/15696677194644-Request-Endpoint) | Broad Europe, A44 price; free account, REST access request, token. | **NO default.** [CC BY list](https://transparencyplatform.zendesk.com/hc/en-us/article_attachments/40921869379729), item 18, covers eligible physical flows, not 12.1.d prices. [Terms](https://transparencyplatform.zendesk.com/hc/en-us/articles/40921911218961-Legal-Terms-and-Conditions) distinguish free reuse from mere access. Obtain appropriate original market data owner grant before serving third parties; no prices in shared demo fixtures. An entitled private operator can configure an adapter only within their own use/storage conditions. |
| [Nord Pool day-ahead](https://www.nordpoolgroup.com/en/services/power-market-data-services/day-ahead-market-data/) | Nordics, Baltics, CWE and UK; paid products, historic availability varies (some back to 1992). | **NO default.** [Redistribution licences](https://www.nordpoolgroup.com/en/services/power-market-data-services/faq/faq-premium-container/what-kind-of-redistribution-licences-do-you-have/) distinguish original/modified values, restricted view and full public redistribution; fees separate. Entitled internal/household use is not equivalent to public graph or API permission. Confirm product, coverage, audience and retention. Link to [official public price view](https://data.nordpoolgroup.com/auction/day-ahead/prices) where unavailable. |
| [EPEX SPOT / RTE éCO2mix](https://www.rte-france.com/en/data-publications/eco2mix/market-data) | France and other areas. | **NO.** RTE explicitly identifies EPEX ownership and prohibits other third-party uses without consent. EPEX market data access and redistribution must be independently licensed; a public graph is not permission to scrape. |
| [Elpriset just nu](https://www.elprisetjustnu.se/elpris-api) | SE1–4, anonymous per-day JSON; archive from 2022-11-01; hourly before, 15-minute from 2025-10-01; tomorrow no earlier than 13 local. | **NO default.** Site permits broad use and asks attribution, but identifies ENTSO-E as its upstream and a third-party FX conversion; rights chain not established. Attractive private candidate where existing access terms permit that use; cannot promote it to a public source based on its grant alone. |
| [Energinet Day-Ahead Prices](https://www.energidataservice.dk/terms-and-conditions) | Denmark and selected neighbouring zones; anonymous API. | **NO default.** The TSO explicitly excludes Day-Ahead Prices from CC BY. Its licensed physical-flow data remain useful. |
| [Fingrid](https://data.fingrid.fi/en/faq) | Finland. | **NO.** Official FAQ explains that the TSO does not own spot price information and cannot distribute it as open data. |
| [SMARD / Energy-Charts](https://www.smard.de/en/datennutzung) | DE-LU and selected connected zones incl. SE4. | **HOLD.** SMARD generally applies CC BY 4.0 to downloadable market data, but its own data-use page specifically flags wholesale-price licensing review. A downstream CC BY assertion is not decisive. The final [HEDWIG ruling of 27 Nov 2026](https://www.bundesnetzagentur.de/SharedDocs/Pressemitteilungen/DE/2026/20261127_Hedwig.html?nn=659906) points toward wider lawful reuse of German energy-market data. The [official background paper](https://www.bundesnetzagentur.de/DE/Fachthemen/ElektrizitaetundGas/Hedwig_111g/_DL/HEDWIG_Hintergrundpapier.pdf?__blob=publicationFile&v=6#page=2) schedules expanded SMARD from summer 2027, phased collection from April 2027 to April 2028. Revisit when actual price-series terms/access are published and verify zone scope; not proof for current or all Swedish data. |
| [Italy GME API](https://www.mercatoelettrico.org/en-us/Home/APIService) | Italian market; signed terms and identification, free personal API. | **NO default.** [API licence, October 2026, §§5–6](https://gme.mercatoelettrico.org/Portals/0/Documents/en-US/20261013CONDIZIONI_GENERALI_API_En.pdf#page=2) limited to own informational use, non-transferable; commercial redistribution restricted. Private, appropriately registered user only, within the grant. |
| [EI Elpriskollen](https://ei.se/om-oss/statistik-och-oppna-data/historiska-jamforpriser-pa-avtal---elhandel), [Vattenfall](https://www.vattenfall.se/elavtal/elpriser/rorligt-elpris/prishistorik/) | Swedish retail contract prices/retail price history. | **NO for this metric.** Different product (household comparison/tariff prices, fees or purchasing costs); no independent day-ahead source grant established. |
| [EU Power Forecast](https://eupowerprices.com/api/) | Approved accounts receive two-week hourly forecasts. | **NO.** [Terms](https://www.eupowerprices.com/terms/) restrict redistribution; these are model predictions, not day-ahead auction outcomes. |

No fully unrestricted, machine-readable, day-ahead wholesale price source
covering all Swedish zones or Europe was established by this investigation.
This does not prove that none exists. Other aggregators, weather models,
monthly retail price statistics, futures contracts, and balancing-market
prices do not meet the original day-ahead metric and cannot silently replace
it. OMIE is the strongest direct and free candidate for an initial real-price
view, but Iberian only. Continue Nordic flow work without waiting for price
rights. Keep provider implementations independent from public release gates.

## Delivery and acceptance plan

1. Record rights as deny-by-default per source/series/zone and intended use,
   including internal storage vs public display vs export, reviewed evidence and
   revocation. No actual values in the repository. Link to upstream results
   from unavailable zones; avoid implying upstream endorsement.
2. Provide deterministic synthetic Swedish/European prices using an explicit
   demo provider and fake clock. Test both 15-minute and hourly days, negative
   and zero values, DST boundaries, missing points, delayed or revised tomorrow
   auctions and unknown future; demo labels visible on the map, chart, API
   payloads and tooltips. Never silently substitute demo values on live views.
3. Implement an OMIE file adapter in a follow-up PR behind a narrowly
   reviewed entitlement. Parse the two original price fields losslessly,
   validate calendar/date/version, header, terminator, range and unique period
   IDs. Test six-field records and both DST transitions, partial/duplicate
   records, HTTP 404 vs timeout/429, corrections/revision idempotence, and
   distinct zone prices. Test fixtures must be independently synthetic, not
   captures of original restricted price data. Check real endpoint contract with
   the date-specific file test above (bounded live smoke, not CI dependence).
4. Poll only today's and next day's listings/files after normal auction
   publication; retry cautiously and display the source age. Historical backfill
   is bounded to required dates and approved retention, uses listing versions,
   and is resumable. No new network exposure or extra infrastructure required.
5. Before enabling real prices, compare a selected asymmetric ES/PT period
   against the market operator's results and explicitly verify the rights matrix
   for original-data graph and narrow UI transport. Ensure blocked data cannot
   be accessed via any snapshot/chart/history route, query parameter, error,
   log, cache, backup export or public file. Where terms are uncertain, leave
   the relevant operation/source disabled. Verify that live-mode missing values
   remain null and demo values cannot be mislabelled as observed.
6. Revisit SMARD once its new wholesale datasets and terms are available in
   2027, and use an individually entitled ENTSO-E / Nord Pool adapter on
   appropriately restricted private instances, not as the public default.
   Future predictions need a separate model/source entitlement, issue time,
   uncertainty and evaluation ticket.

## Supplemental national-source investigation

Checked 29 December 2026 after the initial decision, using the operators' own
published terms. **No new live price provider is cleared for automatic
publication.** The source below materially improves the prospects of a Swedish
*historical* view; it does not solve live Swedish prices.

### Svenska kraftnät: an explicitly licensed but stale archive

The [actual day-ahead price resource](https://data.svk.se/dataset/market_data_day_ahead_area_prices/resource/cf392ef3-7345-4e98-970e-83088c185570)
identifies Sweden and neighbouring countries, includes both a dataset and a
resource-level CC BY 4.0 licence, identifies Svenska kraftnät as copyright
holder and says to credit its business units. The [portal's terms](https://data.svk.se/about)
specifically name day-ahead prices as available information, and permit copying,
sharing, modification and commercial use with appropriate attribution, including
charts, applications and automated retrieval. They explicitly prohibit operational decision-making or operations, electricity
network/system operation, and safety- or time-critical functions. This is stronger evidence than an unrelated aggregator's
licence statement. Credit `Source: Svenska kraftnät (data.svk.se)` and retain
licence and modification notices for any approved use.

However, the resource copyright notice also reserves rights to the respective
holders of the data. A reservation of residual rights is not by itself a
revocation of the explicit CC BY licence; the remaining question is whether Svk
has authority over all underlying market prices for the intended onward use.
Its [explanation of the original Control Room](https://www.svk.se/press-och-nyheter/nyheter/allmanna-nyheter/2026/varfor-ar-det-sa-mycket-strul-med-kontrollrummet-sidan/)
says Statnett compiles external European flow and price data for that website.
That description does not establish the upstream rights chain for this separate
CKAN resource. Before enabling public display or machine-readable UI transport,
confirm that the resource's grant reaches the individual market values and their
repeated delivery to browser clients, as opposed to just Svk's catalogue or
metadata. Do not fetch the original Control Room presentation endpoints as a
workaround. Retain the default denial until reviewed.

**Actual access evidence:** anonymous CKAN request
`https://data.svk.se/api/3/action/datastore_search?resource_id=cf392ef3-7345-4e98-970e-83088c185570&limit=1`
returned HTTP 200, `success: true`, and a total of 1,196,959 rows; the schema
has `start_time_sweden`, `start_time_utc`, `bidding_zone`, `price` (numeric) and
`price_unit`. The first returned sample (not the proven minimum) was SE2,
2020-11-03 13:00 UTC. Adding `sort=start_time_utc%20desc` also returned HTTP 200,
with latest record 2026-07-01 21:45 UTC (NO3, 23:45 local Sweden, `EUR-MWh`).
The grouped per-zone min/max SQL endpoint returned HTTP 400; full per-zone
coverage was not proven. The resource officially warns that updates ceased on
1 July 2026 and some time/zone data may be absent, consistent with the maximum
observed record. The metadata's October modification date does not imply new
price delivery intervals. No individual prices were retained in this report.

**Decision:** conditional candidate for historic charts/API *only* after rights
review, with explicit archive cut-off, unavailable-time/zone rendering and
coverage validation. Not current or next-day data, not a basis for a real-time
price map. An eventual adapter can reuse the CKAN infrastructure and normalized
price types; determine native delivery resolution from actual time/series data
rather than assuming PT15M for earlier hourly periods. Do not claim coverage
back to the metadata's 2020-01-01 start until verified.

### Other authoritative national alternatives

| Source | Evidence and consequence |
|---|---|
| Czech Republic, [OTE DAM](https://www.ote-cr.cz/en/short-term-markets/electricity/day-ahead-market) | Official day-ahead XLSX downloads exist, but [OTE terms](https://www.ote-cr.cz/en/documentation/term-of-use) forbid copying/reproduction without consent. NO public data feed. |
| Poland, [TGE GPI](https://gpi.tge.pl/en/informacje/zastrzezenia-prawne) | Public exchange platform terms permit only personal non-commercial use; not a redistribution grant. [PSE RCE](https://www.pse.pl/oire/rce-rynkowa-cena-energii-elektrycznej) is a settlement-related market price/index, not demonstrated to be the original day-ahead clearing series. NO substitution. |
| Belgium, [Elia data catalogue](https://opendata.elia.be/explore/dataset/ods204/map/) | Day-ahead-price search identifies AMT Moment (`ods204`), an indication that price exceeds a threshold, not the original market prices. Other open data concern balancing. NO matching source found. |
| Great Britain, [Elexon public APIs](https://developer.data.elexon.co.uk/) | The API is documented as public, without key. Its [Market Index Definition](https://www.elexon.co.uk/bsc/article/market-index-definition-statement-review-2025/) defines a weighted short-term index and excludes the day-ahead auction product (zero weighting). NO matching clearing-price source; the index should only appear as a separately named metric if needed and licensed. |
| Netherlands, [TenneT API catalogue](https://developer.tennet.eu/specs/) | Reconciliation, balancing and reserve prices are described; no public original day-ahead clearing-price grant was identified. NO activation. |
| Estonia/Baltic region, [Elering FAQ](https://www.elering.ee/en/faq), [exchange price display](https://estfeed.elering.ee/exchange-prices) | The operator identifies Nord Pool as the price source rather than claiming ownership. Its display can include VAT, so it is not automatically equivalent to wholesale prices. No onward price-series grant established. |
| Hungary, [HUPX website terms](https://hupx.hu/terms-and-conditions-use-hupx-ltds-website) | Express prior consent required for redistribution; free internal calculation permission is separate. Its [data-service terms v4.1](https://labs.hupx.hu/about_us/general_terms), effective 21 January 2027, distinguish limited non-reconstructable chart/selected values from a vendor licence permitting historic downloads and redistribution. Not an open no-cost public API grant. NO default. |

These are evidence of restrictions or metric mismatches for the checked
sources, not a claim that no other lawful sources exist. OMIE remains the
strongest direct exchange-owner candidate for live Iberian prices, subject to
its conservative original-content-use gate. Keep all actual providers disabled
until suitable operation-specific entitlement is reviewed, including browser
JSON transport (it can expose data just as an export can).
