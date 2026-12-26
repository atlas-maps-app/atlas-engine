# Heights of the ground (`atlas_geo::heights`, `atlas_gate::Heights`)

How high the ground is everywhere on Earth, on land and under the sea: from a picture that somebody
else has made to tiles that the engine can ask for. [Light and shadow on the ground](relief.md) are made
of them, and [mountains](ground.md) for whoever asks for them.

| | |
|---|---|
| `atlas_gate::tiff` | lets in the picture, part by part ([gate.md](gate.md)) |
| `assembler/src/ground.rs` | puts its heights on the grids of all tiles, and averages them level by level |
| `assembler/src/heights.rs`, `pack.rs` | tell every tile by how far it is off what is expected, and pack that |
| `xtask heights` | makes the file, and proves that it was made of that picture |
| `atlas_geo::heights` | what a tile has, and what is to be expected of it |
| `atlas_gate::Heights` | lets in the file, tile by tile |

```
cargo run --release -p xtask -- heights ETOPO_2022_v1_60s_N90W180_surface.tif          # makes assets/ground.heights
cargo run --release -p xtask -- heights --check ETOPO_2022_v1_60s_N90W180_surface.tif  # proves that it was made of that
cargo run --release -p xtask -- heights --levels 7 --step 4 --to FILE ETOPO_2022_v1_60s_N90W180_surface.tif
```

The last one makes a file with all that is in the picture. It has 123 MB and does not ship.

## Where they come from

