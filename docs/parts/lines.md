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
many metres of the ground a pixel shows is asked at every place of a line, not for the picture
as a whole: in a picture with the horizon in it a river gets narrower the farther away it is,
and small ones come to an end. A line is a band that lies on the ground: seen from the side it
is narrower, as everything there is.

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
   makes it small. A GPU rounds the corners of a triangle, so the shader does it first, and
   gives each of them the numbers that belong to where it is then.
3. **How much of a pixel** (`line.frag`). How far the ground that a pixel shows is beside the
   edge, and before or behind its ends, is linear in the picture if it is taken as a part of how
   far ahead of the viewer that ground is. So is the distance from which on the line is seen.
   These four numbers go from the corners of the triangle to the pixel. They say **which place
   of the edge is the nearest** to that ground, and how far away that place is. From this
   follows how wide the band is there, and from all of that, and how it changes from one pixel
   to the next, the share of its square that the band covers: what is between two lines at right
   angles to the way to the nearest place of the edge, but no more than between the band's two
   sides, and no more than between its two ends. That is exact for a straight band, and close to
   it at its ends. **Where the line goes on** beyond an end the band does as well: the vertex
   shader follows the line's next corners, up to four, as far as a pixel reaches. Else a pixel
   in which one short edge follows another would show the most that one of them covers, which is
   less than the line does.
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

**Straight between two corners** is a way under the ground. On the last level no edge is longer
than 107 steps, 5.2 km, whose middle is 53 cm deep. Somebody who stands on it, two metres up,
would see it far beside its place, or not at all. So the shader raises an edge: it is on the
ground where it is nearest to the viewer, and turned so that it is beside its place by as little
as can be elsewhere. That is an angle of at most a quarter of its length over the Earth's
radius, less than a fifth of a pixel for 720 rows at 45 degrees. On the other levels an edge may
be as long as gives a quarter of a pixel without that.

**Where a longer edge is cut** the new corner is on a whole step, 49 m from the next one, and
the nearest step is up to 34 m beside the line. But of those a few steps before and behind one
is nearly on it. `lines.rs` looks at 17 of them and takes the best: half of all cuts are a metre
beside their line or less, nine in ten less than 5 m, and none more than 25 m.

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
| corners | 3,554,736 bytes: rivers 2,641,852, borders 912,880, and a last word |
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
| Africa from 16,000 km | 28.2 | 933 | 4 | 28.8 | 4,171 | 4 | 29.4 | 29.6 |
| the north of Canada from 3000 km | 43.6 | 4,489 | 9 | 44.2 | 3,467 | 7 | 44.5 | 44.5 |
| the Great Lakes from 1500 km | 15.5 | 3,980 | 10 | 16.7 | 240 | 4 | 16.1 | 16.7 |
| Antarctica from 8000 km | 17.9 | 785 | 3 | 18.9 | 2,911 | 4 | 19.0 | 19.1 |
| the south of Finland from 20 km | 18.5 | 858 | 9 | 19.2 | 218 | 4 | 18.9 | 18.8 |
| Finland's lakes from 100 km | 17.2 | 1,045 | 9 | 18.0 | 299 | 5 | 17.1 | 18.1 |
| Norway from 400 km, towards the horizon | 26.1 | 3,180 | 13 | 27.0 | 999 | 9 | 26.4 | 27.0 |
| Antarctica's ice from 300 km | 11.5 | 0 | 0 | 11.5 | 0 | 0 | 11.4 | 11.5 |
| a beach from 2 m | 8.0 | 71 | 1 | 8.7 | 0 | 0 | 8.3 | 8.9 |
| together | 186.5 | | | 192.9 | | | 191.1 | 194.2 |

| 1080 x 2400 | none | rivers | | | borders | | | both |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| | ms | edges | tiles | ms | edges | tiles | ms | ms |
| Africa from 16,000 km | 55.3 | 4,918 | 11 | 56.3 | 7,837 | 13 | 57.8 | 57.6 |
| the north of Canada from 3000 km | 43.9 | 1,907 | 7 | 45.2 | 0 | 0 | 44.0 | 45.0 |
| the Great Lakes from 1500 km | 24.8 | 2,634 | 20 | 27.2 | 126 | 7 | 27.0 | 27.9 |
| Antarctica from 8000 km | 34.3 | 847 | 5 | 35.0 | 1,033 | 3 | 35.2 | 35.6 |
| the south of Finland from 20 km | 25.1 | 372 | 6 | 26.7 | 28 | 1 | 27.0 | 26.7 |
| Finland's lakes from 100 km | 26.2 | 40 | 1 | 28.3 | 152 | 2 | 28.1 | 28.4 |
| Norway from 400 km, towards the horizon | 35.8 | 350 | 5 | 36.6 | 550 | 7 | 37.6 | 37.0 |
| Antarctica's ice from 300 km | 26.6 | 0 | 0 | 27.3 | 0 | 0 | 27.1 | 27.1 |
| a beach from 2 m | 20.6 | 0 | 0 | 20.6 | 0 | 0 | 20.4 | 20.9 |
| together | 292.6 | | | 303.4 | | | 304.3 | 306.2 |

