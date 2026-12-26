"""Asks macOS's own tiffutil, which has libtiff in it, to pack a picture as LZW, and prints the stream of that as a line of text.

    python3 -I ask_lzw.py > lzw.txt

What it packs is a tile of 64 x 64 heights that follow from a formula, so whoever unpacks the stream knows what has to come out
(`tests/survey.rs`). For tiffutil that is a picture of one byte for each cell. It tells a cell by how much it is more than the one to
the left of it (predictor 2). So a cell here has the sum of all bytes up to it in its row, and what is packed are the bytes."""

import os
import struct
import subprocess
import sys
import tempfile

WIDE, HIGH = 128, 128


def picture():
    """Hills with some noise on them, then steps."""
    heights, x = [], 1
    for i in range(WIDE * HIGH // 4):
        x = (x * 1103515245 + 12345) & 0x7FFFFFFF
        heights.append((i * i >> 9) / 8 + (x >> 16 & 1023) / 64 if i < 2560 else 100.0 * (i >> 8))
    out = bytearray(struct.pack("<4096f", *heights))
    for i in range(len(out)):
        out[i] = (out[i] + (out[i - 1] if i % WIDE else 0)) & 0xFF
    return bytes(out)


def main():
    cells = picture()
    tags = [(256, 3, WIDE), (257, 3, HIGH), (258, 3, 8), (259, 3, 1), (262, 3, 1)]
    tags += [(273, 4, 8 + 2 + 12 * 9 + 4), (277, 3, 1), (278, 4, HIGH), (279, 4, len(cells))]
    folder = tempfile.mkdtemp()
    plain, packed = os.path.join(folder, "plain.tif"), os.path.join(folder, "packed.tif")
    with open(plain, "wb") as file:
        file.write(b"II*\0" + struct.pack("<IH", 8, len(tags)))
        file.write(b"".join(struct.pack("<HHII", tag, kind, 1, value) for tag, kind, value in tags) + bytes(4) + cells)
    subprocess.run(["tiffutil", "-lzw", plain, "-out", packed], check=True, stdout=sys.stderr, stderr=sys.stderr)
    with open(packed, "rb") as file:
        data = file.read()
    assert data[:4] == b"MM\0*"
    at = struct.unpack(">I", data[4:8])[0]
    found = {}
    for i in range(struct.unpack(">H", data[at : at + 2])[0]):
        tag, kind, count = struct.unpack(">HHI", data[at + 2 + 12 * i :][:8])
        found[tag] = struct.unpack(">HH" if kind == 3 else ">I", data[at + 10 + 12 * i :][:4])[0]
        assert count == 1 or tag not in (259, 273, 278, 279, 317)
    assert (found[259], found[278], found[317]) == (5, HIGH, 2)
    print("# Written by ask_lzw.py with macOS's tiffutil.")
    print(data[found[273] :][: found[279]].hex())


main()
