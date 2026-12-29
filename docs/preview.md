# Synthetic dashboard preview

`images/demo-europe.webp` is an unretouched viewport capture of the default
web application at revision `f02a9722b6c998823bce28c21056166363c539fb`.
The map and chart are rendered by the app; the image contains generated demo
values only. No provider data, database, external tile service, browser chrome,
or optional PMTiles archive is included.

To reproduce the view:

1. Check out the revision above and build the frontend and Rust executable as
   described in the [README](../README.md).
2. Start the server on loopback with only `CONTROL_ROOM_BIND=127.0.0.1:8080`
   configured; leave all history, collection and basemap options unset. Open
   `http://127.0.0.1:8080/` in a fresh Chromium profile, without query parameters.
3. Set a 1600 × 1460 CSS-pixel viewport at device scale factor 1. Wait until
   the default SE4, 15 January 2026 synthetic view, the Europe map and the
   price chart have loaded. The chart contains 192 native example intervals
   (including unpublished intervals); the dashboard has 53 zone rows and 100
   illustrative border pairs. No historical-observation button or local OSM
   context should be present. The map shows its geometry credit.
4. Capture the viewport as WebP (Chromium DevTools Protocol
   `Page.captureScreenshot`, `format: "webp"`, `quality: 90`). Visual output
   can vary with Chromium, available fonts and graphics implementation.

The capture was made with a fresh headless Chromium profile, restricted to
loopback (software WebGL), and verified to make no external HTTP requests.
The screenshot is 1600 × 1460 pixels and 159,838 bytes. The approximate
geometry from [Electricity Spot](https://electricity-spot.com/data#the-boundaries-and-why-they-exist)
and [Natural Earth](https://www.naturalearthdata.com/) is used under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), with application
styling, colours and flow annotations. See [geometry provenance](data-sources.md)
and the map attribution in the capture. The synthetic values do not represent
actual electricity-market observations.
