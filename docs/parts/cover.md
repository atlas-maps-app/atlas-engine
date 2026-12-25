# What covers the ground (`atlas_geo::cover`, `atlas_gate::Cover`)

Woods, shrubs, meadows, fields, towns, rock, ice, water: which of them is where, in cells of 20 m, for as much of
the Earth as somebody has the maps for. So far there is the file, its maker and its reader. **Nothing of it is drawn
yet, and nothing of it ships.**

| | |
|---|---|
| `atlas_gate::tiff::Classes` | lets in ESA's map, part by part ([gate.md](gate.md)) |
| `assembler/src/cover.rs`, `cover/sample.rs` | puts its classes on the tiles of the finest level, and makes the coarser ones |
| `cover/merge.rs` | gives small patches to what is around them |
| `cover/learn.rs`, `cover/pack.rs` | learn how likely each answer is, and pack the answers by that |
| `xtask cover` | makes the file, proves it, and judges it by the map |
| `atlas_geo::cover` | what a tile has, and which questions it is told by |
| `atlas_gate::Cover` | lets in the file, tile by tile |

```
cargo run --release -p xtask -- cover --to FILE ESA_WorldCover_10m_2021_v200_N42E006_Map.tif ...  # makes it, and judges it
cargo run --release -p xtask -- cover --of FILE ESA_WorldCover_10m_2021_v200_N42E006_Map.tif ...  # judges one that is there
```

`--levels N` makes another number of levels than 12. As many sheets of the map can be named as there are.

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
  no sheet is it is unknown.
- **Not every place has the same levels.** A tile says whether it has quarters. So level 12, with 10 m, can be there
  for some places and not for others, and a place without anything finer costs one byte. (The format can do that, and
  tests do it. `xtask cover` makes all of its places equally fine so far.)
- **A tile of one class takes 7 bytes** and has no block, if its hem and all that is finer in its place are of that
  class too. Half of the tiles of level 11 are like that here. Their quarters are not in the file.

## How the levels are made

1. **The finest level** is taken from the map: each cell gets the class that most of 4 x 4 places in it have. Its
   centre counts as one more, which settles ties.
2. **Patches of fewer than 8 cells go** to the class with which they share most of their border. Cells that touch at a
   corner belong to one patch, else narrow slanting ones, as rivers have them, would be cut to pieces. The smallest
   patches go first: under 2 cells, under 4, under 8, and under 8 again, because two that were small can be one large
   one now. Unknown ground neither goes nor takes.
3. **A coarser level is made of the finer one as it is after that**, and not of the map. A cell gets the class that
   weighs most in 4 x 4 finer cells, by weights of 1, 3, 3, 1 each way, **but only one that is in the four cells that
   it consists of**. Then its own small patches go.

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

**A tile depends on the map alone**, not on which others are made. Whether a patch is small can be seen 37 cells away
at the most, so each tile is made with 37 more on every side, and neighbours agree. `xtask cover` compares all hems
with the neighbours before it writes anything.

## How a tile is told

By questions with yes or no for an answer: is this block of 16 x 16 cells all of the class of the coarser cells around
it? Is this cell of the class of the coarser one that it is in? Of that of the cell to its left? And so on. How likely
a yes is follows from what is known already, and the answers are packed by that, so what was to be expected takes next
to nothing. The questions and the tables are in `crates/atlas_geo/src/cover.rs`, the bytes in
`crates/atlas_gate/src/cover.rs`: enough to write another reader, and `crates/atlas_gate/tests/cover.rs` has another
writer, made after these two alone.

**How likely** is a sum of seven or so small numbers that the maker learns from up to 3,000 of the tiles. They stand in
the file. What was tried, in bits for a cell of level 11, learned on one half of the ground and used on the other:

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
cover.ground(tile, above) -> Result<Option<Ground>, Refused>       // All(class), or Block: where it is in the file. None: nothing finer
cover.read(tile, bytes, above, &mut room, &mut unpacked) -> Result<&Cells, Refused>
CoverWay::new(cover, file).to(tile) -> Result<Covered, Refused>    // All(class), Cells(&Cells) or Coarser(level)
```

The gate opens nothing, and keeps nothing of a file but its beginning and its end. Whoever wants a tile goes from the
face down, and reads one block a level. The four quarters of a tile stand together, so one read is enough for all of
them. A tile that is not the right one, or is out of another file, is refused as `above`.

## What comes out

Of the sheet N42E006, 12 levels:

| level | tiles | of one class | bytes of the others | for one |
|---|---:|---:|---:|---:|
| 11 | 5,799 | 2,882 | 3,355,926 | 1,150 |
| 10 | 1,516 | 694 | 1,107,038 | 1,347 |
| 9 | 401 | 153 | 323,917 | 1,306 |
| **all** | | | **4,930,054** | |

That is 61 bytes for a square kilometre with all levels, and 139 for one of land. Before there was a file it had been
reckoned from chances, on 73 pieces of the same ground: 45.4 bytes for level 11 and 16.4 for level 10. The file has
41.5 and 13.7, with hems, places and checksums in it. By that the whole Earth would take about 10 GB and not 11, but
one sheet cannot say much about the Earth: savanna, inner Australia and the north of Canada have sheets two to three
times as large as this one, and none of those was measured.

**Against the map.** At 1,000,000 places by a fixed seed, the class in the tile and the one in ESA's cell:

| level | cells | the same, % | on land, % |
|---|---|---:|---:|
| 11 | 20 m | 97.91 | 95.30 |
| 10 | 40 m | 96.16 | 91.36 |
| 9 | 80 m | 94.02 | 86.53 |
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
thread of its own. Making the file takes 50 to 57 s on 8 threads.

**Memory.** A tile that is unpacked has 66,564 bytes. The room that the reader takes is reserved once.

## How it is tested

- **The file** (`crates/atlas_gate/tests/cover.rs`): a slow writer that was made after the documents alone. What it
  writes comes out as it went in, by one way and by two threads; places with more levels than others; only the blocks
  on the way are asked for; each broken rule is named; random bytes give a tile or a refusal; how much memory is
  taken, and that there is none for the next tile.
- **The maker** (`assembler/tests/cover.rs`): maps of the whole Earth that are made up, so that it is known what is
  where. Every hem is what is there in the neighbour, across the edges of the cube too. Each patch of a level is on
  the next finer one. A part of the map gives the same tiles as all of it. Merging and coarser cells against slow ones
  written in another way.
- **The tool** (`xtask/src/cover.rs`): sheets that are written in the test, two beside each other and across the edge
  of a face; sheets that do not fit; a file whose neighbours do not agree.
- 21 planted defects (`tests/mutants/cover_*`).

## Known flaws

- **The maker has all levels in memory**, half a byte for a cell. For a sheet or a country that is little. For the
  Earth it is not, and it would have to work region by region and write as it goes.
- **Rivers and roads break into pieces** where they are narrower than a cell or two. Merging makes that worse. They
  are to come from OpenStreetMap's lines.
- **A hem is believed.** The reader has one tile at a time, and does not compare it with its neighbours. A file with
  wrong hems would show seams, and nothing worse.
- **Where a tile is unknown nothing is said of its hem**, though something may be known there.
- **The hem at the eight corners of the cube**, where three tiles meet, has one of the two others in its corner cell.
- **All is of 2021.** Fields are fields in every month, and there is no snow that comes and goes.
- What the classes look like to the south of 42 and north of 45 degrees was seen in no map: mangroves only in tests.