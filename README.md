# Atlas engine

A map engine built from scratch around an exact globe: pure Rust, native
Vulkan, zero dependencies, designed for ARM mobile GPUs first.

**Status: the foundation, and the first layers of a map.** It renders the WGS84 ellipsoid with the
land of the Earth, its coasts, lakes, ice, rivers and borders, the names of countries, seas and
towns, a graticule, a physically based atmosphere, northern lights, the disc of the sun, the Moon, the
planets and the stars, in SDR, HDR10 or scene-linear float, and reports what each frame costs. On a Mac you can
fly around it in a window. There are no roads yet and no 3D world, and it has not run on a real GPU:
every picture and number here comes from a CPU implementation of Vulkan. What comes next is in
[docs/ROADMAP.md](docs/ROADMAP.md).

[![tests](https://github.com/atlas-maps-app/atlas-engine/actions/workflows/tests.yml/badge.svg)](https://github.com/atlas-maps-app/atlas-engine/actions/workflows/tests.yml)

![Globe at the terminator](docs/images/globe_terminator.png)

![Names of countries, seas and towns, Europe from 700 km](docs/images/names_europe.png)

![Rivers and borders of the same place](docs/images/lines_europe.png)

![The Himalaya from 1500 km: borders on which countries do not agree are
dashed](docs/images/lines_himalaya.png)

![Greenland and its ice from 1500 km](docs/images/ice_greenland.png)

![The Great Lakes from 900 km](docs/images/lakes_america.png)

![The Mediterranean from 900 km](docs/images/land_mediterranean.png)

![The fjords of Norway from 400 km](docs/images/land_norway.png)

![Sunset seen from a 400 km orbit](docs/images/orbit_sunset.png)

![Northern lights over Tromsø](docs/images/aurora_tromso.png)

![The same oval from a 415 km orbit over Canada](docs/images/aurora_orbit.png)

## What exists

- **No dependencies at all.** `Cargo.lock` contains only this workspace. The
  Vulkan bindings are written by hand and verified by a C compiler against the
  real `vulkan_core.h`: 875 layouts and constants, 500 field types, 92
  function signatures. The release binary has about 368 KB on a Mac (`ci`
  refuses one over 370 KB).
- **An exact globe.** The ellipsoid is ray cast per pixel. Its silhouette (to a
  tenth of a pixel), the closed-form size of its limb, geodetic (not
  geocentric) coordinates and the horizon from 2 m above the ground, also
  through a 0.25° lens, are tested in `f64` without the shader's own method.
- **The land of the Earth**, from the whole globe down to two metres above a beach.
  Its outlines are never cut into triangles that fit together: they are counted, four
  samples to a pixel, inside of the one pass there is, so coasts are smooth and the
  light is worked out once per pixel. Held against Natural Earth's own polygons in 80
  views, all 3.5 million pixels that are not on a coast are right. Another way, to look up
  in the globe's program on which side of a coast a pixel is, was built as well. On the
  driver there is, it is faster when much of the Earth is in view. Why it was not taken
  all the same, and what is an estimate in that, is in
  [docs/parts/land.md](docs/parts/land.md).
- **Lakes on it, and ice over it**: 1,355 lakes with their islands, glaciers, ice sheets and
  ice shelves, each kind with a switch of its own. Lakes are counted together with the land,
  the other way round, so what one takes away is what the other has put there, sample by
  sample. On the CPU driver there is, a picture of Africa takes 28.4 ms with all three, 19.2 with
  land alone; one of the north of Canada, full of both, 43.1 and 25.6
  ([docs/parts/land.md](docs/parts/land.md#measured)).
- **Rivers and borders**, as wide as they should be on the screen, with smooth edges. Each begins
  as nothing and grows as you come closer, so nothing is there all at once. A border on which
  countries do not agree is dashed. A line is drawn as one small triangle for every edge, and a
  pixel works out how much of its square the line covers. Held against rays in 3,506 pictures, from
  10 cm to 30,000 km up and through lenses of up to 170 degrees, lines cover 98% to 100% of what
  they should, and a pixel is usually off by 0.076 or less. (Only an extreme lens can make a line
  wider than a picture shows. Then parts of it are missing.) On the CPU driver both cost 4 to 5% of
  a frame as they were first published, and some more since they are right at the edges of a
  picture, too; where none is in sight they cost nothing
  ([docs/parts/lines.md](docs/parts/lines.md)). What they cost on a phone nobody has measured. What
  compilers for phones say of it is in [docs/PHONES.md](docs/PHONES.md#what-compilers-say).
- **Names** of 7,341 towns, of 294 oceans, seas, bays and straits, and of 260 countries and other
  parts of the Earth, from the whole globe down to the street. For every frame those are chosen
  that there is room for, from the view alone. At 1280 x 720 that takes less than 10 µs in half of
  the views, and less than 19 in 99 of a hundred. None is in the way of another, and none appears
  or vanishes at once. In 48,000 pairs of views a 1024th of a pixel apart no name got clearer or
  fainter by a thousandth. Letters come out of a typeface through the gate, and are stored as how
  far it is to the edge of their ink. So one set of them does for every size, and a name glides
  with its place while the globe turns. Images of letters, and the exact area, were built as well
  and measured against that. Names take 1% of a frame, and nothing where none is in sight. Latin
  letters only so far ([docs/parts/names.md](docs/parts/names.md)).
- **Atmosphere.** Rayleigh, Mie and ozone single scattering in four quality
  tiers. The model agrees with an independent `f64` reference within 0.14%;
  what each tier gives up is measured, regime by regime
  ([docs/parts/atmosphere.md](docs/parts/atmosphere.md)).
- **Northern and southern lights.** Curtains on the auroral oval around the
  magnetic poles, standing along the lines of the magnetic field, at the
  published heights, in the colours of their spectral lines, as bright as their
  kilorayleighs, wider and brighter with the geomagnetic activity you set. The
  pictures agree with an independent `f64` reference of the model within 0.5% to
  2.2%. Curtains and movement are invented, not a forecast. By day, or out of
  view, they cost nothing ([docs/parts/aurora.md](docs/parts/aurora.md)).
- **The disc of the sun.** Where it stands, as large and as bright as it is, 46 239
  times as bright as a white surface in its light, dimmed and reddened by the air.
  Its edge is smooth on every output, and whoever looks into it is blinded
  ([docs/parts/sun.md](docs/parts/sun.md)).
- **The Moon**, from 1950 to 2050 within 23 seconds of arc of where it is (8 in the root mean
  square), as large and as bright as published, with its phases, reddened by the air, and before the
  sun in an eclipse. The light of the Earth is on its dark side, and its own is on the ground and in
  the air of the night, within 0.9% of an `f64` reference ([docs/parts/moon.md](docs/parts/moon.md)).
- **The planets**, Mercury to Saturn, as points of light. From 1950 to 2050 the first three are within
  200 seconds of arc of where they are (34 in the root mean square) and the other two within 640
  (340). They are as bright as published and in their colours. A point is a few pixels of the globe's
  own program once more, and behind the air like all else. What is brighter than white has the glare that
  eyes see around it ([docs/parts/planets.md](docs/parts/planets.md)).
- **The stars**, all 5,945 that eyes can see from a dark place, as bright as they are, in their colours, and
  drawn at once. They come out at dusk and go behind the Moon when they do in reality. By day they cost nothing
  ([docs/parts/stars.md](docs/parts/stars.md)).
- **HDR.** Scene-linear pipeline; HDR10 (BT.2020 PQ, 10 bit) and SDR (8 or
  10 bit) outputs verified numerically. A fine pattern hides the steps of each:
  over 8 x 8 pixels, slow gradients are about ten times as exact as without it
  ([docs/parts/output.md](docs/parts/output.md)).
- **A frame builder with contracts.** One draw, three vertices and 80 bytes per frame for the globe;
  20 bytes and a draw for each tile of land, lakes, ice or lines, 32 for each name. A steady frame
  allocates nothing and creates nothing, and that is counted at the driver, not only by the engine.
  The code of a part that is off is cut out of the GPU program before the driver sees it, and what
  is left is held to an instruction budget ([docs/parts/spirv.md](docs/parts/spirv.md)).
- **A window to fly in** (macOS on Apple silicon so far), with six degrees of
  freedom, from orbit down to two metres above the ground. A frame is drawn
  only when it would differ from the one on show, so at rest the program
  sleeps; in motion the quality follows the time the GPU needs, by a
  controller with a proven bound on how often it changes its mind. The exposure
  follows the light as eyes do ([docs/parts/window.md](docs/parts/window.md)).
- **A package for Android phones**, without Gradle and without a line of Java, that **has never run on
  a phone**. One finger takes the globe along, two come closer, turn the view and tilt it. All that is
  different there (a window that comes and goes, a program that Android ends and begins anew where it
  was, pictures drawn turned for the display, files that stay in the package) is tested here against a
  stand-in for Android, in thousands of orders. On a phone it can measure itself, and writes what a
  picture costs into the log ([docs/parts/android.md](docs/parts/android.md)).
- **A gate for data from outside**, the only way in: strict readers in safe
  Rust, with limits set by the caller. So far it reads OpenStreetMap's files
  (PBF), areas, lines and points out of zipped shapefiles with the tables beside them, the way
  Natural Earth's land, rivers, towns and seas come, heights of the ground out of GeoTIFF, the
  outlines of letters out of typefaces, and a list of stars. Its decompressor says the same as the
  original zlib about 23,000 damaged streams ([docs/parts/gate.md](docs/parts/gate.md)).
- **An assembler** that makes the world's files. So far those are nine. Seven are land, lakes, ice,
  rivers and borders, 6.2 MB for seven levels of detail, names, and letters for them, 0.4 MB, made
  from [Natural Earth](https://www.naturalearthdata.com/) (public domain) and the typeface
  [Open Sans](https://github.com/googlefonts/opensans), and stars, 48 KB, from the list of
  [Sky Map](https://github.com/sky-map-team/stardroid). The land's area agrees
  with published ones to 0.3%. Areas that touch or overlap in the files become one
  ([docs/parts/assembler.md](docs/parts/assembler.md)).
- **The heights of the ground** are the eighth, on land and under the sea, in tiles that fit
  together without cracks and that are read one by one: 2.9 MB for four levels of detail, made from
  NOAA's [ETOPO 2022](https://www.ncei.noaa.gov/products/etopo-global-relief-model) (CC0). Nothing
  draws them yet ([docs/parts/heights.md](docs/parts/heights.md)).
- **Buildings out of OpenStreetMap**, with their parts and 16 shapes of roofs, also hipped and gabled
  ones on any outline. What ships are no meshes but outlines, heights and the faces of roofs: 23 bytes
  for a building of Monaco, 8 for a house in a village. A device makes the triangles when it loads a
  tile, in about a microsecond for each. Nothing draws them yet, and no map of them comes with this
  ([docs/parts/buildings.md](docs/parts/buildings.md)).
- **1423 tests**, edge to edge where it matters, in an append-only ledger, and
  **2972 deliberate defects** that the tests are required to notice. After every push GitHub runs
  every test on Linux, too, on Intel and on ARM, with another driver
  ([docs/TESTING.md](docs/TESTING.md#on-other-machines)).

Every part has a document with its budget, its measurements and a list of
known flaws. They are worth reading before relying on anything.

## Try it

It takes [Rust](https://rustup.rs) and a Vulkan driver, but no GPU: some drivers draw on the processor, and
all that is said here was found out with those.

**On a Mac** every application that is made of Chromium has such a driver inside: Chrome and Edge, and many
that are no browsers. This takes the first that it finds:

```
export ATLAS_VK_LIB="$(ls /Applications/*.app/Contents/Frameworks/*.framework/Versions/Current/Libraries/libvk_swiftshader.dylib | head -1)"
```

**On Linux** Mesa has one, in the package `mesa-vulkan-drivers` of Debian and Ubuntu:

```
export ATLAS_VK_LIB=/usr/lib/$(uname -m)-linux-gnu/libvulkan_lvp.so
```

Then, in the same terminal:

```
cargo build --release -p atlas_app
target/release/atlas --out globe.png --measure --time 1700045000
target/release/atlas --help
```

The picture is Africa by day, and what is printed is what it cost.

And a window to fly in, on a Mac. (On Linux there is none yet, and Android has [a package](docs/parts/android.md).)
The keys are printed when it opens. The second one is midnight in northern Norway, under northern lights:

```
target/release/atlas --window
target/release/atlas --window --lat 69.6 --lon 19 --alt 400 --pitch 30 \
  --time 1700000000 --aurora 6
```

Without `--time` it is now, and a single picture of a place where it is night is black but for names and
stars. (A window gets used to the dark.) The program needs the files in `assets`, where the repository has
them or beside itself: a copy of the program alone draws an Earth without land, and says so. Without
`ATLAS_VK_LIB` it looks for a driver in its bundle, if it is in one, or else in the system. On a Mac the
intended one is KosmicKrisp, which has drawn nothing yet ([docs/DRIVERS.md](docs/DRIVERS.md)).

**What you need for what:**

| | you need | it takes, on an Apple M1 Pro |
|---|---|---|
| to build and to draw | Rust and a driver, as above | |
| `cargo test -p atlas_geo`, or another crate that draws nothing | Rust | seconds |
| `cargo test --workspace` | a driver. On a Mac somebody has to be logged in: small windows open, for about ten seconds each | half an hour |
| `cargo run -p xtask -- tests`, which runs the same, several files at a time | the same | less |
| `cargo run -p xtask -- ci`, which a change has to pass | also rustfmt and clippy; `rustup target add aarch64-linux-android x86_64-linux-android`; and of Android the NDK, the build-tools (35 or later) and a platform (36 or later) of the SDK, and Java. The NDK's `glslc` has to make the very shaders that are in the repository: that of r30 (30.0.16248370) does | half an hour |
| `cargo run -p xtask -- mutants` | a driver | five hours; with names, as in `mutants land_,gpu_mask`, minutes |
| [a phone](docs/parts/android.md#the-first-run-on-a-phone) | what `ci` needs of Android, and a cable. Nobody has done it yet | |

(In other documents a remark follows some commands, after a `#`. The shell of a Mac takes that for a part of
the command when it is typed or pasted, until it is told `setopt interactive_comments`.)

All of it was made with Rust 1.100. `Cargo.toml` asks for 1.85 or later, which nobody has tried. Every step,
and what it finds, is in [docs/TESTING.md](docs/TESTING.md).

## Documents

- [CLAUDE.md](CLAUDE.md): the standing rules (no dependencies, tests are never
  deleted, measure then adopt, ...).
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- [docs/ROADMAP.md](docs/ROADMAP.md)
- [docs/DATA.md](docs/DATA.md): which open data the Earth is and will be made of, under which
  licences, and what of it fits into 100 GB.
- [docs/TESTING.md](docs/TESTING.md)
- [docs/DRIVERS.md](docs/DRIVERS.md): drivers, bundling, HDR displays, the
  choice of language.
- [docs/PHONES.md](docs/PHONES.md): what the GPUs of phones will do with this engine, as far as
  that can be said without one.
- [docs/parts/](docs/parts): one document per part.
- [docs/port/streets-gl.md](docs/port/streets-gl.md): what will be ported from
  streets.gl, and what will not.

## Licence

Copyright (C) 2026 the Atlas engine authors.

This program is free software: you can redistribute it and/or modify it under
the terms of the GNU General Public License, version 3, as published by the
Free Software Foundation. It is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY
or FITNESS FOR A PARTICULAR PURPOSE. See [LICENSE](LICENSE) for the details.

Land, lakes, ice, rivers, borders and names in `assets/`, and the land in `assembler/tests/data/`,
come from Natural Earth, which is in the public domain. The letters in `assets/open_sans.letters`
are made from Open Sans (Copyright 2020 The Open Sans Project Authors), and are under the SIL Open
Font License 1.1, which is beside them in [assets/open_sans.txt](assets/open_sans.txt). The heights
of the ground in `assets/` were made from ETOPO 2022, which its makers have given to the public (CC0
1.0): NOAA National Centers for Environmental Information. 2022: ETOPO 2022 15 Arc-Second Global
Relief Model. [DOI: 10.25921/fd45-gt74](https://doi.org/10.25921/fd45-gt74). The stars in
`assets/stars.lights` are made from the list of Sky Map (Stardroid), Copyright (c) 2026 Penterakt LLC,
GPL-3.0-or-later, which goes back to the Yale Bright Star Catalogue:
[assets/stars.txt](assets/stars.txt).
