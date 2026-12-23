# Land (`atlas_land`, `shaders/land.vert`, `shaders/cover.*`)

The land of the Earth on the globe, with its coasts, from all of the Earth down to two
metres above a beach. The part is `Features::LAND` (not one of `Features::ALL`). The
program has it on; `--no-land` and the key C switch it off, `--land FILE` takes another
file. What is drawn is `assets/land.mosaic`: made by [the assembler](assembler.md), let in
by [the gate](gate.md).

So far land is one colour of the ground and the sea another. The globe's program asks for
every pixel how much of it is land, mixes the two, and goes on as before. So light, air,
the lines of the graticule and the output are the same on land as at sea, and are worked
out once for a pixel.

## How it is drawn

1. **Which tiles** (`choice.rs`, on the CPU, anew for every frame). Beginning with the six
   faces of the cube, the tile that would be drawn the largest is replaced by its quarters,
   until none is larger than 724 pixels. Then no outline is off by more than 0.7 pixels.
   Left out are tiles behind the horizon, beside the picture and with nothing but sea. The
   choice depends on the picture alone, not on the frame before.
2. **Counting** (first part of the pass). An outline is not cut into triangles that fit
   together. From one place a triangle goes to every edge of it. Those that turn left
   count one up wherever they cover the picture, those that turn right one down. What
   remains is how often the outline goes round a place: land is where that is not 0. This
   is right for any outline, with lakes in it and islands in the lakes. It is counted in a
   stencil, for four samples of every pixel.
3. **The mask.** One triangle over the whole picture paints the samples that are land, and
   the mean of a pixel's four goes into an image with one byte per pixel.
4. **The globe** (second part of the same pass) reads the mask of the pixel it draws, as an
   input attachment, and no other.

From one place for a whole tile most triangles would be long, and the picture covered many
times over. So a tile is divided into 16 to 256 squares. When the program starts, the
outlines are cut at their sides and closed along them, and every square gets a fan of
triangles from one place in it, its middle (`fans.rs`). There are no vertex and no index
buffers: a corner is one word of 32 bits, and the vertex shader reads the two ends of its
edge.

**Where a corner goes** (`land.vert`). A place is counted in whole steps along the edges of
the cube, from the place under the viewer. Near the viewer that is exact, and a place has
the same numbers whatever tile it is taken from. From there it goes to the sphere without a
difference of two large numbers. `f64` becomes `f32` in one place (`choice.rs`, `word`).

**Thin triangles.** A GPU rounds the corners of a triangle to a sixteenth of a pixel, or finer.
SwiftShader then takes from the rounded corners which way round the triangle goes, or that it is
nothing at all. Only after that does it cut off what is beside the picture or behind the viewer.
For a triangle that is in the picture as a whole that is right: if rounding makes a line of it,
it covered no sample. But one whose other end is far outside may be some pixels wide where it is
cut off, and it was left out. Three things in the shader prevent that:

- **Corners are rounded there already**, to a sixteenth of a pixel, before the viewer and behind
  them. Then a triangle is nothing also where it is cut off, or it goes the right way round. In
  2400 views of a straight coast 541 samples in 19 of them were missing before.
- **Low over the ground a fan begins near the viewer.** All sides of a square are next to the
  horizon there, and so is its middle. A triangle between them may cover half of the picture and
  be no more than a line. So it begins on the way from the square's nearest place to its middle,
  no farther behind that place than 32 times as far as the viewer is up. Before that all land
  was sea in 121 of 200 views from half a metre up (64 x 64 pixels, 120 degrees), and with fine
  pixels a row of them was open at the border of the picture in up to 20 of 60 views.
- **No corner is more than 2^30 sixteenths away.** One that is beside the viewer, neither before
  nor behind them, can be, and that is more than a GPU counts to.

## Nothing is open

If anything were open between two triangles, sea would show in the middle of land. So every
line that two of them share is drawn from both sides, the same way:

