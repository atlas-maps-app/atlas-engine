# Presentation (`atlas_engine`, `atlas_engine::surface`)

Gets finished frames onto a display: a Vulkan surface, a swapchain, and frames
in flight. Offscreen rendering (tests, screenshots) stays available and is
unchanged; which of the two an engine does is fixed when it is created
(`EngineConfig::surface`).

## What it does

- **Surface sources** (`SurfaceSource`): `Headless` (`VK_EXT_headless_surface`,
  no window; used by the tests and by `atlas --present`), `Metal` (a
  `CAMetalLayer`), `Android` (an `ANativeWindow`). Only the extensions the
  chosen source needs are enabled; an offscreen engine enables none and has no
  surface or swapchain code path active.
- **Format choice** (`surface::choose_surface_format`, pure, unit-tested):
  the wanted output if the surface offers it, else SDR. `Engine::output()`
  reports what was actually chosen.

  | wanted | accepted surface format | colour space |
  |---|---|---|
  | `Hdr10Pq` | A2B10G10R10 / A2R10G10B10, or RGBA16F | `HDR10_ST2084` |
  | `LinearHdr` | RGBA16F | `EXTENDED_SRGB_LINEAR` |
  | `SdrSrgb` | 10-bit if `deep_color`, else BGRA8 / RGBA8 `UNORM` | `SRGB_NONLINEAR` |

  `_SRGB` attachment formats are never chosen: the shader already encodes
  sRGB, and a second encode by the attachment would be wrong.
- **Frames in flight**: `FRAMES_IN_FLIGHT = 2` slots, each with a command
  buffer, a fence and two semaphores. `render` returns after handing the frame
  to the display; it waits only for the frame that used the same slot two
  frames ago.
- **One render pass**, final layout `PRESENT_SRC_KHR`, shared by all swapchain
  images and by every pipeline, so a resize never recompiles a pipeline.
- **Rebuild** on `resize`, on `VK_SUBOPTIMAL_KHR` and on
  `VK_ERROR_OUT_OF_DATE_KHR`: wait for the device, pass the old swapchain as
  `oldSwapchain`, destroy it. Any number of requests between two frames costs
  one rebuild. A surface without area (minimised window) has no swapchain;
  frames then report `presents = 0` and nothing is drawn.
- **Capture on request** (`capture_next_frame`): the next frame is also copied
  to memory. Two barriers borrow the presented image for the copy
  (`PRESENT_SRC` to `TRANSFER_SRC` and back). The buffer is created by the
  first capture and released by the next rebuild.
- **Deferred pipeline destruction**: a pipeline evicted from the cache may
  still be used by a frame in flight. It is destroyed at the start of a later
  frame, after the slot wait proves those frames complete.

Order inside a surface frame: wait for the slot, destroy what earlier frames
retired, rebuild the swapchain if stale, resolve pipelines and the capture
buffer (everything that can fail by itself), acquire, record, submit, present.

## Budget

A steady-state presented frame: 0 heap allocations, 0 Vulkan objects created,
0 bytes of device memory owned by the engine (the images belong to the
surface), 0 bytes read back, 1 pass, and exactly the packets' draws and push
bytes. A capture adds one copy of `width * height * bytes per pixel`.

## Measured

SwiftShader (CPU) on an Apple M1 Pro virtual machine, 1280 x 720, SDR, tier 1,
`atlas --measure --frames 60` (release build, medians):

| path | frame interval | CPU record | engine device memory | read back per frame |
|---|---|---|---|---|
| offscreen | 19.03 ms | 13.9 µs | 7,372,800 bytes (target + readback) | 3,686,400 bytes |
| `--present` (headless) | 18.38 ms | 11.8 µs | 0 bytes | 0 bytes |

Heap allocations per frame: 0 in both. The swapchain itself: 2 images,
7,372,800 bytes, owned by the surface.

On a CPU driver the frame is rendered inside the present call, so the interval
is all "blocked" time and frames in flight cannot overlap. The numbers show
what the path costs the engine, not what a GPU gains from it.

## Tests

`tests/e2e/tests/present.rs`, all on a headless surface:

- the presented swapchain image is pixel-identical to the offscreen frame;
- presenting allocates nothing, creates nothing, owns no device memory;
- a capture costs only the frames that ask for it;
- 24 rounds of resize storms: one rebuild per frame, no object or byte leaked,
  the picture unchanged;
- an evicted pipeline waits for the frames in flight, then is destroyed;
  a recompiled pipeline draws the identical picture.

`crates/atlas_engine/src/surface.rs` unit-tests the format, present mode,
extent, image count, alpha and transform choices.

## Known flaws

- **No window yet.** Only the headless surface has been run. The Metal and
  Android paths type-check and their structures and signatures are verified
  against the C headers, but no test has presented to a real window.
- **HDR surfaces are untested.** SwiftShader has no
  `VK_EXT_swapchain_colorspace`, so the HDR10 and scRGB choices are covered by
  unit tests of the decision only, not by pixels.
- **No real GPU.** Frame pacing, `MAILBOX`/`IMMEDIATE` behaviour and the
  benefit of two frames in flight are unmeasured.
- **A headless surface dictates its size** (1280 x 720 on SwiftShader), so the
  resize tests prove rebuilds, not different sizes.
- **Pre-rotation is not done.** On Android the surface transform is accepted
  as `IDENTITY` or the current transform without rotating the camera, so a
  rotated device costs the compositor a rotation pass.
- **No HDR metadata** (`VK_EXT_hdr_metadata`) is sent.
- **Errors other than a timeout are fatal** for the engine: there is no
  device-loss recovery.
- **`SwapchainInfo::bytes` is an estimate**: the driver does not report what
  the surface really allocates.
