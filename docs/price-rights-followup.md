# Additional day-ahead price rights evidence

Checked 29 December 2026. This supplements the
[price-source decision](price-source-decision.md). It establishes no new
public price entitlement and does not activate a provider. The conclusions
are conservative release gates based on published terms, not legal advice.

## Exact source restrictions

| Source | Primary evidence and consequence |
|---|---|
| ENTSO-E Transparency Platform | [Current legal page](https://transparencyplatform.zendesk.com/hc/en-us/articles/40921911218961-Legal-Terms-and-Conditions), [terms §§2.5/3.1/3.3](https://transparencyplatform.zendesk.com/hc/en-us/article_attachments/40921869376401), [free-reuse list](https://transparencyplatform.zendesk.com/hc/en-us/article_attachments/40921869379729), dated 18 October 2023: Article 12.1.d (A44 day-ahead prices) is absent from the list; 12.1.g physical flows are included subject to the specified exclusions. Eligible items are CC BY 4.0 with attribution. Check the current list before each reuse, and obtain primary-owner agreement where required by the terms. A cached grant/review date alone is not proof of continuing permission. The [REST access request](https://transparencyplatform.zendesk.com/hc/en-us/articles/15696677194644-Request-Endpoint) grants access, not an unrestricted public price licence. No price grant. For automation, use documented machine interfaces rather than the website presentation as a workaround. |
| Energinet, Denmark and neighbours | Both Day-Ahead Prices and discontinued Elspot Prices are expressly excluded from CC BY under the [English and Danish terms](https://www.energidataservice.dk/terms-and-conditions). Anonymous metadata for [DayAheadPrices](https://api.energidataservice.dk/meta/dataset/DayAheadPrices) identifies the Nord Pool market, PT15M from 1 October 2025, and a DKK conversion based on the national bank's exchange rate. Metadata for [Elspotprices](https://api.energidataservice.dk/meta/dataset/Elspotprices) identifies Nord Pool Spot, PT1H and cessation on 30 September 2025. The current metadata's author field is Energinet, which does not establish ownership of underlying market data. No separate EPEX grant was found. Neither dataset is covered by the separate physical-flow entitlements. |
| Estonia, Elering | [Official price display](https://estfeed.elering.ee/exchange-prices), [FAQ](https://www.elering.ee/en/faq) and [market handbook](https://www.elering.ee/raamat/elektrituru-kasiraamat/4-elektriturg/47-vordse-kohtlemise-printsiibid-labipaistvus-ja) identify Nord Pool as the price source; Elering's own data-publication agreement is not a downstream sublicense. An accessible dashboard API or an Estfeed metering-data agreement is not evidence of a public wholesale-price grant. |
| Slovenia, BSP SouthPool | [Exchange rules v3, page 50](https://www.bsp-southpool.com/files/documents/rules/current/EN/BSP_Rules_-_Exchange_Rules_v3.0.pdf#page=50) reserve market-index and product-price rights to BSP; participant own-use permission is not a public feed licence. [Market data provision](https://bsp-southpool.com/market-data-provision) is a separate offering. |
| Czechia, OTE | [Website terms](https://www.ote-cr.cz/en/documentation/term-of-use) restrict reproduction without consent. Downloadable market results alone do not authorize a new public feed. |
| Hungary, HUPX | [Website terms](https://hupx.hu/terms-and-conditions-use-hupx-ltds-website) distinguish internal calculations from redistribution requiring prior consent, even for noncommercial use. The [data-service terms](https://labs.hupx.hu/about_us/general_terms) effective 21 January 2027 distinguish limited non-reconstructable chart access from vendor redistribution. Neither is an unrestricted free public feed. |
| Romania, OPCOM | [Disclaimer](https://www.opcom.ro/index.php/disclaimer/133/en) limits market data use to internal purposes; republication to the public or Internet is excluded. |
| Bulgaria, IBEX | [Copyright notice](https://ibex.bg/copyright-notice/) permits narrow educational/scientific or nonessential uses, not an ongoing full-price feed; [data provision](https://ibex.bg/data-provision-en/) is a separate commercial agreement, with onward use to be negotiated. |
| Croatia, CROPEX | [Market data fee schedule, 28 May 2026, page 2](https://www.cropex.hr/images/8_CROPEX_Market_Data_Fee_Schedule_-_28.5.2026.pdf#page=2) distinguishes publication/distribution from own access. No free public grant verified. |
| Greece, HEnEx | [Official price list, January 2025](https://www.enexgroup.gr/documents/20126/234658/EnExGroup_Price_List_v.01.01.2025.pdf#page=26) lists market-data products; no current free public redistribution grant was established. |
| Switzerland | [Open-data catalogue resource](https://opendata.swiss/en/dataset/energiedashboard-ch-strompreis-spotmarkt-day-ahead-base/resource/da7627bd-c0e0-4735-b9a6-47b6c974c03e) denotes reuse terms by request. The [federal energy dashboard](https://energiedashboard.admin.ch/preise/strom) publishes a daily average, not the native clearing intervals. Not a substitute for the requested metric. |
| Ireland, SEMOpx | [Market file index](https://www.semopx.com/market-data) and [data-service-provider information, page 2](https://www.semopx.com/sites/semo/files/documents/general-publications/SEMOpx-Market-Data-Sources-for-Data-Service-Providers-v1.0.pdf#page=2) document delayed reports and service products, not a general onward-use grant. The 60-minute harmonised reference price is an average ([market results](https://www.semopx.com/market-data/market-results)), not automatically the native day-ahead clearing series. The [EirGrid dashboard](https://www.smartgriddashboard.com/roi/about/) also presents imbalance prices, a different metric. |

Fingrid's [FAQ](https://data.fingrid.fi/en/faq) confirms that the TSO lacks
ownership of spot prices and cannot publish them as its open data. SMARD's
[own data-use page](https://www.smard.de/en/datennutzung) still notes ongoing
wholesale-price rights work despite the November 2026 HEDWIG ruling. Revisit
its specific new datasets and terms in 2027 rather than treating a general
open-data statement or downstream aggregator as an upstream market grant.

## Release and next steps

- **Current day-ahead prices:** no unconditional free source established for
  Swedish or Europe-wide anonymous public display, storage and browser JSON.
  OMIE's own original public files remain the strongest conditional Iberian
  candidate (see the original decision). Svenska kraftnät's licensed but
  discontinued archive remains a historical candidate only, subject to the
  unresolved upstream-rights review there.
- Obtain an ENTSO-E account and request REST access only when needed and
  authorized. For A44, separately establish the original market owners' grant
  for the exact bidding-zone/market series. Access to eligible physical flows
  can be evaluated independently under the current free-reuse list and exact
  source/series exclusions.
- Ask the original market operator or appropriate authorized distributor to
  specify whether each desired use is allowed: machine retrieval and internal
  processing, retention/backfill/revisions, public chart/value-table display,
  bounded browser JSON delivery, bulk export, transformations, and required
  credits, review and revocation. A private instance requires its own applicable
  entitlement; private-network reachability is not authentication.
- For OMIE in particular, confirm that faithful original-value charts and
  bounded JSON needed to render them are covered. Until that is established,
  provide official result links, not a mirrored feed. No real values should
  appear in fixtures, denied API responses, logs, or publicly downloadable files.

No signup, credentials, purchase, or provider contact was undertaken, and no
individual price values were retained or price-series API calls made in this
supplemental check.
