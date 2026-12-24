# Depth (`depth.rs` in `atlas_gpu` and in `atlas_engine`)

What things are drawn with that stand on the globe and hide what is behind them. The globe itself needs
no depth: every pixel finds its own place on the ellipsoid, and names go over everything. Houses do
([buildings](buildings.md)), and so will the ground once it has a surface.

It is an option of a frame. `Frame::deep` says that something stands in this picture. Without it a frame is
drawn as if there were no such thing as depth, in every word that the driver is told.

## How it works

- **The last part of the pass** (the only one without land, the one after the mask and the lines with land)
  draws to two images with four samples for each pixel, one of colour and one of depth. At the end the
  target gets the mean of the four colours. Both are cleared in the pass and forgotten after it, so a GPU
  that draws in tiles never needs memory for them.
- **Depth is reversed**, in 32 bits of float: 1 right before the viewer, 0 infinitely far away. A float has
  its finest steps near 0, and the inverse of a distance has its coarsest there, so the steps are nearly
  the same part of a distance everywhere. There is no far plane.
- **The globe's program does not change, and neither do its packets.** Its triangle lies at depth 0,
  infinitely far away, and is drawn where nothing is closer (`GREATER_OR_EQUAL`), without writing depth. What
  stands is drawn before it. So the program that is by far the dearest runs only for pixels of which
  something is still to be seen. It runs once for a pixel, not once for a sample.
- **Sun, Moon, stars and aurora** are part of that program or are drawn as it is, so all of them are behind
  whatever stands.
- **Names** are drawn last, without a test, over everything as before.

A place in the picture where nothing stands gets the same colour in all four samples, so the mean is that
colour to the last bit.

## What exists when

| | |
|---|---|
| engine without depth, as it starts | nothing |
| `Engine::set_depth(true)` | nothing yet. It only asks whether the device can draw to such an image. One that cannot refuses, and has no buildings |
| the first frame in which something stands | a pass for frames like this one (without land, with land, with lines), the two images, a framebuffer for each image of the target, and the programs once more for this pass |
| 60 frames later without anything that stands | the images and the framebuffers are gone. Pass and programs stay: these are what takes time to make |
| `Engine::set_depth(false)` | nothing |

**`Engine::prepare(&frame)`** makes what a frame like this one needs and draws nothing. The driver compiles
programs for a time that nobody can promise, far longer than a frame lasts. So whoever knows what
will come in sight asks for it while no picture is waiting: after loading, or before the first house is
there. It is not only for depth: it works for whatever a frame can have. It never makes more programs than
there is room for beside those of the last frame, so a program that is needed is never lost to one that
might be.

## Budget

- A frame in which nothing stands: no call, no byte and no object more than before.
- A frame in which something does: the same draws, corners, bytes and programs bound as without, and what
  stands. Nothing is made and nothing asks for memory after the first one.
- Memory where a GPU does not draw in tiles: 4 x (bytes of a pixel + 4) for each pixel. That is 32 bytes for
  8 or 10 bits a colour, and 48 for halves. For 3456 x 2234 pixels it is 247 MB, and for 1440 x 3120, a large
  phone, 144 MB. Where a GPU does, it is 0: the images ask for memory that takes no place until it
  is used.
- Memory of a tile on the GPU: 16 bytes of colour for a pixel in 8 or 10 bits (32 for halves), and 16 of depth.
  An older Mali has 16 bytes for colour ([Arm][arm], "Multipass rendering"), so it still draws tiles of full
  size. With halves it does not, but no phone is asked for these: they are for programs that go on with the
  picture.

## How it is tested

`tests/e2e/tests/depth.rs`. Ten pictures (day, night, Moon, a planet with its glare, stars, northern lights,
land, lines, names, light and shadow on the ground) on all four outputs are the same with depth as without,
to the last bit. Where there are points of light a few pixels at the edge of their triangles may differ by
less than anybody sees, and how much less was reckoned before. The journal of all that a driver is told shows that nothing changes for
frames without depth, that the pass, the images and the programs are what is said above, and that nothing
is used before it is ready or after it is gone. Every call that depth consists of fails once: what is
missing then is memory, and other frames are still drawn; or it is the end, as for all other parts.
And land, names, relief, depth and sizes come and go in 300 steps, each picture the one that an engine draws
that never had anything else.

## Known flaws

- **No GPU has drawn this yet.** All of it is right on a driver that is a CPU. What it costs on a phone has to
  be measured there: how much four samples cost where only one is needed, and whether drivers keep the
  three parts in one go. (Mali does not join parts with different numbers of samples, and the lines in
  the middle have one: [phones](../PHONES.md).)
- **With land in the picture two images are resolved in one pass**: the mask at the end of the first part, and the
  picture at the end of the last. On Mali, resolving more than one fails, says [Dawn's list][dawn] of what is wrong
  with drivers. It means two in one part. Whether two parts are different a phone has to say.
- **All or nothing.** One house at the horizon and the whole picture has four samples.
- **Edges are the mean of what the screen gets**, not of the light. Half of a white wall before a black sky is
  half of the numbers, and that is a fifth of the light. That is how the hardware does it, and how nearly
  every picture with four samples looks.
- **In a pixel at the edge of a house the globe's program may stand where no part of the pixel shows.** It finds
  its place from the middle of the pixel, also when only a corner of it is not covered.
- **Too little memory for the images** is an error of that frame (`NoTarget`), as it is for the land's. The
  caller draws without what stands. The engine tries again with every frame that asks for it.
- **The programs that a frame needs are twice as many** when frames with and without houses follow each other,
  and they share the room for 32.

[arm]: https://documentation-service.arm.com/documentation/101897/0304?lang=en&rev=0304-10
[dawn]: https://raw.githubusercontent.com/google/dawn/main/src/dawn/native/vulkan/PhysicalDeviceVk.cpp
