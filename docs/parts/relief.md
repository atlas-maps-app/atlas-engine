# Light and shadow on the ground (`atlas_relief`)

How much the ground rises to the east and to the north, everywhere on Earth: worked out from its
heights ([heights.md](heights.md)), as an image that the program of the globe can read. Nothing reads it
yet, so `atlas` is as large as it was.

## The image

It lies on the six faces of a cube, as everything does that covers the whole globe here, and a program
reads it in a direction: there are no seams, no poles where rows run together, and no tiles to look up.

- **Its texels are the cells of the tiles** that the heights are on. With the four levels that ship each
  face is 1024 texels wide. That is the finest level, and the coarser ones are the smaller copies that a
  GPU wants of every image. Nothing is averaged over tiles, and a texel never lies across two cells.
- **A texel has the slope of its cell**: how many metres the ground rises on a metre of way on the
  ellipsoid, to the east and to the north. It is the mean over the cell, which the four heights at its
  corners say.
- **Smaller copies than a whole face has cells** (64, 32, … 1) are made of the same six tiles: there it is
  the mean over a square of cells. At a pole itself, the middle of the single texel of two faces, no way
  goes east, and the ground counts as flat.
- **The faces are turned.** A GPU goes across and down on each of them in a way of its own (the table in
  "[Cube Map Face Selection](https://docs.vulkan.org/spec/latest/chapters/textures.html#_cube_map_face_selection)"
  of the specification), and our tiles go across and up along the axes of space. `texel` brings one to
  the other. That is all there is between a tile and the image: a square goes where a tile is.

## A slope in a byte

A texel is two bytes, one for each way, with a sign (`R8G8_SNORM`), and a byte has the *root* of a
slope: `byte = 127 * sqrt(slope / 0.5)`. Most of the ground is gentle, and all of it is in the picture.
With slopes themselves in the bytes the smallest one that is not flat would be 0.4%. Half of all cells
of the finest level are below that:

| level | cells, km | half of all are below | 99 of 100 below | root of the mean square | most | exactly flat |
|---:|---:|---:|---:|---:|---:|---:|
| 0 | 100 | 0.15% | 2.3% | 0.55% | 7.8% | 0.9% |
| 1 | 50 | 0.20% | 3.4% | 0.79% | 13.5% | 0.4% |
| 2 | 25 | 0.25% | 5.2% | 1.19% | 25.7% | 0.3% |
| 3 | 12.5 | 0.38% | 7.8% | 1.80% | 39.6% | 0.2% |

(Of `assets/ground.heights`, land and floor of the sea, both ways taken alike; the cells are as wide as
this in the middle of a face.) So the coarser the level, the gentler the ground, which a map has to make
up for. The steepest cell of all is on the wall of a rift in the floor of the Indian Ocean, 36.8° south
and 52.2° east. What is steeper than 0.5 counts as 0.5, and no cell is.

With the root the steps are 0.003% next to flat ground, 0.3% at a slope of 5% and 0.8% at the steepest.
A GPU mixes the roots of neighbours, not their slopes. Between two of the same sign that is a
little less than the mean, and from a rise to a fall it goes through zero as slopes do.

## Filling it

`tile` says in which order the tiles come: level after level from the coarse ones on, so that there is
something for everywhere at once, and on each level so that the tile before it on its way through the
file ([heights.md](heights.md)) mostly is still unpacked: 510 tiles take 672 unpackings. `Slopes` works a
tile out, into memory that is used again for the next one. `squares` says which bytes go where.

A tile is 32,768 bytes, and the six whole faces bring 10,924 more along for their smaller copies. The
image has 16.8 MB with four levels, and each level less is a quarter of that: 4.2 MB with three.

On one core of an Apple M1 Pro that had other work as well, the slopes of a tile take 152 µs and those of a
whole face 223 µs, after 79 and 64 µs for unpacking its heights. All 510 tiles take 40 + 78 ms. (The fastest
of twelve runs. Nothing was measured on a phone.)

## Tests

`crates/atlas_relief/tests/slopes.rs`. Which place a texel stands for is taken from the specification's
table there, and which way is east from `atlas_geo`'s basis. Then

- ground that is made of waves through space, of which it is known in `f64` how steep they are anywhere,
  has to come out in every texel of three levels, on all faces;
- for any heights every texel, also of the smaller copies, has to be what follows from how the place on
  the ellipsoid moves when one goes across a face or up, to the last step of a byte;
- so has every tile that ships;
- heights of 32 km, up and down from cell to cell, are too much for no sum, and flat ground is flat.

## Known flaws

- **Around a pole** east turns by a right angle from one of the four texels to the next, and the GPU mixes them
  as if it did not. Within a few cells of it, 12 km each, light and shadow are not right. There is ice on
  the sea in the north, and in the south an ice sheet that is flat.
- A slope is the mean over 12.5 km. A valley that is narrower is not there. (The heights that ship end
  there. `docs/parts/heights.md` says what more of them would take.)
- Between two texels, the roots are mixed. See above.
