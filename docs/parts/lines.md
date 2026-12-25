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
are the same on them as on all that is on the ground. [Roads](roads.md) are drawn in the same
way, and have a document of their own: here is only what holds for all lines, and what rivers
and borders cost.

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
then and look the same, and so have dashes and what is between them.

## How it is drawn

1. **Which tiles, and what in them** (`choice.rs`, on the CPU, anew for every frame). They are
   the tiles that [the land](land.md#how-it-is-drawn) has chosen. A tile with lines is drawn if the
   box around them is in the picture, or half of a line's width beside it. Its lines stand in the
   order of their ranks, and its dashes before them in the opposite order. So what can be seen
   of both from there is in one piece, and one draw. Rivers are left out of tiles that are all
   ice, or all lake.

   A dash is 48 steps long in every tile, and a gap 56. A tile of the land has up to 724 pixels
   from side to side, also on a screen that is finer than an ordinary one, on which a line is
   wider. And no such tile is larger than it is far away, which in a picture of few rows, on a
   phone on its side, or through a wide lens is fewer pixels than that. In such tiles dashes
   would be too short for their width, and their round ends would close the gaps. So **dashes
   have tiles of their own** there: these are chosen once more, for dashes alone, and each may
   have 724 pixels of an ordinary screen, however far away it is. All other lines stay in the
   tiles of the land, with their detail. (There is room for 128 tiles with lines of a kind. If
   both together were more, all lines of that kind would be in the larger ones.)
2. **A triangle for every edge** (`line.vert`). There are no vertex and no index buffers: a
   corner is one word with 6 bits for the rank and 13 for each of its two steps, and a line goes
   from every corner to the next, but not to one that begins another. An edge is cut off at the
   horizon, before the viewer and beside the picture. At both ends of what is left the shader
   works out how a pixel's worth of the ground is seen there, along the edge and across it. From
   that follows how far its band is seen to every side, with round ends and soft edges, but no
   farther than the picture, and a triangle that has all of that inside: one side along the edge,
   the other two at the angle that makes it small. Which way the edge goes says the plane through
   it and the viewer, which is the same for all of it. From where, says the end that is closer to
   the middle of the picture, for the other one may be a million pixels away. A GPU rounds the
   corners of a triangle, so the shader does it first, and gives each of them the numbers that
   belong to where it is then.
3. **How much of a pixel** (`line.frag`). How far the ground that a pixel shows is beside the
   edge, and before or behind its ends, is linear in the picture if it is taken as a part of how
   far ahead of the viewer that ground is. So is the distance from which on the line is seen.
   These four numbers go from the corners of the triangle to the pixel. They say **which place
   of the edge is the nearest** to that ground, and how far away that place is. From this
   follows how wide the band is there, and from all of that, and how it changes from one pixel
   to the next, the share of its square that the band covers: what is between two lines at right
   angles to the way to the nearest place of the edge, but no more than between the band's two
   sides, and no more than between its two ends. That is exact for a straight band, and close to
   it at its ends. (Far out in a picture a band gets wider from one pixel to the next, so each
   of its two sides has an angle of its own.) **Where the line goes on** beyond an end the band
   does as well: the vertex shader follows the line's next corners, up to two, as far as a
   pixel reaches along it. Else a pixel in which one short edge follows another would show the
   most that one of them covers, which is less than the line does. (That is farther than one would
   think: seen from low, and not straight ahead, a row of the picture goes a long way along a line
   before it has crossed it.)
4. **Of all edges the most.** The shares go into an image of their own with two bytes for a pixel,
   one for rivers and one for borders (and two more if the land has roads), and what remains is
   the largest that any edge has written (`VK_BLEND_OP_MAX`). So the edges of a line may overlap
   where it bends, in any order, and no bend is seen.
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
be so long that its middle is a quarter of a pixel under the ground, and raised like that one of its
ends would be up to half a pixel over it. But the farther away somebody is, the less they see of
where it touches the ground. **From afar an edge is as far over the ground at both ends as it is
under it in the middle**, by half of its depth. Between these two ways it goes by how far away it is,
in lengths of what is seen of it (`afar` in the shader). What is left is a [flaw](#known-flaws).

**Its ends are as far along it as the corners are seen.** Over the ground an end is seen farther away
than the corner under it, as a rule by 0.04 of a pixel for the longest edges there are, and in one of a
hundred by more than 0.3. That is enough: where a fine tile ends and a coarse one begins, a line that goes
away from the viewer had a gap. A pixel whose middle was in it belonged to neither edge, and showed 0.58 of
a line that covers all of it. So from afar an edge ends where the line across its end, on the ground,
goes through the corner as it is seen. There the next one begins, however much that is raised. (A line
that goes across the view ends beside its corner all the same: that is [a flaw](#known-flaws).)
(Moved like this an end can come to lie behind the viewer. So what is behind them is cut off after that,
not before. In the other order somebody with a river 280 m to their side and a lens of 169 degrees saw
nothing of it: it was cut 28 cm before the plane of their eyes, and that end went 16 cm behind it.)
The **next corners** are not moved, so they are counted from where the end was before. When they were
counted from the moved one, those of a short edge after a long one lay behind that, and the line was taken
to be over. Of 9,023 pixels of rivers around 1,217 such places, seen along the line and one to five degrees
over the ground, 306 were off by more than 0.2, up to 0.45: half of a line was missing in them. Now three
are, by 0.23 at most. (Worked out by a program that does what the two shaders do, for edges as long as there
are any and edges of two steps by turns.)

**Where it touches the ground** is not told from its two ends. 32 bits say to a fifth of a
millimetre where they are if that is five kilometres away, and for somebody who looks from 10 cm up
a pixel may show half as much. So it is worked out from the steps of the cube, counted from the
place under the viewer. To a 4096th of the way from corner to corner they are exact in 32 bits, and
then the place is as exact as it is near. All that is far away on such an edge may be off by as much
as before, which nobody sees from there.

**A line beside the picture** can have a part of its band in it. So an edge is cut off only where
nothing of that would be left. The ground that a band covers is seen within an angle of its line
whose sine is e: 1.5 d times what a pixel in the middle of the picture shows of something a metre
away. Through an ordinary lens such a line is outside by hardly more than half of its width. But
a picture is flat: what is far to the side is far out in it, and what is beside the viewer is
nowhere. With t for the tangent of the angle from the middle of the picture to a corner, a line may
be 1 / r times as far out as the side of the picture is, where r = 1 - e² (1 + t²). In ordinary
pictures r is 1 (0.999997 for 1080 x 2400, 45 degrees and three pixels for one), and through the
widest lenses that can show a line whole ([a flaw](#known-flaws) says which) a tenth or less. The
shader cuts edges off so much farther out, and as much closer before the viewer.

**Where a longer edge is cut** the new corner is on a whole step, 49 m from the next one, and
the nearest step is up to 34 m beside the line. But of those a few steps before and behind one
is nearly on it. `lines.rs` looks at 17 of them and takes the best: half of all cuts are a metre
beside their line or less, nine in ten less than 5 m, and none more than 25 m.

## Budget (asserted by tests)

| per frame | with lines in the picture | with land, but no lines |
|-----------|------|------|
| passes | 1, in three parts | 1, in two |
| draws | one more for each tile with rivers, and for each with borders, those for dashes alone among them (at most 128 each) | see [land](land.md) |
| pipeline binds | one more | |
| push constants | 104 bytes more, and 20 for each of those tiles | |
| uploads, heap allocations, new Vulkan objects | 0 | 0 |

In motion, and on a phone at rest, too, a picture has the third part whenever lines are on:
[one program for a whole flight](gpu.md#one-program-for-a-whole-flight). Where no line is in sight that is
one draw, one program and 124 bytes of push constants more, as for a tile with a single edge. That covers no
pixel: it is from the last corner of all to the word behind it.

Lines can be in sight without any area, but hardly ever are: in 10 of 14,071 random pictures with
lines at 1280 x 720, and in 1 of 11,644 at 1080 x 2400. Then what paints the land runs all the same,
one draw and one program, and has nothing to paint. If nothing were drawn in the part of the pass
that makes the mask, the globe might take anything for land: on Adreno a pass in which nothing is
drawn does not hand on its samples (`vulkan_add_work_to_empty_resolve_pass` in [the list of what Dawn
goes round in drivers](https://raw.githubusercontent.com/google/dawn/main/src/dawn/native/Toggles.cpp)).
Whether that is so for one part of a pass, too, is not known. The part for lines hands on nothing but an
image that was cleared, and has its edge all the same, for the same reason. One that covers nothing is
enough by what Dawn does: it [asks how many samples were
drawn](https://dawn.googlesource.com/dawn/+/a76b32ec053451a479ba6989ba1d020a302580a4%5E%21), of nothing at
all, and any draw counts as work there.

| only while the engine has a land with lines | |
|---|---|
| corners | 3,554,760 bytes: rivers 2,641,860, borders 912,896, and a last word |
| the image for lines | 2 bytes for each pixel: 1.8 MB at 1280 x 720, 5.2 MB at 1080 x 2400. As with the mask, in memory that takes no place until it is used, if the GPU has such |
| Vulkan objects | 9 more, and one allocation: the image and its view, the second pass, its framebuffer (one for each image of a window) and its programs, and the one for lines |
| the lists, for the CPU | 801 KB for all parts, 336 KB without lines (they have room for 1,131 and for 490) |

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

These are times of the program as it was published at first. That an edge is followed as far as it
reaches in from beside the picture came later. In CPU time of all threads together the first six
pictures at 1280 x 720 take 784 ms with it and took 755 before (the least of three rounds each). The
machine had other work to do then, and the same frame took up to 44% longer in one round than in
another: so it is not much, and more than that cannot be said.

**Choosing tiles**, 4000 random views from 2 m to 50,000 km through lenses of 20 to 100 degrees, on
one core of an Apple M1 Pro, all that there is of land, lakes, ice, rivers and borders. "Looked at"
is how many tiles are, before those are found that are drawn, and "for dashes" how many of them once
more, for tiles of their own. (These three were counted earlier, with other views of the same kind. For
the times it is the least of five for each view.)

| picture | pixels for one | half of the views | 99% | longest | 99%, without lines | looked at, on average | for dashes | most | tiles of lines, on average | most |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1280 x 720 | 1 | 4.4 µs | 18.8 µs | 27.9 µs | 12.3 µs | 66 | 17 | 198 | 3.3 | 63 |
| 1080 x 2400 | 1 | 3.2 µs | 18.4 µs | 32.2 µs | 15.4 µs | 52 | 0 | 194 | 2.7 | 66 |
| 2560 x 1440 | 1 | 3.7 µs | 23.3 µs | 36.4 µs | 17.9 µs | 57 | 4 | 218 | 3.9 | 92 |
| 3840 x 2160 | 1 | 3.5 µs | 36.6 µs | 59.3 µs | 29.3 µs | 60 | 0 | 310 | 5.2 | 125 |
| 1080 x 2400 | 2.6 | 5.0 µs | 21.2 µs | 37.0 µs | 14.9 µs | 81 | 30 | 262 | 2.7 | 66 |
| 1080 x 2400 | 3 | 5.4 µs | 23.2 µs | 43.7 µs | 14.9 µs | 81 | 29 | 258 | 2.6 | 62 |
| 1440 x 3200 | 4 | 5.0 µs | 27.3 µs | 48.8 µs | 19.8 µs | 85 | 29 | 290 | 3.0 | 80 |
| 2560 x 1440 | 2 | 5.2 µs | 26.4 µs | 39.6 µs | 18.1 µs | 83 | 29 | 298 | 3.9 | 87 |
| 3840 x 2160 | 2 | 5.2 µs | 39.5 µs | 65.4 µs | 29.0 µs | 91 | 31 | 402 | 5.2 | 124 |
| 2160 x 4800 | 8 | 5.2 µs | 40.9 µs | 74.8 µs | 29.6 µs | 90 | 28 | 366 | 3.5 | 98 |

So tiles of their own for dashes take 30 more to look at, and 1 or 2 µs. There was room for both in
every one of these views.

**At the start**, once: 7 ms more for the gate to read the two files, 18 ms more to make their
corners (8 of them to look for good places to cut long edges), and 20 ms more until the engine
has all of it. Together it is 158 ms now, 112 without lines. The first frame with lines in it
has a program compiled for the globe and one for the lines: with everything in sight at once it
comes 349 ms later than others on this driver, without lines 131. (It was 250 until an edge was
followed as far as it reaches in from beside the picture. The program for a corner takes this
driver so much longer to compile since.)

**The program** would have grown by 50 KB (in steps of 16, as its file does on a Mac). As much
was taken off again when [its shaders were packed](spirv.md#packed). Tiles of their own for dashes
and lines at the corners of wide pictures came later, and are 4 KB together.

## Room for 64 numbers

A GPU keeps the numbers that a program works with in registers. ARM's Mali has 64 for a corner, of
32 bits each. What does not fit is written to memory and read again. The program as it was at first
had up to 81 numbers at a time, 22 of them in arrays that it read by a changing index. Mesa's
compilers for these GPUs say what that means: on a Mali-G52 359 cycles for a corner to write and to
read, and 37 for all it works out; on a G610 365 and 8.

Now it has 50 (and 820 instructions for single numbers instead of 953; a corner that looks at one
more corner of its line at both ends runs through 960 of them, and it was 1,223). They are counted
in the program that the engine carries, each from where it is made to where it is needed for the last
time. None goes to memory any more: by the same compilers a corner takes 30 cycles on the G52 and 8 on
the G610 to say where it is, and 32 and 9 more to say the rest, which is only asked of those that are
seen. Adreno's had room for all of them before, and there the program has become a seventh to a fifth
shorter and takes 12 registers instead of 24 or 32 ([the whole table](../PHONES.md#what-compilers-say)).
(To raise an edge for somebody far away came later: 862 instructions for single numbers instead of
820, and still 50 numbers at a time. That makes it 32 cycles and 33 more on the G52, 8.5 and 9 on the
G610, and 13 or 16 registers on Adreno's. One of the 862 is younger than what these compilers said.)
What made the difference:

- **An edge is a part of one line.** Where that is nearest to the viewer, which way it goes, and the
  plane through it and the viewer are worked out once. An end is then no more than a distance along
  it. Before, each of them had all of this for itself: its place, its direction, its side.
- **No arrays.** If a program picks from an array by a changing index a compiler has to keep all of
  it, from the first time to the last.
- **What comes late is worked out late.** The next corners of a line are looked at in a loop, and
  whatever else is known stays in its register meanwhile. So that comes before anything is worked
  out about the picture.
- **Everything is a part of how far ahead it is**, in the picture's own measure from the beginning.

It has no way out before its end, only ifs around the rest. That is not for the registers: with a way
out before the loop [Mesa's compiler for Mali goes down](../PHONES.md#what-compilers-say).

It is the same picture. Of 900 of all kinds, 640 x 480, 2,560 x 100 and 8,192 x 16 pixels large, 393 are
the same to the bit as before. In the others 14,606 of 208 million pixels are not, 560 of them by more
than a hundredth, and none by more than 0.12. Rays say that 720 such pictures are as right as they were:
rivers are 0.0219 apart and borders 0.0096, with the one program and with the other. (For somebody
[close to the ground](#how-it-is-judged) it is a better picture.)

On the way there was a form with 45 numbers. It took both ends of the line in space as they are when
they are rounded, and in some pictures that look along a line from 10 cm to 10 m up it was up to 0.03
farther off. That is why the place where an edge touches the ground is taken from the steps now.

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

(None of it is in the repository. The numbers are from the pictures of the tests, or from others
like them, with the code changed for it.)

- **Two triangles for each edge, as one strip per instance**: 283 ms instead of 88 for one
  picture. This driver takes its time for every instance.
- **An edge that adds what its neighbour covers of a pixel**, worked out along four rows through
  it, instead of the most of both: 0.029 and 0.034 where it is 0.026 and 0.028 now (the first
  row of the table below), for 1.2 KB more. With an answer for chains of short edges, too, 0.037
  and 0.041.
- **Following a line for 4 or for 8 corners** beyond an edge's end, instead of 2: no difference
  in any test. For one only: a pixel changes by more than a half when somebody turns their head
  by a tenth of one (0.53, where it is 0.37 now).
- **How much a lens enlarges the band worked out once**, where the edge is nearest, instead of
  at both of its ends: in pictures 500 times as wide as high a wedge of a line was missing.
- **A width that goes by how far away the ground is that a pixel shows**, instead of the place
  of the line that is nearest to it: 0.104 and 0.064 for wide lines through wide lenses, where
  it is 0.013 and 0.023 now.
- **Soft edges at the ends of a band that know, too, how the width changes** from one pixel to
  the next, as those at its sides do: nothing better anywhere.
- **Triangles that go on beyond the picture.** There is no end to a band in which somebody
  stands, so there has to be a bound. With a fixed length, or with one that reaches across the
  picture from wherever an edge ends, a triangle may be twenty and more times as large as the
  picture. A GPU works out the numbers for a pixel from those at its corners in 32 bits, and in
  some sets of pictures 79,000 to 154,000 pixels had a line where none is.
- **The direction of an edge from its first end**, or from both, instead of the one that is closer
  to the picture: no worse as long as no lens is too wide for its lines (see the known flaws).
  Beyond that 384 of 18.8 million pixels had a line where none is, and those with one were 0.087
  and 0.075 off, where it is none and 0.009 and 0.028 now. (Since then the direction is that of
  the plane through the edge and the viewer. Where it lies is still counted from that end.)
- **The product of how far a pixel is inside along the edge and across it**: 0.064.
- **All lines in tiles as large as their dashes need**, on a finer screen: half as many draws,
  but no line has more detail there than on an ordinary screen. With two, three and four pixels
  for one rivers are 0.15, 0.17 and 0.18 off from what the last level has, and borders 0.12,
  0.14 and 0.16. In the tiles of the land it is 0.07, 0.06 and 0.06, and 0.06, 0.04 and 0.03. Of
  their pixels 1.4 to 4.4% are off by more than a half, and 0.03 to 0.2% now. **The land in such
  tiles, too** would halve the time to choose them, and make coasts as coarse.
- **Dashes that a shader cuts** out of a whole line, by how far along it a pixel is. (Thought
  through, not built.) The lines that are dashed would have fewer corners, 2,990 instead of
  4,198 for rivers and 7,580 instead of 14,591 for borders, but each would have to say as well
  how far along its line it is, and with a word for that it is more than now. Every pixel of
  every line would have to ask. And either dashes keep their length in the picture, then they
  slide along the line when somebody comes closer, or they change at once, as they do now.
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
[below](#what-the-reviews-found)), in the two rows about lenses that are too wide and lines beside the
picture, as it was published at first, in the one about the longest edges, before they were raised
for somebody far away in a way of their own, and in the one about long and short ones, as long as the
next corners were counted from an end that had been moved:

| | pictures | off by | | covered | | before | |
|---|---:|---:|---:|---:|---:|---:|---:|
| made-up lines that are the same on every level, from 1 km to 30,000 km, on ordinary screens and on finer ones | 300 | 0.0254 | 0.0262 | 99.91% | 99.88% | 0.0284 | 0.0290 |
| those that ship, from 300 m to 60 km, as the last level has them, dashes and all | 131 | 0.0165 | 0.0157 | 100.10% | 100.12% | 0.0225 | 0.0191 |
| from 100 km to 30,000 km, where coarser tiles are drawn, against the last level | 120 | 0.0641 | 0.0754 | 99.56% | 98.11% | 0.0652 | 0.0765 |
| the longest edges there are on every level, from 100 km to 20,000 km | 120 | 0.0163 | 0.0209 | 100.02% | 100.03% | 0.0289 | 0.0369 |
| long edges and edges of two steps by turns, along the line and one to five degrees over the ground, from 200 to 3,200 km | 80 | 0.0109 | 0.0141 | 100.03% | 100.04% | 0.0180 | 0.0179 |
| lines of a map that nobody has drawn, through the assembler, against the map | 160 | 0.0556 | 0.0608 | 99.53% | 99.55% | 0.0571 | 0.0626 |
| from close by, 1.6 m to 1 km | 200 | 0.0150 | 0.0173 | 99.98% | 99.92% | 0.4000 | 0.3527 |
| standing on a line, looking along it through a lens of 100 to 170 degrees | 60 | 0.0060 | 0.0071 | 100.00% | 100.00% | 0.1192 | 0.0115 |
| and in any direction, in pictures of 640 x 480 and 2560 x 100 | 160 | 0.0080 | 0.0073 | 100.01% | 100.00% | 0.5139 | 0.5413 |
| standing on a line, 1.6 to 2.5 m up, looking back to where it comes from, up to the horizon | 40 | 0.0054 | 0.0065 | 100.01% | 100.00% | 0.0092 | 0.0097 |
| the same on a screen with three pixels for one | 40 | 0.0035 | 0.0043 | 100.00% | 100.00% | 0.0072 | 0.0077 |
| through a lens of 120 to 165 degrees | 40 | 0.0047 | 0.0051 | 100.01% | 100.01% | 0.0202 | 0.0088 |
| and from 10 to 20 cm up (before: the first 40 of them) | 160 | 0.0193 | 0.0299 | 100.08% | 100.11% | 0.4066 | 0.3688 |
| from 2 to 20 cm up, looking along a line both ways, 640 x 360 (before: four other such sets) | 80 | 0.0049 | 0.0055 | 100.04% | 99.99% | 0.0340 to 0.0522 | 0.0425 to 0.0752 |
| from 10 m to 300 km, up to the horizon | 200 | 0.0255 | 0.0278 | 99.81% | 99.57% | 0.1514 | 0.0900 |
| through a lens of 100 to 170 degrees, 1280 x 960 | 30 | 0.0215 | 0.0250 | 100.03% | 99.99% | 0.2472 | 0.1509 |
| through one of 100 to 140 degrees, 640 x 480 | 40 | 0.0231 | 0.0283 | 99.98% | 100.08% | 0.0543 | 0.1165 |
| in a picture of 2560 x 100 | 40 | 0.0286 | 0.0258 | 99.82% | 99.90% | 0.0566 | 0.0499 |
| in one of 8192 x 16, which shows 149 to 176 degrees | 150 | 0.0273 | 0.0246 | 99.84% | 99.82% | 0.2381 | 0.1684 |
| and through lenses of 20 to 60 degrees, too wide to show all of every line | 150 | 0.0087 | 0.0275 | 100.01% | 99.68% | 0.0126 | 0.0285 |
| on screens with 1 to 8 pixels for one | 120 | 0.0132 | 0.0262 | 100.01% | 99.93% | 0.0373 | 0.0360 |
| the same through the widest lenses that show them whole, in pictures of five shapes | 200 | 0.0133 | 0.0231 | 99.98% | 100.07% | 0.1526 | 0.0792 |
| and sharp bends from right above, 320 x 240 | 80 | 0.0090 | 0.0078 | 100.02% | 100.00% | 0.1665 | 0.1641 |
| lines beside the picture that reach into it, in pictures of four shapes, through ordinary lenses and the widest, with 1 to 8 pixels for one (the worst of twelve sets) | 432 | 0.0026 | 0.0032 | 100.00% | 100.00% | 0.3166 | 0.0157 |
| exactly level or upright in the picture, from 2 m to 10,000 km | 120 | 0.0038 | 0.0053 | 100.00% | 99.99% | 0.0100 | 0.0106 |
| the finest lines there can be, from where they begin | 200 | 0.0152 | 0.0135 | 99.98% | 99.99% | 0.0431 | 0.0708 |
| along lines in pieces of 3 and of 12 steps | 80 | 0.0045 | 0.0061 | 100.01% | 100.01% | 0.0300 | 0.0364 |
| long edges that ship, where they are cut, from where a pixel shows 10 to 20 m | 173 | 0.0298 | 0.0435 | 100.10% | 100.17% | 0.1051 | 0.1192 |

All rows together are 3,706 pictures. The rows from "from close by" on were measured before an edge
was raised for somebody far away, and but for that from 2 to 20 cm before the program for corners was
[written anew](#room-for-64-numbers). Neither changes much in such pictures. The six before them are
measured with the program as it is. All that ship were seen as they were before [every tile was made of
what touches it](assembler.md#a-tile-by-itself): 143 of 12,864 tiles have another corner since then.

What is off in the third row are lines that are simplified, and shorter for it. The sixth asks
the map itself, in latitude and longitude, without the cube, tiles or steps: 220 random lines of
each kind and 9 more that go where it is difficult. (Natural Earth's own lines were held against
the tiles that ship by a [reviewer](assembler.md#what-the-reviews-found), in 870,000 places.
That is no test here, for the archive is not in this repository.) In the second row the long
edges are left out that are cut, 42% of the pixels of rivers and 44% of those of borders. They
have the last row for themselves.

In every row it is also asked how many pixels

- **show a line though none is within two pixels**: one in 96,000 between 10 m and 300 km up to
  the horizon, one in 235,000 or fewer everywhere else, and a third of a line at most;
- **show less of a line than any of their neighbours should, or more**, by a tenth of it: none
  to one in 550, and one in 330 from afar;
- **show nothing though a line covers 3% of them or more**: one in 3600 or fewer in most rows, one
  in 320 from 10 to 20 cm over the ground, one in 250 against the map, one in 540 where long edges
  are cut, and one in 140 from afar, where lines are simplified.

And these, one by one:

- 12 rivers and 10 borders that everybody can look up, and five places without any.
- **A finer screen** shows the same: four of its pixels together what one of an ordinary one
  does. If it is not told so, it shows less than three quarters of it.
- **Dashes look the same on it** (`lines_dashed.rs`): from 48 places over the dashed borders and
  dry rivers that ship, 60 to 8,000 km up, with one to four pixels for one and 360 x 800 to 1440
  x 3200 of them. Of the 1,236 gaps between two dashes each is empty in its middle: at most 0.04
  of that pixel is covered on an ordinary screen, and 0.0005 on finer ones. All 1,113 dashes are
  there. Two by two, three by three or four by four pixels together are 0.020 to 0.025 off from
  the one of an ordinary screen, and 98.2 to 98.9% are covered of what is there. (Before,
  dashes grew together from two pixels for one on: 0.26 to 0.34 off, and up to 123% covered.)
- **They are as long in every picture**: upright, on its side, through a lens of 90 degrees and
  looking aslant, with one and with three pixels for one, 32 of each. How long 10,088 dashes are
  is measured on the ground, and not asked of the engine. Half of them have 4.1 to 5.4 pixels of
  an ordinary screen or more, by the kind of picture, and one in a hundred has less than 2.3 to
  3.3. Of 8,403 gaps 640 have less than two pixels between the round ends, more than half of them
  where one looks aslant, and of those that the picture shows with two or more none is covered by
  more than 0.21 in its middle. (Before, half of the dashes on a phone on its side had 3.3
  pixels or less, and in more than one gap of three there were less than two.)
- **Nothing appears at once**: from 30,000 km down to 3 km over three places, a hundredth closer
  from picture to picture, never more than one pixel in 500 becomes a line, or stops being one.
- **Nothing jumps but dashes.** On the way down to six places, those where most changes of 16 that
  were looked at, there are pictures right above and right below every height at which a frame says
  something else about lines. In these every pixel counts for itself. Where a line begins, or a tile
  comes into the picture or leaves it, none changes by more than 0.008. Where tiles are replaced by
  their quarters whole lines move by about a pixel: at 105 such heights up to 3% of what they cover
  was farther than a pixel from any line before, or is so after, and up to 0.51 of any single pixel.
  What dashes do there is [a flaw](#known-flaws).
- **A straight line stays where it is.** It is the same on every level, so nothing but how far its edges
  are beside their place is seen when tiles are replaced: 100 times on the way down to eight places,
  from 20,000 km to 20, aslant. No pixel changes by more than 0.24. (It was 0.70 before an edge was
  raised for somebody far away in a way of its own.)
- **Nothing flashes** when somebody turns by a tenth of a pixel, low over the ground: of 23.9
  million pixels none changes by more than 0.37. (Before, 40 did by more than a half.) Over the
  dashed lines that ship, from up to 100 km, 9 of 49 million do by more than 0.4, one of them by
  0.67. What is cut off beside the picture does not matter in it: moved by a thousandth of a pixel
  it is the same to 0.006, and over those dashes but for one pixel to 0.02. Where nothing of a line
  is there are [pixels that come and go](#known-flaws). So one that changes by 0.012 or more is shown
  to the judge, and if any of a line is in it the test fails.
- **Where a line covers all of a pixel, all of it is seen**, also where a long edge ends and one of two
  steps begins: in the pictures along such lines none of 10,989 pixels lacks more than 0.024 of it. (0.40
  when the next corners were counted from an end that had been moved.) **Where all of a line is seen it is
  there**, also where one turns right after such a short edge: seen from low and 1,000 to 3,200 km away, 7 of
  3,551 pixels that show all of a river have less than 0.9 of it. (140 of 3,739, if an edge looks at one more
  corner only.)
- **They have the light of the ground**: with air over them, under a low sun, over the
  graticule, and on every output, a line's pixels are to 1.2 steps of the screen what the
  colours of the ground and of the line give.
- Rivers are under the ice and borders over everything, and nothing changes but the ground that
  they cover.
- **The judge itself** says the same of a line whether it has corners on its way or none, from 2 m to
  1,000 km over a pole.

In the crate itself: every line that shows is drawn. In 6000 views 47,749 lines were seen in
tiles, 168,757 left out and 41,902 drawn for nothing. In 6000 more, on ordinary and on finer
screens, every dash that shows is drawn once, in a tile as large as it needs, and nothing out of
other tiles, and where a tile does for all lines it is one draw. In 4000 a finer screen draws the
dashes of an ordinary one, and in 4000 pictures of 200 to 2000 rows, through lenses of 20 to 120
degrees, 48 steps are as long as a dash has to be. And in `lines_life.rs`:
every Vulkan call that makes, moves or removes the land with its lines fails once, offscreen and
in a window; the commands of a frame are compared one by one with every argument; what is off is
not there and decides nothing.

`tests/mutants/line_*.mutant`, `land_lines_*`, `land_dashes_*`, and those of the geometry, the
gate, the assembler, the GPU crate, the engine and the program with `line`, `dash`, `stroke`,
`river` or `border` in their names: what must be noticed.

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
  now (0.013 to 0.023 and 0.009 today), and pieces of lines were missing. It had been listed as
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

Two more looked at it when it had been published: one at the drawing, and one at how the first
finding of that had been mended. All of it is mended, or is a known flaw now:

| what happened | now |
|---|---|
| With two and more pixels for one the round ends of dashes closed the gaps between them. A border on which countries do not agree looked like one on which they do. | dashes have tiles of their own, and gaps are as open on every screen |
| On a phone on its side, in any other picture of few rows and through a wide lens gaps nearly closed all the same: no tile was larger than it is far away. | a tile for dashes may be, and a test measures how long they are |
| Lines beside a corner of the picture were missing from half of what this document gave as the limit on. | none is up to 0.95 of it, in 432 pictures of such lines |
| That nothing jumps was asked in three places, and by adding up whole pictures, where what goes here and comes there is nothing. | every pixel counts, at every height at which tiles change, and what dashes do there is a flaw |
| Eight planted defects got past all tests. | Four are noticed. One is no defect, but how it is now: the next row. Three change nothing that anybody could see: what is done when there are exactly 128 tiles, tiles that are looked through once more, and rivers left out of a tile that is all lake, which is all land, too |
| An edge looked at four more corners of its line. Two do the same. | two |
| Dry rivers were drawn under ice and in lakes where dashes have tiles of their own. (None that ships is there.) | left out |
| Numbers of corners that a pattern in a shader would need were wrong by two times, and so was the reason not to take it. | [another reason](#tried-and-rejected) |
| This document said of all levels what is so on the last one, and of all lines what is so in the pictures of the tests. | [what is so](#known-flaws) |
| What the second choice of tiles costs was not said. | [measured](#measured) |

What was written for the third one had to be mended, too. A pixel took both sides of a band for
parallel, and did not know how far it reaches along a line: lines beside the picture were up to
0.03 off, and one pixel in 60,000 showed a line where none is. And through lenses that are too
wide for their lines one pixel in 140 showed one, until triangles ended with the picture. No test
had asked beyond that limit. Now one does.

Then **a second driver** drew it, Mesa's for the CPU, which has nothing in common with SwiftShader
but the specification. Five tests failed with it. Its lines are the same: in the pictures of these
tests as many pixels are beside their line, and by as much, but for what 32 bits round (the last
of these). What failed was

- **the land.** It ended some pixels before the picture did ([why, and what is done about
  it](land.md#how-it-is-drawn)). Where land is missing there is sea, and that has the colour of a
  river.
- **what a colour was taken for.** Light becomes a number of 16 bits. SwiftShader rounds it, and
  Mesa's driver leaves out what does not fit. In all pictures of a test the ground was in the same
  light, so everything that a border covers was off by the same: it seemed 0.08% narrower here,
  and 0.05% wider there. Now each picture has an exposure of its own.
- **what was taken for a line.** What jumps is a part of what lines cover. That had been added up
  from all pixels, also where there is no line but only what light is rounded by. In the picture
  with the fewest lines it was a quarter more than they cover here, and as much less there. Now
  only pixels count that show 0.004 of a line or more.
- **what was allowed from 10 to 20 cm over the ground.** So close to it 32 bits were hardly enough,
  and what rounds elsewhere is off elsewhere: rivers by 0.0312 in the 40 pictures in which they were
  by 0.0243 here. 0.03 was allowed, for no better reason than what these pictures had shown. Now there
  are 160, and the limit held for any others, too. (Later an edge got its place [from the
  steps](#how-it-is-drawn), and lines are as right from down there as from anywhere else.)

And one looked at edges that are raised for somebody far away in a way of their own, and at
[roads](roads.md). The geometry held in 9.5 million edges, but for the first of these:

| what happened | now |
|---|---|
| Where a long edge meets a very short one a pixel that is far longer on the ground showed half of a line that covers all of it. | the next corners are counted from the corner, and a test looks along such lines |
| No test asked whether roads go over ice, over water and over the graticule. | the one about what is over what does, and three planted bugs say so |
| Three planted defects of roads got past the tests of `atlas_land`: left out in tiles that are all lake; of other levels than the land; in a tile and in none of its quarters. | noticed |
| The judge of the tests knew nothing of a line from corner to corner of the face around a pole, for somebody up to 4.9 km over that. No picture of a test had been judged by that. | it does, and has a test of its own |
| This document said that the ends of an edge are where its corners are seen. That is so for a line that goes away from the viewer. | [two flaws](#known-flaws) |
| A file of lines does not say what it holds. | [a flaw](roads.md#known-flaws) |

## Known flaws

- **What it costs on a GPU is not known.** Two phones have run the program, in an older
  version, and their logs do not tell the parts apart ([phones](../PHONES.md#what-the-first-phone-said)).
  What is said about costs is from a driver that runs on the CPU.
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
- **Dashes jump where the level changes**: they are 48 steps long, which is another length on the
  ground on each level. When somebody comes closer they are drawn anew all at once, twice as many.
  Then up to 63% of what they cover is farther than a pixel from where dashes were before, or will
  be, and 81% in a picture that has only a few. In one of 300 x 300 pixels that is less than 1% of all
  it shows. One level could fade into the next. That would take two draws for one, and has not been
  tried.
- Near the horizon dashes are smaller than a pixel. Then they become a line without gaps, thinner
  than others, and fainter where one looks along it.
- **Where dashes have tiles of their own a line changes its detail where they begin**: they are
  in a coarser tile there than what is drawn as a whole. So the two ends may be beside each
  other, by as much of the picture as a line is simplified on an ordinary screen, up to 0.7 of
  its pixels.
- **Round ends**: a line that really ends, and every dash, is drawn half its width too long.
- Of two lines that nearly touch, or cross, a pixel shows the one that covers more of it, and
  not both together. Where many small edges come together near the horizon, single pixels are
  off by up to 0.9.
- **Seen from low over the ground** a line's sharp bend or its end goes on for some pixels:
  between 10 m and 300 km up, with the horizon in the picture, one of 96,000 pixels without a
  line near shows up to a seventh of one, and everywhere else one of 235,000 or fewer, up to a
  third. That is so for the lines of the tests. Over those that ship it is one of 100,000 there, up
  to a third, and one of 27,000 over dashed ones, which end every few pixels, up to a quarter.
  Such a pixel may **come and go** when the viewer moves by a thousandth of a pixel. The triangle that is drawn
  for the edge ends there, and its corners are rounded to a sixteenth of a pixel. Where one of them lies just
  between two such places the triangle's side moves a little, and the middle of the pixel is in it or not. In
  2,720 pairs of pictures over rivers and borders of the world, moved by up to 0.006 of a pixel, three pixels did
  so, by 0.055, 0.063 and 0.102.
- **Across the view an end is beside its corner.** A raised edge is seen a little beside the line between its
  corners, and to move an end along it does not change that. Through a lens of 45 degrees an end is up to 0.28 of
  a pixel from its corner where the band looks at least half a pixel thick, and up to 1.9 on screens with up to 8
  pixels for one. (It was up to 0.45 on both before edges were raised for somebody far away in a way of their
  own.) What one sees of that is a small step and no gap, for the edge itself is beside its place by 0.14 at most.
- **Through a long lens thin lines are farther beside their place than they were**: through one of 5 degrees by up
  to 0.67 of a pixel where the band looks more than a fifth of a pixel thick, instead of 0.52. Where it looks more
  than half a pixel thick it is better, 0.19 instead of 0.51. (These numbers and those of the flaw above are the
  worst of millions of edges, worked out by a program that does what `line.vert` does.)
- **Closer to the ground than two centimetres** lines get less exact, for 32 bits say to some
  thousandths of a millimetre where the viewer is. Looking along a line they are 0.010 apart from 5 to
  10 mm up, and 0.048 from 1 to 2 mm up, where up to 0.3 of a line is missing in a pixel (40 pictures
  each; from two centimetres on it is 0.006, and nothing is missing). The program stays two metres over
  the ground, other callers need not.
- **Where a long edge is cut** on the last level the line is up to 25 m beside its place: half of
  the 135,401 cuts are less than a metre off, and one in ten more than 4.2 m. For somebody who stands
  over it that is far: in some pictures of rivers and borders that ship, from 1.7 to 3.2 m up, they are
  0.7 to 1.0 apart from the map. (In the two of them that were looked at a single line is some metres
  beside its place, and turned a little.)
- **An edge is straight**, and the ground is not. So it is beside its place but for one spot or two:
  on the last level, for 720 rows at 45 degrees, by up to 0.15 of a pixel in the middle of the
  picture, and on the others by up to 0.12 where it is as long as there are any. In the corners of a
  picture of 1280 x 720 this lens enlarges that by 1.7 times. (Until an edge was raised for somebody
  far away in a way of its own it was up to 0.46 there, and more than a fifth of a pixel for one in
  four that are so long.)
- **A line can be too wide for a lens.** It is drawn as triangles in the picture, and there is
  no place in a picture for what is beside the viewer. A band at the corner of the picture that
  is so wide that it goes past there has parts missing. In a picture of w x h pixels, on a
  screen with d of them for one, through a lens of an angle of f from top to bottom, that can be
  when

      3 d tan²(f / 2) √(1 + (w / h)²) / h

  is more than 1. For 1280 x 720 this is so from 169 degrees on, with three pixels for one from
  162 and with eight from 151; for 2560 x 100 from 97, and for 8192 x 16 from 12. The tests go
  up to 0.95 of it. Beyond that, what is missing are lines that pass beside the viewer or behind
  them: around one's feet, in pictures of 2560 x 100 through lenses of 100 to 170 degrees, 27% of
  what rivers should cover and 4% of what borders should (0.51 and 0.19 off), and in 640 x 360
  through 160 to 170 degrees, with three pixels for one, 0.9% and 0.2% (0.09 and 0.04 off). Lines
  before the viewer are right there, too: none is missing in pictures of 8192 x 16 through 20 to
  60 degrees. And where no line is, hardly a pixel shows one: one in a million, up to a fifth of
  it. A test asks both.
  One such place comes a little earlier: a line that bends or ends beside the viewer, 150 to 400 m
  away and less than a metre before the plane of their eyes, covers 69 to 84% of what it should there
  (16 pictures of 640 x 480 through lenses of 160 to 169 degrees, by a program that works as a driver
  does; the limit is 168).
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
