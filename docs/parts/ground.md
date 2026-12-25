# Ground (`atlas_ground`)

The ground as a surface with real heights: mountains that stand out against the sky and hide what is behind
them. Where the heights come from is [heights](heights.md). Light and shadow on slopes are [relief](relief.md),
which works without a surface too.

This is a first try, and it is being built step by step. It is off unless somebody asks for it (`atlas --ground`). So far
there is one level of detail for the whole globe, and finer ones for a part of it if somebody has a file with these
(`--finer FILE`, [how to make one](heights.md#a-part-of-the-earth)). All of it is read at the start. There is nothing on the ground but
light and shadow: no land, no lakes, no lines and no buildings. What is above the ellipsoid has the colour of land, everything else
that of the sea.

**Whose heights they are** is in the file, and whoever sees something of it has to be told. The program says it at its start
(`ground: © ...`), a picture that it writes has it inside (a text called "Copyright"), and in a package for a phone it is in a file
of its own beside the heights. No package or picture of a release has any of it.

## Pieces

The ground is a grid on each face of a cube, as all tiles are (`atlas_geo::cube`), with a height at each crossing. A
**piece** is a square of 32 x 32 cells. All pieces consist of the same 2,048 triangles, and each cell is cut from its
lower left corner to its upper right one, which is where `Grid::ground` has the ground. So there is one list of corners for
all of them, and of each piece nothing is kept but its 33 x 33 heights, 2,180 bytes.

- **Levels of detail.** `atlas_ground::Maker` takes the tiles of one level for the whole globe. With the heights that come with the
  program that is level 3, with cells of 12.5 km, and Everest is 5,970 m high. Finer tiles take the place of a piece of the level
  before, four pieces for one, and all four have to be there.
- **The ground ends at the ellipsoid.** What is lower is under it and not seen: that is the sea. A piece with nothing above is not
  kept. A program that wants the ground takes the closer one of the surface and the ellipsoid.
- **Heights are steps of 25 cm**, in 16 bits, to the nearest one, from 1 km below the ellipsoid to 15 km above it. Two pieces have
  the same steps where they touch.
- **Land is what is higher than 0**, by however little, and all else is water. That is said before a height is rounded to a step.
- **Between land and sea there is a gap in height**, so that a GPU never has to tell two surfaces from each other that are a few
  centimetres apart. Water is at least 4 m deep. And land is at least as high as the middle of a flat triangle is below a round Earth,
  6.25 m with cells of 12.5 km and nothing with fine ones: else half of every triangle in a plain would be under water.
- **How far a piece is from the ground** is worked out when it is made: from what is drawn in its place on the finest level that there
  is, corner by corner. (The file says it of a tile. Of 16 pieces that are in one, some are gentler.) If that is no more than half a
  metre the finer ones are left out.
- **For a picture** `Ground::emit` chooses the pieces that can be in it: those whose ball reaches into the picture, and whose
  highest place is not behind the horizon. The angle to the horizon is taken where the ellipsoid is a ball
  with a radius of 1, and there it is exact.
- **Which level** a place is drawn with is chosen from the coarsest one on: a piece stands for all that is in it if it is off by no more
  than one pixel, seen from where the closest of it can be. If that makes more than the 1,024 pieces that a frame has room for, it is
  1.25 pixels for all of the picture, and so on.
- **Walls.** Beside a coarser piece there would be gaps, as wide as the two are apart: up to some ten metres. So round each piece whose
  neighbour may be of another level there are walls that go straight down from its border, as deep as the ground there differs between
  any two levels that could meet, and as the ground that ships differs from that of the part. They are drawn only for these pieces,
  add 256 triangles to the 2,048, and get the light of flat ground. That there is no gap is tested in `f64`, for all pairs of
  levels.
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

**Slopes as they are.** Light on a map comes from the upper left, wherever the sun is, and out of an image whose texels are kilometres wide
([relief](relief.md)). From close by that is no light for a mountain. So where a pixel is narrower than 200 m at the ground, the sun and
the Moon shine on the triangle that is there, as steep as it is, and where it is wider than 800 m all is as on a map; between the two it
is a part of each. How a triangle lies is what the places of three pixels beside each other say (`dFdxFine`, `dFdyFine`): no
corner needs a number more for it. 15 % of the light falls as on flat ground whatever the slope is, for the light that comes from all of the sky.
That is a guess, the same for all slopes, until [the sky lights the ground](../ROADMAP.md). What is steeper than 81 degrees gets the light
of flat ground, more and more from there to 87: a wall between two pieces is no part of the Earth.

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
1600 x 900, and there is one for all pictures. `atlas` is 33 KB larger, which is two [steps](app.md#how-large-it-is) of its file.

A file with finer ground may have 4,096 tiles, and one with more is refused before any of them is read. Each takes 35 KB here, however
few bytes it has in the file, and a tile of flat ground has some 50. So 4,096 of them are 143 MB, out of a file of 0.2 MB. A degree with
cells of 30 m has 624.

## What a phone is asked

Everything here was built and tried on SwiftShader, which draws with a processor. What it costs on a phone decides how it goes on. Nothing finer than
12.5 km ships, so whoever wants to see mountains makes [a file](heights.md#a-part-of-the-earth) and a package with it, for themselves:

```sh
cargo run --release -p xtask -- apk --finer everest.heights --out FOLDER      # FOLDER/atlas-with-finer-ground.apk
adb install -r FOLDER/atlas-with-finer-ground.apk
adb shell "setprop debug.atlas ' --finer finer --lat 27.85 --lon 86.8 --alt 6500 --heading 39 --pitch 0 --time 1.79281e9'"
adb shell am start -S -n io.github.atlas_maps_app.atlas/android.app.NativeActivity
```

`finer` is what the file is called in there, whatever it was called before. Beside it is `finer.txt` with the notice. A package that ships has
neither, and `xtask release` cannot make one that has. With `' --finer finer --measure'` it measures itself
([how](android.md#the-first-run-on-a-phone)), and all lines are about the ground then: from one place south-west of Mount Everest, on a morning
in October.

| line | what it says |
|---|---|
| (nothing), each quality | what people get, and below it how many pieces and triangles that was |
| `no ground` | the same view of a flat Earth, with its air out of a table |
| `no air table` | the same, and the air of each pixel worked out by itself, as with the ground |
| `2k triangles` | one piece: beside `no air table` it says what the pass with depth costs. A driver that joins its two parts needs next to nothing for that; one that does not writes depth to memory and reads it, 8 bytes for each pixel |
| `100k triangles`, `1M triangles`, `2M triangles` | 49, 489 and 977 pieces, those in sight or the same ones again: beside the line before, what so many small triangles cost with depth only |
| `2k counted`, `100k counted`, `1M counted` | the same, and all pieces drawn once more to count in each pixel what is behind the ground: twice as many triangles, and a depth buffer with a count in it (`D32_SFLOAT_S8_UINT`) |
| `again` | the first once more. If it is slower the phone has got warm |

Before all that the log says whether there is such a buffer. If not the lines with a count are left out.

**Counting** is how land, lakes and ice are to come onto the ground: as walls around them, of which it is counted how many are behind the ground.
`Engine::count_behind_ground` draws the pieces a second time in place of these, with a test for depth and a count that goes up for one side of a triangle
and down for the other. Nobody reads the count, so no picture changes. It is there to be measured, and nothing of it exists until somebody measures.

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
  the same image, where pixels are wide. From close by [slopes](#the-picture) have the light that they get. Mountains throw no
  shadow either way.
- **Names** are over everything, as before. A mountain hides none.

## How it is tested

- `e2e_the_ground_is_where_64_bits_see_it`: six views of the Himalaya, Tibet, the Alps, the Andes and Sicily, from 2 m above the ground to
  300 km. An eye in `f64` walks along the ray of every pixel until it is under the ground, which it asks of the file's heights
  (`Grid::ground`): it knows no pieces, no triangles on a screen and no depth. Every pixel has to show sky, sea or land as that eye
  does, and be as light as the place that it sees, on the slope of its triangle, so that it is that place. Left out are pixels where one
  ends and another begins. (Off by 0.08 % of full sunlight at most.)
- `e2e_finer_ground_and_its_walls_are_where_64_bits_see_them`: the same from four places around and in a made-up degree of Tibet
  that is so rough that nothing coarser will do, with walls up to 1,500 m high where it ends. (Off by 0.3 % at most.)
- `e2e_counting_behind_the_ground_changes_no_picture`: nor does it leave anything behind, and a device without such a buffer refuses. That the count
  is right is not tested, because nobody can read it.
- `e2e_on_android_the_ground_says_what_triangles_cost`: all lines of the table, on a phone's window that is made up.
- `e2e_a_ground_that_is_off_is_absent`, `e2e_there_are_no_buildings_where_the_ground_has_a_surface`, `e2e_the_ground_costs_what_it_says`: what
  they say.
- That each place in a picture is drawn once, by a piece that is off by no more than a pixel, and that walls close every gap between two
  levels, is held against `f64` in `crates/atlas_ground/src/tests.rs`.
- Which pieces are in sight is held against rays in `f64` that meet the ellipsoid or do not (`crates/atlas_ground/src/tests.rs`), and so
  is every corner.

## Known flaws

- **What is below the ellipsoid is drawn as sea**: the shore of the Dead Sea, polders, the Caspian. Heights are over the geoid, which
  is up to 106 m away from the ellipsoid, and nobody takes that into account.
- **Low plains are up to 6 m too high**, see above, and from far away a plain at the horizon can still be under water by a line of
  pixels: a GPU puts corners on a grid of a 16th to a 256th of a pixel, and at 170 km the first of these is 40 m.
- **Everything above 0 is land**, lakes too, and nothing says where the sea ends but the heights.
- **With what ships cells are 12.5 km wide**, and mountains are soft hills. Everest is 5,970 m high.
- **Dots along ridges and seams.** Where pixels beside each other show different pieces, or what is before a ridge and what is behind it,
  what they say together of a slope is wrong, and such a pixel is too light or too dark. Slopes also have one light for each triangle, so
  from very close by it can be seen that they are triangles. Both go when a corner knows how steep the ground is there.
- **Where a part of the Earth ends** there is a wall, as high as the ground that ships differs from it: some 2 km around Mount Everest.
  And on the levels before its finest one heights are steps of up to 16 m, for the coarser ones are never seen from close by.
- **Whose heights they are** is in the log and in every picture that is written to a file, but nowhere on the screen.
- **The camera** keeps 2 m from the ellipsoid, not from the ground. Whoever flies low flies into a mountain, and then sees through it
  from below, as its lower side is not drawn.
- **No phone has drawn it.** Nobody knows what so many small triangles cost there. That has to be [asked](#what-a-phone-is-asked).

## Where to look

- `crates/atlas_ground/src/lib.rs`: `Maker`, `Surface` (for the GPU's memory), `Ground::emit`, `check`.
- `shaders/ground.vert`: where a corner is. `shaders/globe.frag`, `F_GROUND`: what is there.
- `crates/atlas_gpu/src/ground.rs`: the pass, the image of depth, the program. `crates/atlas_engine/src/ground.rs`: what the engine keeps,
  and how a frame is recorded.
- `crates/atlas_app/src/ground.rs`: from the file to the engine.
