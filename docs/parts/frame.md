# Frame builder (`atlas_frame`, `atlas_engine`)

`Frame` is a fixed array of up to 32 `DrawPacket`s (pipeline key, ≤128 bytes of push constants,
vertex count), one of up to 128 tiles for each of [land, lakes, ice](land.md), [rivers,
borders](lines.md) and [roads](roads.md) (which corners, and 20 bytes that say where they are), one of
up to 128 [names](names.md) (which letters, and 32 bytes), and one of up to 128 tiles of
[buildings](houses.md) (which mesh, and 68 bytes). If there are [light and shadow on the
ground](relief.md) in it, it has the width of their image, too. Parts add to it; `Engine::render`
executes it. Building a frame performs no heap allocation and no Vulkan call, so its cost is known
before submission.

A frame is plain data that any safe code can write, so nothing in it is
trusted:

- `Frame::target` records the size and the output the packets were built for
  (`build_frame` fills it in). The engine refuses a frame built for another
  target: ray directions depend on the size, the program on the output.
- `Frame::turned` says how the display is turned that it was built for
  ([android](android.md#vulkan-on-android)). On a display that is turned another way it is
  not shown, and an engine without a display refuses it.
- Every packet is checked by the part it belongs to before anything of the
  frame reaches Vulkan (`atlas_globe::check_packet`): the program exists, the
  specialization constants are values its shader accepts (a boolean is 0 or
  1, sample counts are within bounds), the push-constant block is exactly the
  one the program reads, the vertex count is the part's. Vulkan itself checks
  none of this. Nothing of a refused frame is recorded or submitted
  (`e2e_packets_are_checked_before_anything_reaches_the_driver`).
- If the air comes out of [a table](atmosphere.md#the-table), the frame has the 8 numbers from which that is filled, and 8 more for
  the light of the Moon where anybody sees it. The engine refuses a frame whose packets read a table that it has no numbers
  for, or do not read the one that it has.
- Tiles name the land they were made for. The engine refuses them if it has another one
  or none, if they ask for corners that there are not, or if they are of ice or lines and the
  land has none (`e2e_a_frame_with_land_that_does_not_fit_is_refused`, `…_with_ice_…`,
  `…_with_lines_…`). It is the same with names, which also must not have a number that is none
  (`e2e_a_frame_with_names_that_do_not_fit_is_refused`), with buildings, whose programs are checked as
  those of packets are (`e2e_a_frame_with_other_buildings_is_refused`), and with light and shadow on the ground, if
  the engine's image has another width, or nothing that can be read yet
  (`e2e_a_frame_with_relief_that_does_not_fit_is_refused`). And with [what covers the ground](cover.md): the engine has to have
  it, somebody has to have told it what is where, and the frame's packets have to say the same as the frame
  (`e2e_cover_that_does_not_fit_is_refused`). It is the same with [photos of the ground](photos.md) (`e2e_photos_that_do_not_fit_are_refused`).

- `Frame::scale` is the wish for a world that is drawn smaller than the picture and
  [enlarged](pace.md#a-smaller-world-enlarged), and stays from frame to frame. In a window [`pace::Pace`](pace.md#what-chooses-the-scale) says it. `Frame::world` is the size that came of it. The engine
  refuses one that has no room in its image (`e2e_a_world_without_room_is_refused`).

- `Features`: which parts are on. `ALL` is the foundation (atmosphere and
  graticule); newer parts are named one by one, so that what was built and
  tested with this set stays what it was.
- `Scene`: what there is to show beside the globe (`build_frame_with`): the `Sky`, with
  activity and time for the parts that show something there, the land, if any, with what
  is on it, names and buildings, if any, the place of the Moon, the planets, or whatever else is a point of
  light, the stars, with how the sky is turned, and what the engine has of light and shadow on the
  ground. `build_frame` takes an ordinary night and nothing of all this.
- `View::density`: how many pixels of the screen look like one of an ordinary one. Lines are so many
  times as wide, and names so many times as large. It is a number from 1 to 8 (`MAX_DENSITY`):
  whatever else it is, infinite or none at all, is taken for the nearest of these.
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
created, 80 bytes sent per frame. (With land in the picture 184, and 20 for each tile:
[land](land.md#budget-asserted-by-tests). With lines 104 more, and 20 for each of theirs:
[lines](lines.md#budget-asserted-by-tests). With names 28 more, and 32 for each:
[names](names.md#budget-asserted-by-tests). With buildings 60 more, and 68 for each draw:
[houses](houses.md#budget). With the [Moon](moon.md#budget) 32 more. With
[planets](planets.md#budget) 128, and as many for each that can be seen. With [stars](stars.md#budget)
the same, and as many for all of them together. With the air out of [a table](atmosphere.md#budget) 32 for each picture from another
place or under another sun, by moonlight 64.)

## Adaptive quality controller

The rules, the guarantees and the proofs are in the module documentation of
`adaptive.rs`; every guarantee has a simulation test. In short, with T the
target frame time:

- **Down** when frames run long (3 slow frames, over 1.1 T, and a high average)
  or when too many do (*judder*: more than one slow frame in four, 120 frames
  if it is every other one).
- **Up** when there is headroom (average below 0.6 T) or when the tier above is
  expected to *fit*: the present frame time times the *cost ratio* of the two
  tiers is at most T, for 480 to 1920 frames. The controller learns that
  ratio, one per boundary, when it changes tier, from the fastest frames on
  both sides: a stall only ever makes a frame slower. What it learnt fades by
  1/10 000 per frame spent below the boundary, so a wrong ratio delays a try
  and never prevents it.
- **Two limits** for a picture that is drawn now and then, not one after the other
  (`Target`): T is what the work on it should take, L is when it is late. Only what
  is late costs a tier, and only the fastest of the last 16 to 31 frames, which show
  how little work there is, may earn a better one. A GPU with little to do slows
  down. On the development machine the same picture (160 x 100, an aurora) takes:

  | pause before each | 0 ms | 5 | 10 | 20 | 35 | 66 | 400 |
  |---|---:|---:|---:|---:|---:|---:|---:|
  | tier 2, fastest / middle, ms | 2.0 / 2.2 | 2.6 / 6.2 | 2.6 / 5.1 | 2.2 / 17 | 2.2 / 20 | 2.2 / 20 | 18 / 21 |
  | tier 3 | 4.2 / 4.4 | 4.5 / 7.7 | 4.9 / 9.7 | 4.5 / 18 | 4.5 / 24 | 5.0 / 24 | 12 / 27 |

  With one limit, a quarter of 1/15 s, that was taken for overload: a still aurora
  fell to tier 0 within two seconds, in eight runs of eight, though there was time
  for thirty such pictures. Now it is at tier 3 after two seconds, and stays there.
  In flight both limits are the same, and nothing has changed.
- **Back-off** per boundary: a step up that does not hold for 1920 frames
  doubles the next wait, up to 1920 frames; each 1920 frames held take one
  doubling back. At full back-off, headroom no longer earns a try if the ratio
  says that the tier above cannot fit, except below 0.51 T.

What that guarantees:

- **Changes are bounded, not absent.** A boundary between two tiers is crossed
  at most 15 + N/480 times in N frames, whatever the load and whatever ratio
  was learnt; at most 15 + N/960 if the upper tier never holds for 1920
  frames. The worst load found, by dynamic programming and replayed on the
  controller, crosses it 207 times in 100 000 frames (bound: 223).
- **No tier is lost for good.** With frames of at most 0.9 T the tier above is
  tried after at most 30 900 frames, at 0.8 T after 22 800, at 0.7 T after
  17 400, whatever came before. With the engine's costs, a tier lost to one
  stall of 3 frames is back after 495.
- **Hiccups are free.** At up to 0.9 T, bursts of up to 2 slow frames of any
  length, 9 or more frames apart, cost no tier. Two, because the third slow
  frame is where overload is acted on.
- **Overload** of 2 T or more steps down after 3 frames, of 1.2 T or more after
  at most 9, then one tier every 3 frames.
- **Recovery** at up to 0.5 T: 41 frames for the first step up without
  back-off, 1931 with full back-off.

With frames in flight a measurement arrives after the tier has changed.
`update_drawn_at` takes the tier that the measured frame was drawn at and
ignores those of another tier; `atlas --window` uses it, and leaves out frames
in which a pipeline was compiled. `update` is for callers without lag.

Cost: 7.5 to 8 ns per frame on the development machine (4 ns before the
ratios, measured the same way), 592 bytes (288), no heap.

### Simulated

Three controllers: milestone 1, milestone 2 (without ratios and judder) and
the present one. Each cell is tier changes / mean tier; tiers are 0 to 3
unless noted. 10 000 frames:

| load | milestone 1 | milestone 2 | now |
|------|---:|---:|---:|
| tier 0 0.5 T, tier 1 1.3 T | 20 / 0.00 | 20 / 0.00 | 20 / 0.00 |
| tier 1 creeps 1.0 to 1.2 T in 40 frames (review F9) | 357 / 0.46 | 20 / 0.02 | 20 / 0.02 |
| the same in 200 frames | 145 / 0.78 | 18 / 0.09 | 18 / 0.09 |
| the same in 1000 frames | 37 / 0.94 | 16 / 0.40 | 16 / 0.40 |
| the same in 5000 frames | 7 / 0.99 | 7 / 0.99 | 7 / 0.99 |
| tier 1 1.12 T ± 30 % noise | 28 / 0.01 | 20 / 0.01 | 20 / 0.01 |
| tier 1 0.9 T ± 30 % noise (tiers 0 to 1) | 1 / 1.00 | 7 / 0.98 | 7 / 0.98 |
| heat model with throttling | 26 / 0.60 | 14 / 0.39 | 14 / 0.39 |
| GPU slows by 30 % over 1000 frames, recovers, repeats | 80 / 0.57 | 18 / 0.21 | 18 / 0.21 |
| slow random walk (mean of 200 seeds) | 9.4 / 1.69 | 9.8 / 1.65 | 9.9 / 1.65 |
| fast random walk (mean of 200 seeds) | 70.7 / 1.35 | 11.9 / 1.04 | 11.9 / 1.04 |
| top tier never fits, heavy scene every 3000 frames (12 000 frames) | 62 / 1.07 | 34 / 1.84 | 34 / 1.84 |
| steady 0.9 T, 10 T hiccup every 60 frames, start at tier 2 | 2 / 0.02 | 0 / 2.00 | 0 / 2.00 |
| 120 ms compile on first use of a tier | 3 / 0.99 | 1 / 1.00 | 1 / 1.00 |
| every tier alternates between 0.4 T and 1.7 T | 0 / 3.00 | 0 / 3.00 | 3 / 0.07 |
| only tier 3 does, the others take 0.7 T | 0 / 3.00 | 0 / 3.00 | 5 / 2.04 |

The cases that need longer runs, 100 000 frames. "Engine costs" are the
14.4 / 20.0 / 29.4 / 68.1 ms that were measured for the four tiers, scaled so that tier 2
takes the time given; tier 2 is the best that fits. (That was when the air was gone through in steps [towards the
sun](atmosphere.md#the-way-to-the-sun), too. Now tier 3 takes 2.0 times what tier 2 does, and not 2.3 times. That is
easier: the tests of the controller have both.)

| load | milestone 1 | milestone 2 | now |
|------|---:|---:|---:|
| engine costs, 0.9 T, one stall of 3 frames at frame 1000 | 1 / 1.01 | 1 / 1.01 | 8 / 2.00 |
| the same with ± 10 % noise, a stall every 5000 frames on average | 67 / 1.02 | 65 / 1.02 | 72 / 1.84 |
| engine costs, 0.7 T: tier 3 (1.62 T) never fits | 0 / 2.00 | 0 / 2.00 | 14 / 2.00 |
| engine costs, 0.55 T: tier 3 (1.27 T) never fits | 114 / 2.00 | 114 / 2.00 | 52 / 2.00 |
| tier 3 takes 1.7 T until frame 30 000, then 0.93 T; the others 0.55 T and more | 0 / 2.00 | 0 / 2.00 | 3 / 2.68 |

One frame of 2.4 T, 4 T or `u64::MAX` ns at a steady 0.9 T (review F10): one
tier lost with milestone 1, none since. Costs 0.44 / 0.65 / 0.95 / 2.2 T,
measured two frames late, and a 120 ms compile at the first use of a tier:
from tier 3 down to 1 for ever with milestone 2, to tier 2 and no further now.

### Alternatives measured

- The smallest fix proposed by the first review (window of `30 << backoff`
  frames, one shared back-off, consecutive raw frames) solves F9 as reported
  (20 changes) but not a rise over 60 frames (312), and keeps tier 3 for ever
  when frames alternate between 1 T and 2 T.
- Overload on raw frames alone: 86 % of the time at tier 0 with the 0.9 T ± 30 %
  load above, against 2 % with the average as a second condition.
- No clamp on the samples: hiccups must be 102 frames apart instead of 9.
- Restarting the headroom count at every slow or dead-band frame: after a full
  back-off, a hiccup every 500 frames prevents recovery for ever. Taking back
  30 and 1 instead costs 0.3 to 2.3 more changes per 10 000 frames on the
  random walks.
- One back-off for all tiers: quality 1.22 instead of 1.84 in the "top tier
  never fits" case.
- One count for headroom and fit, with a wait of 30 frames: 14.1 changes on the
  fast random walk instead of 11.9. Waits of 120 or 240 frames for a fit: 10.4
  to 11 on the slow one instead of 9.9.
- The ratio from the averages instead of the fastest frames: the stall that
  caused the change is taken for the cost of the tier, and the tier stays lost.
- Learning the ratio at every step down: 16 changes instead of 14 in the heat
  model, and a needless try after each load that jumps.
- Letting the ratio veto a try before full back-off: 14 to 16 changes instead
  of 18 when the GPU slows and recovers, and quality 0.43 to 0.49 instead of
  0.21. Better, but an existing test asserts the 18 changes.
- Letting it veto below 0.51 T too: breaks the recovery guarantee.
- Judder at one slow frame in five: random noise around an affordable average
  sets it off.
- Trying an unknown tier after 1920 frames in the dead band: a steady 0.9 T
  must hold for 10 000 frames (an existing test). The fading ratio makes the
  first try after 10 986 at the earliest.

## Known flaws

- One render pass and one colour target for the picture, after at most two small ones that fill tables of the air. The
  land comes first, then what stands on the globe, with a [depth buffer](depth.md), then the globe and names after it, and
  nothing in another order.
- The engine knows all parts by name (`resolve_pipelines` and `pipeline_for` the globe's program,
  `LandLayer` the land's, `NameLayer` those of names, `HouseLayer` the corners of buildings, and
  `StarLayer` has the stars, which the globe's
  program draws). One with programs of its own needs a new arm in the engine, or the table of parts that
  would replace them ([architecture](../ARCHITECTURE.md)).
- The packet check bounds what a program is asked to do, not what a frame
  costs: a hand-built frame may hold thirty-two packets of 8192 x 128
  samples. `build_frame` never asks for more than one packet of 32.
- The adaptive controller steers the quality tier of `atlas --window` by GPU
  time (`docs/parts/window.md`), so far on the CPU driver only. While something moves
  [`pace::Pace`](pace.md#what-chooses-the-scale) does, which says how large the world is drawn, too, and leaves the tiers to
  this one: it hears no time then, but whether this tier fits.
- The controller must not be fed the interval between presented frames: with
  vsync that is never below 1 T, so there is never headroom and quality never
  rises (simulated: tier 0 for ever where tier 2 fits). It needs the time spent
  working on the frame.
- **With the air out of a table a tier says nothing any more**, but how many samples northern lights get where a pixel sees more
  than 9 km of them: from nearer by they come [out of an image](aurora.md#out-of-an-image). The
  controller goes on choosing, and nothing changes: not the picture, nor what it costs
  ([pace](pace.md#what-a-tier-still-says)). What gives way is the size of the world.
- **Without the table every tier change is a visible step in brightness.** In SDR over the day
  side, 0 to 1 changes 52 to 78 % of the lit channels by 2 or more codes (mean +1.5 to +2.0,
  at most 38), 1 to 2 changes 1 to 5 % (at most 14), 2 to 3 hardly any. A try that
  fails is a blink of at least 3 frames, each of which also misses the target.
  Cross-fading the tiers or matching their mean brightness would hide it;
  neither exists.
- The controller learns by trying, so there are blinks where milestone 2 had
  none: a load that stays between 0.6 T and 0.9 T under a tier that cannot fit
  is disturbed every 4700 to 30 000 frames (1.3 to 8 minutes at 60 fps).
- What it knows it uses late: a tier that does not fit is tried six times in
  the first 1900 frames before the ratio may stop it, and below 0.51 T it is
  tried once per 1923 frames for ever, because the recovery guarantee forbids
  to trust the ratio there.
- **GPU frequency governors are the open risk; measure one on the first
  phone.** A governor that slows the GPU until it is 80 to 90 % busy makes
  every tier look expensive, and a tier that fits at full clock starts at the
  low one. Simulated with costs of 0.10 / 0.18 / 0.30 / 0.55 T at full clock,
  from tier 0, with an ideal governor and clocks in eighths: goals of 80 and
  90 % reach tier 3 after 38 000 frames (11 minutes) if the governor reacts
  within two frames, and never go beyond tier 1 if it takes three or more,
  because overload is acted on in three. Milestone 2 stayed at tier 1 in both
  cases. (This also said that a goal of 70 % reaches tier 3 at once. That hung
  on a hair: tier 2 then takes 0.6 T, which is where headroom ends. With costs
  1 % lower it is so. With costs 1 % higher it takes three minutes, or for
  ever if the governor takes three frames.) Linux' `simple_ondemand` looks
  every 0.1 s in Arm's driver, which is six frames. On the
  [computed phone](pace.md#governors) it then takes five minutes from tier 2
  until tier 3 is tried, and five frames until it is given up, every time.
  (Over a camera at rest it is known to happen, and dealt with: see "Two limits".)
- The controller prefers calm to quality. A step down within 1920 frames of a
  step up counts as a failure even when the scene, not the tier, was the cause:
  a stall just after a step up doubles the next wait. Where the load swings
  faster than that, quality stays lower than it could be (see the table), and
  after it calms down each boundary with full back-off takes up to 1931 frames
  (32 s at 60 fps) to be tried again.
- A tier that holds for more than 1920 frames and then fails is followed, again
  and again: a rise over 5000 frames repeats every 2535 frames.
- A ratio can be wrong for a while: after a stall long enough to cost two tiers
  at once, or when the scene changes what a tier costs. It heals within the
  waits given above, which is up to 8.6 minutes at 60 fps.
- Judder is acted on whatever its cause. If something else than the tier makes
  every other frame slow (the CPU, another program on the GPU), quality goes
  down to tier 0 and gains nothing.
- Up to one slow frame in four is tolerated for ever: 2 frames of 7 T in every
  11 (free by guarantee), one of 5 T in every 5, one of 3 T in every 4. So is a
  steady load between 1.0 T and 1.1 T, at which every frame misses the target.
- Slow frames more often than about every 40 frames all but block a long
  back-off wait (every 40 frames: 15 759 frames instead of 1674; every 31 or
  less: for ever).
- `update` with samples that lag behind a tier change learns wrong ratios: with
  a lag of 3 frames and costs of 0.3 / 0.5 / 0.9 / 1.6 T it changes tier 203
  times in 100 000 frames, `update_drawn_at` 9 times.
- All waits are counted in frames, so they are half as long at 120 fps.
- The pipeline for a new key is compiled on the render thread the first time
  it is used (a visible hitch on a real device). Needs warm-up at load and/or
  background compilation.
- Without `set_gpu_timing` the only hint of GPU time is `gpu_wait_ns`:
  offscreen the wall time from submit to fence, on a surface the time spent
  blocked, which with vsync *grows* as the load gets lighter. It must not feed
  the controller.