- **Squares** are closed along a side with the same corners on both of its sides.
- **Two tiles of one level**, on one face of the cube or on two: the same corners, the same
  numbers, the same program, so the same points to the last bit.
- **Two tiles of different levels**: along their common side the finer one puts its corners
  on the straight line that the coarser one draws, and an eighth of a pixel beyond. A GPU
  may round what it draws to a sixteenth. They overlap by a hair there.
- **The horizon.** Tiles go on where the globe ends. Drawn where it is, what lies behind the
  horizon would be inside of the globe's edge. It is mirrored to the outside. And nothing may
  come up to the viewer's own height, where triangles would turn over: such corners stay half
  as far below it as the horizon is, and 0.045 pixels at least, which is more than rounding
  moves them. How the triangles were cut then makes no difference. The last tiles are left out
  only where the mirrored ground is more than a pixel outside, and two squares behind the
  horizon: a tile ends with straight lines, which could come before it.
- **The place opposite the viewer** is mirrored to all sides at once. An outline that goes round
  it would go round the whole picture, and one that passes closer to it than its edges are long
  goes right through it. Such a tile is not drawn, but its quarters are, as far as they are not
  like it. Before that land and sea had changed places in one of 150 pictures of an Earth 5 to
  30 pixels wide.

At the globe's edge a pixel shows the ground if its middle does, and some of its four samples
may be in the sky. They find the ground that is just behind the horizon, so the pixel is mixed
like any other. Very close to the ground there is no room for it below the viewer's height. In
pixels less than 1.42 of them below that, samples in the sky may find nothing: the two upper
ones, and in the last tenth of a pixel a third. Such a pixel is all land or all sea, by the
samples that are left. (At 1280 x 720 and 50 degrees that is from less than 11 m up.)

## Budget (asserted by tests)

| per frame | with land in the picture | without |
|-----------|------|------|
| passes | 1, in two parts | 1 |
| draws | 2, and one for each tile (at most 128) | 1 |
| pipeline binds | 3 | 1 |
| push constants | 184 bytes, and 20 for each tile | 80 bytes |
| uploads, heap allocations, new Vulkan objects | 0 | 0 |

| only while the engine has land | |
|---|---|
| corners of all seven levels | 7,737,884 bytes |
| images for the mask | 9 bytes for each pixel: 8.3 MB at 1280 x 720, 23 MB at 1080 x 2400. Nothing of them is needed outside of the pass, so they are in memory that takes no place until it is used, if the GPU has such |
| Vulkan objects | 14, in 4 allocations (one framebuffer more for each further image of a window) |

- A picture without land in it goes through the pass it always did, with a program that does
  not know of land. `Engine::set_land(None)` destroys everything in the second table.
- The globe's program has 12 instructions more: 55 instead of 43 for the bare globe, 856
  instead of 844 with everything.
- `atlas` grew from 536 to 586 KB, by 46 KB of code and constants. (Its file grows in steps of
  16 KB on a Mac.) It would have been 65 more. Building the program's own crate for size took 33
  KB off, and one way of sorting numbers in place of four ways of sorting other things as many
  again. A frame takes the same time to build as before.

## Measured

**Choosing the tiles**, 4000 random views of the real land, one core of an Apple M1 Pro:

| picture | half of the views | 99% | longest | tiles, 99% | most |
|---|---:|---:|---:|---:|---:|
| 1280 x 720 | 2.5 µs | 10.4 µs | 14.0 µs | 29 | 41 |
| 1080 x 2400 | 2.5 µs | 14.0 µs | 21.2 µs | 35 | 59 |
| 2560 x 1440 | 2.5 µs | 16.5 µs | 25.8 µs | 46 | 76 |
| 3840 x 2160 | 2.6 µs | 24.1 µs | 43.9 µs | 70 | 127 |

There is room for 128. The most are needed towards the horizon, through a long lens, by a
picture that is wide. 100,000 such views for every number, of the land there is and of a world
that is nothing else:

