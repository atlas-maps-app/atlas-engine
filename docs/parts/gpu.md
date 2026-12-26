# GPU objects (`atlas_gpu`)

The only crate that creates or destroys Vulkan objects. Chooses a device
(discrete > integrated > virtual > CPU), creates one graphics queue, and
offers exactly the object kinds the engine needs. Every allocation and every
object is counted (`GpuMemStats`).

Vulkan 1.1 is the baseline (the shaders are SPIR-V 1.3): an older loader or
device is refused with `GpuError::VulkanTooOld`, not handed a shader it
cannot take.

## Safety boundary

Vulkan checks nothing: a stale, foreign or doubly destroyed handle, an
unknown enumerant or a size beyond a limit is undefined behaviour. So the
interface is split by what a caller could get wrong:

- **Safe functions take plain numbers and check them first.** Formats must be
  ones this crate knows and the device can render to; image and buffer
  usages must be known bits; sizes must be non-zero and within the device's
  limits (`DeviceInfo::max_target_dimension` is the smallest of the image,
  framebuffer and viewport limits, and the image format is asked for its own
  limit as well); an image must be of use as more than a source or target of
  copies, since every image here gets a view; push-constant ranges must be
  whole words within `maxPushConstantsSize`; no buffer may be larger than the
  device's memory, no allocation larger than its heap, and there are never
  more allocations than the device allows. A request that fails a check that
  needs no driver causes no Vulkan call at all.
- **Every function that takes a raw handle, or data the driver trusts
  blindly, is `unsafe`** and states what the caller guarantees: all
  `destroy_*` and everything built from other objects (framebuffers, views,
  pipelines, swapchains). The programs of a pipeline go in with it, as SPIR-V
  (which no driver validates), and by no other way; the modules made of them are
  gone again when `create_screen_pipeline` returns.
- **`Gpu` has no public field**, so safe code cannot swap a handle under the
  safe functions. Commands for hot paths are reached through `Gpu::fns()`;
  calling one is `unsafe` by its type.
- **A `SurfaceSource` that names a native window can only be made by
  `unsafe` code** (`SurfaceSource::metal`, `::android`), which vouches for
  the pointer; `SurfaceSource::HEADLESS` is a safe constant.
- **Waiting can fail**, and then says so: `wait_idle` returns an error unless
  the device is idle or lost, and nothing that may be in use is destroyed on
  the strength of a wait that failed.
- **The Vulkan library is an exception.** Opening one runs its code; whoever
  names a library to `Gpu::new` trusts it like the program itself. It is a
  safe function all the same, as loading a plugin by name commonly is. A
  bundled program cannot be told to open another one (`docs/DRIVERS.md`).
- **A `Gpu` that still has children when it is dropped leaks its device**
  instead of destroying it (which would be undefined behaviour). Debug
  builds panic there, release builds leak silently; the tests count
  creations against destructions at the driver, in either kind of build.

`tests/e2e/tests/soundness.rs` holds this in place:
`e2e_raw_handles_enter_the_gpu_crate_only_through_unsafe_functions` reads
this crate's source and fails for a safe public function that takes a handle,
a pointer or a structure carrying one, and for a public field in `Gpu`;
`e2e_the_gpu_crate_refuses_what_vulkan_would_not_check` calls the safe
functions with hostile values and requires a refusal without a Vulkan call.

With a `SurfaceSource` it also creates the `VkSurfaceKHR` (headless, Metal or
Android), picks a device whose graphics queue can present to it, enables
`VK_KHR_swapchain`, and offers swapchains, image views for their images, and
semaphores. Without one, no surface extension is enabled. A failed start-up
unwinds: whatever was created (device, surface, instance) is destroyed in
that order. If the driver does not even provide `vkDestroyDevice`, device
and instance are leaked rather than destroyed in the wrong order.
`tests/e2e/tests/start_up.rs` lets every call of a start fail in turn, and every
command be missing, and requires exactly that.

Which device is used, and which extensions are enabled, is decided by
functions that see only what the devices report (`choose_device`,
`instance_extensions`, `device_extensions`), tested on tables: this machine has
one device, with one queue family. The best device wins that has Vulkan 1.1, a
queue that draws (and presents) and the swapchain extension; if there is none,
the error names the reason that helps most.

Handles the macOS portability cases: enables
`VK_KHR_portability_enumeration` when the loader offers it and
`VK_KHR_portability_subset` when the device does (MoltenVK). Conformant
drivers such as KosmicKrisp need neither. On a phone it enables `VK_GOOGLE_display_timing` where the device has it, and goes on
without where it has not.

Memory comes from the first type that fits and is of the ordinary kind:
protected memory and AMD's coherent, uncached and RDMA types need features that
nobody enables, and are never chosen. Images that are worth nothing outside of a pass
ask for memory that takes no place until it is used (`LAZILY_ALLOCATED`), which GPUs
that draw in tiles offer.

