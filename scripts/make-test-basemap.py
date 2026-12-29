#!/usr/bin/env python3
"""Generate a tiny PMTiles v3 archive with invented vector shapes (testing only).

No network, source imagery, OSM data or other third-party content is used.
The output is deliberately unsuitable for an actual geographic basemap.
"""
import argparse
import json
from pathlib import Path
import struct


def varint(number):
    out = bytearray()
    while number > 127:
        out.append((number & 127) | 128)
        number >>= 7
    out.append(number)
    return bytes(out)


def field_number(number, value):
    return varint(number << 3) + varint(value)


def field_bytes(number, value):
    return varint((number << 3) | 2) + varint(len(value)) + value


def zigzag(value):
    return (value << 1) ^ (value >> 31)


def polygon_layer(name, points):
    x, y = points[0]
    geometry = [9, zigzag(x), zigzag(y), ((len(points) - 1) << 3) | 2]
    for next_x, next_y in points[1:]:
        geometry.extend([zigzag(next_x - x), zigzag(next_y - y)])
        x, y = next_x, next_y
    geometry.append(15)
    feature = field_number(3, 3) + field_bytes(4, b''.join(map(varint, geometry)))
    layer = field_bytes(1, name.encode()) + field_bytes(2, feature) + field_number(5, 4096) + field_number(15, 2)
    return field_bytes(3, layer)


def fixture():
    # One world tile, zoom 0. Both shapes are entirely invented.
    tile = polygon_layer('earth', [(1900, 900), (2400, 900), (2400, 1800), (1900, 1800)])
    tile += polygon_layer('water', [(2080, 1000), (2110, 1000), (2110, 1600), (2080, 1600)])
    directory = b''.join(map(varint, [1, 0, 1, len(tile), 1]))
    metadata = json.dumps({'name': 'Synthetic test geometry only', 'vector_layers': [{'id': name, 'fields': {}} for name in ['earth', 'water']]}, separators=(',', ':')).encode()
    header = bytearray(127)
    header[:8] = b'PMTiles\x03'
    metadata_start = 127 + len(directory)
    tile_start = metadata_start + len(metadata)
    struct.pack_into('<11Q', header, 8, 127, len(directory), metadata_start, len(metadata), tile_start, 0, tile_start, len(tile), 1, 1, 1)
    header[96:102] = bytes([1, 1, 1, 1, 0, 0])
    struct.pack_into('<4i', header, 102, -1800000000, -850000000, 1800000000, 850000000)
    return bytes(header) + directory + metadata + tile


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('output', type=Path)
    args = parser.parse_args()
    args.output.write_bytes(fixture())
