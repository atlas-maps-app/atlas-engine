# Measure (`atlas_measure`)

- `CountingAlloc`: a global-allocator wrapper counting allocations and live
  bytes. Per-thread counters (`AllocScope`) make "this code path allocated
  exactly N times" testable under parallel tests.
- `FrameStats`: exact per-frame counts of what went to the CPU heap, across
  to the GPU, and what GPU memory is held.
- `Budget`: limits checked against `FrameStats`.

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

`atlas --measure` prints all of it; with `--present` it measures the swapchain
path on a headless surface (frame interval, time blocked, presents). The allocator is behind the app's
`measure` cargo feature (on by default); without it the app uses the system
allocator untouched.

## Known flaws

- Driver-internal memory (inside the Vulkan implementation) is invisible to
  the counting allocator: it counts the engine's own heap only.
- GPU memory is what the engine allocated (`VkDeviceMemory`), not what the
  driver committed (lazily allocated memory, driver overhead).
- No on-screen overlay yet (needs text rendering); numbers are printed.
- No per-pass GPU timings (timestamp queries) yet.
- `upload_bytes` is always 0: nothing but push constants is uploaded yet, and
  those are counted as `push_constant_bytes`.
