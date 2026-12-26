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
| `xtask cover` | makes the file, proves it, and judges it by the map |
| `atlas_geo::cover` | what a tile has, and which questions it is told by |
| `atlas_gate::Cover` | lets in the file, tile by tile |
| `atlas_cover` | which tiles a picture reads, which place each has in the GPU's memory, by what the program finds them, and the colours |
| `atlas_gpu` (`sheets.rs`), `atlas_engine` (`cover.rs`) | the image with these places, and how tiles get there |
| `shaders/ground_cover.glsl` | the colour of a pixel, for the globe's program |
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
else is as it was: light and shadow, the air, rivers and roads, ice and lakes over it, and the sea to the bit.

**Where the land and this file disagree.** Which of them is right nobody knows, but a coast that one draws and the other does not would
look torn. So the files of land, lakes and ice say where land is, and this one only what covers it:

| land, lakes and ice say | this file says | what is drawn |
|---|---|---|
| sea, a lake or ice | anything | that, as without this file: a coast that is finer here is not seen |
| land | water | water in the colour of the sea: rivers and lakes that the others do not have, and a strip along coarse coasts |
| land | ice | ice |
| land | nothing, or there is no tile | the one colour that land has without this file |

**Which tiles.** A cell is one to two pixels wide in the picture (`cover_color` in the shader, and `atlas_cover::Choice` by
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
| instructions in the program, all sides of all branches | 315 more (land alone has 92) |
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
  no pixel at the end of a face of the cube has a cell from the other side of its tile. Sea and ice are as without it, to the
  bit.
- **What it costs, and what becomes of it** (`tests/e2e/tests/cover_life.rs`): every call of it fails once, also those of a
  window, and what is off is not there. No tile is written into bytes that a frame in flight copies, and nobody writes what such a
  frame is told: the watch over the order of commands sees parts of buffers now (`tests/e2e/tests/order_stage.rs`).
- **The program** (`crates/atlas_app`): the option, the source that is named, a file that is broken in the middle, a window whose
  picture gets finer by itself, which comes to rest also if the land goes while tiles are on their way, and which has buildings on it.
- **The tool** (`xtask/src/cover.rs`): sheets that are written in the test, two beside each other and across the edge
  of a face; sheets that do not fit; a file whose neighbours do not agree, on a side or at a corner.
- 107 planted defects (`tests/mutants/cover_*`).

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
  lines, while the cells here have every quay. What is water there and ground here is not shown.
- **In a window nobody sees whose data these are.** It is said where the program was started, and is inside of stored pictures: whoever shows a
  window to others has to say it themselves.
- **All is of 2021.** Fields are fields in every month, and there is no snow that comes and goes.
- What the classes look like to the south of 42 and north of 45 degrees was seen in no map: mangroves only in tests.