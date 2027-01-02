# Public display: rights per source

Terms re-read 30 December 2026 for every source the private live view uses
([#131](https://github.com/mtandersson/control-room/issues/131),
[#130](https://github.com/mtandersson/control-room/issues/130)). This is a
technical reading of published terms, not legal advice. The live view stays
private and its grants stay restricted to the local owner.

## Result

**Private use:** this is the 30 December review, not a current clearance for
every source or access method. See the [1 January source-specific eligibility
decisions](provider-rights.md#source-specific-eligibility-reviewed-1-january-2027):
three pending direct/conversion routes are disabled; existing mediated private
API use is retained only within its documented scope. The app is not going to be
published with real values (decided 30 December 2026); public display has not
been authorized.

**Public display:** measured flows can be shown publicly almost everywhere, with credit. Day-ahead
prices cannot, for any zone, on the evidence found. ENTSO-E's consumption and
production series cannot either: they are missing from its free re-use list.
JAO's capacity needs a written answer first.

The map is coloured by price, so a public version needs another colour basis
as well as hidden price panels.

## Per series

**Yes**: published terms allow public display with the credit given below.
**No**: no permission found, or the terms forbid it. **Ask**: the terms are
unclear or conflict; treat as No until answered in writing.

| Series in the live view | Source | Public | Why |
| --- | --- | --- | --- |
| Day-ahead price, Europe and SE1–SE4 | ENTSO-E, direct or via Rebase | No | Article 12.1.d is not on the [free re-use list][list] |
| Day-ahead price, SE1–SE4 fallback | elprisetjustnu.se | No | The [site][elpris] allows any use, but says it takes the prices from ENTSO-E; it shows no right to pass them on |
| Day-ahead price, GB | NESO (Nord Pool N2EX) | Ask | The [dataset][n2ex] is tagged with NESO's open licence, but that [licence][neso] leaves out third-party rights NESO cannot license, and the prices are Nord Pool's |
| Market index price, GB | Elexon `APXMIDP` | Ask | The [BMRS licence][bmrs] leaves out third-party rights in the same way, and the index comes from a power exchange |
| GBP and TRY to EUR rates; SEK per EUR reference rate | ECB | Yes | [Free use][ecb] with source; say that the price was converted if applicable. SEK is kept as ECB's native quote. |
| Physical flow, Europe | ENTSO-E, direct or via Rebase | Yes, with exceptions | Article 12.1.g is on the list (CC BY 4.0). Not covered: data from Moldova and Türkiye, and from the IFA and Nemo Link interconnectors |
| Physical flow, Sweden | Svenska kraftnät | Yes | [CC BY 4.0][svk]; not for operational or time-critical use |
| Physical flow, FI–SE1 and FI–SE3 | Fingrid 60, 61 | Yes | [CC BY 4.0][fingrid] |
| Physical flow, DK1–SE3 and DK2–SE4 | Energinet | Yes | [CC BY 4.0][energinet]; the excluded datasets are prices |
| Physical flow and generation, GB | Elexon `FUELINST` | Yes | [BMRS licence][bmrs] |
| Day-ahead NTC | ENTSO-E, direct or via Rebase | Yes, with exceptions | Article 11.1.a is on the list, with the same exceptions as flows |
| Maximum exchange, Nordic | JAO, direct or via Rebase | Ask | Two statements conflict, see [JAO](#jao) |
| Maximum exchange, Core | JAO via Rebase | No | JAO's [general terms][jao] forbid making it available to others without written consent |
| Consumption (total load) | ENTSO-E via Rebase | No | Article 6.1.a is not on the list; only the load forecasts (6.1.b–e) are |
| Spot value (price × consumption) | Derived | No | Neither input is cleared |
| Generation per type | ENTSO-E via Rebase | No | Article 16.1 is not on the list |
| Settled consumption and production | eSett, direct or via Rebase, also per month | Yes | CC0, stated on [eSett's open data site][esett] |
| Monthly consumption | SCB, table TAB78 | Yes | [CC0][scb]. The table names the Swedish Energy Administration as its source, and SCB asks that this be stated |
| Frequency, Nordic | Svenska kraftnät via Rebase | Ask | Rebase lists CC BY 4.0, but frequency is not among the datasets in [Svenska kraftnät's catalogue][svkcat], which is what that licence covers |
| Frequency, continental | MAVIR via Rebase | No | MAVIR's [site terms][mavir] let news and information be quoted for information, but forbid publishing other content without permission. They do not mention data |
| Day-ahead price, Ukraine | ENTSO-E | No | As for other ENTSO-E prices |
| Day-ahead price, Moldova | OPEM | No | OPEM's [terms][opem] allow non-commercial, internal use with source, and forbid modifying or republishing without written consent |
| Day-ahead price, Türkiye | EPİAŞ | No | Shown to registered accounts only, and no terms of use for the data were found on its sites |
| UAH to EUR rate | National Bank of Ukraine | Ask | [Use with source][nbu], but changes need its approval; it is not clear whether a converted price is one |
| MDL to EUR rate | National Bank of Moldova | Yes | [CC BY 4.0][bnm]; say that the price was converted |
| Transfer capacity, LT–LV and LT–PL | Litgrid via Rebase | Yes | [CC BY 4.0][litgrid] |
| Monthly production, countries | Eurostat | Yes | [Free re-use][eurostat] with source |
| Frequency, GB | Elexon via Rebase | Yes | [BMRS licence][bmrs] |
| Frequency, Ireland | EirGrid via Rebase | Yes | [EirGrid open data licence][eirgrid] |

Rebase adds no permission of its own. Its [source list][rebase] says the data
stays under each publisher's terms and asks those who republish to follow them.

### ENTSO-E

The list is dated 18 October 2023. The [terms][terms] (section 3.1) make the user
responsible for checking it before each re-use, so check it again at release.
A token gives access, not a right to publish. For anything not on the list the
terms require agreement from the primary owner of the data where display could
prejudice their rights.

For borders with GB, Elexon is the main flow source and is not affected by the
IFA and Nemo Link exception. The ENTSO-E fallback for FR–GB and BE–GB, and NTC
on the same borders, should be off in a public version. So should BG–TR, GR–TR,
MD–RO and MD–UA, because the list does not say how a border shared with an
excluded country is treated.

### JAO

- Nordic RCC [answered a research team on 15 September 2026][rcc] that all
  Nordic flow-based data in the JAO Publication Tool is public and that it can be
  used and redistributed "freely without any permissions".
- JAO's own [general terms][jao] cover every website and API it runs. Clause 4
  forbids making content "available to any third party", even for free, without
  JAO's written consent. Internal, educational and research use is allowed.

The Nordic answer comes from the body behind the data, but not from JAO. Ask JAO
to confirm it, at `contact@jao.eu`.

The same clause prohibits "scraping, or the use of bots to collect the Content".
Private use for one's own information is otherwise allowed, but whether calling
the Publication Tool's API automatically is covered should be part of the question.

## Credit to show

A public page must show the credit for each source in use, link its licence and
say what was changed (summed, netted, sign reversed, converted). The `Credit`
texts in `src/rights/private_live.rs` are a good base. To change first:

- ENTSO-E's list applies CC BY 4.0 to flows and NTC, so their credit should link
  that licence and drop "not licensed for republication".
- Nordic frequency: remove CC BY 4.0 unless the licence is confirmed.

## What a public version can use instead

| Not cleared | Option |
| --- | --- |
| Day-ahead prices | Hide them and link to [Nord Pool's public price page](https://data.nordpoolgroup.com/auction/day-ahead/prices). Showing them needs a licence; [Nord Pool sells one][nordpool] for public websites. OMIE (Spain, Portugal) and the German SMARD data expected in 2027 remain candidates, see [the price decision](price-source-decision.md) |
| Consumption | eSett for the Nordic zones, days behind; SCB per month for Sweden |
| Generation per type | eSett for the zones it covers; Elexon for GB; hidden elsewhere |
| JAO capacity | ENTSO-E NTC where it exists, otherwise no percentage on the arrow |
| Continental and Nordic frequency | Hide |

## Access control

The live routes have no application authentication. The loopback Host and
same-origin browser checks are not peer identity. Remote self-hosting requires
an independently protected owner-only boundary, such as the tested [reference
TLS proxy](private-access.md). Before a public release:

1. Give the public version its own registry with `Public` grants for the Yes rows
   only. Do not widen the private grants. A series without a grant should never
   be fetched, stored or named in a public answer.
2. Run it as a separate process with its own database file, so that private values
   cannot be served from a shared one.
3. Fetch everything on a schedule. The map already is, but opening a zone or
   History starts reads from the sources. They are spaced and shared between visitors, but a public page
   should not let visitors decide when they happen.
4. Limit requests per address in the reverse proxy in front of the server.

There is no public real-data mode; code and image distribution are distinct
from publishing live values.

## Third-party notices

| Part | Status |
| --- | --- |
| Libraries in the executable and web bundle | The image build collects their licences, fails if one is missing and serves them at `/third-party-licenses.txt`. An executable built outside the image does not have the file |
| Zone boundaries | CC BY 4.0, Electricity Spot and Natural Earth. Credited on the map and in the [notice](../frontend/src/dashboard/assets/NOTICE.md), which is part of the served file |
| Optional basemap | OpenStreetMap data under ODbL. Not part of the image; the map shows the credit when it is used. The online variant (OpenFreeMap) also sends each visitor's IP address and map position to OpenFreeMap, see [local basemap](local-basemap.md) |
| Debian packages in the image | Copyright files verified in the prior public and local candidate images. [Debian distributor guidance](https://www.debian.org/CD/vendors/legal) requires providing matching corresponding source for GPL binary redistribution; implementing/verifying exact source availability, including the public cache's distributed intermediate components, remains #387. Notices alone do not close this obligation. |

## When the reviews expire

After its date a review counts as expired and its sources show as unavailable.

The register, `src/rights/private_live.rs`, was renewed on 30 December 2026 and
expires on **30 December 2027**, 00:00 UTC.

A year is a choice made here, not a date set by any source. Terms can change
before then. To renew, read the terms linked on this page again, update it, and
move `REVIEWED_AT` and `REVIEW_EXPIRES_AT` in that file.

Four sources rest on narrower ground than the others in private use:

- **OPEM** allows non-commercial use, and downloads for a company's internal use.
  It forbids modifying the data without written consent. Whether converting
  counts as modifying is not clear; the EUR conversion and resulting price
  are withheld under the newer source-specific review.
- **JAO** allows internal use but prohibits bots. For the Nordic data, Nordic RCC
  answered yes to a research team that asked about downloading it through the API
  at a modest rate. The Core data is read from Rebase, not from JAO.
- **EPİAŞ** offers its data to registered accounts through a documented API. No
  terms of use for the data were found; the text accepted at registration was
  not available for this review.
- **MAVIR**'s terms let news and information be used within the law. Other content
  may not be reproduced or published without permission. Data and private use are
  not mentioned.

The current reviewed registry still uses a common review expiry. Eligibility
is checked per provider, series and scope; an expired or denied grant must not
empty independently authorized stored history or fallback routes. See the
[source-specific eligibility policy](provider-rights.md) for what may be kept
and used, including the outstanding retention conditions.

[list]: https://transparencyplatform.zendesk.com/hc/en-us/article_attachments/40921869379729
[terms]: https://transparencyplatform.zendesk.com/hc/en-us/article_attachments/40921869376401
[elpris]: https://www.elprisetjustnu.se/elpris-api
[n2ex]: https://www.neso.energy/data-portal/day-ahead-power-exchange-prices-nordpool
[neso]: https://www.neso.energy/data-portal/ngeso-open-licence
[bmrs]: https://www.elexon.co.uk/bsc/data/balancing-mechanism-reporting-agent/copyright-licence-bmrs-data/
[ecb]: https://www.ecb.europa.eu/services/disclaimer/html/index.en.html
[svk]: https://data.svk.se/about
[svkcat]: https://data.svk.se/dataset
[fingrid]: https://data.fingrid.fi/en/about
[energinet]: https://www.energidataservice.dk/terms-and-conditions
[jao]: https://www.jao.eu/terms-conditions
[rcc]: https://nordic-rcc.net/flow-based/qa-post-go-live/
[esett]: https://opendata.esett.com/
[scb]: https://www.scb.se/en/services/open-data-api/
[eirgrid]: https://www.smartgriddashboard.com/all/open-data-license/
[rebase]: https://grid.rebase.energy/docs/v1/guides/sources/
[mavir]: https://www.mavir.hu/web/mavir/impresszum
[opem]: https://opem.md/tranzactionare-produse/6
[nbu]: https://bank.gov.ua/en/useterms
[bnm]: https://www.bnm.md/en/content/terms-and-conditions-use-data-and-statistics-published-website-national-bank-moldova
[litgrid]: https://www.litgrid.eu/en/open-data
[eurostat]: https://ec.europa.eu/eurostat/web/main/help/copyright-notice
[nordpool]: https://www.nordpoolgroup.com/en/services/power-market-data-services/faq/faq-premium-container/what-kind-of-redistribution-licences-do-you-have/


## 1 January 2027: release-gate spot check

The full 30 December per-series review and exact dated registry remain the
basis, not a new licence grant. Public-data publication remains unsupported.
Re-read the official OPEM terms, EPİAŞ API documentation, JAO general terms and
Nordic RCC answer at this check. The MAVIR page and Rebase source-list page could
not be re-confirmed at this pass, so do not mark those terms newly verified.
The static [Sources catalogue](provider-rights.md) is not evidence that an
adapter is currently enabled or that every private operation is cleared.

| Exact disputed path | Evidence and limitation to resolve |
| --- | --- |
| Direct JAO Nordic capacity | General terms restrict automated collection; Nordic RCC's answer expressly addresses conservative API research access. It does not settle every JAO automated production use. Obtain appropriate written clarification before relying on direct automation or disable that path; assess the Rebase Nordic/Core path separately, never treat aggregation as extra rights. |
| OPEM Moldova day-ahead price | Terms restrict modification and public dissemination. Attributed, internal noncommercial data is the starting position, not a clearance for transformed/derived EUR prices. Clarify conversion/derivative use or hide unsupported results. |
| EPİAŞ direct price and Rebase generation/load | API docs and possession of a credential establish technical access, not all legal permissions. Review applicable account/data terms and Rebase's publisher-specific evidence before eligible opt-in; do not infer direct entitlement from aggregator access. |
| MAVIR frequency via Rebase | Prior review noted data/private re-use is unclear. Spot check could not re-read the terms; keep that uncertainty explicit and choose lawful permission or unsupported measurement. |

The source-specific enforcement tracked in #388 is implemented: direct Nordic
JAO maximum exchange, direct EPİAŞ day-ahead price and converted OPEM day-ahead
price are pending and excluded from collection and application output. Other
reviewed grants remain independent, including the Rebase-mediated JAO route.
Existing mediated EPİAŞ production/load and MAVIR frequency are retained
conditionally for owner-only use. See the exact [eligibility decisions and
outstanding operator acceptance](provider-rights.md#operator-acceptance-before-10-388--380)
for what is known and what still requires account/upstream verification (#405).
This implementation is not a legal clearance for continued retention or
external redistribution. #387 separately tracks corresponding-source
availability for distributed software artifacts. No provider data requests
were made for this spot check.

### Distributable image evidence (not a legal opinion)

The local candidate built from the public 3f5f9b1 source archive (application
0.9.0, runtime Debian 12) was inspected with a **network-disabled, read-only**
container: 91 binary packages / 65 unique source versions, their copyright files,
third-party compiled/bundled software notices and the project licence were present;
UID/GID non-root and image `/data` empty. The known provider credential environment
names are absent from image config. The earlier public v0.8.0 image produced the
same package counts. This check is not a comprehensive secret scanner; the build
context and #372 cache trust checks remain separate. Use the actual image ID and
Git revision in the review, not a moving tag.

The [Debian Security Tracker](https://security-tracker.debian.org/tracker) public
JSON dated 1 January 2027 was compared by exact Debian **source** package version
using `dpkg --compare-versions` in both inspected images. The review produced
151 open/undetermined source-level entries for triage: 41 marked unimportant,
1 low, 108 open without urgency assigned and 1 undetermined without urgency
assigned. No tracked resolved entry had a fixed version newer than the installed
source versions in that snapshot. These are not 151 demonstrated exploitable
runtime vulnerabilities, nor a zero-risk certification; review applicability,
Debian's no-DSA/limited support decisions, and actual security updates again for
the final release. Rust/JS lockfile advisory findings/remediation are #386.

Repeat the inventory for the exact approved final distribution image; acquire
the public Debian tracker JSON separately and record retrieval time. The review
script does not download data or run the application:

```sh
curl -fsS https://security-tracker.debian.org/tracker/data/json -o debian-tracker.json
bash scripts/review-distribution-image.sh control-room:ci review-output debian-tracker.json
```

This produces binary/source-version TSV manifests, image/revision metadata,
notice/OS digest information and exact-version Debian security review for triage.
It is not a source offer. For GPL-covered binary distribution, use exact
corresponding source (including applicable packaging patches/build instructions),
not just the latest upstream files or a generic Debian link. The practical
path in #387 is an integrity-verified manifest and durable matching source
availability for each redistributed artifact, including public intermediate
build-cache components where applicable. [Debian Sources](https://sources.debian.org/doc/overview/)
and [Debian archives](https://www.debian.org/doc/manuals/debian-faq/ftparchives)
help identify the source version (which may differ from the binary version); the
release process must verify access and applicable retention requirements. Do not
claim this obligation has been completed until that path is verified. Code
and image distribution never confer permission to distribute private live data.