That is 4 to 5% more for both kinds of lines, all pictures together. Where no line is in sight
it is nothing: that frame has no part for lines. (The same work took up to 0.7 ms more or less
from one time to the next: so much of the numbers is noise.) Up to a thousand edges cost up to
1 ms at 1280 x 720 and 0.7 to 2.2 at 1080 x 2400, because every pixel of the picture has to be
cleared, read and mixed. The most that there are in these pictures, 8,000 and 13,000, cost 0.9
and 2.3, hardly more than a few.

**Choosing tiles**, 4000 random views from 2 m to 50,000 km, on one core of an Apple M1 Pro, all
that there is of land, lakes, ice, rivers and borders:

| picture | half of the views | 99% | longest | 99%, without lines | tiles of lines, on average | most |
|---|---:|---:|---:|---:|---:|---:|
| 1280 x 720 | 2.1 µs | 12.8 µs | 17.5 µs | 9.3 µs | 3.1 | 58 |
| 1080 x 2400 | 2.0 µs | 14.4 µs | 21.1 µs | 11.0 µs | 2.8 | 61 |
| 2560 x 1440 | 2.1 µs | 17.5 µs | 31.8 µs | 13.4 µs | 3.9 | 82 |
| 3840 x 2160 | 2.1 µs | 27.7 µs | 48.0 µs | 21.0 µs | 5.2 | 139 |

**At the start**, once: 7 ms more for the gate to read the two files, 17 ms more to make their
corners (8 of them to look for good places to cut long edges), and 18 ms more until the engine
has all of it. Together it is 150 ms now, 107 without lines. The first frame with lines in it
has a program compiled for the globe and one for the lines: with everything in sight at once it
comes 252 ms later than others on this driver, without lines 135.

**The program** would have grown by 50 KB (in steps of 16, as its file does on a Mac). As much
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

