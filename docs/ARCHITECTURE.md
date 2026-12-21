# Architecture

## Shape

```
atlas_math      f64 vectors, quaternions                      (no unsafe)
atlas_geo       WGS84 ellipsoid, sun ephemeris                (no unsafe)
atlas_camera    6-DoF free-fly camera in ECEF                 (no unsafe)
atlas_frame     frame vocabulary: packets, features, tiers    (no unsafe)
atlas_globe     globe part: describes one draw                (no unsafe)
atlas_measure   counting allocator, FrameStats, Budget
atlas_vk        raw Vulkan ABI + run-time loader
atlas_gpu       the only creator/destroyer of Vulkan objects
atlas_engine    builds frames from parts, executes them, reports cost
atlas_png       screenshot writer                             (no unsafe)
atlas_app       `atlas` command-line binary
tests/e2e       edge-to-edge tests + independent f64 reference
xtask           dev tasks (shaders, ABI probe, ci)
```

Dependencies point downwards only. Parts (`atlas_globe`, later vector tiles,
terrain, buildings, ...) never see Vulkan: they turn a `View` into
`DrawPacket`s. The engine never knows what a globe is: it executes packets.

## One frame

```
Camera (f64 ECEF) ──► build_frame ──► Frame {≤32 DrawPacket} ──► Engine::render ──► pixels
                       parts emit        fixed arrays,            pipelines from a
                       packets           no heap, no GPU          bounded cache;
                                                                  record; submit
```

1. **Build** (`atlas_engine::build_frame`): every enabled part appends
   packets to a `Frame`. A packet is a pipeline key (shader id +
   specialization constants), up to 128 bytes of push constants and a vertex
   count. No allocation, no Vulkan calls. What the frame will cost is known
   before anything is submitted.
2. **Execute** (`Engine::render`): resolve keys to pipelines (compiled on
   first use, LRU-bounded), record one render pass, submit, wait.
3. **Report**: `FrameStats` with exact counts: draws, binds, push bytes,
   uploads, pipelines compiled, heap allocations, GPU memory, timings.

## Precision

The Earth is 6.4e6 m; `f32` resolves 0.5 m there. So:

- All world math is `f64` (`atlas_math`, `atlas_geo`, `atlas_camera`).
- Each part narrows to `f32` once, when packing its packet, in a frame chosen
  so that the narrowed numbers are small or well-conditioned.
- The globe uses *unit space* (ECEF scaled so the ellipsoid is the unit
  sphere) and ships the cancellation-prone term `|o|² − 1` precomputed in
  `f64`. The shader's ray/ellipsoid intersection then stays exact enough to
  place the horizon within 1 px from 2 m above the ground
  (`e2e_horizon_is_exact_from_two_metres`).
- Future mesh parts (tiles, buildings) will use relative-to-centre
  coordinates per tile for the same reason.

## Parts that are off are absent

Three levels, all in use:

1. **Frame level**: a disabled part emits no packets.
2. **Program level**: optional code inside a shader is behind specialization
   constants. They are part of the pipeline key; the driver folds them when it
   compiles the pipeline, so disabled code is not in the GPU program.
3. **Key normalisation**: settings of a disabled part are removed from the key
   (`atlas_globe::pipeline_key`), so they can never cause a recompile.

When parts become separate crates they also get a cargo feature in
`atlas_engine`, so a build can exclude them entirely.

## Adaptive quality

`atlas_frame::adaptive::Adaptive` is a deterministic controller: quick to
step a quality tier down when frames run long, slow to step up, with a dead
band and exponential backoff so it cannot oscillate. Parts map tiers to
concrete costs (the atmosphere maps them to ray-march sample counts). The
controller is tested on synthetic timings; wiring it to the presentation loop
arrives with the windowed path.

## Output and HDR

The scene is computed in scene-linear BT.709 where 1.0 is a white Lambertian
surface in full sun. The last pass applies the output transform, selected by a
specialization constant:

| mode      | target format            | transform                                   |
|-----------|--------------------------|---------------------------------------------|
| linear    | R16G16B16A16_SFLOAT      | none (compositing, tests)                   |
| SDR       | R8G8B8A8_UNORM           | ACES-fit tone map, sRGB OETF                |
| HDR10     | A2B10G10R10_UNORM_PACK32 | BT.2020 primaries, 1.0 = 203 cd/m², PQ      |

While the globe is the only pass, the transform is folded into it: one pass,
one write per pixel, nothing sampled. That is the cheapest possible frame on a
tile-based GPU, and the frame builder will keep choosing it whenever no later
pass needs the linear image.

## Vulkan

- Baseline: Vulkan 1.1, classic render passes (best fit for tile-based mobile
  GPUs: explicit load/store, subpasses stay on-tile).
- No link-time dependency: the library is opened at run time; a loader or a
  bare driver both work, so a driver bundled in the app needs no loader.
- Bindings are hand-written (`atlas_vk`) and verified against the real
  `vulkan_core.h` by a C probe: 570 sizes, alignments, offsets and constants.
- `atlas_gpu` owns every object and counts every byte; teardown asserts
  nothing leaked.

## Data in, requests out (planned: `atlas_gate`)

No data enters the engine yet. When it does, a single crate will own every
byte of foreign origin: bounded readers, explicit size/count limits, strict
grammar per format, conversion to engine types, and an allow-list request
builder for anything outgoing. Nothing else may parse foreign bytes or open a
socket. See `docs/ROADMAP.md`, increment 4.
