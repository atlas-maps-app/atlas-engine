# Assembler (`assembler/`)

Makes the engine's world files out of map data. It is a developer's tool: what ships is what
comes out of it. So far that is nine files: the land, the lakes, the ice, the rivers and the
borders of the Earth, the heights of its ground, the names of its countries, seas and towns, the
letters for those, and the stars:

```
cargo run -p xtask -- land ne_10m_land.zip           # makes assets/land.mosaic
cargo run -p xtask -- land --check ne_10m_land.zip   # proves that it was made of that
cargo run -p xtask -- lakes ne_10m_lakes.zip         # assets/lakes.mosaic
cargo run -p xtask -- ice ne_10m_glaciated_areas.zip ne_10m_antarctic_ice_shelves_polys.zip
cargo run -p xtask -- rivers ne_10m_rivers_lake_centerlines.zip       # assets/rivers.strokes
cargo run -p xtask -- borders ne_10m_admin_0_boundary_lines_land.zip  # assets/borders.strokes
cargo run --release -p xtask -- heights ETOPO_2022_v1_60s_N90W180_surface.tif  # assets/ground.heights
cargo run -p xtask -- names ne_10m_populated_places_simple.zip ne_10m_admin_0_label_points.zip \
    ne_10m_land.zip ne_10m_admin_0_boundary_lines_land.zip ne_10m_geography_marine_polys.zip \
    OpenSans-Regular.ttf
                                                     # assets/places.names, assets/open_sans.letters
cargo run -p xtask -- roads ne_10m_roads.zip FILE    # roads, which do not ship
cargo run -p xtask -- stars stars.csv                # assets/stars.lights
cargo run --release -p xtask -- cover --to FILE ESA_WorldCover_10m_2021_v200_N42E006_Map.tif  # what covers the ground
cargo run --release -p xtask -- cover --osm luxembourg-261223.osm.pbf --country LU --to FILE  # the same for a country
cargo run --release -p xtask -- photos --to FILE --name PLACE --when DAY --notice TEXT swissimage-dop10_*.tif  # photos of the ground
cargo run -p xtask -- world earth.world              # areas and lines in one file, which does not ship yet
```