| picture | lens | most, this Earth | most, only land | no room for all | too large by up to |
|---|---|---:|---:|---:|---:|
| 1280 x 720 | 10 to 100 degrees | 60 | 59 | 0 | |
| | 0.5 to 10 | 88 | 93 | 0 | |
| 1080 x 2400 | 10 to 100 | 100 | 114 | 0 | |
| | 0.5 to 10 | 129 | 136 | 8 | 1.12 times |
| 2400 x 1080 | 10 to 100 | 104 | 131 | 1 | 1.003 |
| | 0.5 to 10 | 192 | 172 | 132 | 1.41 |
| 2560 x 1440 | 10 to 100 | 124 | 147 | 12 | 1.10 |
| | 0.5 to 10 | 205 | 226 | 543 | 1.53 |
| 3840 x 2160 | 10 to 100 | 245 | 253 | 2,004 | 1.71 |
| | 0.5 to 10 | 307 | 362 | 3,948 | 2.34 |

(The last two columns are for the world of land, with the 128 there are.) Where there is no room
the largest tiles stay too large, so on a phone an outline may be off by 1 pixel and not by 0.7,
in one of 750 such views at worst.

**At the start**, once: 9.5 ms for the gate to read the file, 52 ms to make the corners, 3.6 ms
to hand them to the engine.

**A frame** in ms on SwiftShader, which draws on the CPU, with all other parts off (the best of
75):

| | triangles | tiles | 1280 x 720 | triangles | tiles | 1080 x 2400 |
|---|---:|---:|---:|---:|---:|---:|
| without land | | | 2.8 | | | 7.7 |
| Africa from 16,000 km | 24,521 | 5 | 18.0 | 49,327 | 19 | 37.4 |
| the Philippines from 3000 km | 30,367 | 16 | 16.3 | 15,116 | 22 | 24.6 |
| the north of Canada from 3000 km | 51,737 | 23 | 24.9 | 20,555 | 16 | 27.6 |
| Norway from 400 km, towards the horizon | 19,504 | 19 | 14.6 | 16,800 | 26 | 25.4 |
| a fjord from 400 km, straight down | 5,191 | 7 | 8.6 | 5,906 | 7 | 23.5 |
| the south of Finland from 20 km | 11,717 | 17 | 11.6 | 7,554 | 10 | 22.8 |
| Tromsø from 400 m | 4,284 | 4 | 8.2 | 3,841 | 3 | 19.2 |
| a beach from 2 m | 899 | 5 | 6.7 | 669 | 3 | 17.8 |

(With 50 degrees from top to bottom. The first three and the fjord straight down, from above 5 N
20 E, 12 N 122 E, 70 N 95 W and 61 N 5.5 E. Norway from 60 N 5 E, heading 20, 25 degrees down;
Finland from 60.2 N 22 E, heading north, 20 down; Tromsø from 69.65 N 18.95 E, heading 30, 10
down; the beach from 22.99 S 43.2 W, heading east, 2 down.)

These numbers rank ways to do it on this driver. They say nothing about a GPU, which has
hardware for filling triangles, for counting in a stencil and for four samples of a pixel. No
GPU has drawn this yet.

## Two ways to do it, measured against each other

The other way was to let the globe's program look up on which side of the coast a pixel is: down
a tree of squares in memory, and at its end past the edges that are in the last square. No pass
in two parts, no stencil, no mask. Both were built. (The prototypes are not in the repository.
The times are theirs, not those of the table above.)

| | the mask | looking up |
|---|---:|---:|
| ms on SwiftShader, 1280 x 720, all of Africa (without land 2.8) | 16.9 | 5.2 |
| Norway from 400 km | 15.9 | 5.9 |
| the south of Finland from 20 km | 10.3 | 8.7 |
| a beach from 2 m | 8.1 | 9.1 |
| the same beach, 1080 x 2400 (without land 11.0) | 22.9 | 26.4 |
| GPU memory for the land | 7.7 MB | 70.2 MB |
| and for the picture, 1080 x 2400 | 9 bytes a pixel, if the GPU needs them | none |

