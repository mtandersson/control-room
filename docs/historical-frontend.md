# Explicit historical observation view

The synthetic dashboard is always separate from stored provider observations. When the rights-gated read adapter is explicitly enabled, `/api/v1/persisted/capabilities` advertises authorized series and retained interval bounds. The user can choose **Historical observations** to enter a separate read-only view. A server without that route or any authorized capability continues to offer the synthetic demo; a history-specific link on that server explicitly reports unavailability instead of showing invented values in the historical view.

The history view displays **historical observations, not live data**. Price, generation, forecast and other unavailable metrics are never populated with demo substitutes. The user selects one physical-flow series/provider at a time; the map shows that provider's adjacent observed borders, not a combination of overlapping provider feeds. Geographic boundaries remain approximate and the arrow widths describe signed net flow, not cable routes. Missing readings remain missing, true zeros are distinct, and last-known prior values appear separately in the table, never on the map in place of the selected interval.

Delivery time is explicitly selected in UTC and formatted in CET/CEST for display. The capability response supplies an observation knowledge time and reported interval bounds (including explicit missing readings, not necessarily continuous history). The view starts from a latest reported past interval when available; these timestamps do not imply real-time data availability. Earlier or later intervals can be selected at native resolution. Revisions known at the capability cutoff are used consistently, and refreshing the page obtains a new cutoff. The 6-hour and 24-hour signed-flow charts query aligned native UTC intervals; a 24-hour five-minute series may require two bounded history pages. The API's `next_from` is followed only within the original time window and knowledge cutoff.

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
rights, and an unconfigured router never mounts persisted routes. All three are
loopback-only and shut down after testing; no provider credentials, external
network requests or real measurements are needed. Chromium readiness uses one
40-second monotonic limit for the temporary port file, local DevTools tab and
WebSocket handshake. A child spawn/exit/close failure interrupts readiness
promptly with a bounded, redacted diagnostic; no failed startup is treated as
a passing UI test.

The regression verifies native 5- and 15-minute chart pagination, documented
DST-gap status and its public evidence link (not fetched), the absence of map
values for a gap, prior readings kept separate, source selection, restored
URLs, mobile layout, denied and absent catalog behavior, and no demo snapshot
or price-series requests in the persisted view.
