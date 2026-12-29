# Synthetic demo API

The deterministic demo is not live or historical market data. All generated
values are artificial. It uses a fixed reference delivery time
`2026-01-15T12:00:00Z` and 15-minute native periods. Prices cover
14–15 January 2026 UTC, physical flows cover 14 January through the
reference interval. Beyond each horizon values are marked missing.

| GET route | Response |
|---|---|
| /health/live and /health/ready | `{"status":"ok","mode":"demo"}` |
| /api/v1/sources | Array of source IDs, labels and status |
| /api/v1/zones | Array of zone IDs, labels, longitude and latitude |
| /api/v1/borders | Array of IDs and canonical zone IDs A/B |
| /api/v1/snapshot?at=RFC3339 | `{mode,at,zones,borders}`; each zone includes a price reading, each border a flow reading |
| /api/v1/series?series_id=price:SE3&from=RFC3339&to=RFC3339 | `{mode,series_id,points}` for the intersecting native periods (maximum seven days) |

Readings include `value`, `unit`, `start`, `end`, `source` and
`quality`. Zero and negative values are valid. A missing value is JSON
`null`, quality `missing`; generated values use quality `synthetic`.
Price is EUR/MWh; physical flow is signed MW, positive from A to B.
Intervals are UTC half-open. The zone coordinates are illustrative
geographic anchors, not measurements or network infrastructure.

The foundation intentionally has no `as_of` query, provider ingestion,
persistence, or historical boundary geometry. Unsupported and malformed
queries are rejected rather than silently interpreted. The future public
API can extend this demo contract without treating synthetic readings
as market data.
