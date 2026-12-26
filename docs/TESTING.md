# Testing

```
cargo test --workspace          # every test
cargo run -p xtask -- ci        # ledger and mutants against git, SPIR-V,
                                # format, warnings, release build, the
                                # README's numbers, nothing for tests in the
                                # program, Android type-check and package,
                                # every test
cargo run -p xtask -- tests     # the last step of that alone: every test in
                                # the ledger ran and passed, and those that
                                # start the program passed with what ships
cargo run -p xtask -- mutants   # every deliberate defect must be noticed
cargo run -p xtask -- mutants land_,gpu_mask 2/4
                                # only those with one of these in their names,
                                # and of them the 2nd, 6th, 10th, ...
```

## What `ci` needs

Besides Rust and [a driver](#vulkan-driver-for-tests):

- rustfmt and clippy, and `rustup target add aarch64-linux-android x86_64-linux-android`;
- of the Android SDK the NDK, the build-tools (35 or later) and a platform (36 or later), and Java. The NDK's
  `glslc` has to make the very shaders that are in the repository: that of r30 (30.0.16248370) does.

On an Apple M1 Pro it takes half an hour, and all planted bugs (`mutants`) one after the other five hours.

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
     The converged shader matches it within 0.14%, tier 3 within 1% to 12%
     depending on the regime.
   - `walks.rs`: light that turns any number of times, by random walks from the eye to the sun.
     Each answer comes with its error. They are held against published numbers for layers of air
     and haze, against an integral for the second turn in a layer of both, against the light that an
     all white Earth may not lose, and for the first turn against the reference above. What they will
     judge is not in the engine yet
     ([atmosphere](parts/atmosphere.md#light-that-turns-more-than-once)).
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
   - `names.rs`: every letter of every name asked for every pixel, where the projection of the
     name's place says. And 256 places in every pixel, asked whether they are inside of the
     typeface's outlines. `names_chosen.rs` follows the rule by which names are chosen in another
     space, and needs no GPU.
   - `buildings.rs`: where the corners of a building are on the ellipsoid, and how much lies inside
     of its outlines, from the map alone. The mesh is asked in whole numbers whether it is closed,
     what is in it and where it looks. What parts make of a building is asked at many places in it
     and around it, at each height.
   - `slopes.rs`: how high a roof with a face above every wall is, by two rules that know no faces:
     distances measured in squares, and the lowest of slabs on walls and tracks.
   - `eye.rs`: what somebody sees of buildings: rays that meet walls and the planes of roofs on the
     ellipsoid. It knows no triangles, and is held against closed forms itself. The meshes are held
     against it.
   - `street.rs`: what light comes from there, through the air of `atmosphere_reference.rs`, and so what
     each of the four samples of a pixel may show, between a least and a most. The engine's pictures
     are held against it.
   - `roofs.rs`: roofs as formulas that say of any place whether it is below them. The meshes are
     asked the same at places all around, how high they are, and how the light falls on them.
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
   order, or something was drawn beyond the end of an image, in another part of
   a pass than its pipeline was made for, or without a framebuffer that was made
   for the pass, or the CPU wrote to where a picture in flight reads (order watch). What a
   driver rarely says (out of date, surface lost, out of memory) is said in its place
   (answers): `failing.rs` lets every call that something consists of fail in turn and
   requires that nothing is left behind. In a program that a test starts, the
   environment says it (`ATLAS_ANSWERS`, and `ATLAS_VENDOR` for who has made the GPU).

Golden images are avoided: they pin whatever the code did the day they were
taken, on one driver.

Readers of foreign formats (`atlas_gate`) are held against the programs that everybody else reads
and writes the format with, as far as the development machine has them: the decompressor against
zlib, by what that wrote and by what it says about the same with every single bit wrong in turn; ZIP
by what four packers wrote. It is stored beside the tests, with the scripts that asked. Shapefiles,
the tables beside them, OpenStreetMap's files and the engine's own are written by the tests
themselves, after the descriptions of the formats: what their author misunderstood goes unnoticed
there. So are GeoTIFF files, of which two real ones were read during development (`docs/parts/gate.md`).
One real shapefile is in the repository (Natural Earth's coarsest land).

## Android without Android

No test runs on a phone. `atlas_window` has a stand-in for the parts of Android that
the program uses, for tests only: the code that would run on a phone runs here, and is driven
through starts, turns, losses of its window and ends in thousands of orders. `atlas_vk` has
one for what Android puts between a program and its Vulkan driver. With both the whole program
is entered the way Android does it (`crates/atlas_android/tests`). What that shows and what it
cannot is in `docs/parts/android.md`.

The package that a phone would install is made and read back by `xtask ci`, and its tests make
small ones. That takes the build-tools and a platform of the Android SDK and Java, besides the NDK
that the shaders need. On a machine that Google makes none of these for, as Linux on ARM, the tests
want to be told so.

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

The window tests (`window.rs`, `night.rs` and some in `names.rs`, `moon.rs`, `planets.rs`, `stars.rs`,
`relief.rs`, `cover.rs`, `live.rs` and `world.rs`, all in `crates/atlas_app/tests`)
open a small window for about ten seconds each, several at a time, without taking the keyboard. They need somebody
logged in at the screen, which may be locked. On platforms without window code they require the
program to say so.

The tests of the connection by which the program asks somebody (`tests/e2e/tests/wire.rs`), and those of the option that
switches it on (`crates/atlas_app/tests/live.rs`), need a Mac, with macOS 15 for most of them, and what is on every Mac:
`openssl` for the certificates, and `sandbox-exec`, the fence that lets nothing out of this machine. Nobody else is asked
anything, whatever goes wrong in them, and nobody else gets to their servers. Certificates and keys are made anew each time, and
no list and no keychain of the system's knows of them. An older Mac says what it has not looked at. Elsewhere these tests
require that the program says that it has no connection. The tests of a phone's connection with a real Java
(`tests/e2e/tests/internet_wire.rs`) need the same Mac and a Java beside it, the one that `JAVA_HOME` names. Without them they say what
nobody has looked at. The phone that is played (`crates/atlas_window/tests/internet.rs`) is there on every system.

Not covered: real GPUs of any kind, a roadmap item. Correct Vulkan usage rests on
review, on the argument checks, on the asserted command lists, on the order watch,
and on the validation layer. The command lists say what the author believes the
specification asks for, with the reasons beside them (`commands.rs`); the layer
is a second opinion.

## Several files at a time

`ci` and `tests` run several test files beside each other (`xtask/src/beside.rs`). One after the other they
leave most of a machine idle: of the tests in a file only one draws at a time, and a driver on the CPU does
not keep eight processors busy with that.

- **How many:** one more than the machine has pairs of processors, which is 5 on eight processors and 3 on
  four. `ATLAS_TESTS_AT_ONCE=4` asks for another number. The last line says how much memory they and all that
  they started took together at the most, looked at once a second.
- **In which order:** the long ones begin, so that none is left over at the end. Nobody keeps a list of
  those. A file that draws is taken for the longer the more loops it has.
- **Two long tests have a process of their own** (`LONG`), beside the rest of their file, and they begin.
  That file took 627 s in one run, the next longest 360 s, and all of them together 3,331 s. By these times 5 at
  a time are done in 812 s with that file in one piece, and in 700 s like this. The best there is would be 666 s,
  and the order in which cargo names the files 1,014 s. The first whole run like this took 876 s, with all that runs
  alone, and the two before it 1,336 and 1,540 s. (Others worked on that machine at the same time in all three.)
- **What asks a clock runs alone,** one after the other when all others are done: what measures how long
  something takes, and a window that has some seconds to itself (`live 2` in its script). `ALONE` lists these,
  a file or a single test of one. `e2e_what_measures_time_runs_alone` finds whoever asks for a time and is not
  in it.
- **All other windows run beside the rest.** Their scripts go by numbers of pictures, and the program draws them
  whether or not somebody sees the window. Four that covered each other were done in 9.9 s, and one alone in
  4.1 s, with the same pictures to the last byte.
- **The driver has as many threads as it likes.** On the CPU that is one for each processor, so 5 files at a time
  bring 40 to eight processors. Fewer were tried. On the machine where this is written 2 for each took 3% less
  time, which is less than two runs of the same differ. On GitHub's, with four processors, 3 to 6 files at a time
  and 1, 2 or all threads took 854 to 1,537 s with SwiftShader and 600 to 875 s with Mesa. But the same choice,
  tried twice, was 44% and 21% apart, and the best on either machine was the fourth of eight on the other. Whoever
  tries it again needs a better way to measure first.
- **None of them has cargo run a program.** Cargo puts it in its place anew every time. A Mac checks the file of a
  program that begins, and ends the program without a word if the file is gone at that moment. The test of the
  application bundle needs the developer tool, and it runs twice, with what ships and without it. The runner is
  that tool, and says where it is (`ATLAS_XTASK`). Only without a runner the test asks cargo.
- **What fails beside others runs once more, alone, and that counts.** A driver on the CPU that has to share it
  may need more than the 30 seconds after which a test gives up waiting for a picture, and that is no defect. The
  last lines name such files: `WARNING: failed beside others, passes alone: ...`. If it is always the same
  one, something is wrong with it.
- **What fails alone has to pass twice in a row.** Until 2026-12-24 it had failed for good, for nothing ran
  beside it. But nobody here can stop what a system does besides, or what a virtual machine stands on: that day three
  whole checks of four ended with a failure that nobody could repeat, each time of another expectation. In one of
  them two pictures of the same work had taken 37 and 55 ms, each the fastest of five. So such a program begins
  anew, and one failure more is one too many. The last lines say so: `WARNING: failed alone, then passes twice in
  a row: ...`. If it is more than two of them, the check has failed: such a machine cannot judge what takes time.
- **What a file prints** comes in one piece, when it is done.
- **No two of them write the same file** (`e2e_no_two_test_files_write_to_the_same_place`). Those that start
  the program run twice, with what cargo builds for tests and with what ships, and leave their files in
  two places.
- **A file that ends early has failed,** also if it ends as if all was well: each has to tell of as many tests
  as it announced, and to say at the end what came of them.

Before, one after the other, the tests of the ledger took 1,483 s and all of `ci` 1,688 s, on an Apple M1 Pro.

## On other machines

After every push to the main branch GitHub runs every test on two machines that are not the one
where all this is written: Linux on Intel and Linux on ARM, four processors each, with Mesa's
Vulkan driver for the CPU (lavapipe). It has nothing in common with SwiftShader but what the
specification says. `.github/workflows/tests.yml` is all there is to it: fetch the commit, install that
driver, `xtask tests`. The five tests of the code for a Mac's windows exist on a Mac only; every other
one has to have run and passed there as well. (34 of them, of windows and of a Mac's bundle, see there
no more than that the program says it has none.) The program is linked as it ships, too, without Rust's
standard library, and the tests that start it run a second time with that: nothing else shows whether Linux
has all that it asks for ([the system](parts/sys.md)). The other steps of `ci` are for whoever publishes.

It was worth it at once. A line in the code that traces calls had to be mended before it compiled for
Linux on ARM, and in the first run, on 2026-12-23, 14 of 793 tests failed, the same ones on both
machines:

| what | tests | what was behind it |
|---|---:|---|
| the graticule beside its place, by 8 m at 40° of latitude; the aurora's outer edge by 1.4 km | 4 | Vulkan lets a driver compute `atan` and `asin` with 4096 times the error of a rounding, and Mesa makes use of it. The program has functions of its own for both now ([globe](parts/globe.md)) |
| light too dark, by 0.04% on average, and by up to half a step in an output of ten bits | 2 | The engine is right: Vulkan leaves it to the driver whether it rounds to the numbers that an output has or drops the bits that do not fit. Tests know both kinds now (`e2e_a_half_float_is_read_as_the_light_it_was_made_of`, `e2e_a_step_of_ten_bits_is_the_nearest_to_where_a_number_stands`) |
| the air at the Earth's edge wrong by up to 1.6%, seen from 157 radii | 1 | The same, and more: a GPU rounds what it interpolates between the corners of a triangle, here the direction of a ray, and that times the distance is how far the ray is beside its place. With SwiftShader the ground was up to 137 m beside its place as seen from the Moon, too, and no test had looked close enough. Rays start out beside the Earth now |
| windows without a size | 4 | The engine is right here, too, but nobody had asked: Mesa's surface has no size of its own, as Wayland's windows have none, and takes the one that it is given. These tests give it one now, and `e2e_a_surface_may_leave_its_size_to_the_engine` asks for the other |
| lines through wide lenses and from close over the ground: up to 208 pixels of a river where there is none, borders 0.1% too wide, dashes that jump by more than a test allows | 3 | The land ended some pixels before the picture did: a driver may cut triangles off where the picture ends, and in 32 bits a side of a tile with corners 50 km apart is cut some pixels beside its place. Areas are drawn to twice the picture now ([land](parts/land.md#how-it-is-drawn)). The rest was the tests' own: all land was in one and the same light, which a half float rounds by the same amount everywhere, and from 10 to 20 cm over the ground they allowed what one set of places had happened to show ([lines](parts/lines.md#known-flaws)). With the lines of a day later it was 5 |

When the land went on beyond the picture, one more was left, on both machines: there was 0.00101 too little
land in all pixels at the shores of 60 pictures together, and 0.001 is allowed. That, too, was what light is
rounded by. SwiftShader had from 0.0002 to 0.0018 there, by which exposure all of these pictures have. In the
two tests that look this closely each has one of its own now, and it is 0.0003.

**A pixel between four others** is not the same number everywhere either. A [smaller world](parts/pace.md#a-smaller-world-enlarged) is enlarged by reading
between its pixels. For an image with 8 bits Mesa's driver works that out in whole steps: one number between the upper two, one
between the lower two, and one between these. On Intel it takes the nearer step each time, and is up to one beside the mean. On ARM it drops
what is over each time, and is up to two below it. Tests know both ways to the last bit (`e2e::enlarging`), and nothing in between: a
wider limit would hide a pixel that is read from a wrong place.

**All planted bugs** ([below](#mutants)) can be tried there, too: `.github/workflows/planted-bugs.yml`, on
sixteen machines at once, each with a sixteenth of them. That takes less than half an hour, for which one
machine would work for five. No push begins it, only somebody of the project, by hand
(`gh workflow run planted-bugs.yml`). The driver is SwiftShader, the one that they were written with: the
browser on those machines brings it along. (With Mesa's 12 of them make no difference, since it does by
itself what the program asks for there, or is slow in other places.) A machine says which it cannot judge.
That is 148 that only a Mac shows, in its windows and bundles, in where it looks for libraries, in what its
own calculates and in whom it asks for something, and those in shaders wherever the compiler makes other
words of the shaders than the ones in the repository. GitHub's machines have the very compiler that made these.

The first two runs, on 2026-12-24, found four more that nothing noticed. Around two of them the program had
changed, so that they made no difference any more, and one did not compile. They plant their defects where
these would be made today. The fourth, a line cut off a little on the side towards the viewer, was noticed on
the Mac by a hair and on Intel not at all. Now a test is asked that looks through wider lenses, and is off by
more than three times what it allows.

**What the programs cost on phones** can only be asked there, by hand too
(`gh workflow run phone-compilers.yml`): Mesa's compilers for phones' GPUs start on Linux alone. It
takes a minute. [PHONES.md](PHONES.md#what-compilers-say) says what comes of it, and what it is worth.

A run may do nothing to the repository and is told no secrets. It takes nothing from others but
Mesa's drivers, no ready-made steps either, and nothing in it runs what somebody proposes. (A proposal can
bring a file of its own that does. Whether GitHub then waits for an approval is a setting of the
repository's owner; such a run can do no more than read.)
`e2e_a_test_run_on_other_machines_takes_nothing_and_may_do_nothing` holds the files to that. (There are two more workflows.
They test nothing and have rules of their own: one publishes [releases](RELEASES.md), and the other makes
[Atlas Debug](parts/debug.md), a package for phones that stays with its run.)

## The validation layer

The Khronos validation layer knows the rules of the Vulkan specification and names
the one that a call breaks. It is part of the Vulkan SDK (LunarG), not of this
repository, and `ci` does without it. With an SDK at hand:

```
cargo run -p xtask -- validate SDK DRIVER [NAME,...] [K/N]
```

SDK is the folder with the SDK's `lib` and `share` in it (on a Mac the one called
`macOS`), DRIVER the library of a driver, SwiftShader's for instance. This runs every
test file that draws, but the one that compares times, through the SDK's loader and
the layer, its check for missing synchronisation switched on, and fails if a test
fails or if the layer says anything that is not in a short list with a reason
(`EXPECTED` in `xtask/src/validate.rs`). What only the debug package for phones has is looked at,
too: its tests are built in a call of their own, as in `ci`. In that list are fourteen tests that tell the
engine of a surface that the driver does not have, and one that plays a display. Each of
them runs by itself, and its messages have to come. (A test of `xtask` finds whoever does the first
and is not on the list.) So has the one message that the seven files
bring whose tests play Android: it has the formats of phones, which the driver's surface has
not. The layer writes into a pipe that this command listens to. So it is heard, too, when a
test starts the program and keeps what that prints. And it says of every engine that it is
watched: the command prints how many those are in each file, and how many tests, and fails if no
engine was watched at all.
(Three more tests need a machine that is not too busy with other things, for the layer makes
them slower: one in `aurora.rs` that compares times, and one each in `night.rs` and `window.rs`
about what a window does in some seconds. If one fails, it is run again when there is less to do.)

The other half of it are small devices. A second layer of the SDK takes away what a device does not
have. With `devices` as a NAME, or with none, the program draws eight pictures, by day and by night
for each kind of output, on three devices of which a profile of the SDK says what they have at
least: Android's of 2022 and of 2025, and the least that Vulkan 1.1 allows. Each picture has to be
the one that the whole driver gives, byte for byte, with nothing said about it. (No file holds the
two in light, `--output linear`: they have to be drawn, with nothing said about them. Vulkan promises
every device one of two formats with a stencil, which a profile cannot say, so one of them is
added.) Two more show that the devices are being played: one that is 4,097 pixels wide is refused,
and one that is drawn without the added format has no land, where the profile has no other one with
a stencil. Formats and extensions that a profile does not name are gone, and limits are as low as it
says. But the two of Android say nothing about most of the features that Vulkan leaves to the
device, and those stay as the driver has them. Only the last one has none of them.

Run it before a milestone, and after a change to `atlas_gpu` or to what `atlas_engine`
records. It ran for the first time on 2026-12-23, with SDK 1.4.370.0, over the engine as it
was then, and found one mistake: in a pass with lines, the second part keeps the image that
the first one has made, and nothing said that it comes after it. SwiftShader does not mind.
Nothing was missing on the three devices. (A reviewer undid the mistake's repair in a copy:
the command did not notice it in the tests of the program, whose output it did not hear then.)
On 2026-12-25 it ran over what had come since: air out of a table, northern lights, buildings, depth
and the ground. Nothing was wrong there.

It does not see what a program does on the GPU: that part of the layer wants to know where
buffers are, which Vulkan 1.1 cannot say, and the engine asks for no later one. (With 1.3 it
runs on SwiftShader. It found nothing there, not even a buffer that was made too short on
purpose.) Nor does it see whether a picture is right, or what other drivers make of a call
that the specification allows. A device that is played only says what a small one says. It
still computes as SwiftShader does.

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
it: it fails for every edit of a test. A test that fails without any defect judges none of its
mutants; the run goes on with the others, and has failed. See `tests/mutants/README.md`.

There is no time limit yet: a defect that makes a test loop for ever hangs the
run. `ci` does not run the mutants. Whoever changes a file runs those in it, and
[sixteen machines](#on-other-machines) try all of them.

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
  it, and no other. (With each of the four outputs. The sets with lines or with the Moon have one of
  them each, and so has one in four of those with planets or stars.)
- **Packed programs.** The application carries its shaders in a packed form, which the Rust
  compiler makes of the checked-in words. Tests in `programs.rs` look at each of them on its
  way into the driver: it is those words again, or what is left of them where parts are off.
- **Cut programs.** `xtask shaders` cuts every shader in every combination of its
  settings that the engine can ask for, and has `spirv-val` check each result, so a
  shader that cannot be cut is never checked in. `spirv-val` is itself put to the
  test each time: with half a shader, which it has to refuse.
- **Several checkouts.** With a build directory shared between checkouts,
  cargo may run a test binary built from the other one's sources. The guards
  ask at run time which checkout they belong to, and `ci` builds in the
  checkout's own `target`. A plain `cargo test` with a shared directory can
  still run stale tests.
- **`unsafe`.** Only the crates that `rules.rs` lists may contain it (`UNSAFE_PACKAGES`), the file in
  which the program starts, and that of another program that is like it, for tests (`tests/ends`). None may export a macro that contains
  it. Whether what is inside them is sound is a matter of review.
- **Ways in.** `e2e_the_program_reaches_outside_in_known_places_only` compares what
  the sources reach for outside of the program with a list, and says what it
  cannot see (`docs/ARCHITECTURE.md`). Only three crates may ask the system for anything, and the
  standard library is named in places that tests alone build.
- **What ships.** Cargo builds a program for tests with the standard library, to be unwound when
  something fails, and compiles it in another way than for a release. `atlas` ships without all
  that. So `ci` makes the release builds, and runs the tests that start a program with those as
  well, which `ATLAS_PROGRAMS` names (`ships` in `xtask/src/main.rs`, `docs/parts/sys.md`). It
  leaves out the tests that have the driver answer something wrong (`ANSWERED` there): only a build for tests can
  do that. Its lists, of the files with such tests and of those left out, have to be complete (`rules.rs`).
- **The system.** What `atlas_sys` declares of it is compared with the headers of macOS and Android
  by their compilers, for each processor, and on a Linux with the headers there. Where the NDK is,
  `atlas` is also linked for Android: only a linker says that every function is there
  (`docs/parts/sys.md`).
- **Claims.** `ci` compares the numbers in `README.md` with what is there: how
  many tests and mutants there are, how much of the Vulkan interface was
  verified, how large the program is. A program over 688 KB fails. The numbers
  in the other documents are measurements, with nothing to compare them with, but for the sizes of
  the GPU's programs and what the computed phone does: tests hold `docs/parts/spirv.md`,
  `docs/parts/houses.md` and `docs/parts/pace.md` against them.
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
| System | the functions of numbers bit for bit as std's; files, pipes and signals; no call to wake up lost between threads; how a program ends that fails, runs out of memory or stack, or whose output nobody reads; its declarations against the headers of macOS and Android on seven kinds of machine, with 19 wrong ones rejected |
| Whoever is asked | on a Mac, with servers on the same machine: every byte that leaves the program, and what the server gets, which is the question and nothing else; none of it to a server with another name, an unknown authority, a certificate that is over or a version that is too old; nobody is asked about a certificate; no question knows of the one before; no redirect is followed; one time for the whole, whatever the server does ([ask](parts/ask.md#the-connection)) |
| Northern lights as they are now | from the question to the picture, which is the one for the same number given by hand; without the option no thread, file, connection or library more, whatever an earlier start has left; one folder, wherever it is started; the lights off, no question, and one question at a time however often they go on and off; whose number it is and for which hours, or that nobody has measured it; no answer, no folder or a moment of long ago, and what was given by hand is shown; a new number glides in; a window closes while a question is on its way ([ask](parts/ask.md#on-show-atlas---live-kp)) |
| Sun | within 0.015° of a VSOP87 series from 1950 to 2050, sidereal time within 0.03 s of its definition; brightness of ground and sky in proportion to its illuminance |
| Ellipsoid | silhouette to a tenth of a pixel in 75 poses; closed-form limb size; horizon within 1 px from 2 m, also at 0.25° field of view; colours from orbit; flattening (a sphere fails); 48 random poses from 30 m to 30 000 km at any attitude |
| Graticule | lines on *geodetic* parallels and meridians (geocentric fails by about 11 px), centres within 0.04 px and widths of 2 px seen from above, near the corner of a 90° picture and down to 3° above the horizon; meridians end at 85°; colour in all channels |
| Atmosphere | `f64` reference (the model, and every tier by regime), the formula for the way to the sun against 128 steps, forward peak, Beer-Lambert on the ground, black planet shadow; limb colours day and night, orbital sunset by altitude, sky from the ground, 64 random poses finite and bounded; out of a table: the same reference in every regime and from everywhere, a thousand steps along each pixel's ray, when it is filled and for how much, no leap while the sun sets or night falls under a Moon, a picture without one where it cannot be made; random walks for light that turns more than once, themselves held against published numbers, for what comes next |
| Aurora | `f64` reference (the whole pattern as documented, nine pictures from below, inside, above and behind the limb within 0.5% to 2.2%); on the oval around the magnetic pole and nowhere else, from above and from 40 random places; heights and colours of its lines; light per kilorayleigh; every tier against 512 samples, by pixel and by 4 x 4; as bright and as tall from far away as many exact rays per pixel say; grain that averages out in motion; no line along the limb, no seam at magnetic noon; dimmed by the air, in front of the limb and behind it, as the atmosphere's reference says; no samples taken where no oval is; colours outside BT.709; no jump in time; absent when off |
| Aurora out of an image | how far it is off from rays followed in `f64`, near the ground and from 300 and 2,000 km, and without air also from 17,000 and 40,000 km; the ground at the edge of the Earth without its light, bit for bit, and each row of pixels beside the edge with as much as belongs there; no leap on a climb from 50 to 2,500 km, back bit for bit, or with another lens; where the image ends no more than a change of tier; the same at every tier; what it costs in memory, objects, commands and bytes, and no allocation after the first picture; the exact commands; none of it without an aurora, word for word; without air the same image and no table; over mountains too, where none of it is on the ground or shines through; every call of it failing in turn; other sizes; in any order with land, stars, relief, Moon and size; the strongest storm; on a PowerVR it is there from however far away, for the engine, the program and the app on a phone, and there are no northern lights if it cannot be made |
| Disc of the sun | against a circle in the sky, sampled 256 times per pixel: size, light, place, sharpness, also in the corners of a wide picture; it never goes out between two pixels; sets behind the edge of the Earth, from 2 m to 20 000 km; dimmed and reddened as the atmosphere's reference says; an edge without steps on SDR and HDR10; changes no pixel but its own |
| The Moon | its place against the whole series that it is a part of and 137 published ones; in the picture against a ball in the sky, sampled 256 times per pixel: where it is lit and how brightly, at every phase, size and place, also in the corners of a wide picture; a month and two eclipses against published tables; no light lost between pixels; behind the Earth, dimmed and reddened by the air, before the sun, and the blue sky before it; the light of the Earth; edges without steps on SDR and HDR10; without points of light in the sky it changes no pixel but its own; absent when off |
| Moonlight | on the ground as bright as published at every phase, and from where the Moon stands; on the ground and in the air what the `f64` reference makes of a sun there with that light, by night and together with the last light of a dusk, in every tier; none by day or when the Moon has set, and no leap when it begins, on every output; a night by full Moon half as bright as a day, and eyes that open further every night after it |
| Glare of the Moon | against the published one of 2,800 places on its lit side together, in `f64`, at any size and phase, in the picture and beside it, on any screen; what it is for: at every exposure the lit part has three times the light of the dark one, and no planet has a brighter glare, by numbers through a year and in pictures; beside the edge of a large one too dark by no more than is written down; no flash as it passes beside the viewer; sets with as much of the disc as is left; dimmed and reddened as the atmosphere's reference says; no draw, no other program, not sent when nobody would see it, and none for a Moon alone |
| Planets, points of light | their places, magnitudes and colours against published ones; in the picture against a bell in `f64`: where each stands, over which pixels its light goes and that none of it gets lost, through any lens and on any screen, and how the glare of what is over white lies around it; as bright for a display wherever between the pixels it is; a draw for each that has light in the picture, and for no other; 25 of them where an almanac sees them from one place on the ground; behind the Earth, the sun and the Moon; dimmed and reddened by the air; on every output; the brighter one where two overlap; by day as faint as they are beside the sky, and none in a small picture, by night all of them; changes no pixel but its own; one program for all of them and the globe; too many, and lights that are no numbers; absent when off |
| Stars | those that ship: the 25 brightest and six double ones where and as bright as published, four constellations, as many of each magnitude as others have counted, their colours against Planck's spectra; how the sky turns against a published example and all known terms; in the picture against a second sky in `f64`: every pixel has the light and the glare of those that are there, through any lens, on any screen, from 1950 to 2050; behind the Earth, and behind the Moon when Aldebaran was; by night as many as can be seen and no more, by day none; around the pole in a day; they change no pixel but their own, and cut neither each other nor a planet; 16,384 of them, and a sky of nonsense; a file with more light than a sky has, or more stars in one place, is refused |
| Stars and the engine | come, go and are replaced, with and without land, in a window that changes; every call of that failing in turn; the exact commands of a frame, and what it takes of memory, objects and bytes; off, or without any, every word that the driver hears is the one without them; refused if they do not fit; in the program with a switch, a key and a file of their own |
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
| GPU programs | what the driver gets in both stages, for every set of parts, with every output: the code that can run and no other (480 of the 576 sets without planets and relief, those with lines or the Moon, with one of the four outputs each, one in four of the 576 with planets, stars or both, and one in five of the 1,152 with relief; roads and what covers the ground with every set of what is on the land); no image that it does not look at; the same pictures as from the whole program; every rule of the cutting on small programs, and everything it must refuse |
| Unusual answers | suboptimal, out of date, surface lost and replaced, waiting failed, no area, too large, one deadline for all waits; timeouts followed by a resize or a capture |
| Drivers | a loader and four kinds of driver entered the right way, a refusal reported; an application bundle runs on its own driver and no other |
| What programs cost on phones | as a made-up driver tells it, with the names of three families of GPUs and numbers that are all different: each stands beside the program and the part that it is of, and those are the programs that frames need; what a driver prints by itself is not taken for any of it; what a compiler goes down with gets a second try, and what cannot be had is an error; no frame asks |
| Registers | no program of the GPU keeps so many numbers at a time that a phone may have no room for two pixels or corners side by side, with any set of parts, but for those that are named with their number, and these keep just that; every program that the engine carries is counted; the count itself, on small programs: parts of vectors, copies, constants, arrays, images, loops, branches, choices with only one way left, numbers that need not be exact |
| Soundness | exact command lists, creations = destructions, timeouts, refused targets, frames and packets, `unsafe` only where it belongs; semaphores, fences, command buffers and destroyed objects used in order, and that every misuse would be noticed |
| What covers the ground | every pixel has the colour of what is there, on grounds that are made up, on all six faces; how far borders are from where they belong, and how sharp; from picture to picture nothing jumps; from afar the mixture; what is not there yet is coarser; tiles of one class look as with cells; sea and ice as without it, to the bit; which tiles a picture reads, against a second way, ray by ray; every place holds what the table says; the colours, for people who see fewer of them |
| Land in the picture | against Natural Earth's own polygons, and close to the ground and from afar against the outlines of the finest tiles, in whole pictures: every pixel that is not on a coast, and how much of the others is land; at the edge of the globe too; nothing open between tiles, squares, levels and faces, nor at the horizon, also through a telescope; every sample land or sea; 26 places everybody can look up; its colour under lines and air |
| Lakes and ice in the picture | against made-up outlines in latitude and longitude, and against those of the finest tiles from close by and from afar: how much of every pixel is water, land and ice, at the edge of the globe too, and where a tongue of ice is thinner than a pixel, what each of its four samples shows; a lake takes away the land under it and no more, ice covers what is under it and no more, sample by sample; the same picture however a GPU rounds the mask; 39 places everybody can look up; the ice's colour in the same light |
| Rivers and borders in the picture | against 64 rays for every pixel that know nothing of tiles or triangles, in 3,706 pictures: made-up lines, the longest edges of every level and those that ship, from 10 cm to 30,000 km, up to the horizon, ahead and back along a line and around the viewer's feet, through lenses of up to 170 degrees, in flat and in upright pictures and on screens with up to 8 pixels for one, as far as a picture can show lines that are so wide, and with lines beside the picture that reach into it: how much of every pixel is covered, by lines as wide as they should be from there; none where none is; dashes with gaps between them, the same on any screen and as long in any picture; nothing appears at once when somebody comes closer, nothing but dashes jumps where tiles change, no pixel of a straight line changes by more than a quarter there, and nothing flashes when they turn; on every output in the light of the ground, rivers under the ice and the graticule, borders over both; 22 lines and 5 places without any that everybody can look up |
| Roads in the picture | those that no map has against 64 rays for every pixel, in 200 pictures from 1 km to 10,000 km up, motorways and others; which is over which where rivers, roads, motorways and borders cross, on land, water and ice and over the graticule; from where on there are any, and how wide they are from there |
| Lines and the engine | drawn tile by tile, and what is not seen left out; come, go and are replaced, also in a window; every call of that failing in turn; the exact commands of a frame, and what it takes of memory, objects and bytes; one kind without the other; what is off decides nothing |
| Relief in the picture | against slopes that are known in `f64`, from close by over all faces, edges and corners of the cube and around the poles, and as the whole globe: every pixel as light as the ground there makes it for a light from the upper left, however the picture is turned; slopes drawn as steep as the document says, from half a metre to 45 km for a pixel, with nothing that jumps; a cliff where it is, and light from the upper left, not a few degrees beside; out of cells as large as the pixel, wherever it is and from however far to the side; from close by no bends where cells meet, and no jump where faces do; the same at any hour, none at night and none on lines; half as steep under water, lakes too; flat ground as ever, on every output; finer level after level while it is filled |
| Relief and the engine | comes, goes and is replaced, with land and without, in a window that changes, on another kind of screen; every call of that failing in turn; the exact commands of a frame, and what it takes of memory, objects and bytes, while its image is filled and afterwards; every tile brought once, whatever becomes of the picture it was to go with, and none written to where one is copied from; without it a frame is what it always was, word for word; refused if it does not fit; in the program with a switch, a key and a file of its own, and in a window that is at rest once all of it is there, or goes on without if a tile has gone bad |
| Names in the picture | against a picture in which every pixel is asked about every letter, in 27 views from the whole globe to a town, upside down, askew and towards the horizon, with up to three pixels for one, and on all four outputs; how much of every pixel is ink, against the outlines of the typeface; the dot where the town is; one GPU draw for a name shows all of its ink |
| Which names | in 6000 views each one in sight, on its rank and in order, none closer to another than there has to be room, all there that surely have room; the documented rule followed by another program; 48,000 pairs of views next to each other, at each of six distances, in which none jumps, also in a crowd of more than there can be; cameras that are none |
| Names and the engine | come, go and are replaced, with and without land, in a window that changes, on another kind of screen; every call of that failing in turn; the exact commands of a frame, and what it takes of memory, objects and bytes; without names in sight a frame is what it always was; refused if they do not fit; in the program with a switch, a key and files of their own |
| Land and the engine | comes, goes, is replaced, moves to other sizes and formats, also in flight; every call of that failing in turn; the exact commands of a frame and of its pass, what it takes of memory, objects and bytes; frames that ask for other land or for corners there are not are refused; without land in the picture a frame is what it always was; all of it again with lakes and ice, which cost what their tiles say, nothing while they are off and, for ice, nothing out of sight |
| Land in tiles | the same places on land as on the original map, by a test in latitude and longitude, for real land and for random shapes at every awkward place; no outline without its other end over all tiles and faces; islands shown when large enough, as large as they are; no tile taken for sea or land because of a cut a few centimetres wide or of small islands; the files that ship: the Earth's land area on every level, known places, agreement with a coarser map drawn apart, lakes on land and ice where it is |
| Lines in tiles | both ways in latitude and longitude: a stroke wherever a line is, and none elsewhere, for all coasts of the Earth and for lines that wander over the edges and corners of the cube, a pole, both ends of the map and the borders of tiles; every rank from the level on at which it can be seen; dashes as long as they should be, told from other lines, across tiles and along the meridians where tiles meet; a line in pieces is the whole one, and the same whatever others there are; what would be too much is refused |
| A tile made alone | out of what touches it and nothing else, given in any order: the same as that of the whole Earth, corner for corner, for coasts, fields side by side, blocks, cuts some centimetres wide and lines at the edges and corners of the cube, the poles and both ends of the map, on up to 16 levels, and for all coasts of the Earth; outlines exactly where what is looked at ends, walls that go out of the tile, things of which nothing is left in whole units, and outlines that meet in a point; for which tiles a thing is needed, and what it takes to say so; roads where any other line is that is seen from as far; a place inside if, and only if, an area holds it, asked in whole numbers on the map; as close to the source as another program that reckons with fractions, and in how many tiles the two differ; a sine of our own, right to its last bits but one, and the same bits on every machine, as those of whole files |
| The Earth in one file | the five files with areas and lines that ship and 200 made by chance come out of it, block by block, as they went in, corner for corner; no block larger than it should be, nor with more in it than a slot of the GPU's memory takes, none without its place, neighbours next to each other |
| What is in memory of it | flights over the Earth that ships and 200 small worlds, against a reckoning that goes through the whole file for every question: the finest that is there of every tile, what is read next, what goes for it, how many blocks are there, underway, waiting, without room and refused; blocks that come late, damaged or not at all, orders of another store; nothing read twice while there is room, never more than there may be, never a hole where there was something; whoever stands still gets everything there is room for, and is then left in peace, also if one looks no further where nothing is finer, and whatever is said to matter; no picture takes memory; a thread that reads a real file from a disk that fails now and then |
| Drawn from blocks | the same tiles and corners as from land that is there as a whole, in 400 views, and the same picture on the GPU; whatever is missing no place twice, neighbours that fit together, and what the finest says that is there; in a world full of everything just the tiles that are expected; nothing coarser for whoever stands still; in however little room no block read twice for that, nor over and over for whoever hardly moves; what most of the picture waits for first; nothing open in a world without sea; corners for a slot that a picture in flight reads, or that do not fit, refused; no memory once it has begun |
| The Earth out of one file in the program | the same pictures as with the five files, still and in flight, while parts go and come back; the first one waits, whoever flies does not, and nobody in a window for longer than a second if the disk does not answer; a window comes to rest, looks seldom if a disk takes long and not at all while it is hidden, and after a night that the machine slept through it shows the light of the hour, and reads nothing for it; what is no such file, ends too early or is damaged is refused by name; one that goes bad in the middle is said once, however long the window is hidden, shown as coarse every time, and sharp when it is good again |
| Heights in tiles | every height on every level against averages worked out in another way in `f64`, within half a step; no cracks, also at the edges and corners of the cube and at the poles; the lowest, the highest and how far the ground is off each tile against every cell of the picture; what ships against published heights, and against the coasts of the land that ships |
| What covers the ground | a writer made after the documents alone, whose tiles come out as they went in, with more levels in some places than in others; made-up maps of the whole Earth, of which every cell, every hem and every patch on two levels is looked at; merging and coarser cells against slow ones; every rule broken once, and named; one wrong cell on any border of a tile noticed |
| Slopes in an image | every texel of three levels against ground whose slopes are known in `f64`, where the specification says that the texel is; for any heights, and for all that ship, against how the place on the ellipsoid moves across the cell, to the last step of a byte, smaller copies too; read back from the GPU in every direction, across edges and corners, in every mip and between them, also while it is filled |
| The ground with a surface | every pixel of ten pictures against an eye in `f64` that walks along its ray: sky, sea or land, and how light it is on the slope that is there, also across the wall around finer ground; every corner in 32 bits against `f64`, from 2 m above the ground to 1,900 km; every place drawn once and off by no more than a pixel; no gap between two levels; without it the same words to the driver and the same picture |
| Areas made one | against a count in whole numbers, where edges cross, touch and lie on each other all the time; nothing moved by more than half a step each way, however often outlines all but touch; gaps closed with what lies in them, and no others; what a file can cost, in memory and in time, and that what would cost more is refused; areas that overlap refused, and those that touch taken |
| Names and letters in files | the name of a country where there is most room for it, and from when on it fits; the same names in the same order, however they are given; every sample of a letter as far from its outline as it says |
| Gate | the same verdict as zlib about 23,000 damaged streams; archives of four packers; random shapefiles, OpenStreetMap files, pictures of heights, typefaces, names, letters, stars, areas and heights in tiles and worlds in blocks come out as they went in, a world with everything that its writer may choose; every rule of each format broken once, and named; no memory because a number asks for it, and never more than the caller allows |
| Controller | bounds on tier changes, reaction to overload, hiccups and recovery, on simulated loads; no quality lost on a machine that slows down with little to do |
| Controller on a computed phone | what it promises, kept on real flights with chance, heat and a governor in between; the phone itself against physics, the published rule of Linux' governor and closed forms; the same numbers on every machine (`docs/parts/pace.md`) |
| Repository | path dependencies only; `unsafe` fenced; files, system functions and classes in known places only; SPIR-V from its sources; disabled parts unreachable; ledger append-only; the mutant runner itself |
