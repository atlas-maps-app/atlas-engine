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
   to a step. That is done for all of them at once: every edge is bent to every corner and every
   such place whose square of one step it passes (snap rounding: J. D. Hobby, "Practical
   segment intersection with finite precision output", 1999). After that no two cross, and
   nothing has moved by more than half a step each way, which is 8 mm. If no two edges cross,
   nothing moves at all.
2. **An edge stays if one of its sides is in some area and the other one in none.** All others
   were borders between areas, or inside of one. Those that lie on each other count once.
3. **They are joined to rings**, with the area on their left. Every hole has a ring of its own,
   also where it touches another hole in a corner.

Edges are compared with each other in strips of latitude, each pair once. The strips are as high
as an edge is on average. So there is little in each of them, on a map of a harbour as well as
on one of the Earth. What lies on both sides of an edge is found on a way over the map, from
place to place and from south to north, on which the edges that pass are kept from west to east.
That is done twice: for every area by itself, to know on which side of its edges it is, and then for
all together, where it is enough to count them. All of that takes 83 to 115 bytes for each corner
of Natural Earth's files. With long edges, areas in each other and whatever else was tried it was
never more than 120, if the places at which edges are cut are counted as corners.

Two things are repaired, because maps have them and the Earth has not (`repair.rs`):

- **Gaps are closed** (`filled`). The ice of Antarctica and its shelves were drawn apart from
  each other and do not quite touch. Between them 4,339 holes were left, half of the larger ones
  less than 5 m wide. One more is around the South Pole, where the ice ends 7.5 m before it. Two
  are in the glaciers alone, one of them, in Alaska, 88 m wide. None has more than 0.66 square
  kilometres. The smallest rock in the ice that really is in the files has 5.64, the smallest
  island in a lake 2.89. So holes of less than one square kilometre are closed, with all that
  lies in them. In the lakes that is 5, where two do not fit. A hole is what is one on the
  globe: the end of the map may go through it, and it may lie around a pole.
- **Outlines go up to the end of the map** (`up_to_the_end`). West of the 180th meridian the ice
  of Antarctica ends on it, east of it up to 0.0003 degrees before: a cut of some metres, all
  through the Ross Ice Shelf, and coast along both of its sides. 91 corners closer to the end
  than 0.0005 degrees are put on it. No other outline in any of the files comes closer than
  0.0007.

## What it does

1. **Rings on the globe.** Every ring has the land on its left, since all areas are one
   (`union`). Between two places a map's outline is straight in latitude and longitude, on the
   globe a curve: it gets as many corners as that curve asks for, and is off by 5 mm at most,
   less than half a step. (A meridian is straight on the globe, too. A parallel half way to a
   pole has some 160 corners in each degree.) A map ends at 180 degrees and at the poles, the
   land does not: what runs along the end of the map is taken out, and the ways are joined.
   Where the two ends do not fit, what is left over is a coast.
2. **Faces.** The rings are cut at the edges of the cube ([geo.md](geo.md)), in space,
   so that both faces have the same numbers for a place on their edge.
3. **Tiles.** For each of seven levels the lines are cut at the borders of the tiles.
   Only then corners are left out: neighbours agree about their border to the last
   step, whatever becomes of the outline between. No part of an outline moves by more
   than 4 steps, that is 0.7 pixels when a tile is drawn as large as it may be. Islands
   smaller than 0.6 square pixels are left out, but have tiles on the next level, where
   they may be large enough. A closed outline keeps more than half of its area. What a tile is
   away from its outlines, land or sea, the map says at one place in it: the first of 64, spread
   evenly, that is more than 5 steps from every outline there is, drawn or not. There what is
   drawn cannot differ from what is real. The outlines that are drawn say what lies between
   that place and the corner of the tile.
4. **The file** is written after the description in `crates/atlas_gate/src/mosaic.rs`,
   and read through the gate once before it is kept.

## What comes out

| | areas in the files | rings | rings as one | pieces | corners in tiles | bytes | in memory |
|---|---:|---:|---:|---:|---:|---:|---:|
| `assets/land.mosaic` | 11 | 6,838 | 6,832 | 9,462 | 1,122,857 | 2,619,026 | 4.9 MB |
| `assets/lakes.mosaic` | 1,355 | 1,597 | 1,522 | 4,582 | 354,873 | 819,992 | 1.6 MB |
| `assets/ice.mosaic` | 2,044 | 2,778 | 2,360 | 1,874 | 419,574 | 928,950 | 1.8 MB |

The land is made in 1.6 s on one core of an Apple M1 Pro, with 250 MB of memory at most, the
lakes in 0.7 and the ice in 1.0. Half to two thirds of that is `union`, which is done two or
three times: the tiles want to know for themselves that nothing overlaps.
[Land, lakes and ice](land.md) draws them.

The land, level by level:

| level | a step in the middle of a face | tiles | with a coast | corners | most in one tile |
|------:|-------:|------:|------:|--------:|------:|
| 0 | 3,114 m |     6 |     6 |  20,660 | 8,657 |
| 1 | 1,557 m |    24 |    24 |  42,686 | 6,834 |
| 2 |   779 m |    96 |    81 |  78,221 | 6,957 |
| 3 |   389 m |   332 |   225 | 130,520 | 5,104 |
| 4 |   195 m |   912 |   584 | 200,355 | 2,922 |
| 5 |    97 m | 2,368 | 1,421 | 283,207 | 2,303 |
| 6 |    49 m | 5,724 | 3,343 | 367,208 | 1,381 |

Seven levels, because Natural Earth's finest land is made for maps on which ten
kilometres are a millimetre. An eighth would show its corners, not more of the coast.

**How corners are written** was measured on the land, when it had 1,130,336 corners. As
differences in groups of seven
bits they take 2.40 MB, 2.1 bytes each. One byte for two small ones: 2.47 MB.
Differences of differences: 2.39 MB. Close to the best that a code for their sizes could
do: 1.97 MB, 18% less. The simplest was taken. Compression is a matter for the world's
container, which will hold much more than this.

## What it refuses

Memory goes by the size of a file, and time too, as long as it is a map. A small file that is made
for it could take any amount of both. So there are limits, far above what maps need, and what
is beyond them is refused, within some seconds:

| no more than | Natural Earth's finest land | what is refused |
|---|---:|---|
| 1,000,000 places where edges cross | none, and 61,326 together with the next coarser land | 1,600 lines from pole to pole that all cross |
| 4,000,000 places on edges where others end | none | 2,100 copies of an outline beside one with 2,000 corners |
| 200,000,000 times an edge is compared with another one that is near, and as often with a place | 153,011 and 917,979 | 10,500 long areas side by side; 1,200 lines through one place |
| 10,000,000 points on curves, 480 MB | 1.6 million | 250 such lines, once they are to be tiles |
| 2,000,000 borders of tiles that outlines pass on the last level, 250 MB | 8,000 | 8,000 strips from pole to pole |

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
  edges of what comes out cross or touch but at their ends, and it has the area on its left.
  3,000 more are of any size, anywhere on the map. Six hundred as large as continents go through
  the tiles, with corners where tiles, faces and maps end. (During the second review 24,000 more
  did, with corners 1 to 1,000 steps beside such places: 1.4 million places, none wrong, no
  world refused. And 263,000 small ones were compared with what exact fractions say.)
- **Nothing moves by more than half a step each way**: 5,000 outlines, from a metre to ten
  kilometres long, are there two to four times, each time as if they had been written down with
  a digit less. Every corner that comes out is that close to an outline that went in, and all
  that is farther from every outline is as it was.
- **What it costs** is limited: 200 lines from pole to pole that all cross each other need no
  more than 120 bytes for each corner that goes in or comes out, 4,000 squares in each other the
  same, and 80 narrow triangles from pole to pole no more than 60 MB in tiles. A coast of 80,000
  corners in a place 4 km high may not take much longer than one that is 1,100 km long, nor one
  that goes to and fro, farther each time, longer than one that does so in any order. Each of
  the limits above is passed once and has to refuse, and tiles do so before they take memory.
- **What is repaired**: a lake on an island in a gap goes with it. What a hole measures is
  compared with Simpson's rule on a thousand parts of every edge. A continent whose eastern half
  ends a little before the map does has no coast there.
- **It does not matter where a map ends**: 3,000 globes, each of 72 parts with ice or without,
  are cut open at any longitude. Their holes are the same ones, as large as those parts are, and
  the same are closed, across the end of the map, around a pole and in the corners of the map.
  In the tiles they are, too.
- **Half of the Earth** is there on all levels, also with most of its corners in one place. How
  large a ring is, is compared with what lies between two parallels and two meridians.
- **Two areas that overlap are refused, two that touch are not**: 3,000 worlds, against the
  sizes of what they are one by one and together.
- **A cut a few centimetres wide**, hundreds of kilometres long, makes no tile sea, and a wall
  like that makes none land: 400 of them, at each side of all tiles that they pass. Nor do small
  islands at all the places at which a tile is asked first.
- **The file that ships** has 147.05 million square kilometres of land on its last level
  and within 0.3 of it on all others. The Earth has 148.9 with its ice shelves, which are
  1.5 and are not land here. It agrees with Natural Earth's coarsest land, which was
  drawn apart from it, at all but one of 5,800 places that are more than 100 km inland
  there (that one is in a gulf), and it has 11 islands, 11 straits and seas where they
  are.
- **The lakes and the ice that ship** have the size that can be looked up: six lakes, Antarctica
  with its shelves, Greenland, Vatnajökull and the Southern Patagonian Ice Field within 6%. 36
  known places are in them or not, among them islands in lakes and four ice shelves. No hole in
  the ice is smaller than a square kilometre, and none of its outlines runs along the 180th
  meridian.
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
  less than nothing. [What draws it](land.md) takes what is more than nothing for land.
- What remains of a coast is chosen for its shape (Douglas and Peucker), not for what
  matters on a map: a harbour goes before a gentle bay.
- Areas that overlap are refused if they have not become one before (`union`). There outlines
  move by up to 8 mm if any cross: not only where they do, but wherever one comes that close to
  a corner. It is done for a whole file at once.
- **Outlines closer to each other than about a centimetre may cross on the globe**, where each
  is off by up to 5 mm. That is seen nowhere, except if it happens on the border of a tile. Then
  the file is refused, and the tile is named. It happened once, with a wedge 2 cm wide that ends
  in the pole, where four tiles meet. (Not to any of 28,000 needles that are a centimetre to a
  metre wide.) To round once more on each face of the cube would help.
- **A file made to be slow can be slow.** How long it takes to make one area goes by the number
  of corners times how many edges pass one parallel. With five of Natural Earth's files on each
  other those are 315 at most. A comb with 100,000 teeth, each a kilometre long, takes 8 s and
  47 MB, and one with twice as many four times as long.
- An edge from pole to pole that goes half way round the globe is a curve with 57,000 corners,
  2.2 MB in tiles. Nobody draws such an edge, but a file of 3 KB with 200 of them is let in and
  takes 450 MB.
- Everything is in memory at once. That will do for this file, not for the planet's
  buildings.
- It is not split into regions yet that can be made apart from each other
  (`docs/ROADMAP.md`, increment 15).

## What two reviews found

An independent reviewer read this part after the lakes and the ice had been published, and tried
it on input made to break it. The three files that shipped were right, but for the cut along the
180th meridian. The code was not, on other input. All of it is mended, and each has its test:

| what happened | now |
|---|---|
| Places where edges cross were rounded one after the other. Two outlines almost on each other were carried away by up to 313 steps, or it took minutes. | all at once, 0.71 steps at most |
| Outlines less than a metre apart could cross on the globe, where edges were off by as much: whole tiles inside of a continent were sea. | off by 5 mm, and a tile is judged where no outline is near |
| An island in a gap that was closed became a hole in what closed it. | goes with the gap |
| 3 KB with 200 lines from pole to pole took 2.4 GB of memory. | 1.9 MB |
| How large a hole is was measured by the corners alone, whatever the way between them: with edges of ten degrees one of 11,000 square kilometres had half a one and was closed. | exact |
| Whether a ring is a hole was told by the middles of its edges, most of them deciding: wrong for holes that share more than one side with others. Areas that overlap were mostly refused, but not always. | outlines are always made anew, and overlaps found exactly |
| Small islands that are not drawn could lie on most of the nine places at which a tile was asked. | see above |
| A cut through the ice along the 180th meridian. | see above |

What had been written for that was read once more by another reviewer, in the same way. The
files were right, but for a hole 15 m wide around the South Pole. These are mended, too:

| what happened | now |
|---|---|
| Half of the Earth was left out as too small to be drawn, if most of its corners were in one place. Eight were enough. How large a ring is was told from the middle of its corners. | told from any place |
| A gap across the 180th meridian was none, nor was one around a pole. | found on the globe |
| `xtask` came to a halt if an island at the end of the map was too narrow to be left there. | goes on without it |
| 80,000 corners in a place 5 km high took 30 s, four times as long as half as many. 8,000 flat areas took 14 s. | 0.2 s and 0.02 s |
| 80 narrow triangles from pole to pole took 470 MB in tiles: every edge had a corner every 320th of a degree. | 28 MB |
| 2,000 copies of an outline beside another one with 2,000 corners took 37 s and 208 MB. | 1.5 s, 146 MB, and not many more are let in |
| Edges that begin at one longitude were compared twice, so outlines that cross 602,253 times were refused. | compared once |
| Nothing was tested at the North Pole. | the same as at the South Pole |

Read once more by who had written it, it still was no match for some files that are made for it:

| what happened | now |
|---|---|
| 10,000 squares in each other took 404 MB, and ten times as many would have taken 40 GB: with every edge all areas were kept that lie beyond it. | 3.6 MB |
| 20,000 long areas side by side, and some from pole to pole beside them, took 20 s, and 200,000 would have taken half an hour. | refused after a second |
| 6 KB with 400 lines from pole to pole took 900 MB in tiles, because they are curves on the globe, and 60,000 straight strips would have taken 2 GB. | refused at once |
| A coast of 20,000 corners that goes to and fro, farther each time, took 9 s, and one of 40,000 more than 40: parted where it is farthest from what it becomes, it lost one corner each time. From the 200th time on it is halved now. (The coasts of the Earth are parted 27 times at most.) | 0.3 s, 1.8 s |
