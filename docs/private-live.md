# Private live view (SE1–SE4)

Real values for the person running the instance. Off by default, never public.

```sh
CONTROL_ROOM_ENABLE_PRIVATE_LIVE=1 cargo run --locked
```

In a container, where the server must bind `0.0.0.0`, publish the port on
loopback only and state that you restrict access yourself:

```sh
docker run --rm -p 127.0.0.1:8080:8080 \
  -e CONTROL_ROOM_ENABLE_PRIVATE_LIVE=1 \
  -e CONTROL_ROOM_PRIVATE_LIVE_ALLOW_REMOTE=1 \
  control-room:demo
```

`ALLOW_REMOTE` removes the loopback bind check only. The route still answers
requests for `localhost`, `127.0.0.1` or `::1` and nothing else, so a LAN name or
address is refused. There is no authentication, so keep the port on loopback.

## Sources

| Value | Source | Notes |
| --- | --- | --- |
| Day-ahead price | Rebase Grid API (ENTSO-E); elprisetjustnu.se if that fails | Not licensed for republication |
| Consumption | Rebase Grid API (ENTSO-E actual total load) | Newest quarters may be revised |
| Physical flow | Svenska kraftnät datastore | CC BY 4.0; delayed by some hours |
| Monthly consumption | Statistics Sweden (SCB), TAB78 | CC0; about two months behind |
| Maximum exchange | JAO Nordic publication tool | Flow-based: per connection, not simultaneous, not additive |

No key is required. `CONTROL_ROOM_REBASE_GRID_KEY` optionally sends a free Grid
API key, to `grid.rebase.energy` only. A Rebase *platform* key is a different
credential and is rejected by the Grid API.

## Behaviour and limits

- Sources are fetched when the page asks, at most once every five minutes, into
  memory. Nothing is written to disk and there is no history beyond the fetched
  window.
- Each source fails on its own. An earlier value is kept and marked stale;
  synthetic values are never substituted.
- Access is checked against a separate rights registry whose grants are
  restricted to the local owner. Anonymous (public) viewers are denied, and the
  mode cannot be combined with the public history API. The review expires after
  90 days, after which the sources show as unavailable until re-reviewed.
- "Spot value" is price × consumption for the same interval, not a household bill.
