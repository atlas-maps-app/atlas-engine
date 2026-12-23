# Testing

```
cargo test --workspace          # every test
cargo run -p xtask -- ci        # ledger and mutants against git, SPIR-V,
                                # format, warnings, every test, release
                                # build, the README's numbers, Android
                                # type-check
cargo run -p xtask -- mutants   # every deliberate defect must be noticed
cargo run -p xtask -- mutants land_,gpu_mask 2/4
                                # only those with one of these in their names,
                                # and of them the 2nd, 6th, 10th, ...
```

## Edge to edge

`tests/e2e` drives the engine the way an application does: a camera goes in, a
frame is built, executed on a real Vulkan implementation, and the pixels are
read back and judged. Four kinds of judgement, in order of preference:

1. **Independent expectation.** What the picture must be is worked out in
   `f64` without the engine:
   - `geometry_strict.rs`: hit or miss from the geodetic altitude along the
     ray, limb sizes from closed forms, graticule lines from the forward
     projection of geodetic positions.
   - `atmosphere_reference.rs`: single scattering integrated in ECEF metres.
     The converged shader matches it within 0.14%, tier 3 within 2% to 18%
     depending on the regime.
   - `land.rs`: Natural Earth's own polygons, asked in latitude and longitude
     with rays through every pixel. They know nothing of tiles, levels or the cube.
     Where those are too coarse, close to the ground, the outlines of the finest
     tiles are asked, still with rays. `lakes_and_ice.rs` does the same for what is on
     the land.
   - `lines.rs` and `lines_anywhere.rs`: how far it is from each of 64 places in a pixel to the
     next river or border, and how wide that is as seen from there. It knows nothing of tiles,
     levels or triangles either, nor of the way a shader finds out how much of a pixel is covered.
     Nor does it look for lines at places in a picture, but in directions from the viewer. The first
     asks lines that ship, and lines made up on a map; the second goes where drawing them is
     difficult: close to the ground, to the horizon, through wide lenses, on flat pictures and
     dense screens.
   - `reference.rs` renders whole pictures with colours. It shares no code
     with the shader but three methods: the unit-sphere intersection (in
     `f64`), the pinhole ray model and the graticule's antialiasing formula.
     That is why `geometry_strict.rs` exists, which uses none of them.
   - What all of them share with the engine is `atlas_geo` (geodetic
     conversion) and the axes of `atlas_camera`.
2. **Physical property.** The limb is blue by day and dark by night, sunsets
   are red low and blue high, the midnight sky is exactly black.
3. **Exact accounting.** Draw calls, bytes, allocations, GPU memory and object
   counts are asserted as equalities.
4. **Counting from outside.** The engine's statistics are its own bookkeeping.
   In the tests every Vulkan command is also counted on its way into the
   driver (`docs/parts/vk.md`, call tracing), and how often a steady frame
   calls each command is asserted. So are their order and every argument
   (journal): a barrier with the wrong mask changes neither the counts nor the
   picture a CPU driver draws. Every test that uses the GPU also fails if
   a semaphore, a fence, a command buffer or a destroyed object was used out of
   order, or something was drawn beyond the end of an image (order watch). What a
   driver rarely says (out of date, surface lost, out of memory) is said in its place
   (answers): `failing.rs` lets every call that something consists of fail in turn and
   requires that nothing is left behind. In a program that a test starts, the
   environment says it (`ATLAS_ANSWERS`).

Golden images are avoided: they pin whatever the code did the day they were
taken, on one driver.

