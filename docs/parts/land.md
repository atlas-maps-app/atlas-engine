# Land, lakes and ice (`atlas_land`, `shaders/land.vert`, `shaders/cover.*`)

The land of the Earth on the globe with its coasts, the lakes on it, and glaciers, ice sheets
and ice shelves, from all of the Earth down to two metres above a beach. These are three parts:

| part | off with | key | drawn is | or another file |
|---|---|---|---|---|
| `Features::LAND` | `--no-land` | C | `assets/land.mosaic` | `--land FILE` |
| `Features::LAKES` | `--no-lakes` | K | `assets/lakes.mosaic` | `--lakes FILE` |
| `Features::ICE` | `--no-ice` | I | `assets/ice.mosaic` | `--ice FILE` |

None is one of `Features::ALL`. The program has all three on. Lakes and ice lie on the land:
without it they do nothing. The files are made by [the assembler](assembler.md) and let in by
[the gate](gate.md). The lakes and the ice that come with the program are made for the land that
does, so with `--land` they are drawn only if they are named as well.

So far land is one colour of the ground, ice another, and lakes look like the sea. The globe's
program asks for every pixel how much of it is land and how much is ice, mixes the colours, and
goes on as before. So light, air, the lines of the graticule and the output are the same on all
of them, and are worked out once for a pixel.

[Rivers and borders](lines.md) lie on the land, too, and [roads](roads.md). They are drawn in another
way, and have documents of their own. All that is said here is without them.

## How it is drawn

