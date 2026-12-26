# Architecture

## Shape

```
atlas_sys       asks the system: files, time, memory, threads, output, numbers
atlas_math      f64 vectors, quaternions                      (no unsafe)
atlas_geo       WGS84, sun, Moon, planets, stars, tiles       (no unsafe)
atlas_camera    6-DoF free-fly camera in ECEF                 (no unsafe)
atlas_frame     frame vocabulary: packets, features, tiers    (no unsafe)
atlas_globe     globe part: one draw, and one for each planet (no unsafe)
atlas_land      land, lakes, ice, rivers, borders, roads      (no unsafe)
atlas_text      outlines and images of letters                (no unsafe)
atlas_names     names of places: which ones, and where        (no unsafe)
atlas_relief    how steep the ground is, as an image          (no unsafe)
atlas_ground    the ground as a surface with real heights     (no unsafe)
atlas_cover     what covers the ground, or photos of it: which tiles, and where (no unsafe)
atlas_buildings from outlines and heights to meshes           (no unsafe)
atlas_houses    buildings that stand there, and their light   (no unsafe)
atlas_spirv     GPU programs: packed, cut to what is on       (no unsafe)
atlas_measure   counting allocator, FrameStats, Budget
atlas_vk        raw Vulkan ABI + run-time loader
atlas_gpu       the only creator/destroyer of Vulkan objects
atlas_engine    builds frames from parts, executes them, reports cost
atlas_window    opens a window, reports input (macOS, Android)
atlas_gate      strict readers for data from outside, and
                every request that may ever leave             (no unsafe)
atlas_live      when somebody is asked, what is kept of it    (no unsafe)
atlas_store     which blocks of the Earth are in memory       (no unsafe)
atlas_png       screenshot writer                             (no unsafe)
atlas_app       `atlas`: pictures, measurements, flying       (unsafe: `main` alone)
atlas_android   the same as a library, which Android loads
assembler       makes the world's files; does not ship        (no unsafe)
assets          what it made: land, lakes, ice, rivers, borders, heights, names, letters, stars
tests/e2e       edge-to-edge tests + f64 references          (no unsafe)
tests/ends      a program that fails, linked as `atlas` is    (unsafe: `main` alone)
tests/pace      a computed phone, on which tiers are chosen   (no unsafe)
tests/mutants   deliberate defects the tests must notice
xtask           dev tasks (shaders, ABI probe, mutants, ci)   (no unsafe)
```

Dependencies point downwards only. Parts (`atlas_globe`, `atlas_land`, `atlas_names`, `atlas_houses`,
later terrain, ...) never see Vulkan: they turn a `View` into what a `Frame` holds, and say
what their programs can execute. The engine executes it. It knows the five parts by name, and they
have little in common. The globe is one draw whose program depends on the settings, and the same
draw again, but smaller, for each planet, and once more, with three corners for each star, for all
stars. The land is many draws with up to five programs that never change, before the globe, in parts
of the pass of its own. Names are many draws with one program, after the globe, over what it has
drawn. Relief draws nothing by itself: it is an image that the globe's program reads, and that the
first frames fill. What covers the ground is another one, whose tiles come and go with what is in view
(`cover.rs`). Houses are many draws with two programs, before the globe, which is behind them. Lakes
and ice came as more tiles of the same kind (`Layer`), rivers and borders as tiles of another kind
(`Line`) that are chosen with them, and roads as more of those. A table of parts was meant to replace
the names when the second one arrived, and then when a third one did. With five of them there is still
nothing that such a table would say more shortly than the engine does with one file for each of the
four that came later (`land.rs`, `names.rs`, `relief.rs`, `houses.rs`), one for the memory of the
stars (`stars.rs`), and one for what a picture takes in which something stands (`depth.rs`).

"No unsafe" is not a remark: those crates carry `#![forbid(unsafe_code)]`, and
`e2e_unsafe_is_fenced` fails when a crate outside the list of seven does not. The program has one file
besides, `atlas_app/src/bin/atlas.rs`, where the system starts it: a `main` with C's types, and two
functions that nothing calls, but that Rust's other libraries ask for.

What ships does without Rust's standard library: every crate from `atlas_sys` to `atlas_app` is
`no_std`, and what it needs of the system it has from `atlas_sys` (`docs/parts/sys.md` says why, and
what that library did silently). Tests, the assembler and `xtask` have it.

## One frame

```
Camera (f64 ECEF) ──► build_frame ──► Frame {≤32 DrawPacket, ──► Engine::render ──► display
                       parts emit        ≤6 x 128 tiles,         check packets;       or
                       packets, tiles,   ≤128 names,             pipelines from a     pixels
                       names, houses     ≤128 tiles of houses}   bounded cache;
                                         fixed arrays,           record; submit
                                         no heap, no GPU
```

