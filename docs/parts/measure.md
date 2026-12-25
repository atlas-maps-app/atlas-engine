# Measure (`atlas_measure`)

- `CountingAlloc`: a global-allocator wrapper counting allocations and live
  bytes. Per-thread counters (`AllocScope`) make "this code path allocated
  exactly N times" testable under parallel tests, and `HeldScope` does the same
  for "it never held more than N bytes". A scope cannot leave the thread it
  counts (the compiler refuses it). The numbers of a thread are in a `PerThread`
  ([the system](sys.md)), which takes memory for them from the system itself, so
  that counting is never counted.
- `FrameStats`: exact per-frame counts of what went to the CPU heap, across
  to the GPU, and what GPU memory is held.
- `Budget`: limits checked against `FrameStats`.

`crates/atlas_measure/tests` holds live and peak bytes and the number of
requests to exact values for every kind of request (plain, zeroed, growing,
shrinking, freed), the same for what one thread holds and held at most, and
checks that each field of a budget is compared.

Per frame, `FrameStats` also says what left the GPU and reached the display:
`readback_bytes` (bytes copied back to memory: every offscreen frame, and
only captured frames on a surface), `presents` (0 or 1) and
`swapchain_recreations` (0 or 1).

These are the engine's own counts. With the `trace` feature (tests only, see
`docs/parts/vk.md`) every Vulkan command is also counted on its way into the
driver, and the tests assert that the two agree: the list of commands a
steady frame issues is exact, and nothing in it creates an object.
`atlas_engine::CALL_TRACING` tells whether a program was built that way;
`atlas --measure` says so if it was, because its numbers are then not the
shipping program's.

**GPU time.** `Engine::set_gpu_timing(true)` puts two timestamps around every
frame and fills `FrameStats::gpu_ns`: how long the GPU worked on the newest
frame known to be finished (offscreen this one, on a surface the one two
frames back). The first timestamp is taken at the stage where rendering waits
for the swapchain image, so waiting for the display is not counted; time spent
finishing the frame before is not counted either. A time of 0 is none: there are
phones that say so, and it means that they do not know ([drivers](../DRIVERS.md#known-of-phones-drivers)).
Off, which is the default, nothing of it exists: no query pool, no command, not even the functions are
loaded. This is the number the adaptive controller needs: with vsync the
interval between frames never shows that there is headroom.

`atlas --measure` prints both clocks, each under its name: `gpu at work` is the GPU's own, and
`waited for it` is the wall's, from when the frame was handed over until it was finished, with
the picture copied back. The second is never the time of the GPU alone: on a busy machine it has
said 15 s for a frame. If the device has no clock, or one that says nothing, it is `no timer`. (At
first the second was all there was, and was called `gpu frame`.)

Of every time it gives three: the median, what 99 of 100 frames stay within, and the slowest. One
picture that comes late is seen, and a median does not know of it. The first frame is said by itself
and not counted, if there are others: it may wait for what they find ready. With fewer than 100
frames the last two are the same, and from a busy machine they say more about that than about
the program. It also says how many programs had to be made for the GPU on the way, how long that took, and
how long the longest picture did: that is of all pictures, also the first.

With `--present` it measures the swapchain path on a
headless surface (frame interval, time waited, presents). There a frame's time by the GPU's clock comes with
the second one after it, so it takes three frames to know one. The allocator is behind the app's
`measure` cargo feature (on by default); without it the app uses the system allocator untouched.
What it writes down at each allocation is in the program once, as a function: copied into every
place that allocates it took 20 KB.

On a phone `--measure` is something else: the program flies by itself over four places and writes
what pictures cost there into the log ([android](android.md#the-first-run-on-a-phone)). It does so
once with the display and once without waiting for it. Then the time from one picture to the next
is a second opinion on what the GPU says about itself. For the GPU it gives the median and what 9 of 10 pictures
stay within, and `longest` is the slowest picture of all. What 99 of 100 stay within is not there: a line
counts the pictures of 0.9 seconds, which are 54 at 60 Hz, and of so few it would be the slowest once more.

## Known flaws

- Driver-internal memory (inside the Vulkan implementation) is invisible to
  the counting allocator: it counts the engine's own heap only.
- GPU memory is what the engine allocated (`VkDeviceMemory`), not what the
  driver committed (lazily allocated memory, driver overhead).
- No on-screen overlay yet (needs text rendering); numbers are printed.
- GPU time is per frame, not per pass.
- GPU timestamps have been read from the CPU driver and, once, from a
  [phone's](../PHONES.md#what-the-first-phone-said). Tile-based GPUs
  overlap the work of neighbouring frames and may round timestamps to coarse
  points; whether the number is good enough to steer by has to be checked on
  each kind of GPU.
- On a surface the work on vertices may begin before the swapchain's image is there, and
  so before the first timestamp. That was next to nothing, but land and what is on it have up to
  84 000 triangles in a frame: on a tile-based GPU a part of their time may be missing.
- `upload_bytes` counts what frames bring into images: tiles of light and shadow on the ground, until all of them are
  there ([relief.md](relief.md)). Push constants are counted as `push_constant_bytes`. The corners of the land and
  the letters of names are copied once, when the engine is given them, and show in the GPU memory only.
