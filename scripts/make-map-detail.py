"""Build frontend/src/dashboard/assets/map-detail.json: the lakes and towns
that appear when the map is zoomed in.

Needs Python with shapely and pyshp.

  1. Download and unpack, from https://naciscdn.org/naturalearth/10m/
     physical/ne_10m_lakes.zip, physical/ne_10m_lakes_europe.zip and
     cultural/ne_10m_populated_places_simple.zip
  2. python3 scripts/make-map-detail.py DIRECTORY \\
       frontend/src/dashboard/assets/map-detail.json
"""
import json, os, sys, shapefile
from shapely.geometry import shape, box, mapping

source, out = sys.argv[1:3]
# The part of the world that has bidding zones.
AREA = box(-25, 34, 45, 72)
def records(name):
    reader = shapefile.Reader(os.path.join(source, name), encoding='utf-8')
    for row in reader.iterShapeRecords():
        yield {k.lower(): v for k, v in row.record.as_dict().items()}, row.shape

lakes = []
for name in ('ne_10m_lakes', 'ne_10m_lakes_europe'):
    for _, outline in records(name):
        lake = shape(outline.__geo_interface__).buffer(0)
        # About 40 km2 and up.
        if not lake.intersects(AREA) or lake.area < 0.006:
            continue
        lake = lake.simplify(0.005)
        rings = mapping(lake)
        round3 = lambda x: round(x, 3) if isinstance(x, float) else [round3(v) for v in x]
        lakes.append({'type': 'Feature', 'properties': {}, 'geometry': {'type': rings['type'], 'coordinates': round3(rings['coordinates'])}})

# [name, longitude, latitude, population, capital]
places = []
for row, point in records('ne_10m_populated_places_simple'):
    lon, lat = point.points[0]
    capital = row['featurecla'].startswith('Admin-0 capital')
    population = int(row['pop_max'])
    if AREA.contains(shape(point.__geo_interface__)) and (capital or population >= 10_000):
        places.append([row['name'], round(lon, 3), round(lat, 3), population, int(capital)])
places.sort(key=lambda p: (-p[4], -p[3], p[0]))

with open(out, 'w') as file:
    json.dump({'source': 'Natural Earth 1:10m, public domain', 'lakes': {'type': 'FeatureCollection', 'features': lakes}, 'places': places},
              file, separators=(',', ':'), ensure_ascii=False)
