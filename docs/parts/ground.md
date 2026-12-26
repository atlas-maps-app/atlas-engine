# Ground (`atlas_ground`)

The ground as a surface with real heights: mountains that stand out against the sky and hide what is behind
them. Where the heights come from is [heights](heights.md). Light and shadow on slopes are [relief](relief.md),
which works without a surface too.

This is a first try, and it is being built step by step. It is off unless somebody asks for it (`atlas --ground`). So far
there is one level of detail for the whole globe, and finer ones for parts of it if somebody has files with these
(`--finer FILE`, once or [more often](#more-than-one-place), and [how to make one](heights.md#a-part-of-the-earth)). All of it is read at the start. There is nothing on the ground but
light and shadow: no land, no lakes, no lines and no buildings. What is above the ellipsoid is green, rock or snow, [by how high, how steep and how far
north it is](#what-it-is-made-of), and everything else is sea.

**Whose heights they are** is in the file, and whoever sees something of it has to be told. The program says it at its start
(`ground: © ...`), a picture that it writes has it inside (a text called "Copyright"), and in a package for a phone it is in a file
of its own beside the heights. No package or picture of a release has any of it.

## Pieces

The ground is a grid on each face of a cube, as all tiles are (`atlas_geo::cube`), with a height at each crossing. A
**piece** is a square of 32 x 32 cells. All pieces consist of the same 2,048 triangles, and each cell is cut from its
lower left corner to its upper right one, which is where `Grid::ground` has the ground. So there is one list of corners for
all of them, and of each piece nothing is kept but its 33 x 33 heights and [one more on each side](#how-steep-it-is), 2,452 bytes.

- **Levels of detail.** `atlas_ground::Maker` takes the tiles of one level for the whole globe. With the heights that come with the
  program that is level 3, with cells of 12.5 km, and Everest is 5,970 m high. Finer tiles take the place of a piece of the level
  before, four pieces for one, and all four have to be there. They go down to level 15, with cells of 3 m in the middle of a face, which is what a
  [survey](heights.md#several-maps-one-ground) with cells of 2 m is good for.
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
  with a radius of 1, and there it is exact. The ball goes from the lowest foot of the piece's walls to its highest place, and from the ellipsoid
  if that is higher than the foot, for what is under it is not seen. All that is finer in its place is in it as well.
- **Which level** a place is drawn with is chosen from the coarsest one on: a piece stands for all that is in it if it is off by no more
  than one pixel, seen from where the closest of it can be. If that makes more than the 1,024 pieces that a frame has room for, it is
  1.25 pixels for all of the picture, and so on: [so often, and so much](#how-often-a-picture-is-full).
- **Walls.** Beside a coarser piece there would be gaps, as wide as the two are apart: up to some ten metres. So round each piece whose
  neighbour may be of another level there are walls that go down from its border, as deep as the ground there differs between
  any two levels that could meet, and as the ground that ships differs from that of the part. They are drawn only for these pieces
  (with the degree around Mount Everest all 9,984 finer ones and 280 of the 2,439 others), add 256 triangles to the 2,048, and have the light of the ground at their top, so that nobody sees them. That there is no gap is
  tested in `f64`, for all pairs of levels.
- **Their feet stand outside**, by a tenth of a cell, and under the ground beside them, however steeply that goes down there and whatever level it is
  of. Walls that went straight down were a line for whoever looked along them from above, and a GPU puts corners on a grid, SwiftShader on
  one of 1/16 of a pixel. So there were holes beside such lines, one pixel large, in which the sea could be seen: 21 in 60 pictures.
  Under a corner of a piece the feet of both walls stand in the same place, outside both ways, for otherwise there is a gap between the two.
- **Pieces on the edge of a face** have walls, too. The corners there are the same for both faces, but each counts them from a place of
  its own, and in 32 bits they are up to 0.0003 pixels apart. That was a blue pixel in one of some 50 pictures with such an edge in sight.
- **From above 2,000 km there are none.** Up to there no more than 950 are in sight though all of the globe were land, and a frame
  has room for 1,024. **All is sea then**, a blue ball with names on it. That is also the first picture for whoever gives no
  `--alt`, as the program begins 12,000 km up. Its help says so.

## Corners in 32 bits

A GPU counts in 32 bits. From the centre of the Earth they are half a metre apart at its surface, and a viewer who stands 2 m
above the ground would see it shake. So `Ground::emit` hands over what is close to the viewer already:

1. For each face of the cube the program gets a place that is as high as the viewer, to the nearest step of 25 cm: where the viewer is, or the closest to that
   on the face, and the way there from the viewer. That is taken off in `f64`.
2. A corner is so many whole steps of the grid from there. How far beside the first place it is on the ellipsoid follows
   from these, without a difference of two large numbers: for `x = (p + d) / |p + d| - p / |p|` the program takes
   `(d - p m / (|p| (|p| + |p + d|))) / |p + d|`, with `m = (2 p + d) d`, which is what the squares of the two lengths differ by.
3. The same once more for the way that is up there, times the height.
4. How much higher a corner is than the first place is a whole number of steps, and nothing is lost when one is taken off the other.

Until there was ground with cells of 3 m the first place was on the ellipsoid. For somebody on a mountain of 4 km the way there and the height of a corner were two
lengths of 4 km, one off the other: whoever stood 2 m above the ground saw its corners up to 0.37 pixels beside their place.

Held against `f64` (`a_corner_stays_in_its_place_in_32_bits`, `a_corner_of_a_survey_stays_in_its_place_in_32_bits`), in pixels of a picture 900 high with a lens of 46 degrees:

| viewer | cells | at most |
|---|---|---|
| 2 m and 200 m above the ground, among peaks of 8,800 m | 24 m | 0.0004 px |
| 3 km to 1,900 km | 400 m to 12.5 km | 0.0005 px |
| 2 m above a wall of 60 degrees, 8,800 m high | 3 m | 0.0042 px |
| the same, 4,478 m high | 3 m | 0.0020 px |
| 30 m above that | 3 m | 0.0005 px |
| 2 m above the ground at the sea | 3 m | 0.0004 px |

## How steep it is

At each corner the program for corners works out which way is away from the ground: across the way from the corner on its left to that on
its right, and across the one from below to above. Between corners that goes evenly from one to the other, and so does the light. For
the corners on the border of a piece the heights one cell beyond it are kept with the piece:

- What is beside it on the same face and level has that very height. So both say the same where they touch, and nobody sees where a
  piece ends.
- Beyond the edge of a face, and where only something coarser is beside it, the ground there is asked how much higher it is at that place
  than at the border. So the light goes on as well as it can, but not exactly: a coarse piece and the finer ones beside it have
  other slopes at the same place, because they have other heights around it.

Two ways were weighed for a phone, for the 12,423 pieces of the ground that ships and the degree around Mount Everest, and a million triangles in
a picture (some 530,000 corners, each worked out once if the GPU remembers it):

| | bytes of a piece | of all pieces | words read for a corner | read for a million triangles |
|---|---|---|---|---|
| heights alone, as before | 2,180 | 27 MB | 1 | 2 MB |
| **heights and one more on each side** | 2,452 | 30 MB | 4 | 9 MB |
| heights, and two bytes for each corner that say how steep it is | 4,360 | 54 MB | 1 | 2 MB |

What is read is worked out and not measured, and what the GPU keeps close by is left out of it. The second was taken: memory is what a phone has
least of when more of the Earth is to be there, all four words are within 140 bytes, and one byte for each of two directions is steps of a
hundredth, which can be seen as rings on a gentle slope.

## The picture

**A pass of its own**, for pictures with mountains in sight and no others. It has two parts:

1. The ground, and nothing of it but how far away it is and which way is away from it: a program for corners (`shaders/ground.vert`), one
   for pixels that writes two numbers of 16 bits (`shaders/ground.frag`), one sample for each pixel. Of a triangle only the side is
   seen from which its corners go against the clock, the upper one.
2. The picture as ever: the globe's program for every pixel, then names. With its switch `F_GROUND` on, the globe's program reads both,
   for the pixel that it is at and no other (input attachments, in the places that the mask of the land and its lines
   have in other pictures). What a pixel shows is on the ellipsoid or on the surface, whichever is closer. Air and light then go to
   that place.

So the dear program runs once for a pixel, however many triangles there are, and a GPU that draws in tiles need not write either image to
memory: they are cleared or empty at the begin of the pass, read in it and forgotten after it. Whether a phone's driver does join the two
parts is not known yet.

**Which way is away from the ground** is two numbers of half precision (`R16G16_SFLOAT`): the ball of all directions as an octahedron, unfolded to a square whose
middle looks at the viewer. That is off by 0.06 degrees at most, and for whoever looks along a plain one step is 0.03. Three numbers of 10 bits have as many bytes, but
their steps are 0.11 degrees there, and with the sun 3 degrees high each was 3 to 4 % of the light: a plain had rings. Every device has to be able to draw to that format
([Vulkan, required format support](https://docs.vulkan.org/spec/latest/chapters/formats.html), 16-bit components), and what can be drawn to can be read in the same
pass.

**Depth** is as it is for [what stands](depth.md): `D32_SFLOAT`, reversed, `NEAR` divided by how far ahead something is, 0 for the sky.

**Off means absent.** The switch is a constant, and a driver never hears of the code behind it (`atlas_spirv`). A frame without
pieces goes through the pass that it had before, in every word that the driver is told, whether nobody asked for the ground, or the
engine has none, or the viewer is above 2,000 km (`e2e_a_ground_that_is_off_is_absent`).

**Slopes as they are.** Light on a map comes from the upper left, wherever the sun is, and out of an image whose texels are kilometres wide
([relief](relief.md)). From close by that is no light for a mountain. So where a pixel is narrower than 200 m at the ground, the sun and
the Moon shine on the ground that is there, [as steep as it is](#how-steep-it-is), and where it is wider than 800 m all is as on a map; between
the two it is a part of each. 15 % of the light falls as on flat ground whatever the slope is, for the light that comes from all of the sky.
That is a guess, the same for all slopes, until [the sky lights the ground](../ROADMAP.md).

## What it is made of

Nothing in the file says what the ground consists of. But high up it is rock, on a wall as well, and higher still there is snow. So the globe's program goes by what
it knows of a pixel anyway (`bare_ground` in `shaders/globe.frag`), everywhere on Earth and without any data. (Where somebody has [photos of it](photos.md) it has the colours of these.)

- **Trees end** at `min(4400, 350 + 2250 w + 4500 w²)` metres, with `w` the square of the cosine of the latitude: 4,400 m at the equator, 2,480 m in the Alps, 760 m on
  the Lofoten islands. There half is rock and half is green, and from 350 m below to 350 m above one goes over into the other.
- **Snow** is in the middle of its gradient at `min(4900, 200 + 2500 w + 6750 w²)` metres, and has 400 m to each side.
- **Steep ground is rock** at any height, from 35 degrees on, and all of it at 50. Snow gets less from 10 degrees on, and at 50 there is none.
- **In the south all of that lies lower**: there `w` is `1 - 1.3 sin²` of the latitude. That is a guess. It puts the end of the trees in New Zealand, at 44 degrees, at 1,810 m. They end at some 1,300 m there.

Steepness is what the picture's level of the heights has, and not what light is made of. So a mountain that is averaged over 12 km is green up to where trees end, and with finer
ground it gets its walls. What rock gives back of the light is (0.160, 0.163, 0.135), of red, green and blue. **That is chosen, near to what a satellite sees:** in its picture of 8,490 places around Reine
where OpenStreetMap has bare rock there is 0.055, 0.063 and 0.049 in the middle, light and shade together, and fields there have 0.037, 0.069 and 0.026. Land in all pictures of this engine is 2.6 times as light
as those fields. Rock that is 2.6 times as light as there would be (0.143, 0.164, 0.127). It has 12 % more red and 6 % more blue than that, and so it is a little greyer. (Earth Index Imagery V7, made from Copernicus Sentinel-2 data, CC BY 4.0, and © OpenStreetMap contributors.)

**Where the lines come from.** NASA's picture of the Earth in July 2004 (Blue Marble Next Generation) was held against the heights of ETOPO 2022, in pieces of 1 x 1 degree that are green below
and not above, or not white below and white above. For each the height was looked for that divides the two best. In the middle of all pieces of a belt, in metres:

| degrees north | pieces | green ends | here | pieces | white begins | here |
|---|---:|---:|---:|---:|---:|---:|
| 80 to 84 | | | 395 | 13 | 344 | 251 |
| 76 to 80 | | | 456 | 13 | 226 | 321 |
| 72 to 76 | | | 547 | 13 | 311 | 429 |
| 68 to 72 | 57 | 489 | 675 | 25 | 544 | 585 |
| 64 to 68 | 99 | 837 | 845 | 26 | 976 | 798 |
| 60 to 64 | 100 | 1,123 | 1,065 | 60 | 1,205 | 1,079 |
| 56 to 60 | 48 | 1,001 | 1,337 | 21 | 794 | 1,434 |
| 52 to 56 | 23 | 1,541 | 1,664 | 7 | 1,943 | 1,869 |
| 48 to 52 | 21 | 2,236 | 2,048 | 7 | 2,048 | 2,385 |
| 44 to 48 | 8 | 2,360 | 2,484 | | | 2,978 |
| 40 to 44 | 9 | 2,752 | 2,965 | 12 | 3,464 | 3,639 |
| 36 to 40 | 7 | 1,273 | 3,482 | 19 | 4,469 | 4,355 |
| 32 to 36 | 12 | 4,051 | 4,022 | 13 | 5,082 | 4,900 |
| 28 to 32 | 30 | 4,341 | 4,400 | 16 | 4,508 | 4,900 |
| 24 to 28 | 9 | 3,646 | 4,400 | 5 | 4,356 | 4,900 |

With each belt weighted by the root of its pieces that is 155 m off for the end of the green and 209 m for snow (without 36 to 40 degrees, where green ends because it is dry). A quarter of the
pieces of a belt lies 200 to 400 m beside its middle. So a wide gradient is right, and no line would be.

**Held against OpenStreetMap**, whose map of Zermatt's surroundings says of 98.5 % of the ground what it is. At 281,549 places on the Swiss side, 24 x 27 km with the Matterhorn, with heights from surveys and the
30 m map:

| | green | rock and scree | ice and snow | others |
|---|---:|---:|---:|---:|
| OpenStreetMap | 15.9 % | 49.5 % | 33.1 % | 1.5 % |
| here | 18.3 % | 49.4 % | 32.2 % | |

Place by place 67 % is what the map has. How steep ice and trees can stand comes from there as well: above 3,000 m 94 % of what is flat is ice, 47 % at 30 to 35 degrees and 13 % at 45 to
50, and below 2,200 m 78 % of slopes of 35 to 40 degrees is still green.

**What it costs.** 28 instructions for each pixel of the ground, of 189 that there are without air and 695 with air, the sun and relief, and [no more numbers at a time](../PHONES.md#how-many-numbers-a-program-keeps). In the package it is
some 400 bytes of a program. No phone has been asked.
That belongs to `F_GROUND`: a globe without the ground's surface has no heights in its program, its picture is what it was, and its program does what it did. For that to get rock and snow the pass of the
globe would have to read an image with heights for each pixel, as [relief](relief.md) reads one with slopes.

## What exists when

| | |
|---|---|
| an engine as it starts | nothing |
| `Engine::set_ground(Some(&surface))` | the heights of all pieces and the list of corners, in one buffer; the pass, the two programs for the ground; the image of depth and that of slopes, and a framebuffer for each image of the target. A device that cannot draw to such an image refuses |
| the first frame with pieces | the globe's program once more, for this pass |
| the target gets another size or format | what depends on that, anew |
| `Engine::set_ground(None)` | nothing |

A frame costs a draw for each piece, 16 bytes of push constants for it, and 88 for each face of the cube whose pieces come one after
the other.

With the heights that ship there are 2,439 pieces, which are 6.0 MB. The image of depth and that of slopes have 4 bytes for each pixel, so 5.8 MB
each for 1600 x 900, and there is one of both for all pictures. `atlas` is 33 KB larger, which is two [steps](app.md#how-large-it-is) of its file.

A file with finer ground may have 4,096 tiles, and one with more is refused before any of them is read. Each takes 39 KB here, however
few bytes it has in the file, and a tile of flat ground has some 50. So 4,096 of them are 161 MB, out of a file of 0.2 MB. A degree with
cells of 30 m has 624.

**Not every GPU takes that.** Vulkan promises that shaders can read 128 MB (134,217,728 bytes) of one buffer, and all pieces are in one. If the ground with a finer
part takes more than the GPU at hand reads, the program says so in one sentence, leaves that part out and goes on with the ground that ships. The two places
[that have been made of surveys](heights.md#zermatt-and-reine) stay below what is promised, with what ships beside them:

| | tiles of the file | pieces | for the GPU |
|---|---:|---:|---:|
| Zermatt with the Matterhorn | 3,093 | 51,927 | 127.3 MB |
| Lofoten around Reine | 3,478 | 20,969 | 51.4 MB |

(Of Lofoten so few pieces are left because the sea has none.) That is all of a file, though a picture needs little of it: some 850 pieces for one with the Matterhorn, and no more than 1,024 for any. To give the GPU only what is close to the
camera is a step of its own.

### How often a picture is full

200 views from places at random where the finer ground has cells of 24 m, or of 6 m in a survey, and is above 1 m, in any direction, 5 to 25 degrees down and 45 degrees high. In the middle, and for nine tenths of them no more than:

| | | pieces wanted for 1 pixel | want more than 1,024 | pixels allowed instead | pieces drawn that have no corner in the picture |
|---|---|---:|---:|---:|---:|
| **the degree around Mount Everest**, cells of 24 m | 1600 x 900, 2 m up | 714, 1,362 | 25 % | 1.0, 1.6 | 5 % |
| | 1600 x 900, 300 m up | 615, 1,498 | 28 % | 1.0, 2.0 | 5 % |
| | 1080 x 2400, 2 m up | 285, 964 | 8 % | 1.0, 1.0 | 7 % |
| | 1080 x 2400, 300 m up | 294, 976 | 10 % | 1.0, 1.0 | 6 % |
| **Zermatt**, cells of 3 m | 1600 x 900, 2 m up | 2,228, 5,875 | 72 % | 3.8, 7.5 | 12 % |
| | 1600 x 900, 300 m up | 2,521, 5,731 | 70 % | 3.8, 7.5 | 9 % |
| | 1080 x 2400, 2 m up | 1,199, 3,536 | 54 % | 1.6, 7.5 | 18 % |
| | 1080 x 2400, 300 m up | 1,279, 3,911 | 54 % | 2.0, 7.5 | 15 % |
| **Lofoten**, cells of 3 m | 1600 x 900, 2 m up | 1,209, 2,323 | 60 % | 1.6, 3.1 | 8 % |
| | 1600 x 900, 300 m up | 1,075, 2,117 | 51 % | 1.3, 2.4 | 7 % |
| | 1080 x 2400, 2 m up | 546, 1,545 | 24 % | 1.0, 2.4 | 17 % |
| | 1080 x 2400, 300 m up | 617, 1,567 | 25 % | 1.0, 2.4 | 14 % |

The most that was allowed over Zermatt is 11.6 pixels. So a survey is not seen to its last metre where all of a valley is in the picture. What of it is behind the next ridge is wanted all the same, for nothing here knows of that; how much that is was not measured.

**A ball that is too large costs all of the picture.** It began at the ellipsoid once. So on a mountain of 4 km that of a piece 100 m wide reached 2 km to each side: whoever was within it had the piece as fine as it is,
beside them and behind them as well, and there was less room for what they saw. Over Zermatt 22.7 pixels were allowed in the middle and 108 for nine tenths (1600 x 900, 2 m up), or 44 and 212 (1080 x 2400), and 65 and
83 % of the pieces drawn had no corner in the picture. For the degree around Mount Everest it was 13 and 20 % of the pieces, and next to nothing in what was allowed. Over Lofoten, where the ground is lower than 1,000 m, it made no difference.

| the two views of [Zermatt and Reine](heights.md#zermatt-and-reine) | wanted | allowed | drawn | without a corner in the picture | with the large balls |
|---|---:|---:|---:|---:|---|
| the Matterhorn from above the Gornergrat, 1600 x 900 | 5,990 | 7.5 | 857 | 44 | 8,164 wanted, 9.3 allowed, 197 of 963 without a corner |
| the same, 1080 x 2400 | 4,816 | 9.3 | 988 | 88 | 8,703 wanted, 18.2 allowed, 362 of 931 |
| the walls behind Reine, 1600 x 900 | 2,004 | 3.1 | 826 | 28 | the same |
| the same, 1080 x 2400 | 1,303 | 2.0 | 911 | 95 | 1,307 wanted, 2.0 allowed, 97 of 913 |

**When a level changes** what is seen moves by 2.36 pixels at most in a flight 5 km over the degree around Mount Everest, and by 0.95 in the middle of 3,885 changes in 1,800 pictures of 1600 x 900. Over Zermatt it is 4.68, and 0.71 in
the middle of 8,554.

### More than one place

`--finer` can be there more than once, with a file for each place. What was named first goes first:

- **Two files about the same place are not drawn through each other.** The one that was named first is drawn, and the other one is left out as a whole. "The same place" is where
  a tile of one file's finest level is, or lies in, a tile of the other one's finest level. That is what a file is about. The coarser tiles are only there so that each level
  has the next one around it, and they are wider: those of Zermatt cover 2,986 km² on level 11, and on level 14 it is the 157 km² of the survey. Two places beside each other both have such tiles, often the
  very same ones. Those come out of the file that was named first.
- **Where tiles of two files touch** they need not say the same about their border: each file has its own steps, up to 8 m on the coarse levels, and what is in it may come from another survey. There a wall goes from
  the higher one to the lower one, between two pieces of one level as well. (Within one file two pieces of a level have the same heights there, and no wall.)
- **The 4,096 tiles are for all files together,** and so are the bytes that the GPU reads at once. A file that no longer fits in the number of tiles is left out, and those behind it are still
  tried. If the GPU cannot take the sum, the file that was named last goes, then the one before it, until it can. `xtask heights` says at its end how many tiles a file has.
- **None of that is an error.** For each file that is left out the program says one sentence with its name and the reason. A file that is not there, that is damaged or that is
  too large by itself ends the program as before.
- **Each notice is said once,** also if three files have the same, and none of a file that is left out. A picture has them all in it, with `; ` between them.

All of it is on the GPU, wherever the camera is. Nothing comes and goes yet.

## What a phone is asked

Everything here was built and tried on SwiftShader, which draws with a processor. What it costs on a phone decides how it goes on. Nothing finer than
12.5 km ships, so whoever wants to see mountains makes [a file](heights.md#a-part-of-the-earth) and a package with it, for themselves:

```sh
cargo run --release -p xtask -- apk --finer everest.heights --out FOLDER      # FOLDER/atlas-with-finer-ground.apk
adb install -r FOLDER/atlas-with-finer-ground.apk
adb shell "setprop debug.atlas ' --finer finer --lat 27.85 --lon 86.8 --alt 6500 --heading 39 --pitch 0 --time 1.79281e9'"
adb shell am start -S -n io.github.atlas_maps_app.atlas/android.app.NativeActivity
```

`finer` is what the file is called in there, whatever it was called before. Beside it is `finer.txt` with the notice. With `--finer` once more for `xtask apk` there are `finer2` and
`finer2.txt` as well, and so on. A package that ships has none of them, and `xtask release` cannot make one that has. With `' --finer finer --measure'` it measures itself
([how](android.md#the-first-run-on-a-phone)), and all lines are about the ground then: from one place south-west of Mount Everest, on a morning
in October.

| line | what it says |
|---|---|
| (nothing), each quality | what people get, and below it how many pieces and triangles that was |
| `no ground` | the same view of a flat Earth, with its air out of a table |
| `no air table` | the same, and the air of each pixel worked out by itself, as with the ground |
| `2k triangles` | one piece: beside `no air table` it says what the pass with depth costs. A driver that joins its two parts needs next to nothing for that; one that does not writes depth and slopes to memory and reads them, 16 bytes for each pixel |
| `100k triangles`, `1M triangles`, `2M triangles` | 49, 489 and 977 pieces, those in sight or the same ones again: beside the line before, what so many small triangles cost, with depth and a slope and nothing else. The most are nearly as many as a frame has room for |
| `2k counted`, `100k counted`, `1M counted` | the same, and all pieces drawn once more to count in each pixel what is behind the ground: twice as many triangles, and a depth buffer with a count in it (`D32_SFLOAT_S8_UINT`) |
| `world at 0.9`, `0.7`, `0.5` | the view as people get it, drawn at so much of its width and height, and [enlarged](pace.md#a-smaller-world-enlarged) |
| `again` | the first once more. If it is slower the phone has got warm |

Before all that the log says whether there is such a buffer. If not the lines with a count are left out.

**With a survey a picture is nearly as full as it can be:** 700 to 1,000 pieces with 1.6 to 2.3 million triangles, of
the 1,024 that a frame has room for ([how often](#how-often-a-picture-is-full)). So `2M triangles` is what to look at. Until a phone has said something there is only an estimate: a piece has 1,221 corners, each worked out once or, if the GPU has
forgotten it by the next row, twice. The program for one has 209 instructions that do work, and the one for corners of land has 336 and takes 16.5 cycles on a Mali-G52
([Arm's compiler](../PHONES.md#what-compilers-say)). By that a corner of the ground takes some 10, and all of them 6 to 12 ms on two cores at 950 MHz.

**Counting** is how land, lakes and ice are to come onto the ground: as walls around them, of which it is counted how many are behind the ground.
`Engine::count_behind_ground` draws the pieces a second time in place of these, with a test for depth and a count that goes up for one side of a triangle
and down for the other. Nobody reads the count, so no picture changes. It is there to be measured, and nothing of it exists until somebody measures.
Vulkan promises no image with depth in 32 bits and a count: of the Androids in a
[public list](https://vulkan.gpuinfo.org/listoptimaltilingformats.php?platform=android) 92.08 % had `D32_SFLOAT_S8_UINT` on 24 December 2026. The others
have no lines with a count.

## The camera

Keys and [fingers](camera.md#over-ground) ask two things of the ground, and both answers are heights over the ellipsoid:

- **What is there in this direction?** (`Ground::seen`) When a finger touches the picture, a ray in `f64` meets the triangles that are drawn for this very
  picture, with their walls, from the side on which they are drawn. It is not asked of the finest ground there is: a piece may be off that by a
  pixel, which is 100 m from far away. That is asked once for a touch, and takes 0.4 ms in half of 200 cases and 1.1 ms in nine
  tenths of them, on a Mac.
- **How high is it under the camera and 2 m around it?** (`Ground::highest`) That is asked in every picture and takes 0.6 to 1.4 microseconds: a few pieces out of a list, a
  few triangles and walls of each, and of each of those the highest corner of what a square cuts out of it. Here it is the finest pieces: for whoever is
  so close to them there are no others.

The camera is 2 m above that wherever it comes from: keys, fingers, a glide, the options at the start, and a picture that is written to a file, which then says so.
So no triangle is closer to it than 2 m, and a picture that begins 10 cm before the camera (`NEAR`) cuts nothing open, beside a wall of 88.9 degrees as
little as on a plain. (With 2 m over the ground right below alone there was a wall 5 cm ahead, and a hole in 7 of 40 pictures from there. A picture that begins at 1 cm
would have helped as well, but all buildings have the same `NEAR`.)

For that the application keeps the heights in its own memory, too, as long as there is such a ground: 6 MB with what ships, 30 MB with the finer
ground of one degree, and 127 MB with the whole file of Zermatt. The GPU has as much once more, and on a phone that is the same memory.

## Beside other parts

- **Land, lakes, ice and lines** are drawn on the ellipsoid, and would lie under the mountains. An engine has either a land or such a
  ground: whichever comes second is refused. `--ground` switches the land off.
- **Buildings** stand on the ellipsoid, in a picture with four samples for each pixel, and have an image of depth of their own that
  goes with that. An engine may have both. But where somebody asks for the ground there are no buildings, wherever they look and
  whether any mountain is in sight or not: otherwise houses would come and go with a hill at the edge of the picture. So a frame
  needs one image of depth at the most, never both. That of the buildings is made when the first of them is in sight and goes
  60 frames after the last, so with `--ground` it is never there. A frame with both is refused.
- **[The table of the air](atmosphere.md#the-table)** knows rays that end at the ellipsoid or nowhere. A mountain ends a ray before that.
  So in a picture with pieces every pixel goes through the air by itself, which is slower.
- **Northern lights** come [out of an image](aurora.md#out-of-an-image) all the same, though that knows no mountains. They begin 90 km up: what a
  ray meets of them it meets long before any mountain or long behind it, and the image keeps the two apart. (Until 2026-12-25 every pixel
  worked them out here.)
- **[Light and shadow](relief.md)** are on the surface as they were on the ellipsoid: as on a map, from the upper left, and out of
  the same image, where pixels are wide. From close by [slopes](#the-picture) have the light that they get. Mountains throw no
  shadow either way.
- **Names** stand on the ground: each is put as high as that is at its place (on the finest level), once, when both are there. They are over
  everything, as before, and a mountain hides none.

## How it is tested

- `e2e_the_ground_is_where_64_bits_see_it`: six views of the Himalaya, Tibet, the Alps, the Andes and Sicily, from 2 m above the ground to
  300 km. An eye in `f64` walks along the ray of every pixel until it is under the ground, which it asks of the file's heights
  (`Grid::ground`): it knows no pieces, no triangles on a screen and no depth. Every pixel has to show sky, sea or land as that eye
  does, and be as light as the place that it sees and [what that is made of](#what-it-is-made-of), so that it is that place: the eye works out for itself how steep the ground is at the corners, from
  where they are in space. Left out are pixels where one of the three ends and another begins. (Off by 0.09 % of full sunlight at most.)
- `e2e_finer_ground_and_its_walls_are_where_64_bits_see_them`: the same from six places around and in a made-up degree of Tibet, one of them for somebody who is upside down
  that is so rough that nothing coarser will do, with walls up to 1,500 m high where it ends. (Off by 0.16 % at most within a triangle. Where triangles, pieces
  or a ridge and what is behind it meet, 5 of 44,000 pixels are lighter or darker than all around them, by 3.6 % at most.)
- `e2e_a_gentle_slope_has_no_rings`: hills up to 1.4 degrees steep, with the sun 3 degrees high. From pixel to pixel light changes as for the eye in
  `f64`, and by less than one step of a picture with 8 bits besides.
- `e2e_the_ground_is_green_rock_and_snow_where_it_should_be`: a plain, a wall of 55 degrees, a plain on top of it and a slope back down, at 46, 0 and 75 degrees north, 44 south and 82
  north. All three colours of each pixel are those of the eye in `f64` (off by 0.15 % of full sunlight at most, and by what changes in half a step of the grid on which a GPU puts corners), the plains have the colours that a person has written down for them, and all tiers draw the same.
- `what_the_ground_is_made_of_has_no_edge`: from one place to another that is a metre higher, a tenth of a degree steeper or a kilometre farther north it is less than one step of a picture with 8 bits.
- `e2e_no_hole_is_between_two_pieces`: over an edge of the cube, from straight above a made-up degree with mountains on five levels, and before the four corners
  of a high plain nobody sees the sea between two pieces.
- `e2e_counting_behind_the_ground_changes_no_picture`: nor does it leave anything behind, and a device without such a buffer refuses. That the count
  is right is not tested, because nobody can read it.
- `e2e_on_android_the_ground_says_what_triangles_cost`: all lines of the table, on a phone's window that is made up.
- Its life (`tests/e2e/tests/ground_life.rs`): each call that a ground consists of fails once, in a file and in a window, when it comes, when another one
  takes its place, when the picture gets another size, when something is counted, and in the first picture. Then the engine says which call it was, nothing is left behind, and
  the next try gives the right picture. Grounds, names, stars, relief, buildings and sizes come and go in any order, and each picture is that of an
  engine which never had anything else. While a frame is on its way nothing goes that it is drawn with.
- `e2e_a_ground_that_is_off_is_absent`, `e2e_there_are_no_buildings_where_the_ground_has_a_surface`, `e2e_the_ground_costs_what_it_says`: what
  they say.
- That each place in a picture is drawn once, by a piece that is off by no more than a pixel, and that walls close every gap between two
  levels, is held against `f64` in `crates/atlas_ground/src/tests.rs`.
- That a piece has the heights of its neighbours one cell beyond its borders, and what else there is where it has none, and that every corner
  says in 32 bits which way is away from it (off by 0.00006 at most, and by 0.0002 at the foot of a wall, which stands outside): `a_piece_knows_how_high_it_is_beyond_its_borders`,
  `a_corner_knows_how_steep_the_ground_is`.
- What a finger touches (`what_is_touched_is_what_is_drawn`) is held against what a GPU makes of the frame that it is given, triangle by triangle, at 2,600 places, many of them on walls;
  how high it is around a place against as many places there; and drags, pinches and a flight at random with keys and fingers through mountains and cliffs
  against both: what is held stays within a point of the finger, and no triangle comes closer than 1.9 m.
  `e2e_on_android_fingers_hold_the_mountains` does it with fingers on a phone's window that is made up.
- Which pieces are in sight is held against rays in `f64` that meet the ellipsoid or do not (`crates/atlas_ground/src/tests.rs`), and so
  is every corner.
- `no_gap_is_between_two_files`, `no_gap_is_between_two_files_over_the_edge_of_a_face`: mountains out of two files whose heights are up to kilometres apart where they touch, on one level, between levels and over the
  edge of a face, where a border may be counted from its other end.
- `a_ball_has_all_that_is_in_the_place_of_a_piece`, `a_ball_has_the_walls_of_its_piece`: every corner of a piece, of all that is finer in its place, and of the feet of its walls is in its ball.
  `ground_far_above_the_sea_takes_no_more_pieces`: the same hills at 300 m and at 3,300 m take the same number of pieces, within a hundredth.
- `of_two_files_about_the_same_place_the_first_is_drawn`, `a_gpu_that_cannot_take_all_files_has_the_first`, `e2e_files_of_finer_ground_that_no_longer_fit_are_left_out`: more than one `--finer`.
- `finer_ground_that_a_gpu_cannot_take_is_left_out`: a GPU that reads just as many bytes at once as the ground with a finer part takes has all of it, and one that reads a byte less has what ships.
- With real surveys only by hand, for none of them is in this repository: in ten pictures of 640 x 360 without air, from low over the borders between levels 11 to 15 around the Matterhorn, no pixel shows the sea.

## Known flaws

- **What is not above 0 is drawn as sea, and at 0 m**: the shore of the Dead Sea, 430 m too high, polders, the Caspian. Heights are over the
  geoid, which is up to 106 m away from the ellipsoid, and nobody takes that into account.
- **Green, rock and snow are a rule and no map.** It knows of no desert: the Sahara and the Atacama are green, and so is all of Tibet up to 4,000 m. It does not know the sea either, which keeps a coast warm: the tops of the Lofoten islands have some white from
  300 m on, and in a satellite's picture of last summer there is none. In Kamchatka, Alaska and Scotland, one belt here, snow begins 640 m too high. It is July for ever, in the south as well, where nothing was measured. Glaciers flow
  down below the snow line in the Alps, and here they do not. There are no fields, no woods and no towns. Where there is a photo or a map of what is there one day, that counts and this lies under it.
- **Narrow water goes on coarser levels.** An average with any land in it is above 0, and a level is chosen by how far heights are off, not by how
  far a shore is aside. A river 400 m wide and at 0 m, in a plain of 3 to 10 m, is gone from 30 km up: 12,537 of 518,400 pixels are land where the
  finest level has water, 10,917 from 100 km and 589 from 300 km. So wide water has to be to be there:

  | level | 11 | 10 | 9 | 8 | 7 | 6 | 5 |
  |---|---:|---:|---:|---:|---:|---:|---:|
  | water, km | 0.19 | 0.28 | 0.47 | 0.7 to 1.1 | 1.9 | 3.3 | 5.5 |

  On level 4 it is more still. That gets better with [a mask of land and water](heights.md#water-on-its-coarser-levels) beside the heights, and ends when land, lakes and
  rivers come out of the map, as they do without mountains.
- **Low plains are up to 6 m too high**, see above, and from far away a plain at the horizon can still be under water by a line of
  pixels: a GPU puts corners on a grid of a 16th to a 256th of a pixel, and at 170 km the first of these is 40 m.
- **Everything above 0 is land**, lakes too, as flat pieces of it, and nothing says where the sea ends but the heights.
- **With what ships cells are 12.5 km wide**, and mountains are soft hills. Everest is 5,970 m high.
- **Light at the seams.** Where a coarse piece and a finer one meet, or two faces of the cube, both do not have quite the same slope
  ([why](#how-steep-it-is)), and with the sun low that can be a faint line. At the foot of a wall there is the light of its top.
- **Light is as coarse as the shape.** A level is chosen by how far heights are off, not light. In a view of the Matterhorn from above the Gornergrat a slope 3.5 to 6.3 km away is
  drawn with cells 4 times as wide as the finest ones at half of its places, and 2 or 8 times at most others. Half of it is within 0.44 m of the finest heights and nine tenths
  within 1.7 m, 0.7 pixels, so its outline is right. But rock that has edges in the survey has soft waves there. What to try first: light out of finer
  slopes than those of the shape, from a small image for each tile or from the level below.
- **A shore has small steps**, where triangles go into the water, which is flat, and up to 4 m deep at the first corner.
- **0.1 m is water at a shore** of [ground out of surveys](heights.md#several-maps-one-ground): what is no higher, and within 100 m of the sea of the 30 m map, is drawn as sea. A flat
  quay, a beach or a lake behind the shore can be so low. And a rock in the sea that is lower than 3 m is not there if that map does not know it.
- **Ridges are round.** The light goes evenly from corner to corner, 24 m and more apart in the Copernicus DEM and 2 to 3 m in surveys, so a sharp edge is as soft as that. And from very
  close by the outline of a hill still shows that it consists of triangles.
- **Over the edge of a face of the cube** lines of corners have a bend. How deep a wall there has to go is reckoned without it, so its feet can stand
  over the ground beside them: by a tenth of what that falls from one corner to the next along the edge where three faces meet, by less the farther from
  there, and by nothing in the middle between two such places. That takes ground steeper than some 45 degrees over a whole cell. In what ships, with Everest
  in it, there is no such foot: of 2.7 million the closest is 0.27 m under the ground, and over these edges 1,100 m.
- **Without air a plain has steps of light** of 3 to 4 % when the sun is one degree high. With air they are 0.15 % at most, and nobody sees them.
- **Where a part of the Earth ends** there is a wall, as high as the ground that ships differs from it: some 2 km around Mount Everest.
  And on the levels before its finest one heights are steps of up to 16 m, for the coarser ones are never seen from close by.
- **Whose heights they are** is in the log and in every picture that is written to a file, but nowhere on the screen.
- **What a finger touches at a flat angle** or above itself turns the view and does not move the camera, as with the sky: at less than eight
  degrees a point of the picture is far too long a way.
- **A single pixel can be open** for whoever looks along the walls at the steepest places: one pixel in 400 pictures of 480 x 300, each from
  2 m above one of the 2,000 steepest of 400,000 places in the degree around Mount Everest (up to 88.7 degrees). That is with SwiftShader, which puts corners on a grid of 1/16 of a pixel;
  no GPU has been tried.
- **The ice shelves of the Antarctic are green** from far away, beside white ice on land: they are 30 to 60 m high, and from 61.3 degrees south on the rule has the middle between green and white at 200 m. Low coasts
  of Greenland and Svalbard likewise. No rule knows what is ice there, but the map of ice that lies on the land without mountains does.
- **Whoever flies towards a steep wall** is lifted over it at once, within one picture if it is that steep. That is so where a part of the Earth ends.
- **No phone has drawn it.** Nobody knows what so many small triangles cost there. That has to be [asked](#what-a-phone-is-asked).

## Where to look

- `crates/atlas_ground/src/lib.rs`: `Maker`, `Surface` (for the GPU's memory), `Ground::emit`, `Ground::seen`, `Ground::highest`, `check`.
- `shaders/ground.vert`: where a corner is, and how steep. `shaders/ground.frag`: that, for a pixel. `shaders/globe.frag`, `F_GROUND`: what
  is there, and `bare_ground`, what it is made of.
- `crates/atlas_gpu/src/ground.rs`: the pass, its two images, the programs. `crates/atlas_engine/src/ground.rs`: what the engine keeps,
  and how a frame is recorded.
- `crates/atlas_app/src/ground.rs`: from the file to the engine.