**So on the driver there is, looking up is up to three times as fast when much of the Earth is
in view, and somewhat slower near the ground.** The mask was chosen all the same, for these
reasons:

- **Work on a GPU**, counted: looking up visits 5 to 13 squares for every pixel of the ground
  and passes 1 to 12 edges, up to 159 in the worst one. Each step is a read from memory that has
  to wait for the one before. The mask takes three runs of the vertex shader for each triangle,
  and one read per pixel of what is on the chip already. With an estimate of the instructions in
  each step (12 for a square, 30 for an edge, 50 to begin with; 194 for a corner, as the shader
  is now) looking up takes about 8 times as many with all of Africa in view, and 2000 times as
  many on the beach. The steps were counted. What they cost is **an estimate and not a
  measurement**, and the filling of triangles, which is the GPU's own hardware, is not in it.
- **Memory**: a ninth.
- **What comes next.** One more kind of area is some more triangles in the same pass. Looked up,
  it is one more search for every pixel.

It has to be measured again on the first phone. If the mask loses there, it goes.

## Tried and rejected

- **One pass with four samples of the colour, the globe drawn twice** behind a stencil test,
  once for land and once for the sea: 11.1 to 20.5 ms where the mask takes 7.9 to 16.9, at 1280
  x 720. It needs twice the memory (18.0 MB for a picture instead of 8.1), and mixes land and
  sea behind the output's curve instead of before. It may win on a GPU that does not keep the
  mask on its chip (see below).
- **An index buffer, with corners written out as vertices**: as fast to within a tenth, for 14.7
  MB instead of 6.1.
- **Fans from a corner of the square.** Triangles to the edges along two of its sides are so
  thin that rounding decides about them. Sea showed in 14 of 400 views of a world without any.
- **Fans from another place near the viewer.** From the square's nearest place itself they are
  longer: up to a fifth more time near the ground (23.9 ms instead of 19.8, 100 m over Bergen at
  1080 x 2400). No farther behind it than 8, 32 or 128 heights: all close the same, in the same
  time. Always from the middle, with corners only kept those 0.045 pixels below the viewer's
  height: up to 13 of 100 views were open.
- **Keeping corners below the viewer's height once more**, after they are moved out by the hair
  that is between two levels: something was open in 19 of 30,000 views instead of in 3.
- **No ground more than 110 degrees away**, to keep clear of the place opposite the viewer:
  pixels at the edge were open in 15 of 1500 views of an Earth 5 to 30 pixels wide.
- **Leaving the sides of tiles open** and letting them overlap by a step: the same 14 of 400.
- **All land or all sea at the globe's whole edge**, by the samples on the ground. Where land is
  just behind the horizon or just before it whole pixels were wrong. Against 64 rays through
  every pixel at the edge, 60 views for each row, 320 x 240, then and now:

  | from | off by, on average | by more than half |
  |---|---:|---:|
  | 2 m to 1 km | 0.003, 0.002 | 0, 0 |
  | 1 to 100 km | 0.020, 0.015 | 94, 14 pixels |
  | 100 to 1000 km | 0.035, 0.025 | 184, 51 |
  | 1000 to 50,000 km | 0.059, 0.039 | 457, 75 |

  It took a few instructions more.
- **Other squares.** As powers of two along a side of a tile, for the seven levels, 16 views
  together:

  | squares | time | corners | made in |
  |---|---:|---:|---:|
  | **4 4 3 3 3 2 2** | 318 ms | 7.7 MB | 52 ms |
  | 3 3 3 2 2 2 1 | 324 ms | 6.8 MB | 44 ms |
  | 3 3 2 2 2 1 1 | 329 ms | 6.6 MB | 44 ms |
  | 4 4 4 3 3 3 2 | 320 ms | 8.5 MB | 62 ms |
  | 2 2 2 2 2 2 2 | 315 ms | 7.3 MB | 49 ms |

  All within 4%. The larger the squares, the more often the picture is covered, which this
  driver does not mind and a GPU does.

