# Public display: rights per source

Terms re-read 30 December 2026 for every source the private live view uses
([#131](https://github.com/mtandersson/control-room/issues/131),
[#130](https://github.com/mtandersson/control-room/issues/130)). This is a
technical reading of published terms, not legal advice. The live view stays
private and its grants stay restricted to the local owner.

## Result

**Private use:** no terms were found that clearly rule out the use the live view
makes of any source, by one person for their own information. OPEM, JAO, EPİAŞ and MAVIR
are less certain than the rest, see [the end](#when-the-reviews-expire). The app is not going to be
published (decided 30 December 2026); the rest of this page matters only if that
changes.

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
| GBP and TRY to EUR rates | ECB | Yes | [Free use][ecb] with source; say that the price was converted |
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

The live routes have no authentication. Those that return data answer only requests addressed to
`localhost`, `127.0.0.1` or `::1`, which limits exposure but does not identify
anyone. Before a public release:

1. Give the public version its own registry with `Public` grants for the Yes rows
   only. Do not widen the private grants. A series without a grant should never
   be fetched, stored or named in a public answer.
2. Run it as a separate process with its own cache file, so that private values
   cannot be served from a shared cache.
3. Fetch on a schedule. Today, opening the page or a zone starts the reads from
   the sources. They are spaced and shared between visitors, but a public page
   should not let visitors decide when they happen.
4. Limit requests per address in the reverse proxy in front of the server.

Whether the private view should also get a login, for use outside the machine it
runs on, is a separate decision.

## Third-party notices

| Part | Status |
| --- | --- |
| Libraries in the executable and web bundle | The image build collects their licences, fails if one is missing and serves them at `/third-party-licenses.txt`. An executable built outside the image does not have the file |
| Zone boundaries | CC BY 4.0, Electricity Spot and Natural Earth. Credited on the map and in the [notice](../frontend/src/dashboard/assets/NOTICE.md), which is part of the served file |
| Optional basemap | OpenStreetMap data under ODbL. Not part of the image; the map shows the credit when it is used. The online variant (OpenFreeMap) also sends each visitor's IP address and map position to OpenFreeMap, see [local basemap](local-basemap.md) |
| Debian packages in the image | Their copyright files are in the image. Whether publishing the image also requires offering source code for them is still open, see [release verification](release-verification.md) |

## When the reviews expire

After its date a review counts as expired and its sources show as unavailable.

All three registries were renewed on 30 December 2026 and expire on
**30 December 2027**, 00:00 UTC:

| Registry | Used by |
| --- | --- |
| `src/rights/private_live.rs` | Private live view |
| `src/rights/neso.rs` | NESO import and history |
| `src/rights/physical_flows.rs` | Svenska kraftnät and Energinet import and history |

A year is a choice made here, not a date set by any source. Terms can change
before then. To renew, read the terms linked on this page again, update it, and
move `REVIEWED_AT` and `REVIEW_EXPIRES_AT` in the three files. Leave the
`*_RIGHTS_VERSION` names as they are: they are stored with each observation, and
a new name would make unchanged values look revised.

Four sources rest on narrower ground than the others in private use:

- **OPEM** allows non-commercial use, and downloads for a company's internal use.
  It forbids modifying the data without written consent. The live view shows the
  original price beside the converted one, but whether converting counts as
  modifying is not clear.
- **JAO** allows internal use but prohibits bots. For the Nordic data, Nordic RCC
  answered yes to a research team that asked about downloading it through the API
  at a modest rate. The Core data is read from Rebase, not from JAO.
- **EPİAŞ** offers its data to registered accounts through a documented API. No
  terms of use for the data were found; the text accepted at registration was
  not available for this review.
- **MAVIR**'s terms let news and information be used within the law. Other content
  may not be reproduced or published without permission. Data and private use are
  not mentioned.

Keep one date for all grants in the private view. The code does not handle
different dates per source well: the SE1–SE4 and production caches stop when any
grant expires, and a whole view is emptied when its main flow grant does
(Svenska kraftnät for SE1–SE4, ENTSO-E via Rebase for Europe).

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