## What layers are drawn with (`layer.rs`)

Made when the first layer needs it, and only then are its commands loaded:

- a **buffer of numbers** for vertex shaders, filled once, when it is made;
- a **mask**: an image that counts how often areas go around each of four samples of a
  pixel (the smallest format with a stencil that the device can draw to), one that says
  which samples are inside, and one with the mean of each pixel's samples;
- an **image for lines**, only for layers with lines in them: two numbers for a pixel, one for
  each kind of line, and of all that is drawn there the largest stays;
- a **pass in two parts**: the first makes the mask, the second draws to the target and
  may read the mask of the pixel it is at. Or in three, with one between them that draws lines.
  They are ordered pixel by pixel, not picture
  by picture, so that a GPU that draws in tiles need not finish the first part of the whole
  picture before it begins the second;
- pipelines that count and that paint what was counted, one that draws lines, and the one
  descriptor set with the buffer, the mask and the lines in it.

[Names](names.md) have a buffer and a descriptor set of their own, which consists of nothing else,
and pipelines whose colours go over what is there (`create_over_pipeline`). So have [stars](stars.md), but the
globe's program reads theirs in the vertex stage, as the second of two sets: the first one is the land's, or a
place where nobody binds anything (`create_joint_layout`). Where there are
[points of light](planets.md) the brightest of all that is drawn on a pixel remains
(`create_brightest_pipeline`). For both every target has to allow blending, and one that does not is
refused (`UnsupportedFormat`). The specification asks every device for that in all formats here but
one, `A2R10G10B10`, and a window whose surface offers others takes one of those.

## One program for a whole flight