## How it is judged

In whole pictures, up to their border and to the edge of the globe (`tests/e2e/tests/land.rs`):

- **A world without sea**: 848 views from 2 m to 50,000 km, 78.9 million pixels, tiles of 2 to
  16 levels. Nothing is open in the middle of a picture, and elsewhere two single samples
  (below, known flaws). Before the rules above were found something was in one view of thirty.
- **The horizon through a telescope**: 1000 views across the border of a tile, down to a third
  of a degree high. Of 318,720 pixels at the horizon none is open but for a single sample in
  two.
- **Low over the ground**: 1661 views from half a metre to 10 km, through coarse pixels and fine
  ones, with the head in any position, along the sides of tiles, and eleven that something was
  open in once. Of 168 million pixels none is open.
- **From far away**: 2600 views of an Earth without sea, 1 to 30 pixels wide. Nothing is open.
  In 240 of the real one, against the map (next line), 32,285 pixels are off by 0.034 on
  average, and 8,436 at its edge, where a pixel is thousands of kilometres deep, by 0.085.
- **Against the map.** Rays through every pixel ask Natural Earth's own polygons, in latitude
  and longitude, without the cube, tiles or steps: 80 views, 3.5 million pixels right, and
  61,173 on a coast, whose share of land is off by 0.028 on average and by 0.001 all together.
- **At the edge of the globe**: 240 views, 35,824 pixels. Close to the ground their share of
  land is off by 0.002 on average, from far away by 0.039. In 140 it is by more than half.
- **Land and sea exchanged**: in 12.4 million pixels every sample is land in one of the two
  pictures.
- **Beaches** from 30 m to 100 km away, 60 views, against the outlines in the tiles: 3.7 million
  pixels right, and 91,185 on a coast off by 0.008 on average. (134,764 more show places so
  close to a cut edge that the outlines do not say on which side they are. They are not judged.)
- **From afar**, 100 km to 30,000 km, where coarser tiles are drawn, through anything from a
  wide lens to a telescope: 100 views against the outlines of the last level. 6.0 million pixels
  are right, and 127,941 on a coast are off by 0.038 on average.
- **Two straight coasts** of 1100 km from 30 m to 3 km away: 4.1 million pixels right, and
  65,982 on the coast off by 0.026 on average.
- 26 places that everybody can look up, from five heights each.
- Colours: land and sea in their own, under lines and air (1.3 million pixels).

And in `land_life.rs`:

- Every Vulkan call that makes, moves or removes the land fails once, offscreen and in a window,
  and nothing is left behind. The commands of a frame are compared one by one, with every
  argument.

`tests/mutants/land_*.mutant`, and those of the engine, the GPU crate and the program that have
`land` or `mask` in their names: what must be noticed.

Three reviewers who had not written it looked at the geometry, at the use of Vulkan and at the
tests. They found what is described above of low heights, of fine and coarse pixels and of the
place opposite the viewer, and several tests that would not have noticed what they claimed to.

## Known flaws