1. **Which tiles** (`choice.rs`, on the CPU, anew for every frame). Beginning with the six faces
   of the cube, the tile that would be drawn the largest is replaced by its quarters, until none
   is larger than 724 pixels. Then no outline is off by more than 0.7 pixels in the middle of
   the picture. (Towards its corners a lens enlarges. With one of 130 degrees that is eight
   times, and up to 4 pixels.) Left out are tiles behind the horizon, beside the picture and
   with nothing in them. The choice depends on the picture alone, not on the frame before. It is
   one for all layers and for lines, but for the dashes of these [on some
   screens](lines.md#how-it-is-drawn). Every layer has a list of what is in its pieces, and all of
   them are gone down side by side (`pieces.rs`).
2. **Which of their contents.** Most tiles reach beyond the picture. What a layer has in one is
   drawn if the box around its corners is in the picture, too, and land and lakes only where
   not all of the tile is ice.
3. **Counting** (first part of the pass). An outline is not cut into triangles that fit
   together. From one place a triangle goes to every edge of it. Those that turn left
   count one up wherever they cover the picture, those that turn right one down. What
   remains is how often the outline goes round a place. Lakes are counted together with the
   land, the other way round: they take away what the land has put there. Land is where the
   count is more than none. This is right for any outline, with islands in the lakes and lakes
   on the islands. It is counted in a stencil, for four samples of every pixel. (Eight bits
   know no number less than none. So a count begins with 127, and more than that is what has the
   highest bit.)
4. **The mask.** One triangle over the whole picture paints the samples that are land. If there
   is ice in the picture, the same triangle sets all counts back to where they began, the ice is
   counted, and one more triangle paints it over the rest. The mean of a pixel's four samples
   goes into an image with one byte per pixel. Without ice that is the share of land. With ice,
   land is painted with 48/255 and ice with 240/255, so the mean is 12 steps of that byte for
   every sample that is land and 60 for every one that is ice: one number says both. Steps
   between them are left free because a GPU may round up or down, once when it paints and once
   when it takes the mean.
5. **The globe** (second part of the same pass, or the third if there are lines in the picture)
   reads the mask of the pixel it draws, as an input attachment, and no other.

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
  2400 views of a straight coast 541 samples in 19 of them were missing before. Behind the viewer
  that counts where a coast is right below them: its triangles, from the middle of a square behind
  the viewer to an edge ahead, are lines in the picture. In 200 pictures of such a coast, 64 x 64
  pixels from 0.5 to 316 m up, 4,194 pixels more were wrong without it.
- **Every corner stays below the viewer's own height**, also when it has been rounded
  ([below](#nothing-is-open)). All of a square is next to the horizon for somebody low over the
  ground, and a corner that came up to that height would turn half of the picture over.
- **No corner is more than 2^30 sixteenths away.** One that is beside the viewer, neither before
  nor behind them, can be, and that is more than a GPU counts to.

**Where a fan begins makes no difference**, if that is one place for all edges of a square, and lower
than the viewer, as every corner is when it is drawn. Take two such places, F and G, and an edge from
A to B. These four are the corners of a body with four sides, all of which is below the viewer's
height. So the viewer is outside of it, and a ray that begins there comes out of it as often as it
goes in: what its sides count is nothing together. Two of them are the triangles that the two fans
make of this edge. The other two are F G A and F G B. The edge that ends in A and the one that begins
in B have them as well, the other way round, and every outline is closed. So all edges of the square
together count the same from F as from G, along every ray. The middle of the square makes the
smallest triangles.

That is about corners as the GPU gets them, already rounded, and to the last bit. It ends in two
places. Where a GPU cuts triangles off it counts with corners of its own, and so nobody should see
where that is (the next paragraph). And 32 bits know how far a corner is below the viewer's height to
a ten-millionth of how far away it is: that is as much as there is only for somebody less than a
hundredth of a millimetre up. In 25,510 pictures of a world without sea, from 5 cm up, with 1,420
million pixels, none was open. `e2e_nothing_is_open_low_over_the_ground` looks at 1,661 others.

(A fan used to begin close to the viewer: on the way from the square's nearest place to its middle, no
farther behind that place than 32 times as far as the viewer is up. When corners were not rounded in
the shader yet, all land was sea without that in 121 of 200 views from half a metre up, 64 x 64 pixels
and 120 degrees large. And until land was drawn beyond the borders of the picture a row of fine pixels
was open there in up to 20 of 60 views. Now it is the same picture without it, and a corner takes 395
instructions for single numbers instead of 569.)

**Cut off beside the picture.** Land goes on where the picture ends. A driver may cut every
triangle off right there. SwiftShader and Mesa's llvmpipe do, and work out the new corners in
32 bits ([Mesa](https://github.com/chaotic-cx/mesa-mirror/blob/main/src/gallium/auxiliary/draw/draw_pipe_clip.c),
in a mirror of its source). What two triangles share is cut to the same numbers from both sides,
so nothing opens between them. But the side of a tile has corners only every 50 km. Where it
passes by right before somebody's feet a new corner is some millimetres beside its place, which
may be some pixels there, and by so many the land ended before the picture did: a column or a row
at its border showed the sea. So areas are drawn to a picture that is twice as wide and twice as
high, around this one (`with_pixels_around`). They are cut off out there, and the scissor throws
away what is beside this one. The cuts are no better for it, but nobody sees where they are.

Twice, because half of a number is exact. The shader gets halves of the numbers that say what is
across and down, and twice the size that it multiplies them by. Everything that it rounds is the
same then, and every corner stays where it was, to the last bit. (Only a side that leaves the
picture may lie a little differently in it, by less than a 16th of a pixel: it had a corner at the
border, which is rounded, and now has it farther out. Of 200 pictures of coasts 141 are the same to
the bit as before, and in the others 204 of 51.5 million pixels are not.)

A picture that a GPU cannot draw twice as wide, or twice as high, gets four pixels more there on
both sides, or as many as there are. So does one with an odd number of pixels: twice as many would
begin in the middle of a pixel, and Vulkan lets a GPU round that. Four are enough, but the numbers
are rounded once more: when all pictures were drawn so, there were 8 open samples in 79 million
pixels at their sides, and a test that allows four said so.

How much it takes was counted with a model of Mesa's driver on the CPU: `land.vert` in 32 bits,
that driver's cuts in its order, and four samples for each pixel. Pixels of a world without sea
that are not all land, and in how many of the pictures:

| | pictures | this one alone | 1 pixel more | 4 pixels | twice |
|---|---:|---:|---:|---:|---:|
| 360 x 800, beside a side of a tile by up to 20 times as much as one is up, 10 cm to 2 m up | 200 | 16,887 in 27 | 0 | 0 | 0 |
| the same, 640 x 360 | 200 | 1,003 in 7 | 0 | 0 | 0 |
| the same, 1440 x 200 | 200 | 1,292 in 9 | 0 | 0 | 0 |
| 8192 x 16, from 1.6 m to 1000 km, lenses of 20 to 60 degrees | 150 | 272 in 12 | 32 in 1 | 0 | 0 |

If the model cuts in 64 bits there are none in any of them. It is a model, and not right to the
pixel: in the pictures of the last row the driver itself had 208.

The remedy costs no instruction in a shader and no memory. For each frame nine numbers are made
anew and the viewport is set twice instead of once. Lines, the globe and names are drawn to the
picture alone. (What a line is drawn with depends on how large the picture is, and its triangles
end close behind the picture's sides. So they are cut where they should be, and only have to be
told the size for themselves: 104 bytes more in a picture with lines.) Triangles that are up to
half a picture beside this one are no longer left out by the driver before it looks for their
pixels. SwiftShader, which draws on the CPU, took as long as before for that, as far as a busy
machine can tell: 1,057 ms on all threads together for a frame of each of seven views (five at
1280 x 720, two at 1080 x 2400), and 1,061 this way, the least of three each. (Single ones were up
to 12% slower or 22% faster, which is what else the machine did.) A GPU with a guard band lets them
through anyway.

(Tried as well: a fan that begins right under the viewer. That cuts the sides better that meet there,
but not the one that passes by. 1,646 pixels in 5 pictures of the first row were left, and SwiftShader
had an open one in the middle of a picture.)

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

| per frame | with ice in the picture | with land, but no ice | without |
|-----------|------|------|------|
| passes | 1, in two parts | the same | 1 |
| draws | 3, and one for each tile of each layer (at most 128 for each) | 2, and the same | 1 |
| pipeline binds | 5 | 3 | 1 |
| push constants | 184 bytes, and 20 for each of those tiles | the same | 80 bytes |
| viewports set | 2 | 2 | 1 |
| uploads, heap allocations, new Vulkan objects | 0 | 0 | 0 |

| only while the engine has land | |
|---|---|
| corners of all seven levels | 12,068,000 bytes: land 7,709,584, lakes 2,109,480, ice 2,248,936 |
| images for the mask | 9 bytes for each pixel, with ice or without: 8.3 MB at 1280 x 720, 23 MB at 1080 x 2400. Nothing of them is needed outside of the pass, so they are in memory that takes no place until it is used, if the GPU has such |
| Vulkan objects | 16, or 14 without ice, in 4 allocations (one framebuffer more for each further image of a window) |
| the lists, for the CPU | 336 KB: 12 bytes for each of the 15,918 pieces of the three layers, and 16 for each of the 9,059 that have an outline (they have room for 490 KB) |

- A picture without any of it goes through the pass it always did, with a program that does
  not know of land. `Engine::set_land(None)` destroys everything in the second table. A layer
  that is off is not in it.
- That is so at rest. In motion, and on a phone always, a picture has the program and the pass for all
  that is on, whether it is in sight or not: there may be ice in the next one
  ([gpu](gpu.md#one-program-for-a-whole-flight)).
- The globe's program has 14 instructions more for land: 91 instead of 77 for the bare globe,
  1,046 instead of 1,032 with everything. Where there is ice in the picture it has 10 more: 101 and
  1,056. A picture without ice is drawn as if there were none anywhere.
- `atlas` grew from 536 to 586 KB with the land. (Its file grows in steps of 16 KB on a Mac.) It
  would have been 65 more. Building the program's own crate for size took 33 KB off, and one way
  of sorting numbers in place of four ways of sorting other things as many again. Lakes and ice
  are 12 KB of code, and the file is as large as before: the window's crate, built for size as
  well, is 6 KB smaller. A frame takes the same time to build as before.
- Land may come [in blocks of one file](store.md#what-is-in-view) as well, of which only what is in view is
  there (`atlas_land::blocks`). The tiles, the draws and the picture are the same. Then corners are uploaded
  when a block has come: 73 KB on average, 128 at most, and four blocks at most for one picture. The
  buffer has 128 KB for each block that may be there, 8.4 MB for 64 of them.
- What a tile has of the corners can be asked for by itself (`size::Words`): for each layer as much
  as is really made (asserted). Whoever puts [the Earth into one file](store.md) goes by that, so that every
  block of it fits into the same place in the GPU's memory.

## Measured

**Choosing the tiles**, 4000 random views of the real Earth, one core of an Apple M1 Pro. The
second line for each picture is with lakes and ice; tiles are those of all layers. (The least of five
times for each view.)

| picture | half of the views | 99% | longest | tiles, 99% | most |
|---|---:|---:|---:|---:|---:|
| 1280 x 720 | 2.8 µs | 11.1 µs | 17.2 µs | 33 | 53 |
| | 2.9 µs | 12.2 µs | 18.9 µs | 48 | 88 |
| 1080 x 2400 | 2.8 µs | 13.0 µs | 23.8 µs | 34 | 59 |
| | 2.9 µs | 14.3 µs | 23.0 µs | 50 | 81 |
| 2560 x 1440 | 2.8 µs | 15.9 µs | 33.7 µs | 46 | 85 |
| | 3.0 µs | 17.9 µs | 28.2 µs | 67 | 97 |
| 3840 x 2160 | 3.0 µs | 25.4 µs | 42.4 µs | 74 | 127 |
| | 3.1 µs | 28.6 µs | 48.2 µs | 101 | 151 |

There is room for 128 on every layer, and it is the land that needs them. The most are needed
towards the horizon, through a long lens, by a picture that is wide. 100,000 such views for
every number, of the land there is and of a world that is nothing else:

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
in one of 750 such views at worst. Lakes and ice change nothing here: in another million such
views the most was the same with them as without, for each of the ten.

**What the boxes leave out.** 2000 views for every line, over land, but for Antarctica, through
50 degrees, half of them straight down. Without the boxes, and with them:

| picture | from | tiles of land | of lakes | of ice | triangles | ice painted in | and seen in |
|---|---|---:|---:|---:|---:|---:|---:|
| 1280 x 720 | 1 to 100 km | 5.0, 5.0 | 1.0, 0.6 | 0.3, 0.2 | 803, 699 | 10%, 6% | 4% |
| | 100 to 1000 km | 14.4, 13.8 | 5.3, 3.5 | 1.5, 1.0 | 6,432, 5,683 | 35%, 22% | 14% |
| | 1000 to 10,000 km | 13.1, 11.7 | 10.5, 7.6 | 5.0, 2.9 | 37,904, 34,130 | 85%, 73% | 47% |
| | 10,000 to 32,000 km | 3.7, 3.6 | 3.7, 3.4 | 3.6, 2.6 | 26,589, 26,019 | 74%, 73% | 60% |
| 1080 x 2400 | 1 to 100 km | 3.6, 3.6 | 0.6, 0.3 | 0.2, 0.1 | 472, 403 | 8%, 5% | 3% |
| | 100 to 1000 km | 15.5, 15.1 | 3.2, 2.2 | 1.0, 0.7 | 2,573, 2,341 | 17%, 13% | 9% |
| | 1000 to 10,000 km | 21.5, 20.1 | 10.8, 8.0 | 3.4, 2.4 | 18,480, 16,904 | 53%, 41% | 30% |
| | 10,000 to 32,000 km | 13.5, 12.3 | 11.3, 9.1 | 6.2, 4.5 | 47,791, 45,045 | 73%, 71% | 61% |

(Whether ice is seen was asked with 64 x 64 rays, which may miss a small glacier.) The nine
pictures below take 4% less time for it at 1280 x 720, and that of the Great Lakes 17%, because
no ice is painted there.

**At the start**, once: 16 ms for the gate to read the three files, 85 ms to make the corners, 7
ms to hand them to the engine. (For the land alone 10, 54 and 6. With rivers and borders [23, 102
and 25](lines.md#measured).) Switching one of them on or off while the others stay takes as
long, for the corners are made anew.

**A frame** in ms on SwiftShader, which draws on the CPU, with all other parts off (the lowest
of twelve medians of 15 frames each, and of nine of 10 frames for the large ones; measured
before there were lines, and what these pictures take with them is in [their
document](lines.md#measured)):

| 1280 x 720 | | land | | | with lakes and ice | |
|---|---:|---:|---:|---:|---:|---:|
| | triangles | tiles | ms | triangles | tiles | ms |
| Africa from 16,000 km | 24,519 | 5 | 19.2 | 39,914 | 15 | 28.4 |
| the north of Canada from 3000 km | 46,226 | 20 | 25.6 | 84,898 | 45 | 43.1 |
| the Great Lakes from 1500 km | 12,458 | 10 | 11.6 | 22,129 | 19 | 15.6 |
| Antarctica from 8000 km | 15,629 | 5 | 14.1 | 20,361 | 12 | 18.2 |
| the south of Finland from 20 km | 11,715 | 17 | 12.8 | 22,078 | 31 | 18.4 |
| Finland's lakes from 100 km | 8,710 | 18 | 10.0 | 21,969 | 33 | 16.8 |
| Norway from 400 km, towards the horizon | 19,502 | 19 | 16.5 | 40,074 | 39 | 26.0 |
| Antarctica's ice from 300 km | 2,417 | 21 | 8.9 | 4,420 | 26 | 10.9 |
| a beach from 2 m | 897 | 5 | 7.7 | 897 | 5 | 7.8 |

| 1080 x 2400 | | land | | | with lakes and ice | |
|---|---:|---:|---:|---:|---:|---:|
| | triangles | tiles | ms | triangles | tiles | ms |
| Africa from 16,000 km | 48,133 | 18 | 40.0 | 71,836 | 40 | 54.0 |
| the north of Canada from 3000 km | 20,553 | 16 | 30.6 | 42,593 | 31 | 43.4 |
| the Great Lakes from 1500 km | 944 | 24 | 22.3 | 5,663 | 38 | 25.3 |
| Antarctica from 8000 km | 15,405 | 25 | 26.6 | 22,208 | 40 | 33.0 |
| the south of Finland from 20 km | 7,552 | 10 | 25.4 | 7,757 | 11 | 25.7 |
| Finland's lakes from 100 km | 866 | 8 | 21.6 | 11,323 | 15 | 26.6 |
| Norway from 400 km, towards the horizon | 16,635 | 24 | 28.2 | 23,931 | 42 | 35.4 |
| Antarctica's ice from 300 km | 1,720 | 27 | 21.9 | 2,198 | 31 | 26.9 |
| a beach from 2 m | 667 | 3 | 20.5 | 667 | 3 | 20.8 |

(Without land they take 3.2 and 9.6 ms. With 50 degrees from top to bottom. The first four
straight down, from above 5 N 20 E, 70 N 95 W, 45 N 84 W and 85 S 0 E. Finland from 60.2 N 22 E,
heading north, 20 degrees down; its lakes from 61.5 N 28 E, heading north, 40 down; Norway from
60 N 5 E, heading 20, 25 down; Antarctica's ice from 82 S 40 E, heading north, 40 down; the
beach from 22.99 S 43.2 W, heading east, 2 down.) Of what lakes and ice cost the second coat of
paint, which covers the whole picture, is 1.1 to 1.4 ms at 1280 x 720 and 4.3 at 1080 x 2400.
The rest is triangles.

The land alone is drawn as fast as before there was anything on it: three pictures of 1280 x 720
take 43.7 ms with the program of before, 43.8 with this one and 43.4 with the one of before
again; at 1080 x 2400 it is 89.4, 89.6 and 89.2.

These numbers rank ways to do it on this driver. They say nothing about a GPU, which has
hardware for filling triangles, for counting in a stencil and for four samples of a pixel. What
this costs on one [is not known](#known-flaws).

## Two ways to draw the land, measured against each other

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
- **Other layers.** One more kind of area is some more triangles in the same pass, and a coat of
  paint at worst. Looked up, it is one more search for every pixel.

It has to be measured again on a phone. If the mask loses there, it goes.

## Several kinds of area: three ways, measured against each other

- **A coat for each**: land is counted and painted, then lakes, then ice, each over what is
  there.
- **Lakes less than land**: what is drawn now. Two coats, or one without ice.
- **The counts read by the globe's program**, with the kinds in different bits of the stencil.
  No coat and no image of paint: the program looks at the four counts of a pixel itself.

ms on SwiftShader at 1280 x 720 (prototypes, before there were boxes; the lowest of three
medians of 15 frames each):

| | land alone | a coat for each | lakes less than land | the counts themselves |
|---|---:|---:|---:|---:|
| Africa from 16,000 km | 19.9 | 30.4 | 29.0 | 24.9 |
| the north of Canada from 3000 km | 28.0 | 47.9 | 46.5 | 42.3 |
| the Great Lakes from 1500 km | 13.3 | 20.6 | 19.1 | 15.6 |
| Antarctica from 8000 km | 15.0 | 21.0 | 19.3 | 15.7 |
| the south of Finland from 20 km | 13.4 | 20.1 | 19.3 | 15.4 |
| Finland's lakes from 100 km | 10.7 | 19.3 | 18.1 | 14.3 |
| Norway from 400 km | 17.2 | 28.3 | 26.9 | 23.2 |
| a beach from 2 m | 8.3 | 8.4 | 8.3 | 5.7 |
| together | 125.8 | 195.9 | 186.4 | 157.0 |
| the same at 1080 x 2400 | 224.3 | 302.2 | 272.7 | 214.7 |
| bytes for a pixel, on the chip | 9 | 9 | 9 | 4 |
| in and out, if a GPU does not merge the pass's parts | 1 + 1 | 1 + 1 | 1 + 1 | 4 + 4 |

The pictures are the same but for 1 of 576,000 pixels, or 20 for a coat for each.

**On this driver reading the counts is the fastest**, and it needs less than half of the memory.
Lakes less than land was chosen for what is said to happen on GPUs, and none of that is
measured:

- Where the two parts of the pass are not merged (see known flaws: probably on Mali), everything
  between them goes out to memory and comes back. That is one byte for each pixel here, and four
  there.
- In Metal, which a driver on a Mac or an iPhone has to go through, a program can read the
  colours that are on the chip, but [not the
  stencil](https://shader-slanggithubio-aidanfnv-wip.readthedocs.io/en/latest/external/slang/docs/user-guide/a2-02-metal-target-specific.html).
  There the counts would always go through memory.

Both have to be measured on a phone, and a third form with them: everything with four
samples, the picture too. It is the only one that fulfils all that Khronos' sample asks of a
pass for Mali.

## Tried and rejected

- **One tree for all layers**, which says for every tile what each of them has in it. It was here
  until land could come [in blocks](store.md), which each layer has of its own, and it was faster:
  with a list for each layer, all gone down side by side, the same tiles take 42% longer, 7.9 µs instead
  of 5.6 on average (6,000 views in eight sizes, with lines, measured on 2026-12-24 at 989647c7, before the
  roads came). But blocks need these lists, and with both ways in it the program would be 33 KB larger.
- **Compiling this crate to be small** (`opt-level = "s"`) takes 7.7 KB off the program that has it at level 3, and
  choosing tiles takes 37% longer, 10.9 µs instead of 7.9 on average. Out of blocks it is 48%, 17.2 instead of 11.6.
  [Level 2](app.md#how-large-it-is), which it has now, costs no time.
- **Setting the counts back after a coat that is the last**: 2 to 3% more time for a picture of
  land alone. So that coat has a program of its own.
- **Telling samples of ice apart in every picture** with land: 10 instructions more, for nothing
  where there is no ice.
- **Drawing every island that could show in a last row with the horizon in it.** What is just
  behind the horizon is drawn above it, but its box is looked for where it is. If a border of
  the picture runs between the two, it is left out. In 8000 views of 64 x 64 pixels, with the
  horizon less than two pixels from a border, that changes 20 of 222,464 pixels, and rays say
  that 19 of them were right as they were. Boxes larger by as much took two thirds more tiles
  there.
- **One pass with four samples of the colour, the globe drawn twice** behind a stencil test,
  once for land and once for the sea: 11.1 to 20.5 ms where the mask takes 7.9 to 16.9, at 1280
  x 720. It needs twice the memory (18.0 MB for a picture instead of 8.1), and mixes land and
  sea behind the output's curve instead of before. It may win on a GPU that does not keep the
  mask on its chip (see below).
- **An index buffer, with corners written out as vertices**: as fast to within a tenth, for 14.7
  MB instead of 6.1.
- **Fans from a corner of the square.** Triangles to the edges along two of its sides are so
  thin that rounding decides about them. Sea showed in 14 of 400 views of a world without any.
- **Fans from a place near the viewer.** From the square's nearest place they are longer: up to a fifth
  more time near the ground (23.9 ms instead of 19.8, 100 m over Bergen at 1080 x 2400). No farther
  behind it than 8, 32 or 128 heights: all close the same, in the same time, and so does the middle
  since land is drawn beyond the borders of the picture ([above](#how-it-is-drawn)). Before that up to
  13 of 100 views were open from there.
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
  | 1000 to 50,000 km | 0.059, 0.039 | 457, 74 |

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

(What is said here of the files that ship was counted before [every tile was made of what touches
it](assembler.md#a-tile-by-itself). Since then 338 of 15,918 tiles have another corner, one step
beside the old one or one of two that are as good. The tests ask the new ones.)

The land, in whole pictures, up to their border and to the edge of the globe
(`tests/e2e/tests/land.rs`):

- **A world without sea**: 848 views from 2 m to 50,000 km, 78.9 million pixels, tiles of 2 to
  16 levels. Nothing is open. Before the rules above were found something was in one view of
  thirty.
- **The horizon through a telescope**: 1000 views across the border of a tile, down to a third
  of a degree high. None of 318,720 pixels at the horizon is open.
- **Low over the ground**: 1661 views from half a metre to 10 km, through coarse pixels and fine
  ones, with the head in any position, along the sides of tiles, and eleven that something was
  open in once. Of 168 million pixels none is open.
- **Up to the border of the picture**: 360 views from 10 cm to 2 m up, beside the side of a tile
  by up to 20 times as much, on a phone, in a low picture and in one with odd numbers of pixels,
  and three that are 16 rows high, one of them as wide as this driver draws. Of 88.9 million
  pixels none is open. If land ends where the picture does 6,395 are.
- **From far away**: 2600 views of an Earth without sea, 1 to 30 pixels wide, and 400 from 60 to
  4500 radii away through long lenses, where it is up to 6000 pixels wide. Nothing is open.
  In 240 of the real one, against the map (next line), 32,283 pixels are off by 0.034 on
  average, and 8,436 at its edge, where a pixel is thousands of kilometres deep, by 0.085.
- **Against the map.** Rays through every pixel ask Natural Earth's own polygons, in latitude
  and longitude, without the cube, tiles or steps: 80 views, 3.5 million pixels right, and
  61,173 on a coast, whose share of land is off by 0.028 on average and by 0.001 all together.
- **At the edge of the globe**: 240 views, 35,823 pixels. Close to the ground their share of
  land is off by 0.002 on average, from far away by 0.039. In 139 it is by more than half.
- **Land and sea exchanged**: in 12.4 million pixels every sample is land in one of the two
  pictures.
- **Beaches** from 30 m to 100 km away, 60 views, against the outlines in the tiles: 3.7 million
  pixels right, and 91,062 on a coast off by 0.008 on average. (140,650 more show places so
  close to a cut edge that the outlines do not say on which side they are. They are not judged.)
- **From afar**, 100 km to 30,000 km, where coarser tiles are drawn, through anything from a
  wide lens to a telescope: 100 views against the outlines of the last level. 6.0 million pixels
  are right, and 127,936 on a coast are off by 0.038 on average.
- **Two straight coasts** of 1100 km from 30 m to 3 km away: 4.1 million pixels right, and
  65,982 on the coast off by 0.026 on average.
- **Right above a coast**: 12 views from 0.8 to 25 m up of one that goes through the middle of
  squares, where which way round its triangles go hangs on the last sixteenth of a pixel. 36,021
  pixels right, and 1,857 on the coast off by 0.10 on average (see [Known flaws](#known-flaws)).
- 26 places that everybody can look up, from five heights each.
- Colours: land and sea in their own, under lines and air (1.3 million pixels).

What is on the land (`lakes_and_ice.rs`):

- **Against the map**: made-up lakes and ice on the real land, many of which overlap, against
  the outlines in latitude and longitude that they were made from. 60 views from 160 km to
  50,000 km: 1.70 million pixels of water, 250,316 of land and 537,305 of ice are right, and
  154,855 on an outline are off by 0.028, 0.022 and 0.016 on average, and by less than 0.001 all
  together.
- **Shores and glaciers of the Earth** from 30 m to 100 km away, 60 views, against the outlines
  in the tiles: 1.00, 1.82 and 0.63 million pixels right, 124,285 on an outline off by 0.006,
  0.012 and 0.009. And 60 from 100 km to 30,000 km, against the outlines of the last level:
  0.94, 2.10 and 0.34 million right, 335,266 off by 0.027, 0.034 and 0.012. (237,364 pixels
  close by and 33,627 from afar show places too close to a cut edge, as with the beaches.)
- **Tongues of ice and slivers of land that are thinner than a pixel**: where rays pass beside
  them, and samples do not, each of the four samples has to show what is less than 0.7 pixels
  from it. In all of these pictures that was asked in five pixels.
- **A lake takes away the land under it and no more.** Of an Earth whose lakes have the land's
  own outlines no land is left, in 8.3 million pixels.
- **Ice covers what is under it and no more**: ice on all of the land, on all of the sea, and
  everywhere, 8.5 million pixels. (In 67 of them one sample of land is under ice of the sea,
  where tiles of two levels meet.)
- **At the edge of the globe**: 240 views of made-up ice. The shares of water, land and ice are
  off by 0.004, 0.000 and 0.004 from less than a kilometre up, and by 0.078, 0.043 and 0.058
  from more than 1000. In 33 of 38,548 pixels one of them is by more than half. All together
  there is up to 1.6% too much or too little of something from one height; in eight other sets
  of views it was up to 1%, more or less, for one coast may be in a hundred of these pixels.
- **Low over the ground**, 0.5 to 10 m, no sea shows on an Earth that is all ice: 400 views, 9.7
  million pixels.
- **However a GPU rounds**: with both paints up to five steps beside what they are, 921,600
  pixels with every mixture of samples are the same to the last bit.
- 39 places that everybody can look up: lakes, islands in lakes, glaciers and ice shelves.
- The colour of ice under light and air (585,912 pixels).

In the crate itself: on every level a tile has what each of the mosaics has there; nothing
that is in a picture is left out of it, of any layer. (4000 views of islands anywhere in their
tiles. 34,187 of them were seen, 46,408 left out, and 5,841 drawn for nothing.)

And in `land_life.rs`:

- Every Vulkan call that makes, moves or removes the land fails once, offscreen and in a window,
  with ice and without, and nothing is left behind. The commands of a frame are compared one by
  one, with every argument, for land alone and for all three.
- What is off is not there, whatever else is on, and does not change which tiles are drawn (3000
  views for each layer); ice that is out of sight costs nothing.

`tests/mutants/land_*.mutant`, and those of the engine, the GPU crate and the program that have
`land`, `mask`, `lakes` or `ice` in their names: what must be noticed.

Three reviewers who had not written it looked at the geometry of the land, at the use of Vulkan
and at the tests. They found what is described above of low heights, of fine and coarse pixels
and of the place opposite the viewer, and several tests that would not have noticed what they
claimed to.

Four others looked at lakes and ice: at the drawing, at Vulkan and the program, at the tests,
and at [how the data are made](assembler.md). The numbers in the mask had no room for rounding
then. A frame did not wait for all stages of the one before that may count. A file that had gone
bad took the land away with it when its key was pressed. And no test would have noticed sea at
the horizon low over ice, programs for ice that were left from a surface of another format, or a
layer that is off and still asks for finer tiles.

## Known flaws

- **What it costs on a GPU is not known.** Two phones have run the program, in an older
  version, and their logs do not tell the parts apart ([phones](../PHONES.md#what-the-first-phone-said)).
  That it is the better way there, for land as for lakes and ice, is an estimate (above).
- **On Mali the mask probably does not stay on the chip.** Khronos' sample [for Arm's
  GPUs](https://docs.vulkan.org/samples/latest/samples/performance/subpasses/README.html) lists
  when two parts of a pass are merged: among other things all attachments have the same number
  of samples, and the one for depth and stencil does not change between them. Neither holds
  here. Then the mask goes out to memory and comes back, a byte per pixel each way: 2.6 MB and
  2.6 MB for a picture of 1080 x 2400. Whether they are merged can be asked on the device
  ([`VK_EXT_subpass_merge_feedback`](https://developer.arm.com/community/arm-community-blogs/b/mobile-graphics-and-gaming-blog/posts/vulkan-subpasses-the-good-the-bad-and-the-ugly)).
  On a Mac the driver that the program is meant to bring, KosmicKrisp, belongs to Mesa, whose
  [common code](https://docs.mesa3d.org/vulkan/renderpass.html) makes a pass of its own of each
  part and reads the mask as a texture. Whether KosmicKrisp does better was not found out, nor
  what Adreno does.
- **Memory for the mask.** Where a GPU has no memory that takes place only when it is used, or a
  driver does not give it for images like these, they take their 9 bytes per pixel: 69 MB
  for 3456 x 2234 pixels. Where a GPU has no stencil without depth it is 21 bytes, or 25 and
  more.
- **Natural Earth is coarse**: a coast may be some hundred metres off, and near the ground it is
  seen to be made of straight pieces. It has only the larger lakes, no glacier in Africa, and
  nothing but ice in Antarctica ([more](assembler.md#known-flaws)).
- **One colour** for deserts and forests, and one for all ice. They are placeholders until there
  is land cover. Lines of the graticule can hardly be seen on ice.
- **Slivers of land between ice and sea.** Every layer is simplified by itself. Where the edge
  of the ice is the coast, on the map one line, the two are drawn up to 0.7 pixels apart, and
  single samples of land may show between them. So many of the pixels in which ice and sea meet
  have a fifth or more of land that is not there: in Antarctica none from 10 to 100 km, 0.3%
  from up to 1000, 2.4% from up to 10,000 and 3.4% from farther away. In pictures of three such
  coasts nothing of it could be seen, even five times enlarged.
- **Ice is painted in pictures that show none** (table above). The box around ice at two ends of
  a tile may reach into the picture though neither end does. To ask the boxes in the tile's
  quarters, too, and in theirs would save the second coat in 11 of 100 views from 1000 to 10,000
  km at 1280 x 720, in 2 of 100 at 1080 x 2400 and in 3 or less from any other height, for 0.4
  to 0.8 µs in 99% of the views. It would be under a hundredth of the time on average, and was
  left for later.
- At the edge of the globe there is 0.6 to 1.8% too little ice in Antarctica, in four sets of 60
  views from 100 to 1000 km up. (Land in its place: 0.4 to 1.5%.) Its outline has long straight
  edges near the pole.
- **An edge is straight in space**, so its middle is under the ground. On coarse levels that is
  up to a pixel when seen from the side. Near the ground no edge is longer than 45 steps, 2.2
  km, whose middle is 10 cm deep: seen from a height of 2 m, a coast is up to 5% nearer than it
  is. Lines along the border of a tile are cut at squares only, so a coast exactly there would
  be as much as 49 m deep on the last level.
- **A coast right below somebody who is low over it may be drawn in another direction.** One edge of
  it goes from far ahead of them to far behind. In the picture both ends are next to one point of the
  horizon, and from there to the ground at their feet the edge goes where these two show it, which are
  rounded to a sixteenth of a pixel. In 200 pictures from exactly above a straight coast, 64 x 64 pixels
  from 0.5 to 316 m up, 4,099 of 629,545 pixels that are clear of it were on the wrong side of it. They
  are in 31 pictures, none from more than 12 m up, and nine of ten of them from less than 2 m.
- Where an edge is cut (there, and at the sides of squares) the new corner is on a whole step:
  up to 0.75 of a step beside the line, 36 m on the last level.
- Where two levels meet, a coast ends on the straight line of the coarser tile: up to 0.55
  pixels beside its place.
- The edge of the globe itself is not smoothed.
- **Pictures of a few pixels, and lenses that no camera has.** Where a pixel is larger than a
  quarter of a radian land is lost: in a picture of a single pixel from 50 degrees on, in one of
  16 x 16 from 150. An Earth of less than a third of a pixel is all sea. In a picture of fewer
  than ten rows, or through a lens of more than 165 degrees, tiles of very different levels can
  meet, and their sides then do not. So close to the ground may be pixels finer than 3.3
  millionths of a radian (a lens of 0.02 degrees from 1.1 km up), for which
  [the globe](globe.md#known-flaws) is not made either.
- **A picture that shows all but the last sixth of a degree below the viewer's own height**, on both
  sides of somebody who looks straight down, is not land up to its sides. In one of 4096 x 16 pixels,
  179.7 degrees wide, 307 columns were open at one side from 40 cm up, and half of one of 8192 x 16.
  One that is 179.4 degrees wide had none. The room that a corner keeps below that height is measured
  in pixels as they are where the corner was before it was brought down. For somebody who looks down
  that is much farther ahead, and so it is too much: the ground that is drawn ends some 4,000 km behind
  the horizon, and there that can be seen.
- Where the horizon runs in the last row of a picture a sample is open more often than
  elsewhere: in one of 981,215 such pixels, in 8,800 pictures.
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
  there is land, and what is counted -1 is sea. (A lake would not show on land that is counted
  twice.) A stencil counts to 255, and it begins with 127: at a place that outlines go round
  more than 128 times there would be a hole.
- **This driver leaves out a sample now and then**, one of the four of a pixel. That is the rest
  of what is said above of thin triangles: it takes which way round they go from their three
  corners
  ([source](https://github.com/google/swiftshader/blob/master/src/Pipeline/SetupRoutine.cpp))
  before it cuts them off
  ([source](https://github.com/google/swiftshader/blob/master/src/Device/Clipper.cpp)). When areas
  were drawn to the picture alone it was ten in 403 million pixels of 15,000 pictures of every
  shape, at angles of up to 150 degrees and with the head in any position. Now it is none in the
  349 million that the tests look at, and one where the horizon runs in the last row (above). The
  tests allow for two to four, and say so where they do. What GPUs do there is not known.
- **A picture as wide as the GPU can draw** has nothing around it on its left and right, and one as
  high nothing above and below ([why there should be](#how-it-is-drawn)). A column or a row at such a
  border may be open where a driver cuts triangles off there. In the model of Mesa's that is so in 12
  of 150 pictures that are 8,192 wide, up to five columns, if the GPU can draw no more than that; in
  one of 150 if it is 8,184; and in none if it is 8,000. SwiftShader is such a GPU, and had none in
  the same pictures. (No screen is as wide as that. Every GPU has to draw 4,096 at least.)
- **A file can be made to be slow.** The gate lets in what is well formed, and `atlas_land` at
  most 8 million corners for all parts together, twice what ships. They may all be in one tile:
  25 million vertices for a frame. (17.5 million took 1.9 s on SwiftShader.) While they are made
  the program takes up to 250 MB. If there are more, that part on the land which has the most of
  them is left out, and its file named.
- At rest the first frame without land, the first with land and the first with ice each have a program
  compiled, 140 ms on this driver. In motion they have one together, and on a phone always.
- Switching land, lakes, ice, rivers or borders on or off takes up to 150 ms (more on a
  phone), in which the window stands still. All files are read again each time, and all corners
  made again.
- If the GPU cannot make the mask in a window of a new size, `atlas` says so and goes on
  without land. The key C brings it back when there is. (The engine refuses frames with land
  until it is given another size, and draws those without.)
- All of the land is in memory, with all that is on it, unless it comes out of [one file](store.md)
  (`--world`), of which only what is in view is loaded. What is finer than this has to come out of such a file.
- From below the ground no land is seen, as with [the globe](globe.md#known-flaws).