The first three are areas, which most of this is about. [Lines](#lines) go a shorter way, and
[names](#names) and [letters](#letters) one of their own. [One file](#one-file) is what areas and
lines will be in one day. Heights have nothing to do with any of
these: [they are in a document of their own](heights.md), also where they come from, how they are made,
what they take, and what is refused. What is made of the list of stars, and when two of them are one, is
in [their own document](stars.md#where-they-come-from), too.
What covers the ground comes out of ESA's WorldCover or, for a country, out of OpenStreetMap, does not ship, and has
[a document of its own](cover.md) for the same reasons. So do [photos of the ground](photos.md), which come out of SWISSIMAGE and do not ship either.
Buildings come out of OpenStreetMap, and are about something else as well:
[they have their own document](buildings.md) too.

## Where they come from

[Natural Earth](https://www.naturalearthdata.com/), which is in the public domain, and for the
letters [Open Sans](https://github.com/googlefonts/opensans), a typeface under the SIL Open Font
License 1.1. The stars are from [Sky Map (Stardroid)](https://github.com/sky-map-team/stardroid), Copyright (c) 2026
Penterakt LLC, GPL-3.0-or-later. None of these files is changed, and only the smallest of Natural Earth's is in this
repository.

| file | what for | bytes | SHA-256 |
|------|----------|------:|---------|
| `ne_10m_land.zip`, version 5.1.1 | `assets/land.mosaic` | 3,269,070 | `e547d749445eaa0964aba76738090ec88f5e63c4585122170f98c67a7ea922dc` |
| `ne_10m_lakes.zip`, version 5.0.0 | `assets/lakes.mosaic` | 2,349,685 | `0803a06f9c3cb4671d89b68c48b142aad9366ba40f665245e12a913fbc61722a` |
| `ne_10m_glaciated_areas.zip`, version 4.1.0 | `assets/ice.mosaic` | 1,644,604 | `de6ff396ab7eee8cbe2146030cc29278ef67c468e5675c748b1372e241ecbbff` |
| `ne_10m_antarctic_ice_shelves_polys.zip`, version 4.1.0 | the same | 163,651 | `1d421d2487e2721a6e0aee8187e008c9bd8f0adbf4a5297b8503f7bf3c30b04d` |
| `ne_10m_rivers_lake_centerlines.zip`, version 5.0.0 | `assets/rivers.strokes` | 2,079,507 | `ded71b01870855ccfe19b51f2ec14c9bb48fae23c0e9f3c11974d426433b5c38` |
| `ne_10m_admin_0_boundary_lines_land.zip`, version 5.1.0 | `assets/borders.strokes` | 1,036,202 | `16ead035f539c8b6c23650c5845d86ad3556553e7456bdf9b4730210f26aacbe` |
| `ne_10m_populated_places_simple.zip`, version 5.1.2 | `assets/places.names` | 652,145 | `2963ee08f7743f13f37d5243acd77a2f7a510e26a36c7e04b920f1b381f2b251` |
| `ne_10m_admin_0_label_points.zip`, version 5.1.0 | the same | 179,189 | `5b3fe5b5c31e69d44ce4c60026e85241e8c9a82619d8df620a1941d3819afac3` |
| `ne_10m_geography_marine_polys.zip`, version 5.1.0 | the same | 940,563 | `a2d3395904c41e718e02c3ec5bc988712164c524c236fad32d95d282ca303b2a` |
| `OpenSans-Regular.ttf`, version 3.003 | `assets/open_sans.letters` | 147,528 | `c53aceea2dcf5b4098099c0c4d0a061d17e178a049317b42a422b1a9f7f8eb59` |
| `stars.csv`, as of 2026-12-15 | `assets/stars.lights` | 300,370 | `c63bd6e09c23c1979716877fc88035adc0d8963472b69648ea8ac9e6ee7e0c4e` |
| `ne_110m_land.zip`, version 4.1.0 | the tests, in `assembler/tests/data/` | 69,700 | `1926c621afd6ac67c3f36639bb1236134a48d82226dc675d3e3df53d02d2a3de` |

Those of Natural Earth are at `https://naciscdn.org/naturalearth/10m/physical/`, borders, places
and label points at `https://naciscdn.org/naturalearth/10m/cultural/` and the last one at
`https://naciscdn.org/naturalearth/110m/physical/`. The typeface is in the directory
`fonts/ttf` of its own repository, and the stars are in `stardroid-v2/source-data` of theirs, as of commit
`6210669a651093faad16f9a3a7817c9b55af70a6`. They enter through [the gate](gate.md), like everything that
comes from outside.

What is made of the typeface is a changed version of it in the sense of its licence, stays under
that licence and not under the one of the engine, and never goes without
[`assets/open_sans.txt`](../../assets/open_sans.txt), which says so, names its authors and has
the licence in full. Application bundles carry it too. It is the same with the stars and
[`assets/stars.txt`](../../assets/stars.txt), only that their licence is the engine's own, or any later version of it.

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
That is done twice: for every area by itself, to know on which side of its edges it is, and then
for all together, where it is enough to count them. All of that takes 83 to 115 bytes for each
corner of Natural Earth's files. With long edges, areas in each other and whatever else was
tried it was never more than 120, if the places at which edges are cut are counted as corners.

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

1. **On the globe.** Every ring has the land on its left, since all areas are one (`union`). Between two
   places a map's outline is straight in latitude and longitude, on the globe a curve: it gets as many
   corners as that curve asks for, and is off by 5 mm at most, less than half a step. (A meridian is
   straight on the globe, too. A parallel half way to a pole has some 160 corners in each degree.) It is
   worked out from the smaller one of the two places to the larger one, so two areas that share an edge
   have the same curve, whichever way each of them goes. Where it leaves a face of the cube
   ([geo.md](geo.md)) it is cut, in space, so that both faces have the same numbers for a place on their
   edge.
2. **In whole numbers.** Then every corner goes to one of the 2^30 units across a face, 11.9 mm each in its
   middle: an eighth of a step of the finest tiles that there can be (`whole.rs`). From there on all is
   exact, or rounded in one way. And the sine that it all begins with is of our own (`sine.rs`). The
   functions of a system's library do not promise their last bit, and those of macOS have another one than
   this for 48% of 200,000 angles. (Tiles meet along the meridians of 0, 90 and 180 degrees, and faces along
   those of 45 and 135. There sine and cosine are 0 and 1, or both the same.)
3. **Cells** are the tiles of the last level (`grid.rs`). An outline is cut where it goes from one to
   the next. Where that is is a fraction, and is rounded once, for both of them.
4. **What is inside is counted** (`cells.rs`). For each face the map is asked about one place: the first of 64,
   spread evenly, that is more than 4 units, 5 cm, from every outline. Every outline between that and the
   lower left corner of a cell leads out of an area or into one. So it is known how many hold what is
   there, also in the middle of a town, where no place is far from an outline.
5. **In each cell the areas become one once more**, as in `union`, out of that number and of what is in the cell:
   what was closer together than a unit may lie on each other now, or have changed places. On the border
   between two cells is an outline where it is inside on one side only.
6. **Outlines are joined** from cell to cell and over the edges and corners of the cube (`ways.rs`), each
   with the one that has the same part of what is outside on its right. So two holes that touch are two.
   Where a map ends, at 180 degrees and at the poles, the land does not, and nothing is left there, for it
   is inside on both sides. Where the two ends do not fit, what is left over is a coast.
7. **Tiles** (`mosaic.rs`, `tiles.rs`). For each of seven levels the outlines are cut where they come to
   another tile. Only then corners are left out: neighbours agree about their border to the last
   step, whatever becomes of the outline between. No part of an outline moves by more than 4 steps, that is
   0.7 pixels when a tile is drawn as large as it may be. An island smaller than 0.6 square pixels is left
   out, unless it is long and goes [from tile to tile](#a-tile-by-itself). But it has tiles on the next level,
   where it may be large enough. A closed outline keeps more than half of its area. What a tile is at its
   corner, land or sea, is known from the cell that is there, less the islands and lakes around that corner
   that are left out.
8. **The file** is written after the description in `crates/atlas_gate/src/mosaic.rs`,
   and read through the gate once before it is kept.

## What comes out

| | areas in the files | rings | rings as one | pieces | corners in tiles | bytes | in memory |
|---|---:|---:|---:|---:|---:|---:|---:|
| `assets/land.mosaic` | 11 | 6,838 | 6,832 | 9,462 | 1,122,848 | 2,619,004 | 4.9 MB |
| `assets/lakes.mosaic` | 1,355 | 1,597 | 1,522 | 4,582 | 354,869 | 819,981 | 1.6 MB |
| `assets/ice.mosaic` | 2,044 | 2,778 | 2,360 | 1,874 | 419,559 | 928,916 | 1.8 MB |

The land is made in 2.8 s on one core of an Apple M1 Pro, with 380 MB of memory at most, the
lakes in 0.8 with 115 and the ice in 1.2 with 142. (Work of one thread, the least of six runs, on a
machine that had much else to do.) A quarter to a third of that is `union`, which is done two or
three times: the tiles want to know for themselves that nothing overlaps. The way of before, which
cut outlines on the map and not in whole numbers, took 1.6 s with 250 MB, 0.7 and 1.0.
[Land, lakes and ice](land.md) draws them.

The land, level by level:

| level | a step in the middle of a face | tiles | with a coast | corners | most in one tile |
|------:|-------:|------:|------:|--------:|------:|
| 0 | 3,114 m |     6 |     6 |  20,655 | 8,658 |
| 1 | 1,557 m |    24 |    24 |  42,681 | 6,834 |
| 2 |   779 m |    96 |    81 |  78,221 | 6,957 |
| 3 |   389 m |   332 |   225 | 130,520 | 5,104 |
| 4 |   195 m |   912 |   584 | 200,356 | 2,922 |
| 5 |    97 m | 2,368 | 1,421 | 283,210 | 2,303 |
| 6 |    49 m | 5,724 | 3,343 | 367,205 | 1,381 |

Seven levels, because Natural Earth's finest land is made for maps on which ten
kilometres are a millimetre. An eighth would show its corners, not more of the coast.

**How corners are written** was measured on the land, when it had 1,130,336 corners. As
differences in groups of seven
bits they take 2.40 MB, 2.1 bytes each. One byte for two small ones: 2.47 MB.
Differences of differences: 2.39 MB. Close to the best that a code for their sizes could
do: 1.97 MB, 18% less. The simplest was taken. Compression is a matter for the world's
container, which will hold much more than this.

## Lines

A line has no inside, so nothing has to become one area, and [what draws it](lines.md) can do
with less (`strokes.rs`):

1. **What a line is** says the table that comes with the shapes: its kind, and from which level
   of the maps that are usual on the web it should be seen. Four times that level, rounded, is
   its rank. The kinds are a list in `xtask/src/lines.rs`, and one that is not in it is an
   error. Rivers that are dry for a part of the year are dashed, and so are borders that are
   disputed, indefinite, not recognised or a line of control. Zones beside a border and leased
   land are left out.
2. **Courses become one** where two of one kind end in a place, and no third one does. In the
   file a border is cut wherever another one begins. Each part would be simplified by itself,
   and its dashes would begin anew.
3. **On the globe, on faces and in tiles** they are what outlines are: curves off by 5 mm at
   most, cut at the edges of the cube and at the borders of tiles, and then without the corners
   that can go while nothing moves by more than 4 steps.
4. **Dashes** are 48 steps long and 56 apart, 4 to 8 pixels of an ordinary screen and 5 to 10.
   (Towards the edges of a face of the cube tiles are no squares: there they have 3 to 10, and 3
   to 12.) They are counted along the line, through all tiles that it passes, anew for each level.
   The file says of every stroke whether it is a dash (1,867 for rivers, and 6,614 for borders). In
   a tile they stand behind the lines that are drawn as a whole, for on a finer screen they need
   [other tiles](lines.md#how-it-is-drawn).
5. **Not every level has all lines.** A tile that has finer ones is never drawn larger than 724
   pixels. A line that nobody would see in it even then is not in it. The last level has all,
   for nothing takes its place, however close somebody comes. (All but what is a point there: a
   border in the file is a metre long, and a step 49.)

| | lines in the file | drawn | dashed | pieces | strokes | corners | bytes | in memory |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `assets/rivers.strokes` | 1,473 | 1,473 | 11 | 8,218 | 18,564 | 568,297 | 1,389,985 | 2.6 MB |
| `assets/borders.strokes` | 515 | 505 | 67 | 4,646 | 12,953 | 183,934 | 479,799 | 0.9 MB |

They are made in 0.35 and 0.13 s on one core of an Apple M1 Pro, with 87 and 32 MB of memory at
most.

**Roads** are lines like these (`xtask/src/roads.rs`), and their table says of each from when on it
should be seen. [There](roads.md#from-when-on) is what comes out. A rank says it in another way for them, so
`strokes_seen` is told how, and so is `strokes_of`, which makes [one tile alone](#a-tile-by-itself). Whatever
they are told is always so many quarters of a level, and those are counted: the last digit of a system's
library does not decide in which tiles a line is.

| level | rivers: tiles | with a line | corners | most in one tile | borders: tiles | with a line | corners | most in one tile |
|------:|---:|---:|---:|---:|---:|---:|---:|---:|
| 0 | 6 | 5 | 1,868 | 608 | 6 | 6 | 4,200 | 1,326 |
| 1 | 24 | 14 | 5,523 | 954 | 24 | 15 | 7,258 | 1,767 |
| 2 | 76 | 52 | 19,865 | 1,233 | 60 | 42 | 12,423 | 1,671 |
| 3 | 232 | 142 | 49,917 | 1,490 | 168 | 114 | 20,395 | 1,102 |
| 4 | 636 | 456 | 112,127 | 906 | 456 | 282 | 31,700 | 628 |
| 5 | 1,824 | 1,355 | 161,917 | 481 | 1,132 | 699 | 45,811 | 402 |
| 6 | 5,420 | 3,791 | 217,080 | 406 | 2,800 | 1,551 | 62,147 | 263 |

## A tile by itself

`mosaic` and `strokes` need the whole Earth before they make any part of it. `mosaic_of` and `strokes_of`
do not. They make what is in one tile of any level, and all that is finer there, out of the things that
touch it and nothing else. It is the same to the last corner as what comes out for that tile when all of
the Earth is made at once, for it is made by the same steps: only the cells in the tile and those around it
are looked at, and the map is asked about one place for each face of which there are some. So parts of
the Earth can be made one after the other, or on several machines, or once more when something there has
changed, and they fit.

In which order outlines stand in a tile, and where a ring begins, is told by the first edge of the map that
is in them. For that each thing has an id that is the same for everybody. In which order things were read
says nothing.

**What somebody needs for a tile** is one number: all that comes closer to it than a 64th of its side, or
than one tile of the last level if that is more, and what holds all of it. The rim goes on over the edges of
the cube (`rim.rs`). `tiles_near_areas` and `tiles_near_lines` say for each thing for which tiles it is
needed. What lies in an area as a whole they say by tiles of coarser levels, however many of the level it holds:
of all that is north of 60 degrees those are 4.4 million on level 12 of 16, told by 28,288. A line counts where
each of its courses ends, also if nothing of it is left in whole units: two others that end there are one because
of it, or are not.

Why that is enough: an outline that goes round less than 19.2 square steps is left out, and how much it goes
round only those can say who have all of it. If all of it is in the tile, whoever makes that has it. One that
goes on in another tile is left out only if it is shorter than 64 steps, and the rim is as wide as that. So
an outline that goes on behind the rim is drawn, whoever looks, and nobody has to see its end. (Half of that
would do, for what is made begins with the quarters of the tile, whose steps are half as long.)

**What is narrow and long is drawn where it goes from tile to tile**: a wall some metres wide, or a gap between
two areas that do not quite touch. In a tile that it goes through it is a way there and back beside itself, and
nobody sees anything between the two. To leave it out somebody would have to know all of it, however far away it
ends. Where all of it is in one tile it is left out, as everything else that goes round so little. (Most gaps
are closed before that, see [above](#areas-that-overlap-become-one).)

**Dashes cannot be made so.** They are counted from where a line begins, and that may be anywhere on the
Earth. In a tile that is made alone such a line is there as a whole, and is marked: the file has a place for
that. For the engine to make the dashes out of it is a step of its own. Until then rivers and borders have
to be made for all of the Earth at once, as `strokes` does.

How long it takes to make everything in parts, on one core of an Apple M1 Pro, against all at once (seven
levels, without reading the archives and without `union`):

| | at once | in tiles of level 0 | 1 | 3 | 5 |
|---|---:|---:|---:|---:|---:|
| land | 2.7 s | 3.2 s | 5.0 s | 23 s | |
| lakes | 0.8 s | 0.8 s | 0.8 s | 1.1 s | 2.9 s |
| ice | 1.5 s | 1.3 s | 1.6 s | 2.1 s | 7.9 s |

What is needed for a tile near the coast is needed for its neighbours as well. So smaller parts take more work
all together, and less memory each.

**In which order.** The one file has a tile before its quarters, and says of a coast there where it goes on
([store.md](store.md)). That takes least if what follows each other in a tile does so in its quarters. So the
edges of a ring count from where it comes to another face, and not from where the map begins with it: with
that the land would be 0.2% larger. Islands and lakes whose ids say nothing about where they are take 0.5%
more than such that are numbered from south to north. And `strokes` numbers a line that is one out of several
pieces from one end to the other. Whoever makes one tile cannot, for he does not know the pieces that are
elsewhere: with the numbers of the pieces all rivers of the Earth take 3.4% more in the one file, borders 2.6%.
(Both as if none of them were dashed.) For the picture it does not matter in which order lines of one kind are
drawn, nor for that of areas: whoever writes such tiles to a file may sort them.

## Names

Neither of the first two files is a list of countries with a place for each name, and neither
says how large a country is as one sees it. That is worked out (`xtask/src/names.rs`,
`names.rs`):

1. **Towns** are the 7,341 of the first file, each at its place, with the level from which on it
   is to be seen, one later than the file says, for the names of countries come in between. Two
   that are seen from the same level on are in this order: capitals first, then by how many
   people live there. Marks for the direction of writing go, and several spaces become one. A
   name with a letter that the typeface does not have is written without its accents, as the
   file has it, too: that is one of all, Tarabulus.
2. **A country has the name that most of its towns say.** (They do not all say the same.) What
   has a place for its name in the second file but no town there, 35 far islands and the like,
   is called what is written at that place, with "I.", "Is.", "Fr." and "S." in full. **What is
   wrong in the files is put right**, by a list in `xtask/src/names.rs`. Twelve towns have
   another name there than here. One of them has that of another town (Maradi that of Niamey),
   three are written wrongly, one lacks its accent, seven have the name or the spelling from
   before, unlike others in the same countries; all but the accent are in the table as well, in
   other columns. One town is there twice. Seven countries lack accents or a hyphen, or say more
   than their name ("Macau S.A.R"). Each of these has to be found, or the command stops: a later
   edition of the file may have it right.
3. **Its name stands about where there is most room for it.** The second file has places for the
   parts of each country and for its islands, up to 517. For the largest part that nobody else
   claims there are one to twelve. Of these the one is taken that is farthest from a coast or a
   border. (Svalbard and Tokelau have towns of their own in the first file, and are parts of
   Norway and of New Zealand in the second one. What is there is theirs.) That is about the
   middle, and many have their capital there, which nobody would see under the name of its
   country. So [the name moves aside](#where-it-hides-least) if it can.
4. **From when on it is seen** follows from how large it is, and that from its towns: half of
   them are farther away than so much from the one that is nearest to all together. If it has
   more room around its name than that, or no towns, it is as large as this room. (Not from its
   area: the north of Canada and of Russia is empty, and there is no list of areas in the
   files.) The name is seen from the first rank on which it is no longer than 3.6 times that, a
   letter being 9.4 pixels wide: Russia and Canada before level 1, Antarctica, Brazil, China and
   India soon after it, the United States of America, whose name is long, on level 3 as France,
   and small islands on level 5.5 at the latest.
5. **Until when** follows from the same number: 3.6 times that is taken to be how wide the
   country is, and the rank on which it is as wide as 1024 pixels is written down, too. The
   names of towns stay.
6. **Seas**, bays and straits are 306 areas of a file of their own, with the levels from which
   on and until which each is to be seen, and its English name. The halves of the Atlantic and
   of the Pacific have the same one there, so they are called what another column says. Eleven
   have none and are left out. The name belongs where there is most room: to the place that is
   farthest from the outline of the sea and from every coast in the map of land, for the outline
   leaves many islands out (`seas.rs`). For that the six faces of the globe are quartered, the
   one that may have the best place first, until none can have one with a hundredth more room
   and a kilometre. From there [it moves aside](#where-it-hides-least) as the name of a country
   does, inside of its sea and not over islands. A sea is as large as it has room there, or half
   as large as a square of its area if that is more. It is seen when the file says so, or on the
   first rank on which its name is no longer than 3.6 times that, in the type that it has on
   this rank. And it is until it fills a picture, or until the file says so, if that is later.
7. **What is said by hand** of seas, in `xtask/src/names.rs`. Of ten the file has nothing but
   shreds along a coast, the Strait of Gibraltar and the Scotia Sea among them. Most room is at
   one end of an ocean, of the Mediterranean in its east and of Prydz Bay under its ice. These
   19 have their places and sizes there. Of 16 the outline takes in more than what has the name:
   that of Bristol Channel reaches into the Celtic Sea, that of Gulf St Vincent into the next
   gulf. For them it is said which part of it counts, between which degrees. And four are called
   otherwise than in the file: Curonian Lagoon (there Kaliningrad), Cook Inlet, Hangzhou Bay and
   Uummannaq Fjord. This has to fit the file, or nothing is made. Which ones needed it was found
   by holding all places against the coordinates that Wikipedia has for 266 of the 294.

All are written in the order in which they matter: from how far away they are seen, countries
before seas and those before towns, the larger first.

| from level | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| countries | 2 | 4 | 29 | 40 | 48 | 137 | | | | | |
| seas | | 7 | 9 | 11 | 32 | 57 | 60 | 99 | 19 | | |
| towns | | | 11 | 19 | 64 | 171 | 923 | 4,370 | 1,371 | 171 | 241 |

That is a file of 153,751 bytes, and 193,206 in memory until the engine has made its own list of
it.

### Where it hides least

Places are tried in rows and columns around the one with most room, an eighth of that room apart
and up to five times as far away as it is wide, as far as one comes from one to the next without
crossing a coast or a border, and with half as much room at least. Of those the name stands
where least is to be said against it, which is the sum of these:

- **What cannot be read there**: for how many ranks another name hides this one or is hidden by
  it, if one looks straight down with the north above. Two names are out of each other's way
  when they are 24 pixels above each other or 8 beside each other. A name that is seen a level
  later than the first of them counts half.
- **How little room there is**: 4 times the part of the most room that is missing.
- **How far it is**: 8 at the end of the country, and less in proportion. (Without that fewer
  capitals were hidden, but "United Kingdom" stood in Scotland and "Germany" in Bavaria. With
  half as much again it were 35 for a level or more.)

Towns are where they are. Of the countries the larger ones choose first, and the others go out
of their way, too. Seas come after all countries, the larger ones first, for a sea has room
beside them and a small country has none beside it. From right above, a picture of 1280 x 720
has had this many of 200 capitals later than their rank says because the name of a country was
there:

| later by | 1 level or more | 2 | 3 | 4 | all together, levels |
|---|---:|---:|---:|---:|---:|
| where there is most room | 51 | 27 | 16 | 7 | 134 |
| where it hides least | 26 | 12 | 9 | 6 | 71 |

Brussels was hidden for four levels and a half, and now for one, Madrid for three and a half and
now not at all. Those that are left are mostly in countries that are not much larger than their
capital: Vatican City, Malé, Hamilton, Monaco, Vaduz and San Marino are the six in the last
column.

Seas take next to nothing from the others. From right above each of the 7,895 names, on 65
quarters of a level:

| names of seas | none | where they have most room | where they hide least |
|---|---:|---:|---:|
| countries are seen on fewer quarters by, all together | | 9 | 4 |
| towns | | 24 | 14 |
| towns that are seen two quarters later or more | | 7 | 4 |
| seas are hidden themselves on | | 103 of 4,110 | 56 of 4,110 |

## Letters

[What draws names](names.md) wants to know of every place around a letter how far it is to the
edge of its ink. The typeface has outlines: curves, and parts that may overlap, as C and its
cedilla do. So (`letters.rs`) curves become straight pieces, off by at most 0.05 of 1024 steps
in the size of the type. Pieces are cut where they meet others, and of the parts only those stay
that have ink on one side and none on the other. Then every 1/40 of the size in both directions
a sample is taken: the distance to the nearest piece, a byte, 168 at the edge, more inside. Rows
and columns that are far from all ink are left out. Only what names need is made, 146 letters
with 212,986 samples, and one of them is the dot of the towns: 214,466 bytes.

Names and letters together are made in 0.6 s on one core of an Apple M1 Pro, with 69 MB of
memory at most. (To know how much room there is, coasts and borders are in boxes within boxes,
`edges.rs`. One that is farther away than what was found already is not looked into.)

## One file

`write_world` puts areas and lines in tiles into one file, in blocks that are read by themselves
([store.md](store.md)). `xtask world` does that with the five files of areas and lines that ship, reads
what comes out block by block, and keeps it only if every tile has the corners that went in and every
block fits into a slot of 128 KB (`atlas_land::size` counts what the engine would make of it).

1. **Every piece is told** with the help of the one above it. Which chain follows which way through
   that is up to the writer. It takes those that begin next to each other and have the same rank, in
   the order in which both come, so that as many corners as possible have a guide. A corner of the way
   that a chain has within a step is that corner, moved; what lies between is told by how far along and
   aside it is; and what is neither is a step.
2. **Cut into blocks** of 16 KB, from the finest pieces up: a block takes in all that is below its first
   pieces, and gives away the heaviest until it is small enough (S. Kundu and J. Misra, "A linear
   tree partitioning algorithm", 1977). The engine is to have slots of the same size in the GPU's memory, one
   for each block. So `write_world_for` is told, too, how much of a slot each piece needs, and
   cuts until every block fits. Four quarters are always in one block: if they need more there is no
   file, but an error that names the tile.
3. **Codes for each block** (D. A. Huffman, 1952), for the symbols that are in it. If one would be
   longer than 9 bits, rare symbols are taken for more frequent ones.
4. **The order**: level by level, along a curve that leaves no neighbour far behind (D. Hilbert, 1891),
   and at each place one layer after the other.
5. **Places and sums**, from the last block to the first: a block has the sums of those below it. In
   each of these is what the piece above it has, so that it can be read with that and with no other.

It takes 0.6 s for the five files (built as `cargo run` does), and 96 MB of memory. Areas or lines of a
single tile, as they come out of a block, are refused: a file has the whole Earth.

## What it refuses

Memory goes by the size of a file, and time too, as long as it is a map. A small file that is
made for it could take any amount of both. So there are limits, far above what maps need, and
what is beyond them is refused, within some seconds:

| no more than | Natural Earth's finest land | what is refused |
|---|---:|---|
| 1,000,000 places where edges cross | none, and 61,326 together with the next coarser land | 1,600 lines from pole to pole that all cross |
| 4,000,000 places on edges where others end | none | 2,100 copies of an outline beside one with 2,000 corners |
| 200,000,000 times an edge is compared with another one that is near, and as often with a place | 153,011 and 917,979 | 10,500 long areas side by side; 1,200 lines through one place; 80 areas between curves from pole to pole and half way round the globe (after 7 s) |
| 10,000,000 points on curves | 1.6 million | 250 such lines, once they are to be tiles |
| 2,000,000 borders of tiles that outlines or lines pass on the last level | 8,000 | 8,000 strips from pole to pole |
| 500,000 dashes | none, and 3,224 for its borders | a line that goes 200 times to and fro over 80 degrees, on 10 levels |
| 4 units, 5 cm, to the nearest outline from all of 64 places on a face, or on what is looked at of it for one tile | in none | no map; for one tile alone 64 islands 20 cm wide, one at each of these places |

The last one goes by what is looked at, and for one tile those are other places than for the whole Earth. So one tile
can be refused where the Earth is not, if somebody puts islands there. By chance that does not happen.

Within all of these, and with a file as large as `xtask` reads (64 MiB), the most memory that
was found is 1.3 GB, for a million houses, one every 20 m, on 11 levels. That is 13 s of work.
760,000 short lines take 820 MB and 5 s, and one line that goes to and fro 4.19 million times
460 MB and 2 s.

Where edges cross in tiles is looked for in each cell by itself, but counted over all of them. So a small file cannot
take more than one at that limit does. Two combs across each other with 990 sides each, in one cell, cross 980,100
times: a file of 32 KB, 1.1 s and 208 MB on 10 levels. With 300 sides each and in eleven cells they cross 990,000
times: 108 KB, 1.1 s and 184 MB. In twelve cells they are refused after 0.7 s, and in 512, a file of 5 MB, after 2 s
and with 327 MB.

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
  the limits above is passed once and has to refuse, and tiles do so before they take memory. What is worked
  on in cells has one limit for all of them together: the outlines of 510 strips from the south to the north and
  of as many from the west to the east cross more than a million times, but no more than some thirty thousand
  times in one cell.
- **What is repaired**: a lake on an island in a gap goes with it. What a hole measures is
  compared with Simpson's rule on a thousand parts of every edge. A continent whose eastern half
  ends a little before the map does has no coast there.
- **It does not matter where a map ends**: 3,000 globes, each of 72 parts with ice or without,
  are cut open at any longitude. Their holes are the same ones, as large as those parts are, and
  the same are closed, across the end of the map, around a pole and in the corners of the map.
  In the tiles they are, too. In 3,000 more, holes that touch in a corner are two everywhere,
  and each can be closed without the other. And 150 globes of triangles have the same holes,
  whichever of three meridians their map ends at.
- **Where tiles meet along a meridian** (0, 90 or 180 degrees) 320 areas with a side on it are
  in the same tiles on all levels, and 250 lines are there from end to end, dashed or not.
- **Half of the Earth** is there on all levels, also with most of its corners in one place. How
  large a ring is, is compared with what lies between two parallels and two meridians.
- **Two areas that overlap are refused, two that touch are not**: 3,000 worlds, against the
  sizes of what they are one by one and together.
- **A cut a few centimetres wide**, hundreds of kilometres long, makes no tile sea, and a wall
  like that makes none land: 400 of them, at each side of all tiles that they pass. Nor do small
  islands anywhere in a tile, at its corner or at all the places at which a face is asked first.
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
- **Lines are where the map has them, and nothing else is** (`tests/strokes.rs`), asked both
  ways in latitude and longitude: at every 2 km of a line there is a stroke no more than 4.73
  steps away, and at every place of a stroke a line of its rank. All coasts of the Earth, as
  lines of one rank and of any, on six levels. And 400 lines on up to ten levels that wander
  over the faces of the cube, their edges and corners, a pole, both ends of the map and the
  borders of tiles. If a line goes round, no stroke of it ends where none goes on, in the next
  tile or on the next face.
- **Dashes** of 30 lines on five levels: every one is there, the gaps are empty, and all
  together are as long as they should be, to 2%.
- **A line in pieces**, in any order and some of them the other way round, is drawn as the whole
  one: 40 lines of 60 places. Three that end in one place stay three. And of 960 lines, dashed
  and not, two of which meet each time, the same is drawn whether the others are there or not.
- **Tiles made alone are those of the whole Earth** (`tests/alone.rs`), corner for corner and in the same
  order: more than 10,000 tiles with something in them out of 120 worlds of areas, and as many out of 200 of
  lines, on 2 to 16 levels. These are coasts of any shape with lakes and islands, fields side by side whose
  edges are drawn one way and the other, blocks that end on borders of tiles, cuts and walls some centimetres
  wide, and lines in pieces, over each other and away from each other, at the edges and corners of the cube,
  at the poles, and where maps end. Each time what is needed for a tile is asked first, and nothing else is
  given, in another order. The same for all coasts of the Earth at 1:110 million, as areas and as lines, in every
  tile of three levels. (Once it was done with the sources of all that ships, on the levels 0, 1, 3 and, but
  for the land, 5: 96,740 tiles, and none is another one.)
- **Where such a tile could go wrong**: 107 areas whose outline lies on the side of what is looked at, to the unit,
  or passes the corner of a cell there within four, and 216 walls ten centimetres wide that end behind the rim or
  before it, straight or round a corner, with a bar on their end in the tile. Holes, islands and lines of some
  millimetres, of which nothing is left in whole units, at the places at which the map is asked, and between two
  other lines. And islands and lakes that meet in a point: the islands have one outline together, and the lakes two.
- **For which tiles a thing is needed**: what comes closer than a 64th of their side, at sides and corners of tiles
  and faces, and not what does not. For all that is north of 60 degrees as many as a circle of that size
  passes and holds, told by few. It takes no longer for each tile if there are more than 65,536 of them.
- **A road that is made alone** is in the same tiles as any other line there that is seen from as far, in 100 of
  these worlds.
- **A place is inside if, and only if, an area holds it**, asked in whole numbers on the map: more than 9,500
  places in 80 such worlds, most of them a few steps from a coast. And no corner that is drawn is farther from
  a coast than half a step each way.
- **Parts of an outline stand in the same order in all tiles of all levels**: stars around edges and corners
  of the cube, with 40 points each.
- **Nothing is drawn where two fields meet**, however their common edge is drawn. No tile is land because of an
  island on its corner that is too small for it, nor sea because of such a lake: about 190 of each, at corners
  of tiles, faces and maps.
- **What is narrow is drawn only if it goes from tile to tile**: 60 walls, five centimetres wide and up to some
  thousand kilometres long, on all levels, made with the whole Earth and tile by tile.
- **How much is another corner than before** (`tests/fractions.rs`): against another program that cuts as it was
  done before, in fractions, and rounds once. Of 4,242 tiles with coasts of the Earth at 1:110 million on seven
  levels 4,122 are the same, and none has another number of outlines. In the others both are within what each
  of them may be beside the coast.
- **Every machine makes the same files** (`tests/alone.rs`): areas and lines made by chance, and the coasts of the
  Earth at 1:110 million, once as areas and once as lines in pieces, some of them dashed. All bytes of a file
  make one number, and that has to be the same everywhere.
- **Our sine** is held against numbers of 120 bits, in 100,000 angles: no more than 3 units in the last place
  beside them. And all bits of 200,000 numbers together make one number that has to be the same everywhere. The
  curves that are made with it: all points of 399 edges all over the map lie where the program that ships has
  them, and between two of them no edge is half a step of the map beside its place.
- **Names** (`tests/names.rs`): 60 times four places on an island like an hourglass with a
  border through it, whose distances to coast and border are measured in another way. The name
  is at the one that has most room, and on the rank on which it fits, not the one before. 30
  countries with one to nine towns, some far away, are as large as their towns are apart, and
  fill a picture on the rank on which they should. The same names come out in the same order in
  whatever order they are given, and what cannot be a name is refused.
- **Names of seas** (same file): 24 waters with a coast that goes in and out and three islands,
  17 km to 1000 km wide, each once with the islands in its outline and once only in the map of
  land; one across the end of the map, and one around each pole. How much room there is anywhere
  is found on finer and finer grids: no place has more than the one that is chosen, to a
  hundredth and a kilometre. The same for 36 of which only what is between two corners on the
  map counts, and for two as large as oceans, the larger one around a corner of the cube on
  which the search begins. 90 with towns, a country on an island and a larger sea: what is said
  against each place is worked out once more, none that the name can come to is better by more
  than 0.4 of a rank, and all other names are where they are without it. In a channel that has
  no way out to the north or south the names of two stand side by side. Of those that ship none
  stands on land, and 40 are where an atlas has them (`tests/e2e/tests/names_chosen.rs`).
- **Names beside others** (same file): 315 countries with up to eleven towns around their
  middle, half of them beside a larger one. What is said against a place is worked out once
  more, on a flat map. No name has left its country, all have half of the room there is, and of
  up to 2000 other places none is better by more than 0.4 of a rank. Against the middles 3.1
  times as much is to be said. The names that ship are looked at from above 24 capitals: all are
  there a level after their rank at the latest, and their countries with them
  (`tests/e2e/tests/names_chosen.rs`).
- **How far it is to the nearest coast or border** (`edges.rs`) is held against all of them, one
  by one, for 1 to 1000 edges and 1600 places.
- **Letters** (`tests/letters.rs`): every sample is off by half a step of a byte at most, that
  is by rounding, from the distance in closed form for letters of rectangles, with holes, in
  typefaces of three sizes. For curves, and for a dozen random outlines that go across
  themselves and each other, it is held against places all along the outlines, half a unit
  apart. Parts that overlap make the same letter as one that was drawn in one go.
- **One file of all**: the five files of areas and lines come out of it as they went in, tile by tile and
  corner by corner, and so do 200 worlds made by chance, in which pieces are like those above them
  or not at all, and blocks as small as they can be or as large as all. No block of what ships is
  larger than was asked for, but for its tables and for the first of each layer, which has all six
  faces. The blocks fill the file, without a gap, and tiles
  that follow each other in it lie beside each other. A name that is none, two of the same or too
  many are refused.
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
  a corner. It is done for a whole file at once, before anything becomes tiles.
- **Outlines closer to each other than about two centimetres become one, or change places.** On a map they are
  apart. On the globe every corner goes to a whole unit, 11.9 mm in the middle of a face, and what is between
  them may be nothing then, or less than nothing. It is not drawn, whichever it is, and no tile is anything
  else for it: tried with 400 cuts and walls, up to some centimetres wide, and with 120 worlds made by chance out
  of coasts, fields and such cuts and walls. (In the ice of Antarctica is a cut 8.6 km long and 4.6 m wide, whose
  mouth is 2 mm wide. That closes, and what is left is a hole too small to be drawn. It is as wide as a tenth
  of a step of the last level. Before, that level showed it at a third of the places along it, and levels 4
  and 5 showed it 100 and 139 m wide.)
- **A file made to be slow can be slow.** How long it takes to make one area goes by the number
  of corners times how many edges pass one parallel. With five of Natural Earth's files on each
  other those are 315 at most. A comb with 100,000 teeth, each a kilometre long, takes 8 s and
  47 MB, and one with twice as many four times as long.
- **Lines are simplified by themselves**, as outlines are: a border that is a river, and a river
  that ends at a coast, may be up to 4 steps beside it.
- A line's rank is a quarter of a level, so it is seen up to an eighth of a level sooner or
  later than its table says. A border without a number (4 km around an island in the Uruguay) is
  seen from as far away as its other half.
- An edge from pole to pole that goes half way round the globe is a curve with 57,000 corners,
  2.2 MB in tiles. Nobody draws such an edge, but a file of 3 KB with 200 of them is let in and
  takes 450 MB.
- **How large a country is** is a guess from where its towns are, and so is from when on and
  until when its name is seen. Tonga is seen before level 3, for its two towns are 305 km apart,
  on islands that are a point there. Of 14 countries whose widths are in atlases the name goes
  when the picture shows 0.5 to 2.1 times as much as they are wide ([names.md](names.md)).
- **Names are what Natural Earth says**: "København" beside "Munich", and what belongs to whom,
  as with borders. A reviewer went through its towns and found the mistakes that are put right
  (above). There will be more: some towns are called as they were years ago, Allahabad for one.
- **Where a name hides least** is only known for who looks straight down with the north above,
  and for the names that are in the file. From elsewhere it may hide others.
- To know how large a country is, every town of it is asked how far it is to every other one.
  That is 1.6 million distances for the 7,341 there are. For the planet's villages there has to
  be another way.
- What makes all of the Earth has everything in memory at once: that will do for these files, not for the
  planet's buildings. For [a tile by itself](#a-tile-by-itself) only what touches it has to be there. But nothing
  gathers that yet. What puts all into one file takes 27 bytes for each corner of the five together, 59 to 73
  for each of them alone, and 180 where there is nothing but islands of three corners. Its time grows with
  the square of the outlines in a tile, because each is compared with all before it: as `cargo run`
  builds it, 4,000 tiny islands in one tile take 0.08 s and 16,000 take 1.4 s.
- When blocks are cut, what stands before each tile (whether there is anything in it, and whether there
  is something finer) is not counted. It is a bit or two. Only where nearly all tiles are empty blocks
  become larger than was asked for: 131,070 of them are one block of 16 KB.
- What ships is made for all of the Earth at once. [A tile can be made by itself](#a-tile-by-itself), but a file
  has the whole Earth or nothing, and what would gather the sources for a tile is not there
  (`docs/ROADMAP.md`, increment 15).
- **Between two areas that share a border, but not its corners, slivers are left** that are up to two units
  wide, 2 cm: one of them has a corner in the middle of an edge of the other one, and that goes to a whole
  unit beside it. They are too narrow to be drawn in most places, and long enough not to be left out. Areas
  that became one in `union` before have none. Sources whose neighbours have the same corners, as OpenStreetMap
  has, have none either.
- **For which tiles a thing is needed** is told by the thing alone: of an area all of its outline counts, also
  where another area hides it. Those along its outline are told one by one: for a strip 11 m wide once round the
  Earth 154,144 on level 14 of 16, which are 1.8 MB. What passes more than 2,000,000 borders of tiles by itself is
  refused, as whoever makes a tile of it would. But many things that pass fewer have no limit together.
- **A tile costs all corners of the things that it needs**, also those on the other side of a continent. Of what
  is far away nobody needs more than whether it holds one place in the tile.

## What the reviews found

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

A third reviewer read all of it again when the lines had come. They compared all seven levels of
the five files with the archives, by programs of their own: 870,000 places of lines and more
than 200,000 of areas. Nothing was wrong but that the border of a metre is missing. What was
wrong was what other maps would have become:

| what happened | now |
|---|---|
| Areas with a side along 90 or 180 degrees were refused, the higher ones more often: 356 of 1,000 up to 3,000 km high. For a computer the sine of 180 degrees is not zero, so such a coast was now on one side of a border of tiles and now on the other. | these meridians are exact. In the land that ships 52 corners moved, in 26 of 9,462 tiles, by 3 steps at most |
| Dashes along 90 degrees could be missing for the same reason, and nobody was told. | they are there, and what is in no tile is an error |
| Gaps were closed without asking whether that can be refused: `xtask` came to a halt at an area with 6,000 narrow holes. | it says why |
| Two gaps that touch in a corner on the 180th meridian were one, and too large to be closed. | two, as everywhere |
| This document gave 480 MB as the most that lines and outlines may take. | see [above](#what-it-refuses) |

A fourth one read how [a tile is made by itself](#a-tile-by-itself), and held some 35,000 tiles that were made alone
against the whole Earth, with worlds by chance, with outlines aimed at the rules, and with the sources of land, lakes
and ice. Where anything of a thing is left in whole units none was another one. Two things that come to one unit made
a difference, and five planted defects passed all tests:

| what happened | now |
|---|---|
| A line of some millimetres was needed for no tile. But two others that end there are one because of it, or are not. Whoever made that tile had one line in two parts, or two as one. | it is needed where its courses end |
| A hole of some millimetres, around the one place at which the map is asked about a tile, made all of that tile sea, and an island land. Nobody has such a hole by chance, but somebody can make one. | what comes to one unit holds nothing |
| Outlines exactly on the side of what is looked at, and what is on the end of a wall that goes out of the tile, were right. If they had not been, no test would have noticed. The same for outlines that meet in a point. | [tests](#how-it-is-judged), and planted defects |
| Where edges cross was counted in each cell, and not in all of them: 80 KB took 127 MB, and twice as many twice as much, without end. | [counted together](#what-it-refuses) |
| To say for which tiles a strip once round the Earth is needed took more than a minute on level 14 of 16, for all of them were sorted again after each cell. What lies in a ring around the pole was told one by one, 17.7 million tiles on level 13, which took 223 MB. | 0.25 s; 61,398 tiles, 11 MB |
| One tile can be refused where the whole Earth is not. This document did not say so. | see [above](#what-it-refuses) |