- **No GPU has drawn it.** That it is the better way there is an estimate (above).
- **On Mali the mask probably does not stay on the chip.** Khronos' sample [for Arm's
  GPUs](https://docs.vulkan.org/samples/latest/samples/performance/subpasses/README.html) lists
  when two parts of a pass are merged: among other things all attachments have the same number
  of samples, and the one for depth and stencil does not change between them. Neither holds
  here. Then the mask goes out to memory and comes back, a byte per pixel each way: 2.6 MB and
  2.6 MB for a picture of 1080 x 2400. Whether they are merged can be asked on the device
  ([`VK_EXT_subpass_merge_feedback`](https://developer.arm.com/community/arm-community-blogs/b/mobile-graphics-and-gaming-blog/posts/vulkan-subpasses-the-good-the-bad-and-the-ugly)).
  The same is to be expected on Apple's GPUs, and Adreno may read the mask through memory, too.
  (Neither was looked up.)
- **Memory for the mask.** Where a GPU has no memory that takes place only when it is used, or a
  driver does not give it for images like these, they take their 9 bytes per pixel: 69 MB
  for 3456 x 2234 pixels. Where a GPU has no stencil without depth it is 21 bytes, or 25 and
  more.
- **Natural Earth is coarse**: a coast may be some hundred metres off, and near the ground it is
  seen to be made of straight pieces. Lakes and glaciers are files of their own that are not
  here yet, so Lake Victoria is land and so is the ice.
- **One colour** for deserts, forests and ice. It is a placeholder until there is land cover.
- **From very far away through a long lens** something is open at the edge of the globe, because
  [that itself is not exact there](globe.md#known-flaws). It begins at some 600 radii of the
  Earth. (`--alt` ends at 157. In a window one can fly on.)
- **An edge is straight in space**, so its middle is under the ground. On coarse levels that is
  up to a pixel when seen from the side. Near the ground no edge is longer than 45 steps, 2.2
  km, whose middle is 10 cm deep: seen from a height of 2 m, a coast is up to 5% nearer than it
  is. Lines along the border of a tile are cut at squares only, so a coast exactly there would
  be as much as 49 m deep on the last level.
- Where an edge is cut (there, and at the sides of squares) the new corner is on a whole step:
  up to 0.75 of a step beside the line, 36 m on the last level.
- Where two levels meet, a coast ends on the straight line of the coarser tile: up to 0.55
  pixels beside its place.
- The edge of the globe itself is not smoothed.
- **More than 128 tiles** would be needed for some pictures (table above), most often for large
  ones: at 7680 x 4320 for up to 16 of 100 views towards the horizon, with tiles that stay up to
  4.6 times too large. That is with the seven levels there are. **With more of them it is common
  on a phone, too**: of a world that is only land, with 16 levels, at 1080 x 2400, in 19 of 100
  such views (up to 2.8 times too large), and through a lens of less than 10 degrees in 58 (17
  times). Finer land needs an answer to this first. There may be a good one: where this Earth
  takes more than 100 tiles on a phone, 85% of them are nothing but land. They are quartered
  like those with a coast, only so that their sides fit. They could stay large and have more
  corners along their sides. That is not tried yet.
- On coarse levels outlines may cross where a strait is narrower than a step. What is counted 2
  or -1 there is land. A stencil counts to 255: at a place that outlines go round 256 times
  there would be a hole.
- **This driver leaves out a sample now and then**: one of the four of a pixel, in one pixel of
  some 40 million. That is the rest of what is said above of thin triangles: it takes which way
  round they go from their three corners
  ([source](https://github.com/google/swiftshader/blob/master/src/Pipeline/SetupRoutine.cpp))
  before it cuts them off
  ([source](https://github.com/google/swiftshader/blob/master/src/Device/Clipper.cpp)). In 403
  million pixels of 15,000 pictures of every shape, at angles of up to 150 degrees and with the
  head in any position, it was ten single samples. The tests allow for two to four, and say so
  where they do. What GPUs do there is not known.
- **A file can be made to be slow.** The gate lets in what is well formed, and `atlas_land` at
  most 8 million corners, four times what ships. They may all be in one tile: 25 million
  vertices for a frame. (17.5 million took 1.9 s on SwiftShader.) While they are made the
  program takes up to 250 MB.
- The first frame with land and the first without each have a program compiled: a hitch, until
  that happens in the background ([roadmap](../ROADMAP.md), 3d).
- Switching land on takes 65 ms (more on a phone), in which the window stands still. The file is
  read again each time.
- If there is no memory for the mask in a window of a new size, `atlas` says so and goes on
  without land. The key C brings it back when there is. (The engine refuses frames with land
  until it is given another size, and draws those without.)
- All of the land is in memory. What is finer than this has to come from
  [a container](../ROADMAP.md) (5) that loads what is in view.
- From below the ground no land is seen, as with [the globe](globe.md#known-flaws).
