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
  reports what was actually chosen, also when it is 10 bits for want of 8.

  | wanted | accepted surface format | colour space |
  |---|---|---|
  | `Hdr10Pq` | A2B10G10R10 / A2R10G10B10, or RGBA16F | `HDR10_ST2084` |
  | `LinearHdr` | RGBA16F | `EXTENDED_SRGB_LINEAR` |
  | `SdrSrgb10` | A2B10G10R10 / A2R10G10B10 | `SRGB_NONLINEAR` |
  | `SdrSrgb`, and else | BGRA8 / RGBA8 `UNORM`, or the 10-bit ones | `SRGB_NONLINEAR` |

  `_SRGB` attachment formats are never chosen: the shader already encodes
  sRGB, and a second encode by the attachment would be wrong.
- **Frames in flight**: `FRAMES_IN_FLIGHT = 2` slots, each with a command
  buffer, a fence and the semaphore that says "the image may be drawn to".
  `render` returns after handing the frame to the display; it waits only for
  the frame that used the same slot two frames ago.
- **`catch_up`** is for whoever draws one frame after the other and shows where a finger is. It waits between two
  frames for the one before last, and then for the last one until shortly before that should be done. So `render` does
  not wait for them any more after the caller has looked at the finger. On phones the program calls it after every
  picture ([pace](pace.md#how-old-the-input-is)); on a desk nobody does. It makes one or two calls that wait, and it
  records and allocates nothing. The timestamps of the one before last are read there, a little earlier than otherwise,
  and mean the same.
- **What waits for the display.** `catch_up` also says how much longer to wait until no more than one finished frame waits
  for the display. When the display takes one is reckoned. On nearly all phones it also tells, some frames later
  (`VK_GOOGLE_display_timing`): each frame has a number there when it is presented, and `catch_up` asks once or twice
  which ones have been seen, and when. So it is known, too, how old the input of a frame was then (`Engine::seen_after`).
- **The semaphore a present waits for belongs to the swapchain image**, not to
  the slot. A slot's fence covers the rendering, not the present after it;
  only acquiring the image again shows that the display is done with both.
  (It belonged to the slot at first. After a skipped frame, slots and images
  pair up differently and the semaphore was signalled while the display could
  still be waiting for it. No picture shows this on a CPU driver.)
- **One render pass**, final layout `PRESENT_SRC_KHR`, shared by all swapchain
  images and by every pipeline, so a resize never recompiles a pipeline. (A world that is drawn
  smaller has a pass before it, to [an image of its own](pace.md#a-smaller-world-enlarged).)
- **Rebuild** on `resize` and on `VK_ERROR_OUT_OF_DATE_KHR`: wait for the
  frames in flight, pass the old swapchain as `oldSwapchain`, destroy it. Any
  number of requests between two frames costs one rebuild. The size is known
  as soon as `resize` returns (`Engine::size`), so a frame built for it is
  shown, also while a window is being dragged larger.
- **`VK_SUBOPTIMAL_KHR` is looked into, not obeyed.** Some drivers say it for as
  long as a phone is held sideways or a layer is scaled, and no new swapchain
  changes that. The surface is asked for its size and transform, and only if
  one of them differs from what the swapchain was built for is it rebuilt.
- **Pictures are turned for the display** where the surface leaves that to
  whoever draws them, which is on Android only ([android](android.md#vulkan-on-android)).
  `Engine::size` is the size that people see, and `Engine::turn` says how the display is
  turned. With both a program builds a frame (`build_frame_turned`) that has the camera
  rolled, and width and height in each other's places. Of all that is drawn only names have to
  know of it, because they are upright in what people see. A frame that was built for a
  display that is turned another way is skipped, like one of another size.
- **Whether pictures wait for the display** (`EngineConfig::vsync`) can be changed at any time
  (`set_vsync`): the next frame gets another swapchain if that takes another present mode, and
  surfaces that come later follow it. It says whether they do wait, because a surface need not
  offer anything else. Only whoever measures has a reason to change it.
- **The images are as large as the surface**, with two exceptions on phones, where Android stretches the
  picture ([android](android.md#vulkan-on-android)). A surface may want no more than so many pixels across
  (`SurfaceSource::at_most`). And old drivers of PowerVR's get the next lower multiple of 32 pixels as
  the width, because they show garbage otherwise, and the height that goes with it. `Engine::size`
  says how large the picture is.
- **A surface without area** (a minimised window) has no swapchain: frames
  report `presents = 0`, the size is (0, 0), and a frame costs one question to
  the surface.
- **Losing the surface is no error of the engine.** On Android it happens
  whenever the application leaves the screen. `render` returns
  `GpuError::SurfaceLost`; `detach_surface` lets go of it before the window
  goes away, `attach_surface` brings the next one. Device, compiled programs
  and everything else stay. Whichever question a lost surface is asked first, the answer is
  this one: its size, its formats, its present modes. A window for which `attach_surface`
  returns an error is let go of before it returns.
- **A surface larger than the device can draw** is refused
  (`TargetTooLarge`) until it fits again. The device is asked before every
  rebuild whether it can make images of exactly this format, usage and size;
  if it cannot copy out of them, frames cannot be captured
  (`SwapchainInfo::can_capture`), and nothing else changes.
- **Capture on request** (`capture_next_frame`): the next frame is also copied
  to memory. Two barriers borrow the presented image for the copy
  (`PRESENT_SRC` to `TRANSFER_SRC` and back), and a third hands the copy from
  the transfer stage to the host: a fence says that the commands finished,
  not that what they wrote is visible to the CPU. (Offscreen frames record
  the same hand-over.) The buffer is created by the first capture and
  released by the next rebuild. The first capture also rebuilds the swapchain
  once: until somebody captures, its images are not made to be copied from,
  which on some GPUs costs compression or a faster path to the display.
- **`pixels()` never shows memory the GPU may be writing**: it is empty until
  a frame has been read back, after a rebuild or an offscreen resize, and
  while a frame that timed out is still in flight.
- **A frame says what it was built for** (`Frame::target`: size and output).
  Another output is an error (`FrameMismatch`). Another size is an error
  offscreen; on a surface, which can change size between the building of a
  frame and its rendering, such a frame is skipped (`presents = 0`, nothing
  drawn) and the caller builds the next one for `Engine::size()`.
- **Every packet is checked before anything of a frame reaches Vulkan**
  (`atlas_globe::check_packet`): the program must exist, a boolean
  specialization constant must be 0 or 1, sample counts must be within
  bounds, the push-constant block must be the one the program reads. Nothing
  of a refused frame is recorded or submitted (offscreen it causes no Vulkan
  call at all; on a surface the wait for the frame slot, and a rebuild that
  was due, come first).
- **Timeouts.** All waits of one call to `render`, `resize`, `detach_surface`
  or `attach_surface` share one time limit (`set_frame_timeout`, 30 s by
  default; an application on Android should choose far less, since the system
  offers to close it after 5 s). When it is used up, `render` returns
  `GpuError::Timeout`. At its end the engine waits once more, for 30 s at least; for a window
  of Android no longer than for a frame, and not at all if a wait for the GPU has just been
  in vain. If the GPU does not come to an end, all that it may be using stays behind. The one wait without a limit is `vkDeviceWaitIdle`
  before a rebuild, after every frame has been waited for. The frame in
  flight is not abandoned and nothing it uses is touched: the next `render`
  first waits for it again. A frame gets its number only when the wait for
  its slot has succeeded, so a timeout cannot make a later frame skip the
  wait that protects an evicted pipeline.
- **Errors.** `Timeout`, `FrameMismatch`, `InvalidArgument` (a refused
  packet), `SurfaceLost`, `TargetTooLarge`, `NoTarget`, `NoDepth` and `NoSmallerWorld` leave the engine
  usable. (`NoTarget`: something of the target's size could not be made. If that is only
  the mask of [the land](land.md), frames without that are drawn all the same. `NoDepth`: it was
  what a frame takes in which [something stands](depth.md), and all others are drawn. `NoSmallerWorld`:
  it was what [enlarges a world](pace.md#a-smaller-world-enlarged) that is drawn smaller than the picture.) Any
  other error is final: later calls return `GpuError::Failed`, and
  dropping the engine still releases everything, unless waiting for the GPU
  fails: then everything is left behind rather than destroyed while in use.
- **Deferred pipeline destruction**: a pipeline evicted from the cache may
  still be used by a frame in flight. It is destroyed at the start of a later
  frame, after the slot wait proves those frames complete.

Order inside a surface frame: wait for the slot, destroy what earlier frames
retired, rebuild the swapchain if stale, check the packets, resolve pipelines
and the capture buffer (everything that can fail by itself), acquire, record,
submit, present.

What a steady frame sends to the driver, counted at the driver
(`e2e_steady_frames_send_exactly_these_commands_to_the_driver`): 14 commands
offscreen (begin, pass, viewport, scissor, bind, push, draw, end pass, copy,
hand-over, end, submit, wait, reset) and 14 presented (wait, reset, acquire,
begin, pass, viewport, scissor, bind, push, draw, end pass, end, submit,
present); a captured frame adds three barriers, one copy, one wait and one
reset. None of them creates anything.

## Budget

A steady-state presented frame, as long as the driver does not call the
swapchain suboptimal: 0 heap allocations, 0 Vulkan objects created,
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
is all waiting, and frames in flight cannot overlap. The numbers show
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

`tests/e2e/tests/turned.rs`, on surfaces as Android has them
([android](android.md#the-stand-in)): what people see is the same picture whichever way the
display is turned, also while it is being turned; steady frames cost the same, call by call;
windows go and others come.

`crates/atlas_engine/src/surface.rs` unit-tests the format, present mode,
extent, image count, alpha and transform choices.

`tests/e2e/tests/soundness.rs`, with every Vulkan command counted at the
driver:

- the exact number of calls of every command in steady offscreen, presented
  and captured frames;
- every kind of object is destroyed exactly as often as it is created, over
  the life of an offscreen and of a presenting engine (evictions, resizes,
  captures, a drop with a frame in flight);
- the offscreen pipeline cache evicts and recompiles the identical program;
  frames that use a whole cache of programs, with frames in flight;
- a frame that times out is waited for: while it is in flight nothing but the
  wait reaches the driver, no pixels are handed out, and the next frame is
  bit-identical to a fresh engine's;
- a target larger than the device supports, or empty, is refused when an
  engine starts and on resize, without a Vulkan call, and the engine keeps
  working; the device's own maximum is accepted;
- a frame built for another target, and twenty kinds of malformed packet, are
  refused without a Vulkan call.

`tests/e2e/tests/order.rs`, with a stand-in for a display that keeps the
image it shows until the next one arrives (the CPU driver shows every frame at
once and hands out image 0 for ever):

- skipped frames, captures, evictions and rebuilds in turn, with every use of
  a semaphore, a fence, a command buffer and a destroyed object checked
  against Vulkan's rules (`docs/parts/vk.md`, order watch). Every other test
  that uses the GPU is checked the same way;
- every swapchain image carries the picture that was drawn into it.

`tests/e2e/tests/unusual.rs`, with answers given in the driver's place
(`docs/parts/vk.md`): suboptimal for ever, suboptimal because something
changed, out of date, a size that changes with every frame, a surface lost at
each of the four calls that can notice it, let go and replaced, a failed wait, a
surface that can no longer be copied from, one too large, one without area, and
the time limit shared by all waits of a call.

`tests/e2e/tests/commands.rs` reads what the driver is told: a presented and a
captured frame command by command with every argument (which stage waits for the
image, which layout it is in when), the render pass, and the swapchain's
parameters against what the surface offers, with an HDR surface played as well.
`sequences.rs` has a frame time out and then resizes or captures, and
`start_up.rs` lets each call of a start and of a rebuild fail.

More than a hundred mutants in `tests/mutants/` (`engine_*`, `gpu_*`,
`globe_*`, `app_*`) remove these guards one by one; each is killed by the test
it names.

## Known flaws

- **One kind of window.** The Metal path has presented to real windows on
  macOS, through the CPU driver (`docs/parts/window.md`). The Android path has
  run on two phones, in an older version, and else against a stand-in
  for Android ([android](android.md)).
- **HDR surfaces are untested.** SwiftShader has no
  `VK_EXT_swapchain_colorspace`. The tests play a surface that offers HDR10 and
  scRGB and check that format, colour space and output are chosen together and
  reach the driver, not what a display makes of the pixels.
- **Hardly a real GPU.** Two phones have shown frames in turn, with an older version
  ([phones](../PHONES.md#what-the-first-phone-said)). Frame pacing, `MAILBOX`/`IMMEDIATE` behaviour and the
  benefit of two frames in flight are unmeasured. What a phone's driver
  answers is known from documentation and played by the tests.
- **More than 8 swapchain images** is an error at start-up
  (`GpuError::TooManySwapchainImages`), before anything is written.
- **The command pool lets single buffers be reset**, which Arm advises
  against in favour of resetting a pool per frame. Not changed, since the gain
  cannot be measured here.
- **The colour attachment is cleared** although the globe covers every pixel.
  A clear at the start of a pass is close to free on tile-based GPUs, and
  without it a frame that covers less would show garbage.
- **A headless surface dictates its size** (1280 x 720 on SwiftShader), so the
  resize tests prove rebuilds, not different sizes.
- **The engine stays on the thread that made it.** `Engine` and `Gpu` are
  neither `Send` nor `Sync`, since they hold the driver's pointers. An
  application with a render thread, as on Android, creates the engine there.
- **A new size may have to be reported.** The engine learns of it from the
  driver's answers or from `resize`. Android's answers do not tell of it: call
  `resize` whenever the system reports a change, or give the engine the surface
  anew, which on Android saves a stretched picture.
- **A display on its side costs other systems than Android what it costs them.**
  There the surface's transform is accepted as `IDENTITY`, or as the current one,
  without rolling the camera. No Mac has such a display.
- **The pixels of a capture lie as they were drawn**, on a display that is turned
  as well.
- **No HDR metadata** (`VK_EXT_hdr_metadata`) is sent.
- **No device-loss recovery.** An error that leaves the frame state unknown
  stops the engine for good (`GpuError::Failed`).
- **The readback hand-over cannot be shown by a picture here.** SwiftShader
  shares its memory with the host and works without it. Its presence, its
  place after the copy and its arguments are established by the command list,
  and by a unit test pinned to the specification's numbers, not by a failing
  image on a real GPU.
- **Real timeouts are only provoked offscreen.** On SwiftShader a present
  returns after the frame is rendered. For a presenting engine the tests answer
  "timeout" in the driver's place, with the frame long done.
- **Replacing a swapchain relies on waiting for the device.** Vulkan 1.1 has
  no way to ask whether the last presents are over; their semaphores are
  destroyed after `vkDeviceWaitIdle`, as applications commonly do.
  `VK_EXT_swapchain_maintenance1` (a fence per present) would settle it.
- **A timeout during the wait for a swapchain image** is reported like a
  timeout of the GPU (`Timeout`); the two are not told apart.
- **`SwapchainInfo::bytes` is an estimate**: the driver does not report what
  the surface really allocates.
