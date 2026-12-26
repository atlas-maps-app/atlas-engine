# What covers the ground (`atlas_geo::cover`, `atlas_gate::Cover`, `atlas_cover`)

Woods, shrubs, meadows, fields, towns, rock, ice, water: which of them is where, in cells of 20 m, for as much of
the Earth as somebody has the maps for. `atlas --cover FILE` gives the land the colours of them. **No such file ships**:
whoever has a sheet of the map makes one ([below](#where-it-comes-from)).

| | |
|---|---|
| `atlas_gate::tiff::Classes` | lets in ESA's map, part by part ([gate.md](gate.md)) |
| `assembler/src/cover.rs`, `cover/sample.rs` | puts its classes on the tiles of the finest level, and makes the coarser ones |
| `cover/merge.rs` | gives small patches to what is around them |
| `cover/learn.rs`, `cover/pack.rs` | learn how likely each answer is, and pack the answers by that |
| `cover/kinds.rs`, `cover/shapes.rs`, `cover/outlines.rs` | the same map out of [OpenStreetMap's areas](#out-of-openstreetmap) |
| `xtask cover`, `xtask cover --osm` | makes the file, proves it, and judges it by the map |
| `atlas_geo::cover` | what a tile has, and which questions it is told by |
| `atlas_gate::Cover` | lets in the file, tile by tile |
| `atlas_cover` | which tiles a picture reads, which place each has in the GPU's memory, by what the program finds them, and the colours |
| `atlas_gpu` (`sheets.rs`), `atlas_engine` (`cover.rs`) | the image with these places, and how tiles get there |
| `shaders/ground_cover.glsl` | the colour of a pixel, for the globe's program. (Which tile a place is in is in `shaders/ground_tiles.glsl`, which [photos](photos.md) have as well.) |
| `atlas_app` (`cover.rs`) | the file, and the thread that reads it |

```
cargo run --release -p xtask -- cover --to FILE ESA_WorldCover_10m_2021_v200_N42E006_Map.tif ...  # makes it, and judges it
cargo run --release -p xtask -- cover --of FILE ESA_WorldCover_10m_2021_v200_N42E006_Map.tif ...  # judges one that is there
cargo run --release -p atlas_app -- --cover FILE --window                                         # flies over it
```

`--levels N` makes another number of levels than 12. As many sheets of the map can be named as there are, in any order: a
sheet is open only while something is read from it. `--sea` says that there are no others, so where none is there is sea and
not unknown ground: ESA has no sheet where there is no land.

## Where it comes from

From [ESA WorldCover 2021 v200](https://esa-worldcover.org/en/data-access), made out of the pictures of the satellites
Sentinel-1 and Sentinel-2: 11 classes in cells of a 12,000th of a degree, which is 9.3 m from south to north, in 2,651
sheets of 3 x 3 degrees. ESA's own report says that it is [right in 76.7% of all
places](https://esa-worldcover.s3.eu-central-1.amazonaws.com/v200/2021/docs/WorldCover_PVR_V2.0.pdf). It is under [CC
BY 4.0](https://creativecommons.org/licenses/by/4.0/). Whoever shows anything that was made of it has to say, and the
file does:

> © ESA WorldCover project 2021 / Contains modified Copernicus Sentinel data (2021) processed by ESA WorldCover consortium

Neither a sheet nor anything made of one is in this repository. All numbers here are measured on one of them, N42E006:
the Riviera from Saint-Tropez to La Spezia, the Alps behind it, a part of Piedmont and of Corsica, and more sea than
land (51,160,212 bytes). Whoever has it can repeat them with the commands above.

## What a tile has

`Cells`: a class for each of 256 x 256 cells, and for one more row and column on every side, the *hem*, which has the
cells of the neighbours. With the hem a border can be drawn round, or a picture made smaller, without a second tile. The
tiles are the same as for everything else on the globe ([geo.md](geo.md)). On level 11 a cell is 24 m wide in the
middle of a face of the cube and 17.6 m on average.

- **Twelve classes**: 0 is unknown, then trees, shrubs, grass, crops, built, bare, ice, water, wetland, mangroves,
  moss. These are ESA's, in its order. Where ESA has nothing *inside of a sheet* it is open sea, and here water. Where
  no sheet is it is unknown, or water with `--sea`.
- **Not every place has the same levels.** A tile says whether it has quarters. So level 12, with 10 m, can be there
  for some places and not for others, and a place without anything finer costs one byte. Beside a place without that level a
  hem has what the coarser tile says there, for that is what is shown on the other side, and not unknown ground. (The format can do that, and
  tests do it. `xtask cover` makes all of its places equally fine so far.)
- **A tile of one class takes 7 bytes** and has no block, if its hem and all that is finer in its place are of that
  class too. Half of the tiles of level 11 are like that here. Their quarters are not in the file.

## How the levels are made

1. **The finest level** is taken from the map: each cell gets the class that most of 4 x 4 places in it have. Its
   centre counts as half of one more, which settles most ties. What is left of them goes to the class with the lower number.
2. **Patches of fewer than 8 cells go** to the class with which they share most of their border. Cells that touch at a
   corner belong to one patch, else narrow slanting ones, as rivers have them, would be cut to pieces. The smallest
   patches go first: under 2 cells, under 4, under 8, and under 8 again, because two that were small can be one large
   one now. Unknown ground neither goes nor takes.
3. **A coarser level is made of the finer one as it is after that**, and not of the map. A cell gets the class that
   weighs most in 4 x 4 finer cells, by weights of 1, 3, 3, 1 each way, **but only one that is in the four cells that
   it consists of**. Of two that weigh the same it is the one that comes first, row by row from the lower left, as the face counts that
   the cell is on. Then its own small patches go.

**Why so: a patch at 40 m is there at 20 m too.** If every level were made of the map by itself, a patch could be large
enough at 40 m and too small at 20 m. It would vanish when one comes closer. Here each patch of a level has, somewhere
in it, ground of its class on the next finer one. The other way round it is not so: what is small at 20 m may be gone at
40 m, and that is what coarser levels are for. (The *outline* of a patch does change from one level to the next.)

Weights over 4 x 4 cells are better than the four cells alone, on every level. On land, the same class as in ESA's
map, in %:

| level | 9 | 8 | 7 | 6 | 5 | 4 | 3 |
|---|---:|---:|---:|---:|---:|---:|---:|
| **4 x 4, weighted** | 86.8 | 82.3 | 78.5 | 75.3 | 72.0 | 68.6 | 65.5 |
| 2 x 2 | 86.6 | 82.0 | 78.1 | 74.9 | 71.6 | 68.1 | 65.2 |
| the commonest class in each cell, which nothing can beat | 89.9 | 85.0 | 80.7 | 77.1 | 74.0 | 70.9 | 67.8 |

(An experiment outside of this repository, on the same sheet.)

**Why the first one, and not the class with the lower number?** Ties are frequent, wherever a border goes straight through a cell. Woods have
the lowest number of all that is known, so they would win every time, and grow a little on every level. It was tried on this sheet.
At the places of the table below, on level 4:

| ties go to | woods, % | towns, % | right on land, % |
|---|---:|---:|---:|
| **the first one** | 29.8 | 0.17 | 67.86 |
| the lower number | 31.3 | 0.04 | 67.39 |

The order has to be that of the face that the cell is on, and not of the tile that is made: a tile sees the next face over the edge of
the cube with its rows and columns exchanged, and would come to another class there than its neighbour. So a cell over an edge
is made as its own face makes it.

**A tile depends on the map alone**, not on which others are made or in which order its sheets are named. What a cell becomes can
depend on others up to 36 away, and there is ground on which it does. So each tile is made with 36 more on every side, and neighbours
judge a patch between them alike. The hem is copied from them when all are done. `xtask cover` reads what it made as the engine will, and compares
all hems of all levels, corners included, with the neighbours before it writes anything.

**At the eight corners of the cube** three tiles meet and not four. Whoever makes one of them has nothing in the place of the fourth.
In the hem's cell there stands the tile's own cell at that corner once more, for whoever draws round borders needs some class.
It says nothing about the ground: there is none in that place, and nobody may take that cell for something known.
The other two tiles touch each other there, and a patch can go from one to the other round the corner. The third one counts it as one
patch, too. (It did not until a map full of ties was tried: there one cell of two million, at such a corner, had another class than by
the rules above.)

## How a tile is told

By questions with yes or no for an answer: is this block of 16 x 16 cells all of the class of the coarser cells around
it? Is this cell of the class of the coarser one that it is in? Of that of the cell to its left? And so on. How likely
a yes is follows from what is known already, and the answers are packed by that, so what was to be expected takes next
to nothing. The questions and the tables are in `crates/atlas_geo/src/cover.rs`, the bytes in
`crates/atlas_gate/src/cover.rs`: enough to write another reader, and `crates/atlas_gate/tests/cover.rs` has another
writer, made after these two alone.

**How likely** is a sum of small numbers that the maker learns from up to 3,000 of the tiles: four for whether a cell is of
the coarser one's class, three for one of its neighbours', one for a whole block or a class that is not near. They stand in
the file, 26,996 in all. What was tried, in bits for a cell of level 11, learned on one half of the ground and used on the other:

| | bits | bytes for a tile |
|---|---:|---:|
| a table with a chance for each of about 3,000 surroundings | 0.0916 | 750 |
| **sums of learned numbers** | 0.0778 | 637 |

With twice as many tables it would be 0.5% less.

## Asking for it

```rust
Cover::end(size) -> Range<u64>                                     // what of the file is read first, besides Cover::FIRST
Cover::new(first, last, size) -> Result<Cover, Refused>
Cover::whole(file) -> Result<Cover, Refused>                       // if it is in memory
cover.levels(), cover.notice()                                     // whose data it is
cover.ground(tile, above) -> Result<Option<Ground>, Refused>       // All(class), or Block: where it is in the file. None: nothing
                                                                   // finer than `above` is known there
cover.read(tile, bytes, above, &mut room, &mut unpacked) -> Result<&Cells, Refused>
CoverWay::new(cover, file).to(tile) -> Result<Covered, Refused>    // All(class), Cells(&Cells) or Coarser(level)
```

The gate opens nothing, and keeps nothing of a file but its beginning and its end. Whoever wants a tile goes from the
face down, and reads one block a level. The four quarters of a tile stand together, so one read is enough for all of
them. A tile that is not the right one, or is out of another file, is refused as `above`, and so is any tile above a face, an
empty one too.

**From far away**, where every read is a wait, twelve levels one after the other are twelve waits. So the maker puts two
levels side by side: right before the four quarters of a tile stand the blocks of *their* quarters. Whoever takes 32 KB more before each
block than it has gets the next level with it most of the time. For a screen of 5 x 9 tiles of level 11 somewhere on this sheet, from the
faces on, that is 4.3 rounds of reads one after the other and not 12.0, 6 reads and not 21, and 280 KB and not 104. From level 6 on, with all
that is coarser there already, it is 3.0 rounds and not 6.0. (By experiment, on 500 screens; reads that lie within 8 KB are one.)

## The picture

The globe's one program gets the colour of the land from here instead of the one that all land has without it. Everything
else is as it was: light and shadow, the air, rivers and roads, lakes over it, and the sea to the bit.

**Where the land and this file disagree.** Which of them is right nobody knows, but a coast that one draws and the other does not would
look torn. So the files of land and lakes say where land is, and this one only what covers it. That goes for ice, too: the land comes with
some of its own, in coarse outlines, and it is drawn only where this file says nothing:

| land, lakes and ice say | this file says | what is drawn |
|---|---|---|
| sea or a lake | anything | that, as without this file: a coast that is finer here is not seen |
| ice | nothing, or there is no tile | ice |
| ice | anything else | what this file says |
| land | water | water in the colour of the sea: rivers and lakes that the others do not have, and a strip along coarse coasts |
| land | ice | ice |
| land | nothing, or there is no tile | the one colour that land has without this file |

**Which tiles.** A cell is one to two pixels wide in the picture (`tile_level` in `shaders/ground_tiles.glsl`, and `atlas_cover::Choice` by
the same rule for whole tiles). The image has 112 places for a tile with cells. If a picture reads more, all of it
goes a quarter of a level coarser, and so on, until there is room: up to a quarter on 1080 x 2400, three quarters on
1440 x 3120 and 2880 x 1800, and five on 3840 x 2160. In flight it goes back only if an eighth of the places is left over
then, or it would go to and fro, and all of the picture with it. When the camera has not moved for 0.2 s it goes as far as
there is room. A place is taken from the tile that no picture has read for the longest time, and never from one that the last
picture read. In a picture that stays the same nothing is chosen, and nothing is asked for.

**How the program finds them.** By a table of 128 rows with four entries each. The number of a tile times another one says
which row, and the number is chosen anew until no row has more than four. So finding one is one multiplication, one read and a
comparison with four numbers at once. An entry has a place, or says that all of a tile is of one class: then nothing is read
of the image. What is not there yet is shown out of the coarser tile that is. If there is none, land is as it is without cover.

**Round borders.** `COVER_ROUND` in the shader:

- Where a cell is wider than 2.8 pixels, the nine cells around a place have a say in it, each by a smooth hump three cells
  wide (a quadratic spline). The class with the most is shown, and where two have as much there is a border, a pixel wide.
  So borders are bent, and do not have the corners of cells.
- Where cells are smaller the four nearest do that, for nobody sees a difference, and where a cell is one or two pixels wide
  the colours are mixed by how much each has.
- In the last quarter of a level the next one comes in little by little, so in flight nothing jumps.

**From far away** the coarsest level has cells of 40 km, and what is in a pixel is a mixture of what the coarser tiles say.

### Colours

`COLOURS` in `crates/atlas_cover/src/table.rs`, as the part of the light that the ground gives back:

| | red | green | blue |
|---|---:|---:|---:|
| unknown: land as it is without cover | 0.130 | 0.170 | 0.070 |
| trees | 0.040 | 0.073 | 0.022 |
| shrubs | 0.135 | 0.135 | 0.040 |
| grass | 0.140 | 0.235 | 0.055 |
| fields | 0.390 | 0.325 | 0.130 |
| built | 0.228 | 0.172 | 0.160 |
| rock and sand | 0.390 | 0.385 | 0.330 |
| ice | 0.700 | 0.750 | 0.800 |
| water, as the sea | 0.020 | 0.060 | 0.140 |
| wet ground | 0.035 | 0.130 | 0.115 |
| mangroves | 0.018 | 0.047 | 0.045 |
| moss | 0.235 | 0.270 | 0.155 |

**Where they are from:** chosen here, and taken from no other map. The two that the engine had, land and sea, are the
beginning. The others were set beside them by eye, on pictures of the sheet N42E006, as light or dark as such ground is
beside woods, and then moved apart until anybody can tell them from each other. They are colours of a map, and none is a
measurement: the satellites' own colours would be another file.

**For people who see fewer colours.** Any two classes are at least 10 apart (CIELAB, by day), where 2.3 is what one can just
see, and any two of the seven that most of the Earth has at least 12. That is so for all colours, and without the cones for
red, green or blue, after [Machado, Oliveira and Fernandes](https://www.inf.ufrgs.br/~oliveira/pubs_files/CVD_Simulation/CVD_Simulation.html).
`crates/atlas_cover/tests/colours.rs` works it out. The closest pairs: built and wet ground without red (10), trees and
mangroves, water and mangroves without blue (10), shrubs and grass without green (11).

### Budget, asserted by tests

| | |
|---|---:|
| the image, 112 places | 7,455,168 bytes |
| the buffer that tiles go through in a window: four for each of three frames | 798,768 bytes |
| what the program is told, once for each of two frames | 4,608 bytes |
| pieces of the GPU's memory for these | 3 |
| passes, draws, corners, bytes that are pushed, programs of a picture | none more |
| memory taken in a steady frame, and in flight | none |
| what a steady frame copies | nothing |
| reads of the image for a pixel, on each level | 1, or 4 where borders are round |
| levels for a pixel | 1, or 2 in the last quarter before the next one |
| instructions in the program, all sides of all branches | 312 more (land alone has 92) |
| numbers that the program keeps at a time | [50](../PHONES.md#how-many-numbers-a-program-keeps), 33 without anything else |

A driver may round the image up: Mesa's that draws with the processor makes 320 texels of a row of 258, and 9.3 MB of it.
Beside that the program has 2.1 MB for the 32 tiles that the thread keeps, and 0.5 MB for eight that are on their way.

**No GPU has been asked yet how long it takes.** SwiftShader, which draws with the processor, takes 1.2 to 1.6 times as long as
without it: 0.27 to 0.32 s of the processor's time for a picture of 1200 x 800 over Nice from 30 km, where it was 0.20 to 0.23 (six
pairs of runs, straight down and at a slant, with other work beside them). It works out by itself what a GPU has units for:
reading four cells of an image at once. So this is worth no more than the comparison, and that not much.

**Off means absent.** Without `--cover` an engine has no image, no buffer and no other kind of descriptor set, and what the driver
hears of a frame is the same to the last word. The globe's program has the same instructions that do work. What is left behind is what
[every part leaves](spirv.md#measured): 241 words that declare constants and types, and 9 over land for a jump and a choice with one way left.

### In the program

`--cover FILE`. A thread of its own reads the file, since a block takes half a millisecond to unpack, and keeps the last 32 tiles,
because a tile is told after the coarser one. A picture of a flight brings four tiles at the most, 266 KB, and a tile is
asked for when the one above it is there. `--out` waits until all is there, and fails if a part of the file cannot be
read. A window says so once, and shows what is coarser. Whose data it is, is said when the file is opened, and every picture
that the program stores has it inside, as a text called "Copyright". Without land a picture does
not open the file at all. A window does, for there the land can be switched on.

## What comes out

Of the sheet N42E006, 12 levels:

| level | tiles | of one class | bytes of the others | for one |
|---|---:|---:|---:|---:|
| 11 | 5,799 | 2,882 | 3,355,920 | 1,150 |
| 10 | 1,516 | 694 | 1,107,027 | 1,347 |
| 9 | 401 | 153 | 323,907 | 1,306 |
| **all** | | | **4,930,027** | |

That is 61 bytes for a square kilometre with all levels, and 139 for one of land. (Before there was a file it had been
reckoned from chances, on 73 pieces of the same ground: 45.4 bytes for level 11 and 16.4 for level 10. The file has
41.5 and 13.7, with hems, places and checksums in it.)

**The whole Earth would take about 12 GB.** All 2,651 sheets have 124.0 GB together, 2,424 times as much as this one. If
what is made of them shrinks as this one did, to 9.6%, that is 11.9 GB. By its land it would be more: 139 bytes for each of the 135 million square
kilometres of land without Antarctica are 19 GB, but this sheet has the Alps in it, and most ground is less rough. No other
sheet was measured, and savanna, inner Australia and the north of Canada have sheets two to three times as large as this
one. For the Earth the tiles to learn from should be chosen by their classes: what is told by numbers that never heard
of a class takes 63 to 70% more.

**Against the map.** At 1,000,000 places by a fixed seed, the class in the tile and the one in ESA's cell:

| level | cells | the same, % | on land, % |
|---|---|---:|---:|
| 11 | 20 m | 97.91 | 95.30 |
| 10 | 40 m | 96.16 | 91.36 |
| 9 | 80 m | 94.01 | 86.53 |
| 8 | 160 m | 91.95 | 81.93 |
| 5 | 1.3 km | 87.10 | 71.50 |
| 0 | 40 km | 67.89 | 39.32 |

A script in another language that shares nothing with the maker (Python, its own zlib, 300,000 other places) found
97.90 and 95.26% on level 11, 68.00 and 39.36% on level 0, and on no level more than 0.3 points of difference.

The shares of the classes stay close to the map's at 20 m and shift with every coarser level: towns are small, so they
lose first (1.56% in the map, 1.51 on level 11, 0.98 on level 7, 0.17 on level 4), and woods gain (24.2, 24.3, 27.3,
29.8).

**Time.** On an Apple M1 Pro with other work beside it, a block takes 0.51 to 0.60 ms to unpack on one core, on
average. That is about ten times as long as a tile of heights, which has a quarter of the numbers: so it belongs on a
thread of its own. Making the file takes about a minute on 8 threads (66.7 s, one run, with other work beside it). For all
2,651 sheets of the Earth that would be up to 49 hours: up to, for in most of them there is less to tell.

**Memory.** A tile that is unpacked has 66,564 bytes. The room that the reader takes is reserved once. No block may have more than
1.2 MB, for no answers about a tile take more: a file that names a longer one is refused before anybody fetches it. The longest of this sheet
has 3,983 bytes.

## Out of OpenStreetMap

The same tiles, of one country, out of the areas that people have drawn into [OpenStreetMap](https://www.openstreetmap.org/copyright):

```
cargo run --release -p xtask -- cover --osm switzerland-261225.osm.pbf --country CH --to FILE     # makes it, and judges it
cargo run --release -p xtask -- cover --osm switzerland-261225.osm.pbf --country CH --of FILE     # judges one that is there
cargo run --release -p xtask -- cover --osm switzerland-261225.osm.pbf --country CH --measure     # says how much has a class, and which
```

`assembler/src/cover/kinds.rs` says what is which class, `cover/shapes.rs` reads the file and says who is on top, and `cover/outlines.rs` finds the cells
inside of an outline. From there on all is as with ESA's map: the maker sees sheets with a class in every cell.

**A whole country out of one source, and nothing else.** All that is inside of the country's border comes from OpenStreetMap, and where that has nothing
the ground is unknown. No hole is filled from another map: that would be a mixture, which may be given away under one licence only if all of it may
([DATA.md](../DATA.md), section 4). Beyond the border nothing is known, whatever the file has there, and a place that belongs to another country and lies
inside of this one is beyond it too: Campione, Büsingen. But that holds for the ground that the maker starts with. A cell goes by the most of what is in
it, so near the border the finest level has a class up to 10 m beyond, and each coarser one up to about one of its own cells. Campione is unknown on levels
11 to 5 and Büsingen on levels 11 to 4; on the coarser ones, with cells of some kilometres, they have the class of what is around them. `--country` takes
the two letters of ISO 3166-1, and looks for the border that has them (`admin_level=2`). If a country has two, with its sea and without, the smaller one
counts. If none is whole, the file is not that of a country, and no tiles are made of it. For the same reason `--box WEST,SOUTH,EAST,NORTH` measures and
judges, and makes nothing.

**In the file** stands whose data it is, the licence with its address, of what it was made and by what. The ODbL asks for the first two wherever somebody
uses the map (4.2), and whoever gives the file to others has to say how it can be made again (4.6):

> © OpenStreetMap contributors, https://www.openstreetmap.org/copyright / Open Database License (ODbL) 1.0,
> https://opendatacommons.org/licenses/odbl/1-0/ / made of luxembourg-261223.osm.pbf, as of 2026-12-23, updates:
> https://download.geofabrik.de/europe/luxembourg/updates, SHA-256: 23765f58e0e4c62600f4264efe5b93a26cecafdc683c9ae6bf68b59445b59c36 / by the assembler
> of version 0.2.0, https://github.com/atlas-maps-app/atlas-engine

The name is that of the extract without its folder. The day and the address of its updates are what the extract says of itself, if it does. Where it was
loaded from it does not say, but with the sum everybody can see whether he has the same one. (`shasum` or `sha256sum` reckons it: 6 s for Switzerland.) All
of it stands in every picture that is stored, and the program says it when it starts.

### What is which class

One table, `KINDS`, with a reason wherever it is not plain. The first line that fits counts: what is there (`natural`) before what it is used for
(`landuse`, `leisure`, and others). Where one can doubt, a thing gets the class that ESA has for ground that looks like it, so that a colour means the same
in both: orchards are trees, vines are shrubs, a cemetery is grass, a quarry is bare.

- **Rock, scree and sand are one class**, "bare", as they are in ESA's map. With classes of their own Switzerland's file would be 4.5 % larger (4,342,430
  bytes and not 4,156,198, with a table that lacked its last lines), nearly all of it for scree. That is not much. But the number of learned chances goes
  by the number of classes, so every file that there is would have to be made again, and the shader has a colour for each. Whether rock looks better with
  scree beside it is for whoever draws rock to say. The table has the lines for it.
- **Not in the table** is what says nothing about the ground: whose it is, what is allowed there, where one skis in winter. Nor what is mostly a line even
  if it comes back to its beginning (`natural=cliff`, `leisure=track`, `aeroway=runway`, roads). Nor buildings: they would add 0.07 % of Luxembourg and
  0.21 % of Switzerland to what is known, for as many corners as all the rest has.
- **A basin that is dry but for some days after rain** (`basin=detention`, `basin=infiltration`) is no water. If it says nothing else of itself it is what
  is drawn around it, or unknown.
- **`natural=fell`** is the open ground above the trees, and that is grass here, as ESA has it for ground with few shrubs. It can as well be heath or rock:
  the tag says where it is more than what grows there. In Switzerland 468 areas have it, up to 117 km². None lies where there are photos, so nobody has
  looked.
- What is under the ground or under a roof is no ground, and what says `area=no` is a line.

### Who is on top

1. **Water and ice are over everything else.** A forest that is drawn across a lake does not dry it up. In Switzerland 2,361 forests cross the edge of some
   water, and 992 areas of rock that of a glacier.
2. Otherwise, and among these, **the one with less ground is on top**: a clearing over its wood, the ground of a school over the town. Ground is what is
   filled, and holes are none. So its size does not hang on how it is drawn: whether its parts touch each other, and where an outline begins. Of two with
   the same outline it is the one with the higher number that is on top, and a relation over a way.

So a clearing is right if somebody drew it as a meadow of its own, if it is a hole in a relation, and if it is both.

**A way round a relation of the same class is dropped**, for only the relation knows the holes. But only if the relation is whole: if it is not, the way is
all that is left of it, and counts as what it says. (Switzerland has 189 such ways, Luxembourg 10.)

**What is not whole is left out as a whole**, never closed or mended by a guess, and the tool says how many these are, why, and the numbers of the first
20: an outline that does not close, a way or a node that is not in the file, no way of its own at all, or nothing inside. In Luxembourg's file that is one
area, a heath with three corners on a line, 14 m long and less than a centimetre wide. In Switzerland's it is 38 of 625,850, 15 relations and 23 ways: 26
that do not close, five that are not all there, and seven relations without a way.

**A relation among the members of an area is not followed.** The area is drawn as its own ways say, and the tool names it. The rules for such an area speak
of ways only, and other programs pass over the rest too. It hardly ever matters, for nearly every one of these relations says itself what is there, and
with less ground it is on top: a park whose holes are lakes has its lakes, whether they are cut out of it or lie on it. In Switzerland that is so for 27 of
33 such members. The others are five works of art in a park and a tower. To leave these areas out as not whole would lose woods of many square kilometres
for that. Switzerland has 26 of them, Luxembourg none.

**The sea is no area** in OpenStreetMap, but what is on one side of a coastline. That line is not read. So a country by the sea has unknown ground where
the sea is, and the share of it says nothing there: Monaco's border goes round 80 km² of which 98.4 % are unknown.

**Who wins where this disagrees with the program's own land, lakes and ice** is the same as with ESA's map ([above](#the-picture)): the program's files say
where land is, and this one only what covers it. The reason is the same too: a coast that one draws and the other does not would look torn.

- Its sea is the sea. What is sea here, and so unknown, and land there has the one colour of land without a class, where ESA's map has water.
- Its lakes are lakes. What is water here and land there is drawn as water: so small lakes and wide rivers get into the picture.
- Its ice is ice, also where this file has rock or meadows, or ice with a better outline ([a known flaw](#known-flaws)).

### How much of a country has a class

In % of all ground inside of the border, or of the box (`--measure`):

| | km² | **with a class** | trees | shrubs | grass | crops | built | bare | ice | water | wetland |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Luxembourg, 23 December 2026 | 2,592 | **93.60** | 35.87 | 4.11 | 24.71 | 19.15 | 8.76 | 0.19 | | 0.67 | 0.13 |
| Switzerland, 25 December 2026 | 41,182 | **75.93** | 29.63 | 1.73 | 13.85 | 6.62 | 5.40 | 12.91 | 1.85 | 3.74 | 0.20 |
| of that, around Zermatt: `--box 7.65,45.97,7.8,46.05` | 103 | **99.16** | 9.44 | 3.11 | 26.74 | | 1.26 | 48.92 | 9.17 | 0.52 | |

**What is good enough?** A country out of this source should have a class on 90 % of its land. That number is for whoever chooses the source, and the
program does not know it. The reason for it: ESA's map has a class everywhere and says of itself that it is right in 76.7 % of all places. What
OpenStreetMap has was drawn by somebody who looked, and its edges are sharper than 10 m. So it can lack something and still be the better map, but where
more than a tenth is missing one sees the holes first.

**Luxembourg is above it, and Switzerland is not.** Around Zermatt it looked as if it were, but that is one place. What is missing in the rest are not
kinds that the table forgot. Some 150 other tags, buildings too, were tried on what was unknown with a shorter table: together they cover 2.0 of the 24.3
%, more than half of that where one skis in winter. What says something about the ground is in the table now, and brought 0.2 %. The rest is ground that
nobody has drawn. In a picture one sees it in the hills to the east and south of Bern, for example: woods and villages are there, and what lies between
them is not. What it is cannot be said here, for there are photos of the ground around Zermatt only.

**Switzerland comes out of OpenStreetMap nevertheless.** That is decided. What nobody has drawn is no hole in the picture: a photo gives the colour
wherever there is one, whatever OpenStreetMap says there, and where there is none unknown ground goes by the program's own rule of height, steepness and
latitude.

**What is unknown around Zermatt** can be seen, for there are photos (12 x 10 km, swisstopo's SWISSIMAGE of 2023). 1.1 % of that is unknown: 129 patches
with 1.30 km² in all, and three of them are three quarters of it.

| what the photo shows | hectares |
|---|---:|
| the floor of the valley to the north of the town, 1.9 km of it, and slopes beside it: meadows, the river between its banks, road and railway, stones | 61 |
| rock, scree and old snow in the south-west, where an area of rock ends | 37 |
| strips cut through a wood for a road and for skiing, with a few houses | 11 |
| the rest in patches of up to 4 ha: gorges of rivers, their banks in the town, the houses of a cable car's station | 21 |

So it is what nobody has drawn yet, and not a kind that is not read.

### What comes out of it

Files with 12 levels, and how often the class in a tile is the one that the shapes have at that place (`--of`, a million places spread evenly over the
country, the shapes asked themselves and not the map that was made of them). In brackets: the same for places that have a class.

| | Luxembourg | Switzerland |
|---|---:|---:|
| bytes | 439,074 | 4,175,890 |
| bytes for a square kilometre | 169 | 101 |
| areas, and their corners | 154,013 with 2,875,128 | 625,812 with 23,320,994 |
| level 11, cells of 20 m | 94.5 % (95.2) | 97.4 % (97.4) |
| level 10 | 90.0 (91.0) | 94.9 (94.8) |
| level 9 | 83.1 (84.2) | 90.9 (90.5) |
| level 8 | 74.3 (75.4) | 85.4 (84.7) |
| level 5 | 46.5 (49.0) | 63.4 (61.3) |
| processor's time to make and judge it, two runs | 42 and 45 s | 200 and 194 s |
| most memory, while it is made, two runs | 304 and 304 MB | 0.84 and 1.05 GB |

**So the maker stays as it is.** Outlines are sharper than ESA's cells, and yet no more is lost than of ESA's map (95.3 % on land). Luxembourg loses more
than Switzerland, for its fields are small. A thirteenth level with cells of 10 m has 97.0 % (97.3) of Luxembourg, and takes 1,009,175 bytes, 2.3 times as
many.

### Against ESA's map

There is one place here for which there are both: Monaco. In the 35,998 of ESA's cells in it that are land by one of the two, in % of a row:

| OpenStreetMap says | cells | ESA: trees | grass | built | bare | water |
|---|---:|---:|---:|---:|---:|---:|
| built | 15,947 | 8 | 0 | **86** | 5 | 0 |
| grass, with parks and gardens | 3,511 | 49 | **4** | 44 | 3 | 0 |
| bare | 560 | 7 | 3 | 48 | **31** | 11 |
| trees | 544 | **82** | 1 | 17 | 0 | 0 |
| nothing | 15,349 | 8 | 1 | 88 | 3 | 0 |

(And 28 cells of shrubs and 59 of water.) Where both have a class it is the same for 70 %. What nobody has drawn is built ground for ESA. (Roads are only
lines in OpenStreetMap.) And a park in a city is not grass for a satellite, but trees and houses. In the table of tags it stays grass, for it is one thing
with an edge that one knows from the map, but nobody should read it as a meadow. A town of 2 km² says little about a country. For that a sheet is missing
here: N45E006 has the west and the middle of Switzerland, N48E006 most of Luxembourg. With the first one could say what the unknown 24 % of Switzerland
are.

### Memory

It goes by what is wanted, and not by the size of the file. `--measure` takes 116 MB for Luxembourg at the most, and 813 MB for Switzerland.
`Extract::corners` says how many corners there may be, at 40 bytes each while the file is read, and `xtask` allows 35 million: 1.4 GB. What has more is
refused while it is read. As often may something lie in a sheet of the map, for 4 bytes: otherwise 400 triangles over a whole continent, in a file of 18
KB, would take 320 MB, and more of them more. The file is never in memory as a whole, but block by block, and most of it is read twice: from end to end for
the relations, then its ways again, then its nodes.

## How it is tested

- **The file** (`crates/atlas_gate/tests/cover.rs`): a slow writer that was made after the documents alone. What it
  writes comes out as it went in, by one way and by two threads; places with more levels than others; only the blocks
  on the way are asked for; each broken rule is named; random bytes give a tile or a refusal; how much memory is
  taken, and that there is none for the next tile.
- **The maker** (`assembler/tests/cover.rs`): a second one, slow and written in another way, with neither tiles nor windows nor
  margins. It has every cell of the globe in one row and follows the rules above. Both come to the same cells on all
  levels, hems and their corners included: on the whole Earth, once with bricks that make ties all along the edges of the cube, and with some
  sheets around a corner of the cube, with nothing or with sea
  beyond them. Each patch of a level is on
  the next finer one. A part of the map gives the same tiles as all of it, and so does another order of its sheets. Merging and coarser cells
  against slow ones once more, by themselves. What stands beside what in the file.
- **Which tiles** (`crates/atlas_cover`): 1,000 views at random, for which the shader's rule was written a second time, ray by
  ray: no pixel reads a tile that is not listed. In flight every place holds what the table says, nothing that a picture reads
  loses its place, what goes is what was not read for the longest time, and nothing takes memory. What comes late, when the
  camera is somewhere else, keeps no place from what is read there. The table finds each of 115 tiles and no other. The colours.
- **The picture** (`tests/e2e/tests/cover.rs`): grounds that are made up, so that the class at every pixel is known without
  tiles or cells. Every pixel has the colour of what is there, on all six faces. Borders on cells of 20 pixels are bent by 0.40
  cells at the most, where squares would be 0.63. Those of patches of a few cells are where a second reckoning with nine cells
  has them. From picture to picture of a flight nothing jumps. From afar it is the mixture, to 0.4%. What is not there yet is
  coarser. With few places every pixel reads the level that is its own then. Tiles of one class look as with cells. From 125 m
  no pixel at the end of a face of the cube has a cell from the other side of its tile. The sea is as without it, to the bit, and
  so is ice where nothing is known. Where something is, the ice is where the cover has it.
- **What it costs, and what becomes of it** (`tests/e2e/tests/cover_life.rs`): every call of it fails once, also those of a
  window, and what is off is not there. No tile is written into bytes that a frame in flight copies, and nobody writes what such a
  frame is told: the watch over the order of commands sees parts of buffers now (`tests/e2e/tests/order_stage.rs`).
- **The program** (`crates/atlas_app`): the option, the source that is named, a file that is broken in the middle, a window whose
  picture gets finer by itself, which comes to rest also if the land goes while tiles are on their way, and which has buildings on it.
- **The tool** (`xtask/src/cover.rs`): sheets that are written in the test, two beside each other and across the edge
  of a face; sheets that do not fit; a file whose neighbours do not agree, on a side or at a corner.
- **Out of OpenStreetMap** (`tests/e2e/tests/cover_osm.rs`, on maps that are made up): the class of every line of the table, as a way and as a relation.
  Clearings as areas of their own, as holes, and as both; whatever the hole is called and whichever way round it goes. Who is on top, in nine orders of the
  file. How large something is with parts and holes that touch each other, wherever an outline begins, and if it crosses itself. Five ways and four
  relations that are not whole, by name and reason, and that the way round a broken relation speaks for itself. Relations among the members. Borders with a
  hole, twice, not whole, of a part of a country, and in two places of the Earth. 60 areas at random with up to 300 corners: 72,000 cells have the class
  that a second reckoning finds in their middle, edge by edge and in other numbers, and so has the place itself. And 150 maps at random whose areas have
  edges and corners in common: holes in holes, outlines cut into ways anywhere, ways named twice or in several relations, nodes, ways and relations in one
  block. There the second reckoning counts nothing but edges to one side, and does not know what a ring is. How much memory is taken, and that a small file
  cannot ask for much.
- **The tool for it** (`xtask/src/cover/osm.rs`): a country of 8 x 11 km from file to file, judged by its own shapes (99.8 % the same) and by those of its
  neighbour; what is asked for wrongly; the notice with all that DATA.md promises; nothing is written of what is no country.
- 157 planted defects (`tests/mutants/cover_*`), 47 of them in what comes out of OpenStreetMap.

## Known flaws

- **The maker has all levels in memory**, half a byte for a cell. For a sheet or a country that is little. For the
  Earth it is not, and it would have to work region by region and write as it goes.
- **Rivers and roads break into pieces** where they are narrower than a cell or two. Merging makes that worse. They
  are to come from OpenStreetMap's lines.
- **A hem is believed.** The reader has one tile at a time, and does not compare it with its neighbours. A file with
  wrong hems would show seams, and nothing worse.
- **Where a tile is unknown nothing is said of its hem**, though something may be known there.
- **Below about 1 km steps show in borders**: the program knows a place on the ground to 0.4 to 0.8 m (`f32`), and a pixel is as small then.
- **A tile that comes late pops in.** Only levels fade into each other. So does all of a picture, by a quarter of a level, where
  there are too few places for it or enough again. In a window of 2880 x 1800 that is about 8 times in a minute of flights at random,
  and one in five of these is taken back within half a second.
- **A class that has only the outer ones of nine cells cannot win**, though it may have the most. So a corner of a patch is a little
  rounder than the spline alone would make it.
- **A tile that cannot be read is not tried again** until the program starts anew.
- **There is no key for it in a window**: all 26 letters are taken.
- **The coast is that of the land.** The file that ships is made for the whole globe, and from 30 km its coast is drawn in long straight
  lines, while the cells here have every quay. What is water there and ground here is not shown. Lakes are the same: those of the land lie
  over what is said here.
- **In a window nobody sees whose data these are.** It is said where the program was started, and is inside of stored pictures: whoever shows a
  window to others has to say it themselves.
- **All is of 2021.** Fields are fields in every month, and there is no snow that comes and goes.
- What the classes look like to the south of 42 and north of 45 degrees was seen in no map: mangroves only in tests.
- **The program's own ice lies over that of a country's file.** It comes from Natural Earth, for the whole Earth, and near the ground it is far too coarse.
  In a picture of Zermatt from 30 km it is one sheet with long straight edges on 72 % of the ground inside of the border. Without it 30 % are ice, out of
  OpenStreetMap: glaciers with their tongues, and rock and meadows between them. 58 % of the program's ice there is none on that map. Where a country's
  cover has ice, Natural Earth's should not be drawn.
- **Of OpenStreetMap the coastline is not read**, so how much of a country by the sea has a class cannot be said: its sea counts as unknown.
- **What nobody drew as an area is unknown**, also a river that is only a line, and the strip of a road between two fields that end beside it. In the
  city of Luxembourg one sees wide streets by that from 3 km.
- **Rock or land in the middle of ice or water is hidden** if it is drawn as an area of its own and not as a hole. In Switzerland that is 386 areas with
  0.8 km² in all, in Luxembourg 7 with 0.003. Who is on top cannot tell them from a forest that reaches into a lake.
- **A relation that says nothing of itself**, but by its ways, as was the custom years ago, is not looked at: its outer ways are, without holes.
- **All of a country is in memory while it is made.** That will do for Switzerland, but not for one with more than 1.5 times as many corners: `xtask`
  allows 35 million, and refuses more.
- **A small file can keep the tool busy for long.** Its memory has a limit, its time has none. 80,000 rings in each other, 3.7 MB, take 22 s of a
  processor, and one ring that is cut into 80,000 ways takes 2 s, but four times as long with twice as many. Whoever passes a stranger's file to `xtask`
  should know that. The program itself never reads such files, only what is made of them.
