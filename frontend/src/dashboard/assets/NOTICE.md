# Bidding-zone geometry

`zones.geojson` is a modified version of [Electricity Spot's European electricity bidding zones](https://electricity-spot.com/data/zones.geojson), obtained 29 December 2026 (source SHA-256 `bd98072500ff0ddc1b50f0ee59842a8ff7d1b3e78a915c364af7b524a2a19896`). Control-Room replaced coasts and national borders with [Natural Earth](https://www.naturalearthdata.com/) 1:10m map subunits (public domain), so neighbouring zones share one line, and simplified the result to 1.5 km. `zones-detail.geojson` is the same outlines simplified to 300 m, shown when zoomed in. `scripts/make-zones.py` rebuilds both.

- Copyright/credit: Electricity Spot (https://electricity-spot.com), assembled from Natural Earth (public domain).
- License: [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
- Source and limitations: https://electricity-spot.com/data#the-boundaries-and-why-they-exist
- SHA-256: `046cb5c5df43f4f1164fc94c2fafd28609897fc6f7d1b313fd0416f2a82b69e5`

The lines between zones inside one country keep the source accuracy of about 8 km. Nothing here is a historic zone boundary, an exact grid asset or a cable path. Rendering adds an internal ID mapping and a stylistic overlay. Geometry rights do not grant rights to electricity prices or measurements.
# Lakes and towns

`map-detail.json`, shown when zoomed in, holds lakes and towns from [Natural Earth](https://www.naturalearthdata.com/) 1:10m (public domain). `scripts/make-map-detail.py` rebuilds it.
# NED logo

`ned-logo.svg` is the logo of [Nationaal Energie Dashboard](https://ned.nl), without its editor's metadata. It is not under this project's licence. [NED's terms](https://ned.nl/nl/algemene-voorwaarden) (article 8.2) ask for it wherever its figures are used, and it is shown for that only.
