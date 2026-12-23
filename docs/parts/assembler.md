# Assembler (`assembler/`)

Makes the engine's world files out of map data. It is a developer's tool: what ships
is what comes out of it. So far that is three files, the land, the lakes and the ice of the
Earth:

```
cargo run -p xtask -- land ne_10m_land.zip           # makes assets/land.mosaic
cargo run -p xtask -- land --check ne_10m_land.zip   # proves that it was made of that
cargo run -p xtask -- lakes ne_10m_lakes.zip         # assets/lakes.mosaic
cargo run -p xtask -- ice ne_10m_glaciated_areas.zip ne_10m_antarctic_ice_shelves_polys.zip
```

## Where they come from

[Natural Earth](https://www.naturalearthdata.com/), which is in the public domain.
None of its files is changed, and only the smallest is in this repository.

| file | what for | bytes | SHA-256 |
|------|----------|------:|---------|
| `ne_10m_land.zip`, version 5.1.1 | `assets/land.mosaic` | 3,269,070 | `e547d749445eaa0964aba76738090ec88f5e63c4585122170f98c67a7ea922dc` |
| `ne_10m_lakes.zip`, version 5.0.0 | `assets/lakes.mosaic` | 2,349,685 | `0803a06f9c3cb4671d89b68c48b142aad9366ba40f665245e12a913fbc61722a` |
| `ne_10m_glaciated_areas.zip`, version 4.1.0 | `assets/ice.mosaic` | 1,644,604 | `de6ff396ab7eee8cbe2146030cc29278ef67c468e5675c748b1372e241ecbbff` |
| `ne_10m_antarctic_ice_shelves_polys.zip`, version 4.1.0 | the same | 163,651 | `1d421d2487e2721a6e0aee8187e008c9bd8f0adbf4a5297b8503f7bf3c30b04d` |
| `ne_110m_land.zip`, version 4.1.0 | the tests, in `assembler/tests/data/` | 69,700 | `1926c621afd6ac67c3f36639bb1236134a48d82226dc675d3e3df53d02d2a3de` |

They are at `https://naciscdn.org/naturalearth/10m/physical/` and
`https://naciscdn.org/naturalearth/110m/physical/`. They enter through
[the gate](gate.md), like everything that comes from outside.

## Areas that overlap become one

Tiles need outlines that do not cross. The land has such, the other files do not: some lakes
overlap or are there twice, and the ice of Antarctica is in three parts that touch, with its
shelves in another file. So `union` makes one area of all of them (`union.rs`):

1. **Edges are cut where they meet**: where two cross, where one ends on another, where they
   lie on each other. All of it is on the map, in whole steps of 1e-7 degrees, and every
   question about it is answered exactly. Only a place where two edges cross has to be rounded
   to a step, by 8 mm at most. Then others may cross that did not before, so it is done again
   until nothing is left to cut.
2. **An edge stays if one of its sides is in some area and the other one in none.** All others
   were borders between areas, or inside of one. Those that lie on each other count once.
3. **They are joined to rings**, with the area on their left. Every hole has a ring of its own,
   also where it touches another hole in a corner.

Then **gaps are closed** (`filled`). The ice of Antarctica and its shelves were drawn apart from
each other and do not quite touch. Between them 4,341 holes were left, half of the larger ones
less than 5 m wide, all less than 50. None has more than 0.66 square kilometres. The smallest
rock in the ice that really is in the files has 5.64, the smallest island in a lake 2.89. So
holes of less than one square kilometre are left out. In the lakes that is 5, where two do not
fit.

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
   they may be large enough. A closed outline keeps more than half of its area. What a tile is
   away from its outlines, land or sea, they say themselves where they end at its border.
   Where none does, the map is asked at nine places, and most of them decide: one of them may
   lie on an island that is not drawn.
4. **The file** is written after the description in `crates/atlas_gate/src/mosaic.rs`,
   and read through the gate once before it is kept.

## What comes out

| | areas in the files | rings | rings as one | pieces | corners in tiles | bytes | in memory |
|---|---:|---:|---:|---:|---:|---:|---:|
| `assets/land.mosaic` | 11 | 6,838 | | 9,462 | 1,130,336 | 2,633,718 | 4.9 MB |
| `assets/lakes.mosaic` | 1,355 | 1,597 | 1,522 | 4,582 | 354,862 | 819,968 | 1.6 MB |
| `assets/ice.mosaic` | 2,044 | 2,778 | 2,360 | 1,926 | 419,619 | 929,188 | 1.8 MB |

The land is made in 0.24 s on one core of an Apple M1 Pro, the lakes and the ice in 0.4 and 0.7,
most of which is `union`. [Land](land.md) draws the first. The other two are not drawn yet.

The land, level by level:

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
  as it is, also a narrow one. One that is not drawn does not make land of its tile.
- **Areas that became one**, against those they were made of, by a count in whole numbers that
  knows nothing of how it is done: 4,000 worlds of up to five areas whose corners are on a grid
  of 6 by 6, so that edges cross, touch and lie on each other all the time (every place is
  right), and 20,000 a few steps wide, in which every place where edges cross is moved. No two
  edges of what comes out cross or touch but at their ends, and it has the area on its left. Six
  hundred as large as continents go through the tiles, with corners where tiles, faces and maps
  end. (24,000 more did once, on all levels: 4.6 million places, none wrong.)
- **The file that ships** has 147.05 million square kilometres of land on its last level
  and within 0.3 of it on all others. The Earth has 148.9 with its ice shelves, which are
  1.5 and are not land here. It agrees with Natural Earth's coarsest land, which was
  drawn apart from it, at all but one of 5,800 places that are more than 100 km inland
  there (that one is in a gulf), and it has 11 islands, 11 straits and seas where they
  are.
- **The lakes and the ice that ship** have the size that can be looked up: six lakes, Antarctica
  with its shelves, Greenland, Vatnajökull and the Southern Patagonian Ice Field within 6%. 36
  known places are in them or not, among them islands in lakes and four ice shelves. No hole in
  the ice is smaller than a square kilometre.
- **They fit each other.** All of the 1.26 million square kilometres of lakes lie on land, and
  so does all ice but the 1.57 million that are shelves. No land in Antarctica is without ice.
- During development the lakes and the ice were compared with Natural Earth's own outlines at
  84,000 places, on all levels, half of them close to an outline: all that differ are closer to
  one than two thirds of what it may have moved.
- `tests/mutants/assembler_*.mutant`: what must be noticed.

## Known flaws

- **Natural Earth is coarse.** Its finest coast is some hundred metres off, a kilometre
  in places, and what is small is missing: the island on which Tromsø lies is 10 km long
  and not in it. A real coast has to come from OpenStreetMap.
- **Antarctica is all ice** in its file: no rock rises out of it, and the Dry Valleys are
  missing. The Earth has some 45,000 square kilometres of such ground there.
- Its two halves of Chukotka do not fit at 180 degrees: up to 147 m of coast run along
  the meridian there.
- Outlines are simplified one by one. On coarse levels two of them may cross where a
  strait or an isthmus is narrower than a step, and an area between them counts twice, or
  less than nothing. Whoever draws it must take everything but zero for land.
- What remains of a coast is chosen for its shape (Douglas and Peucker), not for what
  matters on a map: a harbour goes before a gentle bay.
- Areas that overlap are refused if they have not become one before, and where edges cross they
  are moved by up to 8 mm. That is done for a whole file at once.
- Everything is in memory at once. That will do for this file, not for the planet's
  buildings.
- It is not split into regions yet that can be made apart from each other
  (`docs/ROADMAP.md`, increment 15).
