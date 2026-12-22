"""Writes zlib.txt: what the original zlib compresses, and what it says when a
single bit of that is wrong. Run it only to change the cases:

    python3 crates/atlas_gate/tests/data/ask_zlib.py > crates/atlas_gate/tests/data/zlib.txt

A line is: `raw` or `zlib` (the wrapping), a name, the stream in hexadecimal,
the size and the FNV-1a sum of what it stands for, and, unless `-`, how many of
the streams with one bit turned over are accepted, and the sum of all verdicts
(8 bytes each: 0 for a refusal, else the sum of the output, plus the bytes read).
"""
import random
import zlib

U64 = 0xFFFF_FFFF_FFFF_FFFF


def fnv(data, h=0xCBF29CE484222325):
    for byte in data:
        h = (h ^ byte) * 0x100000001B3 & U64
    return h


def verdict(stream, wrapped):
    d = zlib.decompressobj(15 if wrapped else -15)
    try:
        out = d.decompress(stream)
    except zlib.error:
        return 0
    # The gate takes a wrapped stream only if nothing follows it.
    if not d.eof or (wrapped and d.unused_data):
        return 0
    return fnv(out) + len(stream) - len(d.unused_data) & U64 or 1


def case(name, data, level=6, strategy=zlib.Z_DEFAULT_STRATEGY, window=15, flushes=(), wrapped=False):
    c = zlib.compressobj(level, zlib.DEFLATED, window if wrapped else -window, 9, strategy)
    stream, done = b"", 0
    for at, how in flushes:
        stream += c.compress(data[done:at]) + c.flush(how)
        done = at
    stream += c.compress(data[done:]) + c.flush()
    verdicts = "- -"
    if len(stream) <= 420:
        said = []
        for bit in range(8 * len(stream)):
            wrong = bytearray(stream)
            wrong[bit // 8] ^= 1 << bit % 8
            said.append(verdict(bytes(wrong), wrapped))
        verdicts = f"{sum(v != 0 for v in said)} {fnv(b''.join(v.to_bytes(8, 'little') for v in said)):016x}"
    print("zlib" if wrapped else "raw", name, stream.hex() or "-", len(data), f"{fnv(data):016x}", verdicts)


r = random.Random(1951)
words = b"way node relation highway=residential name=Main Street lanes=2 oneway=yes building=house ".split()
text = b" ".join(r.choice(words) for _ in range(90))
noise = bytes(r.randrange(256) for _ in range(200))
# Numbers of times that make each byte's code one bit longer than the last's, up
# to the 15 bits there are.
times = [1, 1]
while len(times) < 17:
    times.append(times[-1] + times[-2])
skewed = b"".join(bytes([byte]) * n for byte, n in enumerate(times))
skewed = bytes(r.sample(skewed, len(skewed)))
steps = b"".join((1000 * i + r.randrange(20)).to_bytes(4, "little") for i in range(60))

print("# Written by ask_zlib.py with zlib", zlib.ZLIB_RUNTIME_VERSION)
case("nothing", b"")
case("one-byte", b"a")
case("text", text)
case("text-fast", text, level=1)
case("text-stored", text[:150], level=0)
case("text-fixed-codes", text, strategy=zlib.Z_FIXED)
case("text-without-repetitions", text, strategy=zlib.Z_HUFFMAN_ONLY)
case("text-small-window", text * 3, window=9)
case("runs", b"a" * 700 + b"b" * 3 + b"ab" * 400 + b"abc" * 300, strategy=zlib.Z_RLE)
case("noise", noise)
case("zeros", bytes(100_000))
case("steps", steps, level=9)
case("long-codes", skewed, strategy=zlib.Z_HUFFMAN_ONLY)
case("flushed", text, flushes=[(40, zlib.Z_SYNC_FLUSH), (90, zlib.Z_FULL_FLUSH), (91, zlib.Z_PARTIAL_FLUSH), (91, zlib.Z_SYNC_FLUSH)])
case("far-back", noise * 2 + bytes(32_300) + noise)
case("text", text, wrapped=True)
case("text-small-window", text, window=9, wrapped=True)
case("nothing", b"", wrapped=True)
case("noise", noise, level=0, wrapped=True)
# The most a checksum has to add up.
case("ones", b"\xff" * 20_000, wrapped=True)
