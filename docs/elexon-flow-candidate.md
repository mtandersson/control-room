# Elexon GB named-link FUELINST candidate (#62)

**Disconnected.** A pure bounded parser and typed query description, not a
running adapter. No live HTTP client, credentials, rights grants, scheduler,
observation importer, aggregate, or public route is added. All shipped
registries deny the proposed exact individual link keys.

## Primary-source contract (29 December 2026)

[Elexon Insights interconnector flows](https://bmrs.elexon.co.uk/interconnector-flows)
reports both directions from the NESO Generation by Fuel Type data updated every
five minutes. The [generation report](https://bmrs.elexon.co.uk/generation-by-fuel-type)
specifies operational metering for transmission-connected BM Units, fuel-type
aggregation, and average MW over five or thirty minutes. Its display of the
energy mix caps negative interconnector exports at zero; it explicitly directs
users to the interconnector report for both directions. The original signed
`FUELINST` dataset is the candidate, not the capped generation chart, the
half-hour `FUELHH` dataset, a downsampled summary, a transfer capacity, or a
commercial schedule. It is the same underlying NESO operational metering as
other national publications, not an independent reciprocal endpoint.

The [official developer portal](https://developer.data.elexon.co.uk/) identifies
production public no-key REST dataset endpoints that expose provider reports by
publication time, including superseded values for history. Its
[API documentation](https://bmrs.elexon.co.uk/api-documentation/endpoint)
names `FUELINST` as instantaneous outturn and separately identifies the
half-hour interconnector endpoint. The fixed API host and paths verified are:

```
https://data.elexon.co.uk/bmrs/api/v1/reference/interconnectors/all
https://data.elexon.co.uk/bmrs/api/v1/datasets/FUELINST
```

Anonymous reference response contained exactly ten known individual links,
with `interconnectorId`, `interconnectorName`, `interconnectorBiddingZone`:

| Code | Named connection | Provider neighbour |
|---|---|---|
| `INTELEC` | ElecLink | FRANCE |
| `INTFR` | IFA | FRANCE |
| `INTIFA2` | IFA2 | FRANCE |
| `INTNED` | BritNed | NETHERLANDS |
| `INTNEM` | Nemo Link | BELGIUM |
| `INTNSL` | North Sea Link | NORWAY2 |
| `INTVKL` | Viking Link | DENMARK1 |
| `INTEW` | East-West | IRELAND |
| `INTIRL` | Moyle | IRELAND (Northern Ireland) |
| `INTGRNL` | Greenlink | IRELAND |

The requested flow is signed positive toward GB, negative away from GB. A
bounded raw `FUELINST` publication-window request on the review date for
22:00–22:15 UTC returned 80 rows (20 fuel categories × four reports each),
including four non-null records for each of the ten exact link categories and
negative quantities in several link categories. A separately filtered request
for `fuelType=INTNEM`, publish 22:00–22:10 UTC, returned three records with only
that code. This confirmed endpoint-inclusive publication filters: a report at
22:00 carried delivery start 21:55 and a report at 22:10 carried delivery start
22:05. Publication time is not the delivery timestamp. No actual quantities,
raw provider responses, or credentials were retained.

The JSON envelope contained `data` only, with fields `dataset`, `publishTime`,
`startTime`, `settlementDate`, `settlementPeriod`, `fuelType`, and `generation`.
Observed `generation` values were signed integers in MW. The parser accepts
explicit null as missing, not an absent mandatory field or an inferred zero.
Source publication time, local first-seen knowledge time, and native five-minute
half-open UTC delivery intervals stay separate. Settlement date/period must
match elapsed half-hours from local London midnight, including summer offset
and both clock changes ([BSC settlement periods](https://www.elexon.co.uk/bsc/settlement/)).

Query exact one link with publication parameters `publishDateTimeFrom` and
`publishDateTimeTo`, `fuelType`, and `format=json`. Validate all returned
rows, crop the inclusive upper publication boundary, preserve successive
publications of the same delivery, and reject duplicate `(delivery,publish)`
identity, future/imprecise/unaligned times, wrong link or dataset and excessive
responses. No timing guarantee or complete delivery window is inferred from a
publication query. Candidate bounds a publication span to one hour, rejects a 256-row cap hit,
and caps decoded data at 2 MiB. Future authorized transport must ensure a
completed publication-time window before requests, capture a trusted local
receipt truncated to microseconds after the response, and enforce byte limit
while streaming, fixed HTTPS/no redirects, privacy-safe diagnostics, modest
rate/deadline limits and explicit rights gates. No default collector exists.

This candidate retains exact provider reference identity and **individual
links only**. Never treat each of the three French or three Irish/SEM link
measurements as a complete zone-pair flow. A future complete-boundary aggregate
must have a separate reviewed metric and all applicable permissions, same
native interval, all constituent link values known, no alternate overlapping
publishers, and loss/meter-location semantics disclosed.

## Rights remain disabled

The developer portal explicitly applies the BMRS Data Licence Terms and BMRS
API Terms of Use to the current Insights APIs. Elexon's
[open-data statement](https://www.elexon.co.uk/bsc/article/bsc-insight-the-insights-solution-puts-data-on-the-wholesale-market-at-your-fingertips/)
identifies Insights data as freely reusable except where the BSC Panel specifies
otherwise. The authoritative [BMRS licence appendix, 2019, page 5](https://www.elexon.co.uk/documents/groups/panel/2019-meetings/294-september/294-16-cost-of-access-to-data/#page=5)
allows copying, adaptation, and redistribution, with source attribution
including the data year (`Contains BMRS data © Elexon Limited copyright and database right [year]`),
licence link, no implied endorsement or misleading presentation, and exclusions
for unlicensed third-party rights. The legacy BMRS was replaced by Insights in
[May 2024](https://www.elexon.co.uk/bsc/article/legacy-balancing-mechanism-reporting-service-to-be-switched-off-today/).
The [current linked licence](https://www.elexon.co.uk/bsc/data/balancing-mechanism-reporting-agent/copyright-licence-bmrs-data/)
and [API terms](https://www.elexon.co.uk/bsc/data/balancing-mechanism-reporting-agent/copyright-licence-use-bmrs-api/)
returned HTTP 403 to direct review; the archived text and no-key access do not
by themselves establish an exact present grant. Verify full current texts,
exact FUELINST scope, underlying NESO rights, attribution and applicable access
limits independently before authorizing any continued retrieval, persistence or
public display/export. A future grant must distinguish each link, raw native
resolution, source identity, operation, audience and review/expiry. No access
attempt is made by the candidate, no key is needed or collected, and no market
or other BSC dataset is covered by this preliminary research.

Tests use independently invented fixtures only. The reported data are
informational, not for safety-critical or operational control.