Readers of foreign formats (`atlas_gate`) are held against the programs that everybody else reads
and writes the format with, as far as the development machine has them: the decompressor against
zlib, by what that wrote and by what it says about the same with every single bit wrong in turn; ZIP
by what four packers wrote. It is stored beside the tests, with the scripts that asked. Shapefiles,
the tables beside them, OpenStreetMap's files and the engine's own are written by the tests
themselves, after the descriptions of the formats: what their author misunderstood goes unnoticed
there. One real shapefile is in the repository (Natural Earth's coarsest land).

## Vulkan driver for tests

GPU tests never skip. They look for, in order:

1. `ATLAS_VK_LIB=/path/to/library` (a Vulkan loader or a bare driver),
2. a SwiftShader CPU driver (`libvk_swiftshader.dylib`) inside any
   Chromium-based application in `/Applications`,
3. the engine's default search (bundled, then system `libvulkan`).

SwiftShader is a complete, deterministic CPU implementation of Vulkan, which
makes the suite runnable on machines and CI runners without a GPU. Timings
from it say nothing about real GPUs; only a *ratio between configurations* is
asserted (`e2e_parts_that_are_off_cost_nothing`).

Known flaw: the second step loads whichever application's library comes first
by name, so what the tests run on depends on what is installed, and code from
another application's bundle is loaded into the test process. Set
`ATLAS_VK_LIB` to choose.

The window tests (`crates/atlas_app/tests/window.rs` and `night.rs`) open a small
window for about ten seconds each, without taking the keyboard. They need somebody logged in at
the screen, which may be locked. On platforms without window code they require
the program to say so.

Not covered: validation layers (none installed here) and real GPUs of any
kind. Both are roadmap items; until then correct Vulkan usage rests on review,
on the argument checks, on the asserted command lists and on the order watch.
The command lists say what the author believes the specification asks for, with
the reasons beside them (`commands.rs`); a validation layer would be a second
opinion.

## The ledger

`tests/e2e/LEDGER.txt` lists every test in the workspace with a hash of its
code and is append-only. `e2e_test_ledger_is_append_only` fails when a listed
test disappears, is new, has changed since its newest hash line, or could be
kept from running (`#[ignore]`, `#[cfg]`, a macro, a file no crate root
reaches). Files that exist for tests only have one more line, `<helpers>`, with
a hash of everything in them that is not a test: tolerances, tables, helper
functions, the references. `xtask ci` also fails when a listed test did not run
and pass, when a line of the merge base with `origin/main` is missing (without
an `origin/main` it can only compare with HEAD, and says so), or when a test or
a mutant that was ever committed is gone.

Register new tests, and changed ones after justifying the change in the commit
message, with:

```
ATLAS_LEDGER_UPDATE=1 cargo test -p e2e --test ledger
```

Run it once after merging branches as well.

The hash stops accidents, not a forger: whoever changes a test can append its
new hash, which shows as a line in the diff. Not covered: helper code inside a
`mod tests` of a crate that ships.

## Mutants

A test that passes proves little unless it fails when the code is wrong.
`tests/mutants/` holds deliberate defects, each naming the test that must
notice it. `xtask mutants [NAME,...] [K/N]` applies each one to a copy of the
repository in a temporary directory (the working tree is never written to),
runs that test and fails if a defect survives, or if it kills only by not
compiling. Several shares at the same time (`1/4`, `2/4`, ...), each in a copy of its
own, do the work of one run. The ledger's own test is no kill unless the mutant names
it: it fails for every edit of a test. See `tests/mutants/README.md`.

There is no time limit yet: a defect that makes a test loop for ever hangs the
run. `ci` does not run the mutants.

## Guard rails

- **SPIR-V.** `cargo test` checks that the checked-in SPIR-V was generated from
  the present shader sources (by a hash); `xtask shaders --check`, part of
  `ci`, compiles them again and compares every word. It needs the same `glslc`
  version that made them.
- **Parts that are off.** `e2e_disabled_parts_are_unreachable_in_the_gpu_program`
  walks the shipped SPIR-V with a part's constant off and requires that no
  path leads to the part's code, which it knows by the functions it calls and
  the settings it reads. `e2e_the_gpu_program_stays_within_its_budget` holds
  the number of instructions and loops that can run, for every set of parts, to
  a contract: that catches work of any kind that slips out of a part's `if`.
  `e2e_the_driver_gets_the_parts_that_are_on_and_nothing_else` looks at every
  program on its way into the driver: with any set of parts it is the code that can run, all of
  it, and no other. (With each of the four outputs. The 192 sets with lines have one of them each.)
- **Packed programs.** The application carries its shaders in a packed form, which the Rust
  compiler makes of the checked-in words. Two tests in `programs.rs` look at all seven on their
  way into the driver: they are those words again, or what is left of them where parts are off.
- **Cut programs.** `xtask shaders` cuts every shader in every combination of its
  settings and has `spirv-val` check each result, so a shader that cannot be cut
  is never checked in. `spirv-val` is itself put to the test each time: with half a
  shader, which it has to refuse.
- **Several checkouts.** With a build directory shared between checkouts,
  cargo may run a test binary built from the other one's sources. The guards
  ask at run time which checkout they belong to, and `ci` builds in the
  checkout's own `target`. A plain `cargo test` with a shared directory can
  still run stale tests.
- **`unsafe`.** Only five crates may contain it, and none may export a macro
  that contains it. Whether what is inside them is
  sound is a matter of review.
- **Ways in.** `e2e_the_program_reaches_outside_in_known_places_only` compares what
  the sources reach for outside of the program with a list, and says what it
  cannot see (`docs/ARCHITECTURE.md`).
- **Claims.** `ci` compares the numbers in `README.md` with what is there: how
  many tests and mutants there are, how much of the Vulkan interface was
  verified, how large the program is. A program over 600 KB fails. The numbers
  in the other documents are measurements, with nothing to compare them with, but for the sizes of
  the GPU's programs: a test holds `docs/parts/spirv.md` against them.
- **Dependencies.** Every manifest entry must be a path inside the repository.
  Foreign code pasted into a crate would not be noticed.
- **Minimum Rust version.** `rust-version = "1.85"` is the minimum of the 2024
  edition, not a tested claim: the suite runs on the installed toolchain only
  (1.100).

## Artefacts

Tests write the frames they judged to `target/e2e-artifacts/*.png` (tone
mapped) so a failure can be looked at.

## What the suite pins today

| area | tests |
|------|-------|
| Vulkan ABI | layouts and constants, field types, function signatures against `vulkan_core.h`; with three deliberately wrong sets of each of the last two rejected |
| Sun | within 0.015° of a VSOP87 series from 1950 to 2050, sidereal time within 0.03 s of its definition; brightness of ground and sky in proportion to its illuminance |
| Ellipsoid | silhouette to a tenth of a pixel in 75 poses; closed-form limb size; horizon within 1 px from 2 m, also at 0.25° field of view; colours from orbit; flattening (a sphere fails); 48 random poses from 30 m to 30 000 km at any attitude |
| Graticule | lines on *geodetic* parallels and meridians (geocentric fails by about 11 px), centres within 0.04 px and widths of 2 px seen from above, near the corner of a 90° picture and down to 3° above the horizon; meridians end at 85°; colour in all channels |
| Atmosphere | `f64` reference (the model, and every tier by regime), forward peak, Beer-Lambert on the ground, black planet shadow; limb colours day and night, orbital sunset by altitude, sky from the ground, 64 random poses finite and bounded |
| Aurora | `f64` reference (the whole pattern as documented, nine pictures from below, inside, above and behind the limb within 0.5% to 2.2%); on the oval around the magnetic pole and nowhere else, from above and from 40 random places; heights and colours of its lines; light per kilorayleigh; every tier against 512 samples, by pixel and by 4 x 4; as bright and as tall from far away as many exact rays per pixel say; grain that averages out in motion; no line along the limb, no seam at magnetic noon; dimmed by the air, in front of the limb and behind it, as the atmosphere's reference says; no samples taken where no oval is; colours outside BT.709; no jump in time; absent when off |
| Disc of the sun | against a circle in the sky, sampled 256 times per pixel: size, light, place, sharpness, also in the corners of a wide picture; it never goes out between two pixels; sets behind the edge of the Earth, from 2 m to 20 000 km; dimmed and reddened as the atmosphere's reference says; an edge without steps on SDR and HDR10; changes no pixel but its own |
| Exposure | fits the picture in 160 random views and in 300 of the glow from space, whose line is neither lost nor white; no leap when the camera turns, at any height; half as much under twice the sun; blinded by the sun exactly when it is in the picture, in 1500 views, and no leap when it sets; an aurora in view always noticed, in 1800 views and at 100 000 places with light; one left out as too faint would not have changed a pixel |
| Output | SDR = sRGB(ACES(linear)) and HDR10 = PQ(BT.2020(linear)) within 1.5 codes, the tone curve and the primaries pinned to published numbers; highlights above reference white; what the encodings may cost |
| Dithering | slow gradients within 0.022 steps over 8 x 8 pixels, grain in luminance no worse than rounding, no pixel off by more than a step; black stays black; no trace of it in a float target |
| Bookkeeping | live and peak heap bytes exact for every kind of request; every field of a budget checked; PNG files read back by a decoder of their own |
| Budgets | 200 steady frames with 0 allocations; 1 draw, 3 vertices, 80 bytes; GPU memory = target + readback; pipeline cache bounded, eviction and recompilation |
| Presentation | presented image identical to the offscreen one, resize storms, captures, deferred destruction, every swapchain image |
| Window | a flight through the system's event queue ends at the camera worked out by the test, bit for bit, and shows its picture; drawing only when something changes; resizing, switching parts, closing; eyes that adapt by night, a still aurora at its own pace |
| Options | every switch of the command line against the picture that the engine draws with those parts |
| Camera | the direction and order of every input; every attitude; the same path at any frame rate; exact rest; around the Earth at one height |
| GPU time | absent until asked for; the right frame's; the size of the work |
| Commands | steady offscreen, presented and captured frames, command by command with every argument; render passes, pipeline state, pool; the swapchain against what the surface offers, HDR included; pixel layouts |
| Start-up | every call failing in turn, at the start, in the first frame and in a rebuild, leaves nothing behind; lower limits, other queue families, memory that is not coherent, too many images; the choice of a device and of extensions, on tables |
| GPU programs | what the driver gets, for every set of parts, with every output: the code that can run and no other (192 of the 288 sets, those with lines, with one of the four outputs each); no image that it does not look at; the same pictures as from the whole program; every rule of the cutting on small programs, and everything it must refuse |
| Unusual answers | suboptimal, out of date, surface lost and replaced, waiting failed, no area, too large, one deadline for all waits; timeouts followed by a resize or a capture |
| Drivers | a loader and four kinds of driver entered the right way, a refusal reported; an application bundle runs on its own driver and no other |
| Soundness | exact command lists, creations = destructions, timeouts, refused targets, frames and packets, `unsafe` only where it belongs; semaphores, fences, command buffers and destroyed objects used in order, and that every misuse would be noticed |
| Land in the picture | against Natural Earth's own polygons, and close to the ground and from afar against the outlines of the finest tiles, in whole pictures: every pixel that is not on a coast, and how much of the others is land; at the edge of the globe too; nothing open between tiles, squares, levels and faces, nor at the horizon, also through a telescope; every sample land or sea; 26 places everybody can look up; its colour under lines and air |
| Lakes and ice in the picture | against made-up outlines in latitude and longitude, and against those of the finest tiles from close by and from afar: how much of every pixel is water, land and ice, at the edge of the globe too, and where a tongue of ice is thinner than a pixel, what each of its four samples shows; a lake takes away the land under it and no more, ice covers what is under it and no more, sample by sample; the same picture however a GPU rounds the mask; 39 places everybody can look up; the ice's colour in the same light |
| Rivers and borders in the picture | against 64 rays for every pixel that know nothing of tiles or triangles, in 2,724 pictures: made-up lines and those that ship, from 10 cm to 30,000 km, up to the horizon, ahead and back along a line and around the viewer's feet, through lenses of up to 170 degrees, in flat and in upright pictures and on screens with up to 8 pixels for one, as far as a picture can show lines that are so wide: how much of every pixel is covered, by lines as wide as they should be from there; none where none is; nothing jumps when somebody comes closer, nor flashes when they turn; on every output in the light of the ground, rivers under the ice and the graticule, borders over both; 22 lines and 5 places without any that everybody can look up |
| Lines and the engine | drawn tile by tile, and what is not seen left out; come, go and are replaced, also in a window; every call of that failing in turn; the exact commands of a frame, and what it takes of memory, objects and bytes; one kind without the other; what is off decides nothing |
| Land and the engine | comes, goes, is replaced, moves to other sizes and formats, also in flight; every call of that failing in turn; the exact commands of a frame and of its pass, what it takes of memory, objects and bytes; frames that ask for other land or for corners there are not are refused; without land in the picture a frame is what it always was; all of it again with lakes and ice, which cost what their tiles say, nothing while they are off and, for ice, nothing out of sight |
| Land in tiles | the same places on land as on the original map, by a test in latitude and longitude, for real land and for random shapes at every awkward place; no outline without its other end over all tiles and faces; islands shown when large enough, as large as they are; no tile taken for sea or land because of a cut a few centimetres wide or of small islands; the files that ship: the Earth's land area on every level, known places, agreement with a coarser map drawn apart, lakes on land and ice where it is |
| Lines in tiles | both ways in latitude and longitude: a stroke wherever a line is, and none elsewhere, for all coasts of the Earth and for lines that wander over the edges and corners of the cube, a pole, both ends of the map and the borders of tiles; every rank from the level on at which it can be seen; dashes as long as they should be, across tiles and along the meridians where tiles meet; a line in pieces is the whole one, and the same whatever others there are; what would be too much is refused |
| Areas made one | against a count in whole numbers, where edges cross, touch and lie on each other all the time; nothing moved by more than half a step each way, however often outlines all but touch; gaps closed with what lies in them, and no others; what a file can cost, in memory and in time, and that what would cost more is refused; areas that overlap refused, and those that touch taken |
| Gate | the same verdict as zlib about 23,000 damaged streams; archives of four packers; random shapefiles, OpenStreetMap files and areas in tiles come out as they went in; every rule of each format broken once, and named; no memory because a number asks for it, and never more than the caller allows |
| Controller | bounds on tier changes, reaction to overload, hiccups and recovery, on simulated loads; no quality lost on a machine that slows down with little to do |
| Repository | path dependencies only; `unsafe` fenced; files, system functions and classes in known places only; SPIR-V from its sources; disabled parts unreachable; ledger append-only; the mutant runner itself |