From [ETOPO 2022](https://www.ncei.noaa.gov/products/etopo-global-relief-model) of NOAA, the American
agency for the oceans and the atmosphere: the whole Earth with the floor of the sea, in cells of one
minute, which are 1.9 km at the equator. The picture is not in this repository.

| file | bytes | SHA-256 |
|---|---:|---|
| `ETOPO_2022_v1_60s_N90W180_surface.tif` | 465,969,062 | `9d27d4b8ea8e76977e2988bca667d7c8fa68b927355feffcddd6b4875a7fd08e` |
| `assets/ground.heights`, made of it | 2,889,614 | `b8964c52618751956736268dc5ca8f0b1ebeeb5ae192e38cee6b89187c3944b9` |

(A test compares the second one with the file.)

NOAA gives it away under
[CC0 1.0](https://catalog.data.gov/dataset/etopo-2022-15-arc-second-global-relief-model): it keeps no
rights and sets no conditions. It wishes to be named like this:

> NOAA National Centers for Environmental Information. 2022: ETOPO 2022 15 Arc-Second Global Relief
> Model. NOAA National Centers for Environmental Information. DOI: 10.25921/fd45-gt74. Accessed
> 23 December 2026.

It is not meant for navigation. How it was made is in
[MacFerrin and others, 2025](https://essd.copernicus.org/articles/17/1835/2025/): each cell has the
mean height of the ground in it, or that of the ice on it, in metres over the geoid EGM2008, which is
about the level of the sea ([see below](#over-the-geoid)). The file says that its cells are areas. So
the *corner* of the first one is on the north pole and at 180° west, and its centre is half a minute
away from both.

**Most of its land is the work of others.** Between 60° south and 80° north it comes from FABDEM 1.0 of the
University of Bristol, which is the Copernicus DEM of the European Union without trees and houses, as well
as these can be reckoned away. Nearer to the poles it is the Copernicus DEM as it is. By itself FABDEM is
free only for uses that are not commercial
([CC BY-NC-SA 4.0](https://gee-community-catalog.org/projects/fabdem/), read in a catalogue: its makers' own
page did not answer). NOAA names both as sources, puts ETOPO 2022 under CC0, and allows commercial uses in
[its guide](https://www.ngdc.noaa.gov/mgg/global/relief/ETOPO2022/docs/1.2%20ETOPO%202022%20User%20Guide.pdf)
as well. What the terms of the sources mean for that is said neither there nor in the paper. We rely on what
NOAA says about its own work.

**To see how small heights with more detail get**, one degree of the
[Copernicus DEM GLO-30](https://copernicus-dem-30m.s3.amazonaws.com/readme.html) itself was measured,
from 43° to 44° north and from 7° to 8° east: the mountains behind Monaco, and the sea before it
(`Copernicus_DSM_COG_10_N43_00_E007_00_DEM.tif`, 12,574,196 bytes, SHA-256
`234bb778988bde3a554a45184b8328e67accd8187d2b8745a4c456d41edd6466`). Its cells are one second, there
31 m from north to south and 22 m from west to east. In this file the *centre* of the first cell is
on the whole degree. It has what a radar sees: with trees and houses, and with some noise. Whoever
gives away something that was made of it has to add
[a notice](https://dataspace.copernicus.eu/node/1306). So nothing of it is in this repository.

## What a tile has

A `Grid`: 129 x 129 heights at the corners of its 128 x 128 cells, in whole 64ths of a metre. The
tiles are the same as for everything else on the globe ([geo.md](geo.md)): the six faces of a cube,
quartered again and again. In the middle of a face, where they are largest, the cells of level 0 are
100 km wide, those of level 3 12.5 km, and those of level 6 1.6 km. Every level has all its tiles.

- **The finest level** that a picture is good for is the first one whose cells are nowhere longer from
  south to north than the picture's: level 6 for cells of one minute. A height there is taken from
  between the centres of the four cells around its place. A pole is as high as the cells around it on
  average. (From west to east the cells of a picture get narrower towards the poles, and those of a
  tile do not. From about 50° on they are wider than the picture's, 1.45 times at 60°, 2.3 times at
  70° and 4.8 times at 80°. There a height is a sample: what other cells around it have is in no height,
  only in the bounds.)
- **Every other level is an average** of the next finer one, over the four cells there that meet in a
  place. So the place itself counts four times, those beside it twice, those at the corners once.
  On the edge of a face half of these cells are on another one, at a corner of the cube a third of
  them on each of three.
- **There are no cracks.** On their border two neighbours have the same heights, to the last digit.
  That holds on the edges of the cube and at its corners too. Nobody has to compare them for that:
  what is on a border is worked out and told from what is on that border alone. `xtask heights` does
  compare all of them, before it writes anything.
- **Between its heights the ground is two triangles in each cell**, always cut from the lower left
  corner to the upper right one (`Grid::ground`). Whoever draws it, puts something on it or must not get
  below it has to take these. Then every triangle of a coarser level consists of whole ones of the next
  finer level, and one surface can become the other without a jump. (`Grid::height` takes no side and
  goes straight across a cell. In its middle, on land, that is 3.6 m or more off the triangles in half of
  the cells that ship, and 93 m or more in one of a hundred.)
- **`Bounds`** are the lowest and the highest height of a tile in whole metres, rounded outwards. In
  between are its own heights, those of all finer tiles in its place, all of the finest level that the
  picture is good for, and all cells of the picture that have their centre in the tile: also where
  the file has no level that shows them. An average loses a peak, the bounds do not. Whoever leaves
  out a tile because of them leaves out nothing that a finer one would have shown.
- **How far a tile is from the ground** (`off`) is what chooses the level: the most by which the finest
  level that the picture is good for is above or below a surface through the tile's own heights, in
  metres, rounded up to the next half. Such a surface consists of triangles, and the four corners of a
  cell can be cut into two of them in two ways. What the tile says holds for both, and for what goes
  straight across and straight up. It does not know the steps of the finest level, half of which may
  come on top where a finer tile is compared, and a single cell of the picture can be farther away
  ([below](#what-comes-out)).

## How a tile is told

By how far it is off what the coarser one, of which it is a quarter, lets expect. The order, the
curves and all numbers are in `crates/atlas_geo/src/heights.rs`, which the assembler and the reader
share.

1. **First every second place of every second row.** The coarser grid has them too. They are expected
   at that height, but a little against the bend: an average is too low on a hilltop and too high in
   a valley.
2. **Then the places between two of those**, along the rows and across them. They are expected on the
   curve of the fifth degree through six in a line, beside the border through four or three.
3. **Then the others**, each in the middle of eight that are known by now.
4. **What is told is a number of steps**, by which the height is off. What comes out of it, not the
   true height, is what the next ones are expected from. So nothing adds up, and there is **a
   promise: no height is farther from the average it stands for than half a step, and land stays land and
   water stays water.** What is higher than 0 is told as something higher than 0, and nothing else is, for a coast
   is what people look for first. Where the nearest step would say otherwise the next one is taken. So a height
   that is less than half a step from 0 can be off by up to a whole step. The assembler checks all that for every
   height of every tile. (Averages are whole 4096ths of a metre. That adds less than a millimetre.) On each coarser level a step is twice as long, up to 256 m. The height itself
   is not rounded to steps: where the ground is smooth it stays smooth.
5. **How large the number will be is known before**, more or less: by how far those around the place
   were off, and by how much the ground bends there. That is the doubt, one of 13, and each has its
   own table of what numbers are how likely.
6. **The numbers are packed by these chances** (rANS, from
   [Duda's asymmetric numeral systems](https://arxiv.org/abs/1311.2540), 2013). A likely one takes a
   part of a bit, an unlikely one several. There are four states, which take turns, because a
   processor can work on four at once.

The file begins with what its heights are over, the steps, the chances, and for each tile how many bytes
it has, its bounds, how far it is from the ground, and its checksum. All of that is described in
`crates/atlas_gate/src/heights.rs`, and what is expected, to the last digit, in
`crates/atlas_geo/src/heights.rs`: enough to write another reader.

## Asking for them

```rust
Heights::beginning(file, limit) -> Result<usize, Refused>           // how much of the file is read first
Heights::new(beginning, size, limit) -> Result<Heights, Refused>
heights.bounds(tile) -> Result<Bounds, Refused>                     // lowest and highest, in metres
heights.off(tile)    -> Result<f64, Refused>                        // how far the ground is from it
heights.error(level) -> Result<f64, Refused>                        // half a step (and a whole one close to 0)
heights.parts(tile)  -> Result<impl Iterator<Item = (Tile, Range<u64>)>, Refused>  // what has to be read
heights.read(tile, bytes, above, &mut room, &mut unpacked) -> Result<&Grid, Refused>
heights.way(file).to(tile) -> Result<&Grid, Refused>                // if the file is in memory

Tile::seen(direction, level) -> (Tile, [f64; 2])                    // which tile a place is in, and where
grid.rows(), grid.ground(x, y)                                      // in 64ths of a metre; in metres
```

The gate opens nothing: whoever asks reads the bytes. Nor does it keep any heights. A tile is told by how
far it is off the coarser one that it is a quarter of, and that one has to be handed in (`above`). So
a tile of level 6 takes seven reads of 3 to 6 KB each, if nothing is there yet. But all seven are known
at once, and may be read at the same time, together with those of other tiles, and in any order. Only the
unpacking has to go from the coarser to the finer one. Nothing changes in a `Heights` by that, so
several threads can use the same one, each with a `Room` of its own. A tile that is not the right one,
or is out of another file, is refused as `above`.

What to keep for how long is known only to whoever draws. If of every level just the last tile stays, as
on a `Way`, 3.6 tiles have to be unpacked for each one that is wanted, for 7 x 7 tiles of level 6 around a
place, the nearest first. If all stay that others are quarters of it is 1.6. (Counted for 2,000 places.)

## A part of the Earth

30 m for all of the Earth are far more than ships (below). So a file can also be about a part of it, and go on where the one
of the whole Earth ends:

```
cargo run --release -p xtask -- heights --levels 8 --step 2 --to everest.heights --notice "NOTICE" Copernicus_DSM_COG_10_N27_00_E086_00_DEM.tif
```

- **The picture** is of any rectangle in degrees, with cells as wide as one likes from west to east and from south to north. What it
  has at its cells it has at their middle or at their corner: that is in the file, and the Copernicus DEM has the middle of the first
  cell on the whole degree.
- **The levels** are those from 4 on, the one after the last that ships, up to `--levels`. Each has the tiles that the picture touches, a
  rectangle of them on one face of the cube. A picture on two faces is refused.
- **A picture with holes is refused**, with the reason and the place, and nothing is written: where it says by its tag that there are no
  data, where something is no number, and where a height is one that no land has (-32,767 or -9,999, without any tag): above 9,000 m or below
  -500 m. The lowest shore, that of the Dead Sea, is at -430 m. So a picture of the floor of the sea is refused, too.
- **Beside the picture**, in a tile that it only touches, the ground is the one that ships, on every level: at each place what
  `Grid::ground` says there, and no average of it. So whoever draws both sees the same ground there, to half a step, and between it and
  the picture's is a wall, one cell wide. (Averages of the ground that ships were up to 196 m off it, in the mountains around Everest.)
- **The steps** double from the last level (`--step`, in metres) to the first, but none is longer than 16 m. With 2 m no height is off by more
  than 1 m on the finest level. A tile of the first level is as wide as a whole country, and it is what is drawn from far above.
  With steps up to 256 m, as this was at first, a tile around Mount Everest had a lake of 26,000 km2 in the plain of the
  Ganges. That costs 20 KB of the 2.76 MB below. (No longer than 8 m would be 45 KB, 4 m 111 and 2 m 331.)
- **The file** is that of the whole Earth with a little more at its beginning: which tiles there are, and a notice, which has to be
  shown to whoever sees something of it. A tile is told in the same way. On the first level there is nothing above, and it is told as
  a whole face is. So the file can be read without the other one.
- **`--check` is not for these files.** They do not ship. What is written is read back and held against what it was made of
  in any case.

**Mount Everest's degree** (43,039,634 bytes, 3,600 x 3,600 cells of 31 x 27 m) becomes a file of 2,763,877 bytes in 5 s, with steps of 2 m on level 11.
The highest place of the picture has 8,737.8 m, 111 m less than the [8,848.86 m](https://en.wikipedia.org/wiki/Mount_Everest) that were
surveyed: that is the satellites', not ours. It is at 27.9892 N 86.9256 E, and there the levels say:

| level | 11 | 10 | 9 | 8 | 7 | 6 | 5 | 4 | 3, which ships |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| m | 8,732.6 | 8,717.0 | 8,685.0 | 8,612.8 | 8,399.4 | 8,032.9 | 7,275.4 | 6,805.3 | 5,970 |

Drawn by [the ground](ground.md) and held against rays in `f64` through the picture that it was made of, not through the file: from 27.85 N 86.80 E in
6,500 m, through a lens of 40 degrees, the skyline is in the same row of 900 in every column, or in the next one. The summit is in row 356, and
in 355 by the rays. (Through a lens of 10 degrees up to three rows off: a cell of level 11 is up to 49 m wide, and has the average of what is in it.)

## Surveys, on planes in metres

Whoever surveys a country does it in metres on a plane, and the files with cells of 2 m are on such planes. `to_plane` and `from_plane`
(`assembler/src/planes.rs`) say where a latitude, a longitude and a height are there, and back. They are in the assembler only: the engine
knows no planes, and what it reads is in tiles of the globe.

| plane | what it is | formulas and numbers from |
|---|---|---|
| Switzerland, LV95 ([EPSG 2056](https://epsg.io/2056)) | an oblique Mercator projection of Bessel's ellipsoid of 1841, by way of a sphere | swisstopo, ["Formulas and constants for the calculation of the Swiss conformal cylindrical projection"](https://www.swisstopo.admin.ch/dam/en/sd-web/c46Fz-MHIc3u/refsys-EN.pdf), chapters 1.4, 2 and 3 |
| the Arctic ([EPSG 3413](https://epsg.io/3413)) | a polar stereographic projection of WGS84's ellipsoid, true at 70° north, with 45° west downwards | EPSG guidance note 7-2, [variant B](https://epsg.io/9829-method) |

- **The formulas are right to a hundredth of a millimetre.** Fifteen places were worked out with 50 digits by a second program, step by step as the
  two documents write them (`assembler/tests/data/ask_planes.py`). None is farther off than that, there and back, from Geneva to the Engadin and
  from one metre beside the pole down to 60° north.
- **They are the right formulas.** The five points of swisstopo's own example (Zimmerwald, Chrischona, Pfänder, La Givrine, Monte Generoso)
  come out within the millimetre to which they are printed.
- **A height has a part in it.** Bessel's ellipsoid is 787 m away from that of WGS84, so the two do not agree about what is straight up. A place
  at 4,500 m is 11 cm away from where it would be at 0. So `to_plane` asks for the height.
- **What the shift itself is worth.** Between LV95 and the system of Europe, ETRS89, it is exact, for LV95 was made with it. But ETRS89 moves with
  Europe, [some 2.5 cm in a year](https://en.wikipedia.org/wiki/European_Terrestrial_Reference_System_1989), and what satellites say today does not. Since 1989
  that has become 0.9 m to the north-east. swisstopo's heights are where ETRS89 has them. ArcticDEM is on WGS84 itself, as satellites see it, and
  there is nothing to shift. Nobody will see that on ground with cells of 2 m, but a place out of a phone's receiver is off by it.

## Several maps, one ground

`heights_of_surveys` makes the file of a part of the Earth out of surveys with cells of a few metres and of the picture of the ground around
them (`assembler/src/surveys.rs`). It is a file like that of one picture, read by the same `Heights`, with levels down to 15 at most: cells of
3 m in the middle of a face, of 2.6 x 2.8 m on the Lofoten islands, and of 1.6 x 2.2 m at Zermatt, close to the edge of one. Each level has a
rectangle of tiles of its own, and from level 12 on it is where a survey is.

- **At each place the finest survey counts that has a height there**, else the next one, else the picture, else what ships.
- **A survey is taken on the first level whose cells are nowhere longer than its own**, between the four of its cells around a place. For cells of 2 m that is
  the 16th. That level is never written: every coarser one is an average of the next finer one, as in all files here. So on level 15 a height stands
  for what lies in its cell, and no single point of a survey is taken for a whole slope.
- **An average is taken where any of its nine places is a survey's.** Elsewhere a coarse level has what the picture has, and not an average of what was
  put between its cells.
- **From one map to the next it goes over 100 m.** Where a survey has nothing, or less than one cell away from there, it does not count, and 100 m further
  in it alone does. What it has is known in squares of 16 x 16 cells: one without all of its cells counts as empty.
- **What heights are over is made the same first.** Those of ArcticDEM are over the ellipsoid, and become heights over the geoid EGM2008, as the 30 m picture has
  them (`--geoid`). Those of swisstopo are over the sea by the levelling of 1902, LN02. That is not the same: at the five points of
  swisstopo's example it is 0.04 to 0.49 m higher than EGM2008. Nothing is taken off for that. It is the height that stands on Swiss maps and signposts.
- **The sea is where the picture has it.** Whatever a survey says further than 100 m out in it does not count. ArcticDEM is made of photographs,
  and a cloud over the water is a mountain in it.
- **Within 100 m of the picture's shore, on both sides, the survey says where the sea is**, for a cell of the picture is as wide as a small
  island. How low the survey has to be there depends on the picture. On its land what is at 0.1 m or lower is sea. In its sea everything up to
  3 m is, because around Reine ArcticDEM has the water up to 2 m too high. Between a cell of the one and one of the other the limit goes from
  0.1 to 3 m. All other land is at least 0.1 m high.
- **The steps** double from the last level (`metres`) on, but they are no longer than 2 m up to the 11th level, and no longer than 16 m before that.
- **What a tile knows of the ground in it** (`Bounds` and `off`) comes from all cells of the surveys, also where the file has no finer tile.

### Zermatt and Reine

Two places have been made in this way, to see what it takes. Neither ships, and no file of theirs is in this repository. swissALTI3D is a folder of sheets, ArcticDEM one file:

```
cargo run --release -p xtask -- heights --survey swissalti3d --levels 12 --step 0.5 --part 7.35,45.82,7.97,46.2 \
  --within 15 7.645,45.966,7.788,46.03 --to zermatt.heights --notice "NOTICE" Copernicus_DSM_COG_10_N4{5,6}_00_E007_00_DEM.tif
cargo run --release -p xtask -- heights --survey 28_61_1_2_2m_v4.1_dem.tif --geoid us_nga_egm08_25.tif --levels 12 --step 0.5 --part 12.5,67.6,14.0,68.3 \
  --within 12 12.65,67.82,13.65,68.1 --within 14 12.97,67.88,13.25,67.97 --to lofoten.heights --notice "NOTICE" Copernicus_DSM_COG_10_*.tif
```

- `--survey` is a file or a folder of sheets, and may be there more than once, the finest one first. `--geoid` is for heights over the ellipsoid.
- `--part` is how much is taken of the pictures. There may be several, side by side, and where none has anything is the sea: the makers of the Copernicus DEM
  leave out every sheet without land.
- `--within` says that from a level on there are only the tiles of a rectangle. All four numbers are degrees: west, south, east, north.

| | Zermatt, with the Matterhorn | Lofoten, around Reine |
|---|---|---|
| survey | [swissALTI3D](https://www.swisstopo.admin.ch/en/height-model-swissalti3d), 120 sheets of 1 km2 | [ArcticDEM 4.1](https://www.pgc.umn.edu/data/arcticdem/), one sheet of 50 x 50 km |
| made of | light that a plane sent down: the ground without trees and houses | photographs of satellites: what is on the ground is in it |
| levels 14 and 15 | 157 km2 and 103 km2 | 183 km2 |
| tiles | 3,093 | 3,478 |
| size | 5,765,800 bytes | 3,749,955 bytes |
| bits for a height on level 15 | 0.86 | 0.58, with much water |
| off the survey, on level 15 | 0.41 m rms, half within 0.12 m, 99% within 1.4 m | 0.38 m, 0.12 m and 1.5 m |
| the worst of 8,053 and 5,098 places | 12.8 m | 4.5 m |
| off it on the finest level of the rest | level 14: 0.64 m rms | level 13: 1.33 m rms |

- **What is off** is the average of a cell on the Swiss worst place: in the survey one cell has 3,781 m there and one 4 m beside it 3,905 m, in a wall of the Matterhorn. Steps of 0.5 m are up
  to 0.25 m of it everywhere.
- **The Matterhorn** has [4,477.54 m](https://www.swissinfo.ch/eng/banking-fintech/controversy-over-matterhorn-resolved/1405682), as measured in 1999. The highest cell of the survey has 4,477.22 m, for it stands for 2 x 2 m
  of a sharp ridge, and level 15 says 4,476.7 m at that place. The Copernicus DEM has no more than 4,330 m within 200 m of it.
- **The Gornergrat** has [3,135 m](https://en.wikipedia.org/wiki/Gornergrat) on maps. The survey has 3,133.6 m, level 15 3,133.3 m. (The often named 3,089 m are those of
  [the station](https://www.gornergratbahn.ch/en/about-the-gornergrat-bahn/) below.)
- **Reinebringen**, above Reine, has [448 m](https://peakbook.org/peakbook-element/51905/Reinebringen.html). The survey has 487.5 m over the ellipsoid, which is 448.0 m over the geoid, and level 15 447.8 m. The
  Copernicus DEM has 439 m. Olstinden, 3 km north of it, has [675 m](https://peakbook.org/peakbook-element/11236/Olstinden.html), the survey 672.7 m and level 15 672.1 m.
- **From level to level a peak sinks**, for each has averages of the one before it:

  | level | 15 | 14 | 13 | 12 | 11 | 10 | 9 | 8 |
  |---|---:|---:|---:|---:|---:|---:|---:|---:|
  | Matterhorn, m | 4,476.7 | 4,475.1 | 4,472.0 | 4,467.2 | 4,455.2 | 4,429.4 | 4,367.9 | 4,180.9 |
  | Reinebringen, m | 447.8 | 447.4 | 446.1 | 442.4 | 426.9 | 382.0 | 305.8 | |

- **Steps** say what the last level costs. All else being equal, at Zermatt:

  | steps on level 15 | size of the file | bits for a height on level 15 | off the survey there, rms | half within |
  |---|---:|---:|---:|---:|
  | 1 m | 4,533,326 bytes | 0.66 | 0.45 m | 0.20 m |
  | 0.5 m | 5,765,800 bytes | 0.86 | 0.41 m | 0.12 m |
  | 0.25 m | 7,699,284 bytes | 1.20 | 0.39 m | 0.09 m |

  Most of what is off comes from the averages and not from the steps, and the survey itself is good to [0.3 to 0.5 m](https://www.swisstopo.admin.ch/dam/de/sd-web/F0vPpwM1b1Ax/swissALTI3D-release-2025_1_de_bf.pdf)
  where a laser has measured it. So it is 0.5 m.
- **What 20 x 20 km cost**: at Zermatt level 15 takes 31 KB for each km2 and levels 12 to 14 another 10 KB, so it is 16 to 17 MB. Around Reine, where much is water, it is 10 KB and 3 KB, so 5 MB. A hundred
  such places would be 0.5 to 1.7 GB. At Zermatt a cell of level 15 has 3.4 m2. In the middle of a face it has 9.2 m2, and the same ground takes 2.7 times fewer heights there.

## How this was chosen

In experiments outside of this repository, on grids of two kinds: Monaco's degree with cells of 24,
49 and 97 m (in the middle of a face; there they are a third smaller) and steps of 1 m, and ETOPO with
cells of 1.6 km and steps of 4 m or 12.5 km and 16 m. The next coarser level had always steps twice as
long. All times are of one core of an Apple M1 Pro that had other work as well.

**What is expected.** Bits for a height on the land of Monaco's degree, if all are packed as well as
their chances allow:

| expected from | 24 m | 49 m | 97 m |
|---|---:|---:|---:|
| the height before in the row | 3.23 | 4.43 | 5.58 |
| three heights before, as a plane | 1.92 | 3.02 | 4.37 |
| the same, but not beyond two of them (as pictures are packed, "MED") | 2.29 | 3.38 | 4.62 |
| the coarser level alone | 1.86 | 2.91 | 4.23 |
| both of these | 1.63 | 2.38 | 3.68 |
| the coarser level, then those between known ones, straight | 1.43 | 2.53 | 3.81 |
| **the same on curves** | 1.19 | 2.11 | 3.49 |

With curves through six heights instead of four, and with what else is said above, 1.15, 2.00 and
3.24 bits were left. (All of these with tables for this one level. The file has the same ones for all.)

**How the numbers are packed.** Real bytes, in bits for a height, and time for a height, all in all:

| | Monaco, 24 m | 49 m | 97 m | ETOPO, 1.6 km | 12.5 km |
|---|---:|---:|---:|---:|---:|
| what the chances allow | 1.159 | 2.034 | 3.275 | 1.708 | 3.027 |
| rANS, one state | 1.168, 5.5 ns | 2.042, 6.0 ns | 3.280, 6.4 ns | 1.719, 5.9 ns | 3.037, 6.8 ns |
| rANS, two | 1.169, 3.7 ns | 2.043, 4.2 ns | 3.281, 4.6 ns | 1.721, 4.2 ns | 3.038, 5.0 ns |
| **rANS, four** | 1.172, 3.5 ns | 2.046, 4.0 ns | 3.284, 4.8 ns | 1.723, 3.9 ns | 3.041, 5.1 ns |
| Huffman's codes, a table for each doubt | 1.496, 5.3 ns | 2.135, 5.3 ns | 3.361, 5.3 ns | 1.981, 5.4 ns | 3.131, 5.4 ns |
| Rice's codes, one for each doubt | 1.499, 4.1 ns | 2.183, 4.1 ns | 3.817, 4.1 ns | 2.078, 4.2 ns | 3.722, 4.2 ns |
| binary choices whose chances adapt, as in LZMA | 1.155, 7.8 ns | 2.015, 11.3 ns | 3.265, 18.4 ns | 1.686, 11.1 ns | 3.028, 17.8 ns |

Without any packing, with the numbers ready in memory, it is 1.1 ns. Huffman's codes take 2 to 28%
more and are not faster: a code takes at least one bit, also where nearly every number is 0. Rice's
codes take 7 to 28% more in about the same time. Chances that adapt save up to 2% and take two to four
times as long. (All but the one that was taken were written for this comparison only.)

**How many cells along the side of a tile.** Bits for a cell, with 12 bytes for what the file says
about each tile (this time with the sea before Monaco, which takes next to nothing):

| | 32 | 64 | **128** | 256 |
|---|---:|---:|---:|---:|
| Monaco, 24 m | 0.730 | 0.568 | 0.520 | 0.505 |
| Monaco, 49 m | 1.123 | 0.926 | 0.864 | 0.845 |
| ETOPO, 1.6 km | 1.994 | 1.774 | 1.700 | 1.671 |
| ETOPO, 12.5 km | 3.457 | 3.200 | 3.105 | 3.067 |

The time for a height is about the same. With 256 there would be 1 to 3% less to read, but always four
times as much to unpack and to keep.

**What a coarser level is.** How far its surface is from the finest one, how much the highest peak
loses, and bits for a height. For Monaco's degree with cells of 49 m, and six blocks of ETOPO with
cells of 1.6 km:

| weights | | 1, 2, 3, 4 levels up, m rms | highest peak, m | bits, finest level and two up |
|---|---|---|---|---|
| 0 1 0 (every second one) | Monaco | 1.4, 4.5, 11.1, 23.4 | -6, -6, -6, -60 | 0.854, 1.193, 1.390 |
| | ETOPO | 15, 38, 83, 156 | -160, -211, -442, -592 | 1.819, 2.315, 2.836 |
| **1 2 1** | Monaco | 2.0, 6.1, 13.9, 27.4 | -9, -20, -50, -133 | 0.841, 1.044, 1.167 |
| | ETOPO | 19, 48, 98, 164 | -220, -409, -625, -1136 | 1.809, 2.005, 2.325 |
| 1 6 1 | Monaco | 1.7, 5.2, 12.2, 24.5 | -8, -14, -32, -102 | 0.816, 1.082, 1.234 |
| | ETOPO | 17, 42, 88, 153 | -190, -332, -564, -975 | 1.758, 2.091, 2.492 |
| -1 2 6 2 -1 | Monaco | 1.2, 3.6, 9.1, 19.6 | -3, +8, +16, -49 | 0.928, 1.316, 1.546 |
| | ETOPO | 13, 32, 70, 135 | -100, -133, -230, -530 | 1.942, 2.553, 3.176 |

With weights below 0 a level stays closer to the ground. But it has heights that are nowhere, and it
takes a quarter to a third more on the coarser levels. 1 2 1 was taken because it is never beyond what
is there, because the mean height stays what it is, and because it is the smallest, all levels
together. It is also the one that loses most of a peak. That is what the bounds are for.

**Smaller things.** Twelve doubts instead of 24 cost 0.6 to 0.9%, one table for all numbers 10 to 14%.
One set of tables for the file takes 0.3% more than one for each level. Chances in 512ths take 0.5%
more, in 2048ths 0.2% less and twice the memory.

**What ships.** It had to be 3 MB at most. That is enough for four levels with short steps or for five
with long ones, and neither is the better one everywhere (measured [as below](#what-comes-out)):

| levels, steps on the last | bytes | cells | land: rms | within 10 m | within 100 m | sea: rms | within 10 m | within 100 m |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| **4, 20 m** | 2,889,614 | 12.5 km | 94 m | 46% | 89% | 106 m | 29% | 84% |
| 4, 40 m | 2,150,592 | 12.5 km | 94 m | 38% | 89% | 106 m | 25% | 84% |
| 5, 128 m | 3,617,914 | 6.2 km | 70 m | 19% | 92% | 60 m | 19% | 94% |
| 5, 192 m | 2,938,688 | 6.2 km | 76 m | 14% | 91% | 67 m | 14% | 92% |
| 5, 256 m | 2,346,228 | 6.2 km | 83 m | 12% | 86% | 76 m | 11% | 87% |

A fifth level is nearer to the ground on the whole: mountains and trenches are what it is best at. But
its plains and coasts are up to 96 m off, and on a map a coast is seen first. Light and shadow would show
it, too. Slopes on cells of 6.2 km, against those of the file with all detail: where land falls by less
than half a metre in a hundred, five levels with 192 m are 1.04 m in a hundred off (rms), which is more
than there is, and four with 20 m only 0.27. On all land it is 1.32 and 1.56, where slopes have 2.52 m in a
hundred. So it is four levels and 20 m. Once these heights are drawn both should be looked at.

## What comes out

`assets/ground.heights`, 2,889,614 bytes. ("Average" is how far a height may be from the average it stands
for, half a step. "Ground" is what the tiles say about how far the ground is from them, `off`: half of the
tiles say less than the first number, and none more than the second.)

| level | widest cell | tiles | bytes | bits for a cell | average | ground | lowest | highest |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 0 | 99.7 km | 6 | 40,694 | 3.31 | 80 m | 4,945, 6,186.5 m | -8,215.6 m | 5,600.0 m |
| 1 | 49.8 km | 24 | 102,860 | 2.09 | 40 m | 4,078, 5,780 m | -8,908.3 m | 5,828.9 m |
| 2 | 24.9 km | 96 | 496,244 | 2.52 | 20 m | 2,703, 4,379 m | -9,587.6 m | 6,111.5 m |
| 3 | 12.5 km | 384 | 2,242,036 | 2.85 | 10 m | 1,467, 3,489 m | -10,174.6 m | 6,333.8 m |

**Low land.** Until 25 December 2026 a height near 0 was told to the nearest step like all others, and of the 6,291,456 places of level 3 there
were 7,384 of land told as water and 5,759 of water told as land. Now there are none, for 6,984 bytes. On level 0 it had been 1,456 and 503 of 98,304. (The other tables on this page are of the file before that, and of others
made in the same way.) Nothing in [light and shadow](relief.md) changes by more than 1 part of 255, seen from 400 km above the
Netherlands and the Alps and 500 km above Bangladesh.

With all that is in the picture (`--levels 7 --step 4`), 123,170,206 bytes:

| level | widest cell | tiles | bytes | bits for a cell | average | ground | lowest | highest |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 0 | 99.7 km | 6 | 35,368 | 2.88 | 128 m | 5,010, 6,175.5 m | -8,192.0 m | 5,632.0 m |
| 1 | 49.8 km | 24 | 82,424 | 1.68 | 64 m | 4,072.5, 5,798 m | -8,883.6 m | 5,807.8 m |
| 2 | 24.9 km | 96 | 412,270 | 2.10 | 32 m | 2,682.5, 4,386.5 m | -9,557.6 m | 6,132.4 m |
| 3 | 12.5 km | 384 | 1,889,666 | 2.40 | 16 m | 1,474.5, 3,486.5 m | -10,155.2 m | 6,329.4 m |
| 4 | 6.2 km | 1,536 | 7,363,014 | 2.34 | 8 m | 675.5, 2,740 m | -10,513.2 m | 7,058.5 m |
| 5 | 3.1 km | 6,144 | 24,998,226 | 1.99 | 4 m | 267.5, 1,606 m | -10,684.3 m | 7,567.6 m |
| 6 | 1.6 km | 24,576 | 87,994,380 | 1.75 | 2 m | 2, 2 m | -10,748.7 m | 8,103.4 m |

The lowest cell of the picture has -10,752.1 m, the highest 8,157.4 m. So **level 0 loses 2.6 km of the
highest mountains and of the deepest trench**, level 3 1.8 km and 0.6 km. The bounds of the tiles there
say 8,158 and -10,753 m.

What a tile says is its worst place. How far the surface of a level is from the picture on the whole was
measured at the centres of all its 233 million cells, weighed by their areas:

| level | land: rms | within 10 m | within 100 m | sea: rms | within 10 m | within 100 m |
|---:|---:|---:|---:|---:|---:|---:|
| 0 | 247 m | 11% | 68% | 352 m | 6% | 49% |
| 1 | 177 m | 19% | 78% | 258 m | 11% | 61% |
| 2 | 130 m | 31% | 84% | 178 m | 18% | 72% |
| 3 | 94 m | 46% | 89% | 106 m | 29% | 84% |
| 6, with all detail | 18 m | 83% | 99.4% | 10 m | 89% | 99.9% |

Level 6 has cells about as large as the picture's, but at other places. The farthest off of all, by
1,547 m, is at 74.008° south, 25.808° west: the corner of a sheet of floating ice, 16 to 29 m high beside
2,900 m of water. In the picture this sheet is cut off along 25.00° west, as if two maps met there. So
cliffs of 3 km will be seen when somebody draws the floor of the sea.

## Is that the Earth?

**All of it together.** Land is what is higher than 0 here, also where it is ice that swims.

| | published | what ships | with all detail |
|---|---:|---:|---:|
| land | [29.05%](https://arxiv.org/pdf/1810.08658) | 29.12% | 29.11% |
| its mean height | [797 m](https://arxiv.org/pdf/1810.08658) | 792.8 m | 794.4 m |
| mean depth of the sea | [3,682 m](https://oceanservice.noaa.gov/facts/oceandepth.html) | 3,696.7 m | 3,696.6 m |

(The first two are from Eakins and Sharman, 2012, who used an older model of NOAA's.)

**Single places.** What is published, what the cell of the picture has there, and what the files have at
these degrees north and east:

| | at | published | picture | all detail, level 6 | what ships, level 3 |
|---|---|---:|---:|---:|---:|
| [Mount Everest](https://en.wikipedia.org/wiki/Mount_Everest) | 27.9883, 86.9253 | 8,848.86 m | 8,157.4 | 7,997.1 | 5,970.4 |
| [Mont Blanc](https://en.wikipedia.org/wiki/Mont_Blanc) | 45.8328, 6.8650 | 4,805.6 m | 4,008.6 | 4,060.8 | 2,583.4 |
| [Mont Agel](https://en.wikipedia.org/wiki/Mont_Agel), above Monaco | 43.7753, 7.4264 | 1,148 m | 968.3 | 846.1 | 338.4 |
| [Challenger Deep](https://repository.library.noaa.gov/view/noaa/33477) | 11.3733, 142.5917 | -10,935 m | -10,460.0 | -10,425.2 | -9,710.7 |
| [Dead Sea](https://en.wikipedia.org/wiki/Dead_Sea), its surface | 31.5000, 35.5000 | -439.8 m in 2025 | -427.0 | -427.6 | -399.6 |
| [South Pole](https://www.nsf.gov/geo/opp/support/southp.jsp) | -90 | 2,835 m | 2,833.9 | 2,833.6 | 2,836.7 |
| [Vostok](https://en.wikipedia.org/wiki/Vostok_Station), Antarctica | -78.4642, 106.8375 | 3,488 m | 3,493.2 | 3,490.9 | 3,486.7 |
| [Dome C](https://en.wikipedia.org/wiki/Dome_C), Antarctica | -75.0997, 123.3322 | 3,233 m | 3,265.7 | 3,266.6 | 3,267.7 |
| [Summit Camp](https://en.wikipedia.org/wiki/Summit_Camp), Greenland | 72.5796, -38.4592 | 3,216 m | 3,203.0 | 3,201.2 | 3,205.8 |
| [Salar de Uyuni](https://en.wikipedia.org/wiki/Salar_de_Uyuni), a plain of salt | -20.1338, -67.4891 | 3,656 m | 3,653.5 | 3,654.2 | 3,656.9 |
| [Lake Victoria](https://en.wikipedia.org/wiki/Lake_Victoria), its surface | -1.0000, 33.0000 | 1,135 m | 1,133.0 | 1,132.5 | 1,129.6 |

Where the ground is flat it is right to some metres on every level. Peaks and trenches are cut: the
picture itself has 691 m less than Mount Everest, because a cell is the mean of two kilometres of
steep ground, and 394 m less than the Challenger Deep even at the deepest cell nearby. (The Copernicus
DEM with its 30 m cells has 1,145.4 m on Mont Agel, 3 m less than is published, at 43.7708, 7.4197.)

**33 m too much at Dome C** are perhaps no mistake. The page calls the 3,233 m a height above the sea
and does not say where they are from. If they are over the ellipsoid, which is what satellites measure,
they have to be compared with another number: the geoid EGM2008 is
[39.2 m below the ellipsoid](https://geographiclib.sourceforge.io/cgi-bin/GeoidEval?input=-75.1+123.333)
there, so the picture has 3,226.5 m over that, 6.5 m too little instead of 33 m too much. Nobody has shown
that it is so.

## What the whole Earth would take with 30 m

**About 38 GB if no height may be off by more than 0.5 m (33 to 41), about 26 GB with 1 m (23 to 29).** That
is an estimate out of seven degrees. Out of one it was 20 to 35 and 15 to 25: too little, for flat land and
forests are not as smooth as they look from far away ([below](#seven-degrees)). Out of four it was 30 to 40
and 21 to 28. The plan was 25 GB. [The budget](../DATA.md#3-the-budget-of-100-gb) counts with 23 to 29.

Level 11 has cells of 49 m in the middle of a face and of 35 m on average, which is close to what the
Copernicus DEM has. On land that is 120,000 million heights. The land of Monaco's degree takes, with all
coarser levels (each with steps twice as long), 3.0 bits for each of them with steps of 1 m, 2.1 with 2 m.
If all land were like that, it would be 45 or 32 GB. But this degree is steep: 92% of the tiles with land
that ETOPO has are smoother. What the others take was reckoned in three ways before any of them was here:

- **As ETOPO sees it**, with cells of 1.6 km, the land of the Earth takes 0.44 to 0.6 times the bits of
  this degree, depending on the steps. If that is so with 30 m too, it is 20 to 27 GB with steps of 1 m and
  15 to 19 GB with 2 m. (Most of it has no trees and houses on it there.)
- **As the flat places in this degree see it**, where the ground falls by less than one metre in a
  hundred, a height takes two thirds of what it takes on average there. What is smooth over kilometres is
  not smooth over 30 m, with trees, houses, dams and the noise of a radar on it. If all land were like
  these places, it would be 29 GB with 1 m and 20 GB with 2 m. That is no upper bound: these are floors of
  valleys, 0.6% of one degree.
- **As a forest may see it.** [Nearly a third](https://www.fao.org/interactive/forest-resources-assessment/2020/en/)
  of the land is forest, and there this picture has the tops of the trees. How much these differ from one
  cell to the next is not known here. So plains were made whose cells differ by chance, and nothing else:

  | noise from cell to cell, rms | 1 m | 2 m | 3 m | 4 m | 5 m | Monaco's land in the same way |
  |---|---:|---:|---:|---:|---:|---:|
  | bits with steps of 1 m, all levels | 1.3 | 2.1 | 2.6 | 3.0 | 3.3 | 2.9 |
  | with steps of 2 m | 0.8 | 1.4 | 1.8 | 2.1 | 2.4 | 2.0 |

  With 3 to 5 m of noise a forest takes about what these mountains do. If all forests do, and the other two
  thirds are as ETOPO sees them, it is 26 to 35 GB with steps of 1 m and 19 to 25 GB with 2 m.

### Seven degrees

Six more degrees of the same source say more than any computation. All were measured in the same way: only
tiles of level 11 that lie wholly inside of the degree and are land for more than half, levels 10 and 9 with
steps two and four times as long, everything above counted as dear as level 9, and bits as the chances allow
them (rANS takes up to 0.9% more). Tiles that are mostly sea counted above; so Monaco's degree has 3.0 bits
there and 3.28 here.

| degree | ground that falls by less than 2 in 100 | bits a height, all levels, steps of 1 m | 2 m | if all land were like that, GB | |
|---|---:|---:|---:|---:|---:|
| N52 E005, Netherlands: flat, with towns and woods | 32% | 2.37 | 1.64 | 36 | 25 |
| S04 W061, Amazon: all forest | 23% | 2.85 | 2.02 | 43 | 30 |
| N43 E007, the mountains behind Monaco | 3% | 3.28 | 2.33 | 49 | 35 |
| N46 E007, the Alps | 4% | 3.37 | 2.41 | 51 | 36 |
| N27 E086, Mount Everest | 0% | 4.71 | 3.50 | 71 | 53 |
| N20 E051, dunes in the Empty Quarter | 22% | 1.78 | 1.17 | 27 | 18 |
| N72 W040, the ice of Greenland | 56% | 1.68 | 1.14 | 25 | 17 |

- **Flat land takes 0.7 of what the Alps take.** The picture has trees, houses, dams and the noise of
  the radar on it. So the first of the three ways above is out: ETOPO says that land takes 0.44 to 0.6 of
  what Monaco's degree takes on average, and here flat land with towns takes 0.72. Only sand and ice are as
  smooth as that, 0.54 and 0.51.
- **The highest mountains take 1.4 times what the Alps take**, but there are few of them.
- **Ice is no plane.** With steps of 1 m half of it is flat, and it costs nearly as much as dunes: the
  finest cells have the noise of the radar on them, 1.49 bits, while the level above has 0.57. (No tile of
  level 9 lies wholly inside of that narrow degree. It was counted as dear as level 10, which is too much.)
- **The forest is as rough as was feared**, like a plain with 3 to 4 m of noise from cell to cell.
- Heights are off by 0.29 m with steps of 1 m and by 0.56 m with 2 m (root of the mean square). The
  picture itself is off by [1.92 m](../DATA.md) on average.
- **If the packer may be off by a tenth of what a cell rises**, as the plan for real ground has it, steps of 1 m
  take 12% less in the mountains, and less than 1% less in the forest and on flat land.

**For the Earth:** nearly a third is forest, and if a seventh is steep, a quarter flat with towns and fields,
a tenth ice and the rest like dunes, it is 38 GB with steps of 1 m and 26 GB with 2 m. It is 33 and 23 if
the forests of the north are a quarter less rough than this one, and 41 and 29 if steppes are half way
between dunes and fields and the mountains half way between the Alps and Everest. That mixture is a guess.
What each kind of ground takes no longer is.

### Water on its coarser levels

**The plan, not tried yet.** Heights of coarser levels are averages, and an average with any land in it is above 0. So narrow water goes
([how wide it has to be](ground.md#known-flaws)), and a shore moves out into the sea. When the heights of the whole Earth are made, a mask of land and water is
averaged beside them, with the same weights:

- A place of a coarser level is land where the mask has one half or more, and then its height is the average of the land in it alone.
- Else it is water.

File and reader stay as they are: what is above 0 is land, as now. What that costs in bits, and whether shores then jump when a level changes, has to be measured.

Level 12 has cells of 17 m on average and 24 m at most, less than the 31 m that the picture has from north
to south, and four times as many of them. It would take two to three times as much, most of it for detail
that the picture does not have. The floor of the sea comes on top: 0.12 GB as it is here. NOAA has it with
cells of 15 seconds too, 16 times as many, which was not measured.

**What could still be saved** was looked at, and is not worth it so far:

- **Tiles that are not there.** Of the file that ships none has nothing to say. With 30 m seven of ten tiles
  are sea, for which that picture has nothing but 0. Each takes 28 bytes here, 12 at the beginning of the
  file and 16 for its states: 0.5 GB of 23 to 41. The list alone would need 600 MB of memory, so for that
  many tiles this file is the wrong one anyway ([below](#known-flaws)).
- **Longer steps in the sea.** Tiles without any land take 29% of the file that ships and 55% of the one with
  all detail. If steps were twice as long there, 7.5% of the first would be saved and 15% of the second, with
  steps four times as long 14% and 25%. (With 30 m nothing: that picture has only 0 there.) But then what
  ships would be up to 20 or 40 m off there instead of 10 m, borders with tiles that have land would have to
  be told with the steps of those, and each tile would need a mark and an error of its own. Whether the
  floor of the sea needs its steps is seen once it is drawn.
- Not tried: longer steps inside of a tile where the ground is rough (not on its borders), and leaving out
  a level where the picture has no more detail.

## Over the geoid

These are heights over the geoid EGM2008, about what the sea would have without tides and currents.
The engine's globe is the ellipsoid WGS84. The geoid is
[between 106 m below it and 85 m above it](https://en.wikipedia.org/wiki/Geoid). So whoever puts
these heights on the globe as they are puts them up to 106 m too high or 85 m too low. Mountains keep
their shape, for the geoid is smooth. But it matters as soon as something is put on this ground that was
measured with satellites, a plane for instance.

What it takes to correct that, all of it together with the picture, before anything is averaged:

- NOAA has the height of the geoid for the same cells:
  [`ETOPO_2022_v1_60s_N90W180_geoid.tif`](https://www.ngdc.noaa.gov/mgg/global/relief/ETOPO2022/data/60s/60s_geoid_gtif/ETOPO_2022_v1_60s_N90W180_geoid.tif),
  426,406,081 bytes. Both numbers of a cell only have to be added. If it is the same kind of file the
  gate can read it as it is.
- A smaller one is that of the PROJ library,
  [`us_nga_egm08_25.tif`](https://cdn.proj.org/us_nga_egm08_25.tif), 80,585,622 bytes, with cells of
  2.5 minutes. That is enough for something so smooth, and the gate reads it, for [surveys over the ellipsoid](#several-maps-one-ground).

With one of them the sea is no longer at 0: whoever draws its surface has
to know the geoid as well. So it may be better to keep it apart, in some levels of its own. The file says
over what its heights are, and a reader that does not know it refuses the file. So heights over the
ellipsoid can never be taken for these.

## Budget

- **The file** has 2.88 MB. What reads it, and makes [slopes](relief.md) of what it reads, is 14 KB of the program.
- **Time.** A tile takes 54 to 62 µs on one core of an Apple M1 Pro, 3.2 to 3.7 ns for a height, with
  its checksum and its bounds. In `atlas` it is [about twice that](relief.md#measured): nothing there works on several
  numbers at a time. On a small ARM core nothing has been measured yet.
- **Memory** is taken once, when a file is opened: 75 KB for the file that ships and 0.66 MB for the one
  with all detail, which is 66 KB for the chances and 18 bytes for each tile that there is. More than the
  caller allows is refused before any is taken. Whoever asks for tiles holds them, 67 KB each as they come
  out, and 85 KB to work in for each thread. Reading takes nothing more (all of that is asserted).
- **Reading.** The beginning of the file has 7.8 KB, or 395 KB with all detail. Then a tile of level 3
  has 6 KB, one of level 6 3 KB, the largest of all 13 KB.
- **Making the file that ships** takes 55 s of one core of an Apple M1 Pro and 221 MB of memory at most, the
  one with all detail 109 s and 481 MB. (With much other work on the same machine it was 145 s and 345 s on
  the clock.) The picture would take 933 MB: only 64 MB of it stay in memory, those parts that were needed
  last. The numbers of all tiles would take still more. So every tile is worked out twice, once to count
  them and once to pack them. At the end the ground is gone over once more, to see how far it is from what
  came out.

## How it is judged

- **From a picture to heights** (`assembler/tests/heights.rs`). The tests write small pictures of an
  Earth with 1 to 5 cells to a degree, and send them through the gate, the assembler, the file and the
  reader. Every height that comes out on every level is compared with an average that is worked out in
  another way, in `f64` and in one formula from the finest level: half a step is the limit, also on all
  edges and corners of the cube and at the poles. Closer to 0 than that it is a whole step, and land has to be land. All levels have the same mean height, to 0.2 mm. Places
  that are asked for by their latitude and longitude have the height of the hills that the picture was
  made of. Bounds have to hold every cell of the picture, and 200 single peaks and holes, also beside a
  border. How far a tile is from the ground is worked out in a second way, for both ways to cut its cells.
- **No cracks**: on every level all borders of all tiles are compared to the last digit.
- **The file** (`crates/atlas_gate/tests/heights.rs`) is written by the tests in a second way, slowly and
  place by place, with Lagrange's formula for the curves. What the reader makes of it has to be the
  same to the last digit, in whatever order tiles arrive. Every rule is broken once, every bit of the
  beginning is wrong in turn, and files that were made on purpose, with sums that fit, may say what they
  want: either it is within the bounds or it is refused.
- **What is to be expected** (`crates/atlas_geo/tests/heights.rs`): ground that bends evenly is expected
  exactly as it is, and neighbours expect the same on their border whatever is beside it. Any place on
  the two triangles of any cell is on the ground, and a quarter that has the heights of the coarser tile at
  its places is the same ground everywhere.
- **The file that ships** is the one whose checksum is above. It is compared with places on Earth whose
  height is known, and with the coasts of the [land](land.md) that ships, which others have made: wherever
  the ground is as high on a coast with the sea in the east as on one with the sea in the west, both are at
  the same place. Over 800,000 km of coast the ground is 0.4 km too far west and 0.4 km too far south, for
  cells of 12.5 km. If it were 5 km off the test would say so (it tries).
- 234 deliberate defects in `tests/mutants` (`geo_heights_*`, `geo_tile_*`, `gate_heights_*`, `gate_tiff_*`, `planes_*`, `surveys_*`,
  `assembler_ground_*`, `assembler_heights_*`, `assembler_pack_*`, `xtask_heights_*`) are
  noticed by these tests, and those that are about planes by `assembler/tests/planes.rs`.
- **During development** the file with all detail was compared with the picture itself, on 27,880 random
  places of all levels, in a second program with averages of its own: off by at most 112.7, 63.7, 31.8,
  15.95, 7.998, 3.999 and 2.0001 m on the levels 0 to 6, where 128, 64, 32, 16, 8, 4 and 2 are promised.
  Somebody else has done that with all 543 million places of it, and with programs written for that
  alone: none was farther off than half a step and 0.2 mm.
- **NOAA's authors** [compared their picture](https://essd.copernicus.org/articles/17/1835/2025/) with a
  satellite's laser: 7.2 m rms on land, for its cells of 15 seconds.

- **A part of the Earth** (`assembler/tests/part.rs`): its heights are held against averages of the picture in `f64`, those beside it against what is
  said to be there, and on all levels from 4 to 11 land is land and water is water in a plain with a coast.
- **Several maps** (`assembler/tests/surveys.rs`): surveys whose heights are a formula, on both planes, one with a hole, one within another, one over an ellipsoid that is 37 m
  lower. What the file should have is worked out place by place in `f64`: the four cells around each place, the distance to the nearest square with a hole, the averages.
  At thousands of places on each level it is held against the file, and all neighbours against each other. At a shore the map around the survey is wrong by up to 60 m to
  both sides, and has no more than the survey's shore in the end. There is a cloud out in the sea, too, and a pit on land. Single cells that are 40 m lower or higher than flat ground are in the bounds of
  all tiles that they are in. Where the shore of the picture is 95 m beside that of the survey, in the sea or on land, the ground has that of the survey.
- **Several files** (`xtask/src/heights/surveys.rs`): sheets of two surveys beside and over each other, and pictures that end at each other. Four pictures and a survey are one steep slope
  (`every_picture_stands_where_it_says`): one that stood a single cell beside its place would be 9 m off or more, and 2 m are allowed.

## What drawing them will need

This was written before anything was drawn. [The ground](ground.md) says what became of it.

- **First light and shadow only**, on the map as it is: one image with the slopes of all cells, which the
  globe's program reads for every pixel. What follows is for a surface that is really there.
- **The level** comes out of `off`, which is known before a tile is read: so many metres, seen from so
  far away, are so many pixels.
- **The coarser tile as well.** A coarser level is an average, not every second height of the finer
  one. So nothing stays where it is when a tile takes the place of a coarser one: each corner has to
  move from where the coarser surface is to its own height. Both grids are there when a tile has just
  been unpacked.
- **Borders between two levels.** Tiles of one level fit together. Where level 6 meets level 5 there
  would be gaps: half of the tiles have less than 64 m on their borders, 9 of 10 less than 174 m, the
  worst 988 m. They can be closed exactly. What a tile's parent has on the border is, to the last digit,
  what the neighbour of that level has there. So a tile whose border stands on the surface of its parent
  fits, as long as neighbours are never more than one level apart.
- **Slopes.** On its border a tile knows only one half of the ground around a place. If light is worked
  out from that, the borders are seen. So the first row of the neighbour is needed as well.
- **One unit for all tiles of a level** if heights are to have 16 bits on the way to the GPU. They are
  enough for a tile (33 KB). But if each tile had a scale of its own, neighbours would round the same
  height differently, and there would be cracks again. Each may begin at a height of its own, a whole
  number of units, and the unit of a coarser level has to be a multiple of the finer one's.
- **The geoid**, or the decision to do without ([above](#over-the-geoid)).
- **A surface for the sea.** This is the ground, also under water.

What to measure first: how long a tile takes on a small ARM core, and how many triangles a phone draws
while it turns (a tile has 32,768).

## Known flaws

- Heights are over the geoid, the rest of the engine is over the ellipsoid.
- **Peaks are cut**, on every level, and by the picture itself. The file knows how much only for a tile
  as a whole, by its bounds.
- **`off` is a worst case.** It is the most of a whole tile. One cliff in the sea makes a tile look bad
  that is right everywhere else.
- The coast in these heights is not that of [the land](land.md), which comes from other maps. On the whole
  they are at the same place ([above](#how-it-is-judged)), but not everywhere: with cells of 12.5 km there
  is land below 0 and sea above it. A quarter of the Netherlands is really lower than the sea behind its dikes. Lakes are what they are in ETOPO: the Caspian Sea and Lake Superior
  have their floor, Lake Victoria and Lake Titicaca their surface.
- **A survey across 180 degrees east** would have the 30 m map in a strip up to 32 places wide there: where they are is worked out for every 32nd place, and what is between two of them goes straight, from +180 to
  -180 degrees as well. ArcticDEM has such places, on Wrangel Island for one. That was read in the program and not tried.
- **A rock that is lower than 3 m** and close to a shore is not there if the 30 m map does not know it, and land within 100 m of one that is not higher than 0.1 m is water, a
  flat quay for instance ([why](#several-maps-one-ground)).
- **What the satellites have wrong is in it.** On steep slopes ArcticDEM has waves and steps that are not there, and its water is up to 2 m off. Lakes are ground, as high as their surface was.
- **swissALTI3D has no trees, houses or bridges**, and ArcticDEM has some of them, as lumps. Where they are is not said.
- **Heights of two countries do not meet.** LN02 is up to half a metre above EGM2008, and nothing is taken off.
- **Neither this file nor what makes it is for 30 m.** What the file says about each tile has to be in
  memory as a whole, 18 bytes for each: 0.6 MB up to level 6, 604 MB up to level 11. There [the world's
  container](../ROADMAP.md) has to take over. A tile is a block that can be read on its own, once the
  coarser one is there. The assembler keeps all levels up to the second before the finest in memory, which
  would be 550 GB for cells of one second.
- A tile cannot be read without all coarser ones in its place. One wrong bit in a coarse tile takes all
  finer ones with it.
- Neighbours are not compared by the reader, only by `xtask heights`. A file that was made on purpose can
  have cracks.
- On level 0 there is nothing to expect the first places from, so they are told from 0. That costs
  about a bit for each cell there, 12 KB in all.
- The file is made on one core.
- All times are from one kind of processor, which had other work as well. Nothing was measured on a phone.
