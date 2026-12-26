# Geodesy, sun, Moon, planets and stars (`atlas_geo`)

WGS84 constants, geodetic <-> ECEF, surface normal, ENU basis, a numerically
stable ray/ellipsoid intersection, the last two and height also for an ellipsoid with longer axes (`Ellipsoid`), [the direction to the sun](#where-the-sun-is) in ECEF,
[where the Moon is](moon.md#where-it-is), as a place in ECEF, and
[where the planets are](planets.md#where-they-are), as directions with the light that comes from
there, and [how the sky of the stars is turned](stars.md#where-they-come-from), with what is held in memory
of each.

**Places and areas** are how map data is held in memory, whatever format it came
from. A `Place` is a latitude and a longitude in whole steps of 1e-7 degrees, 8
bytes: 11 mm apart at most, the resolution of OpenStreetMap; rounding moves
nothing by more than 8 mm. `Areas` are rings of places, all in one list, with
where each ring and each area ends. That rings have three places or more and do
not repeat any is checked when `Areas` are made, whoever makes them. `Lines` are courses of two
places or more in the same way. A line may have several: a river goes on behind a lake.

**The globe in tiles** (`cube`). A cube around the globe, each of its six faces
quartered again and again. It is seen from the centre, in the space in which the
ellipsoid is a sphere. So what is straight on a face is straight wherever it goes on,
in a plane through the centre, and two faces agree about every place on their edge.
Tiles of latitude and longitude, or of Mercator's map, shrink to nothing at the poles or
never get there. Here no place is special, and the smallest tile of a level covers a
fifth of what the largest does. Level 6 has 24,576 tiles of 156 km. A tile knows the one that it is a
quarter of (`within`) and its place in a list of all of its level (`number`: quarter by quarter, so
that what is near on the ground is mostly near in the list), and `Tile::seen` says in which one a place
is, and where.

**Metres around a tile** (`Plane`). The plane that touches the ellipsoid in the middle of a tile,
with the ways to the east, to the north and up as its axes. What stands on the ground there,
[buildings](buildings.md) for a start, is counted in it: small numbers, and true lengths. Beside
that place the ground is lower than the plane, by 8 cm at 1 km; `ground` says by how much.

**Areas in tiles** (`mosaic`) is what [the land](land.md) draws. A `Mosaic` has every area once
for each level of detail. Its pieces are tiles that are empty, full, or have outlines: chains of
corners on 4096 steps, with the area on their left, from border to border or closed. Coming
round the border of a tile, inside and outside take turns. A `Builder` checks all of this,
whoever makes the mosaic, so whoever draws it need not. [The assembler](assembler.md) makes
them, [the gate](gate.md) reads them.

**Lines in tiles** (`strokes`) are the same for [rivers and borders](lines.md). `Strokes` have the
same tiles. In each are strokes: two corners or more on the same 4096 steps, and a rank, which says
how much of the ground a pixel shows when the line begins to be seen (`seen_from`). First come those
of lines that are drawn as a whole, then dashes, and both stand in the order of their ranks: what is
seen from farthest away first. The rank of a [road](roads.md) says one thing more: the last bit is 1
for a motorway, and the others say from where it is seen (`road_rank`, `road_seen_from`).

**What is in one tile** can be a `Mosaic` or `Strokes` of its own: it begins with the four quarters
of that tile where another begins with the six faces, and promises the same. That is how
[one file for the Earth](store.md) is read piece by piece. A `Builder` can make one after the other in
memory that it takes once (`with_room`, then `begin` for each).

**Heights in tiles** (`heights`) have [a document of their own](heights.md). A `Grid` has 129 x 129
heights of the ground, and between them two triangles in each cell (`Grid::ground`). `finer` says what
is to be expected of a tile when the one is known that it is a quarter of. The assembler and the reader
share it, so both expect the same.

**What covers the ground** (`cover`) has [its own document](cover.md) as well: a class for each of 256 x 256 cells and for one
more on every side, and the questions that a tile is told by, which the assembler and the reader share.

**Photos of the ground** (`photo`) have [theirs](photos.md): a colour for each of 256 x 256 cells and for four more on every side, and how a tile is told
after the coarser one, which is shared in the same way.

**Names of places** (`names`): a place, whether it is a country or a town, from when on it is seen,
a rank as well, and 1 to 63 bytes of text. `Names` are in the order in which they matter, all texts
in one piece of memory. What a text may consist of is checked when one is added: no control
characters, no space but single ones between words. [What draws them](names.md) chooses from the
front.

## Where the sun is

The Earth's way around it is an ellipse (Meeus, *Astronomical Algorithms*, second edition, chapter 25), and the
other planets and the Moon pull at it. The theory VSOP87 (P. Bretagnon and G. Francou, 1988; the book's appendix
III) says what that does to the Earth's longitude, as a list of waves. Of those that are over in less than 200 years
the largest are taken. Six slower ones are in the mean longitude, as what they come to in the year 2000 and what they
gain in a century. In seconds of arc, against the reference below at 9,872 moments from 1950 to 2050:

| waves | none | 3 | 5 | 8 | **11** | 14 | 20 |
|---|---:|---:|---:|---:|---:|---:|---:|
| furthest off | 29.5 | 17.4 | 12.9 | 7.8 | **4.5** | 4.6 | 4.1 |
| root mean square | 9.6 | 5.5 | 3.8 | 2.4 | **1.5** | 1.3 | 1.1 |

A wave takes 8 bytes, and all of it 0.11 µs on an Apple M1 Pro, as it ships. (It was 0.05 µs.) The simpler formulas
that were here before, those of the *Astronomical Almanac*, were up to 36.5" off, 10.9" in the root mean square.
Nobody sees that in the sun alone: it is a fiftieth of its width. But an eclipse is where sun and Moon stand to each
other, and 36" there are almost 70 km on the ground. From 1950 to 2050 there are 144 in which the middle of the
shadow meets the Earth. Held against the references of the tests for sun and Moon:

| | with the simpler formulas | with these |
|---|---:|---:|
| the middle comes too early or too late by | 18.5 s, at most 50 s | **6.5 s, at most 19 s** |
| and passes beside where it should by | 9.4 km, at most 23 km | 9.0 km, at most 24 km |

(The first number is the root mean square. The way beside is the [Moon's](moon.md#where-it-is) error, not the sun's.) And far from
now, with the clocks as the Jet Propulsion Laboratory has them there: 3.5" beside its place in 1800, 9.5" in 2100, and 0.05° in the
years 1000 and 3000. It was 53", 31", 0.12° and 0.07°.

## What the tests prove about the Sun

`crates/atlas_geo/tests/sun.rs`, at 9872 moments, every 3.7 days from 1950 to
2050. The expectation is a truncated VSOP87 series with nutation and
aberration (Meeus, *Astronomical Algorithms*, chapter 25), itself held to two
published worked examples (Meeus 25.b; NREL/TP-560-34302, table A5.1) to
0.0003°, and to 24 places from the ephemeris DE441 of the [Jet Propulsion
Laboratory](https://ssd.jpl.nasa.gov/horizons/), from which it is 0.5" off at most.

| quantity | largest error | rms | allowed |
|----------|---------------|-----|---------|
| along its way among the stars | 4.5" | 1.5" | 5", 1.6" |
| the same against DE441, 24 times | 2.9" | 1.5" | 5" |
| right ascension | 0.0063° | | 0.015° |
| declination | 0.0028° | | 0.006° |
| direction over the ground | 0.0061° | 0.0037° | 0.015° |
| sidereal time against the IAU 1982 definition | 0.023 s (0.0001°) | | 0.03 s |

Right ascension and declination are held against a sun that is seen from an Earth whose axis nods, and here
it does not. That is most of what they are off, about 19" and 9".
Sidereal time also reproduces Meeus' examples 12.a and 12.b within 0.002 s.
The slips these tests must notice are in `tests/mutants/geo_*.mutant`.

## Known flaws

- `ecef_to_geodetic` is a fixed-point iteration that is not valid within
  ~50 km of the Earth's centre. Going "to the core" needs a robust closed
  form (e.g. Vermeille 2011).
- **The Earth's axis does not nod.** In 18.6 years it goes round a small ellipse, 9" and 7" to either side of where it
  is on average, and everything in the sky with it. That is left out for sun, Moon, planets and stars alike, so
  they stand right to each other, and over the ground up to 0.3 km beside where they should.
- The engine takes UTC for UT1 (up to 0.9 s, or 0.004°, not in the numbers above) and ignores polar motion. That, the
  nodding and what is left of the sun put the terminator up to 0.8 km beside its place, on the ground and in the
  air; in the air a quality tier resolves the shadow's edge only to its view
  step (`docs/parts/atmosphere.md`).
- Between two places an outline is straight in latitude and longitude, as in the
  files it comes from. Over long distances that is neither the shortest way nor a
  constant heading on every map.
- A tile at a corner of the cube shows five times as much detail per square kilometre as
  one in the middle of a face, for the same size in memory.
- A `Mosaic` does not know whether neighbours agree about an outline that crosses their
  border, nor whether outlines cross each other inside of a tile. Nor do `Strokes` know
  whether a line that ends at a border goes on behind it.
- Heights are ellipsoidal, but those of the ground ([heights.md](heights.md)) are over the geoid
  EGM2008. Up to 106 m are between them, and nothing here turns one into the other yet. So "sea
  level" is not available.
