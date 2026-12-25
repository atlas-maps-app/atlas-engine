# Ground (`atlas_ground`)

The ground as a surface with real heights: mountains that stand out against the sky and hide what is behind
them. Where the heights come from is [heights](heights.md). Light and shadow on slopes are [relief](relief.md),
which works without a surface too.

This is a first try, and it is being built step by step. It is off unless somebody asks for it (`atlas --ground`). So far
there is one level of detail for the whole globe, and nothing on the ground but light and shadow: no land, no lakes, no lines and
no buildings. What is above the ellipsoid has the colour of land, everything else that of the sea.

## Pieces

The ground is a grid on each face of a cube, as all tiles are (`atlas_geo::cube`), with a height at each crossing. A
**piece** is a square of 32 x 32 cells. All pieces consist of the same 2,048 triangles, and each cell is cut from its
lower left corner to its upper right one, which is where `Grid::ground` has the ground. So there is one list of corners for
all of them, and of each piece nothing is kept but its 33 x 33 heights, 2,180 bytes.

- **One level of detail.** `atlas_ground::Maker` takes tiles of one level. With the heights that come with the program that is
  level 3, with cells of 12.5 km, and Everest is 5,970 m high.
- **The ground ends at the ellipsoid.** What is lower is under it and not seen: that is the sea. A piece with nothing above is not
  kept. A program that wants the ground takes the closer one of the surface and the ellipsoid.
- **Heights are steps of 25 cm**, in 16 bits, to the nearest one, from 1 km below the ellipsoid to 15 km above it. Two pieces have
  the same steps where they touch.
- **Between land and sea there is a gap in height**, so that a GPU never has to tell two surfaces from each other that are a few
  centimetres apart. Water is at least 4 m deep. And land is at least as high as the middle of a flat triangle is below a round Earth,
  6.25 m with cells of 12.5 km and nothing with fine ones: else half of every triangle in a plain would be under water.
- **For a picture** `Ground::emit` chooses the pieces that can be in it: those whose ball reaches into the picture, and whose
  highest place is not behind the horizon. The angle to the horizon is taken where the ellipsoid is a ball
  with a radius of 1, and there it is exact.
- **From above 2,000 km there are none.** Up to there no more than 950 are in sight though all of the globe were land, and a frame
  has room for 1,024.

## Corners in 32 bits

A GPU counts in 32 bits. From the centre of the Earth they are half a metre apart at its surface, and a viewer who stands 2 m
above the ground would see it shake. So `Ground::emit` hands over what is close to the viewer already:

1. For each face of the cube the program gets a place on the ellipsoid, the one under the viewer or the closest to that
   on the face, and the way there from the viewer. That is taken off in `f64`.
2. A corner is so many whole steps of the grid from there. How far beside the first place it is on the ellipsoid follows
   from these, without a difference of two large numbers: for `x = (p + d) / |p + d| - p / |p|` the program takes
   `(d - p m / (|p| (|p| + |p + d|))) / |p + d|`, with `m = (2 p + d) d`, which is what the squares of the two lengths differ by.
3. The same once more for the way that is up there, times the height.

Held against `f64` (`a_corner_stays_in_its_place_in_32_bits`), in pixels of a picture 900 high with a lens of 46 degrees:

| viewer | cells | at most |
|---|---|---|
| 2 m above the ground, among peaks of 8,800 m | 24 m | 0.024 px |
| 200 m, the same | 24 m | 0.018 px |
| 3 km to 1,900 km | 400 m to 12.5 km | 0.002 px |

## The picture

**A pass of its own**, for pictures with mountains in sight and no others. It has two parts:

1. The ground, and nothing of it but how far away it is: a program for corners (`shaders/ground.vert`), none for pixels, one sample
   for each pixel. Of a triangle only the side is seen from which its corners go against the clock, the upper one.
2. The picture as ever: the globe's program for every pixel, then names. With its switch `F_GROUND` on, the globe's program reads how
   far away the ground is, for the pixel that it is at and no other (an input attachment, in the place that the mask of the land
   has in other pictures). What a pixel shows is on the ellipsoid or on the surface, whichever is closer. Air and light then go to
   that place.

So the dear program runs once for a pixel, however many triangles there are, and a GPU that draws in tiles need not write the depth to
memory: it is cleared in the pass, read in the pass and forgotten after it. Whether a phone's driver does join the two parts is not
known yet.

**Depth** is as it is for [what stands](depth.md): `D32_SFLOAT`, reversed, `NEAR` divided by how far ahead something is, 0 for the sky.

