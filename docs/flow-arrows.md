# Arrows and zone names on the live map

Every border has its own arrow, and a zone's name and price can be moved. Both
are in
[`frontend/src/dashboard/assets/flow-arrows.json`](../frontend/src/dashboard/assets/flow-arrows.json).
The file is compiled into the app, so a change takes effect after a new build.

## Move them on the map

```sh
just arrows
```

This opens an editor at <http://127.0.0.1:5174/>. It is a program of its own that
runs from a checkout; the app neither links to it nor contains it. The Rust
server is not needed. It draws the map with the app's own code, but with invented
prices and flows. Without `just`, run `npm run arrows --prefix frontend`.

- Drag an arrow to move all of it. Drag its figure, or a zone's name, to move
  only that.
- Click an arrow to see its points. Drag a yellow point to move it, and drag a
  `+` to bend the arrow there. An arrow can have any number of bends.
  Double-click a bend, or press Delete on it, to remove it.
- Arrow keys move the focused point, figure or name by one pixel, ten with Shift.
- The list also reaches names and arrows that are hidden at the current zoom.
- **Reverse flows** shows the arrows in the other direction. **Use automatic
  place** takes the chosen arrow or name out of the file.
- Ctrl+Z undoes. **Save** or Ctrl+S writes the file. If something else has
  changed the file in the meantime, nothing is saved.

A running `just dev` shows the saved positions at once. Otherwise build the app
again. Commit the file to keep the change.

## The file

One line in `borders` is one border:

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

One line in `zones` is one moved name, centred on `at`. A zone that is not listed
keeps the position from the zone catalogue:

```json
{"zone":"SE3","at":[15.2,59.4]}
```

`npm run check --prefix frontend` checks the types, and
`node --test tests/flow-layout.test.mjs` (from `frontend/`) checks that every
line is a known border or zone, listed once, with coordinates in range.