1. **Build** (`atlas_engine::build_frame_with`): every enabled part adds what it
   draws to a `Frame`. A packet is a pipeline key (shader id + the shader's
   settings), up to 128 bytes of push constants and a vertex count. A tile of land, lakes,
   ice or lines says which corners it has and, in 20 bytes, where it is. A name says which letters
   it has and, in 32 bytes, where it is, how large, and how clear. A tile of houses says which mesh it
   is and, in 68 bytes, where it is. No
   allocation, no Vulkan calls. What the frame will cost is known before
   anything is submitted. The frame records the size and output it was built
   for.
2. **Execute** (`Engine::render`): check every packet and the target (nothing of a refused frame is
   recorded), resolve keys to pipelines (the program cut to the parts that are on and compiled on
   first use, LRU-bounded), record one render pass (in two parts if there is land in the picture, in
   three with lines; the last one has a depth buffer and four samples for a pixel if something stands
   there, `docs/parts/depth.md`), and before it a small one if [the table of the
   air](parts/atmosphere.md#the-table) has to be filled anew, submit. If the frame has its world drawn smaller a
   second pass enlarges that, and names are drawn there (`docs/parts/pace.md`). Until light and shadow on the ground are
   all there, some tiles of them are copied into their image before that pass. Offscreen it then waits and
   reads the picture back; on a surface two frames are in flight (`docs/parts/present.md`).
3. **Report**: `FrameStats`: draws, binds, push bytes, pipelines compiled,
   heap allocations, GPU memory, presents, timings. The engine counts these
   itself; the tests count the Vulkan commands once more on their way into
   the driver and require the two to agree (`docs/parts/measure.md`).

## Precision

The Earth is 6.4e6 m; `f32` resolves 0.5 m there. So:

- All world math is `f64` (`atlas_math`, `atlas_geo`, `atlas_camera`).
- Each part narrows to `f32` once, when packing its packet, in a frame chosen
  so that the narrowed numbers are small or well-conditioned.
- The globe uses *unit space* (ECEF scaled so the ellipsoid is the unit
  sphere) and ships the cancellation-prone term `|o|² − 1` precomputed in
  `f64`. The shader's ray/ellipsoid intersection then stays exact enough to
  place the horizon within 1 px from 2 m above the ground, even at 0.25° field
  of view, where `f32` would be 4 to 6 px off
  (`e2e_horizon_is_exact_under_a_telephoto_lens`).
- The land counts places in whole steps from the one under the viewer. Integers are
  exact, small ones stay so in `f32`, and a place has the same numbers whatever tile it
  is taken from, so that nothing opens between two (`docs/parts/land.md`).
- Houses count steps of 3 cm from the middle of their tile, in 16 bits. What the viewer is away from
  there is taken off in `f64` (`docs/parts/houses.md`). The ground with a surface counts whole steps of its grid
  from a place that is close to the viewer (`docs/parts/ground.md`).

## Parts that are off are absent

Four levels, all in use:

1. **Frame level**: a disabled part emits no packets and no tiles.
2. **Program level**: optional code inside a shader is behind specialization
   constants, whose values are part of the pipeline key. A driver never hears of
   them: `atlas_spirv` writes the values into the program and cuts out what can
   then never run, before the driver compiles it
   (`e2e_the_driver_gets_the_parts_that_are_on_and_nothing_else`). With a driver
   that keeps such code a frame without optional parts took four times as long
   (`docs/parts/spirv.md`).
3. **Key normalisation**: settings of a disabled part are removed from the key
   (`atlas_globe::pipeline_key`), so they can never cause a recompile. What
   changes with time for a disabled part is left out of the packet as well.
4. **Objects**: a part that needs memory and objects of its own on the GPU has them only
   while it is on. `Engine::set_land(None)` leaves nothing of the land behind, one
   without ice has none of the ice's programs, and one without lines no image for them. It is the
   same with `Engine::set_names(None)`, `Engine::set_stars(None)`, `Engine::set_relief(None)`,
   `Engine::set_cover(None)`, `Engine::set_photos(None)`, `Engine::set_houses(None)` and `Engine::set_depth(false)`.

A part that is on but has nothing to show is off for that frame: the frame builder
leaves out an aurora of which `atlas_globe::look` finds that it would not show, and
without land in the picture a frame is the one it always was, as one without ice, lines, names or relief
is that of a world without any. While something moves, what is on the ground is an exception: what is out
of sight may be in sight in the next picture, and to make another program for that takes a phone longer
than many pictures. So one program draws all of it that is on, and the picture is the same
([gpu](parts/gpu.md#one-program-for-a-whole-flight)).

A build that leaves a part out entirely is not possible yet. A part that is a crate of
its own, as the land is, could have a cargo feature in `atlas_engine` for that.

## What a new part touches

There is no table that a part enters itself in. These are the places where the Moon, the planets and the
stars had to be made known, one after the other, in the order in which one gets on with it. If one of them is
forgotten, the compiler or a test says so, but for the documents and for what makes a still picture old.

**A switch in the globe's program:**

1. `atlas_frame`: a bit in `Features`. It does not go into `Features::ALL`. All settings
   that there are, are taken, so there is one more (`MAX_SPEC_WORDS`).
2. `shaders/globe.frag`: a `constant_id` and the code behind it. `globe.vert` if the corners need it.
3. `xtask/src/main.rs`: the values that the setting may have, in `SHADERS`, for each program that has it. Then
   `cargo run -p xtask -- shaders`, which writes `shaders_gen.rs` and needs Android's NDK.
4. `atlas_globe`: `SPEC_WORDS`, the setting in `pipeline_key` (0 when the part is off, and whatever else is
   for it alone), the values that are let through in `validate`, and what the part needs in the packet.
5. `atlas_engine`: what it has to be told, in `Scene`, and when it is left out, in `build_frame_with`.
6. `atlas_app/src/lib.rs`: the usual set of parts, `--no-...`, the help, and the line `frame` of `--measure`.
   In `fly.rs` the key, in `KEYS` and in `SCRIPT_KEYS`, and *what makes a still picture old* (`looks_the_same`).
7. Tests that go through all parts: `programs.rs` (`PARTS`, and how large the programs are), `rules.rs`
   (`PARTS`, and what each may cost), `soundness.rs` (packets that are wrong) in `tests/e2e/tests`, and
   `options.rs` (the usual set) in `atlas_app/tests`. The tests of the sky there (`moon.rs`, `night.rs`,
   `planets.rs`) each have the set of parts that they draw with.
8. Documents: one for the part in `docs/parts`, with its budget, measurements and known flaws, and its line in
   `README.md`, `ROADMAP.md`, `globe.md`, `spirv.md` (sizes, which a test compares) and `window.md` (keys).

**If it brings a file**, also: a reader in `atlas_gate`, with limits, and tests with damaged files; a writer in
`assembler` and a command in `xtask`; the file in `assets`, with whose it is beside it; `named_file` and an
option in `atlas_app`; the list `maps` in `xtask/src/bundle.rs`, for a Mac and for phones; and `docs/DATA.md`,
`docs/parts/gate.md` and `docs/parts/assembler.md`.

**Another kind of area or line** is one more `Layer` or `Line` in `atlas_frame`. `atlas_land`, the engine's
`land.rs` and the assembler go through all there are. New are its file, its switch, its colour, and the way the
globe's program puts it over the others.

**Another part with programs of its own**, as names have, is a crate that makes tiles or the like out of a
`View`, and one file in `atlas_engine` that has its objects on the GPU, and leaves none of them behind when it
is switched off (`names_life.rs` shows how that is tested).

And for each: tests in the ledger, planted bugs in `tests/mutants`, and the numbers in `README.md`, which
`xtask ci` compares.

## Adaptive quality

`atlas_frame::adaptive::Adaptive` is a deterministic controller: quick to
step a quality tier down when frames run long, slow to step up. A dead band
and a back-off per tier boundary bound the number of tier changes: at most
15 + N/480 per boundary in N frames, whatever the load
(`docs/parts/frame.md`). Parts map tiers to concrete costs (the atmosphere
maps them to ray-march sample counts). In the window it is fed with the time
the GPU works on a frame (`docs/parts/window.md`). While something moves `atlas_frame::pace::Pace` stands before it: from how
much the GPU does in a second it reckons how many pixels of the world fit into a picture, and says whether a tier does
(`docs/parts/pace.md`).

## Output and HDR

The scene is computed in scene-linear BT.709 where 1.0 is a white Lambertian
surface in full sun. The last pass applies the output transform, selected by a
setting of the program:

| mode      | target format            | transform                                   |
|-----------|--------------------------|---------------------------------------------|
| linear    | R16G16B16A16_SFLOAT      | none (compositing, tests)                   |
| SDR       | R8G8B8A8_UNORM           | ACES-fit tone map, sRGB OETF                |
| HDR10     | A2B10G10R10_UNORM_PACK32 | BT.2020 primaries, 1.0 = 203 cd/m², PQ      |

The two with few steps per colour are dithered, so that slow gradients show no
bands (`docs/parts/output.md`).

The globe draws every pixel once and nothing needs the linear image after it, so the transform is
folded into its program: one write per pixel. That is the cheapest possible frame on a tile-based
GPU, and the frame builder will keep choosing it whenever no later pass needs the linear image. The
land does not change it. It comes before, as a mask that the globe's program reads, and so do
lines. Names come after it, and go over the picture as it is stored: they have their colours in
the values of each output.

## Vulkan

- Baseline: Vulkan 1.1 (older is refused), classic render passes (best fit
  for tile-based mobile GPUs: explicit load/store, subpasses stay on-tile).
- No link-time dependency: the library is opened at run time, either a Vulkan
  loader or a driver by itself. A program in an application bundle opens the
  driver in its bundle and nothing else (`docs/DRIVERS.md`).
- Bindings are hand-written (`atlas_vk`) and verified by a C compiler against
  the real `vulkan_core.h`: sizes, offsets, constants, the type of every field
  and every function signature (`docs/parts/vk.md`).
- `atlas_gpu` owns every object and counts every byte. Its safe functions
  check their arguments before the driver sees them; everything that takes a
  raw handle is `unsafe` (`docs/parts/gpu.md`). The tests count creations
  against destructions at the driver.

## Data in, requests out

One crate, `atlas_gate`, owns every byte of foreign origin: bounded readers, limits set by the
caller, a strict grammar per format, conversion to engine types. It works on bytes in memory and
opens nothing. So far it takes files out of ZIP archives, areas, lines and points out of shapefiles,
columns out of the tables beside them, nodes, ways and relations out of OpenStreetMap's files,
heights of the ground, what covers it and photos of it out of GeoTIFF, outlines of letters out of typefaces, stars out of a list, and
the Kp index out of what GFZ Potsdam answers (`docs/parts/gate.md`).

Map data goes this way: a file from outside → the gate → `atlas_geo`'s types → the assembler, which
cuts them into tiles and simplifies them for each level of detail → a file of the engine's own, in
`assets` → the gate again, in the program. The first half happens on a developer's machine
(`docs/parts/assembler.md`). What it makes is read as strictly as anything else, and `atlas_land`
and `atlas_names` draw it (`docs/parts/land.md`, `docs/parts/lines.md`, `docs/parts/names.md`).
These files are read whole. One that has all layers of areas and lines, and of which only what is in
view has to be read, exists as well, and so does what says for every picture which of its blocks to
read and which to forget (`atlas_store`). `atlas_land` and the engine draw what is there of it, and
`atlas --world` reads it on a thread of its own (`docs/parts/store.md`). The heights of the ground go
the same way, but tile by tile, for the file may be larger than memory (`docs/parts/heights.md`).
So do what covers the ground and photos of it (`docs/parts/cover.md`, `docs/parts/photos.md`).
`atlas_relief` makes slopes of them, which the engine keeps in an image (`docs/parts/relief.md`), and
`atlas_ground` pieces of a surface (`docs/parts/ground.md`). What covers the ground has such a file too, which
is read tile by tile, and `atlas_cover` says which (`docs/parts/cover.md`). Photos of the ground go the same way (`docs/parts/photos.md`).
Buildings go it as well, out of OpenStreetMap, into a file with outlines and heights. `atlas_buildings`
makes meshes of them when a tile is loaded (`docs/parts/buildings.md`), and `atlas_houses` draws them,
those of one file and all of them at once so far (`docs/parts/houses.md`).

Which files of the program reach outside at all, for what and how often, is a list in
`tests/e2e/tests/rules.rs`. One more use of a file, a socket, a system function, a system library or
an Objective-C class fails `e2e_the_program_reaches_outside_in_known_places_only`, and so does a
file that becomes part of the program or a program that runs while it is built. That keeps habit and
convenience from making a second way in. It is a check of the text, not a wall: it does not see
which functions are looked up by name at run time (today only Vulkan's), what a listed class can do,
or what a macro was made to hide. The program opens no connection, unless somebody has turned that on:
by `--live` on a Mac, or with a tap on a phone, in the package that can use the internet.
What it may ask for then is in `atlas_gate::ask`, as a list of which nothing else can be made: a test
writes out every request there can be, and `atlas --requests` prints them (`docs/parts/ask.md`). When
it asks, and on which thread, is in `atlas_live`, and so is the one place from which something is
sent, by a connection that `atlas_sys` has on a Mac, and on such a phone from Java. See `docs/ROADMAP.md`, increment 4.
