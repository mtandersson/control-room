# Private live views (SE1–SE4, Europe, production and frequency)

Real values for the person running the instance. For the owner only, never public.
Which of them a public version may show is listed in the
[public release review](public-release-review.md).

```sh
cargo run --locked
```

This is what the app shows. `CONTROL_ROOM_ENABLE_PRIVATE_LIVE`, which used to turn
it on, is no longer read. `CONTROL_ROOM_OFFLINE=1` starts the server without
contacting any source. It opens an existing current-schema database read-only,
without migrations or stored data writes; a missing default file uses
ephemeral memory. An invalid, older or explicitly selected missing file is
refused. See [read-only inspection and deliberate migration](database.md#read-only-inspection-and-deliberate-migration)
for WAL sidecar requirements and the standalone migrate-only mode.

## Views

The first page is the map alone, in the system's light or dark theme. The sun
or moon button in the header overrides it for the current page; a reload
uses that manual choice only within one hour of the last button press.
Reloading does not renew the timestamp, and expired, old or invalid saved
choices fall back to the device. Without a manual override the open page
follows system theme changes. The map shows day-ahead
price as a continuous colour gradient, and measured flows as arrows with the
figure in MW. The arrow's colour interpolates from the plain-arrow colour at
0 % to amber at 70 % and red at 90 % and above, where a comparable maximum
exists for the time of the flow. The printed percentage remains uncapped.
Reported capacity and observed directional peak are distinct references; an
observed peak is not a capacity limit. A day-ahead NTC or offered capacity on an
alternating-current border only limits trade: power sold between other countries
passes there too, so the flow can be several times as large. Such a border has no
reported share and retains the plain-arrow colour, and the limit is shown when
the arrow is selected. An absent flow remains a dashed line; a measured zero
remains a dot. The widest view shows flows from 1,500 MW
and flows from 900 MW at 90 % load or higher. Zooming in lowers the threshold
to 700 MW, then 250 MW. Both intermediate views also show flows above 50 MW
at 70 % load or higher. Zoom further or choose "All flows" to see every link.
A selected link stays visible.

From effective zoom 5.2, green positive and red negative MW values show
generation minus load and storage charging. Zero is neutral. Hover for
the totals. The live view uses the latest complete shared hour. The timeline
uses only the displayed hour. Missing or stale data leaves the price alone.
Automatic reads are limited to visible tags on keyed installations. Without
a key the map reuses the open zone panel's production data. Arrows are placed by hand, see
[flow-arrows.md](flow-arrows.md).

The slider under the map defaults to seven days, one hour at a time. Its range
selector extends it to 30 or 90 days of already stored observations. The
older part uses stored-only historical queries, does not schedule historical
provider reads, skips neighboring
preloads, and refreshes no more often than every five minutes. Missing old
observations stay unavailable; the range is not a promise of coverage. The
recent production-marker route cannot serve that older window, so detailed
net markers are disabled there even when zooming. An
earlier hour shows the price and the measured flows that cover it, from the
Europe series only. Normal current-state refreshes continue. Within the recent
window, a missing flow brings that border forward in the normal
collection queue. The map retries while it is being read. If the source has
no value, the gap remains and the same range waits five minutes before retry.
The historical zone drawer also reads the stored 24 completed hours ending at
the selected map instant. Its latest hourly production, load, storage and
physical exchange (export minus import) come from that stored window, not
from live samples or a later hour. Map prices and connection readings still
describe the selected instant. A balance or daily comparison is only shown
for comparable known components; unavailable or scope-incomplete readings
remain stated as such. The drawer shows one connection table at the
map instant, the completed-hour balance and production by type. **Last 24 hours**
reports the number of comparable hours and the end of the window. Opening a
zone directly at the oldest selection needs up to eight days of stored
intervals to show its entire preceding day. The server reads this window on
demand, independently of the shorter live production response.

With a zone drawer open, the header and drawer use that zone's synchronous
area. Without a selected zone, the map header uses the chosen overview area.
Historical frequency is the newest permitted stored measurement at or before
the selected instant, at most one minute old. A different area or hour cannot
supply a missing sample. The rolling collector retains the latest actual
sample per measured minute. A new database may have no frequency history yet.

Historical Normal uses comparable stored production at the same local hour on
nearby completed days on both sides of the selected date and around previous yearly anniversaries. The live
baseline and statistics for other reporting periods are never substituted.

Selecting a connection opens the same portrait drawer as a zone, with measured
flow history first. It shows the 24 hours ending at the displayed map time
(the Europe response supplies 30 hours of flow history, or 60 for zones with
daily production sources; the seven-day map slider is not a seven-day chart).
Positive history values follow the displayed connection's first zone to its
second, negative ones the reverse. Gaps remain unknown and the table retains
measured zeros. The reading, directional maximum and comparable share refer
to the flow timestamp, while directional capacity states its own applicable
time and kind. Price spread and estimated flow value refer to the measured
direction and time, not the current price in another interval. Moving the
slider does not substitute a different hour's readings while it loads.

Selecting a zone opens a panel with prices for today or, once the auction has
published them, tomorrow, also as a table where missing intervals are stated.
It also shows the zone's connections and net import, its energy balance,
production by type and, for zones in a synchronous area that is read, the grid
frequency.
Selecting a flow shows which measure its share is based on. Areas, Links and
History hold the rest; Sources is linked from the legend.

Zooming in shows finer coasts and borders, then lakes and towns. They come with
the app, so nothing is fetched from a map service. A configured basemap draws its
own water and places instead.

The price colours are relative by default: their continuous gradient anchors
follow the whole-euro quantiles on the shown frame, with distinct minimum and
maximum where available. Equal spacing of those anchors in the legend preserves
visible differences between close prices. The legend and the wall screen can
switch to a fixed gradient anchored at −40, 0, 40, 80, 120 and 200 €/MWh;
values beyond those endpoints keep the end colours. In the fixed scale one
price always has the same colour. A separate swatch identifies missing prices.
The map legend and the zone detail’s connection bars use compact keyboard- and
touch-operable text choices; the bars can also use a common absolute MW scale. Choices such as this, the selected area and the History
settings are saved in the browser's local storage. Manual theme choices have
the separate one-hour lifetime described above. The open view and the
shown hour are not: a visit starts on the map, at now, and a link that names a
view or a zone is followed.

"Wall screen" on the map opens a view for a screen on the wall: the map in
larger text beside a panel with the time, SE1–SE4 (price, today's prices and
consumption) and the Nordic connections closest to their capacity. It always
shows the present, keeps the screen awake where the browser allows it, and ends
with "Exit" or Esc. For a kiosk browser, open `/?view=wall` directly. Text and
arrows follow the size of the screen; the normal map grows only on windows
larger than 2560 × 1440.

## Settings in `.env`

When run directly, the server reads `.env` from its working directory. Copy
[`.env.example`](../.env.example) to `.env` and fill in what you need. Variables
already set in the shell win. `.env` is ignored by git and left out of the
container build.

A container does not see the file; pass it with `--env-file .env`. Docker keeps
quotes as part of the value, so write values without them. Leave
`CONTROL_ROOM_BIND` out of a file passed to a container, since a loopback bind
inside it makes the published port unreachable. When the server reads the file
itself, `$NAME` in a value is expanded; put a value containing `$` in single
quotes.

In a container, where the server must bind `0.0.0.0`, publish the port on
loopback only and state that you restrict access yourself:

```sh
docker run --rm -v control-room-live:/data -p 127.0.0.1:8080:8080 \
  -e CONTROL_ROOM_PRIVATE_LIVE_ALLOW_REMOTE=1 \
  control-room:local
```

Without `ALLOW_REMOTE` the server refuses to start on anything but loopback. The
flag removes that check only. The route still answers
private requests with a valid loopback `Host` (`localhost`, `127.0.0.1` or `[::1]`)
and no explicit cross-origin browser context. This is DNS-rebinding/browser
protection, not peer authentication: direct callers can choose the Host header.
Keep the port on loopback or unreachable except through an authenticated owner-only
reverse proxy. See the [network boundary and verified reference proxy](private-access.md).

## Sources

One collection reads all of Europe, Sweden included, and the server decides which
source a value is shown from. The map, the panels and the lists therefore always
agree. These are the sources for Sweden; the next section has the rest.

| Value | Source | Notes |
| --- | --- | --- |
| Day-ahead price | ENTSO-E, as for the rest of Europe; elprisetjustnu.se fills missing delivery intervals without replacing overlapping values, and is asked only for days that ENTSO-E's prices do not cover yet | Not licensed for republication |
| Consumption | Rebase Grid API (ENTSO-E actual total load) | Published once an hour. The quarters of an hour that is not complete yet can be far off, so the wall screen, Areas and History show consumption up to the last whole hour. Data lists every value as stored |
| Physical flow | Svenska kraftnät datastore | CC BY 4.0; delayed by some hours |
| Physical flow FI–SE1, FI–SE3 | Fingrid datasets 60 and 61 (optional, needs key) | CC BY 4.0; 15-minute values, shown instead of Svenska kraftnät when newer |
| Physical flow DK1–SE3, DK2–SE4 | Energinet, five-minute | CC BY 4.0; preliminary; shown when newest |
| Physical flow, any border | ENTSO-E, as for the rest of Europe | Shown when newer than the operators' own; for the same quarter they differ by less than 20 MW on average |
| Daily settled consumption | eSett Open Data | CC0; trails by days, complete days only |
| Monthly consumption | Statistics Sweden (SCB), TAB78 | CC0; about two months behind |
| Maximum exchange | JAO Nordic publication tool; the Grid API's copy fills in earlier and later hours | Flow-based: per connection, not simultaneous, not additive |

No key is required. `REBASE_GRID` optionally sends a free Grid
API key, to `grid.rebase.energy` only. A Rebase *platform* key is a different
credential and is rejected by the Grid API.

`FINGRID` holds a free [data.fingrid.fi](https://data.fingrid.fi/en/instructions)
API key and is sent to `data.fingrid.fi` only. Without it Fingrid is not
contacted. One request per refresh stays well within the limit of 10,000 per day
and one every two seconds. In a container, pass it through with `-e FINGRID`.

Fingrid's day-ahead capacity datasets (24–27, 142–145) stopped updating in
October 2024 and are not used; capacity comes from JAO.

A source that fails three times in a row is named in the log with the kind of
failure, such as `HTTP 503` or `no answer in time`, and again when it answers.
`GET /health/live` returns HTTP 200 while the process serves requests,
with `status: "ok"`, `mode: "private-live"` and `failing_sources` (a
non-negative count of hosts with repeated transport failures or explicit direct-source cooldowns). `GET /health/ready`
keeps those fields and additionally checks the actual database readers, required
schema and representative table reads with a two-second deadline. It returns 503
and `status: "unavailable"` when the retained data cannot be read. The check is
read-only, is not a full database integrity scan and never contacts a provider.

Readiness stays HTTP 200 (`status: "ok"`) with `degraded: true` when the
readable cache can still serve data but persistence, source availability or a
collector needs attention. Inspect `storage` (write enabled, unpersisted jobs,
last committed write, last saved source answer, last write failure), `map` and
`background` (worker state, last scheduler tick, attempted reads completed,
in-flight count and last recorded error), `offline`, `durable` and
`rights_current`. Timestamps and counters refer to this process since startup;
null means not yet observed. A successful answer or completed attempt is not
proof of measurement coverage, and the map's last completed attempt is not
all its unrelated sources. The background's last failure describes its local
scheduler/operation error, not every provider answer. See Coverage and
individual series for actual values, source-specific availability and age.

Direct supplemental Energinet physical-flow requests share one gate for
`api.energidataservice.dk`. A real HTTP 429 pauses only this reader; valid
`Retry-After` seconds or HTTP dates are lower bounds, combined with a fallback
of 15, 30, 60 and then 120 minutes for successive rate limits. No valid longer
hint is capped. A different failure while retrying is not recovery; a successful
complete HTTP answer clears the explicit pause. Existing stored values remain
available, and skipping a paused request creates no completed fetch or measured
coverage. The readiness source count includes this reported/unresolved pause
until recovery. Rebase/Grid, other operators and historical jobs retain their
own limits.

Schema 6 stores only the exact host, UTC not-before deadline, bounded retry
streak and whether an outcome remains uncertain. Before a request, a durable
reservation has no automatic expiry: interrupted requests or a crash before
committing the actual response cannot prove a safe upper bound. The actual
known deadline replaces it on response; a successful answer removes it. A normal
preflight cancelled before any network attempt restores its previous state.
In-process
checks require both wall and monotonic time to reach the deadline. Restart uses
the persisted absolute UTC deadline (requires a reasonably correct system
clock). The existing SQLite WAL/`synchronous=NORMAL` durability contract protects
ordinary process interruptions and restarts, not all OS/power failures: a
sudden power failure can lose a recent committed write. Older failure markers
without explicit state, and a startup without
durable storage, receive a conservative initial 15-minute pause. If a durable
reservation cannot be written the request is skipped; if writing an observed
response deadline fails, the current process retains the longer known delay,
while restart preserves the unresolved, fail-closed reservation. The warning
`unresolved interrupted direct request` means that only this direct source is
paused until operator verification. No other source or historical data is
blocked. If a provider-confirmed safe UTC retry time can be established, stop
the server, take a verified SQLite snapshot following the recovery procedure,
and use the SQLite CLI on the stopped database to replace the unresolved
sentinel with that verified Unix UTC second. Do not clear a known deadline early
or automatically reset an unresolved row. The sentinel row is identified by
`host='api.energidataservice.dk' AND uncertain=1 AND not_before_s=8210266876799`
(the last representable whole UTC second; verify the row first). Preserve the
streak and uncertainty. For example, in the SQLite CLI, bind
`:verified_safe_utc_seconds` to the independently verified future UTC second,
then run this guarded statement on the stopped, backed-up database:

```sql
UPDATE source_cooldowns SET not_before_s=:verified_safe_utc_seconds
WHERE host='api.energidataservice.dk' AND uncertain=1
  AND not_before_s=8210266876799
  AND typeof(:verified_safe_utc_seconds)='integer'
  AND :verified_safe_utc_seconds > unixepoch()
  AND :verified_safe_utc_seconds < 8210266876799;
SELECT changes();
```

Exactly one changed row is expected. After restart the gate waits for that
verified time, then a successful response clears the state normally. If a safe time cannot be
verified, leave the direct reader paused. No raw headers, URL queries,
credentials or provider payloads enter this state.

A stopped or stalled worker is a degradation, not an automatic restart signal.
The map dispatcher is considered stalled after two minutes without a tick or
15 minutes with outstanding reads but no completion; background work has a
15-minute threshold to allow paced network calls. Intentional offline or
configured-disabled workers are disabled, not stalled. Neither probe leaks
credentials, source/job identifiers or database paths. These unversioned probes
are separate from the dashboard's versioned OpenAPI contract. Restarting a
healthy process does not bring a provider back; investigate degraded storage or
scheduler state before choosing an operator action.

## Europe

The map and the Links view cover Europe: day-ahead prices for 45 bidding zones, physical flows on
about 100 connections and, where published, their transfer capacity, from the
Rebase Grid API (ENTSO-E and JAO data), and further zones from sources of their own. Private use only.

`ENTSOE` optionally holds a [Transparency Platform](https://transparency.entsoe.eu/)
security token, sent in a header to `web-api.tp.entsoe.eu` only. With it, the
server reads prices, physical flows and day-ahead NTC from ENTSO-E first and uses
the Rebase Grid API when ENTSO-E fails or has nothing. It also adds a price for
Cyprus, and NTC on connections that have no capacity measure otherwise. Flows
are the two directions netted, only where both are reported, and can differ
from the Grid API's series for the same connection. JAO's flow-based values
still come from the Grid API. Austria's flows with Germany are read under
Germany's country code, where ENTSO-E files them; without `ENTSOE` that
connection trails by days and is left out. In a container, pass it through with `-e ENTSOE`.

Capacity is one measure per connection, shown with its name: JAO's flow-based
maximum exchange (Nordic or Core region) where it exists, otherwise ENTSO-E's
day-ahead NTC; for LT–LV and LT–PL, Litgrid's (CC BY 4.0) through the Grid API.
The connections EE–LV and GB–NO2 have neither; there, with `ENTSOE`, it is the
capacity offered to the day-ahead auction. The measures are not comparable.
PL–UA has none, and without `ENTSOE` more are missing.
Bosnia and Herzegovina has no day-ahead price: no exchange was found that
publishes one. Cyprus and Ukraine have one only with `ENTSOE`, and Türkiye only
with an EPİAŞ account. Great Britain, Ukraine, Moldova, Iceland and Türkiye have their own
sections below.

ENTSO-E leaves a point out when its value equals the one before
([curve type A03](https://eepublicdownloads.entsoe.eu/clean-documents/EDI/Library/Introduction_of_different_time_series_v1.4.1.pdf),
section 4.3). Reading it back is decoding, not estimation, so those points are
shown like the others. The Grid API marks them `a03_forward_fill`; for flows they
are nearly always the zeros of the direction the power does not take. Nothing is
carried past the end of the period ENTSO-E published. Within a period, a value
that was never reported cannot be told apart from a repeated one.

The first read of each series reaches seven days back, except Iceland's price
(from the market's first day) and the exchange rates from the ECB (from 1 January 2025). Later ones overlap the one before, and reach back
over the time the server was stopped, seven days at most.
The server reads one series at a time, around the clock, whether the page is
open or not. With `REBASE_GRID` it sends about 200 requests a minute and fills
in a couple of minutes. Without it, about 11 a minute, which leaves room
within the open tier for what a page asks for, and takes about half an hour. Prices are read
again after an hour, flows after half an hour and capacity after six hours.
Sweden's own sources and its consumption are read every five minutes, settled
consumption once an hour and monthly use once a day. When more is due than there
is time for, the Swedish zones go first, also in the queue for the Grid API.
From 12:45 to 15:00 Central European time, a zone that lacks tomorrow's prices
is asked every ten minutes until it has them. Great Britain, Moldova and Türkiye
keep to the hour, and Iceland has [hours of its own](#iceland).
After a restart, a saved series is read again only once it is that old, unless
the map requests a missing flow.
With `ENTSOE` it starts at most 100 series a minute (a flow takes two requests)
and fills in about five minutes; without `REBASE_GRID` the JAO series still
follow the open tier's pace. The token allows 400 requests a minute in total,
across everything that uses it.
Flows and capacity older than 12 hours are not shown. The list of zones and
connections is fixed in `src/live/europe_catalog.json`.

## Exchange rates

Some zones set their price in another currency. The database keeps the original
price, and the rates as series of their own. A price is converted to EUR when it
is shown, with the rate of its own delivery day in the zone's local time. Banks
set no rate on weekends and holidays; the last one before applies then, and also
until today's is out. A price without a rate within a week of it is not shown.
The Sources view lists the currencies with the latest rate, its date and its
source.

| Currency | Source | History |
| --- | --- | --- |
| GBP, ISK, TRY, SEK | [ECB euro reference rates](https://www.ecb.europa.eu/stats/policy_and_exchange_rates/euro_reference_exchange_rates/html/index.en.html), from its data API | From 1 January 2025. Set on working days around 16:00 Central European time (TARGET holidays excluded) |
| UAH | [National Bank of Ukraine](https://bank.gov.ua/en/markets/exchangerates) | From a week before the first start |
| MDL | [National Bank of Moldova](https://www.bnm.md/en/official_exchange_rates) | From a week before the first start |

The SEK reference series (`EXR/D.SEK.EUR.SP00.A`) is collected independently of
the price sources, for future display conversions, and keeps the original ECB
quote in **SEK per EUR** (`SEK/EUR`). The other stored rates are EUR per unit of
the foreign currency, so they can be used to convert the original auction price.
In Sources, every rate is shown as foreign currency per euro, with its bank date
and attribution. The collector reads historical SEK rates from January 2025 on
its first run, then refreshes them on the existing hourly rate schedule. Missing
weekend or holiday rates are not fabricated; use the last published rate less
than seven days old. The [TARGET closing days](https://www.ecb.europa.eu/paym/target/t2/html/index.en.html)
calendar distinguishes holidays from missing completed working dates: a partial
response does not establish a full historical coverage receipt. Today's missing
quote is not counted as a historic gap until its bank date passes; subsequent
hourly requests still look for it. For historical instant lookups, the ECB series supplies
the reference date but not an exact publication timestamp, so SEK uses only a
previous bank date (never a later or the selected day's rate). The live view
can use the current day's actual rate once received. This is an informational
reference, not a transaction rate or a change to the current EUR price display.
Other currencies are collected when the corresponding price source is used.
No key is needed.

## Great Britain

Great Britain left the day-ahead coupling that the other zones' prices come
from, so it is read from its own sources. None needs a key.

| Shown | Source | Notes |
| --- | --- | --- |
| Day-ahead price | NESO data portal, "N2EX GB Day-Ahead Price" (Nord Pool auction) | GBP, hourly, GMT |
| Price when the auction has none for the hour | Elexon Insights market index, `APXMIDP` | GBP, half-hourly, a within-day measure; labelled as such |
| GBP to EUR | ECB daily reference rate | See [exchange rates](#exchange-rates) |
| Flows on the six GB borders | Elexon `FUELINST`, five minutes, summed over the border's links | The Grid API's ENTSO-E series is used if Elexon has nothing recent |
| Generation per fuel (`/api/v1/live/production?zone=GB`) | Elexon `FUELINST` | Transmission-connected plants only, so embedded solar and wind are missing |
| Consumption (same route) | Elexon initial demand outturn (`demand/outturn`), half-hourly | Demand on the transmission grid, without power stations' own use, pumping and export. Small plants on the local grids are seen as lower demand, so it is comparable with the production above |

The NESO data is published under the
[NESO Open Licence](https://www.neso.energy/data-portal/ngeso-open-licence) and
the Elexon data under the
[BMRS data licence](https://www.elexon.co.uk/bsc/data/balancing-mechanism-reporting-agent/copyright-licence-bmrs-data/).

## Ukraine and Moldova

Both set their day-ahead price in their own currency. It is converted to EUR
with the country's own central bank rate, and the original price, the rate and
its date are shown with it. See [exchange rates](#exchange-rates).

| Shown | Source | Notes |
| --- | --- | --- |
| Ukraine, day-ahead price | ENTSO-E Transparency Platform | UAH, hourly; needs `ENTSOE`, the Grid API does not have it |
| UAH to EUR | National Bank of Ukraine official rate | Read only with `ENTSOE` too |
| Moldova, day-ahead price | [OPEM](https://opem.md/tranzactionare-rezultate/rezultate-pzu), one file per delivery day | MDL, hourly, local time; no key; [non-commercial, internal use only](https://opem.md/tranzactionare-produse/6) |
| MDL to EUR | National Bank of Moldova official rate | |

OPEM states a price for hours in which nothing was traded too, set by its rules.
Those hours are left out.

## Iceland

The exchange [Elma](https://elma.is/is/market-data/day-ahead/) has run Iceland's
day-ahead market since 12 March 2025. It has no public API, so its web page is
read. No key is needed.

| Shown | Source | Notes |
| --- | --- | --- |
| Day-ahead price | Elma, the data inside the market page | ISK, hourly, UTC; an hour in which nothing was traded has no price |
| ISK to EUR | ECB daily reference rate | See [exchange rates](#exchange-rates) |

- All prices since the market opened are read into the database the first time,
  in one request per calendar year, the same that the page's own button for a
  spreadsheet sends. History shows the last 13 months of them.
- After that the page is read about once an hour from 10:00 UTC until tomorrow's
  prices are out, 18:00 at the latest, and then not until the next day. The same
  hours apply when a read fails.
- If Elma rebuilds its site, reading may stop working. The earlier prices are
  kept, and the zone is marked as stale. If only the earlier prices cannot be
  read, the log says so and they are tried again once a day.
- [Elma's terms](https://elma.is/is/terms-of-use/) allow storing the prices for
  analysis. They forbid republishing them, and automated collection that affects
  the site.

Iceland has no cable to other countries, so there are no flows. Production and
consumption now are missing: neither ENTSO-E nor the Rebase Grid API has any
values for it.

## Türkiye

The exchange EPİAŞ shows its prices to registered accounts only. Register on its
[transparency platform](https://seffaflik.epias.com.tr/), follow the link in the
activation mail, and set `EPIAS_USERNAME` and `EPIAS_PASSWORD`. In `.env`, put a
password that contains `$`, `#` or spaces in single quotes. In a container, pass
them through with `-e EPIAS_USERNAME -e EPIAS_PASSWORD`; Docker's `--env-file`
would send the quotes as part of the password. Both are sent to
`giris.epias.com.tr` only, which answers with a ticket for
`seffaflik.epias.com.tr`. If EPİAŞ rejects them, the server says so in its log
and does not try again until it is restarted.

| Shown | Source | Notes |
| --- | --- | --- |
| Day-ahead price | EPİAŞ, market clearing price | TRY, Turkish time |
| TRY to EUR | ECB daily reference rate | See [exchange rates](#exchange-rates) |

No terms of use for the data were found on EPİAŞ' sites, so it is for private
use only.

### Comparing zones in History

The comparison panel uses the existing price and consumption trend figures.
Add up to three more zones to the selected one (four total); only explicit
comparison selection requests more series, two at a time. The 30/90-day or
13-completed-month views align every zone to the same Stockholm calendar
periods. Incomplete or scope-limited days are gaps, and a month is plotted
only when every day is complete; its mean is weighted by actual day duration,
including clock changes. The 400-day source limit can leave the oldest
month unavailable. The table exposes the same values and units, and
source credits identify each zone. Older complete readings may remain when a
refresh fails, explicitly labelled as retained rather than fresh.

## Production and frequency

With live collection enabled, the server also refreshes power datasets without
an open panel. A single background worker considers generation and consumption
origins for every catalogued, non-off-grid bidding zone (51; Austria to Kosovo,
including the existing British, Dutch, Turkish and Irish sources). This is
eligibility, not a guarantee of observations: no data, partial and failed reads
remain distinct. The unavailable Iceland and Malta zones are not polled. It
does not activate new source grants. The worker also collects the four Swedish
zones' settled power, and German operator fallback where its national source
is missing or late (with an ENTSO-E token).

The worker gives the ordinary map/Svenska kraftnät collector an initial
head start (two minutes with a Grid key or thirty without, or sooner once
its first answers arrive). Each round is paced by the existing Rebase Grid
budget; smaller batches first wait for idle turns, then may reserve one small
turn after 25 seconds so repeated map failures cannot starve the worker. Selected-zone work has the ordinary interactive Grid pacing priority without
canceling other zones' unattended work. A refresh already under way for the
selected zone is left to finish. Only
one origin is read at a time, with at least 15 seconds between attempts;
successful reads use the existing persisted due state and background failures
wait at least an hour (interactive retry rules are unchanged). Actual coverage
and freshness depend on the provider and available quota, particularly with
the open tier. Rebase's [published limits](https://github.com/rebase-energy/rebase-grid-api#limits)
remain an upper bound; the worker uses the same conservative accounting as
the map and at most two series per open-access batch. Direct Elexon reads use
the existing provider-specific endpoints one at a time, never in parallel.
Set `CONTROL_ROOM_BACKGROUND_POWER=0` to pause unattended recent power and
frequency collection; a zone someone opens still schedules its due refresh independently of the response.
`CONTROL_ROOM_OFFLINE=1` prevents all source contact, including selected zones.

### Incremental retained history

For a persistent owner-only database, the same background worker uses one
of every five turns for historical intervals (after the live collector's
startup priority). It targets approximately 400 preceding delivery days
of eligible prices, generation, consumption and physical flows.
Configure `CONTROL_ROOM_HISTORY_DAYS` (0–730, default 400; zero pauses all
backfill) and `CONTROL_ROOM_HISTORY_FLOW_DAYS` (0–400, default 400).
These settings control how far back the worker fetches data. They do not
delete older observations. Disabling
only regular power collection leaves historical collection enabled unless
history is separately disabled. Offline and in-memory modes do not run
automatic historical collection.

The worker makes a bounded read of one known origin or series per turn:
weekly power and flow windows, 28-day price windows, and single-day windows
for the existing native Elexon readers. The [Rebase Grid API](https://github.com/rebase-energy/rebase-grid-api#limits)
supports price, load, generation and flow history with a per-response point
limit; historical reads reuse the existing source rights and rate budget.
ENTSO-E direct-only prices still need an operator token. The existing national
exchange and currency-rate collectors keep their source-specific policies;
this worker does not make new bulk requests to OPEM, Elma or EPİAŞ price
endpoints, or add unreviewed sources. The
[Elexon dataset API](https://developer.data.elexon.co.uk/) supports backfills
by publication time; the stored values retain their actual delivery times.
For FUELINST only, a one-day delivery chunk permits up to one additional
hour of publication time (maximum 25 hours, never past now), so delivery
intervals published just after midnight are not lost. Later delivery
intervals are excluded from that chunk.

Absolute UTC chunks and attempts keep the existing fetch identities. Chunks
ending within the last seven completed UTC delivery days have a separate
recent priority cursor; chunks ending at or before that cutoff retain an
independent deep-history cursor. A weekly or monthly aligned chunk touching
this window keeps its original bounds. No new overlapping recent job or
provider is introduced. Of each six historical opportunities, three favour
recent eligible incomplete chunks, one reserves deeper work, and two are
reserved for the existing repair audit. An idle lane may yield to another
within a shared maximum of 256 candidate inspections and eight local chunk
checks per opportunity. A single network chunk is still the maximum and
foreground work can defer it. This prioritises recent history; it is not a
seven-day completeness or maximum-latency guarantee.

Daily plan refresh preserves each absolute cursor, and restarts infer their
positions independently from existing durable attempt markers. A marker
aging from recent into deep does not reset deep history. The ambiguous cutoff
at midnight is conservatively considered recent for cursor restoration only;
actual scheduling retains the exact half-open UTC window and the original
per-chunk cooldowns. Previously complete chunks with lost/unverified data
remain subject to the existing repair eligibility and cooldown, not an
unbounded immediate reread. Full-chunk markers
are verified against stored duration after gap-only writes, within the same
transaction. A complete returned interval range is not evidence that
every source can report every type; views compute actual stored coverage.
Partial/failed chunks are retried after seven days; empty answered chunks
after thirty days. An already complete, actual scalar series from the exact
source, area, variant and unit needs no redundant bulk request. The ordinary
retry can narrow a read to an evidenced gap; it alternates with the full
chunk retry when the gap remains, so unseen types and edges still get a turn.

At most one of three historical opportunities audits previously completed
chunks for lost intervals (within the shared local inspection budget for the
opportunity, the same worker and rate budget). Only windows ending at least two completed
UTC days ago are eligible for this repair, leaving recent publications to
the existing collectors. For a known scalar or a fixed set of components
previously verified complete (the five Danish generation classes, GB or
combined Irish total load), the stored coverage can reveal missing edges or
wholly absent components. For other, possibly intermittent production or
storage types, two consecutive actual observations of the same native
cadence on either side provide evidence of an interior candidate only, not a
guarantee that the source can supply it. Absent or unsupported types are not
invented. A repair's delivery window is the enclosing missing window
(rounded to whole UTC hours for direct ENTSO-E), never beyond the
original source-specific chunk. Elexon's existing settlement-day or
publication-time request bounds still apply; surrounding delivery rows
are discarded. Repair attempts have separate persisted per-chunk
markers and a seven-day cooldown even on an empty or failed response;
the recent, deep and audit cursors resume from their respective durable attempts.
No extra repair quota or frequency archive requests are introduced.

The Coverage audit also reports the current configured historical plan's
**persisted job markers**, separately from measurement coverage. It uses
the same absolute chunks, recent/deep split, configured readers and current
source permissions as backfill, and queries only their exact bulk and
repair keys through the SQLite fetches index. It does not start collection.
The four exclusive counts are completion marker, no bulk attempt marker,
retry due and waiting for cooldown. Empty, partial and failed latest bulk
answers are subsets of the retry counts. Separate repair markers count
chunks with an attempt, not repaired intervals. Latest attempt and earliest
cooldown end are timestamps, not an execution schedule. Progress captures
its UTC plan day at the start and its audit timestamp after the marker read;
a concurrent newer attempt therefore receives its normal cooldown. A read
crossing midnight keeps the original explicit plan window until the next
refresh. Genuine future marker timestamps remain visible and retryable under
the worker's clock-rollback rule.

The denominator counts currently eligible range-addressable planned chunks,
not measurements, bytes, remaining network calls or a completeness ETA.
A locally complete scalar chunk can be skipped without a fetch marker;
neither an absent marker nor a complete marker proves missing or measured
intervals. Observation age, native cadence, estimated and unverified
durations remain the distinct stored-interval audit. Disabled or unavailable
durable backfill has no active denominator. Offline mode can inspect retained
markers for its current configured plan without making upstream requests.
Only persisted state is shown: a failed local write's in-memory retry
overlay continues to protect the scheduler but does not masquerade as
durable progress. Obsolete jobs and revoked/unconfigured routes do not
contribute to current progress.

Historical results fill gaps only: previously stored observations, including
measured zeros and any estimates, are not overwritten or shortened. Missing
readings stay missing; no zeros or instantaneous data are synthesized from
daily figures.
Existing owner-only access, attribution and rights expiration rules apply.
A target is not a guarantee of full coverage nor a promise of how quickly
the finite shared quota can fill it.

Two routes behind the zone panel and the Areas view, both from the Rebase Grid API.

`GET /api/v1/live/production?zone=SE3` takes a map zone id (Swedish zones also
as SE1–SE4) and returns, in MW,
actual generation by type for the last 30 hours, or 60 for Albania,
North Macedonia and the Netherlands, whose sources are up to a day late. Most zones use ENTSO-E.
DK1 and DK2 use preliminary [Energinet production](https://www.energidataservice.dk/tso-electricity/ElectricityProdex5MinRealtime)
via Rebase ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)).
Only five-minute intervals with both plant size classes, onshore and offshore
wind and solar are counted. The map averages them over complete hours.
Danish load still comes from ENTSO-E. The map adds
`&timeline=true` to include up to 169 hours of stored values.
The flag widens the local read. Routine upstream refreshes keep their
30- or 60-hour windows. Older values come from retained observations and
eligible background backfill. The response also includes eSett's
settled net production per type as GWh for complete days (the Swedish zones;
not FI, DK1 or NO2; trails by days). Which types exist differs between zones; a
type without values is left out, and one the API cannot read keeps its earlier
values, marked stale. Repeated ENTSO-E points are read as described under
[Europe](#europe).
`consumption` holds the zone's `load` for the same hours and, per type, what
storage took in, which ENTSO-E's load leaves out. The response reads only the
database without waiting for any network request or another zone's refresh.
A cold eligible source is pending until its first read; earlier stored values
remain visible. If an origin is due, a selected-zone refresh is scheduled at
most once concurrently across all zones, independently of the page, with the
usual refresh intervals and shared rate limit. Set `REBASE_GRID` for this route: without it one
zone can take most of the open tier's 20 series a minute, and further reads here
and in the other views then fail for a minute or so. A
production read that failed is tried again after five minutes.

Each type is in the answer once, from the sources that the server has chosen for
it, and the page does not choose again. Where the last values are from a second
source, or lack someone, the type has `partial`: `from` is the first of them and
`missing` who they leave out. `generation_name` and `generation_note` say where
the production is from.

For Germany `partial` marks solar and wind that ENTSO-E has no national figure
for, or none for the last four hours, which happens when one of the four grid
operators does not report. With an `ENTSOE` token the operators' own control
areas are then read, in the background at most every 15 minutes (five after a
failure), and those that report are added up for the intervals they all have.

- `missing` names who is left out: an operator that reports nothing, is over
  three hours behind the others or could not be read. When all four are there it
  is `Luxembourg`, which is in the zone but in no German control area. While an
  operator is missing, Luxembourg is not named; it is a matter of tens of MW.
- A sum over six hours old is left out, and so is one that is not over three
  hours newer than the national figure. It goes on where that figure ends.
- TenneT alone can be more than half of the wind, so a sum can be far too low.
  The page marks it as incomplete and does not compare it with what is usual,
  but counts it in the energy balance. The net on the map then has a `≥`.

`GET /api/v1/live/usual?zone=SE3` tells what each type usually produces, for the
line and the colours in "Production now". For each hour that the production
route covers, `normal` is the median of the same local market-clock hour on
the preceding 45 civil days and within ±15 days of the corresponding date in
up to three earlier years. The selected day and later days never contribute.
Complete measured elapsed hours have equal weight; gaps, estimates, unverified
legacy and ambiguous clock-change hours are excluded. Nine days in ten were
between `low` and `high`. Capacity built or closed in those years is not
adjusted for.

- Each day counts once. Fewer than 7 comparable days yield no range; 7–29
  give a preliminary normal and 30 or more an established normal. No minimum
  number of annual seasons is required. `days` and `confidence` are carried
  with every available range; preliminary describes the sample size, not the
  quality label of the underlying measurements. The page marks above/below
  only for established normal, if outside the outer 5th–95th percentile range and differing
  from normal by at least 1% of the zone's production. The central 25th–75th percentile range is the stronger typical strip, with a median tick and a thin outer whisker. Outside that middle half alone is not unusual.
- The recent comparison reads already retained production, independent of
  normal-specific fetch receipts. The existing background recent and annual
  collection cadence is unchanged.
- A type that reported at least three quarters of the time in the last month, but
  has no value for those hours, has `silent_since`. The page names it and
  shows no value. After a month without values it is no longer mentioned.
- The page passes evenly from one hour's figures to the next.
- What cannot be read is tried again after 15 minutes, one type at a time.
- The first question about a zone starts the reading, in the background and after
  what the map needs. It takes under a minute with `REBASE_GRID` and several
  without. `reading` is true meanwhile. The values are kept in the database, and
  a zone's earlier years are read again about every two weeks, as the date moves.
- Great Britain, Denmark and Türkiye have none, since their production is not from
  ENTSO-E. The Dutch types that ENTSO-E lacks much of are left out.

`GET /api/v1/live/frequency` returns the last 45 minutes, one sample per ten
seconds, for each synchronous area. An interactive refresh can read at most once
per minute per area. The unattended worker independently reads a rolling 45-minute
window for each of the same four approved sources, at most once per five minutes
with a Grid key or ten without. It uses two opportunities per five existing worker
turns, one due area at a time; spare turns return to power collection and history
keeps its existing reservation. The shared per-area lock and cache coalesce live
and scheduled reads. The same conservative shared Grid request budget applies;
foreground interest cancels unattended requests without recording a failure.
Failures retry no sooner than twenty minutes unattended; interactive retry remains
one minute. Persisted attempt state preserves this pacing after restart. An empty
answer or missing slot is not evidence of a complete window. The newest actual
sample per UTC minute is retained in the local database for historical map instants.
A rolling overlap fills only real measurements returned by the permitted endpoint;
there is no separate older-archive backfill because the sources' archive availability,
measurement timestamps and fetch limits have not all been verified. In particular,
the Rebase [API](https://github.com/rebase-energy/rebase-grid-api) documents a live
frequency view and generic time-range reads, not a guaranteed frequency archive.
Fingrid [dataset 177](https://data.fingrid.fi/en/datasets/177) and NESO's
[frequency archive](https://www.neso.energy/data-portal/system-frequency-data)
are potential separate sources, not enabled by these existing grants. Archive
coverage for British BMRS, MAVIR and the Irish dashboard through this adapter
remains unverified. Local-owner grants still apply and are rechecked before and
after fetch. Offline mode contacts nothing; in-memory mode retains samples
only for that process. No retrospective or synthetic measurements are created.
Sardinia, Iceland and Cyprus have no supported synchronous-area sample and
are not assigned the frequency of a different grid. Sardinia’s mainland
connections are DC, as described by [Terna](https://www.terna.it/en/projects/tyrrhenian-link).

| Area | Source | Terms |
| --- | --- | --- |
| NSA (Nordic) | Svenska kraftnät | CC BY 4.0 according to Rebase, not confirmed at the source; some minutes behind |
| CESA (continental) | MAVIR | [Website terms](https://www.mavir.hu/web/mavir/impresszum); private use only |
| GBSA (Great Britain) | Elexon BMRS | BMRS Data Licence |
| ISA (Ireland) | EirGrid | EirGrid open data licence; up to about 15 minutes behind |

## Net import and energy balance

Some zones have another source than ENTSO-E (`src/live/origins.rs`). The
panel, the map, the balance and History all use that table. Figures that lack
someone are marked with `partial`, as [above](#production-and-frequency).
Consumption that lacks someone is shown but never compared. Production that does
is counted in the balance, which then says that it is incomplete and who is
missing. A net on the map that is over six hours old has its hour beside it.

| Zone | Production | Consumption | To know |
| --- | --- | --- | --- |
| Netherlands | [NED](https://ned.nl), then ENTSO-E for the hours after its last | The same | NED counts small plants and is up to a day late. ENTSO-E lacks most onshore wind, solar and waste, all of the combined heat and power that NED lists apart from gas, and as much consumption. NED's terms ask for its logo and a link |
| Türkiye | EPİAŞ, its coal and gas types added up, without its row for trade | EPİAŞ | Consumption includes what plants without a licence (mostly solar) supply, production does not, so the balance falls short around noon. Trade with Georgia, Iran, Iraq and Syria is not on the map |
| Ireland (single market) | ENTSO-E | EirGrid's figures for Ireland and for Northern Ireland, added up when both are there | Without EirGrid, ENTSO-E's figure for the Republic is shown as lacking Northern Ireland |

NED and EPİAŞ publish energy per interval, which is divided by its length.
All but Elexon's are read through the Rebase Grid API.

Net import is the sum of the latest reading on each of the zone's borders, each
border once. The readings can be from different times, which are shown.

The energy balance compares production and import with consumption, storage and
export. Sources report per 5, 15, 30 or 60 minutes and with different delays,
so everything is averaged per hour, and the newest hour that all steady series
cover is shown. Its flows are from the same sources as the connections listed
above it, but for that hour.

- What is left over is shown as "Not accounted for". It holds losses,
  measuring differences and production that the source does not report, such as
  small solar plants. Above 15 % of the turnover the page says that something is
  probably missing, and names the types that have gone silent. An incomplete
  figure is always pointed out, with the operators it lacks.
- In and out each have a sum when all parts are for the same hour.
- A type or border that reports now and then does not hold back the hour. It is
  named when it has no value for the hour shown.
- Without a shared hour, each part shows its own and there is no difference.
  Consumption that lacks a part of the zone is treated the same way.

### Last 24 hours

The zone panel and Areas view also compare the 24 finished UTC hours before
the current hour. Only hours covered in full, without gaps or overlaps, by load,
every returned production and charging series, and every listed border count.
A measured zero counts; an unread border does not. A zone without a physical
connection needs no flow series. The page shows coverage and the last comparable
hour if it lags; it does not fill gaps or scale the sample to an entire day.

The signed gap is (incoming energy − outgoing energy) / the larger total, for
the same hours on both sides. A daily estimate needs at least 18 hours and a
nonzero total. We flag a gap of at least 5% only if at least three quarters
of the compared hours individually exceed or equal 5% in the same direction.
These are screening thresholds, not accuracy guarantees. A sporadic spike is
not evidence of a persistent gap. Positive suggests reported consumption may be
low; negative suggests reported production may be low. Neither proves which
meter or source is wrong. Losses, storage, missing generation types or inconsistent
border coverage can matter. No observations are corrected by this diagnostic.

### National sources for checking a discrepancy

- **Bosnia and Herzegovina:** [NOSBiH's daily table](https://www.nosbih.ba/hr/ees/graf-potrosnje/)
  shows hourly actual and planned generation and consumption. Select the same
  day and compare the actual columns, not the schedule.
- **Belgium:** Elia publishes [quarter-hour total load (ODS001)](https://opendata.elia.be/explore/dataset/ods001/)
  and [quarter-hour generation by fuel (ODS201)](https://opendata.elia.be/explore/dataset/ods201/).
  Use measured load (includes distribution and estimated losses), compare matching
  UTC intervals, and verify control-area, embedded generation and storage scope.
  The anonymous API at
  `/api/explore/v2.1/catalog/datasets/{dataset}/records` returns UTC
  `datetime`, `resolutioncode` and actual `totalload` or `generatedpower`.
  The two fuel classifications describe the same rows, not two generation totals.
  See [Elia's CC BY 4.0 licence and attribution](https://opendata.elia.be/pages/licence/).
- **Moldova:** [Moldelectrica's operational data](https://moldelectrica.md/en/activity/operative_info)
  distinguishes actual and scheduled load/generation and exchanges with Romania
  and Ukraine. Its renewables figure covers transmission-connected plants only.
  [Historical border flows](https://moldelectrica.md/ro/electricity/cross_border_flows)
  are offered as JSON, XML and XLS.

These are cross-checks, not automatic replacements. Matching scope, revisions,
units and time intervals must be checked before combining series. Public display
does not by itself establish redistribution rights for NOSBiH or Moldelectrica.
No new upstream calls or data publication are enabled.

## Production per month

History opens with the production mix: stacked bars per year or month, as share
or TWh, and a table with the same figures that also splits burned fuels where
the source does. Its list has every country on the map, and below them the
bidding zones that have figures of their own (Sweden, Norway and Finland).
Further areas can be added, and their energy is summed before shares are taken.
A sum has only the months that every chosen area has, and the page names the
area that sets the limit. A country and its own zones cannot be combined: the
last one chosen replaces the other. A year without all twelve months is marked,
and so is a figure that covers only some of them. Zeros before a type's first
production are shown as missing, because sources give zero for what they did not
count yet, such as Swedish wind before 2011.

`GET /api/v1/live/mix?zone=SE3` returns energy per type in GWh for every whole
month the source has, oldest first. It takes a map zone id. `level=zone` is the
bidding zone and `level=country` the whole country; without it the zone is used
where it exists. No key is needed. An area is read when asked for, at most once
a day, and kept in the database.

| Level | Source | Notes |
| --- | --- | --- |
| Zone: SE1–SE4, NO1–NO5, FI | eSett Open Data, settled production | CC0; from May 2017. A month appears 14 days after it ends. Everything burned is one type, `thermal` |
| Country | Eurostat, `nrg_cb_pem` | Reuse with credit to Eurostat; mostly from 2008, two to three months behind. `thermal` is what was burned that the source does not split by fuel: all of it before 2017, and some or all in later months for some countries |

The two are different statistics and need not add up to each other. eSett has
only the total for the Danish zones, so they are read as Denmark. `DE_LU` is
Germany without Luxembourg and `IE_SEM` is Ireland without Northern Ireland.
The United Kingdom ends in October 2020, Iceland in October 2024 and Ukraine in January 2022, and
Switzerland has nothing. A month whose types do not add up to the published
total carries the rest as `unspecified`. In a few old months the types add up to
slightly more than the total; they are returned as published. `estimated` marks
months with estimated or provisional values.

## Historical zone details

`GET /api/v1/live/zone-history?zone=SE4&at=2026-01-01T12:00:00Z` is a private,
stored-only read. `at` must be a completed UTC hour boundary, not a future
instant. The 24-hour frame ends at `at`, exclusive: the last hour covers
11:00–12:00 UTC in this example. The map price and instantaneous border reading
still apply at the selected instant, which is not the same measure as the mean
of the hour preceding it.

The frame reads the selected zone's production by type, total consumption,
storage load and incident physical flows from one SQLite snapshot. An hourly
mean requires contiguous sub-hourly or hourly intervals covering the full hour;
intervals ending after the selected instant and daily/monthly figures are not
used. Each reported value has its own source credit and estimated flag. Zero
is data; missing hours stay null. Missing contributors, including the scope
of incomplete Dutch, Turkish, Irish, German or British transmission-grid readings, are named. In this
mode a later unsuccessful source refresh does not erase historical readings;
the data are stored observations as revised, not a reconstruction of what a
viewer knew at the time.

`comparable` describes coverage of the known reported types in the window,
total consumption and every catalog border, including known storage loads;
it is not proof every physical generation type was observed, or that a zone
with no reported storage series has zero charging. No difference should be
computed from an incomplete hour, and a 24-hour comparison cannot extrapolate
missing hours. No network request is made by this endpoint.

The `usual` object compares each selected-hour production type with the same
source, type, whole-zone scope and **local start hour** in a 31-day window
(±15 calendar days) around each of the three preceding yearly anniversaries.
The historical recent window adds up to 22 days on either side of the
selected local date (44 other days, roughly the same width as the trailing
live window). The selected day never contributes. Only intervals ending by
the actual current completed UTC hour qualify; future dates cannot contribute.
Weekends and holidays are pooled with other days.
The zone's civil/market clock is explicit. February 29 anniversaries clamp to
February 28 when necessary. Repeated, nonexistent and clock-jumping hours are
excluded; each candidate represents one complete elapsed hour. The actual
selected reading must also have complete, non-estimated known scope. Storage
consumption, modeled NED generation and partial operator sums are not
substituted; reported zero and negative generation retain their sign.
Measurements from a source explicitly described as preliminary (such as
Energinet) are allowed with that source credit, but any interval flagged as
estimated or provisional is excluded. The median, 25th/75th and 5th/95th percentiles are preliminary at 7–29 comparable days
and established at 30 or more, just like live Normal. No minimum number of
seasons is required. All qualifying days contribute; counts and confidence
are explicit even when only recent records are available.

The selected hour determines the comparison windows. Both the actual readings
and Normal use the latest stored values, including later imports and revisions.
Older Grid observations may have inferred durations from before gap-safe
parsing; the counts describe retained interval coverage, not independently
verified source completeness. No provider reads are scheduled by the
historical endpoint, including this comparison.

## Price and consumption history

History starts with a zone's average day-ahead price or actual total load per
day, for 30 or 90 days, or per month for the last 13 months, as a stepped chart
and a table. `GET /api/v1/live/trend?zone=SE3` returns the days: average, lowest
and highest, and whether part of the day is missing. A day is a Central European
calendar day. A zone is read when asked for, about 400 days in parts of at most 90
the first time and the last 40 days after that, at most every six hours; the
values are kept in the database and the daily figures worked out from them.

The sources are those of the other views:

- **Price:** ENTSO-E's, and in Sweden elprisetjustnu.se where that lacks a value.
  The prices of zones with another currency, and of Cyprus, are not read for this:
  they are the ones the server has collected since it was first started,
  converted with the rate of each day where they are not in euro.
- **Consumption:** the zone's own source in the [table](#net-import-and-energy-balance)
  first. NED and EirGrid begin in late October 2026 in the Grid API. Earlier days,
  and those where the own source has less than half as much of the day as the
  next, are from ENTSO-E. A day is never of two sources. `missing` tells who a
  day leaves out, which the page counts and names, since the level rises where
  the complete figures begin.
- **Great Britain:** Elexon's demand on the transmission grid, in parts of at most
  28 days.

If one of the sources fails, the state is `stale`; days it lacks can then be from
the next one.

## Database

What is read is stored in `data/control-room.sqlite` relative to the working
directory and kept for good; see [database](database.md) for the tables, copies
and `CONTROL_ROOM_DATABASE`. The Docker example mounts a named volume at `/data`
so that the file survives container replacement. Keep the file private.
Credentials and raw responses are never stored.

Recent observations stay in a fixed catalog of in-process series so the first
map can use them immediately after startup. The database is the durable source;
collector turns replace each series with the stored rolling range (seven days
plus an hour of overlap, with the established longer FX, settlement and monthly
horizons, and at most seven days ahead). A monotonic, minute-gated housekeeping
pass drops observations that fall outside that same range even when a provider
stops answering; it does not read SQLite, contact providers or clear scheduler
state. Hot map reads do not validate their cached observations against SQLite.
Older map history remains a temporary stored read, not a growing cache keyed by
time or zone. Derived normal-production summaries are loaded only when used;
entries for other local days are discarded on the next derived read.

Versions up to 0.3 kept a cache in `data/private-live.sqlite`, set with
`CONTROL_ROOM_LIVE_CACHE`. It is no longer read, and can be deleted.

## Behaviour and limits

- The server tells the open page when the map or the Swedish figures have changed,
  and the page then reads them again. It keeps a connection open for that,
  `GET /api/v1/live/changes`, with Server-Sent Events. Each event is a list of the
  answers that have changed: `europe`, `sweden` or both. An empty one, at least
  every 20 seconds, shows that the connection is alive.
- Values that arrive within a second are told of together, and then at most every
  five seconds. A new quarter is told of at once. Prices for 15, 30 and 60 minutes
  all begin on a quarter, so a new one shows directly.
- Every answer also carries `next_change_ms`, how long to wait before asking again.
  For the map and SE1–SE4 it is used only while there is no connection: until the
  server has read one of the shown sources next, or until the next quarter begins,
  whichever is first. While the first values are read, it is one to five seconds.
  An earlier hour on the time slider always goes by it while it is being filled in.
- Production returns stored values immediately and schedules due reads in the
  background. The page polls in five seconds while a read is due, otherwise
  when the next read is due (15 minutes after success, five after failure for
  selected zones). Frequency is read when asked, at most once a minute. What is
  usual is asked for again after 15 minutes, or five seconds while earlier years
  are being read.
- A connection that breaks, or is silent for 50 seconds, is opened again after a
  second, then ever more seldom up to every 30 seconds. Everything is read again
  once it is back. After ten seconds without one the page goes by the times in the
  answers.
- A hidden tab gives up its connection and goes by those times too, since a
  browser allows six connections to a server over HTTP/1.1, shared by its tabs.
  Six windows in view at once would still fill them, unless nginx in front has
  HTTP/2.
- The wait is a length of time, so the clock of the computer that shows the page
  need not agree with the server's. Without an answer the page asks again after
  a minute, or as soon as the network is back. After sleep it asks within
  seconds if the time has passed.
- nginx in front needs no settings for this: the answer turns its buffering off,
  and is never silent for as long as the minute after which nginx gives up.
- The server reads everything on the map, and the Swedish figures, as described
  above from the moment it starts, also when nobody has the page open.
  Production is also collected in the background. Frequency and History
  have their own on-demand reads.
- After a restart the saved values are reused, and each is read again when its
  own age says so. Meanwhile the page shows the values from before. Map and
  zone production requests do not wait for sources: with nothing saved their
  panels fill in as answers arrive, Sweden first on the map.
- Prices, flows and consumption are read a week back the first time and then over
  the time the server was stopped, a week at most. JAO's own capacity is read 12
  hours back, and the rest is filled in from the Grid API, except for the
  SouthWest Link. Settled consumption reaches 90 days back the first time.
- Newer reads replace what they overlap, and the rest is kept. The slider reaches
  seven days; `GET /api/v1/live/europe?at=` takes any earlier time.
- `GET /api/v1/live/price-chart?zone=SE4&from=...&to=...` reads a bounded
  range of stored day-ahead prices in €/MWh without contacting any provider.
  Use whole-second RFC 3339 times, a maximum span of 91 days, and no more
  than three days into the future (only already published auction prices).
  Up to two days it returns native delivery intervals (at most 1,000 actual
  observations; denser windows use hourly means); wider windows up to
  seven days return duration-weighted hourly means, beyond that Stockholm
  calendar-day means (including 23/25-hour days). The displayed interval
  bounds, covered seconds, partial flag and first actual `sample_at` are
  explicit. A missing value is null, not zero; a coarse mean is never used
  as a historic instantaneous price. The price-source precedence and local
  daily exchange rates are retained, and GB's within-day market index is
  not substituted for its day-ahead auction. Selecting a past chart observation
  requests the Europe snapshot with `stored_only=true`, which uses existing
  cached/stored values without scheduling missing-flow reads. Ordinary map
  requests keep their gap recovery.
- `GET /api/v1/live/links/SE3-SE4` returns a single link, its lookup time
  and sources. Use the exact `id` from the map's `borders` array. The ID
  stays fixed when flow reverses. Read `link.observed_peak.a_to_b.mw` or
  `link.observed_peak.b_to_a.mw` when available. Add `?at=2026-01-01T12:00:00Z`
  for a historical snapshot. Unknown IDs return 404.
- `GET /api/v1/live/links/ES-FR/normal?source=rebase-entsoe&at=2026-01-01T12:00:00Z`
  returns a stored-only normal band for each of the 24 completed hours before
  that UTC boundary. With `partial=true`, include the reference for the
  partially visible next hour (maximum 25 reference segments), still using
  only completed comparable samples and clipping the band to the
  shown chart window. Signed MW follows the link's canonical a → b direction.
  As with production, each day's complete local hour has equal weight,
  regardless of 5-, 15- or 60-minute input resolution; the civil market
  clock of side a is stated (Europe/Madrid for ES-FR). The normal median and
  25th/75th and 5th/95th percentiles use dates within ±15 days of the hour's three previous
  annual anniversaries plus a nearby date window. Live (historical=false)
  uses up to 45 preceding local days, with intervals completed by the
  displayed boundary. Historical (historical=true) centers the window on
  the selected local date (up to 22 days on either side), limited to intervals
  completed by the actual current completed UTC hour. Omit the mode to infer
  historical when at is earlier than the current completed UTC hour. The actual
  chart and its selected time window are unchanged. The stronger inner band covers the central 50% of comparable days; the original outer band is faint and the median dashed. For API compatibility, `low` and `high` still mean p5 and p95. New responses add `q25` and `q75`; old responses without quartiles never receive an invented inner band. The selected date never contributes. Ambiguous or clock-change hours, estimates, unverified
  legacy intervals, overlapping or incomplete readings are excluded. At least 7 comparable days are needed for each hour, with 7–29 labelled
  preliminary and 30+ established; no minimum annual seasons.
  The source must be the one exact authorized stored source identified by
  `flow_series.source`; there is no band for mixed/unknown source history.
  This calculation fetches nothing upstream and needs only bounded indexed
  stored reads. Availability grows as the normal background collection retains
  more comparable history; it does not promise a complete band for every link.
  The actual chart preserves its native resolution and gaps, and the band is
  a historical distribution, not a physical limit or a forecast.
- `GET /api/v1/live/europe` has the map. `GET /api/v1/live/se` has what only
  Sweden has: consumption, settled and monthly figures, the SouthWest Link, how
  its sources are doing, and the prices of all four zones from the start of
  yesterday.
- All reads from the Rebase Grid API share one pace, counted in series as the API
  does: with a key 40 at once and then 200 a minute, without one eight and then
  eleven. What a page asks for goes before what is collected,
  and is not asked for if its turn is more than 20 seconds away.
- Each source fails on its own. An earlier value is kept and marked stale;
  made-up values are never substituted.
- Access is checked against a separate rights registry whose grants are
  restricted to the local owner. Anonymous (public) viewers are denied. The review expires on
  30 December 2027, after which the sources show as unavailable until re-reviewed.
- "Spot value" is price × consumption for the same interval, not a household bill.

## Loading time

Time from opening the page to the first map with a price and a flow on it,
measured on 2026-12-30 with a release build and real sources, in headless
Chromium with software rendering on the same machine:

| Server | Browser cache | Time |
| --- | --- | --- |
| Values saved from before | cold | 0.6–0.8 s |
| Values saved from before | warm | 0.6–0.7 s |
| Nothing saved | cold | 1.3–2.3 s, spent waiting for the sources |

The last row was measured again on 2026-12-31. With nothing saved, the page asks
every second until there is something to show. The browser test `live` prints the time with invented
answers on every run, but does not fail on it:

```sh
node frontend/tests/run-browser.mjs live
```

### Data coverage audit

The top-level **Coverage** view is independent of map readiness and request
success. `GET /api/v1/live/coverage` reads only the local database, returning
interval durations for seven consecutive 24-hour UTC blocks ending at the last
completed hour. It returns no observation values and cannot schedule a read. The Coverage view also suspends normal map, frequency and event-stream polling while it is open.
A measured zero counts; missing intervals do not. Known intervals extending beyond the cutoff contribute only the elapsed portion inside the window. Estimates are separately
counted. Day-ahead price, load, generation, storage and other types remain
distinct; settlement and market indices never fill the gaps in another
measure. For slider-resolution measures, intervals longer than one hour
do not count. Capacity and settlement retain their own reported cadence.

The matrix chooses one provider's least-covered known series (a generation
type, for example); sources or partial areas are never added to inflate a
coverage percentage. A complete known series is not proof of complete physical
production or source completeness. The drill-down shows the actual source,
type, reported cadence, latest delivery and write times and the coverage in
each daily bucket. The catalog is the denominator of signed physical links;
directional capacities are separate. A configured reader may still have no
observations. The latest stored completed interval, not the last successful
request, supplies the observed age; the UI labels an age over 24 hours stale.
Earlier Grid API imports may have inferred intervals across null gaps.
Migration 5 retains them as unverified, excludes them from measured coverage
and counts the legacy seconds separately. Data explorer and CSV retain the
raw value and label; plots leave its interval blank. This classification is
conservative rather than evidence of upstream completeness.
The Data explorer starts with all series for the chosen measure and all stored
intervals in chronological order, newest first. Unit, area (or currency),
source and variant are optional narrowing filters; table values retain native
units. An optional UTC date selects the existing bounded 24-hour view, with
coverage, missing intervals, value/status/search filters and CSV export. All
columns sort globally in either all-dates or dated views, with the same
series/time tie order and nulls last. Mixed units sort raw numbers only.
Clearing that date restores all history without fabricating missing rows or
calculating unbounded coverage. The history endpoint returns at most 100
actual raw intervals using composite sort-key/series/time cursors and indexed
per-series seeks, including original estimates and legacy flags. Clearing the
date keeps the sort and direction, and resets date-only observation filters. For a common native unit
and at most eight selected series the all-dates chart plots the first 500
loaded raw intervals in the current table order, with an explicit observed
UTC span and counts; paging supplies more intervals up to that cap without more chart
requests. Legacy intervals and uncovered time break lines, and the graph is
not a coverage summary. Latest recorded exchange
rate dates are optional navigation links. Structured filters are encoded in
the Data view URL, omitting defaults; free-text search is tab-session-only.
A collector/backfill configuration indicator describes settings, not progress.
