# Physical-flow coverage: Iberia and France follow-up

Research checked 29 December 2026. **No new acquisition, retention, display or
export grant.** This is a technical source and rights assessment for Europe
expansion (#11), not legal advice. Only primary documentation and metadata were
consulted; no observation-series API requests, records or new credentials were
obtained. No source is activated by this document.

## Spain: Red Eléctrica / REData and e·sios

- The [REData API](https://www.ree.es/en/datos/apidata) describes unauthenticated
  GET widget requests (`/{lang}/datos/{category}/{widget}`), JSON:API responses,
  date ranges, geography, aggregation and per-indicator update timestamps.
  The generic API documents hourly/day/month/year aggregation, but a generic
  parameter does not establish hourly availability for every widget.
- The specific [physical-exchange widget](https://www.ree.es/en/datos/exchanges/physical-exchanges?wpmobileexternal=true)
  distinguishes physical from programmed exchanges and lists France, Portugal,
  Andorra and Morocco separately. It presents daily/monthly/yearly border
  energy balances in **MWh** with export/import direction and separate
  definitive/provisional status. The [Spanish glossary](https://www.ree.es/es/glosario)
  defines international physical exchange as the movements across international
  interconnections, including loop flows, unlike scheduled transactions.
- This is evidence for delayed physical *energy* statistics, not an anonymous
  native MW feed suitable for the current-flow map. Do not equate MWh with MW;
  dividing energy by elapsed hours would be a derived interval-average power,
  not an instantaneous measurement. Do not infer native sub-day resolution,
  meter end, or completeness of a new source from the API schema alone.
- The [REData site's Spanish legal notice](https://www.ree.es/es/aviso-legal),
  §5.1, allows temporary private copies and informational noncommercial
  publication on one's website, with explicit Red Eléctrica credit, last
  update and preservation of meaning. It excludes third-party content and
  separately governed products/services; outside those exceptions, reuse and
  distribution need permission or a legal basis. It does **not clearly grant**
  our persistent observation archive and public machine-readable re-export or
  unrestricted commercial use. The [e·sios API and website terms](https://www.esios.ree.es/es/aviso-legal-y-politica-de-privacidad),
  §§6.1–6.2, independently require source/update/non-endorsement and explicitly
  prohibit commercial use. Do not transfer a permission between the two APIs.

**Hold.** Request written dataset-specific confirmation for persistent retention,
public browser/raw JSON display and export, commercial scope, attribution and
revision/last-update semantics, and documented native actual MW coverage. If a
separate energy-history product is later cleared, retain measured native MWh
with its interval and quality, not a fictional live MW value. An eligible
border-total MW series must establish its complete physical boundary, meter
orientation, sign convention, interval, actual-only status and publication
semantics before integration. No current endpoint/policy is registered.

## Portugal: REN Data Hub

The [documented REN API](https://datahub.ren.pt/en/api-instructions/) offers
JSON daily/monthly electricity balance, production and consumption evolution.
The [dashboard](https://datahub.ren.pt/en/) describes quarter-hourly provisional
values combining remote metering and estimates, with an import balance. The
published API instructions do not identify a separate, signed, measured ES–PT
physical interconnector series. National net balance is not automatically a
measured named interconnector or complete price-zone border series.

The [REN Data Hub Legal and General Terms](https://datahub.ren.pt/en/legal-and-general-terms/),
§§2, 3.2 and 4.1, reserve content rights, limit reproduction/reuse absent an
applicable legal basis or express authorization, and describe published data as
aggregated rather than operational detail. REN's [open-data launch announcement](https://www.ren.pt/en-gb/media/news/ren-launches-website-in-an-open-data-format-gathering-the-most-relevant-information-on-energy-in-portugal)
is not a dataset licence overriding these conditions. **Hold:** establish exact
series identity, measured vs estimated semantics and dataset-specific rights
before any API record probe or ingestion.

## France: do not substitute a commercial series

The [RTE éCO2mix real-time metadata](https://odre.opendatasoft.com/explore/dataset/eco2mix-national-tr/?flg=fr-fr)
identifies an Open Licence v2.0 (Etalab) dataset and a physical MW balance
(`ech_physiques`) covering all neighbouring interconnections together, positive
for import into France. The separate Spain and other neighbour fields are
**commercial** exchange balances. RTE's [historical commercial dataset](https://www.data.gouv.fr/datasets/imports-et-exports-commerciaux-2005-a-2025)
explicitly distinguishes contracted exchanges from physical exchange.
An open licence does not cure the semantic mismatch: neither national total
nor bilateral commercial balance can fill a France–Spain measured-flow hole.
A separate exact RTE actual border series would require its own rights review.
