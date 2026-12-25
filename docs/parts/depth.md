# Depth (`depth.rs` in `atlas_gpu` and in `atlas_engine`)

What things are drawn with that stand on the globe and hide what is behind them. The globe itself needs
no depth: every pixel finds its own place on the ellipsoid, and names go over everything. Houses do
([buildings](buildings.md)).

So does [the ground with a surface](ground.md#the-picture), with the same kind of depth, but in a pass and an image of its own: it has one
sample for each pixel, not four, comes before the globe and not beside it, and the globe's program reads it. No frame has both.

It is an option of a frame. `Frame::deep` says that something stands in this picture. Without it a frame is
drawn as if there were no such thing as depth, in every word that the driver is told.

## How it works

- **The last part of the pass** (the only one without land, the one after the mask and the lines with land)
  draws to two images with four samples for each pixel, one of colour and one of depth. At the end the
  target gets the mean of the four colours. Both are cleared in the pass and forgotten after it, so a GPU
  that draws in tiles never needs memory for them.
- **Depth is reversed**, in 32 bits of float: 1 where a picture begins, which is 10 cm before the viewer
  (`atlas_frame::NEAR`, the one place that says so), and 0 infinitely far away. The depth of a thing is `NEAR`
  divided by how far ahead it is. A float has its finest steps near 0, and the inverse of a distance has its
  coarsest there, so the steps are nearly the same part of a distance everywhere: less than a millimetre at
  5 km. There is no far plane.
- **What stands is drawn by `Gpu::create_standing_pipeline`**: where nothing is closer, and what is farther away is
  hidden from then on. Of a triangle only the side is seen from which its corners go against the clock, so a
  house hides its own back walls before anybody compares how far away they are.
- **The globe's program does not change, and neither do its packets.** Its triangle lies at depth 0,
  infinitely far away, and is drawn where nothing is closer (`GREATER_OR_EQUAL`), without writing depth. What
  stands is drawn before it. So the program that is by far the dearest runs only for pixels of which
  something is still to be seen. It runs once for a pixel, not once for a sample.
- **Sun, Moon, stars and aurora** are part of that program or are drawn as it is, so all of them are behind
  whatever stands.
- **Names** are drawn last, without a test, over everything as before.
- **[The table that the air comes out of](atmosphere.md#the-table)** is filled before this pass begins, by passes of its own,
  as for any other picture.
- **The globe hides nothing.** It writes no depth: a GPU knows what such a program hides only after it has
  run, so the dearest program of all would run behind every house, too. So whoever draws what stands has to
  see to it that nothing shows from behind the horizon.

A place in the picture where nothing stands gets the same colour in all four samples, so the mean is that
colour to the last bit.

## What exists when

| | |
|---|---|
| engine without depth, as it starts | nothing |
| `Engine::set_depth(true)` | nothing yet. It only asks whether the device can draw to such an image. One that cannot refuses, and has no buildings |
| the first frame in which something stands | a pass for frames like this one (without land, with land, with lines), and the programs once more for this pass, unless they were prepared; the two images, and a framebuffer for each image of the target |
| 60 frames later without anything that stands | the images and the framebuffers are gone. Pass and programs stay: these are what takes time to make |
| `Engine::set_depth(false)` | nothing |

**`Engine::prepare(&frame)`** makes the programs that a frame like this one needs and draws nothing. The driver
compiles programs for a time that nobody can promise, far longer than a frame lasts. So whoever knows what
will come in sight asks for them while no picture is waiting: after loading, or before the first house is
there. It is not only for depth: it works for whatever a frame can have. It never makes more programs than
there is room for beside those of the last frame, so a program that is needed is never lost to one that
might be. What is prepared stays until its room is needed.

It does not make the two images. They would have to be kept from then on, 83 MB for 1080 x 2400 pixels
where a GPU has no memory that takes no place, for something that may never come in sight; or they would be gone
when it does. So the frame that needs them makes them, which takes the driver here 0.1 to 1.6 ms (1080 x 2400, six
times). That frame then takes some 40 ms longer than the ones after it, because a processor touches those
83 MB for the first time. It would do so as well if they had been made before, and a GPU that draws in tiles
touches none of them. No phone has been asked.

**Without room for the images** the frame gets an error of its own, `NoDepth`, at once and before anything of it is
drawn. (That for the land's is `NoTarget`. Whoever hears one of the two knows what to do without.) The engine
goes on, frames in which nothing stands are drawn, and it does not ask again with every frame: only when the
target has another size, or when depth was taken away and given back.

## Budget

- A frame in which nothing stands: no call, no byte and no object more than before.
- A frame in which something does: the same draws, corners, bytes and programs bound as without, and what
  stands. Nothing is made and nothing asks for memory after the first one.
- Memory where a GPU does not draw in tiles: 4 x (bytes of a pixel + 4) for each pixel. That is 32 bytes for
  8 or 10 bits a colour, and 48 for halves. For 3456 x 2234 pixels it is 247 MB, and for 1080 x 2340, the most
  that is drawn for [a phone](android.md) unless somebody asks for every pixel, 81 MB. Where a GPU does, the images ask
  for memory that takes no place until it is used, and as long as the pass stays in the tiles it is not. When it does
  not stay there, see below.
- 3.4 KB of machine code and constants in `atlas`, as measured before there was anything that stands.
  [What that takes](app.md#how-large-it-is) comes to it.

### In the tiles of a phone's GPU

No phone has drawn this. What follows is reckoned from what the documents behind the links say.

| | bytes of a pixel in a tile |
|---|---:|
| the globe alone | 4 |
| the globe alone, with depth: 16 for four samples of colour, 16 of depth. The picture is no longer drawn to, only resolved to | 32 |
| with land and lines: samples 4, their counts 4, the mask 1, lines 2, the picture 4 | 15 |
| the same, with depth | 43 |

- **Mali** counts by the part of a pass. The last part takes 16 bytes of colour, which is all that older ones have for
  a pixel in a tile of full size ([Arm][arm], "Multipass rendering"), and depth has a place of its own. With halves it
  would be 32, but no phone is asked for these: they are for programs that go on with the picture. Mali does not
  join parts with different numbers of samples ([phones](../PHONES.md)). The part that draws lines has one, and the last
  one now has four, so the lines go to memory and come back: 2 bytes out and in for a pixel, 0.6 GB/s for 1080 x 2400
  of them 60 times a second, as much as the picture itself. The part that makes the mask stays alone with depth as
  without.
- **PowerVR** has 16 bytes for a pixel on its small ones ([Imagination][img], "On-Chip Memory Performance"), and the same
  holds.
- **Adreno** gives each image of the whole pass its share of one memory, by its bytes: so does [Mesa's driver][tu] for it,
  and Qualcomm's is likely to. An Adreno 610 has 132 KB of it, a 618 has 512 KB, a 630 has 1 MB ([Linux][kgsl]).
  Three times as many bytes are three times as many bins, and each goes through the draws once more: some 800 for
  1080 x 2400 pixels on a 610 where there were 300, and 210 on a 618 where there were 70. A driver may find then
  that it is better to draw straight to memory, all the bytes of all samples: 83 MB in every picture, and more
  where something is drawn over.
- **A GPU that runs out of room for corners** has to draw what it has and begin again: samples and depth go to memory and
  come back, and then they do need memory. Houses have many corners, so they make that likelier. A Mali has 180 MB for
  the corners of a pass, and past that its driver draws in several goes or loses the device ([Khronos][limits]). What
  others have was not looked up.

## How it is tested

`crates/atlas_gpu/tests/depth.rs` draws walls: before each other, through each other, 5 cm apart in 5 km, closer than
10 cm, along a street, from behind, in every order, with what is behind all of them before, between or after them.
Each of the four samples of every pixel has to show the wall that a ray through it meets first, worked out
in `f64` from where the walls are. That found something: where two walls go through each other, SwiftShader compares
how far away they are beside the sample, on the other side of the pixel's middle ([drivers](../DRIVERS.md)). So a test
asks a driver once whether it does, and then expects that of it.

`tests/e2e/tests/depth.rs` asks for everything else. Ten pictures (day, night, Moon, a planet with its glare,
stars, northern lights, land, lines, names, light and shadow on the ground) on all four outputs are the same with
depth as without, to the last bit. Where there are points of light a few pixels at the edge of their triangles may
differ by less than anybody sees, and how much less was reckoned before. The journal of all that a driver is
told shows that nothing changes for frames without depth, that the pass, the images and the programs are what is
said above, and that nothing is used before it is ready or after it is gone. Every call that depth consists of
fails once, on no display and in a window: what is missing then is memory, and other frames are still drawn; or it
is the end, as for all other parts. And land, names, relief, depth and sizes come and go in 300 steps, each picture
the one that an engine draws that never had anything else. A display that is turned, and a window whose size the
surface learns late, are Android's (`tests/e2e/tests/turned.rs`).

Mesa's driver for the CPU runs a program once for each sample if it reads what an earlier part of the pass left, as
the globe's reads the mask, and tells it where the sample is instead of the middle of the pixel ([Mesa][gather]).
The picture is as good, but another one. So there the tests hand over programs that take the middle
themselves (`tests/e2e/src/middle.rs`).

## Known flaws

- **No GPU has drawn this yet.** All of it is right on a driver that is a CPU. What it costs on a phone has to
  be measured there: how much four samples cost where only one is needed, whether drivers keep the parts in one
  go, and whether they stay in tiles at all.
- **A driver may do the globe's work four times.** Mesa's for the CPU does, with land in the picture (see above).
  Vulkan does not ask for that. Whether a phone's does has to be measured: the globe is by far the dearest part.
- **With land in the picture two images are resolved in one pass**: the mask at the end of the first part, and the
  picture at the end of the last. On Mali, resolving more than one fails, says [Dawn's list][dawn] of what is wrong
  with drivers. It means two in one part. Whether two parts are different a phone has to say.
- **All or nothing.** One house at the horizon and the whole picture has four samples.
- **Edges are the mean of what the screen gets**, not of the light. Half of a white wall before a black sky is
  half of the numbers, and that is a fifth of the light. That is how the hardware does it, and how nearly
  every picture with four samples looks.
- **In a pixel at the edge of a house the globe's program may stand where no part of the pixel shows.** It finds
  its place from the middle of the pixel, also when only a corner of it is not covered.
- **The first frame in which something stands makes the images.** Where a GPU has no memory that takes no place
  (or a driver does not say so) it waits for as much as is reckoned above. How long that takes on a phone is not
  known.
- **Without room for the images nothing stands**, until somebody says that there is room again. There is no smaller
  way to draw it, with one sample or half the size.
- **The programs that a frame needs are twice as many** when frames with and without houses follow each other,
  and they share the room for 34.

[arm]: https://documentation-service.arm.com/documentation/101897/0304?lang=en&rev=0304-10
[img]: https://docs.imgtec.com/performance-guides/graphics-recommendations/html/index.html
[tu]: https://fuchsia.googlesource.com/third_party/mesa/+/main/src/freedreno/vulkan/tu_pass.cc
[kgsl]: https://raw.githubusercontent.com/torvalds/linux/master/drivers/gpu/drm/msm/adreno/a6xx_catalog.c
[limits]: https://docs.vulkan.org/samples/latest/docs/memory_limits.html
[gather]: https://fuchsia.googlesource.com/third_party/mesa/+/main/src/compiler/nir/nir_gather_info.c
[dawn]: https://raw.githubusercontent.com/google/dawn/main/src/dawn/native/vulkan/PhysicalDeviceVk.cpp
