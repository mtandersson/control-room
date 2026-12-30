# Flow arrows on the live map

Every border has its own arrow, placed by hand in
[`frontend/src/dashboard/assets/flow-arrows.json`](../frontend/src/dashboard/assets/flow-arrows.json).
The file is compiled into the app, so a change takes effect after a new build.

One line is one border:

```json
{"a":"DE_LU","b":"NO_2","path":[[8.6,54.2],[6.9,55.9],[6.9,57.9]]}
```

- `a` and `b` are the zone ids of the map geometry, in alphabetical order. The
  spelling varies (`SE_1`, `SE3`, `DK_1`, `DK2`, `DE_LU`), so copy it from a
  line that already has the zone.
- `path` is a list of `[longitude, latitude]` points from `a` to `b`. Note the
  order: longitude first. Two points give a straight arrow, more points bend it,
  which is how sea cables keep clear of land.
- `label` is optional, one `[longitude, latitude]` for the figure. Without it
  the figure sits halfway along the line.

The head follows the measured direction, so a path never has to be turned when
the power flows from `b` to `a`. A short arrow is stretched when the map is
zoomed out. A border that is missing from the file gets an automatic arrow, so
adding a new one is optional.

`npm run check --prefix frontend` checks the types, and
`node --test tests/flow-layout.test.mjs` (from `frontend/`) checks that every
line is a known border, listed once, with coordinates in range.
