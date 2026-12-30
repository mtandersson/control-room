# Synthetic demo API

The deterministic demo is not live or historical market data. All generated
values are artificial. It uses a fixed reference delivery time
`2026-01-15T12:00:00Z` and 15-minute native periods. Prices cover 8–15 January 2026 UTC, physical flows cover 8 January through the
reference interval. Beyond each horizon values are marked missing.

| GET route | Response |
|---|---|
| /health/live and /health/ready | `{"status":"ok","mode":"demo"}` |
| /api/v1/sources | Array of source IDs, labels and status |
| /api/v1/zones | Array of zone IDs, labels, approximate longitude/latitude and `demo_price_available` |
| /api/v1/borders | Array of 102 illustrative IDs and canonical zone IDs A/B |
| /api/v1/snapshot?at=RFC3339 | `{mode,at,zones,borders}`; each zone includes a price reading, each border a flow reading |
| /api/v1/series?series_id=price:SE3&from=RFC3339&to=RFC3339 | `{mode,series_id,points}` for the intersecting native periods (maximum seven days) |

Readings include `value`, `unit`, `start`, `end`, `source` and
`quality`. Zero and negative values are valid. A missing value is JSON
`null`, quality `missing`; generated values use quality `synthetic`.
Price is EUR/MWh; physical flow is signed MW, positive from A to B.
Intervals are UTC half-open. The zone coordinates are illustrative
geographic anchors, not measurements or network infrastructure.

The synthetic endpoints intentionally have no `as_of` query or access to
provider ingestion, storage or historical boundary geometry. The separate
persisted API is rights-gated and can be mounted only through explicit operator
configuration of an existing local database; it must not be substituted by
synthetic values. The default executable mounts only demo routes. Unsupported
and malformed queries are rejected rather than silently interpreted. See
[persisted history](persisted-history.md), [architecture](architecture.md) and
[local basemap](local-basemap.md) for the optional paths. The default
dashboard probes only the same-origin capability endpoint; where authorized
capabilities are available, an explicit [historical observations view](historical-frontend.md)
may be selected. It never uses the synthetic series as historical provider
observations.

## European demonstration catalog

All 53 geometry IDs are selectable. The three existing pilot IDs (`SE3`, `SE4`,
`DK2`) retain their original canonical spellings; all other IDs follow the
pinned geometry source. The independently generated prices cover 50 areas.
`CY`, `IS`, and `MT` have no synthetic price because the [geometry source's
market registry](https://electricity-spot.com/data/zones.json) lists them as
`no-market` at the time of review; this is a demo coverage choice, not a
statement that trading is impossible or absent in those countries today.
All 53 `price:<id>` series are addressable; absent demo coverage is always null.
Other zones may have restricted or partial real-world market availability;
synthetic EUR/MWh numbers do not imply a functioning exchange, price source,
foreign-exchange conversion, data rights, or publication status.

The 102 illustrative links are **a selected set of documented neighboring
zone or area relationships**, not a comprehensive or current operational
network. They are drawn between approximate label anchors, never along real
routes or asset locations. Values and directions are independently fictional,
not load-flow calculations or actual capacity information; no conservation or
operability should be inferred. No protected price/flow data are used. The
selection intentionally omits planned interconnectors and unverified pairs.

Geographic anchors and names are based on the pinned [Electricity Spot / Natural
Earth geometry](https://electricity-spot.com/data#the-boundaries-and-why-they-exist)
(CC BY 4.0), retaining original pilot markers and using approximate interior
points for other zones. See `frontend/src/dashboard/assets/NOTICE.md`.
Relationship references (named pairs only; no capacity or infrastructure
information imported):

- [ENTSO-E 2023 CCR methodology proposal, Articles 3–6 and 8–11](https://eepublicdownloads.entsoe.eu/clean-documents/nc-tasks/231130_ALL%20TSOs_Determination_of_CCR_methodology.pdf): Nordic, Hansa, Central, Italy, south-west, Baltic and south-east zone pairs. Future France–SEM and conditional NO4–FI omitted.
- [ACER Decision 10/2025, rectified Annex I, Arts. 4–7](https://www.acer.europa.eu/sites/default/files/documents/Individual%20Decisions_annex/ACER-Decision-10-2025-Annex-I.pdf): additional Balkan and eastern European pairs. The operator acronyms map to their country/area labels; conditional Albania–North Macedonia omitted.
- [Swissgrid](https://www.swissgrid.ch/en/home/operation/grid-data/cross-border-load-flows.html): Swiss neighbor relationships; [NESO](https://www.neso.energy/news/interconnectors-role-transitioning-net-zero): selected GB neighbors; [Malta EWA](https://energywateragency.gov.mt/security-of-supply/): Malta–Sicily; [ENTSO-E annual report 2010](https://eepublicdownloads.entsoe.eu/clean-documents/pre2015/publications/entsoe/Annual_Report/110610_ENTSO-E_Annual_Report_2010.pdf#page=47): historic Bulgaria/Greece–Türkiye connections. These public references establish representative area relationships, not current live availability.

- [North Sea Link operator](https://www.northsealink.com/general-information),
  [JAO notice identifying NO2](https://www.jao.eu/news/notice-market-participants-regarding-nsl-dec-26-ii),
  and [ENTSO-E HVDC Utilisation 2024, Viking DK1 (p. 72)](https://eepublicdownloads.entsoe.eu/clean-documents/SOC%20documents/Nordic/2024/HVDC_Utilisation_and_Availability_Statistics_2024.pdf#page=72):
  GB–NO2 and DK1–GB. The synthetic geometry uses `GB-NO_2` and `DK_1-GB`
  and appends them after the prior 100 pairs so the deterministic examples
  remain stable. These are illustrative area relationships only, not named-link
  provider data, line routes, actual capacities or aggregated measurements. See
  [the independently checked named-link mapping](named-link-integration.md).
