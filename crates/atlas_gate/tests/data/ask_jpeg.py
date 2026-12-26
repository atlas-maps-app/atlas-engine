"""Asks macOS's own sips to pack a picture as JPEG, and prints its streams as lines of text.

    python3 -I ask_jpeg.py > jpeg.txt

The picture is 64 x 48 cells of colours that follow from a formula, so whoever unpacks the streams knows what has to come out, but for what
JPEG loses (`tests/photo.rs`). As in a TIFF file it is cut into tiles, here of 16 x 16 cells, and each is a stream of its own. The tables that
all of them have are printed once, as the first stream. What sips says of itself and of the size on paper is left out, and that every line of
blocks begins anew: a tile has only one."""

import os
import struct
import subprocess
import sys
import tempfile

WIDE, HIGH, SIDE = 64, 48, 16


def colour(x, y):
    """Slopes of light and of colour, with an edge in them."""
    step = 60 if x + y > 70 else 0
    return bytes([40 + 2 * x + step, 200 - 3 * y, 90 + x + y - step // 2])


def ask(cells):
    """The parts of the stream for so many cells, and what comes behind them."""
    folder = tempfile.mkdtemp()
    plain, packed = os.path.join(folder, "plain.bmp"), os.path.join(folder, "packed.jpg")
    with open(plain, "wb") as file:
        file.write(b"BM" + struct.pack("<IHHI", 54 + len(cells), 0, 0, 54))
        # (With a height below 0 the uppermost line comes first.)
        file.write(struct.pack("<IiiHHIIiiII", 40, SIDE, -SIDE, 1, 24, 0, len(cells), 2835, 2835, 0, 0) + cells)
    how = ["-s", "format", "jpeg", "-s", "formatOptions", "90"]
    subprocess.run(["sips", *how, plain, "--out", packed], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    with open(packed, "rb") as file:
        data = file.read()
    parts, at = [], 2
    while not parts or parts[-1][1] != 0xDA:
        assert data[at] == 0xFF
        long = 2 + struct.unpack(">H", data[at + 2 : at + 4])[0]
        parts.append(data[at : at + long])
        at += long
    return parts, data[at:]


def main():
    shared, streams = None, []
    for top in range(0, HIGH, SIDE):
        for left in range(0, WIDE, SIDE):
            cells = b"".join(colour(left + i % SIDE, top + i // SIDE)[::-1] for i in range(SIDE * SIDE))
            parts, rest = ask(cells)
            tables = b"".join(part for part in parts if part[1] in (0xDB, 0xC4))
            assert shared in (None, tables)
            shared = tables
            assert all(part[1] in (0xDB, 0xC4, 0xC0, 0xDA, 0xDD, 0xE0, 0xE1, 0xED) for part in parts)
            streams.append(b"\xff\xd8" + b"".join(part for part in parts if part[1] in (0xC0, 0xDA)) + rest)
    print("# Written by ask_jpeg.py with macOS's sips: the tables, and tile by tile.")
    print((b"\xff\xd8" + shared + b"\xff\xd9").hex())
    for stream in streams:
        print(stream.hex())


main()
