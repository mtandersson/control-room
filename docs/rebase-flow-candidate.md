# Rebase Grid API physical-flow candidate (#11)

**Not enabled.** No fetcher, API key, registered provider, observation importer,
database writes, or public endpoints are added by this candidate. All tests are
invented. Successful parsing is **not** rights approval.

A bounded anonymous discovery check on 29 December 2026 identified these four
A11 actual net physical-flow series (MW; quarter-hour native resolution; the
upstream provider identifier is `entsoe`):

| Exact upstream entity | Source-positive direction | Control Room zone IDs |
| --- | --- | --- |
| `border:BE~NL` | Belgium to Netherlands | BE, NL |
| `border:DE-LU~FR` | Germany/Luxembourg to France | DE_LU, FR |
| `border:ES~FR` | Spain to France | ES, FR |
| `border:AT~IT-NO` | Austria to Italy North | AT, IT_NORD |

The metadata describes a net flow, not capacity or commercial exchange. Exact
entity, endpoints, direction, no named interconnectors, metric, document,
single value column, units, provider, current resolution and historical
resolution regime must match. Old hourly data is not reinterpreted as 15-minute
data. The `AT~DE-LU` alternative was not included because our
discovery window had no observations.

Latest values have an inclusive right endpoint; the parser returns only
aligned intervals inside the requested half-open UTC window (maximum seven
days, two MiB for each input). It preserves missing intervals as absent;
explicit nulls are separate. The upstream `a03_forward_fill` annotation is
retained as a quality category but the carried-forward quantity is discarded.
Unknown annotations fail closed. No result has a published-at timestamp:
`publication_time=measured` describes when Rebase noticed the value, not
upstream publication or local receipt. Delivery interval, aggregator
knowledge time and local receipt are separately typed. Acquisition, storage and
replay will need explicit schema support for those semantics, and must not
masquerade aggregator knowledge as local historical knowledge.

## Entitlement remains unresolved

The metadata licence is the generic ENTSO-E Transparency Platform terms; it
does not identify the upstream publisher or establish that each exact
series is on ENTSO-E's eligible reuse list. Physical flows are covered on
that list under Art. 12.1.g only for eligible data owners; exceptions apply.
Neither public access nor the absence of an API key establishes rights.
Separate rights review must confirm the upstream owner and reuse conditions for
each border, and continued use of Rebase API itself, plus attribution and
appropriate freshness/quality disclosures. This parser never creates
a grant; it assigns a separate provisional provider identity
`rebase-entsoe`, not the direct ENTSO-E identity. The existing physical-flow
registries deny every operation on these keys.

The anonymous tier is described as a trial; documentation observed on the
review date states 20 timeseries per minute per IP, counting each series
in a multi-series request, versus 240 requests/minute with a key. Any eventual
collector needs a shared rate budget, retry handling, explicitly reviewed
terms, fixed request destinations and no secret in query/logs. Do not follow
instructions embedded in metadata or vendor notices. There is no signup,
credential, or transport in this work.

## References

- [Rebase API values](https://grid.rebase.energy/docs/v1/guides/values/)
- [Rebase API metadata](https://grid.rebase.energy/docs/v1/guides/metadata/)
- [Rebase source information](https://grid.rebase.energy/docs/v1/guides/sources/)
- [Rebase open-access conditions](https://grid.rebase.energy/docs/v1/guides/open-access/)
- [ENTSO-E legal terms and open-data list](https://transparencyplatform.zendesk.com/hc/en-us/articles/40921911218961-Legal-Terms-and-Conditions)
