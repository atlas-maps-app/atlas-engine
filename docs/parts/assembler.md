# Assembler (`assembler/`)

Makes the engine's world files out of map data. It is a developer's tool: what ships
is what comes out of it. So far that is one file, the land of the Earth:

```
cargo run -p xtask -- land ne_10m_land.zip           # makes assets/land.mosaic
cargo run -p xtask -- land --check ne_10m_land.zip   # proves that it was made of that
```

## Where the land comes from

[Natural Earth](https://www.naturalearthdata.com/), which is in the public domain.
Neither file is changed.

| file | what for | bytes | SHA-256 |
|------|----------|------:|---------|
| `ne_10m_land.zip`, version 5.1.1 | `assets/land.mosaic` is made of it. Not in this repository | 3,269,070 | `e547d749445eaa0964aba76738090ec88f5e63c4585122170f98c67a7ea922dc` |
| `ne_110m_land.zip`, version 4.1.0 | the tests, in `assembler/tests/data/` | 69,700 | `1926c621afd6ac67c3f36639bb1236134a48d82226dc675d3e3df53d02d2a3de` |

They are at `https://naciscdn.org/naturalearth/10m/physical/` and
`https://naciscdn.org/naturalearth/110m/physical/`. They enter through
[the gate](gate.md), like everything that comes from outside.

## What it does

1. **Rings on the globe.** Every ring is turned so that the land is on its left.
   Between two places a map's outline is straight in latitude and longitude, on the
   globe a curve: it gets a corner every tenth of a degree, and is off by a metre at
   most. A map ends at 180 degrees and at the poles, the land does not: what runs along
   the end of the map is taken out, and the ways are joined. Where the two ends do not
   fit, what is left over is a coast.
2. **Faces.** The rings are cut at the edges of the cube ([geo.md](geo.md)), in space,
   so that both faces have the same numbers for a place on their edge.
3. **Tiles.** For each of seven levels the lines are cut at the borders of the tiles.
   Only then corners are left out: neighbours agree about their border to the last
   step, whatever becomes of the outline between. No part of an outline moves by more
   than 4 steps, that is 0.7 pixels when a tile is drawn as large as it may be. Islands
   smaller than 0.6 square pixels are left out, but have tiles on the next level, where
   they may be large enough. A closed outline keeps more than half of its area.
4. **The file** is written after the description in `crates/atlas_gate/src/mosaic.rs`,
   and read through the gate once before it is kept.

## What comes out

`assets/land.mosaic`: 2,633,718 bytes, made in 0.24 s, read by the gate in 9.5 ms,
4.9 MB in memory (one core of an Apple M1 Pro). [Land](land.md) is what draws it.

| level | a step in the middle of a face | tiles | with a coast | corners | most in one tile |
|------:|-------:|------:|------:|--------:|------:|
| 0 | 3,114 m |     6 |     6 |  21,100 | 8,843 |
| 1 | 1,557 m |    24 |    24 |  43,498 | 6,905 |
| 2 |   779 m |    96 |    81 |  79,400 | 7,006 |
| 3 |   389 m |   332 |   225 | 131,844 | 5,139 |
| 4 |   195 m |   912 |   584 | 201,907 | 3,009 |
| 5 |    97 m | 2,368 | 1,421 | 284,522 | 2,328 |
| 6 |    49 m | 5,724 | 3,343 | 368,065 | 1,387 |

Seven levels, because Natural Earth's finest land is made for maps on which ten
kilometres are a millimetre. An eighth would show its corners, not more of the coast.

**How corners are written** was measured on this file. As differences in groups of seven
bits they take 2.40 MB, 2.1 bytes each. One byte for two small ones: 2.47 MB.
Differences of differences: 2.39 MB. Close to the best that a code for their sizes could
do: 1.97 MB, 18% less. The simplest was taken. Compression is a matter for the world's
container, which will hold much more than this.

## How it is judged

- Places on the globe are looked for in the tiles and on the original map, where a test
  of its own says in latitude and longitude what is land. They have to agree wherever the
  coast is farther away than it may have moved: for Natural Earth's coarsest land on six
  levels, for 60 random shapes with lakes and islands at the corners and edges of the
  cube, at the poles and at the end of the map, and for outlines that run along the
  borders of tiles.
- Over all tiles and faces no outline ends where none begins, in whole numbers.
- An island is there from the level on at which it is large enough, and about as large
  as it is, also a narrow one.
- **The file that ships** has 147.05 million square kilometres of land on its last level
  and within 0.3 of it on all others. The Earth has 148.9 with its ice shelves, which are
  1.5 and are not land here. It agrees with Natural Earth's coarsest land, which was
  drawn apart from it, at all but one of 5,800 places that are more than 100 km inland
  there (that one is in a gulf), and it has 11 islands, 11 straits and seas where they
  are.
- `tests/mutants/assembler_*.mutant`: what must be noticed.

## Known flaws

- **Natural Earth is coarse.** Its finest coast is some hundred metres off, a kilometre
  in places, and what is small is missing: the island on which Tromsø lies is 10 km long
  and not in it. A real coast has to come from OpenStreetMap.
- Lakes and glaciers are other files of Natural Earth. They have not been downloaded, so
  Lake Victoria is land.
- Its two halves of Chukotka do not fit at 180 degrees: up to 147 m of coast run along
  the meridian there.
- Outlines are simplified one by one. On coarse levels two of them may cross where a
  strait or an isthmus is narrower than a step, and an area between them counts twice, or
  less than nothing. Whoever draws it must take everything but zero for land.
- What remains of a coast is chosen for its shape (Douglas and Peucker), not for what
  matters on a map: a harbour goes before a gentle bay.
- Areas that overlap are refused as a whole. OpenStreetMap's land has some.
- Everything is in memory at once. That will do for this file, not for the planet's
  buildings.
- It is not split into regions yet that can be made apart from each other
  (`docs/ROADMAP.md`, increment 15).
