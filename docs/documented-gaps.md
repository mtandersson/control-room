# Documentary omissions and cursor integrity (#33)

A provider's missing native period is not zero. Neither a transport error,
a timeout, a truncated response, an exhausted retry budget nor a repeated
ordinary empty page constitutes evidence that the period may be skipped.
The scheduled cursor remains unchanged for unknown gaps.

One reviewed, narrowly scoped exception is documented by the primary
[Energinet dataset metadata](https://api.energidataservice.dk/meta/dataset/ElectricityProdex5MinRealtime)
for *Electricity Production and Exchange 5 min Realtime*. Reviewed on
29 December 2026: it explicitly attributes missing values in the UTC
hour 25 October 2026 00:00–01:00 to the daylight-saving transition and
states that the values won't be added. In the initially supported
ExchangeSweden DK2–SE4 physical-flow series this covers exactly twelve
five-minute native intervals. The versioned policy ID is
energinet-dst-2026-10-25-utc-v1.

## Design contract

- Only recognize an omitted period after a successful, authorized, bounded and
  schema-validated response for the matching exact series; an omitted interval
  must match the reviewed UTC boundary and native duration. A complete window
  can contain both reported observations and these explicitly documented
  omissions. Unknown missing periods in the same window prevent success.
- Keep documented omissions as separate durable dispositions (not a fabricated
  Observation, reported null, zero, or estimated power). Store the notice ID,
  evidence URL, review date and local recording time alongside each exact series
  and native interval; commit dispositions, actual observations and successful
  scheduled checkpoint in one transaction. Replays are idempotent.
- A later actual reading takes precedence over a prior documented omission.
  Preserve the disposition as audit evidence; do not overwrite an existing
  observed row because a later fetch omits it.
- Read-side public history must check current ingest/retention/public-read
  policy as appropriate, and identify a documented gap distinctly from either
  unknown coverage or provider-reported null. It must not count documented
  absence as measured power coverage. Historical as-of queries may only expose
  the disposition after its recorded knowledge time.
- Do not provide a public endpoint accepting arbitrary interval waivers; additions
  to the narrow reviewed registry require independent evidence and code review.
  A genuine gap outside the registry remains actionable rather than silently
  skipped. The supervisor uses bounded retries and stops on a prolonged stalled
  cursor; broader historical gap-resolution tooling remains distinct.

The prototype implements the typed policy, v2 durable disposition table,
atomic scheduled write boundary and distinct persisted history status. Existing
measured coverage counts remain based on observations alone. The fixture tests
use invented rows and do not fetch historical source data. Integration depends
on the audited scheduled checkpoint and safe schema validation changes.
