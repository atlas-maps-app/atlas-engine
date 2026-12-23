# Rivers and borders (`atlas_land`, `shaders/line.*`)

Lines on the ground: the rivers of the Earth and the borders of its countries, from all of the
Earth down to a riverbank. They are two parts:

| part | off with | key | drawn is | or another file |
|---|---|---|---|---|
| `Features::RIVERS` | `--no-rivers` | V | `assets/rivers.strokes` | `--rivers FILE` |
| `Features::BORDERS` | `--no-borders` | B | `assets/borders.strokes` | `--borders FILE` |

Neither is one of `Features::ALL`. The program has both on. They lie on [the land](land.md):
without it they do nothing, and those that come with the program are made for the land that
does, so with `--land` they are drawn only if they are named as well. The files are made by [the
assembler](assembler.md#lines) and let in by [the gate](gate.md).

A river has the colour of the sea, and is under the ice, if there is any. A border is orange and
goes over everything on the ground. Where countries do not agree about it, or have not said
where it is, it is dashed, and so is a river that is dry for a part of the year. Light and air
are the same on them as on all that is on the ground.

## How wide, and from when on

Every line has a **rank**, which says from when on it is seen: rank 4 n from zoom level n of the
maps that are usual on the web, on which a pixel shows as many metres of the ground as there.
(Natural Earth says so for each line. Rank 0 is for 156,543 m in a pixel, and four ranks further
it is half as many.) There it begins as nothing, and it grows with every level that somebody
comes closer:

| | for each level | up to |
|---|---:|---:|
| a river | 0.7 pixels | 3 |
| a border | 4 pixels | 1.8 |

So nothing appears all at once, and nothing is as wide as it gets as soon as it is there. How
many metres a pixel shows is asked at each place of a line (to 0.3%: the Earth is taken for a
ball there), not for the picture as a whole: in a picture with the horizon in it a river gets
narrower the farther away it is, and small ones come to an end. A line is a band that lies on
the ground: seen from the side it is narrower, as everything there is.

`View::density` says how many pixels of a screen look like one of an ordinary one (`--density`,
1 to 8; a window with `--high-density` asks the display). Lines have as many times more pixels
then and look the same.

## How it is drawn

1. **Which tiles, and what in them** (`choice.rs`, on the CPU, anew for every frame). They are
   the tiles that [the land](land.md#how-it-is-drawn) has chosen: one tree says for each of them
   what every layer and every kind of line has in it. A tile with lines is drawn if the box
   around them is in the picture, or half of a line's width beside it. Its lines stand in the
   order of their ranks, so those that can be seen from there are the first so many of them.
   Rivers are left out of tiles that are all ice, or all lake.
2. **A triangle for every edge** (`line.vert`). There are no vertex and no index buffers: a
   corner is one word with 6 bits for the rank and 13 for each of its two steps, and a line goes
   from every corner to the next, but not to one that begins another. An edge is cut off at the
   horizon, before the viewer and beside the picture. At both ends of what is left the shader
   works out how a pixel's worth of the ground is seen there, along the edge and across it. From
   that follows how far its band is seen to every side, with round ends and soft edges, and a
   triangle that has all of it inside: one side along the edge, the other two at the angle that
   makes it small.
3. **How much of a pixel** (`line.frag`). How far a pixel is beside the edge, and before or
   behind its ends, is linear in the picture, but for a factor that a lens makes. So these three
   numbers go from the corners of the triangle to the pixel, with half of the band's width as a
   fourth, and from them and from how they change from one pixel to the next follows the share
   of its square that the band covers: exact for a straight band, close to it at its ends.
4. **Of all edges the most.** The shares go into an image of their own with two bytes for a
   pixel, one for rivers and one for borders, and what remains is the largest that any edge has
   written (`VK_BLEND_OP_MAX`). So the edges of a line may overlap where it bends, in any order,
   and no bend is seen.
5. **The globe** reads the two numbers of the pixel it draws, as an input attachment, and mixes
   the colours: rivers into the land, then ice over them, and borders last.

Steps 2 to 4 are a part of the pass of their own, between the mask of the land and the globe.
That part exists only for frames with lines in them. A land with lines has two passes, one with
it and one without: with one for both, a picture of Antarctica without any line took 5 to 6%
longer.

**Straight between two corners** is a line that goes under the ground. On the last level no edge
is longer than 90 steps, 4.4 km, whose middle is 38 cm deep. On the others it may be as long as
gives a quarter of a pixel at most.

## Budget (asserted by tests)

| per frame | with lines in the picture | with land, but no lines |
|-----------|------|------|
| passes | 1, in three parts | 1, in two |
| draws | one more for each tile with rivers, and for each with borders (at most 128 each) | see [land](land.md) |
| pipeline binds | one more | |
| push constants | 20 bytes more for each of those tiles | |
| uploads, heap allocations, new Vulkan objects | 0 | 0 |

| only while the engine has a land with lines | |
|---|---|
| corners | 3,554,732 bytes: rivers 2,641,852, borders 912,880 |
| the image for lines | 2 bytes for each pixel: 1.8 MB at 1280 x 720, 5.2 MB at 1080 x 2400. As with the mask, in memory that takes no place until it is used, if the GPU has such |
| Vulkan objects | 9 more, and one allocation: the image and its view, the second pass, its framebuffer (one for each image of a window) and its programs, and the one for lines |
| the tree, for the CPU | 622 KB for all parts, 289 KB without lines |

The globe's program has 5 instructions more for rivers or for borders, and 10 for both. In a
picture without any it is the one it was.

## Measured

**A frame** in ms on SwiftShader, which draws on the CPU, with land, lakes and ice, and all
other parts off (the lowest of six medians of 15 frames each, and of 9 for the large ones). The
views are those of [the land](land.md#measured). "Tiles" are those with lines in them:

| 1280 x 720 | none | rivers | | | borders | | | both |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| | ms | edges | tiles | ms | edges | tiles | ms | ms |
| Africa from 16,000 km | 26.4 | 933 | 4 | 27.3 | 4,171 | 4 | 27.9 | 28.0 |
| the north of Canada from 3000 km | 40.3 | 4,489 | 9 | 41.7 | 3,467 | 7 | 41.0 | 41.7 |
| the Great Lakes from 1500 km | 14.1 | 3,980 | 10 | 15.1 | 240 | 4 | 14.8 | 15.3 |
| Antarctica from 8000 km | 16.6 | 785 | 3 | 17.3 | 2,911 | 4 | 17.4 | 17.5 |
| the south of Finland from 20 km | 17.1 | 858 | 9 | 17.7 | 218 | 4 | 17.5 | 17.6 |
| Finland's lakes from 100 km | 15.5 | 1,045 | 9 | 16.5 | 299 | 5 | 16.4 | 16.4 |
| Norway from 400 km, towards the horizon | 24.3 | 3,180 | 13 | 25.3 | 999 | 9 | 25.0 | 25.3 |
| Antarctica's ice from 300 km | 10.3 | 0 | 0 | 10.3 | 0 | 0 | 10.3 | 10.4 |
| a beach from 2 m | 7.1 | 71 | 1 | 7.7 | 0 | 0 | 7.1 | 7.7 |
| together | 171.7 | | | 178.8 | | | 177.3 | 179.9 |

| 1080 x 2400 | none | rivers | | | borders | | | both |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| | ms | edges | tiles | ms | edges | tiles | ms | ms |
| Africa from 16,000 km | 50.0 | 4,918 | 11 | 52.0 | 7,837 | 13 | 52.3 | 53.0 |
| the north of Canada from 3000 km | 39.1 | 1,907 | 7 | 40.6 | 0 | 0 | 38.8 | 40.7 |
| the Great Lakes from 1500 km | 22.7 | 2,634 | 20 | 24.6 | 126 | 7 | 24.3 | 24.7 |
| Antarctica from 8000 km | 30.0 | 847 | 5 | 31.9 | 1,033 | 3 | 31.6 | 31.8 |
| the south of Finland from 20 km | 22.9 | 372 | 6 | 24.6 | 28 | 1 | 24.5 | 24.4 |
| Finland's lakes from 100 km | 24.1 | 40 | 1 | 25.6 | 152 | 2 | 25.7 | 25.6 |
| Norway from 400 km, towards the horizon | 31.9 | 350 | 5 | 33.5 | 550 | 7 | 33.7 | 33.8 |
| Antarctica's ice from 300 km | 24.1 | 0 | 0 | 24.2 | 0 | 0 | 24.1 | 24.1 |
| a beach from 2 m | 18.8 | 0 | 0 | 18.8 | 0 | 0 | 18.6 | 18.7 |
| together | 263.6 | | | 275.9 | | | 273.6 | 276.8 |

That is 5% more for both kinds of lines, all pictures together. Where no line is in sight it is
nothing: that frame has no part for lines. A few edges cost 0.4 to 0.9 ms at 1280 x 720 and 1.6
at 1080 x 2400, because every pixel of the picture has to be cleared, read and mixed. Thousands
of them cost little more.

**Choosing tiles**, 4000 random views from 2 m to 50,000 km, on one core of an Apple M1 Pro, all
that there is of land, lakes, ice, rivers and borders:

| picture | half of the views | 99% | longest | 99%, without lines | tiles of lines, on average | most |
|---|---:|---:|---:|---:|---:|---:|
| 1280 x 720 | 2.1 µs | 12.6 µs | 19.1 µs | 9.4 µs | 3.1 | 58 |
| 1080 x 2400 | 1.9 µs | 14.2 µs | 21.0 µs | 11.4 µs | 2.8 | 61 |
| 2560 x 1440 | 2.0 µs | 17.5 µs | 30.7 µs | 13.8 µs | 3.9 | 82 |
| 3840 x 2160 | 2.0 µs | 27.8 µs | 48.7 µs | 21.3 µs | 5.2 | 139 |

**At the start**, once: 7 ms more for the gate to read the two files, 9 ms more to make their
corners, and 12 ms more until the engine has all of it. Together it is 130 ms now. The first
frame with lines in it has a program compiled for the globe and one for the lines: with
everything in sight at once it comes 200 ms later than others on this driver, without lines 130.

**The program** would have grown by 33 KB (in steps of 16, as its file does on a Mac). As much
was taken off again when [its shaders were packed](spirv.md#packed), so it has 586 KB as before.

## Ways to draw a line, measured against each other

All of these were built (the prototypes are not in the repository). Two questions: how close is
what they draw to what should be there, and what does it cost.

**How close.** Every pixel is asked with 64 rays how much of it is covered by a line. The
numbers are the usual (root mean square) difference over all pixels that a line touches, in nine
pictures of 1280 x 720 with 45,508 such pixels for rivers and 41,282 for borders:

| | rivers | borders |
|---|---:|---:|
| **a triangle for each edge, the most of all** | 0.036 | 0.042 |
| the same with two triangles for each edge | 0.036 | 0.042 |
| a pixel is a strip instead of a square | 0.040 | 0.046 |
| and a line's end is not held to the line's sides | 0.044 | 0.051 |
| four samples for each pixel, covered or not | 0.096 | 0.093 |
| one edge over the other | 0.096 | 0.108 |
| the sum of all edges | 0.148 | 0.165 |
| *the best there can be, if the most of all edges counts* | 0.030 | 0.037 |

In 1,021 pictures from anywhere (2.0 million pixels) the way that was taken is 0.041 off, and so
is the best there can be with it. What is left are bends and crossings inside of a pixel: there
two edges cover more together than either.

**What it costs.** A triangle around a band has 14.2 pixels to shade for every edge, two
triangles 11.8, and neither is much: the vertex shader runs three times for each edge instead of
six. ms on SwiftShader, nine pictures together:

| | without lines | one triangle | two |
|---|---:|---:|---:|
| 1280 x 720 | 187.5 | 195.4 | 198.1 |
| 1080 x 2400 | 291.5 | 305.4 | 309.7 |

(The prototypes of that day. The program as it is now is in the table above.)

## Tried and rejected

- **Two triangles for each edge, as one strip per instance**: 283 ms instead of 88 for one
  picture. This driver takes its time for every instance.
- **Holding a line's end to its sides more closely**, with two more bounds: 0.0406 and 0.0404
  instead of 0.0409, for 830 bytes more of a program of 3,684.
- **The product of how far a pixel is inside along the edge and across it**: 0.064.
- **One pass for all pictures with land**, whether there are lines in them or not: see above.
- **Lines counted in the land's stencil**, as areas are: that is the "four samples" in the table
  above, five steps from nothing to all, and for each kind of line a coat of paint.

## How it is judged

Against lines and rays, in whole pictures (`tests/e2e/tests/lines.rs`). A reference of its own
says how much of a pixel is covered: it knows where lines are and from when on they are seen,
and nothing of tiles, levels or triangles. What the pictures below are off by is the usual
difference as above, first for rivers, then for borders:

- **Lines that are the same on every level**, made up on whole steps, from 1 km to 30,000 km, on
  ordinary screens and on finer ones: 300 pictures, 175,200 and 190,729 pixels with a line,
  0.028 and 0.029 off, and all lines together cover 99.9% and 99.9% of what they should. Of 46.5
  million pixels without a line near 99 show something, 0.18 at most.
- **Those that ship, from 300 m to 60 km**, as the last level has them, dashes and all: 131
  pictures, 0.023 and 0.019 off, 100.0% and 100.1% covered.
- **From afar**, 100 km to 30,000 km, where coarser tiles are drawn, against the outlines of the
  last level: 120 pictures, 0.065 and 0.077 off, 98.9% and 98.3% covered. (Lines are shorter
  when they are simplified.)
- **Against the map**: rays ask Natural Earth's own lines, in latitude and longitude, without
  the cube, tiles or steps. 160 pictures, 0.058 and 0.063 off, 99.4% and 99.5% covered.
- 12 rivers and 10 borders that everybody can look up, and five places without any.
- **A finer screen** shows the same: four of its pixels together what one of an ordinary one
  does. If it is not told so, it shows less than three quarters of it.
- **Nothing jumps**: from 30,000 km down to 3 km over three places, a hundredth closer from
  picture to picture, never more than one pixel in 500 becomes a line, or stops being one.
- Rivers are under the ice and borders over everything, and nothing changes but the ground that
  they cover.

In the crate itself: every line that shows is drawn. In 6000 views 47,749 lines were seen in
tiles, 168,757 left out and 41,902 drawn for nothing. And in `lines_life.rs`: every Vulkan call
that makes, moves or removes the land with its lines fails once, offscreen and in a window; the
commands of a frame are compared one by one with every argument; what is off is not there and
decides nothing.

`tests/mutants/line_*.mutant`, `land_lines_*`, and those of the gate, the assembler, the GPU
crate, the engine and the program with `line`, `stroke`, `river` or `border` in their names:
what must be noticed.

## Known flaws

- **No GPU has drawn it.** What is said about costs is from a driver that runs on the CPU.
- **On Mali the most of all edges may have to be worked out by a program.** Mesa's driver for
  these GPUs says that their hardware [only adds and
  subtracts](https://github.com/chaotic-cx/mesa-mirror/blob/main/src/panfrost/lib/pan_blend.c),
  and has a small program for the rest, which runs for every pixel of every edge. Whether Arm's
  own driver has another way was not found out. If it costs too much there: drawing hard edges
  into the four samples of the land's mask needs no blending, at the price in the table above.
- What is said of [the land's mask](land.md#known-flaws) and of drivers that do not merge the
  parts of a pass holds here, too, for 2 bytes a pixel more. The part for lines and the globe
  have both one sample for each pixel and no stencil, so by Khronos' list Mali could merge these
  two.
- **A river is as wide as its line**, not as it is. Near the ground the Amazon is three pixels
  wide. What there is of its shores is in the land and the lakes.
- **Natural Earth is coarse**: made for maps on which ten kilometres are a millimetre. Near the
  ground a river does not lie in its valley, and only the larger ones are there. Many go through
  lakes, as a line in the middle: on water it cannot be seen.
- **Whose borders?** There is no view of the world on which all agree. These are the ones that
  Natural Earth draws by default, which go [by who controls the ground, not by
  law](https://www.naturalearthdata.com/about/disputed-boundaries-policy/). Its table says for
  some thirty countries how they see each border, too. That is not used yet. Zones beside a
  border and leased land are left out (9 of 515 lines).
- **Nothing of it is seen at night.** Lines are painted on the ground, and there is no light on
  it.
- **Dashes change where the level does**: they are 48 steps long, which is another place on the
  ground on each level. When somebody comes closer they are drawn anew all at once, twice as
  many. Near the horizon they are smaller than a pixel and become a solid line, thinner than
  others.
- **Round ends**: a line that really ends, and every dash, is drawn half its width too long.
- Of two lines that nearly touch, or cross, a pixel shows the one that covers more of it, and
  not both together. Where many small edges come together near the horizon, single pixels are
  off by up to 0.9.
- **Seen from low over the ground** a line's sharp bend or its end goes on for some pixels: one
  of about 400,000 pixels without a line shows up to a quarter of one that is 3 to 8 pixels
  away.
- **Where an edge is cut** on the last level the new corner is on a whole step, up to 36 m
  beside the line. An edge itself is straight in space: seen from 100 m up, its middle is some
  three pixels beside its place.
- Lines are simplified by themselves, as the areas are. So a border that is a river, or a river
  that ends at a coast, may be up to 0.7 pixels beside it.
- A `density` of less than 1 is taken for 1: lines do not get thinner than on an ordinary
  screen. And the width of the graticule's lines does not follow it.
- `FrameStats` does not say how many pixels lines are drawn to. Only a GPU knows.
- What is said of [files made to be slow](land.md#known-flaws), of pictures with more tiles than
  there is room for and of switching parts on and off holds here, too.
