# Elia direct border-flow candidate (#43)

**Disconnected.** The adapter exposes a typed parser and fixed request/transport
boundary, tested with a mock only. No live HTTP client, import command, grants,
scheduler, database writes, browser routes, or credentials are registered.
Existing registries deny both acquisition and retention.

## Verified source contract (29 December 2026)

The Belgian TSO publishes two datasets with quarter-hour delivery intervals:

| Dataset | UID | Cadence | Quality |
| --- | --- | --- | --- |
| [ods160](https://opendata.elia.be/explore/dataset/ods160/) | da_wyz77x | 15 minutes | Preliminary operational measurement |
| [ods026](https://opendata.elia.be/explore/dataset/ods026/) | da_60qx1g | Daily archive updates | Reported historical value |

The near-real-time source is provisional: apparently nonzero flow can occur
while a connection is unavailable, and validated meter values replace it
subsequently. Source-positive is BE to the neighbour; negative is the reverse.
We use two independently scoped borders, BE–FR and BE–NL; these correspond to
the French and Dutch bidding zones. Other countries are deliberately rejected.
The raw German and Luxembourg control areas must not be re-labelled as the
combined DE_LU bidding zone without separate review. Great Britain is a
candidate for a later expansion; the live and archive labels differ and
the boundary identity must be confirmed before allowing it.

The official Explore v2.1 API metadata was accessible without authentication.
Both datasets declare the same Elia licence and attribution (below).
The metadata defines the four fields selected by the request; `datetime`
is an offset-bearing time at the beginning of the interval, `resolutioncode`
is PT15M, `controlarea` is exactly France or Netherlands, and
`physicalflowatborder` is signed MW or an explicit null.

The fixed endpoint is:

```
https://opendata.elia.be/api/explore/v2.1/catalog/datasets/{dataset}/records
```

where `dataset` is one of the two enum cases. Select only the above four
fields. A native half-open [start,end) UTC query filters the exact area and
date-time bounds, requests ascending time, selects UTC timezone and uses a
sentinel of expected native intervals + 1 (maximum 97 in a day). A small
anonymous read on the review date verified four numeric PT15M rows for both
areas in one hour of each dataset. A half-open bounded date-time query with
this projection and sentinel was also verified. No sample observations were
retained.

The near-real-time endpoint exposes a changing rolling window; the one-day
parser bound is not a promise of source retention. Before scheduling, measure
actual coverage and delay; unrecoverable omissions must leave an explicit gap.
The archive is a different source series, not an automatic substitute.

The parser checks metadata identity (including dataset UID), declared license,
publisher attribution, field types, MW/sign semantics and cadence before
requesting values. A full window requires exactly one row for every aligned
interval; out-of-window, duplicate, truncated or wrong-area rows fail the
whole batch. Nulls remain missing; zeros remain numeric. UTC normalization
does not invent local clock offset. Values use signed thousandths of MW, and
measurements from archive and near-real-time keep different series identities
so neither may silently replace the other. Receipt recorded locally is not
publication time; native measurement time is represented by the interval.
No historical as-of accuracy beyond actual local receipt is implied.

## Rights and transport

Elia's [licence page](https://opendata.elia.be/pages/licence/) explicitly
applies CC BY 4.0, governed by Belgian law. Both datasets' metadata named
this licence and `Elia Transmission Belgium SA` as attribution. Dataset
licence therefore supports reuse with attribution, licence link and change
notice; this is not an omnibus grant for third-party or unrelated series.
See [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).

The operator's [API documentation](https://support.epic-portal.io/hc/en-us/articles/9995491812753-How-can-I-use-the-API)
recommends Explore v2 for portal data and [its public-access
description](https://support.epic-portal.io/hc/en-us/articles/8467318637073-What-is-the-Open-Data-Portal)
describes free access with API queries. The general portal terms link
(`https://opendata.elia.be/terms/terms-and-conditions/`) returned HTTP 403
during review, separate from the accessible dataset-specific licence.
Confirm any additional general access conditions before sustained automated
retrieval; no live client or permission activation is part of this PR.
No signup, acceptance checkbox, or key was used.

The API exposed rate-limit headers, but shared versus individual scope is
unverified. Do not rely on a very large reported quota. As a starting point,
future scheduling should make only one bounded request per native interval
and source, use deadlines, no redirects, stream under the two-MiB cap,
retry with bounded backoff/Retry-After for 429 or transient failures, and
avoid aggressive historical backfill. Metadata may be cached only within a
bounded reviewed policy window and source licence changes must stop the
collector. No generic URL or raw source diagnostic should be surfaced.
Future commits must implement reviewed exact per-series rights, current-time
storage/HTTP gates, provenance, source credit and clear informational-only
quality and age labels; keep runtime default demo.
