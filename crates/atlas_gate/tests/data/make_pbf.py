"""Writes small.osm.pbf: a few made-up things around the harbour of Tromso, as
the programs around OpenStreetMap write them, packed by the original zlib.

    python3 crates/atlas_gate/tests/data/make_pbf.py crates/atlas_gate/tests/data/small.osm.pbf

Written after fileformat.proto and osmformat.proto of OSM-binary.
"""
import struct
import sys
import zlib


def varint(n):
    n &= 0xFFFF_FFFF_FFFF_FFFF
    out = bytearray()
    while n > 127:
        out.append(n & 127 | 128)
        n >>= 7
    out.append(n)
    return bytes(out)


def signed(n):
    return varint(n << 1 if n >= 0 else (-n << 1) - 1)


def field(number, holds):
    if isinstance(holds, int):
        return varint(number << 3) + varint(holds)
    return varint(number << 3 | 2) + varint(len(holds)) + holds


def deltas(numbers):
    return b"".join(signed(b - a) for a, b in zip([0, *numbers], numbers))


def blob(kind, data):
    body = field(2, len(data)) + field(3, zlib.compress(data, 9))
    head = field(1, kind) + field(3, len(body))
    return struct.pack(">I", len(head)) + head + body


class Texts(list):
    def __init__(self):
        super().__init__([b""])

    def number(self, text):
        text = text.encode()
        if text not in self:
            self.append(text)
        return self.index(text)

    def table(self):
        return field(1, b"".join(field(1, text) for text in self))

    def tags(self, tags):
        return field(2, b"".join(varint(self.number(k)) for k in tags)) + field(3, b"".join(varint(self.number(v)) for v in tags.values()))


header = blob(b"OSMHeader", b"".join([
    field(1, field(1, 37890000000) + field(2, 37930000000) + field(3, 139310000000) + field(4, 139280000000)),
    field(4, b"OsmSchema-V0.6"), field(4, b"DenseNodes"), field(5, b"Sort.Type_then_ID"),
    field(16, b"make_pbf.py"), field(32, 1767225600), field(33, 7), field(34, b"nowhere"),
]))

NODES = [
    (101, 696_489_000, 189_551_000, {}), (102, 696_490_000, 189_551_500, {}),
    (103, 696_490_200, 189_554_000, {}), (104, 696_488_900, 189_553_800, {}),
    (250, 696_500_001, 189_600_002, {"natural": "tree", "height": "4.5"}),
    (9_876_543_210, 696_495_000, 189_570_000, {"name": "Tromsø", "place": "city"}),
]
t = Texts()
tags = b"".join(b"".join(varint(t.number(k)) + varint(t.number(v)) for k, v in n[3].items()) + b"\0" for n in NODES)
info = field(1, bytes([3] * 6)) + field(2, deltas([1767225600] * 6)) + field(3, deltas([5] * 6)) + field(4, deltas([1] * 6)) + field(5, deltas([0] * 6))
dense = field(1, deltas([n[0] for n in NODES])) + field(5, info) + field(8, deltas([n[1] for n in NODES])) + field(9, deltas([n[2] for n in NODES])) + field(10, tags)
nodes = blob(b"OSMData", t.table() + field(2, field(2, dense)))

t = Texts()
house = field(1, 7) + t.tags({"building": "house", "building:levels": "2"}) + field(4, field(1, 1)) + field(8, deltas([101, 102, 103, 104, 101]))
path = field(1, 12) + t.tags({"highway": "footway"}) + field(8, deltas([104, 9_876_543_210]))
ways = blob(b"OSMData", t.table() + field(2, field(3, house) + field(3, path)))

t = Texts()
roles = b"".join(varint(t.number(role)) for role in ["outer", "", "stop"])
site = field(1, 3) + t.tags({"type": "site"}) + field(8, roles) + field(9, deltas([7, 12, 250])) + field(10, bytes([1, 1, 0]))
relations = blob(b"OSMData", t.table() + field(2, field(4, site)) + field(17, 100))

open(sys.argv[1], "wb").write(header + nodes + ways + relations)