**Off means absent.** The switch is a constant, and a driver never hears of the code behind it (`atlas_spirv`). A frame without
pieces goes through the pass that it had before, in every word that the driver is told, whether nobody asked for the ground, or the
engine has none, or the viewer is above 2,000 km (`e2e_a_ground_that_is_off_is_absent`).

## What exists when

| | |
|---|---|
| an engine as it starts | nothing |
| `Engine::set_ground(Some(&surface))` | the heights of all pieces and the list of corners, in one buffer; the pass, the program for corners; the image of depth, and a framebuffer for each image of the target. A device that cannot draw to such an image refuses |
| the first frame with pieces | the globe's program once more, for this pass |
| the target gets another size or format | what depends on that, anew |
| `Engine::set_ground(None)` | nothing |

A frame costs a draw for each piece, 12 bytes of push constants for it, and 88 for each face of the cube whose pieces come one after
the other.

With the heights that ship there are 2,446 pieces, which are 5.3 MB. The image of depth has 4 bytes for each pixel, so 5.8 MB for
1600 x 900, and there is one for all pictures. `atlas` is 18.6 KB larger, which is one [step](app.md#how-large-it-is) of its file.

## Beside other parts

- **Land, lakes, ice and lines** are drawn on the ellipsoid, and would lie under the mountains. An engine has either a land or such a
  ground: whichever comes second is refused. `--ground` switches the land off.
- **Buildings** stand on the ellipsoid, in a picture with four samples for each pixel, and have an image of depth of their own that
  goes with that. An engine may have both. But where somebody asks for the ground there are no buildings, wherever they look and
  whether any mountain is in sight or not: otherwise houses would come and go with a hill at the edge of the picture. So a frame
  needs one image of depth at the most, never both. That of the buildings is made when the first of them is in sight and goes
  60 frames after the last, so with `--ground` it is never there. A frame with both is refused.
- **[The table of the air](atmosphere.md#the-table)** knows rays that end at the ellipsoid or nowhere. A mountain ends a ray before that.
  So in a picture with pieces every pixel goes through the air by itself, which is slower, and the northern lights come out of
  no image, as that needs the table.
- **[Light and shadow](relief.md)** are on the surface as they were on the ellipsoid: as on a map, from the upper left, and out of
  the same image. The surface's own slopes make no light yet, and mountains throw no shadow.
- **Names** are over everything, as before. A mountain hides none.

## How it is tested

- `e2e_the_ground_is_where_64_bits_see_it`: six views of the Himalaya, Tibet, the Alps, the Andes and Sicily, from 2 m above the ground to
  300 km. An eye in `f64` walks along the ray of every pixel until it is under the ground, which it asks of the file's heights
  (`Grid::ground`): it knows no pieces, no triangles on a screen and no depth. Every pixel has to show sky, sea or land as that eye
  does, and be as light as the place that it sees, so that it is that place. Left out are pixels where one ends and another begins.
- `e2e_a_ground_that_is_off_is_absent`, `e2e_there_are_no_buildings_where_the_ground_has_a_surface`, `e2e_the_ground_costs_what_it_says`: what
  they say.
- Which pieces are in sight is held against rays in `f64` that meet the ellipsoid or do not (`crates/atlas_ground/src/tests.rs`), and so
  is every corner.

## Known flaws

- **What is below the ellipsoid is drawn as sea**: the shore of the Dead Sea, polders, the Caspian. Heights are over the geoid, which
  is up to 106 m away from the ellipsoid, and nobody takes that into account.
- **Low plains are up to 6 m too high**, see above, and from far away a plain at the horizon can still be under water by a line of
  pixels: a GPU puts corners on a grid of a 16th to a 256th of a pixel, and at 170 km the first of these is 40 m.
- **Everything above 0 is land**, lakes too, and nothing says where the sea ends but the heights.
- **Cells are 12.5 km wide**, and mountains are soft hills. Everest is 5,970 m high.
- **The camera** keeps 2 m from the ellipsoid, not from the ground. Whoever flies low flies into a mountain, and then sees through it
  from below, as its lower side is not drawn.
- **No phone has drawn it.** Nobody knows what so many small triangles cost there.

## Where to look

- `crates/atlas_ground/src/lib.rs`: `Maker`, `Surface` (for the GPU's memory), `Ground::emit`, `check`.
- `shaders/ground.vert`: where a corner is. `shaders/globe.frag`, `F_GROUND`: what is there.
- `crates/atlas_gpu/src/ground.rs`: the pass, the image of depth, the program. `crates/atlas_engine/src/ground.rs`: what the engine keeps,
  and how a frame is recorded.
- `crates/atlas_app/src/ground.rs`: from the file to the engine.