What is out of sight is not drawn, and the GPU's program does not know of it: it is as if there
were none in the world. In flight that would mean another program whenever the first ice, the last river
or any land comes into sight and leaves it. To make one takes a phone 50 to 300 ms, by what
[others have measured](../PHONES.md#findings-the-most-important-first), and the picture that needs it
waits. Three times around the Earth and from pole to pole, 200 km up, took 9 of them at one tier, and 16
with an aurora.

So a frame in motion (`Scene::in_motion`) has the program and the pass for all on the ground that is on
and that there are data for, whether it is in sight or not. That is one program for each tier, and the same
for all of them if the air comes out of [a table](atmosphere.md#the-table). An aurora
that would not show is still left out: where every pixel works it out it is more work than all the rest
([pace](pace.md#the-phone)), and [an image of it](aurora.md#out-of-an-image) is a pass more. What a program with it takes where
there is none nobody has measured. So with it there is one more for each tier, or one for all of them and one that
fills the image. What is switched off is in none of them.

**At rest** a desk has the program for exactly what is in sight, and so has a picture that goes to a file.
A phone keeps the one of its flights. (Until 2026-12-24 it did not, and so made one after the other just
when a finger had left, and the next stroke waited.) The one for what is there would save at most 34 of
some 580 instructions for a pixel, which is 6 %: on the weak one of the phones that are only computed 1.4 ms
of a picture that comes every 3 s. As long as northern lights are in sight there is no rest anywhere: they
move, and the program is that of a flight.

**The picture is the same.** Drawn were 54 views both ways, each just before or after something on the
ground came into sight or left it, 36 of them with light and shadow. At most 61 of 64,000 pixels are
off, by one step of 255. So nothing jumps when a flight ends on a desk and the program for exactly what is
there takes over. (Where a flight has the best tier already, given with `--tier` or reached by the
controller, its last picture stays on show until the sun has moved.)

**What it costs.** So many instructions of `globe.frag` can run for a pixel, all sides of all branches, and
each counted once (the Moon, the planets and the stars take 247 more in each):

| on the ground is in sight | at rest | in motion |
|---|---:|---:|
| land, lakes, ice, rivers and borders | 580 | 580 |
| land and ice | 570 | 580 |
| land and borders | 565 | 580 |
| land | 560 | 580 |
| nothing, as over an ocean | 546 | 580 |

The air is out of [a table](atmosphere.md#the-table) here. Where a pixel goes through it by itself there are
72 more in each, and some of them run 6 to 40 times. That is what the phones that are only computed are
reckoned with, and for the ground they take the same for every pixel, whatever is in sight
([pace](pace.md#the-phone)). What is drawn is the same, too, but that the pass has the images for the land
where there is none, and for lines as well, and that no part of it is without something to draw: one
triangle over the whole picture where no land is in sight, and one that covers nothing
[where no line is](lines.md#budget-asserted-by-tests). How much time a phone takes for all of that is not
known. Its log will say what these programs take, for `--measure` flies with them.

## Measured and not taken yet

**Programs made in the background.** A program for the GPU is made when it is first needed, and that
picture waits for it. This happens in flight as well: an aurora or the first name comes into sight, or
the controller takes another tier. Another thread could make them, while what is there already draws the
picture without the part that is missing. A rough version of that was built to measure it, and is not in
here.

What one more program costs with the only driver here (SwiftShader, 960 x 600), in milliseconds of all
threads together, the least of five:

| | in `vkCreateGraphicsPipelines` | in all, up to the end of the first picture |
|---|---:|---:|
| the globe alone, tier 1 | 3.5 | 52 |
| with an atmosphere, tiers 1 to 4 | 7 | 72 to 82 |
| with an aurora, tiers 1 and 4 | 14 | 149 to 162 |
| the first name | 4 | 62 |

A thread hides what is in the call, which are 4 to 14 of 52 to 162 ms here. The rest of the work this
driver does when something is first drawn with the program. For so little the thread, and frames
that are drawn by another program than their own, are not worth it (`atlas` would grow by 4 to 17 KB).

What drivers of phones do nobody has measured with this engine. Their log says it: each line of
`--measure` ends with how many programs were made, how long the calls took and how long the longest
picture was there ([android](android.md)).

- If the calls take long, longer than a picture may, a thread hides them, and this should be built.
- If the calls are short and the longest picture is not, a thread hides nothing. Then something that
  nobody sees has to be drawn with each program beforehand.
- If both are short there is nothing to hide.

**Programs made while nothing moves.** One after the other, on the same thread, before a flight needs
them. That was built, too, and measured on the phones that are only computed, on which one program takes
150 ms ([pace](pace.md#how-long-to-wait-at-rest)):

- All that a flight may need, two for each tier, from the first picture on: then the first picture of a
  movement comes 9 to 25 ms later on average, for sometimes one is just being made when a finger begins
  to move. And most of them are for nothing, because none of these phones gets beyond tier 0.
- Only what the present tier may need, and only one in each rest, after the best picture. It saves one
  stop in a flight towards northern lights, if that begins after a second of rest: the longest one takes
  150, 333, 183, 89 and 50 ms, not 217, 317, 233, 178 and 150. (On the second of the five, the weak one with
  the larger display, it is longer.) In the eight flights as they are it neither costs nor saves anything.

So it is not in here, and neither is the version that these numbers are from. For what is on the ground a
phone has [one program](#one-program-for-a-whole-flight). And the pictures that light and shadow come with,
85 or more, are drawn as in flight: while they come the controller finds its tier, and the programs up to
there are made. Whether that is over before people touch the screen nobody has watched.

Whoever knows what will come in sight need not wait for the answer: `Engine::prepare` makes the programs
for a frame that is not drawn yet, while nobody waits for a picture ([depth](depth.md)).

## Images on the faces of a cube (`cube.rs`)

For what lies on the whole globe and is read in the direction that a pixel looks in. Made when it is
needed for the first time, and only then are its commands loaded:

- an **image** of six faces with all their smaller copies, the mips, down to a single texel. A texel
  is two signed bytes. The specification asks every device to read that
  [between its texels](https://docs.vulkan.org/spec/latest/chapters/formats.html#features-required-format-support),
  and to have [faces of 4096](https://docs.vulkan.org/spec/latest/chapters/limits.html#limits-minmax);
- **descriptor sets**, each with a sampler of its own. The first reads all mips, the second all but the
  largest, and so on. The image is filled while it is in use, small mips first, and a frame binds the
  set for what is there: programs need not know, and cannot read what nobody has written. As long
  as that goes on, the image has the layout `GENERAL`, because a set names one for all mips that it
  leads to. With the last copy it gets the one that is best for reading, once and for all;
- what **programs** find it with, as their third set, after the land's and the stars' (`create_cube_layout`). Where a
  program has no land or no stars the layout says that there could be another cube, and nobody binds one. It must not say
  that there is nothing: drivers of Adreno 5xx crash on that ([drivers](../DRIVERS.md#known-of-phones-drivers));
- the **copies** of squares of texels into it, `record_squares`. These are the only commands that are
  recorded here and not in the engine: where a square may go, which layout the image has then, and
  what has to wait for what, all follow from how it was made. They belong before the pass, which on
  a GPU that draws in tiles must not be broken up.

`crates/atlas_gpu/tests/cube.rs` holds what a program reads against a reference in `f64`, which is
written from the specification's table of the six faces and from how it says texels are mixed: in all
directions, across edges and corners, in every mip and between them, also while the image is being
filled. The limits are the specification's too: a device may find a place and a mip to 1/16.

## Tables that a pass fills (`table.rs`)

The [air](atmosphere.md#the-table) has one, and another one for the light of the Moon: three small images each, which a pass
of its own draws to, all at once, and which the globe's program then reads between their texels, as the fourth of its
descriptor sets. [Northern lights](aurora.md#out-of-an-image) have an image beside them, with a pass like theirs, which has room
for a quarter of the picture's pixels and goes when the picture gets another size. It does not need the tables: without air there is only the image, and
neither a table nor the pass that fills one (`create_tables` makes what leads to them, `add_table` and `add_beside` what is there). These are the only images that one pass draws and another one reads. Two rules of the pass say who waits:
whoever fills a table for all who still read it, and whoever reads it for who fills it, fragments for fragments. Their
format, four half floats, is one that every device can draw to and read in this way.

A device has to have room for [four sets](https://docs.vulkan.org/spec/latest/chapters/limits.html#limits-minmax) at a time
and no more: land, stars, slopes, and these. So both tables are in one set, and the image of northern lights as well. The second table
comes while frames are in flight
that read the first, and a set must not be written then. So there are two: one leads to the first table in both places,
and one to both of them. Of each there is a second one, for a picture with northern lights: these are written when there is an
image, and the engine waits for all frames before it gives one up. (In the others the first table is in its place, too.) And a fifth
is for a picture with northern lights and without a table of the air: it leads to the image in every place, and is written when the first
such picture comes. Where a program has no land, no stars or no slopes, its layout says that there could be one image,
and nobody binds one. (A cube's layout says there that there could be another cube. Four times the six images of these sets
would be more than the 16 that every device can read in one stage.)

The tests' watch over the order of commands knows images that are read with a sampler: nobody may read one that has never
been written to (`e2e_what_programs_sample_has_been_written_before`).

## What things are drawn with that stand (`depth.rs`)

Two images with four samples for a pixel, of colour and of depth, and passes whose last part draws to
them ([depth](depth.md)). They are the passes above but for that: `make_masked_pass` makes both kinds.
A pipeline says with `ScreenPipelineDesc::deep` for which kind it is, and `create_standing_pipeline` makes
one for what stands: it is drawn where nothing is closer, and hides what is farther away.
`crates/atlas_gpu/tests/depth.rs` draws walls with it. `check_depth` asks the device whether it can draw to depth
in 32 bits of float. Vulkan promises that or 24 bits in equal steps. With these a depth that begins 10 cm before the
viewer (`atlas_frame::NEAR`) would be 60 cm coarse at 1 km and 15 m at 5 km.

[Buildings](houses.md) are the first that have numbers for the corners of their triangles, so that a
corner that several of them share is worked out once. `create_mesh_buffer` makes one buffer for corners
and numbers. It is bound twice, as what the vertex program reads and as the numbers of indexed draws.
Their pipelines (`create_standing_pipeline`) leave out what is seen from behind, keep the nearest and
write depth.

[What covers the ground](cover.md) is an image with many places of one size (`create_sheets`), which fragment programs read four
texels at a time, and words that say what is where. Places are filled while frames in flight read others (`record_cells` waits for
those that read the same one, and has the programs wait for the copy). The words are in one buffer, once for each frame in flight,
and whoever binds the set says which copy (`VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC`). So nobody writes what a frame on its way
reads, and the watch over the order of commands knows which part of a buffer that is.
[Photos of the ground](photos.md) are the same with a colour in each texel (`CellKind::Colour`): the GPU makes light of it and mixes the four texels around a place by itself. They
are at places of their own in a set (5 and 6, beside 3 and 4), so that a program can have both.

## Known flaws

- One `VkDeviceMemory` per resource. Fine for the sixteen there are with land, lines, names, stars, relief (whose
  tiles are all in one image), [what covers
  the ground](cover.md) (an image and two buffers) and a table of the air, three more by moonlight, one with northern lights, the two of
  depth and the one of buildings; a sub-allocator is needed before there are images or buffers that come and go.
- One mask for all frames in flight, and one image for lines. Each frame waits until the one before
  has done with it, which it would have to on the way to one queue anyway.
- The validation layer watches the tests only when somebody asks for it (`xtask validate`,
  `docs/TESTING.md`), with a CPU driver behind it. What programs do on the GPU it does not see
  there.
- No implementation older than 1.1 is available to run against. A device that
  says so is played by the tests; for a loader that says so only the version
  comparison is tested.
- That the queue and the command pool use the family of the device's queue is
  tested for family 0 only, the one family there is here. (What the device is
  made with is tested for another.)
- The `unsafe` rule is checked by reading the source text, not by the
  compiler: it would miss a handle hidden behind a type alias or a generic.
- Extension names are compared inside the driver's fixed-size array, but the
  count of extensions and devices is taken as the driver reports it.
- Requests no device features and no extensions beyond portability; feature
  and limit negotiation (and the "adaptive" device tiers built on it) are
  not written yet.
- No pipeline cache object (`VkPipelineCache`) and no on-disk cache: first
  use of a pipeline compiles it, and that picture waits (see above).
- Device loss is reported as an error; there is no recovery path.