(Both tables are about the prototypes of that day. What the program does now is in the tables
above and [below](#how-it-is-judged).)

## Tried and rejected

- **Two triangles for each edge, as one strip per instance**: 283 ms instead of 88 for one
  picture. This driver takes its time for every instance.
- **An edge that adds what its neighbour covers of a pixel**, worked out along four rows through
  it, instead of the most of both: 0.029 and 0.034 where it is 0.027 and 0.028 now (the first
  row of the table below), for 1.2 KB more. With an answer for chains of short edges, too, 0.037
  and 0.041.
- **Following a line for 8 or for 16 corners** beyond an edge's end, instead of 4: no
  difference. For one only: 0.11 and 0.13 for lines in short pieces, where it is 0.005 and 0.006
  now.
- **How much a lens enlarges the band worked out once**, where the edge is nearest, instead of
  at both of its ends: in pictures 500 times as wide as high a wedge of a line was missing.
- **A width that goes by how far away the ground is that a pixel shows**, instead of the place
  of the line that is nearest to it: 0.104 and 0.064 for wide lines through wide lenses, where
  it is 0.014 and 0.024 now.
- **Soft edges that know how the width changes** from one pixel to the next: 0.0044 instead of
  0.0047, and at best 0.0093 instead of 0.0117, for two derivatives more in every pixel.
- **A band whose reach ends with the picture**, not at a fixed length: nothing better anywhere,
  and in one set of pictures 79,000 pixels with a line where none is.
- **The direction of an edge from both of its ends** instead of the first one: in the pictures
  that can show it, no better (see the known flaws).
- **The product of how far a pixel is inside along the edge and across it**: 0.064.
- **One pass for all pictures with land**, whether there are lines in them or not: see above.
- **Lines counted in the land's stencil**, as areas are: that is the "four samples" in the table
  above, five steps from nothing to all, and for each kind of line a coat of paint.

## How it is judged

Against lines and rays, in whole pictures (`tests/e2e/tests/lines.rs` and `lines_anywhere.rs`).
A reference of its own says with 64 rays how much of a pixel is covered: it knows where lines
are and from when on they are seen, and nothing of tiles, levels or triangles. In the table is
the usual (root mean square) difference over all pixels that a line touches or should touch, and
how much all lines together cover of what they should, first for rivers and then for borders.
"Before" is what the same pictures were off by when this was drawn as it was at first (see
[below](#what-the-reviews-found)):

| | pictures | off by | | covered | | before | |
|---|---:|---:|---:|---:|---:|---:|---:|
| made-up lines that are the same on every level, from 1 km to 30,000 km, on ordinary screens and on finer ones | 300 | 0.0262 | 0.0277 | 99.95% | 99.90% | 0.0284 | 0.0290 |
| those that ship, from 300 m to 60 km, as the last level has them, dashes and all | 131 | 0.0170 | 0.0158 | 100.13% | 100.11% | 0.0225 | 0.0191 |
| from 100 km to 30,000 km, where coarser tiles are drawn, against the last level | 120 | 0.0639 | 0.0750 | 99.59% | 98.24% | 0.0652 | 0.0765 |
| lines of a map that nobody has drawn, through the assembler, against the map | 160 | 0.0567 | 0.0615 | 99.67% | 99.67% | 0.0571 | 0.0626 |
| from close by, 1.6 m to 1 km | 200 | 0.0151 | 0.0173 | 99.99% | 99.92% | 0.4000 | 0.3527 |
| standing on a line, looking along it through a lens of 100 to 170 degrees | 60 | 0.0053 | 0.0071 | 100.01% | 99.96% | 0.1192 | 0.0115 |
| and in any direction, in pictures of 640 x 480 and 2560 x 100 | 160 | 0.0074 | 0.0075 | 100.01% | 99.95% | 0.5139 | 0.5413 |
| standing on a line, 1.6 to 2.5 m up, looking back to where it comes from, up to the horizon | 40 | 0.0055 | 0.0066 | 100.02% | 99.96% | 0.0092 | 0.0097 |
| the same on a screen with three pixels for one | 40 | 0.0036 | 0.0043 | 100.02% | 99.94% | 0.0072 | 0.0077 |
| through a lens of 120 to 165 degrees | 40 | 0.0050 | 0.0051 | 100.03% | 99.95% | 0.0202 | 0.0088 |
| and from 10 to 20 cm up | 40 | 0.0247 | 0.0270 | 100.14% | 100.03% | 0.4066 | 0.3688 |
| from 10 m to 300 km, up to the horizon | 200 | 0.0255 | 0.0278 | 99.81% | 99.56% | 0.1514 | 0.0900 |
| through a lens of 100 to 170 degrees, 1280 x 960 | 30 | 0.0218 | 0.0251 | 100.02% | 99.96% | 0.2472 | 0.1509 |
| through one of 100 to 140 degrees, 640 x 480 | 40 | 0.0231 | 0.0282 | 99.98% | 100.06% | 0.0543 | 0.1165 |
| in a picture of 2560 x 100 | 40 | 0.0286 | 0.0261 | 99.83% | 99.84% | 0.0566 | 0.0499 |
| in one of 8192 x 16, which shows 149 to 176 degrees | 150 | 0.0273 | 0.0247 | 99.85% | 99.79% | 0.2381 | 0.1684 |
| on screens with 1 to 8 pixels for one | 120 | 0.0133 | 0.0263 | 100.02% | 99.91% | 0.0373 | 0.0360 |
| the same through the widest lenses that show them whole, in pictures of five shapes | 200 | 0.0141 | 0.0235 | 99.99% | 100.02% | 0.1526 | 0.0792 |
| and sharp bends from right above, 320 x 240 | 80 | 0.0083 | 0.0078 | 100.02% | 99.93% | 0.1665 | 0.1641 |
| exactly level or upright in the picture, from 2 m to 10,000 km | 120 | 0.0038 | 0.0053 | 100.00% | 99.96% | 0.0100 | 0.0106 |
| the finest lines there can be, from where they begin | 200 | 0.0152 | 0.0135 | 99.98% | 99.97% | 0.0431 | 0.0708 |
| along lines in pieces of 3 and of 12 steps | 80 | 0.0045 | 0.0061 | 100.01% | 99.98% | 0.0300 | 0.0364 |
| long edges that ship, where they are cut, from where a pixel shows 10 to 20 m | 173 | 0.0303 | 0.0441 | 100.10% | 100.19% | 0.1051 | 0.1192 |

What is off in the third row are lines that are simplified, and shorter for it. The fourth asks
the map itself, in latitude and longitude, without the cube, tiles or steps: 220 random lines of
each kind and 9 more that go where it is difficult. (Natural Earth's own lines were held against
the tiles that ship by a [reviewer](assembler.md#what-the-reviews-found), in 870,000 places.
That is no test here, for the archive is not in this repository.) In the second row the long
edges are left out that are cut, 42% of the pixels of rivers and 44% of those of borders. They
have the last row for themselves.

In every row it is also asked how many pixels

- **show a line though none is within two pixels**: one in 96,000 between 10 m and 300 km up to
  the horizon, one in 218,000 or fewer everywhere else, and a third of a line at most;
- **show less of a line than any of their neighbours should, or more**, by a tenth of it: none
  to one in 540, and one in 280 from afar;
- **show nothing though a line covers 3% of them or more**: none from close by, one in 3600 or
  fewer in most rows, one in 410 from 10 to 20 cm over the ground, one in 230 against the map,
  one in 570 where long edges are cut, and one in 125 from afar, where lines are simplified.

And these, one by one:

- 12 rivers and 10 borders that everybody can look up, and five places without any.
- **A finer screen** shows the same: four of its pixels together what one of an ordinary one
  does. If it is not told so, it shows less than three quarters of it.
- **Nothing jumps**: from 30,000 km down to 3 km over three places, a hundredth closer from
  picture to picture, never more than one pixel in 500 becomes a line, or stops being one.
- **Nothing flashes** when somebody turns by a tenth of a pixel, low over the ground: of 23.9
  million pixels none changes by more than 0.37. (Before, 40 did by more than a half.) What is
  cut off beside the picture does not matter in it: moved by a thousandth of a pixel it is the
  same to 0.006.
- **They have the light of the ground**: with air over them, under a low sun, over the
  graticule, and on every output, a line's pixels are to 1.2 steps of the screen what the
  colours of the ground and of the line give.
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

## What the reviews found

Four reviewers, who were given the code and not what its author thought of it, looked at the
drawing, at Vulkan, at the tests and at the files, and a fifth one at how their findings were
mended. What they found is mended, or is one of the known flaws below:

- **Lines were not where they should be** in views that no test had: from close by (0.40 off,
  for an edge was drawn where it is straight in space, under the ground), near the horizon,
  through lenses of more than 100 degrees, and for the finest lines, which grow along a single
  edge. It is the column "before" in the table above.
- **Lines flashed.** Seen from low over the ground a round end is long and flat, and a pixel far
  beside it was taken for one that is partly in it. Two bounds against that, between the band's
  two sides and between its two ends, had been tried and rejected, because the usual difference
  is the same without them (0.0409 instead of 0.0404). That was the wrong question. They are in
  now.
- **Long edges were cut up to 34 m beside their line.**
- **A line was too wide in some places and too narrow in others** where it is many degrees wide
  as seen, that is through wide lenses, on dense screens and in flat pictures. A pixel asked how
  far away the line is where it is nearest to it in the picture, which is another place than the
  nearest one on the ground. That was 0.11 and 0.15 off in the two tests that there are for it
  now (0.014 to 0.024 and 0.008 today), and pieces of lines were missing. It had been listed as
  a known flaw, with an explanation that was wrong. Now a pixel finds the right place.
- **The reference of the tests left out pixels** in the same views, as it looked for a line only
  in a frame around its middle in the picture. Now it goes by directions from the viewer. And
  one test let more pass than the first drawing was off by. Its limit is tighter now.
- **A file that passes the gate and cannot be drawn**, because it has more corners than there is
  room for, took the land and everything on it with it. Then it was left out alone, but if other
  files came after it these were what does not fit. Now what has the most corners is left out,
  and named.
- **A density that is infinite** drew no line at all. Now it is taken for the largest there may
  be.
- **Programs without land asked for the image of the land** ([there](spirv.md#tests)).
- **A safeguard that no test asked for**: that an edge is cut before the viewer when it has been
  raised to the ground. Now there is one, in which lines are 0.11 and 0.26 off without it. All
  the others of the two shaders were taken out then, one by one. Two are needed: tests fail
  without them, one of which was written for that (lines along the rows of a picture). Three did
  nothing and are gone, and so is a fourth, since nobody divides by that any more. Five are
  among the known flaws. And **one was wrong**: no pixel on the ground was taken for smaller
  than a thousandth of one in the picture, but where a line comes from the horizon that goes
  under somebody's feet it is. That did little harm as long as a pixel asked for the wrong
  place. When it asked for the right one, whoever looked back along a line saw it 0.02 to 0.10
  off, with pieces missing. All tests had looked ahead.
- **From less than half a metre up whole edges were gone**, as they were taken to be behind the
  horizon when the straight way between their corners was, under the ground. That came to light
  when the last one was looked into. Both have a test now, of somebody who looks back along a
  line from two metres up and from 10 to 20 cm.
- **A factor that changed nothing.** What a lens enlarges was in every number that a pixel
  compares with another one, since the width comes from the right place, and so in none of the
  results. It came to light because a planted bug that leaves it out got past a test that had
  always noticed. It is gone. With that and one safeguard less the program for a pixel is an
  eighth shorter.
- **Defects that no test noticed.** One of them planted 115, of which 32 got past all tests.
  Twelve of these change nothing that could be seen, the other twenty do: borders with half of
  their strength on ordinary screens, or none in HDR10, borders under the graticule, a line that
  is dashed because another one is. There are tests for these now, but for five: three of them
  change too little, a few pixels in a picture, one cannot be seen on the driver there is, and
  one fails loudly with the archive it is about, which is not in this repository.
- What they found about the files is [with the assembler](assembler.md#what-the-reviews-found).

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
- **Seen from low over the ground** a line's sharp bend or its end goes on for some pixels:
  between 10 m and 300 km up, with the horizon in the picture, one of 96,000 pixels without a
  line near shows up to a seventh of one, and everywhere else one of 218,000 or fewer, up to a
  third. (With several pixels for one and through a lens of more than 100 degrees it can be
  0.4.)
- **Closer to the ground than 10 cm** lines get less exact: 0.02 to 0.044 off from 5 to 10 cm
  up. The program stays two metres over it, other callers need not.
- **Where a long edge is cut** on the last level the line is up to 25 m beside its place, mostly
  less than a metre. And an edge touches the ground in one place only: elsewhere it is up to a
  fifth of a pixel beside its own (for 720 rows at 45 degrees).
- **A line can be too wide for a lens.** It is drawn as triangles in the picture, and there is
  no place in a picture for what is beside the viewer. A band at the corner of the picture that
  is so wide that it goes past there has parts missing. In a picture of w x h pixels, on a
  screen with d of them for one, through a lens of an angle of f from top to bottom, that can be
  when

      3 d tan²(f / 2) √(1 + (w / h)²) / h

  is more than 1. For 1280 x 720 this is so from 169 degrees on, with three pixels for one from
  162 and with eight from 151; for 2560 x 100 from 97, and for 8192 x 16 from 12. The tests go
  up to 0.9. Beyond that, parts are missing: 23% of the rivers in pictures of 8192 x 16 through
  lenses of 20 to 60 degrees (0.46 off), 9% of the borders around one's feet in those of 2560 x
  100 through 100 to 170 (0.28 off), and 0.3% of all lines in 640 x 360 through 160 to 170 with
  three pixels for one (0.04 off).
- **The sides of an edge** can be beside their place, as its direction in the picture is that at
  its first end, in 32 bits. In 109,000 random views of every shape, up to the limit above, that
  was more than a tenth of a pixel for 90 of 3.2 million edges, and at most 0.7. (With the
  direction from both ends it is 98, and 0.5. Beyond the limit there are edges that are hundreds
  of pixels beside their place, and those are right then.)
- **From space through a wide lens** a band can be more than a hundred kilometres wide, and the
  Earth curves away under it. A band is flat: 1700 km up, through a lens of 159 degrees and with
  three pixels for one, its far side is one or two pixels beside its place.
- **Five safeguards have no test.** What comes of a division by nothing, or of the logarithm of
  less than nothing, GLSL leaves open. So the shaders see to it that there is none: for the
  direction in the picture of a line that goes right to the viewer's eye, for ground that is
  seen exactly from its side, for an edge that is behind the viewer with both of its ends, for a
  pixel that is exactly on an edge, and for one over the horizon. Without them all tests pass,
  for on the driver here such a pixel is hardly ever met, or nothing is drawn in it. What each
  is for is written beside it.
- **That the image for lines takes no memory where a GPU has such** is not tested. The driver
  here has one kind of memory, so nothing would change if the engine asked for the wrong one.
- Lines are simplified by themselves, as the areas are. So a border that is a river, or a river
  that ends at a coast, may be up to 0.7 pixels beside it.
- A `density` of less than 1 is taken for 1, and one of more than 8 for 8: lines do not get
  thinner than on an ordinary screen, and no screen is finer than that. The width of the
  graticule's lines does not follow it.
- `FrameStats` does not say how many pixels lines are drawn to. Only a GPU knows.
- What is said of [files made to be slow](land.md#known-flaws), of pictures with more tiles than
  there is room for and of switching parts on and off holds here, too.
