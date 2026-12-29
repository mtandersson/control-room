# Staged named-link integration (#69, #70, #71)

The first step is the typed named-link domain, V3 storage and optional descriptor
contract. The existing default demo and Nordic pilot catalogue remain unchanged;
no provider access, new grant, aggregate, or job is activated here.

## Future British pilot proposal

The disconnected NESO candidate describes individually named GB-end outturns,
not all exchange on a market border. Subject to exact independent licence and
source review, begin with a small named-link pilot for these mapped connections:

| Physical connection | Canonical endpoints | NESO positive import into GB converted to A→B |
|---|---|---|
| Nemo Link | BE, GB | unchanged |
| BritNed | GB, NL | reversed |
| North Sea Link | GB, NO2 | reversed |
| Viking Link | DK1, GB | unchanged |

Independently checked mapping references: [ACER CCR decision annex](https://www.acer.europa.eu/sites/default/files/documents/Individual%20Decisions_annex/Annex%2520III_ACER%2520Decision%2520on%2520Amendment%2520of%2520CCRs_1.pdf#page=4)
for Nemo/BritNed; [North Sea Link operator](https://www.northsealink.com/general-information)
and [its JAO market notice](https://www.jao.eu/news/notice-market-participants-regarding-nsl-dec-26-ii)
for NO2; [ENTSO-E HVDC Utilisation 2024](https://eepublicdownloads.entsoe.eu/clean-documents/SOC%20documents/Nordic/2024/HVDC_Utilisation_and_Availability_Statistics_2024.pdf#page=72)
for Viking DK1. These identify links/endpoints, not complete border net values.
Do not treat one link, any of the three GB–France/SEM connections, or another
source's observation as a whole border sum.

## Follow-up import (#70)

- Use one typed key per exact resource UUID, field, named connection,
  canonical endpoints, measurement end GB and 1800-second grid. Derive the
  fetch and Store grant from the **same** `series_scope`; no shadow grants.
  Keep 2026 archive and rolling daily products distinct, including their
  source credits and delays. Archive is reported and usually 21 days delayed;
  daily is preliminary and potentially revised, not a live/settlement guarantee.
- Independently review the NESO Open Data Licence and exact resource/column;
  retain required attribution “Supported by National Energy SO Open Data”,
  source URL, licence and normalization disclosure. Rights are default-denied;
  no public access via token or general source entitlement. Read grants must
  additionally cover retention, display and raw export. No derived totals.
- Separate bounded local London settlement-date one-off import, exact reviewed
  resource/field and Actual only; 46/48/50 elapsed half-hours across DST, not
  the Nordic UTC 24-hour limit. Enforce completed days before request, maximum
  51 projected rows, safe fixed HTTPS, streaming byte cap, finite timeouts,
  conservative account budget, rights before each metadata/schema/records
  request and before retention. Missing periods and explicit null differ;
  zero is measured zero. Keep local receipt time separate from unknown source
  publication/version. No day-completion/scheduled cursor movement on a
  partial response. Archive only exact reviewed 2026 resource; rolling scope
  and unresolved October 2026 data issue require verification before use.
- Test all of this with invented mock responses; only a separate authorized,
  bounded private real smoke may verify actual values/coverage. No scheduling
  or external publication in this stage.

## Follow-up historical view (#71)

- Only explicit authorised catalogues expose named-link descriptors. Validate
  typed geometry and product identity; the label must say named link and
  measurement end (GB-end outturn). Select a source **product**, not merely
  provider; daily/archive overlapping periods must never silently choose one
  or sum them. Draw independent named-link IDs, not pair-total IDs.
- Adapter-only geometry mapping: existing demo polygon IDs are `DK_1` and
  `NO_2`, whereas new canonical physical targets use `DK1` and `NO2`.
  Translate only geometry anchors when necessary; no change to legacy demo
  routes or canonical orientation. Use Europe map viewport and precise signed
  native 30-minute series/table. Keep historical time, quality, delayed range,
  credit and last-known separate from any current observation.
- Prove with invented parallel links, independent products, 46/48/50 intervals,
  signed reverse, explicit zero/null, missing and access denial; no provider
  network requests in browser tests. Retain the clear separation from the
  synthetic demo and prices.
