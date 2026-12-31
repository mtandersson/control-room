"""Build frontend/src/dashboard/assets/zones.geojson and zones-detail.geojson.

Coasts and national borders come from Natural Earth 1:10m, so neighbours share
one line. The lines between zones inside one country come from Electricity
Spot's outlines, which are drawn to about 8 km.

Needs Python with shapely and pyshp, and Node for mapshaper.

  1. Download https://electricity-spot.com/data/zones.geojson
  2. Download and unpack
     https://naciscdn.org/naturalearth/10m/cultural/ne_10m_admin_0_map_subunits.zip
  3. python3 scripts/make-zones.py zones.geojson ne_10m_admin_0_map_subunits.shp \\
       frontend/src/dashboard/assets/zones.geojson
"""
import json, os, subprocess, sys, tempfile, shapefile
from shapely.geometry import shape, mapping, Point, Polygon, MultiPolygon
from shapely.ops import unary_union

src, ne, out = sys.argv[1:4]
old = json.load(open(src))
r = shapefile.Reader(ne)
units = {rec['SU_A3']: shape(s.__geo_interface__).buffer(0) for rec, s in zip((x.as_dict() for x in r.records()), r.shapes())}
U = lambda *ids: unary_union([units[i] for i in ids])
countries = {
    'AT': ['AUT'], 'BE': ['BFR', 'BWR', 'BCR'], 'BG': ['BGR'], 'CH': ['CHE', 'LIE'], 'CY': ['CYP'], 'CZ': ['CZE'],
    'DE_LU': ['DEU', 'LUX'], 'DK': ['DNK', 'DNB'], 'EE': ['EST'], 'ES': ['ESX', 'ESI'], 'FI': ['FIN'],
    'FR': ['FXX', 'FXC'], 'GB': ['ENG', 'SCT', 'WLS'], 'GR': ['GRC'], 'HR': ['HRV'], 'HU': ['HUN'],
    'IE_SEM': ['IRL', 'NIR'], 'IT': ['ITX', 'ITY', 'ITD', 'ITP', 'ITI'], 'LT': ['LTU'], 'LV': ['LVA'], 'MT': ['MLT'],
    'NL': ['NLX'], 'NO': ['NOW'], 'PL': ['POL'], 'PT': ['PRX'], 'RO': ['ROU'], 'SE': ['SWE'], 'SI': ['SVN'],
    'SK': ['SVK'], 'AL': ['ALB'], 'BA': ['BHF', 'BIS', 'BHB'], 'ME': ['MNE'], 'MK': ['MKD'], 'RS': ['SRS', 'SRV'],
    'XK': ['KOS'], 'MD': ['MDA'], 'UA': ['UKR'], 'TR': ['TUR'], 'IS': ['ISL'],
}
before = {f['properties']['zone']: shape(f['geometry']).buffer(0) for f in old['features']}
polys = lambda g: [p for p in getattr(g, 'geoms', [g]) if isinstance(p, Polygon) and not p.is_empty]

# Islands that no outline covers and that are not nearest to their own zone.
ISLANDS = {(11.41, 54.8): 'DK_2'}  # Lolland

shapes = {}
for code, ids in countries.items():
    land = U(*ids)
    zones = [z for z in before if z == code or z.startswith(code + '_') and code in ('DK', 'NO', 'SE', 'IT')]
    assert zones, code
    if len(zones) == 1:
        shapes[zones[0]] = land
        continue
    taken = Polygon()
    for z in zones:
        shapes[z] = land.intersection(before[z]).difference(taken)
        taken = taken.union(shapes[z])
    # Land that no outline covers goes to the zone it touches most, or the nearest.
    for part in polys(land.difference(taken)):
        ring = part.buffer(0.01)
        if any(part.contains(Point(p)) for p in ISLANDS):
            best = next(ISLANDS[p] for p in ISLANDS if part.contains(Point(p)))
            shapes[best] = shapes[best].union(part)
            continue
        best = max(zones, key=lambda z: (ring.intersection(shapes[z]).area, -part.distance(before[z])))
        shapes[best] = shapes[best].union(part)

features = []
for f in old['features']:
    z = f['properties']['zone']
    parts = polys(shapes[z])
    biggest = max(p.area for p in parts)
    # Islets and slivers too small to see even zoomed in.
    parts = [p for p in parts if p.area > min(0.003, biggest / 2)]
    features.append({'type': 'Feature', 'properties': f['properties'], 'geometry': mapping(MultiPolygon(parts))})
# mapshaper drops everything but the features.
notes = {k: v for k, v in old.items() if k not in ('type', 'features')}
with tempfile.TemporaryDirectory() as work:
    full = os.path.join(work, 'full.geojson')
    with open(full, 'w') as file:
        json.dump({'type': 'FeatureCollection', 'features': features}, file)
    # The overview and, for a closer look, the same outlines with more points.
    for path, interval, precision, size in (
            (out, 1500, 0.001, '1.5 km'), (out.replace('.geojson', '-detail.geojson'), 300, 0.0001, '300 m')):
        small = os.path.join(work, 'small.geojson')
        # Simplifies a shared line once, so neighbours stay joined.
        subprocess.run(['npx', '--yes', 'mapshaper@0.6.121', '-i', full, 'snap', '-simplify', f'interval={interval}',
                        'keep-shapes', '-clean', 'gap-fill-area=20km2', '-o', 'force', f'precision={precision}', small], check=True)
        notes['caveat'] = (f'Modified by Control-Room: coasts and national borders from Natural Earth 1:10m, simplified to {size}. '
                           'Lines between zones inside one country keep the source accuracy of about 8 km.')
        with open(path, 'w') as file:
            json.dump({'type': 'FeatureCollection', **notes, 'features': json.load(open(small))['features']}, file,
                      separators=(',', ':'), ensure_ascii=False)
