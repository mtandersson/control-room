# Physical-flow parser scope

These adapters turn a bounded upstream JSON page into typed observations. They neither
grant rights nor fetch, persist or publish data. Keep provider acknowledgement and
applicable terms alongside any permitted output. All committed test inputs are invented.

## Svenska kraftnät: historical quarter-hours

Use the [physical flow dataset](https://data.svk.se/dataset/net_cross_border_physical_flows)
and the published CKAN resource. Select `start_time_utc,from_bidding_zone,to_bidding_zone,power,power_unit`
and keep resource identity. The quarter starts at the stated UTC time. Source zones
give the direction of the MW magnitude. The public dataset is updated daily, not live.
An absent row can mean either no flow or missing telemetry. Never fill gaps with zero.
A transport/import job should page deterministically, overlap its previous successful
window for corrections, and atomically save changes plus checkpoint; a parser cannot infer a revision
or a publication time from the delivery timestamp.

## Energinet: DK2–SE4 preliminary observations

Filter to DK2, requesting `Minutes5UTC,PriceArea,ExchangeSweden` only. The timestamp is
the UTC observation timestamp; the five-minute period starting then is its native display
bucket, **not** a claim that the value is a settlement mean. Positive ExchangeSweden is
an import to Denmark; negative is export. For the canonical DK2→SE4 pair, negate
the provider value. **Bornholm is already included** in the DK2 value. The provider
warns that these SCADA-based values can contain uncorrected errors.
[Official dataset metadata, including field descriptions](https://api.energidataservice.dk/meta/dataset/ElectricityProdex5MinRealtime)
and [usage terms](https://www.energidataservice.dk/terms-and-conditions).

### Independent direction check, 2026-12-29

For 2026-12-27 12:00–12:15 UTC, Svk reported SE4 to DK2. All three five-minute
Energinet DK2 readings indicated imports for the **same quarter**. The signed
Bornholm component pointed the other way and was not added. The same Svk query
showed a positive SE3 to SE4 flow. This is a direction check, not an assertion that
the two feeds are interchangeable or exactly equal. To reproduce:

1. In CKAN `datastore_search`, use the resource above and an equality filter
   `{"start_time_utc":"2026-12-27T12:00:00"}`. Inspect the explicit border columns.
2. On the Energinet dataset API, request `start=2026-12-27T13:00&end=2026-12-27T13:15`
   with filter `{"PriceArea":["DK2"]}`. Those query-window hours are Danish local time;
   verify the returned `Minutes5UTC` values before comparing.
3. Do not mix the daily-published quarters with SCADA buckets in a sum, or silently
   treat the historical quarter as currently live if the near-real-time source is down.

The initial Svk adapter accepts only the verified SE3–SE4 and SE4–DK2 pilot pairs.
Request each pair in both directions, combine the replies, then reconcile the whole
window before storage. Do not feed an unfiltered country-wide result to the pilot
parser. An unexpected zone or negative directional magnitude is rejected rather
than guessing the zone identity or reversing direction. Support for other pairs
requires reviewing their historical provider-to-zone mappings. Within one fetch
window duplicate equal observations collapse, but conflicting duplicates fail
closed; without ordered upstream revisions there is no defensible tie-break.

## Explicit one-window import (optional)

The normal executable still runs the synthetic web demo, with no background
upstream connections. To retrieve a completed historical window locally using
the same binary and the narrowly reviewed ingestion/retention grants:

```sh
umask 077
mkdir -p data
cargo run --locked -- import-flow svk-se3-se4 2026-12-27T12:00:00Z 2026-12-27T12:15:00Z data/control-room-sample.sqlite
cargo run --locked -- import-flow energinet-dk2-se4 2026-12-27T12:00:00Z 2026-12-27T12:15:00Z data/control-room-sample.sqlite
```

No keys required. Accepted sources: Svk SE3–SE4, Svk DK2–SE4 and Energinet DK2–SE4.
Use a database path under your control; do not commit it. The tool permits one
aligned UTC window, at most 24 hours, per invocation. A repeated request only
inserts genuine revisions. Missing periods are not filled. An empty, truncated,
failed, or unauthorized request cannot advance a checkpoint. Throughput is not
a license: this opt-in **does not** publish values, prices, or exports. A manual checkpoint means "this range was queried" and can include gaps; it cannot move
a scheduled cursor. Recurring jobs require a row for every expected native UTC interval
(including explicit nulls) before advancing. An omitted native period remains an unknown
gap for retry. Neither path commits a truncated provider response. Keep local databases
private; ingest/retain is not a licence to redistribute them.

Svk takes a list of UTC starts and both ends of a single verified border. Energinet
takes Danish local query bounds; on either occurrence of an ambiguous fall-back
hour the request widens to unambiguous civil times and discards all padding using
the returned UTC timestamps. Only the needed exchange series is requested.
