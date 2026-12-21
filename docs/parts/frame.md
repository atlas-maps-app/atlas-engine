# Frame builder (`atlas_frame`, `atlas_engine`)

`Frame` is a fixed array of up to 32 `DrawPacket`s (pipeline key, ≤128 bytes
of push constants, vertex count). Parts append packets; `Engine::render`
executes them. Building a frame performs no heap allocation and no Vulkan
call, so its cost is known before submission.

A frame is plain data that any safe code can write, so nothing in it is
trusted:

- `Frame::target` records the size and the output the packets were built for
  (`build_frame` fills it in). The engine refuses a frame built for another
  target: ray directions depend on the size, the program on the output.
- Every packet is checked by the part it belongs to before anything of the
  frame reaches Vulkan (`atlas_globe::check_packet`): the program exists, the
  specialization constants are values its shader accepts (a boolean is 0 or
  1, sample counts are within bounds), the push-constant block is exactly the
  one the program reads, the vertex count is the part's. Vulkan itself checks
  none of this. Nothing of a refused frame is recorded or submitted
  (`e2e_packets_are_checked_before_anything_reaches_the_driver`).

- `Features`: which parts are on.
- `PipelineKey`: shader id + specialization constants. Keys are normalised so
  settings of disabled parts cannot create pipelines.
- Pipeline cache: 32 entries, least-recently-used eviction that never evicts a
  pipeline used by the frame being recorded (a frame holds at most 32
  packets, so one always remains to evict). Offscreen, an evicted pipeline is
  destroyed at once; with frames in flight it waits for them
  (`docs/parts/present.md`). Tested with frames that use a whole cache of
  programs, alternating between two such sets.
- `adaptive::Adaptive`: picks a quality tier from measured frame times; see
  "Adaptive quality controller" below.

## Budget (asserted)

200 consecutive frames with a moving camera: 0 heap allocations, 0 pipelines
created, 80 bytes sent per frame.

## Adaptive quality controller

The rules, the guarantees and the proof of the bound are in the module
documentation of `adaptive.rs`; every guarantee has a simulation test. In
short, with T the target frame time:

- **Changes are bounded, not absent.** A boundary between two tiers is crossed
  at most 15 + N/480 times in N frames, whatever the load; at most 15 + N/960
  if the upper tier never holds for 1920 frames. The worst load found crosses
  it 199 times in 100 000 frames (bound: 223). A tier that does not fit is
  still retried for ever, at full back-off at most once per 1920 frames.
- **Hiccups are free.** At up to 0.9 T, bursts of up to 2 slow frames of any
  length, 9 or more frames apart, cost no tier. Two, because the third slow
  frame is where overload is acted on, and because with two frames in flight
  the first two samples after a change still show the old tier.
- **Overload** of 2 T or more steps down after 3 frames, of 1.2 T or more after
  at most 9, then one tier every 3 frames.
- **Recovery** at up to 0.5 T: 41 frames for the first step up without
  back-off, 1931 with full back-off. Back-off is kept per boundary and decays
  one level per 1920 frames that a tier held.

Cost: about 8 ns per frame on the development machine, 288 bytes, no heap.

### Simulated: tier changes per 10 000 frames

"Before" is the controller of milestone 1. "Quality" is the mean tier; tiers
are 0 to 3 unless noted.

