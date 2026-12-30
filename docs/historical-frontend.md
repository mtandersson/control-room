# Explicit historical observation view

The synthetic dashboard is always separate from stored provider observations. When the rights-gated read adapter is explicitly enabled, `/api/v1/persisted/capabilities` advertises authorized series and retained interval bounds. The user can choose **Historical observations** to enter a separate read-only view. A server without that route or any authorized capability continues to offer the synthetic demo; a history-specific URL on that server explicitly reports unavailability instead of showing invented values in the historical view.

The history view displays **historical observations, not live data**. Price, generation, forecast and other unavailable metrics are never populated with demo substitutes. The user selects one physical-flow series/source at a time; the Nordic map shows that provider's adjacent observed borders, not a combination of overlapping provider feeds. Geographic boundaries remain approximate and the arrow widths describe signed net flow, not cable routes. Missing readings remain missing, true zeros are distinct, and last-known prior values appear separately in the table, never on the map in place of the selected interval.

## Individually measured interconnector history

With the separately enabled named-link catalog, the historical view groups
the eight reviewed NESO series into the explicit 2026 archive and rolling
daily products from the authorized capability metadata. The archive's
expected 21-day delay and the preliminary daily product's conservative
one-day expected delay are not guarantees or live data. The user chooses
one named link for its native 30-minute chart, while the map and table
show the selected product's eligible individual link readings. Other
products never fill a missing interval. Named link labels, canonical
endpoints, signed MW, GB measurement end, product/source credit, native
period, quality and age are explicit. No physical border total is
asserted or calculated.

The named view starts in Europe, with the original Nordic view retaining its
geography. DK1 and NO2 use history-only geometric aliases `DK_1` and
`NO_2`; displayed source identities stay canonical. Representative zone
points are geography only, not cable/meter locations. Parallel named links
have distinct series IDs and separate schematic lanes with sign-independent
offsets. The actively selected link label takes precedence at crowded zooms;
all signed individual values remain in the readable table. No price,
forecast or demo flow is synthesized, and selecting a historical source
does not initiate source collection.

Delivery time is explicitly selected in UTC and formatted in CET/CEST for display. The capability response supplies an observation knowledge time and reported interval bounds (including explicit missing readings, not necessarily continuous history). The view starts from a latest reported past interval when available; these timestamps do not imply real-time data availability. Earlier or later intervals can be selected at native resolution. Revisions known at the capability cutoff are used consistently. **Refresh retained observations** explicitly obtains a new cutoff and re-reads the same selected physical series and delivery interval; it does not jump to the latest observation. **Latest reported interval** is the separate action for that. Pending responses from an earlier cutoff or selection cannot overwrite the refreshed view. Failed or denied refreshes fail closed, and a removed series is not replaced with another source. If an authorized catalog is mounted but initially has no retained interval bounds, the historical view waits without requesting observations or displaying generated values. The client rechecks availability every 15 seconds (at most 20 automatic checks, each request bounded to 10 seconds) until bounds appear, a check fails or the app is closed; explicit refresh remains available. No automatic polling occurs for an absent or all-denied catalog or after reported bounds appear. Bounds may include explicitly missing intervals and do not establish that any particular value is measured. The view is still historical, not live. The 6-hour and 24-hour signed-flow charts query aligned native UTC intervals; a 24-hour five-minute series may require two bounded history pages. The API's `next_from` is followed only within the original time window and knowledge cutoff.

Source attribution/licence, quality, published/first-seen timestamps, age at the knowledge cutoff and expected delay are explicit. Source coverage and access can change, and failed or denied requests produce unavailable results. The view is informational and is not for operational or safety-critical decisions. No upstream network fetches, deployment or new data rights are introduced by this frontend.

## Reproducible browser regression

CI runs the Chromium regression with Node 24 and the actual built frontend plus
the Rust history router. Run locally after building the frontend:

```sh
npm ci --prefix frontend
npm run build --prefix frontend
CHROMIUM_BIN=chromium cargo test --locked --test history_browser -- --ignored --nocapture
```

Set `CHROMIUM_BIN=google-chrome` when using Google Chrome. The disposable CI
runner may set `HISTORY_CHROME_NO_SANDBOX=1` if its container prevents Chromium's
normal sandbox; leave it unset on ordinary hosts. The test binary constructs a
temporary SQLite database exclusively from invented readings and test-only
grants. Exact pilot IDs exercise the browser contract, but the values and
credits are explicitly invented; the production binary and Docker image cannot
create this fixture. A separate denied router uses the same database with no
rights, and an unconfigured router never mounts persisted routes. Additional named-only and combined catalog routers use the same test-only data and grants. Two further isolated catalogs exercise initially empty and newly retained observations using an invented-only test Store; the mutator exists only in the integration test. All seven are
loopback-only and shut down after testing; no provider credentials, external
network requests or real measurements are needed. Chromium readiness uses one
40-second monotonic limit for the temporary port file, local DevTools tab and
WebSocket handshake. A child spawn/exit/close failure interrupts readiness
promptly with a bounded, redacted diagnostic; no failed startup is treated as
a passing UI test.

The regression verifies native 5-, 15- and 30-minute chart behavior/pagination, documented
DST-gap status and its public evidence link (not fetched), the absence of map
values for a gap, prior readings kept separate, source selection, restored
URLs, mobile layout, denied and absent catalog behavior. Invented parallel named links exercise separate lanes and signed values, GB metering-end and source credits, archive/daily product selection/delay and authorized empty series after a partial import, named-only Europe and combined Nordic switching, and no demo snapshot or price-series requests in either historical view. The collecting-store fixture verifies bounded availability polling, an authorized empty state with no chart, explicit refresh retaining both selected series and delivery time across a corrected observation and new later interval, stale earlier cutoff responses ignored, and explicit latest-interval selection.
