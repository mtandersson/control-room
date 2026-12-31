# Implementation roadmap

This is a plan, not a claim that the features exist. Each issue should produce a reviewed PR with explicit acceptance tests; keep the single-process architecture. Cross-cutting constraints: no personal configuration or credentials in Git, no unlicensed data fixtures, no fake real-time values.

Decided 30 December 2026: the app stays private. The public parts of steps 5 and 7, built for a few physical flow series, were removed again; real values are shown in the [private live view](private-live.md). The synthetic demo that steps 3, 4 and 6 describe was removed on 31 December 2026.

## Phase 0 – Foundation

1. Initialise Rust application, embedded frontend, lockfiles, CI and one-container smoke test.
2. Typed zones, borders, series, timestamps and observation model; SQLite migrations and repository tests.
3. Source rights registry, safe configuration, redaction and synthetic data provider. Confirm code licence separately before accepting external contributions.

## Phase 1 – Nordic vertical slice

4. Interactive MapLibre view and licensed geometry package (SE3 / SE4 / DK2 focus); provenance, flow direction, accessible tables, selectable text and replay controls using synthetic data.
5. Two actual physical-flow adapters: Svk historical, Energinet preliminary. Validate independent measurement times, sign, Bornholm aggregation and interval semantics against authoritative sources; stale and missing behavior. No speculation about physical line paths.
6. Price source feasibility/rights decision, then credentialed lawful day-ahead adapter and published-future display for applicable zones. Synthetic price demo until a suitable source is cleared.

## Phase 2 – Europe and history

7. Bounded history/coverage API and resumable backfill, revision retention and optional historical as-of view.
8. Add broader ENTSO-E eligible flows and permitted price source coverage; optional Fingrid/Rebase adapters, explicit license/limit checks. Avoid silent substitution of stale/estimated aggregates.
9. Polish responsive dashboard, chart interactions and shared timeline. Rich optional OSM/PMTiles basemap; attribution and local fallback.
10. Reliability, container image, backups, restore, documented setup, measured performance and public-data security gates. Release after explicit real-source validity checks.

## Phase 3 – Optional later

- [Optional forecast research](forecast-research.md): validated forecasts beyond auction horizon, with model/version, issue time, uncertainty and out-of-sample comparison; not merged with day-ahead prices.
- Historical production mix and energy transition charts, expanded capacity and scheduled-exchange layers.
- Add source adapters in response to clear coverage/rights requirements, not speculative infrastructure.

Every stage should be reviewable in small PRs, use a deterministic fake clock and synthetic fixtures, and keep public release of data gated by source rights. A single Nordic vertical slice is the first target; Europe expansion follows the validated contract.
