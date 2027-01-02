# Data sources, time semantics and usage rights

Research checked 29 December 2026. Data access does not imply publication permission. This is a technical assessment rather than legal advice. Check provider terms and eligible series before enabling any public display, storage or export.

What the live view's sources allow a public version to show is listed per series in the [public release review](public-release-review.md) (30 December 2026).

## Source shortlist

| Source | Coverage and timing | Access / use |
|---|---|---|
| [ENTSO-E Transparency Platform](https://transparencyplatform.zendesk.com/hc/en-us/articles/15696677194644-Request-Endpoint) | Broad European bidding zones, physical flows and day-ahead price series, variable historic coverage; actual physical flow averaged over interval, H+1 target | Free verified account + request REST API access + token. 400 requests/min per account; rate-limit handling required. CC BY only listed series and eligible providers, see below. |
| [Svenska kraftnät public data](https://data.svk.se/dataset/net_cross_border_physical_flows) | Swedish physical flows, quarter-hour history, published daily (not live) | Anonymous CKAN REST, CC BY 4.0 for listed dataset; [API guide](https://data.svk.se/blog/api_guide). |
| [Energinet ElectricityProdex5MinRealtime](https://www.energidataservice.dk/tso-electricity/ElectricityProdex5MinRealtime) | Denmark generation and exchange, preliminary five-minute measurements | Anonymous JSON API; verify per-dataset [terms](https://www.energidataservice.dk/terms-and-conditions), including price exclusions; CC BY 4.0 for this dataset. |
| [Fingrid open data](https://data.fingrid.fi/en/instructions) | Finland, including SE3↔FI measured flow ([89](https://data.fingrid.fi/en/datasets/89)), three-minute data | Free account + starter API key; 1 request per 2 s, 10,000/day. Dataset terms and sign verified separately. |
| [Rebase Grid API](https://www.rebase.energy/grid-api) | Aggregated Europe-wide series, time of knowledge and frequency; fast prototype | Anonymous access limited; conservative actual observed limit 20 time series/min/IP; free key may raise quota. Source licence still applies, not blanket redistribution. [SDK/docs](https://github.com/rebase-energy/rebase-grid-api), [map](https://grid.rebase.energy/). |
| [Statnett](https://driftsdata.statnett.no/restapi/) | Norway operational data candidates | JSON endpoints exist; rights and quota not yet verified. |
| [Fraunhofer Energy-Charts](https://www.energy-charts.info/api.html?c=DE&l=en) | European generation and flow candidate | Sample flow endpoint returned 503 during first check; coverage and rights pending. |
| [SCB](https://www.statistikdatabasen.scb.se/pxweb/sv/ssd/START__EN__EN0108__EN0108A/ElEO/) | Swedish monthly electricity by source/zones | Useful separate energy-transition chart, not instantaneous flow. |
| [Elpriset just nu](https://www.elprisetjustnu.se/elpris-api) | SE1–4 prices, history from 2022-11-01; hourly then quarter-hourly from 2025-10-01; tomorrow earliest around 13 local | Advertises free all-purpose access; uses ENTSO-E upstream, so public redisplay/export rights unresolved until independently cleared. |
| [Nord Pool](https://data.nordpoolgroup.com/auction/day-ahead/prices) | Official published wholesale auction prices | [Redistribution licensing](https://www.nordpoolgroup.com/en/services/power-market-data-services/faq/faq-premium-container/what-kind-of-redistribution-licences-do-you-have/) distinguishes display/restricted audience/public redistributable uses. Link to official source if rights not cleared. |
| [ECB data API](https://data.ecb.europa.eu/help/api/overview) | Euro reference rates per working day, such as `EXR/D.ISK.EUR.SP00.A`; GBP, TRY and ISK used for conversion; `EXR/D.SEK.EUR.SP00.A` stores SEK per EUR independently for future display conversions | Anonymous; [free reuse](https://www.ecb.europa.eu/services/using-our-site/disclaimer/html/index.en.html) with the source named, accurate reproduction and any modifications identified |
| [Elma](https://elma.is/is/market-data/day-ahead/) | Iceland, hourly day-ahead prices in ISK since 12 March 2025; tomorrow's once a day | No public API; data inside the page. [Terms](https://elma.is/is/terms-of-use/): storing for analysis is allowed, republishing is not, nor automated collection that affects the site. |
| [Landsnet](https://amper.landsnet.is/) | Iceland, live production from hydro, geothermal and oil | Candidate, not verified: its server refused every request from the cloud build environment on 31 December 2026 |
| [SMARD](https://www.smard.de/en/datennutzung) | German and neighbouring market data | Price-specific HEDWIG rights restrictions; not automatically covered by other open-data terms. |
| [EU Power Forecast API](https://eupowerprices.com/api/) | Optional model-based multi-day price forecast candidate | Approved users, redistribution restricted per [terms](https://www.eupowerprices.com/terms/). Not first release default. |

See the [physical coverage and rights follow-up](physical-coverage-rights-followup.md) for precise Iberian and French source limitations; no additional grants.

## Verified anonymous samples

- Svk [CKAN JSON sample](https://data.svk.se/api/3/action/datastore_search?resource_id=4aa94b88-9f42-4f0a-a6a8-8e47aadc782a&limit=1) returned HTTP 200; an example physical-flow record was observed. Daily publication delay means historical read-only source, not a real-time feed.
- Energinet [five-minute JSON](https://api.energidataservice.dk/dataset/ElectricityProdex5MinRealtime?limit=1) returned HTTP 200; preliminary DK1 production and exchange fields. [Official field mapping](https://www.energinet.dk/media/avpf1ekm/markedsdata-til-energi-data-service-ny-konverteret.pdf#page=3) maps DK2–SE4 exchange. Verify sign against a matched interval and whether Bornholm is already included before any aggregation.
- Rebase [example SE3–FI series](https://grid.rebase.energy/api/v1/entities/border:FI~SE-SE3/timeseries/exchange.physical_flow.physical_flow/values?provider=entsoe&start=2026-12-28T10%3A00%3A00Z&end=2026-12-28T12%3A00%3A00Z) returned HTTP 200: 15-minute observations with valid/knowledge times, some forward-filled (`a03_forward_fill`) and delayed ~one day. Do not equate time labels with real-time telemetry; retain annotations or exclude inferred values from measured views.

## Prices: public display is a release gate

[ENTSO-E legal terms](https://transparencyplatform.zendesk.com/hc/en-us/articles/40921911218961-Legal-Terms-and-Conditions) link an [allow-list of free reusable data](https://transparencyplatform.zendesk.com/hc/en-us/article_attachments/40921869379729), dated 18 October 2023. Physical flows (12.1.g) are included for eligible publishers; day-ahead prices (12.1.d) are not on the list. Other permitted data also has exceptions, notably Moldova, Turkey, IFA, Nemo Link. A free API token, a downstream website saying “free”, a chart or a public code repository does not clear rights. Confirm the specific source, series, coverage, attribution, retention, display and raw re-export rights. Default disabled unless approved. Made-up values must never be mixed with observed data.

- Apply a source/series-specific rights policy on backend ingestion/retention/output paths. Test that blocked data cannot leak through snapshot, charts, exports, logs or metadata.
- Show a wholesale day-ahead auction price for the delivery interval, with local time and currency; tomorrow when actually published is an auction result, not a forecast. Future not yet published is unavailable, not zero. Any future model forecast gets separate issue time and uncertainty.
- [ENTSO-E registration/token instructions](https://transparencyplatform.zendesk.com/hc/en-us/articles/12845911031188-How-to-get-security-token) require registration, verified account, email request for REST access, then token generation (up to three working days). [Rate limits](https://transparencyplatform.zendesk.com/hc/en-us/articles/12783148966036-API-Rate-Limit-Part-1).
- [ENTSO-E physical-flow definition](https://transparencyplatform.zendesk.com/hc/en-us/articles/16583889683476-Physical-Flows-12-1-G): interval average net MW, H+1 target, unlike live grid telemetry. Don't infer trades, power origins or transmission-line routes from it.

## Geometry

[Electricity Spot](https://electricity-spot.com/data#the-boundaries-and-why-they-exist) publishes [53 approximate WGS84 zones](https://electricity-spot.com/data/zones.geojson) under CC BY 4.0 with credit to Electricity Spot and Natural Earth. Direct GET verified HTTP 200, 113,650 bytes, SHA-256 `bd98072500ff0ddc1b50f0ee59842a8ff7d1b3e78a915c364af7b524a2a19896`; DK_2, SE_3, SE_4 MultiPolygon features. Approximate, generalized 8 km boundaries, not exact electrical infrastructure or historic coverage. The bundled file is modified: coasts and national borders come from Natural Earth 1:10m (see `frontend/src/dashboard/assets/NOTICE.md`). Geometry licence does not cover prices. Pin version/hash and preserve attribution and any modification notice. Validate topology and source-ID mapping before rendering. Use dated mappings or indicate unavailable historical boundary.

## Private live view (checked 2026-12-30)

See [private live view](private-live.md). Read-only calls from a cloud build
environment: Rebase Grid API, Svenska kraftnät, JAO, elprisetjustnu.se, SCB
(`statistikdatabasen.scb.se`, not `api.statistikdatabasen.scb.se`), eSett and
Energinet answered. Fingrid requires an API key. `api.energy-charts.info` reset
the connection and is not integrated.