| load | changes before | after | quality before | after |
|------|---:|---:|---:|---:|
| tier 0 0.5 T, tier 1 1.3 T | 20 | 20 | 0.00 | 0.00 |
| tier 1 creeps 1.0 to 1.2 T in 40 frames (review F9) | 357 | 20 | 0.46 | 0.02 |
| the same in 200 frames | 145 | 18 | 0.78 | 0.09 |
| the same in 1000 frames | 37 | 16 | 0.94 | 0.40 |
| the same in 5000 frames | 7 | 7 | 0.99 | 0.99 |
| tier 1 1.12 T ± 30 % noise | 28 | 20 | 0.01 | 0.01 |
| tier 1 0.9 T ± 30 % noise (tiers 0 to 1) | 1 | 7 | 1.00 | 0.98 |
| heat model with throttling | 26 | 14 | 0.60 | 0.39 |
| GPU slows by 30 % over 1000 frames, recovers, repeats | 80 | 18 | 0.57 | 0.21 |
| slow random walk (mean of 200 seeds) | 9.4 | 9.8 | 1.69 | 1.65 |
| fast random walk (mean of 200 seeds) | 70.7 | 11.9 | 1.35 | 1.04 |
| top tier never fits, heavy scene every 3000 frames (12 000 frames) | 62 | 34 | 1.07 | 1.84 |
| steady 0.9 T, 10 T hiccup every 60 frames, start at tier 2 | 2 | 0 | 0.02 | 2.00 |
| 120 ms compile on first use of a tier | 3 | 1 | 0.99 | 1.00 |

One frame of 2.4 T, 4 T or `u64::MAX` ns at a steady 0.9 T (review F10): one
tier lost before, none after.

### Alternatives measured

- The smallest fix proposed by the review (window of `30 << backoff` frames,
  one shared back-off, consecutive raw frames) solves F9 as reported (20
  changes) but not a rise over 60 frames (312), and keeps tier 3 for ever when
  frames alternate between 1 T and 2 T.
- Overload on raw frames alone: 86 % of the time at tier 0 with the 0.9 T ± 30 %
  load above, against 2 % with the average as a second condition.
- No clamp on the samples: hiccups must be 102 frames apart instead of 9.
- Restarting the headroom count at every slow or dead-band frame: after a full
  back-off, a hiccup every 500 frames prevents recovery for ever. Taking back
  30 and 1 instead costs 0.3 to 2.3 more changes per 10 000 frames on the
  random walks.
- One back-off for all tiers: quality 1.22 instead of 1.84 in the "top tier
  never fits" case.

## Known flaws

- One render pass, one colour target, screen-covering draws only. Vertex and
  index buffers, descriptor sets, depth, and multi-pass frames (with subpass
  input attachments to stay on-tile) come with the first mesh part.
- A new kind of packet needs a new arm in the engine (`resolve_pipelines`
  and `pipeline_for` know the globe's program by name). A table of parts,
  each with its shaders and its packet check, comes with the second part.
- The packet check bounds what a program is asked to do, not what a frame
  costs: a hand-built frame may hold thirty-two packets of 8192 x 128
  samples. `build_frame` never asks for more than one packet of 32 x 8.
- The adaptive controller steers the quality tier of `atlas --window` by GPU
  time (`docs/parts/window.md`), so far on the CPU driver only. Resolution
  scaling is not an axis yet.
- The controller must not be fed the interval between presented frames: with
  vsync that is never below 1 T, so there is never headroom and quality never
  rises (simulated: tier 0 for ever where tier 2 fits). It needs the time spent
  working on the frame.
- The controller prefers calm to quality. A step down within 1920 frames of a
  step up counts as a failure even when the scene, not the tier, was the cause.
  Where the load swings faster than that, quality stays lower than it could
  be (see the table), and after it calms down each boundary with full back-off
  takes up to 1931 frames (32 s at 60 fps) to be tried again.
- A tier that holds for more than 1920 frames and then fails is followed, again
  and again: a rise over 5000 frames repeats every 2535 frames.
- Every retry of a tier that does not fit shows at least 3 slow frames. The
  controller does not predict the cost of a tier from its last failure.
- A steady load between 1.0 T and 1.1 T holds its tier although every frame
  misses the target.
- Slow frames more often than about every 40 frames all but block a long
  back-off wait (every 40 frames: 37 759 frames instead of 1674).
- Samples that lag 3 or more frames behind a tier change cost an extra tier for
  a while.
- All waits are counted in frames, so they are half as long at 120 fps.
- The pipeline for a new key is compiled on the render thread the first time
  it is used (a visible hitch on a real device). Needs warm-up at load and/or
  background compilation.
- Without `set_gpu_timing` the only hint of GPU time is the wall time from
  submit to fence (`gpu_wait_ns`).
