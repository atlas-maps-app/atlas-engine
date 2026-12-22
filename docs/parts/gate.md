# Gate (`atlas_gate`)

The only way in for bytes that come from outside: map data, later pictures,
models and live feeds. A reader takes bytes that are in memory and returns
values the engine can rely on, or refuses and says where and why. It does not
open files or connections (`e2e_the_program_reaches_outside_in_known_places_only`
lists everything in the program that does).

Three promises hold for every reader:

- **It returns**, whatever the input: no panic, and a time that is bounded by
  the size of the input and of the output.
- **The caller sets the limits** before the input is looked at. No memory is
  reserved because a number in the input asks for it.
- **It knows one grammar**: what is written in practice and the engine needs.
  Nothing is repaired, guessed or passed over in silence.

## What exists

```rust
inflate(input, &mut room) -> Result<Inflated { read, written }, Refused { at, why }>
zlib(input, &mut room)    -> Result<usize, Refused { at, why }>
```

Decompression of DEFLATE (RFC 1951), bare and as a zlib stream (RFC 1950). It
comes first because everything after it needs it: OpenStreetMap's PBF files,
ZIP archives with shapefiles in them, PNG and GeoTIFF. `room` is the limit: what
stands for gigabytes stops where `room` ends.

A refusal is one of five: `Truncated`, `TooLarge`, `Malformed(rule)`,
`Unsupported(what)`, `Damaged` (a checksum does not fit).

## Budget

- **Memory:** nothing is allocated (asserted). Two sets of tables of 10.5 KB
  each are on the stack.
- **Time per byte written**, one core of an Apple M1 Pro (a virtual machine
  under other load, best of 15), in MB/s. The two kinds of map data are imitated:
  numbers with small differences as in PBF, and pairs of `f64` as in shapefiles.

  |                                       | text | program | like PBF | like shapefiles |
  |---------------------------------------|-----:|--------:|---------:|----------------:|
  | first version                         |  362 |     273 |      298 |             237 |
  | what a symbol means is in the table   |  427 |     307 |      296 |             268 |
  | up to three bytes per fetch of input  |  444 |     321 |      351 |             286 |
  | repetitions in pieces of 16 bytes     |  716 |     397 |      352 |             300 |
  | the system's own zlib, for comparison | 1023 |     555 |      501 |             412 |

  Tables for codes of up to 9 bits were slower, of 11 and 12 bits no faster than
  of 10.
- **Time per byte read, at worst:** about 200 ns, for a stream of nothing but
  empty blocks that bring codes of their own (11 bytes each). That is 5 MB/s, a
  fiftieth of the usual: a limit on the size of the input is needed too, not
  only one on the output.

## How it is judged

- **By the original.** `tests/data/zlib.txt` holds 20 streams that zlib wrote,
  and what zlib says about each of the 23,000 streams that differ from one of
  them in a single bit. All verdicts are the same, and so is every byte.
- **By streams no compressor would write:** 4,000 random ones in which every
  length symbol, every distance symbol, every length of a code and every way to
  abbreviate a list of lengths occurs.
- **By the rules:** each rule of the format is broken once, and named in the
  refusal; the nearest thing that is allowed is accepted.
- During development it was compared with zlib on a few hundred thousand more
  streams, damaged at random or forbidden on purpose, without a difference.
  Damage at random alone does not notice when a reader is too lenient about the
  codes themselves: three defects planted there went unnoticed. That is what the
  rules above are for.

## Known flaws

- Nothing uses it yet: there is no reader for a map format so far.
- It is slower than the system's zlib by about 28%. The difference is mostly
  the checks that safe Rust makes at each access. The crate stays without
  `unsafe`; files the engine writes itself will not use this format.
- A zlib stream says how far back its repetitions reach at most. That is not
  checked (zlib does not check it either).
- `at` is the end of the input for `Truncated`, and for the others the byte with
  the next unread bit: a little after the cause.
- A checksum finds damage, not intent.
