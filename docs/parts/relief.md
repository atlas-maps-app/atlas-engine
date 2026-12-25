# Light and shadow on the ground (`atlas_relief`)

How much the ground rises to the east and to the north, everywhere on Earth: worked out from its
heights ([heights.md](heights.md)), as an image that the program of the globe reads. With it mountains, plains
and the ridges in the sea are seen on the map as it is. The ground itself stays flat.

| part | off with | key | drawn is | or another file |
|---|---|---|---|---|
| `Features::RELIEF` | `--no-relief` | J | `assets/ground.heights` | `--heights FILE` |

It is not one of `Features::ALL`. [The program](#in-the-program) has it on. It does not need
[the land](land.md), but without it nothing says where there is any, and all slopes are drawn as gently as those on the
floor of the sea.

| | |
|---|---|
| `atlas_relief` | works out slopes, and says which tile comes when and where in the image it belongs |
| `atlas_gpu::Cube` ([gpu.md](gpu.md)) | the image, and how it is filled while pictures read it |
| `atlas_engine::Engine::set_relief` | has all of it, and gives every frame some tiles to bring along |
| `shaders/globe.frag`, `F_RELIEF` | draws it, between the land and the graticule |

## A drawing, not light

On a map light comes from the upper left, and so it does here, from half way up the sky, whichever way the
picture is turned. It is a factor on the light that there is: how much more or less of it the ground gets
than if it were flat. So flat ground looks as it does without, the sun makes day and night, and relief does not
change with the hour. By the light of the Moon it is there as by day, for that is light on the ground, too. (The sun
itself would show mountains at the edge of the night, and next to nothing at noon.)

The upper left is that of what people see. On a phone that lies on its side the display may want its pictures
[turned](android.md), and light comes from the same side of a mountain as before. The program for the corners works out where
that is, from how far the display is turned, and no other program is made when somebody turns the phone.

True slopes are hardly to be seen. So slopes are shown steeper than they are. The larger a piece of ground,
the gentler it is on the whole, by the root of how large it is (see the table [below](#a-slope-in-a-byte)). By that
much it is shown steeper, and mountains look alike from any height: as they are where such a piece is 200 m wide or
less, and else `sqrt(piece / 200 m)` times as steep.

A piece is what a pixel shows. Where a pixel is smaller than a cell of the heights, it is between the two,
`sqrt(pixel * cell)`: with the pixel alone nothing would be left of relief from 500 km, and with the cell alone the
cells would show as steps. Where both are as wide the two are the same, so nothing jumps there. With 1,080 pixels
for 45 degrees, looking straight down:

| seen from | a pixel is, m | slopes are shown so many times as steep | with cells of 1.6 km |
|---:|---:|---:|---:|
| 30,000 km | 23,000 | 10.7 | 10.7 |
| 12,000 km | 9,200 | 7.3 | 6.8 |
| 4,000 km | 3,070 | 5.6 | 3.9 |
| 2,500 km | 1,920 | 4.9 | 3.1 |
| 1,000 km | 767 | 3.9 | 2.3 |
| 500 km | 383 | 3.3 | 2.0 |
| 100 km | 77 | 2.2 | 1.3 |
| 10 km | 7.7 | 1.2 | 1.0 |

The last column is reckoned, not drawn: it is how a file with all detail of ETOPO would be shown. So the finer
the ground, the nearer the drawing is to the truth, and that by itself.

The floor of the sea is drawn half as steep as this. Its slopes are 1.7 times those of the land on average, and
with the same strength the sea would be louder than the land. A lake counts as sea there, and ice as land. What is
drawn on the ground (the graticule, borders) has no light and shadow of its own. Rivers have, for they are in it.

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
up for. The steepest cell of all is on the floor of the Indian Ocean, 36.8° south and 52.2° east. What is
steeper than 0.5 counts as 0.5, and no cell is.

With the root the steps are 0.003% next to flat ground, 0.25% at a slope of 5% and 0.7% at the steepest.
A GPU mixes the roots of neighbours, not their slopes. Half way between two of the same sign that is less than
their mean, by half of it if one of them is flat, and by next to nothing if they are alike. From a rise to a fall it
goes through zero as slopes do.

## Filling it

`tile` says in which order the tiles come: level after level from the coarse ones on, so that there is
something for everywhere at once, and on each level so that the tile before it on its way through the
file ([heights.md](heights.md)) mostly is still unpacked: 510 tiles take 672 unpackings. `Slopes` works a
tile out, into memory that is used again for the next one. `squares` says which bytes go where. A tile is
32,768 bytes, and the six whole faces bring 10,924 more along for their smaller copies.

The engine says which tile it wants, takes its slopes, and lets the next frame bring them along:

```rust
engine.set_relief(Some(ReliefSize { levels: 4, at_once: 6 }))?;
// Before every frame:
while let Some(tile) = engine.wanted_slopes() {
    slopes.take(tile, way.to(tile)?);
    engine.give_slopes(&slopes)?;
}
let scene = Scene { relief: engine.relief(), ..scene };
```

A frame copies its tiles before its pass begins: on a GPU that draws in tiles a copy in the middle of one would
break it up. Every frame reads the finest level that is complete with it, so the picture gets finer level after
level, and nothing changes in between. With 6 tiles for each frame that is with frames 1, 5, 21 and 85. (With fewer the
first frame has none that could be read. It is drawn as if there was no relief, by a program that the driver has to
compile only for that.) When the last frame that copies is done the buffer goes, and with it all that filling costs.

Whoever is in a hurry can stop at any tile: a frame brings along what is there.

**It gets stronger as it gets finer.** How much steeper slopes are shown is reckoned for the cells of the finest level, and the
coarser ones, which are there before, are gentler. So relief is stronger with each of the three levels that come. The largest
step is the last one: over the Atlantic, from 4,000 km, the picture changes by 3.2 steps of 255 (the root of the mean square), and
999 of 1,000 pixels by less than 30. The pictures of two files, one with three levels and one with four, are 3.1 and 28 apart
there. (Reckoned as the program does it, for bare ground by day, in 20 views from 17,000 to 300 km. In none of them is a step
more than 7% larger than what two such files differ by, and the first two steps mostly are smaller.)

A tile stays with the engine until its frame is handed over. If that does not happen (the GPU is busy for too
long, the window has another size) it goes with the next one, and none goes twice.

## In the program

`atlas` reads the file as a whole, as every other one ([app.md](app.md)), and takes five levels out of it at
the most. (The one that ships has four.) A single picture brings all tiles along. In a window the first one has the six
whole faces: something to see at once, and no program for a globe without relief that the driver would have to compile
for a picture or two. After that up to six come with each, 197 KB for the GPU, but no more than can be done in 2 ms.
On an Apple M1 Pro these are five or six, and at 60 pictures a second all of them are there after 1.4 to 1.7 s. Until
then one picture follows the other, as in flight. Then the file and the tiles that were unpacked go from memory, and a
window at rest draws nothing. The key takes all of it away, and to bring it back the file is read again. (A phone
that [measures itself](android.md#the-first-run-on-a-phone) gets all of it with its first picture, so that all pictures have the
same to do.)

**On a small core** a tile takes longer, how long nobody has measured. For each of its 16,384 cells the machine code has a
division and four square roots, one after the other. [LLVM's model](https://github.com/llvm/llvm-project/blob/main/llvm/lib/Target/AArch64/AArch64SchedA55.td)
of Arm's Cortex-A55 has 19 cycles for such a division, in which no other one begins. If the roots take as long, that
alone is 0.8 ms for a tile at 2 GHz. So after the first picture no tile is begun that would not be done within 2 ms, if it
takes as long as those before it for the same picture. One comes with every picture, whatever it takes. Then there are up
to 505 of them instead of 85, but none is late. (A script brings six with each: it has to give the same pictures everywhere.)

What chooses the quality of pictures ([frame.md](frame.md#adaptive-quality-controller)) goes by the greater of two times: the
GPU's, in which the copies are, and the CPU's to build and to record a picture. The time for tiles is in neither. So
the first pictures are not taken for what they are not.

A tile is looked at when its turn comes. If one has gone bad, light and shadow go away in the middle of it, and
the program says why. If it finds that before its first picture, and somebody named the file, that is an error.

## What a pixel does

It works out where light comes from as seen from the place (east, north), and how large the pixel is on the
ground, reads the image, once or from close by four times, and has three products to make a factor of it. (Where the upper
left is, the program for the corners has said, once for all pixels. The numbers that say how much are in
"[Measured](#measured)".)

- **Which of the smaller copies it reads** follows from the size of the pixel, which is known from where it is:
  the one whose texels are as large as the pixel is long on the ground. So nothing is left out, and nothing
  flickers when the picture moves. There are no differences between neighbouring pixels in that, which drivers form
  in different ways.
- **From close by it mixes nine texels, along a curve.** A GPU mixes four, in straight lines from middle to middle. So light has
  a bend at every row and column of texels, and where they are many pixels wide all those bends are seen, as a lattice of
  soft, straight creases. A curve (a quadratic B-spline) bends a little everywhere and nowhere at once. Four reads are enough
  for it: if the place is `f` of a texel beside the middle of its own, the mean of what is `0.25 + f²` of a texel beside
  the place, across and up, is that curve. It sets in little by little: these ways are 0 where a texel is four pixels
  wide, and as long as they should be from eight. With four levels and 1,080 pixels for 45 degrees that is from 4,000 to
  2,000 km.
- **None of the four reads leaves its face of the cube.** Beyond an edge rows of texels lie another way, the more so the nearer
  to a corner, so reads across it take other texels on one side than on the other, and there was a line in the picture where
  light jumped, by up to 4 of a hundred in Japan and in the east of Turkey. Now the ways get shorter towards an edge and are
  0 at the edge itself, where both sides read the same four texels, and the line is gone.
- **None of them goes all the way to an edge** either, but 99 hundredths of it at the most. Whoever changes the curve has to keep
  this. Towards a corner of the cube all three axes are as long as each other, and which of the faces is read then is up to the
  driver. Mesa's reads the corner that is meant. SwiftShader reads another one, at six of the eight, so light was off by up to
  0.15 there, on a patch 0.3 of a cell wide. With Mesa no test can notice that.
- **To the edges and corners of the cube** cells get smaller, in one direction as `m` and in the other as `m²`, where
  `m` is the largest coordinate of the place (1 in the middle of a face, 0.58 in a corner). The program takes the
  middle of the two, which is off by 0.4 of a level at the most, in a corner.
- **16 bits are enough** for what comes out of the image (`mediump`). All that says where something is keeps 32.

## Budget (asserted by tests)

| per frame | with relief |
|-----------|------|
| passes, draws, pipeline binds, push constants | as without |
| descriptor sets | one more is bound |
| uploads, heap allocations, new Vulkan objects | 0, once the image is full |
| while it is filled | 32,768 bytes for each tile, 10,924 more for each of the first six |

| only while the engine has relief | |
|---|---|
| the image, four levels | 16,777,212 bytes; with three 4.2 MB, with five 67 MB |
| the buffer, until the image is full | 174,768 bytes for four tiles that come with a frame, 262,152 for six, and 32,768 more for each beyond these; three times as much in a window, where two frames are under way while the next one is written |
| Vulkan objects | 9, and two allocations: the image and its view, four samplers, the layout of the sets and a pool of them, and the buffer. And what programs find: one more without land and stars, two with one of them, and four with both. When the image is full the buffer goes, with its memory |
| programs | one more for each kind of picture |

Without relief none of this exists. The globe's program does what it did, and only declares some constants more
([spirv.md](spirv.md#measured)), and the driver is told the same commands as before.

## Measured

**The program**: 109 instructions that do work more, whatever else is on (from 1,273 to 1,382 with everything, from 77
to 186 for the bare globe). A pixel does 71 of them and one read, which mixes 8 texels of 2 bytes, or, from close by, 106
and four reads of 4 texels each. The program for the corners has 18 more, which say where light comes from. Besides it
only [the air](atmosphere.md#the-table) is read through a sampler.

**What compilers for phones make of it.** What it costs on a phone was not measured yet. This is what Mesa's
compilers (25.2.8) say of the whole program by day (`xtask phones`; [how to read it](../PHONES.md#what-compilers-say)). It is an
estimate, and the makers of these GPUs have other compilers.

| | without relief | with it |
|---|---:|---:|
| Mali-G52, cycles for a pixel on one core | 40.67 | 45.83 |
| Mali-G610, likewise | 12.55 | 13.98 |
| Adreno 618, instructions | 1,294 | 1,432 |
| Adreno 660, instructions | 1,273 | 1,469 |
| Adreno 730 and 740, instructions | 1,171 | 1,357 |

They count what a pixel does from afar and what it does from close by, as if each did both, and of the way through the air only
one step. So these 11 to 16% more are the upper end. On Adreno a pixel also waits for the image, for 18 to 35 cycles as the
compiler reckons. By day nothing is written to memory, with relief or without. But on two of these GPUs fewer pixels are in
work side by side: 10 waves of them instead of 12 on an Adreno 618, and 6 instead of 8 on a 660. Without air the Mali-G52 has one
group of pixels at a time in work, and two if there is no relief. And with northern lights the G610 writes two numbers to memory
and reads one, as planets and stars alone make it do, too.

**Bytes out of memory** (reckoned): a texel is about as large as a pixel is long, so every pixel needs 2.5 to 10 bytes
that no other one has brought along, 5.4 on average over all distances. That is 14 MB for a picture of 1080 x 2400
that is all ground, or 0.84 GB a second at 60 Hz: more than the 4 bytes of a pixel of the picture itself, and nothing that
a compiler counts. (If a phone shows it, the image could be packed: with EAC in two channels a texel has one byte.) From
where a pixel is smaller than the finest texel, that is from 16,000 km down with 1,080 pixels for 45 degrees, it is less
and less.

**A weak phone** should have three levels: 4.2 MB instead of 16.8, filled by 126 tiles instead of 510. Its cells
are 25 km wide, so relief gets soft from twice as far away. It fetches less only where the pixels are
narrower than that: from far away the same small copies are read. And it needs the curve from twice as far away.

**Four levels, not three**, though the fourth is 2.2 of the 2.9 MB of the file. Without it, on a display of 1080 x 2400
pixels (reckoned as the program does it, for bare ground by day, in 14 views):

| seen from (km) | a cell is so many pixels wide with four | with three | so many pixels are more than 4 of 255 steps apart |
|---:|---:|---:|---:|
| 17,000 | 1.3 | 2.5 | 1 to 3% |
| 8,000 | 2.7 | 5.4 | 3 to 6% |
| 4,000 | 5.4 | 10.7 | 3 to 10% |
| 2,000 | 10.7 | 21.4 | 4 to 5% |
| 1,000 | 21.4 | 42.8 | 0 to 4% |
| 400 | 54 | 107 | 4% |

**Filling it.** Compiled as in `atlas`, on one core of an Apple M1 Pro that had other work as well, the slopes of a tile take
169 µs and those of a whole face 297 µs, after 175 and 136 µs for unpacking its heights. All 510 tiles take
87 + 90 ms. (The fastest of twelve runs. Nothing was measured on a phone.)
Compiled for speed alone the slopes take 129 and 195 µs, and unpacking 80 and 64. But when all crates are linked they are
optimized once more, and that as the last of them is: for size, and without working on several numbers at a time.

**`atlas`** has 23,296 bytes more of machine code: 14 KB to unpack heights and to make slopes of them, and the rest in the
engine, for the image, and in the window. It has 3,184 more of constants, 1,359 of which are the GPU's programs, and 1,464 more of
tables with addresses. The file is 33,120 bytes longer: it grows in steps of 16 KB, and these are two of them.

## Tests

`crates/atlas_relief/tests/slopes.rs`. Which place a texel stands for is taken from the specification's
table there, and which way is east from `atlas_geo`'s basis. Then

- ground that is made of waves through space, of which it is known in `f64` how steep they are anywhere,
  has to come out in every texel of three levels, on all faces;
- for any heights every texel, also of the smaller copies, has to be what follows from how the place on
  the ellipsoid moves when one goes across a face or up, to the last step of a byte;
- so has every tile that ships;
- heights of 32 km, up and down from cell to cell, are too much for no sum, and flat ground is flat.

`tests/e2e/tests/relief.rs` looks at pictures, `relief_life.rs` at what the engine has and does. The judge knows no cube, no
texels, no levels and no GPU, only places in space, in `f64`:

- ground made of such waves is as light as its slope says, in 60 views of any place from any side: on the faces of the
  cube, across its edges and corners, around the poles, and as the whole globe;
- slopes are drawn as steep as the table above says, from half a metre to 45 km for a pixel, with nothing
  that jumps where a pixel is as wide as a cell;
- on a display that is turned light comes from the same side as on one that is not (`turned.rs`), and the programs are
  the same;
- a cliff of one cell is drawn where it is, to a tenth of a cell, on every face and however cells are mixed, and light comes
  from the upper left, to less than two degrees;
- from close by light has no bends where cells meet, and nothing jumps where faces do; and as one comes closer the curve
  sets in little by little;
- a pixel reads cells of its own size, wherever and from however far to the side, and where it is smaller than the finest
  that are there it reads those and no others;
- relief is the same at any hour and by the light of the Moon, there is none at night without it, and lines have none of
  their own;
- it gets finer level after level while the image is filled;
- the floor of the sea is drawn half as steep, lakes with it, and flat ground looks as ever on every output;
- memory, objects, bytes and commands are the ones that this page says, and without relief those that they always were;
- every call of it failing in turn, relief and land coming and going in any order, windows that change, a GPU that
  is busy: nothing is left behind, no tile goes twice or is lost, and none is written to where one is copied from.

Every limit comes from what Vulkan promises (16 steps from texel to texel and from one size to the next, half
floats that may be cut), not from what one driver happens to give. One test asks for more than that, the one for bends:
with 16 steps nothing is smooth from close by, whatever a program does. Nearly all GPUs have 256: 8,946 of
[9,000 that somebody has reported](https://vulkan.gpuinfo.org/displaydevicelimit.php?name=subTexelPrecisionBits).

`crates/atlas_app/tests/relief.rs` does it with the program, and compares pictures byte for byte: its switch, its file and
others, some with something wrong in them; a window in which light and shadow come little by little, go with
their key and come again, before land and after it; how many pictures it takes until a window is at rest; and
what is on show when there is no memory, no file, or a tile that has gone bad on the way.

## Tried and rejected

- **Light from the sun.** It shows mountains where the sun is low, and next to nothing where it is high, which is
  most of the picture. A map wants the opposite.
- **Always the same strength.** With the true slopes the land is flat from any distance: half of it falls by less
  than 0.4 m in a hundred. What is strong enough from 12,000 km is black and white from 500.
- **Strength by the pixel alone** or **by the cell alone**: see [above](#a-drawing-not-light).
- **Heights instead of slopes** in the image: three reads for a pixel instead of one, and facets where a cell
  is large.
- **The same in a buffer**, read by hand: 8 reads and 152 operations more for each pixel, for the same memory.
- **A smooth step from texel to texel** in one read, instead of the curve. The creases go, and what is seen are the
  texels, as soft squares: light hardly changes around the middle of each, and all the faster between them.
- **The floor of the sea as steep as land, or a quarter as steep.** The first is louder than the land, and with the second
  ridges and trenches are hardly seen.

## Known flaws

- **No mountain throws a shadow.** A slope that leans away from the light is dark, and the valley behind it is not.
- **Around a pole** east turns by a right angle from one of the four texels to the next, and the GPU mixes them
  as if it did not. Within a few cells of it, 12 km each, light and shadow are not right. In the north that is the floor of a
  deep sea, on which slopes are drawn half as steep, and in the south an ice sheet that is flat.
- **From below some 1,500 km relief is soft.** A slope is the mean over 12.5 km, and the curve goes over its neighbours, too. What
  is narrower than that is not there. Finer heights would move this closer to the ground. (`docs/parts/heights.md` says
  what more of them would take.)
- **Along the edges of the cube** four texels are mixed and not nine. So light may have a bend there, along twelve lines on
  the whole Earth. It is about a third of the one that every row and column has without the curve.
- **On a GPU with only 16 steps from texel to texel** light goes in small stairs from close by, two or three pixels wide where a
  cell has 40. That is 42 of the 9,000 reports named above, and 12 more have 64 steps.
- **From the side mountains are gentler than from above.** A pixel is longer there than it is wide, up to 20 times. It
  shows cells as large as it is long, and is as strong as it is wide. So far mountains fade, more than the air alone would
  have it. (The light also comes from less far aside there. That is as it should be.)
- **While the image is filled relief is too weak**, and grows in steps ([above](#filling-it)). From close by the texels of the
  coarser levels show then, as the lattice that the curve takes away: it is made for those of the finest one.
- Between two texels, the roots are mixed. See above.
- Which way is up the picture is the camera's: over the pole, or with the horizon askew, light comes from another side
  of a mountain than elsewhere. It is a drawing, and turns with the sheet.
