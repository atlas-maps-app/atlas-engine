# Phones: what their GPUs will do with this engine

**Read and reckoned, not measured: but for the logs of [one phone](#what-the-first-phone-said) and [another](#what-the-second-phone-said) no number here comes
from a phone.** This engine draws the Earth with Vulkan, for phones first, but nearly all that is known of it comes from drivers that draw with the CPU. This
page speaks of commit a209576. It was written on 2026-12-24 from the engine's code, the guides of those who make GPUs, and the source of open drivers. **(r)**
marks what is reckoned here, and may be off by a factor of 2. A title in quotes after a guide is that of a page in it. What [compilers](#what-compilers-say)
for such GPUs make of the engine's programs came later on the same day.

**How a picture is made:** in one render pass of two or three parts (subpasses). The first counts the land in the stencil, four samples to a pixel, and paints
a *mask*: how much of a pixel is land or ice. The second, if any are in sight, draws rivers and borders. The last runs the globe's program for every pixel:
ground, light and air. Names go on top. Air and northern lights have four *tiers*, 0 (cheap) to 3 (good). In motion a controller picks one by GPU times.

## The example, and what it can afford

Cheap phones count most, so all times are for one of them: Arm Mali-G57, 2 cores, 950 MHz. By Arm's data sheet (seen in search results only) a core does 64
operations in 32 bits per cycle, where [a multiply-add counts as two][fma]. The budget is clock x cores / pixels per second, of which 85% can be had
([Unity][unity], after Arm). For 60 pictures a second that is **10 cycles per pixel** at 1080 x 2400 and 23 at 720 x 1600. The globe's program needs this, with
land, by day, if air fills the picture (counted on both sides of every branch; fewer cycles if a compiler joins multiplications with additions):

| tier | numbers worked out per pixel | cycles per pixel (r) | ms at 1080 x 2400 (r) | ms at 720 x 1600 (r) |
|---|---:|---:|---:|---:|
| without air | 371 | 7 to 12 | 9 to 16 | 4 to 7 |
| 0 | 1,727 | 31 to 54 | 43 to 74 | 19 to 33 |
| 1 | 2,941 | 56 to 92 | 77 to 125 | 34 to 56 |
| 2 | 5,035 | 95 to 157 | 130 to 215 | 58 to 95 |
| 3 | 14,931 | 275 to 467 | 375 to 640 | 167 to 283 |

Since then a formula says how deep the air is on the way to the sun, where every step along the ray went there in 2 to 8 steps of its own
([atmosphere](parts/atmosphere.md#the-way-to-the-sun)). Of the numbers in the table the air had 1,402, 2,674, 4,868 and 15,236 when it came, and 1,231,
1,927, 2,971 and 7,147 with the formula. Now a pixel finds its air in [a small table](parts/atmosphere.md#the-table) that is filled before the picture: 226
numbers and three reads, in every tier. So the table says 597 now, 11 to 19 cycles in the example (r).

## In short

- The picture is put together the way these GPUs want it. Most of what their makers ask for is there.
- The air is what keeps a cheap phone from 60 pictures a second: at 1080 x 2400 even tier 0 takes 3 to 5 times the budget. Findings 1 and 2 matter most.
- The parts of the pass are hardly merged anywhere. That is 6 bytes more per pixel and picture: worth measuring, but no disaster.
- On Mali two programs needed more numbers at a time than there are registers: that for lines, and the globe's with northern lights. Memory then took 3 to
  45 times as long as all else, by [Mesa's compilers](#what-compilers-say). Both are mended.
- What is known least is how good the drivers of cheap phones are (3, 12, and the table of driver bugs).
- On a phone, in this order: the two tests named in 12, the pictures of all other tests, GPU times (4), tiers (1), then the rest.

## What the first phone said

On 2026-12-24 a phone ran Atlas for the first time. It started within a second, showed the Earth, and followed a finger for five minutes. But dragging lagged.
It has a Mali-G710 (driver 0xd803000, Vulkan 1.4.343) and a display of 1440 x 3120 pixels at 120 Hz, shows pictures in turn (`FIFO`), and wants five images at
the least.

| what was in sight | the GPU's time for a picture |
|---|---:|
| in motion, at tier 0: all of the globe, from above 6,000 km | 7 to 10 ms |
| ground that filled the screen | 20 ms |
| the same at the edge of northern lights | 26 ms |
| under them | 50 ms, up to 64 |
| at rest, at tier 3 | 111 to 162 ms, half of them more than 135 |

**That was an older version** (before commit 1f8cf6f3). This has come of its log, and **none of it has been measured on a phone yet**:

| what it did | what it does now | by reckoning |
|---|---|---|
| It drew tier 3 as soon as a finger lay still, 150 times in 318 seconds. Whoever dragged on waited for that | It does so when no finger has been there for 0.3 seconds ([pace](parts/pace.md#how-long-to-wait-at-rest)) | nobody waits for it in the middle of a drag |
| It looked where the finger is, and then waited for the GPU | It waits first ([pace](parts/pace.md#how-old-the-input-is)) | where a picture takes 20 ms it is seen 38 ms after the program has looked, and not 53 |
| It drew each of 4.5 million pixels, and worked out the air anew for each | It draws as many in flight as the GPU does in time, down to a quarter of them, and enlarges the world: names have all of them, and so has all else at rest ([pace](parts/pace.md#what-chooses-the-scale)). (For a day it was 1080 across at the most, always.) The air is read from [a small table](parts/atmosphere.md#the-table) | by day 672 numbers for each pixel instead of 1,677 |
| Under northern lights every pixel followed its ray through them, with 4 samples on each side of the lowest point in motion and 18 at rest | They come [out of an image](parts/aurora.md#out-of-an-image) that a picture fills first, with fewer texels and more samples | if they filled the screen, 150 to 1,140 numbers for a pixel, and not 1,500 to 3,100 in motion and 5,100 to 10,300 at rest |
| It began a picture as soon as one of the five images was free. With less to draw all of them would have been full | It begins one when no more than one finished picture waits. The display tells when it has taken them ([pace](parts/pace.md#how-old-the-input-is)) | where a picture takes 5 ms it is seen after 25 ms, and not 45 |

Its log now also says how long after the finger was there a picture was seen. That is a little more than these numbers, for the program learns
of a finger [some milliseconds late](parts/android.md#known-flaws).

## What the second phone said

Later that day another phone ran it, with a GPU of another family: a PowerVR D-Series DXT-48-1536 (driver 0x6a5136, Vulkan 1.4.344) and a display of
1344 x 2992 pixels at 120 Hz. That, too, shows pictures in turn and wants five images at the least. Its log is short, a start and 15 seconds of dragging. It names no
error, and only a look at the screen could say whether the pictures were right. It is of **an older version, too**, without anything of what the first log has changed.

| what was in sight | the GPU's time for a picture |
|---|---:|
| in motion, at tier 0: all of the globe at the start, and ground from 7 km above it | 4 to 9 ms, mostly 6.5 |
| in motion, at tier 1: from 560 to 4,300 km above Antarctica and the sea around it | 10.5 ms, up to 15 |
| the same from above 5,600 km | 7.5 to 9.5 ms |
| at rest, at tier 3 | 34 to 58 ms, half of them more than 48 |

**It lagged for the same reason.** 79 times in those 15 seconds a finger held still for one picture. Then the best one was drawn, and the next one came 48 ms later:
21 pictures in a second, where the GPU had time for ninety. So the first row of the table above is the mend for this phone as well.

## What the second phone said the next day

On 2026-12-25 the same phone ran a version that has all of that, for eight minutes, and measured itself three times (`MEASURE IT` in the
[debug package](parts/debug.md)). These are the first times of a phone for the table of the air and the image of northern lights. A picture had 1080 x 2404 pixels.
In milliseconds of the GPU, without waiting for the display:

| what was in sight | out of the table and the image | worked out by every pixel, tiers 0 to 3 |
|---|---:|---:|
| all of the globe | 1.6 to 2.3 | 1.8, 2.2, 2.8, 5.2 |
| Europe from 4,000 km | 2.5 | 4.0, 5.5, 7.6, 16.4 |
| Finland from 20 km, with the horizon | 1.9 | 3.7, 5.2, 7.3, 16.1 |
| northern lights from 400 km, with the horizon | 3.8 to 4.2 | 9.4, 12.0, 15.9, 28.1 |
| the same without the lights | 1.5 | 3.6 at tier 3 |
| the lights without any air | (there was no image without air) | 9.0, 11.5, 15.1, 25.8 |
| the same without the lights | 1.2 | 1.2 |

- **So the table and the image are worth it on a phone as well.** Where the ground or the sky fills the picture they take half of tier 0's time, and have the
  picture of tier 3 or a better one. Northern lights cost 2.5 ms, and 6 to 25 where every pixel works them out.
- **While it waits for the display** (60 pictures a second) the GPU's clock goes down, and the same pictures take 5.0, 7.8, 5.7 and 12.3 ms of 16.7.
- **The first picture came after 460 ms**, 229 of them for 13 programs. Another program, when a part goes on or off, takes 45 to 200 ms, once.
- **It showed something wrong**, and that is the first bug of a driver that this engine has met itself: blocks of one colour over northern lights that every pixel
  works out ([drivers](DRIVERS.md#known-of-phones-drivers)). They were there with the air switched off, for the image came only with the air. It does no longer, and
  on this maker's GPUs there is one from everywhere.

**To read an older log beside a new one:** until 2026-12-25 a phone that measured itself wrote four lines, tier 1 to 4, for Europe, Finland and the northern
lights. With the air out of a table these are one program, and since then only tier 4 is there, and [three lines with a smaller
world](parts/android.md#the-first-run-on-a-phone). Compare tier 4 only. What an older one says of tiers 1 to 3 there is the same thing measured again: how far those lines are apart
says how much chance is in all of them. (The far view of the globe has its four tiers in both.)

## What has come of this page

| when | what | before | now |
|---|---|---|---|
| 2026-12-24 | five [bugs of drivers](#driver-bugs-that-others-found-held-against-this-code) have nothing to strike at any more, and tests look for all of them | `x == 0` for an unsigned number in three places, five times `pow()`, twice `unpackUnorm4x8()`, lines in sight without land, a set with nothing in it | none |
| 2026-12-24 | with northern lights the globe's program keeps 55 numbers at a time instead of 74, and all of them have room in registers | 148 cycles for a pixel on a Mali-G52, 186 on a G610 | 49 and 15 |
| 2026-12-24 | the program for the corners of lines keeps 50 numbers at a time instead of 81, and all of them have room in registers | 359 cycles for a corner on a Mali-G52, 365 on a G610 | 30 and 8 for where it is, 32 and 9 for the rest |
| 2026-12-24 | the triangles of land begin in the middle of their square, and no longer close to a viewer who is low over the ground | 22.5 cycles for a corner on a Mali-G52, 6.1 on a G610; twice 828 to 996 instructions on an Adreno | 16.5 and 4.5; twice 614 to 750 |
| 2026-12-24 | a formula in place of the steps towards the sun ([atmosphere](parts/atmosphere.md#the-way-to-the-sun)), and a better picture in every tier | tier 0: 1,848 numbers worked out for a pixel by day, without the Moon; tier 3: 15,682 | 1,677; 7,593 |
| 2026-12-24 | the air of a picture out of [a small table](parts/atmosphere.md#the-table): by day nearer to the truth than any tier, at dusk about as near as tier 3 | tier 0: 1,677 numbers; tier 3: 7,593 | 672 and three reads, in every tier; and 13.5 million for the table when somebody moves, as much as 13,500 pixels save at tier 0 |

## Findings, the most important first

Programs (`.vert`, `.frag`) are in `shaders`, `fly.rs` in `crates/atlas_app/src`, `layer.rs` in `crates/atlas_gpu/src`, and what has no path here in
`crates/atlas_engine/src`. If something has been done since, the last line of a finding says so.

1. **The air is worked out anew for every pixel.** Large.
   - **Where, why:** `main` in `globe.frag` marches along the ray, and from each step towards the sun (`sun_depth`). `ATMOSPHERE_TIERS` in
     `crates/atlas_globe/src/lib.rs` says in how many steps, the table above at what cost. Northern lights in sight cost three times all the rest at tier 0.
   - **Remedy:** first, a table instead of the march to the sun, which is 34 to 74% of the count. The way to the sun depends only on the height and the sun's
     angle (but for 0.3%), so the table is made once. That pays if it saves much and neighbours read what is close together ([Imagination][img], "Mathematical
     Look-ups in Textures"). Second, fewer pixels: Android [stretches][swapchain] a smaller picture to the window, [Qualcomm][qualcomm] calls that efficient,
     and 720 pixels across instead of 1080 are 44% of the work. Third, the sky from tables ([roadmap](ROADMAP.md), 3b). Fourth, cheaper northern lights.
   - **Measure:** `gpu_ns` at each tier, from 10 km up towards the horizon, in Android's [fixed performance
     mode](https://developer.android.com/games/optimize/adpf/fixed-performance-mode). Without a phone Arm's [offline compiler][moc] tells the cycles, and
     so do [Mesa's compilers](#what-compilers-say).
   - **Since:** the third. A pixel reads its air from a table of 64 x 96 rays, which a small program fills before the picture if somebody has moved. Where the
     table is off a formula says how deep the air is towards the sun, and the steps along the ray are what is left. And the second: while
     something moves the world has as many pixels as the GPU does in time, and is enlarged ([pace](parts/pace.md#what-chooses-the-scale)). And the fourth: with the table there is
     [an image for northern lights](parts/aurora.md#out-of-an-image).
2. **At rest it is always tier 3, and again every 2.4 seconds.** Large for battery and heat.
   - **Where, why:** `interactive` (`fly.rs`) takes `MAX_TIER` when nothing moves, and again when the sun has moved by 0.01 degrees (`SAME_SUN`). In the
     example that fills 15 to 27% of the time (r), unseen. Early Adreno 6xx drivers hang on too much work at once ([Flutter][flutter], `workarounds_vk.h`).
   - **Remedy:** the best tier that by the controller's times takes less than, say, 100 ms. A new picture only when a pixel would change by a step: 0.01
     degrees are at most 0.00017 of full sunlight, by day less than one of 255 steps (r). **Measure:** GPU load and battery current for a minute at rest.
   - **Since:** tier 3 comes after 0.3 seconds without a movement or a finger, so that fewer strokes have to wait for it, and the first picture is a cheap
     one. How often it is drawn at rest, and what that costs, is as it was, but that nothing is drawn for the sun under a finger. ([window](parts/window.md))
     With the air out of a table tier 3 is the picture of tier 0, and is not drawn at all. Under northern lights it still is, though it is the same picture, too,
     now that they come [out of an image](parts/aurora.md#out-of-an-image).
3. **Phones that are refused, and drivers that others do not trust.** Large for those phones.
   - **Where, why:** `choose_device` in `crates/atlas_gpu/src/lib.rs` asks for Vulkan 1.1. In November 2025 that left out [11% of
     handhelds](https://developer.android.com/about/dashboards). Flutter does not trust Vulkan on Adreno up to 650, PowerVR before CXT, Huawei's own GPUs, and
     Samsung's without Vulkan 1.3 ([list][flutter]: `driver_info_vk.cc`). Many cheap phones have one of these (r).
   - **Remedy:** at the first start, and when the driver's version changes, draw a few pictures of 64 x 64 pixels with every program, compare, and switch off
     what fails. **Measure:** the tests' pictures on one phone each with PowerVR GE8320, PowerVR BXM-8-256, Adreno 610 or 619, Mali-G52 or G57.
4. **The tier hangs on GPU times, which may be missing or wrong.** Large where that happens.
   - **Where, why:** without times `sample_for_quality` (`fly.rs`) learns nothing, and a phone stays at the tier it began with, 2 (`parse_args` in
     `crates/atlas_app/src/lib.rs`): 130 to 215 ms per picture in the example. Times of 0 count (`busy_ticks` in `lib.rs`) and lead to tier 3.
     [Dawn][dawn-times] found times of 0 or far too low inside of a pass on several Android devices, and good ones outside, where this engine takes them.
     [Qualcomm][qualcomm] wants them inside.
   - **Remedy:** a second sign that can only lower the tier: in motion, three pictures in a row more than 1.5 refreshes apart. Throw away times of 0. Start
     phones at tier 0. **Measure:** `timestampValidBits`, `timestampPeriod` and `gpu_ns` beside the profiler of the GPU's maker.
   - **Since:** times of 0 are thrown away, and phones start at tier 0. The second sign is not there. ([android](parts/android.md))
5. **Programs are compiled in the middle of a flight, and not kept.** Medium to large: stutter.
   - **Where, why:** each tier is a program of its own, compiled when it is first drawn (`resolve_pipelines` in `lib.rs`): 50 to 300 ms (r). `create_pipeline`
     in `crates/atlas_gpu/src/lib.rs` uses no cache. With one, 50 ms became 24 on a Mali-G76 ([Khronos][khronos], "Pipeline cache"). Android keeps none for
     Vulkan by itself, and nothing should be created while somebody interacts ([Arm][arm], "Pipeline creation in Vulkan").
   - **Remedy:** all tiers right after the start, on **one** other thread: two at once crash some PowerVR drivers ([PPSSPP][ppsspp], `thin3d_vulkan.cpp`). A
     cache file, dropped when device, driver version or cache UUID change. **Measure:** each `vkCreateGraphicsPipelines`, at the first start and the second.
   - **Since:** `--measure` says how many programs were made for each line, how long that took, and the longest ([measure](parts/measure.md)). In motion one
     program per tier draws all that is on the ground, in sight or not, and one more with northern lights ([gpu](parts/gpu.md)). With tables and images it is the
     same one for all tiers.
6. **When a phone is held sideways, the system turns every picture.** Medium; nothing if held upright.
   - **Where, why:** `choose_pre_transform` in `surface.rs` takes `IDENTITY`. Android calls it a must to draw it turned already
     ([pre-rotation](https://developer.android.com/games/optimize/vulkan-prerotation)): else games lost 1 to 3 ms per picture on a Pixel 4 XL. It also [answers
     "suboptimal"][swapchain] then, and `check_whether_stale` (`lib.rs`) asks the surface for every picture, 0.11 to 0.35 ms by the same page.
   - **Remedy:** `preTransform = currentTransform`, width and height swapped, the camera's right and up turned. Names (`name.vert`, `name.frag`) and the
     pointer must learn which way is up; globe, land and lines take any turn. A Redmi 9A reports the new turn with the old size ([PPSSPP][ppsspp],
     `VulkanContext.cpp`). **Measure:** the same view with and without. `dumpsys SurfaceFlinger` says who turns it.
   - **Since:** done, for names and fingers too. Another size is another surface, so that the old one does no harm. ([android](parts/android.md))
7. **The parts of the pass are hardly merged anywhere.** Medium.
   - **Where:** `create_masked_render_pass` in `layer.rs`. What becomes of it (files: [Mesa](https://github.com/chaotic-cx/mesa-mirror/tree/main/src)):
     - Mali: the mask's part stays alone, for its 4 samples and a stencil that no other part has ([Arm][arm], "Multipass rendering"). The others may merge.
     - PowerVR: probably the same, going by Mesa's driver (`imagination/vulkan/pvr_hw_pass.c`).
     - Adreno: in Mesa's driver all is one, but the resolved mask goes out and comes back (`freedreno/vulkan/tu_pass.cc`). [Qualcomm's][qualcomm] own is not
       known: it wants an image resolved in one part only, and the mask is read in another.
     - Macs (KosmicKrisp): each part is a pass (`vulkan/runtime/vk_render_pass.c`), and all 11 bytes per pixel take real memory, 85 MB at 3456 x 2234.
   - **Remedy:** measure first what [land.md](parts/land.md#tried-and-rejected) rejected by a CPU's times: one part, colour in four samples, the globe drawn
     twice behind a stencil test. Nothing to merge then, but lines need another way. (Its "third form", four samples in all parts, is not enough for Mali,
     which wants one stencil, too.) **Measure:** bytes in Arm's Streamline, "Rendering Stages" in Snapdragon Profiler, `VK_EXT_subpass_merge_feedback`.
8. **Everything is worked out in 32 bits.** Medium.
   - **Where, why:** only what [relief](parts/relief.md) reads from its image is `mediump`, though 16 bits would do for colours, `extinction`, the march's
     sums and all after the exposure in `globe.frag`, and for most of `name.frag`. They are up to twice as fast ([Qualcomm][qualcomm]; [Arm][arm], "Minimize precision"), but gains are hard to guarantee
     ([Khronos][khronos], "16-bit arithmetic"). Here perhaps 10 to 20% of the globe's time (r).
   - **Remedy:** `mediump`, on floats only, and for a varying in both stages: some drivers err otherwise ([ANGLE][angle]). Rays, places, heights, phases and
     light before the exposure stay at 32 bits, on PowerVR also sin, cos, pow, log ([Imagination][img], "Demystifying Precision"). **Measure:** `gpu_ns`.
9. **An image too many, an old camera, and a new time limit for every picture.** Medium.
   - **Four images** (`choose_image_count` in `surface.rs`): one more than the minimum, which is 3 on Android 13. Arm and Qualcomm say three. The fourth costs
     10.4 MB, and a refresh of delay whenever the GPU is faster than the display. **Remedy:** the larger of the minimum and 3.
   - **An old camera:** `interactive` (`fly.rs`) reads the input up to two refreshes early (r), before the engine waits for an image. **Remedy:** wait first.
   - **A new time limit** (`patience` in `lib.rs`): Android [hands on each one that changed][swapchain], a call into another process. Android 10 ignores them
     all and writes a warning each time. **Remedy:** always the same one, and on Android 10 none.
   - **No pacing:** pictures queue up, as [Android](https://developer.android.com/games/sdk/frame-pacing) describes. **Remedy:** `VK_GOOGLE_display_timing`, or
     the system's Choreographer. **Measure:** a trace of the system (Perfetto), from touch to display.
   - **Since:** on Android the larger of the minimum and 3, and a limit in eighths, which is the same for every ordinary picture. Android 10 is given none, so it has nothing to warn of.
     The program waits first and then reads the input, and begins a picture when no more than one finished one waits for the display, which tells
     when it has taken them. By the model that makes 25 ms from the finger to the light at 120 Hz where it was 45, with a GPU that
     takes 5 and a display with five images ([pace](parts/pace.md#how-old-the-input-is)).
10. **The display sets the pace, and nothing knows about heat.** Medium.
    - **Where, why:** `target` and `GPU_SHARE` in `fly.rs` aim for 85% of the display's interval, 7 ms at 120 Hz. Still northern lights may keep the GPU busy
      for 57 of every 67 ms ([window.md](parts/window.md#known-flaws)), which on a phone is full load.
    - **Remedy:** 60 pictures a second on any display, 30 if tier 0 cannot, and [tell
      Android](https://developer.android.com/media/optimize/performance/frame-rate). Use its [thermal
      headroom](https://developer.android.com/games/optimize/adpf/thermal) to do less before it throttles. **Measure:** ten minutes of flight.
11. **Corners are worked out three times for every edge.** Medium at most, but more on Adreno, which does it all [twice](#what-compilers-say).
    - **Where, why:** each edge of an outline is a triangle of its own, read from a storage buffer (`land.vert`, `line.vert`). Africa from 16,000 km up is
      215,508 runs: 1 to 2 ms in the example, up to 6.9 MB out and in (r). [Arm][arm] wants indexed drawing and 10 or more pixels per triangle ("Index draw
      calls", "Triangle density"). [Qualcomm][qualcomm] prefers vertex buffers. Many texture reads by corners may end its drawing in bins (of buffers no word).
    - **Remedy** (an idea, not tried): where a corner is does not depend on the edge, only in which square's middle its triangle begins. So one fixed index
      buffer for all tiles would make two runs of three. **Measure:** runs per triangle in Streamline; in Snapdragon Profiler whether it still draws in bins,
      without which nothing merges.
12. **That the land has no gaps rests on something Vulkan does not promise.** Not known; it would be seen.
    - **Where, why:** triangles count up or down per sample (`land.vert`, `stencil_state` in `layer.rs`), a wrong count is sea on land. Vulkan says that a
      sample on the edge of two triangles [counts once](https://docs.vulkan.org/spec/latest/chapters/primsrast.html) if both have the same ends of it, but
      nothing of an edge [cut off](https://docs.vulkan.org/spec/latest/chapters/vertexpostproc.html) in both near the camera. CPU drivers lost samples at cuts.
    - **Remedy:** none in advance. **Measure,** first of all: `e2e_a_world_without_sea_shows_none`, `e2e_nothing_is_open_low_over_the_ground` (`tests/e2e`).
13. **Small things, to be measured with and without.**
    - Names read a buffer up to 8 times for a pixel (`name.frag`), though Mali filters textures at full speed ([Arm][arm], "Texture sampling performance").
    - Command buffers are reset singly (`create_empty_command_pool`): 1.16% of the time, whole pools 0.45% ([Khronos][khronos], "Command buffer usage").
    - Painting the mask covers the picture with four samples, twice with ice (`LandLayer::record`): about 1 ms each (r).

## What compilers say

A phone has said how long a whole picture takes it, and not yet what for. Compilers do. [Mesa](https://docs.mesa3d.org/drivers/panfrost.html) has drivers of its own for Mali (PanVK) and for
Adreno (Turnip), and they say what they make of a program. `cargo run -p xtask -- phones` has the engine make its pipelines on them, for GPUs that are only
played. These numbers are of 2026-12-24, by Mesa 25.2.8, of the programs as they are in the commit that changed this table last:

| program | Mali-G52 | Mali-G610 | Adreno 618 | Adreno 660 | Adreno 730 to 750 |
|---|---:|---:|---:|---:|---:|
| `globe.frag` by day, in every tier | 45.8; 1 | 14.0; 1 | 1,432; 19 | 1,469; 21 | 1,357; 16 |
| the same without light and shadow on the ground | 40.7; 1 | 12.6; 1 | 1,294; 16 | 1,273; 16 | 1,171; 16 |
| the same without the Moon | 31.4; 1 | 9.2; 1 | 1,122; 16 | 1,135; 16 | 990; 16 |
| the same without Moon, planets and stars | 29.9; 1 | 8.8; 1 | 1,029; 13 | 1,084; 12 | 919; 12 |
| `globe.frag` by day, without air | 32.0; 1 | 9.9; 1 | 1,108; 12 | 1,136; 12 | 1,014; 12 |
| `globe.frag` by day, air out of a table | 42.8; 1 | 13.0; 1 | 1,403; 16 | 1,461; 16 | 1,318; 16 |
| the same without the Moon | 26.7; 1 | 7.7; 1 | 1,020; 16 | 1,085; 16 | 944; 16 |
| `globe.frag` at night, in every tier | 70.6; 1 | 22.0; 1 | 2,488; 24 | 2,577; 21 | 2,303; 19 |
| the same without Moon, planets and stars | 54.6; 1 | 16.9; 1 | 2,062; 19 | 2,105; 21 | 1,886; 16 |
| `globe.frag` at night, air out of a table and northern lights out of an image | 43.9; 1 | 13.4; 1 | 1,484; 16 | 1,535; 16 | 1,355; 16 |
| `globe.vert` that fills that image | 1 (0.5) + 2 (0.7); 2 | 2 (0.2) + 2 (0.4); 2 | 11 + 13; 6 | 11 + 13; 3 | 9 + 13; 3 |
| `globe.frag` that fills it | 26.4; 1 | 8.4; 1 | 1,139; 16 | 1,145; 16 | 981; 16 |
| `globe.vert` | 11 + 12.6; 2 | 3.4 + 7 (3.4); 2 | 508 + 600; 12 | 532 + 624; 8 | 450 + 527; 12 |
| `globe.vert` with air out of a table | 10.9 + 22 (19.6); 2 + 1 | 3.4 + 12 (5.6); 2 + 1 | 504 + 632; 12 | 532 + 656; 12 | 449 + 550; 12 |
| `air_table.vert` | 1 (0.5) + 8 (3.8); 2 | 2 (0.2) + 5 (1.4); 2 | 11 + 25; 12 | 11 + 25; 6 | 9 + 25; 6 |
| `air_table.frag` | 23.2; 1 | 6.0 (5.9); 1 | 2,020; 24 | 2,046; 32 | 1,965; 24 |
| `land.vert` | 16.5; 2 | 4.5; 2 | 734 + 734; 12 | 750 + 750; 8 | 614 + 614; 12 |
| `line.vert` | 31.7 + 33.2; 1 | 8.6 + 9 (8.9); 1 | 902 + 1,466; 13 | 901 + 1,426; 16 | 803 + 1,247; 13 |
| `line.frag` | 6.8; 2 | 2.2; 2 | 248; 9 | 248; 9 | 225; 9 |
| `globe.frag` by day, with [roads](parts/roads.md) in the picture as well | 46.0; 1 | 14.2; 1 | 1,474; 19 | 1,475; 21 | 1,351; 16 |
| `line.vert` for a land with roads | 32.1 + 34.3; 1 | 8.6 + 9 (8.9); 1 | 905 + 1,467; 13 | 901 + 1,436; 16 | 806 + 1,248; 13 |
| `line.frag` for one | 7.4; 2 | 2.4; 2 | 252; 12 | 258; 10 | 239; 12 |
| `house.vert` for [buildings](parts/houses.md) | 3 (1.3) + 8 (6.6); 2 | 3 (0.3) + 5 (1.9); 2 | 53 + 170; 12 | 42 + 168; 8 | 34 + 153; 12 |
| `house.vert` for curved roofs | 3 (1.3) + 10 (6.9); 2 | 3 (0.3) + 6 (1.9); 2 | 53 + 166; 12 | 42 + 169; 8 | 34 + 152; 12 |
| `house.frag` | 2.4; 2 | 1.1; 2 | 107; 6 | 104; 4 | 100; 6 |
| `house.frag` for curved roofs | 2.6; 2 | 1.6; 2 | 110; 6 | 107; 4 | 107; 6 |
| `name.vert` | 14 (6) + 13 (4); 2 | 9 (2) + 9 (1); 2 | 321 + 330; 12 | 328 + 328; 8 | 274 + 283; 12 |
| `name.frag` | 10 (5); 2 | 8 (2); 2 | 250; 6 | 260; 4 | 232; 6 |

- **Mali:** cycles, for one pixel or one corner on one core; then threads. In brackets, where memory takes longest: without memory.
- **Adreno:** instructions; then registers, of four numbers each. A 740 has the same as a 730, a 750 up to 22 more or fewer.
- **The Moon looks dearer than it is.** Both sides of every branch are counted, and most of it is behind one: of its 192 instructions (SPIR-V, by day)
  every pixel goes through 43, for the light that it sends to the ground and to the air, one that shows the sky through 23 more, which find out that the
  Moon is elsewhere, and only those on its disc through the other 126. Of the 38 for points of light 35 are for pixels around one, and for all as long as
  the Moon has a [glare](parts/moon.md#its-glare).
- **Two halves:** both compilers make two programs of one for corners. The first says where a corner is. The second says the rest (Mali), or all of it again
  (Adreno).
- **The air is a loop, and in the table a loop counts once,** however often a pixel goes through it: 6, 10, 16 or 40 times in tiers 0 to 3. So all four tiers
  are one row there. Here is the air with its steps written out, one after the other, in forms of the program that were made only for this. They have no Moon,
  no points of light, and no light and shadow on the ground:

| `globe.frag` by day, every step written out | Mali-G52 | Mali-G610 | Adreno 618 | Adreno 660 | Adreno 730 to 750 |
|---|---:|---:|---:|---:|---:|
| tier 0 | 49.0 | 15.1 | 1,609 | 1,566 | 1,505 |
| tier 1 | 69.0 | 21.6 | 2,199 | 2,174 | 2,025 |
| tier 2 (r) | 99 | 31 | 3,080 | 3,090 | 2,810 |
| tier 3 (r) | 179 | 57 | 5,440 | 5,520 | 4,890 |
| tier 0, as long as each step went to the sun in 2 steps more | 47.9 | 14.9 | 1,717 | 1,721 | 1,511 |
| tier 1, as long as each went there in 3 | 76.0 | 24.6 | 2,473 | 2,478 | 2,279 |

**Out of [a table](parts/atmosphere.md#the-table)** the air has no loop, and its rows above hold in every tier. Without the Moon a pixel takes 26.7 cycles on a
G52 and 7.7 on a G610, where the march takes 49.0 and 15.1 at the cheapest tier (as the table before this says, without points of light, and light and
shadow on the ground, which the row with the table has). On Adreno a pixel needs fewer registers, so that there is room for 12 and 8 waves of
pixels on a 618 and a 660 instead of 10 and 6. At night, with the northern lights out of [an image](parts/aurora.md#out-of-an-image), it is 12 and 8 as well
instead of 8 and 6, and 12 instead of 10 on a 730. What fills that image has the loop now that every pixel had, and there it counts once, too. The second half of `globe.vert` hands on where which ray is in the table, and has one thread for that on
both Malis. It runs for the three corners of a picture, but for those of every star, too.

There is far more: other kinds of `globe.frag`, each unit by itself, bytes, waits. Whoever may start workflows in the repository gets it all within a minute,
by hand ([testing](TESTING.md#on-other-machines)), and always in the same order, so that two runs can be compared line by line. What it shows, and what becomes
of it:

1. **Lines on Mali.** `line.vert` needed more numbers at a time than there are registers. 22 were in arrays that it read by a changing index. On a G52 it wrote
   89 to memory and read 254, which took 359 cycles, and all its arithmetic 37; on a G610 it was 365 and 8. In the example, with the lines of Africa (38,265
   corners), that made 7 ms out of 0.7 (r). Mended the same day: it has no arrays, keeps 50 numbers instead of 81, and none goes to memory
   ([lines](parts/lines.md#room-for-64-numbers)). A corner that is seen went through both halves then, 62 cycles on a G52, and one that is not only through the
   first, 30. Left whole, as it had to be before (see 3 below), the program took 33 for either. Which is less depends on how many corners are seen, and no phone
   was asked. On Adreno, where none went to memory before, it was a seventh to a fifth shorter, in 12 registers instead of 24 or 32. (Since an edge is
   [raised for somebody far away](parts/lines.md#how-it-is-drawn) it is 65 cycles and 32 on a G52, and 13 or 16 registers on Adreno.)
2. **The night on Mali.** The same with northern lights: 62 were written and 88 read on a G52, 84 and 104 on a G610. Memory then took 3 times as long as all
   else on the one, and 12 times on the other. Mended the same day: the program keeps less, none goes to memory, and the pictures are the same
   ([aurora](parts/aurora.md#measured)). With planets or stars, or with light and shadow on the ground, a G610 writes two again and reads one, which
   takes it 3 cycles, while its arithmetic takes 22.0. With the northern lights out of an image none goes to memory, neither there nor in what fills it.
3. **Mesa's compiler for Mali went down** with the first half of `line.vert`, on both Malis. What it was showed when parts of the program were taken away until
   it passed: four ways out (`return`) before a loop. glslc puts all of such a program into a `switch` with nothing but a default case, and the compiler ends
   at a null pointer: it looks for the way into a block that has none. With ifs around the rest it makes both halves. Mended the same day, and
   `e2e_no_program_for_corners_is_left_before_its_end` looks at all programs for corners. It never said anything about phones, which have Arm's compiler, but
   some small computers with a Mali have Mesa's.
4. **Adreno works out every corner of the land twice**, to sort triangles into tiles and to draw them. The second half cannot be shorter, for the program says
   nothing but where a corner is. So what is saved in `land.vert` or by fewer corners (11) counts double there. Mali does it once. A quarter less than when
   this was found, on all of them: where the triangles of a square begin [makes no difference](parts/land.md#how-it-is-drawn), so it is no longer worked out.
5. **A fifth of what an Adreno 618 has to do by day is to wait:** 307 of 1,432 instructions are `nop`. (On a 730 it is 227 of 1,357. As long as the way to
   the sun was gone in steps it was more than a quarter: 447 of 1,550.)
   Three others have to come between a result and [its use](https://docs.mesa3d.org/drivers/freedreno/ir3-notes.html), and in a long chain, such as the
   polynomial in `angle`, there is nothing else to do. Left as it is until a phone shows that it counts.
6. **No Adreno writes numbers to memory,** and none did at night. But the fewer registers a program takes, the more waves of pixels are at work side by
   side: since 2 is mended there are 12 of them at night instead of 10, on a 660 8 instead of 6, for up to 2% more instructions. With the Moon, planets and
   stars it is 10 and 6 again, and with light and shadow on the ground, too, only 8 on a 618, where it is 10 without them. By day with all of that it is 10
   on a 618 and 6 on a 660 in every tier, since a formula says how deep the air is on the way to the sun. It was 12 and 8 in tiers 0 and 1, for 5 to 10% more
   instructions.
7. **The table at the top holds,** as far as it can be compared: without air it says 7 to 12 cycles for a Mali-G57. A core of a G610 has twice the units, and
   takes 5.2 if there are no Moon, planets and stars either. (It was 3.7 before there was light and shadow on the ground.)

How to read it:

- **A cycle:** each unit of a core is counted as if it always had something to do, and what counts is the one that needs the most cycles. The 10 cycles per
  pixel that the example can afford are such cycles.
- **Threads** (Mali): two if a program gets by with 32 registers, one if it needs up to 64. With one only half as many are in a core at a time, so it has less
  to do while they wait for memory.
- **Registers** (Adreno): the fewer, the more pixels are in work side by side, and some have something to do while others wait. The full table counts them in
  *waves*, of 128 pixels if a program gets by with 12 registers (8 on a 660), else of 64: 8 waves with 12 registers are more than 14 with 13.
- **"driver's FS"** in the full table is a program for pixels that Adreno's driver adds where the engine has none, as land is counted without one. It does
  nothing.

What it is worth:

- **It is an estimate, and no time.** Nothing waits for memory in it, each access to memory counts as a whole cycle, which may be too much, and nothing is said
  about pictures per second.
- **It is another compiler than a phone's.** Those of Arm and Qualcomm are closed, and may do better or worse.
- **A loop counts once,** however often it is run, and so do both sides of a branch. So the programs with air cost more than the first table says, the more
  the higher the tier. How much more is in the second one. The northern lights are such a loop, too.
- **What is the same for all pixels costs more here than on a phone with a Mali.** Mesa's compiler for Mali works out for every pixel again what follows from
  push constants alone, and reads a uniform block from memory. Arm says of its own drivers that most of such sums are made once for a draw call, and that
  uniforms are in registers before a program begins: 128 bytes of them are its rule of thumb, push constants and blocks alike, but no array that a changing
  index picks from ([Arm][arm], "Uniform subexpressions", "Uniforms"). It names no GPU and no driver for that. [Mesa][pan-ir] knows of 512 bytes of such
  registers in all Bifrost and Valhall GPUs. They hold a program's constants, too, and what does not fit is read by every pixel ([Arm][moc-registers]).
- **What it is good for:** to compare two versions of a program, to see which unit has the most to do, and whether the registers are enough. How many of those
  there are does not depend on the compiler.

## How many numbers a program keeps

A GPU has few registers: a Mali 64 for a pixel or a corner, or 32 for each of two that it works on side by side (its two threads). Arm says the same of its own
compiler ([its guide][moc-threads]; the newest, Mali-G2, has 128, and loses threads in smaller steps). What does not fit goes to memory and comes back, and such
a program then spends most of its time on that. A test counts on the programs themselves, without any driver, how many numbers of 32 bits are alive where most
of them are, each from where it is made to where it is needed for the last time (`e2e_no_program_keeps_more_than_a_phone_has_room_for`):

| program | at a time | threads on a G52, a G610 | what for |
|---|---:|---:|---|
| `globe.vert` | 27 | 2, 2 | where a point of light is, how large and how bright, and the same of the Moon's glare; without points 6 |
| `globe.frag` | 28 | 1, 1 | whatever is on, but for air and northern lights: most with [light and shadow on the ground](parts/relief.md), land and the graticule; without light and shadow 27, where it goes through the Moon's rows, one after another (side by side it was 35), and 2, 1; without the Moon 25, where it looks for the graticule |
| `globe.frag` with air | 43 | 1, 1 | at every step on the way through the air: the ray, what came together so far, and how the light of sun and Moon turns into it, while it works out how deep the air is towards the light; without the Moon 39 |
| `globe.frag` with northern lights | 56 | 1, 1 | on the way through the northern lights 54, and where in the picture the pixel is |
| `globe.frag` that fills the image of northern lights | 54 | 1, 1 | the same way, and nothing of a picture |
| `globe.frag` with northern lights out of an image | 32 | 1, 1 | as with the air out of a table: the image is read last |
| `globe.frag` with air in steps and northern lights out of an image | 43 | not tried | as with air in steps alone: where [the ground](parts/ground.md) has a surface, or the table of the air is off |
| `globe.frag` on a surface of the ground | 58 | not tried | with northern lights 56, how far away [the ground](parts/ground.md) is, and that it is a surface |
| `globe.frag` with photos of the ground | 58 | not tried | on the way through the northern lights, as on a surface without photos. By day 49, where [a photo](parts/photos.md) is looked for with the graticule, the Moon and the air on, and 43 without; nothing else on, 29 and 17 |
| `globe.frag` with what covers the ground | 50 | not tried | on the way through four times four cells: 33 for [the cover](parts/cover.md) alone, and what is kept for the air, the Moon and light and shadow; it was 87 while all cells were kept until the end |
| `globe.vert` that fills the image of northern lights | 6 | 2, 2 | |
| `globe.frag` with air out of a table | 32 | 1, 1 | with the Moon and light and shadow on the ground, in the Moon's rows; without the two 28, where a ray's place in the table is worked out |
| `globe.vert` with air out of a table | 31 | 1, 1 | 12 numbers that say which ray is where in the table, and 8 more for that of the Moon's light |
| `air_table.vert` | 21 | 2, 2 | 16 numbers that say which texel is for which ray |
| `air_table.frag` | 49 | 1, 1 | at every step along a ray: where that is and how the sun stands to it, how deep the air is above its beginning, and what came together so far |
| `land.vert` | 32 | 2, 2 | at the border to a coarser tile: both ends of that one's edge |
| `ground.vert` | 20 | not tried | the heights around a corner of [the ground](parts/ground.md), out of which it works out where that is and which way is up there |
| `ground.frag` | 5 | not tried | which way is up, as two numbers |
| `cover.vert` | 2 | 2, 2 | |
| `cover.frag` | 0 | 2, 2 | |
| `enlarge.vert` | 2 | not tried | |
| `enlarge.frag` | 5 | not tried | a place in [a world that is drawn smaller](parts/pace.md#a-smaller-world-enlarged), and what is there |
| `line.vert` | 50 | 1, 1 | both ends of an edge, and the planes that cut it off at the sides of the picture |
| `line.frag` | 38 | 2, 2 | it works out four distances at a time, and how each changes from pixel to pixel |
| `name.vert` | 17 | 2, 2 | |
| `name.frag` | 10 | 2, 2 | |
| `name.turned.vert` | 17 | not tried | `name.vert` for a display that is turned, on Android |
| `name.turned.frag` | 10 | not tried | `name.frag` for the same |
| `house.vert` | 14 | 2, 2 | |
| `house.frag` | 9 | 2, 2 | |

**The limit is 20.** A program that keeps more is named in the test with its number, and the test fails when that number changes, whether it goes up or down.
Up to there every program that was tried has two threads. This line does not follow from anything. It was found by trying, with Mesa's compiler, 270 programs:
the engine's own, as they were and as they are, and forms of `globe.frag` that were made only for this.

| numbers at a time | programs | with two threads on a G52 | on a G610 | that write to memory |
|---:|---:|---:|---:|---:|
| 0 to 20 | 40 | 40 | 40 | 0 |
| 23 to 28 | 29 | 18 | 5 | 0 |
| 30 to 38 | 11 | 11 | 11 | 0 |
| 48 to 55 | 173 | 0 | 0 | 0 |
| 56 | 7 | 0 | 0 | 5, on the G610 |
| 58 | 4 | 0 | 0 | 0 |
| 74 and 81 | 6 | 0 | 0 | 6 |

Between 20 and 50 the number does not decide it, but how well the compiler gets by: of 10 programs with 24 numbers four have one thread on a G52, and
`line.frag` has two with 38. The globe's program with air came to 39 and 43 only after that (it had 49 and 53), and has one on both. More than 60 do not fit
at all, for a few registers hold what the GPU itself has to say. Just below that it is the compiler again: the night with planets or stars keeps 56, and on a
G610 it writes two to memory and reads one, where a form of the night with 58 wrote none. Nor does one with 55, which has in one number instead of two where
in the picture the pixel is. It takes as many cycles as before, 20.5, so the program was left as it is. The program that fills the table of the air came
later. It keeps 49, and a G610 writes three of them to memory and reads three, in 6 cycles, as long as all its arithmetic takes.

**Each half of a program for corners keeps other numbers.** Mesa writes all that a corner hands on at the end of the second one, so what is ready early waits
until then. So the halves are counted as well, each by itself (`e2e_each_half_of_a_program_for_corners_keeps_what_is_written_down`):

| program | the half that says where a corner is | the other one | threads of the two on a G52, a G610 |
|---|---:|---:|---:|
| `globe.vert` | 25 | 23 | 2 + 2, 2 + 2 |
| `globe.vert` with air out of a table | 25 | 43 | 2 + 1, 2 + 1 |
| `globe.vert` that fills the image of northern lights | 2 | 4 | 2 + 2, 2 + 2 |
| `air_table.vert` | 8 | 21 | 2 + 2, 2 + 2 |
| `land.vert` | 32 | 0 | 2 + 2, 2 + 2 |
| `cover.vert` | 2 | 0 | 2 + 2, 2 + 2 |
| `enlarge.vert` | 2 | 2 | not tried |
| `ground.vert` | 14 | 16 | not tried |
| `line.vert` | 50 | 50 | 1 + 1, 1 + 1 |
| `name.vert` | 16 | 17 | 2 + 2, 2 + 2 |
| `name.turned.vert` | 16 | 17 | not tried |
| `house.vert` | 5 | 20 | 2 + 2, 2 + 2 |

When the Moon's glare and light and shadow on the ground had met in `globe.vert`, its second half kept 32 and had one thread on a G52, and it runs for each corner
of up to 5,945 stars. The first had 28, and two. Now the program works out last what it hands on, and keeps three numbers of a direction where it kept nine of the
camera. A half may need less than this: where a way divides and only the other half has something to do there, a compiler leaves that out.

This is an estimate too. The instructions are taken in the order in which they stand. A compiler may put them into another one, or work something out twice,
and needs less then. It may need more, because numbers that are written or read together have to stand side by side. So the tables above have the last word. A
number that need not be exact (`mediump`) counts as half of one, as two of them go into a register. Only what [light and shadow on the ground](parts/relief.md)
reads from its image is one so far.

## Memory on the chip, and what would silently break its use

These GPUs draw in small tiles that stay on the chip. What leaves it costs bandwidth and power. That is 4 bytes per pixel for the picture (0.62 GB/s at 1080 x
2400 and 60 a second), and where parts are not merged 6 more: 1 for the mask and 2 for lines, each out and in (0.93 GB/s, some 90 mW (r) by [Khronos'][khronos]
"MSAA"). The four samples and the stencil never leave it. A part takes 8 bytes of a pixel at most, within the 128 bits for colour of older Mali ([Arm][arm],
"Multipass rendering") and small PowerVR ([Imagination][img], "On-Chip Memory Performance"). Only where something stands in the picture the last part takes all of
these 16, and 16 of depth; what that means for each GPU is reckoned in [depth](parts/depth.md#in-the-tiles-of-a-phones-gpu). No picture would show it, but this
would break it:

- a dependency between parts without `BY_REGION`, or with a stage outside of the framebuffer's: Mesa's driver for Adreno then leaves the chip's memory unused;
- any further usage of the mask's images, a second pass over the picture, or a second image to be resolved in the pass (fails on some Mali, by Dawn's list).
  Pictures in which something stands have such a second one, the picture itself, in another part than the mask ([depth](parts/depth.md)). Whether Mali's fault
  is about parts or about passes a phone has to say;
- `RGBA16F` for the picture: 8 bytes, compressed on Mali from G710 on only; a swapchain of mutable format, not compressed on Adreno and older Mali;
- `robustBufferAccess`, which slows every read of a buffer ([Arm][arm], "Robust buffer access").

## Driver bugs that others found, held against this code

| GPU, driver | bug | here |
|---|---|---|
| PowerVR before 1.386.1368 | garbage if the swapchain's width is no multiple of 32 (P) | 720 and 1080 are none. Since: rounded down, the height with it ([drivers](DRIVERS.md#known-of-phones-drivers)) |
| Adreno | a pass in which nothing is drawn does not resolve (D) | None. Lines in sight without land were such a case. What paints the land runs then, too. And in a flight without lines in sight their part of the pass has a draw that covers nothing ([lines](parts/lines.md#budget-asserted-by-tests)) |
| Adreno | `pow()` can crash the compiler (D) | None. The programs write `exp2(y * log2(x))`, and a test looks for others ([drivers](DRIVERS.md#what-the-programs-avoid)). It costs the same: when it came, 24.46 cycles by day on a Mali-G52 instead of 24.50, and 2,018 instructions at night on an Adreno 618 instead of 2,017 |
| Samsung Xclipse before 25 | `x == 0` on unsigned numbers goes wrong beside bit operations (D) | None. Three places in `land.vert` and `line.vert` ask for `x < 1u` now, and a test looks for others ([spirv](parts/spirv.md#tests)) |
| Adreno 5xx | a descriptor set with nothing in it, between two others, crashes the driver (G) | None. There was one at every start, beside light and shadow on the ground, for programs without land or stars. A test looks at all that a start says to a driver ([drivers](DRIVERS.md#known-of-phones-drivers)) |
| Adreno 5xx, or old | a colour mask of 0 is not always obeyed (P) | One, while land is counted. It stays (see below) |
| Adreno | branches in loops, and large blocks, can crash the compiler (D) | Not known: `main` of `globe.frag`. Compile all tiers there early |
| Mali | `unpackUnorm4x8()` and its relatives go wrong (D) | None. `globe.vert` does it by hand, and a test looks for others ([drivers](DRIVERS.md#what-the-programs-avoid)) |
| Mali, PowerVR | wrong conversions and branches; wrong `switch` (D) | None of these has been seen. **Something else has, and nobody knows what it is**: blocks of one colour on a PowerVR D-Series where every pixel works out northern lights ([drivers](DRIVERS.md#known-of-phones-drivers)). They come out of an image now, with air and without, and on this maker's GPUs from everywhere. No program has a `switch` any more, not even one made of an early return, and a test looks for them ([spirv](parts/spirv.md#tests)). Conversions: not known, `name.vert`, `land.vert` |

D is [Dawn's list][dawn], G [Godot's][godot], P that of PPSSPP ([page][ppsspp-bugs], [source][ppsspp]). Dawn and Godot apply most to every version of a
driver, so newer ones may be free of them. Not hit, and best kept so: two threads that compile at once (PowerVR), `discard` with the stencil on (Mali,
Adreno), reading what the same part writes (Adreno, PowerVR), unsigned division (PowerVR), and dynamic rendering, which has faults on Mali before r52 and
Adreno before 512.801 ([ANGLE][angle]).

**The colour mask of 0 stays** (`create_count_pipeline` in `layer.rs`). The bug was found where a [depth test
fails](https://github.com/hrydgard/ppsspp/issues/10421). While land is counted no test can fail, and there is no program for pixels whose colour could be
written; `e2e_the_mask_lives_inside_of_a_pass` asks for both. PPSSPP goes round it by blending with factors 0 and 1. That draws the same pictures here, too, but
it tells a GPU to read and write a colour for every triangle that is counted, and what that costs has been measured on none. A driver that draws with the CPU
does not say: of eight pairs of times for a picture, five were shorter with blending, by up to 16%, and three longer, by up to 11%.

## Right as it is

- **Limits:** the engine asks for no more than [every device must have](https://docs.vulkan.org/spec/latest/chapters/limits.html): 128 bytes of push constants,
  2 of 4 input attachments, 1 of 4 storage buffers, 4 samples. The [Android profile of 2021][profile], which 95.5% of devices with Vulkan fulfil, has the same
  numbers. Memory at 1080 x 2400 (r): 16 MB of data, 31 to 42 MB of swapchain, 8 MB for the mask's images, or 29 MB where no memory is lazily allocated.
- **The pass:** one, cleared and not loaded, and only the picture is kept. The other images are transient, dependencies go by region. No `discard`,
  and depth only while something stands in the picture ([depth](parts/depth.md)).
- **Side by side:** corners never wait for pixels, so the next picture's run beside this one's pixels ([Arm][arm], "Vulkan pipeline synchronization").
- **Land** is counted without a fragment program, from places alone, as Mali likes it ([Arm][arm], "Attribute layout"), in a fan for each small square.
- **The rest:** `FIFO`, a swapchain used for colour only, one copy into memory that CPU and GPU share, push constants for what changes, specialization
  constants for switches, times taken outside of the pass, and nothing drawn when nothing changes.

## Not known

- If the first phone's other numbers are as they should be. Its log has no word of how long its programs were in the making, nor of how old a finger was.
- The drivers of Arm, Qualcomm and Imagination are closed. What is said of them follows from their guides, and from Mesa's drivers for the same GPUs.
- If GPU times are good enough to steer by: corners worked out beside the last picture's pixels are missing ([measure.md](parts/measure.md#known-flaws)).
- What a GPU's clock does when a controller aims at 85% ([frame.md](parts/frame.md#known-flaws)), and what dithering costs where pictures are compressed.
- iPhones: [KosmicKrisp](https://docs.mesa3d.org/drivers/kosmickrisp.html) needs macOS 26 on Apple silicon, and MoltenVK has never been tried.

[angle]: https://raw.githubusercontent.com/google/angle/main/src/libANGLE/renderer/vulkan/vk_renderer.cpp
[arm]: https://documentation-service.arm.com/documentation/101897/0304?lang=en&rev=0304-10
[dawn]: https://raw.githubusercontent.com/google/dawn/main/src/dawn/native/vulkan/PhysicalDeviceVk.cpp
[dawn-times]: https://dawn.googlesource.com/dawn/+/14aabfca88e5956630dc96ce06ef0c8eefd4afe5
[flutter]: https://github.com/flutter/flutter/tree/master/engine/src/flutter/impeller/renderer/backend/vulkan
[fma]: https://community.arm.com/support-forums/f/graphics-gaming-and-vr-forum/55094/confusion-of-fp32-operations-per-cycle
[godot]: https://raw.githubusercontent.com/godotengine/godot/master/drivers/vulkan/rendering_device_driver_vulkan.cpp
[img]: https://docs.imgtec.com/performance-guides/graphics-recommendations/html/topics/introduction.html
[khronos]: https://docs.vulkan.org/samples/latest/samples/performance/README.html
[moc]: https://developer.arm.com/community/arm-community-blogs/b/mobile-graphics-and-gaming-blog/posts/accelerating-shader-programs-with-mali-offline-compiler-7
[moc-registers]: https://documentation-service.arm.com/documentation/101863/2026-7/Using-Mali-Offline-Compiler/Performance-analysis/Resource-usage?lang=en&rev=2026.7-00
[moc-threads]: https://documentation-service.arm.com/documentation/101863/2026-7/Arm-GPU-pipelines/Arm-Valhall-and-5th-Generation-architectures/Arm-Valhall-and-5th-Generation-thread-occupancy-breakpoints?lang=en&rev=2026.7-00
[pan-ir]: https://fuchsia.googlesource.com/third_party/mesa/+/main/src/panfrost/util/pan_ir.h
[ppsspp]: https://github.com/hrydgard/ppsspp/tree/master/Common/GPU/Vulkan
[ppsspp-bugs]: https://www.ppsspp.org/docs/articles/vulkan-driver-bugs
[profile]: https://raw.githubusercontent.com/KhronosGroup/Vulkan-Profiles/main/profiles/VP_ANDROID_baseline_2021.json
[qualcomm]: https://docs.qualcomm.com/bundle/publicresource/80-78185-2/topics/mobile_best_practices.md
[swapchain]: https://android.googlesource.com/platform/frameworks/native/+/refs/heads/main/vulkan/libvulkan/swapchain.cpp
[unity]: https://docs.unity3d.com/Packages/com.unity.profiling.systemmetrics.mali@1.1/manual/optimizing-applications.html
