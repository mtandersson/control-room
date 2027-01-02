# Stable release acceptance

A stable application release supports the documented operation, storage and
versioned API; it does **not** certify universal European coverage, the quality
of every publisher, operational suitability, or permission to republish data.
The MIT project licence covers the application code, not its observations.
This checklist is a release gate, not evidence that any particular release has
passed it. Record the final tested Git commit, tag, image digest, browser
versions, commands and results in the release acceptance evidence. An absent
result is pending, not passed. Do not copy real data or credentials into public
issues, screenshots or fixture artifacts.

## Matching dashboard and API (REST and SSE)

The bundled dashboard and generated client are released with their matching
server. Test one exact candidate revision end to end (#401). The independent
`/api/v1` path and OpenAPI version describe the bundled contract; support for
previous clients or comparison against an older release schema is not a
release gate. Validate generated OpenAPI, SDK and SQLx metadata against the
code being built, not a previous-release baseline. A tab left open through a
deployment may need a reload; verify that the reload serves the matching UI
and restores updates.

The wire/behavior tests are necessary gates:

- `node scripts/sdk-release-smoke.mjs target/debug/control-room` (after
  the normal frontend and native builds) exercises the actual matching
  generated SDK and native binary, including the bundled JS asset, a newly
  migrated scratch database of invented readings, null vs omitted, zero vs
  missing, stored-only historical gap, typed HTTP error, pagination/export,
  offline coverage and the actual SSE wire. The checks job runs it against
  the same candidate executable before packing the browser-test artifact.
  The fixture never contacts a provider or opens a deployed database.
- `cargo test --locked --test openapi_contract`: validates real Axum handlers
  and generated schemas, typed HTTP error bodies/codes, malformed and valid
  explorer requests, request/projection tuple shape, null vs omitted, zero vs
  missing, sort-specific cursors and export/page consistency. Stable cursors
  continue only the same filtered ordered snapshot; corrections between pages
  may change rows. The matching generated client should branch on error `code`, not
  mutable human-readable `message`.
- `/api/v1/live/changes` is an SSE message stream of JSON arrays of named data
  invalidations, not readings. Initial and heartbeat arrays can be empty.
  No replay is promised: on connect/reconnect the UI refetches appropriate
  snapshots, then coalesces changes and avoids unrelated rereads. Review
  heartbeat timing, content type, access and non-buffering/no-store semantics
  when modifying the event transport. Chromium `sse` and the native browser
  smoke below exercise the actual EventSource path, reconnect, polling fallback
  and tab reload recovery using synthetic readings.
- `just check-types`, `just check-sqlx`, the full Rust and JS suites, static
  checks and real browser tests must pass on the final candidate. A schema
  diff alone cannot certify changed behavior. Review wire-contract examples and
  source/interval semantics for every altered response.

## Seven-day coverage and historical acceptance

Use deterministic offline fixtures, including
`live::coverage::release_coverage_tests::seven_day_matrix_per_eligible_measure_zone_direction_and_source`
and the focused `live::coverage::tests`, stored-history, `openapi_contract`,
backfill, explorer, history, production and chart tests. The matrix populates
synthetic readings for all currently eligible measure/area/provider/type/unit
combinations derived from the catalogue and reviewed reader plans, including
unconfigured readers. Its exact coverage duration, missing days, estimated
seconds, cross-day overlap, latest completed delivery vs newer write time and
future exclusion are assertions, not a sample of the actual European grid.
Unreviewed source records never count. Retained synthetic records for the
three pending direct publisher/series combinations (OPEM day-ahead, EPİAŞ
day-ahead, direct JAO Nordic capacity in both directions) are excluded from
Coverage even when optional credentials are configured; mediated sources
are evaluated on their own reviewed grants. The separately published SouthWest Link
capacity is part of SE3–SE4, not a separate bidding-zone connection in the
Coverage denominator. Unsupported profiles, partial areas and
retained historical data for readers without credentials remain distinct.
Focused regressions must also cover native-resolution provenance and legacy
unverified intervals (#376), genuine zero and revisions, storage and correct
signed/directional physical flows, independently eligible source rights, and
historical source/quality labels. Historical time is intentional selection,
not stale live data. A successful empty collection is not measured coverage.

### Stored historical panels replay (#403)

The required checks and the manually dispatched release workflow now run the
same deterministic, invented-data HTTP replay through the generated SDK and
actual dashboard history/frequency model. It uses the SDK smoke's shared
migration/read-only loopback fixture lifecycle. No configured provider, live
installation, real observations or network reads are needed. The replay's
anchor is the last completed UTC hour when the fixture is created, so the
seven-day range's oldest selection is `anchor - 168h`; the fixture also covers
its preceding 24 hours. Fixed additional dates exercise a clock change and
seasonal comparison independently of the test clock.

```sh
npm ci --prefix frontend && npm run build --prefix frontend
cargo build --locked
node scripts/historical-release-replay.mjs target/debug/control-room
cargo test --locked seven_day_matrix_per_eligible_measure_zone_direction_and_source -- --nocapture
cargo test --locked live::backfill::recent_tests -- --nocapture
cargo test --locked live::backfill::progress -- --nocapture
cargo test --locked actual_worker_collects_all_four_frequencies_without_visitors -- --nocapture
cargo test --locked --test openapi_contract historical_ -- --nocapture
node --test frontend/tests/history-model.test.mjs frontend/tests/frequency-model.test.mjs frontend/tests/time-route.test.mjs
```

The exhaustive matrix remains the assertion of eligible per-zone, per-source,
per-series duration accounting and unavailable/configuration categories; it
does not populate invented full-hour readings for unsupported sources. The
new representative panel replay checks every hour of eight non-overlapping
24-hour SE4 windows and exact map selections at the day boundaries and the
quality/revision cases. A fixed German control-area fixture verifies partial
scope. The existing native and Chromium browser journeys verify presentation,
while the fake-source scheduler tests verify unattended recent/deep progress,
cooldown, restart and foreground/cancellation without a real upstream read.
These are complementary tests, not overlapping new collectors.

Expected outcomes, checked against actual values on each successful run:

| Synthetic case | Expected |
| --- | --- |
| First production timeline request | All 168 historical slider positions checked for solar and load, including missing intervals and revised values |
| Oldest completed-hour selection, then seven daily boundaries | 8 × 24 = 192 exact contiguous hours, including preceding 24h; no cross-hour substitution |
| Complete comparable balance | 111 of 192; 28 of those flagged estimated; zero and signed directional import/export remain real, incomplete comparisons are null |
| Same-source seasonal normal | 45 comparable days, 3 seasons; 5th/25th/median/75th/95th fixture percentiles 0/0/20/1000/1000 MW; estimated selected wind has no normal |
| Stockholm fall-back 2025-10-26 | Distinct 02:00 +02:00 and 02:00 +01:00 hours, distinct production and prices; no ambiguous civil-hour normal |
| Frequency point selections | 4 valid / 4 missing at eight selected instants in each of NSA, CESA, GBSA and ISA; actual timestamps and exact registered credits; stale/future/wrong-source rejected. **Not** an interval cadence or continuous coverage claim |
| Rights and data quality | Direct withheld prices/capacity not returned or counted; true zero vs missing/legacy/partial, unsupported and unconfigured stay distinct; a fresh write of old delivery is not fresh coverage |
| Durable backfill progress (#402) | Offline planned canonical jobs all pending (no synthetic bulk attempt marker); retained measured interval coverage is still present and independently checked |
| Read-only replay | All synthetic series, observations, frequency rows and fetch markers exactly unchanged across the replay |

The command prints the actual anchor/oldest instant, observed comparison counts
and each area's actual sample/gap counts. A mismatch fails rather than filling
from another hour, current frame, unrelated source or synchronous grid. The Chromium live suite also opens a fresh document at the oldest slider
instant, checks the balance, production, Normal and both frequency displays,
then steps forward into incomplete coverage. These #281 checks establish
how the dashboard uses stored history. Actual coverage depends on the local
database and each publisher's cadence and availability.

The Coverage UI exposes seven consecutive 24-hour **UTC** blocks ending at the
last completed hour. Each known series has its own duration denominator. Do
not add unrelated publishers, variants, directional capacities or partial
control areas to make whole-zone coverage appear complete. A provider marked
configured or a collector marked enabled does not imply it has data. Recent
write/attempt time is not the age of the measured delivery. The UI's coverage
staleness threshold is 24 hours, separate from individual metrics' freshness
and display rules. Read the actual source, native interval cadence, age,
duration, rights and gaps in the Coverage drill-down. Missing, unsupported,
unconfigured and partial/unverified are separate from measured zero. A historical
frame must use selected-hour stored readings and the matching normal comparison,
not live data or a later hour. For the map's completed-hour balance and production,
see [private live](private-live.md); for storage provenance and interval
resolution, see [database](database.md). Review outstanding source coverage issues (notably #225) before signing off.

Nominal collection schedule (not publisher SLA, actual coverage or a promise
of fresh observations):

| Series/job | Due cadence/target | Important limitation |
| --- | --- | --- |
| Most day-ahead prices | Hourly; missing tomorrow's prices retried every 10 minutes in the publication window | Some price markets differ; published auction only; no substitute for missing |
| Physical net flows | 30 minutes | Most recent usable flow/capacity suppressed after 12h; directional capacity separate |
| Transfer capacity | 6 hours | Published capacity types/directions not interchangeable |
| Swedish sources and load | 5 minutes | Native publication cadence differs; partial hours not a complete balance |
| Recent eligible load and generation | Background worker, one origin at a time, at least 15s between attempts; per-reader due state | Quota, optional credentials, reader/source coverage, partial areas and retry pacing determine actual data |
| Settled and monthly series | Swedish settled hourly; monthly use daily | Settlement is not live metering; other origins can differ |
| Frequency | Four approved areas, rolling 45 minutes, due no sooner than 5 min with Grid key or 10 without; bounded retries | Source-specific sample cadence; retained actual timestamps; no verified deep archive |
| Historical backfill | Bounded background share (one in five turns); default target 400 days of eligible history/flows | Persistent owner-only store, rights and budget; target/settings are not measured progress; no automatic reads in offline/memory-only mode |

Use [current configuration and collection details](private-live.md) for precise
exceptions, pacing and backfill/gap-repair behavior. Actual installation
coverage can be recorded by the authorized owner from their local Coverage page
without sharing values or source secrets; this is **not** required to claim
software compatibility and is not inferred from synthetic tests. Mark actual
upstream availability unknown when it has not been measured. No acceptance
script contacts real providers or opens a deployed database.

## Browser release smoke

Run the full existing Chromium suite on the exact built binary:

```sh
npm ci --prefix frontend && npm run build --prefix frontend
cargo build --locked
CHROMIUM_BIN=chromium node frontend/tests/run-browser.mjs
```

Independently run the native engine smoke against that same binary. Firefox
uses WebDriver BiDi directly; WebKitGTK uses its installed WebKitWebDriver and
MiniBrowser. Node 24+ is required; no new JavaScript packages or provider
credentials are needed. The smoke uses temporary profiles, a loopback-only
fixture proxy and an empty working directory with `CONTROL_ROOM_OFFLINE=1`.
The full Firefox headless and WebKitGTK smokes check map rendering or explicit fallback, native SSE invalidation,
reconnection, polling fallback and tab reload recovery, actual SVG chart,
physical link table, exact historical Map/Area permalink and
frequency in all four synchronous grids with exact source credits, a mobile
historical frequency popover and missing-area non-substitution, mobile
navigation without page overflow, Sources, forced no-WebGL
fallback, and real offline Coverage. The console records actual viewport and
whether the engine rendered WebGL. WebKitGTK does not expose the same log
collection used by Firefox; functional assertions are not a zero-console-error
claim for WebKit.

```sh
# Native Firefox, isolated headless profile. If necessary use a software
# WebGL-capable test environment, documenting the setting used.
FIREFOX_BIN=firefox node scripts/browser-release-smoke.mjs firefox target/debug/control-room
LIBGL_ALWAYS_SOFTWARE=1 FIREFOX_SOFTWARE_WEBGL=1 \
  node scripts/browser-release-smoke.mjs firefox target/debug/control-room
# Strict real headed Firefox WebGL desktop map. Software Mesa and an isolated
# X11 display are required. The script starts at fixed 1280x900 window size,
# records actual content viewport, fails if WebGL/map markers are unavailable,
# and does not claim the separate headless mobile checks from this run.
xvfb-run -a -s '-screen 0 1280x900x24 -nolisten tcp' \
  node scripts/browser-release-smoke.mjs firefox-webgl target/debug/control-room
# Native WebKitGTK, on a test display (Xvfb or an isolated desktop).
WEBKIT_WEBDRIVER=WebKitWebDriver node scripts/browser-release-smoke.mjs webkit target/debug/control-room
```

Run exact historical UTC share/reload/back-forward (including DST), keyboard
and touch regression in the Chromium suite. The automated release checks cover
Chromium, native Firefox and native WebKitGTK; WebKitGTK is **not Apple Safari**.
Use the separate `Release browser acceptance` workflow for the two native engines; it uses an exact checkout and builds once, verifies the same-run
executable revision and checksum, then runs three independent native jobs
(headless Firefox, headed Firefox with required WebGL, WebKitGTK) in parallel
on Ubuntu 26.04. The headed lane must show actual live/historical map markers
and live marker updates; it cannot pass by falling back. It also checks native
SSE, charts, deep links, forced fallback and offline Coverage without claiming
a mobile viewport. It uses the runner's installed Firefox and maintained Ubuntu
WebKitGTK packages (versions printed); no provider credentials or publishing
permissions. See [runner toolchain](https://github.com/actions/runner-images/blob/main/images/ubuntu/Ubuntu2604-Readme.md)
and [Ubuntu WebKitGTK driver](https://packages.ubuntu.com/resolute/webkitgtk-webdriver).
Once the workflow is on the default branch, dispatch against the intended
candidate branch with `gh workflow run release-browser-acceptance.yml --ref
<CANDIDATE_BRANCH>` or the Actions UI. Confirm the recorded run head SHA equals
the release candidate; a missing/failed engine is not acceptance. This lane
is not triggered per PR and does not change the required Chromium gate.
No physical device or manual visual sign-off is required (#404). Record the
actual engine versions, OS, viewport and failed steps. A no-WebGL result
proves fallback only, not native map rendering. The separate headed Firefox lane
requires a real WebGL map. A native minimum window larger than 390px
is not a 390px mobile check. The native browser smoke tests the same candidate revision as the four
existing required Chromium shards. Locally they can use the same executable;
the separate release workflow builds its own candidate once, then shares that
checksummed executable between its three native browser jobs. On an isolated CI
worker with Node 24, Firefox, WebKitWebDriver and Xvfb installed, run the exact
commands above (for WebKitGTK use `xvfb-run -a` or equivalent isolated display).
These are automated assertions and do not require a reviewer to view the UI.
The map drawer controls, unambiguous historical time, map zone picker, and
Data explorer filter persistence (#407–#410) remain separate acceptance
issues; running these smokes does not close those issues.

## Installation, data, rights and intentional publish

- Verify final candidate's full required CI and trusted, revision-labelled
  native container smoke. Compare source/SDK/SQLx drift, dependencies/security
  review and third-party notices against the actual image. Use only its tested
  OCI digest; don't rebuild a different image after approval. Verify exact
  image/source and legal artifact linkage (#377) and source catalogue (#371).
  Any unresolved source rights or access question must remain restricted or
  receive documented resolution, not be waived by the catalogue or by a token.
- Verify owner-only installation following [private live](private-live.md),
  [container persistence](container-persistence.md) and access instructions.
  Use a disposable dedicated volume and no source contact, no production data.
  Test previous published tag installation, backup from SQLite's supported
  backup mechanism, upgrade to the exact candidate (migrations/ownership), restart
  and offline/readiness/API behavior. Demonstrate rollback by restoring the
  **pre-upgrade backup into a clean private test volume** and running the
  previous pinned tag/digest. Do not assume an old binary can open a newer
  database. Keep the previous image and verified backup; never copy a running
  database's bare main file, delete its WAL, or point an earlier binary at a
  migrated production database. #374 storage readiness and #375 recovery
  acceptance are release blockers, not substitutes for this image drill.

  For #406, rehearse from the exact published `v0.9.0` (schema 4) and latest
  previous compatible release (for example `v0.10.0`, schema 5) to the exact
  candidate (schema 6 after #439, schema 7 after #452). Pull each **platform manifest digest**
  independently, verify its published CI/revision, and make both Git revisions
  available locally. The reusable rehearsal verifies the pulled image labels,
  known schema lengths and unchanged previously shipped migrations. It expects
  an explicitly selected known schema and refuses a downgrade or unknown
  schema. First run the resource-ownership and no-pull safety self-tests (no
  Docker resources used):

  ```sh
  python3 scripts/test-release-upgrade-rehearsal.py
  python3 scripts/release-upgrade-rehearsal.py \
    --previous-image "$PREVIOUS_IMAGE_BY_DIGEST" \
    --previous-revision "$PREVIOUS_FULL_GIT_SHA" \
    --previous-schema "$PREVIOUS_SCHEMA" \
    --candidate-image "$CANDIDATE_IMAGE_BY_DIGEST" \
    --candidate-revision "$CANDIDATE_FULL_GIT_SHA" \
    --candidate-schema "$CANDIDATE_SCHEMA"
  ```

  Supply full `ghcr.io/mtandersson/control-room@sha256:…` references, not
  mutable tags. The script creates its own labelled, named resources and only invented
  values; no implicit image pulling or network access. Repeat with schema 4
  and the actual latest previous compatible schema; defaults retain the
  earlier schema 4 → 5 rehearsal. Cleanup verifies its unique ownership label
  before deleting any resource. It verifies previous-image historical
  API/export, offline refusal of an older schema, explicit migration and
  backup (or stopped pre-upgrade snapshot for same-schema rehearsal), two
  byte-stable read-only restarts, qualified vs legacy/denied raw values and
  source credit, and rollback into a separate volume while preserving the
  upgraded one until verification. Schema 7 verifies all three explorer sort
  indexes; the previous schema 6 image must restore its retained snapshot.
  For schema 6 or later it also confirms the new
  cooldown table is initially empty, seeds each invented state (known finite
  deadline, known maximum deadline, unresolved reservation with the same
  maximum second but different uncertainty) in a separate disposable stopped
  copy, and verifies exact persistence and unchanged history across two
  offline restarts per state. This is storage evidence, not proof of live
  request behavior or sudden OS/power loss; the separate network-free #439
  gate tests cover request decisions and process-crash/restart behavior. Its temporary private evidence directory records image IDs,
  digests, Git revisions, process exits, API results and snapshot checksums.
  SQLite's consistent snapshots may have different bytes despite identical
  raw logical rows; compare both where appropriate. On failure it preserves
  only its named synthetic volumes and prints their names for investigation;
  verify their recorded ownership label and remove only those test volumes after
  diagnosing them. No production recovery is
  performed. A schema change requires reviewing the fixture and assertions.

  The older v2 recovery/failure path remains required separately, using
  `bash scripts/database-container-smoke.sh "$CANDIDATE_IMAGE_BY_DIGEST"
  "$V08_IMAGE_BY_DIGEST"` with the pinned v0.8.0 image. It includes a deliberately
  full temporary filesystem and rejects an incomplete backup. Local Docker
  storage-driver auto-remove failures must be recorded as infrastructure
  failures (verify actual process exits); they do not waive the ordinary
  hosted container/TLS gates. Re-run both paths for the final exact candidate,
  not merely a representative earlier `latest` image. Record the previous
  compatible digest and the verified recovery point; do not retain a private
  production database in public evidence.
- Record source/date/terms caveats including #377 and #225. In particular
  review [source rights](provider-rights.md), [public-release review](public-release-review.md)
  and the in-app Sources catalogue. The owner is responsible for credentials,
  private deployment boundary, provider terms, and private storage/exports and
  backups. No actual observations are published with the source code or image.
- Recheck open release blockers, approve the final candidate and documented
  acceptance limitations, then intentionally approve the 1.0 SemVer/changelog
  and tag. Do not bump/tag merely because the normal rolling `latest` build
  succeeds. Confirm the final versioned image matches the approved revision and
  digest and previous tagged rollback image remains available. The final
  acceptance issue (#380) stays open until these gates pass or are explicitly
  accepted, with evidence and intentional release approval.
