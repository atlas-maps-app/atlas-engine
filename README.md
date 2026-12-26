# Atlas engine

<img src="docs/images/icon.png" width="128" align="right" alt="The icon: an A out of two meridians and a parallel over the globe">

A map engine built from scratch around an exact globe: pure Rust, native Vulkan, zero dependencies,
designed for the GPUs of phones first.

![The Earth from space with its land and borders, half in the night](docs/images/globe_terminator.png)

It draws the land of the Earth with its lakes, ice, rivers and borders, light and shadow on its mountains,
the names of countries, seas and towns, a graticule, the air and the light in it, northern lights, the sun,
the Moon, the planets and the stars, in SDR, HDR10 or scene-linear float, and says what each frame costs. On
a Mac you can fly around in it, in a window. (So far the processor has drawn that, and not the graphics chip.)

**It is the foundation, and the first layers of a map.** No [roads](docs/parts/roads.md) come with it yet,
and of a 3D world there are only the first [buildings](docs/parts/houses.md). Two phones have run it, in an
older version: every picture and number here comes from a driver that draws on the processor. What comes next
is in [docs/ROADMAP.md](docs/ROADMAP.md).

[![tests](https://github.com/atlas-maps-app/atlas-engine/actions/workflows/tests.yml/badge.svg)](https://github.com/atlas-maps-app/atlas-engine/actions/workflows/tests.yml)

| | |
|---|---|
| ![Mountains](docs/images/relief_himalaya.png)<br>Light and shadow on the ground: the Himalaya and the plain of the Ganges from 2500 km | ![The floor of the sea](docs/images/relief_atlantic.png)<br>The floor of the North Atlantic from 3500 km, without the graticule |
| ![Names](docs/images/names_europe.png)<br>Countries, seas and towns, Europe from 700 km | ![Lines](docs/images/lines_europe.png)<br>Rivers and borders of the same place |
| ![Dashed borders](docs/images/lines_himalaya.png)<br>The Himalaya from 1500 km: borders on which countries do not agree are dashed | ![Ice](docs/images/ice_greenland.png)<br>Greenland and its ice from 1500 km |
| ![Lakes](docs/images/lakes_america.png)<br>The Great Lakes from 900 km | ![A coast](docs/images/land_mediterranean.png)<br>The Mediterranean from 900 km |
| ![Another coast](docs/images/land_norway.png)<br>The fjords of Norway from 400 km | ![Sunset](docs/images/orbit_sunset.png)<br>Sunset seen from a 400 km orbit |
| ![Northern lights](docs/images/aurora_tromso.png)<br>Northern lights over Tromsø | ![Northern lights from above](docs/images/aurora_orbit.png)<br>The same oval from a 415 km orbit over Canada |
| ![The Moon](docs/images/moon_orbit.png)<br>The Moon between Jupiter and Mars over the edge of the Earth, from a 420 km orbit | ![Stars](docs/images/stars_bear.png)<br>The Great Bear over northern lights, from 3 km above Scotland |

## What exists

Every part has a document with its budget, its measurements and a list of known flaws. They are worth reading
before relying on anything.

**On the ground**

- **[An exact globe](docs/parts/globe.md)**: the WGS84 ellipsoid, a ray for every pixel. Tests in `f64` without
  the shader's own method hold its edge to a tenth of a pixel, and the horizon from 2 m above the ground.
- **[Land, lakes and ice](docs/parts/land.md)**, down to two metres above a beach. Outlines are not cut into
  triangles that fit together but counted, four samples to a pixel. Held against Natural Earth's own polygons
  in 80 views, all 3.5 million pixels that are not on a coast are right.
- **[Light and shadow](docs/parts/relief.md)** on land and on the floor of the sea, as maps have it: from the
  upper left, whatever the hour. Slopes are shown steeper than they are, or nothing would be seen of them from
  space, and the document says by how much. It is one image of 16.8 MB, which a pixel reads once, or from close
  by four times.
- **[What covers the ground](docs/parts/cover.md)**: woods, meadows, fields, towns and rock out of ESA's WorldCover, in
  cells of 20 m with round borders, in colours that people who see fewer of them can tell apart as well. Only what is
  in view is read. No map of it comes with this: `--cover FILE` shows one that you have made.
- **[Photos of the ground](docs/parts/photos.md)** from aeroplanes, on ground with real heights, where somebody has some: every pixel
  shows the place on the map that it is over, and only what is in view is read. None come with this: `--photos FILE` shows a file that
  you have made.
- **[Rivers and borders](docs/parts/lines.md)** with smooth edges, which grow as you come closer. Held against
  rays in 3,706 pictures, from 10 cm to 30,000 km up, they cover 98% to 100% of what they should.
- **[Names](docs/parts/names.md)** of 7,341 towns, of 294 oceans, seas, bays and straits, and of 260 countries
  and other parts of the Earth. None is in the way of another, and none appears or vanishes at once: that is
  tried in 48,000 pairs of views. Latin letters only so far.
- **[Buildings](docs/parts/houses.md)** out of [OpenStreetMap](docs/parts/buildings.md), with 16 shapes of roofs,
  up to 5 km from the viewer, in the light of the sun, the Moon and the sky. Each hides what is behind it, and
  the Earth hides what is behind the horizon. No shadows yet, and no ground but the ellipsoid. No map of them
  comes with this: `--buildings FILE` shows one that you have made. A building of Monaco takes 23 bytes in it.

**In the air and in the sky**

- **[Atmosphere](docs/parts/atmosphere.md)**: Rayleigh, Mie and ozone single scattering, within 0.14% of an
  independent `f64` reference, in four quality tiers. What each gives up is measured.
- **[Northern and southern lights](docs/parts/aurora.md)** around the magnetic poles, at the published heights,
  in the colours of their spectral lines and as bright as their kilorayleighs, for the geomagnetic activity
  that you set. Curtains and movement are invented, not a forecast. On a Mac `--live kp` shows them as strong
  as they are now: then the program asks GFZ Potsdam. [It asks nobody for anything unless somebody has turned
  that on](docs/parts/ask.md).
- **[The sun](docs/parts/sun.md)**, 46 239 times as bright as a white surface in its light: whoever looks into it
  is blinded. **[The Moon](docs/parts/moon.md)** with its phases, eclipses of the sun, and its light on the
  ground, from 1950 to 2050 within 23 seconds of arc of its place. **[The planets](docs/parts/planets.md)**,
  Mercury to Saturn, as bright as published. What is brighter than white, the Moon first of all, has a
  [glare](docs/parts/moon.md#its-glare) around it as in an eye, made of the light that a screen cannot show.
- **[The stars](docs/parts/stars.md)**, all 5,945 that eyes can see from a dark place, as bright as they are and
  in their colours. They come out at dusk.

**The program**

- **[A window to fly in](docs/parts/window.md)** (macOS on Apple silicon so far), from orbit down to two metres
  above the ground. A frame is drawn only when it would differ from the one on show, so at rest the program
  sleeps. In motion the quality follows the time that the GPU needs, and so does [the number of
  pixels](docs/parts/pace.md#what-chooses-the-scale) of all but the names: at rest it has every pixel, and a key keeps
  it at that. The exposure follows the light as eyes do.
- **[A package for Android phones](docs/parts/android.md)**, without Gradle and without a line of Java. **Two phones have
  run it so far**, and [what their logs said](docs/PHONES.md#what-the-first-phone-said) is being mended. It is tested against
  a stand-in for Android. One package asks for no permission at all. [Another](docs/parts/android.md#the-one-that-can-use-the-internet)
  can go online, once somebody has turned that on in it.
- **[Frames with a budget](docs/parts/frame.md)**: one draw and 80 bytes for the globe. A steady frame allocates
  nothing and creates nothing, which is counted at the driver. The code of a part that is off is cut out of the
  GPU program before the driver sees it, and what is left has [a limit](docs/parts/spirv.md).
- **[Outputs](docs/parts/output.md)** in HDR10 (BT.2020 PQ, 10 bit) and SDR (8 or 10 bit), with a fine pattern
  that hides the steps of each.
- **No dependencies at all.** `Cargo.lock` contains only this workspace. The [Vulkan bindings](docs/parts/vk.md)
  are written by hand and verified by a C compiler against the real `vulkan_core.h`: 933 layouts and constants,
  529 field types, 98 function signatures. The release binary has about 688 KB on a Mac (`ci` refuses one over
  688 KB).

**The data**

- **[A gate](docs/parts/gate.md)** is the only way in for files that others have made: strict readers in safe
  Rust, with limits, for OpenStreetMap's files (PBF), zipped shapefiles, GeoTIFF, typefaces and a list of
  stars. Its decompressor says the same as the original zlib about 23,000 damaged streams.
- **[An assembler](docs/parts/assembler.md)** makes the files in `assets` from
  [Natural Earth](https://www.naturalearthdata.com/), the typeface
  [Open Sans](https://github.com/googlefonts/opensans), the stars of
  [Sky Map](https://github.com/sky-map-team/stardroid) and NOAA's
  [ETOPO 2022](https://www.ncei.noaa.gov/products/etopo-global-relief-model).
- **[The Earth in one file](docs/parts/store.md)**: the five maps of the ground, 6.2 MB, as one of 2.3 MB that is read,
  checked and unpacked in blocks of 16 KB. `atlas --world` has only those in memory that are in view. (What ships are
  the five so far.)
- **Not drawn yet** unless somebody asks: of [the heights of the ground](docs/parts/heights.md) only light and shadow are. The
  ground itself is flat. `atlas --ground` draws [mountains that stand out](docs/parts/ground.md), as green, rock and snow, without a map on
  them. What ships has cells of 12.5 km. With `--finer` a part of the Earth is there as finely as it was surveyed, down to cells of 3 m,
  and `xtask` [makes such files](docs/parts/heights.md#several-maps-one-ground) out of swisstopo's surveys, ArcticDEM and Copernicus.

**2478 tests**, edge to edge where it matters, are in an append-only ledger, and there are
**4818 deliberate defects** that they are required to notice. After every push GitHub runs every test on Linux,
too, on Intel and on ARM, with [another driver](docs/TESTING.md#on-other-machines).

## Try it

Programs for Macs with Apple silicon, for Linux and for Android phones come with every
[release](https://github.com/atlas-maps-app/atlas-engine/releases) ([how they are made](docs/RELEASES.md), and
[how to see that a file is the one that was published](docs/RELEASES.md#is-it-what-was-published)).

To build it takes [Rust](https://rustup.rs) and a Vulkan driver, but no GPU.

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

The picture is Africa by day, and what is printed is what it cost: some seconds, for the processor draws it.
And a window to fly in, on a Mac. The keys are printed when it opens. The second one is midnight in northern
Norway, under northern lights:

```
target/release/atlas --window
target/release/atlas --window --lat 69.6 --lon 19 --alt 400 --pitch 30 \
  --time 1700000000 --aurora 6
```

Without `--time` it is now, and a single picture of a place where it is night is black but for names and
stars. (A window gets used to the dark.) A copy of the program without the files in `assets` draws an Earth
without land, and says so. Without `ATLAS_VK_LIB` it looks for a driver in its bundle, if it is in one, or else
in the system. On a Mac the intended one is KosmicKrisp, which has drawn nothing yet
([docs/DRIVERS.md](docs/DRIVERS.md)).

| to | you need | it takes, on an Apple M1 Pro |
|---|---|---|
| try a crate that draws nothing: `cargo test -p atlas_geo` | Rust | seconds |
| run every test: `cargo test --workspace` | a driver, [tools for Android](docs/TESTING.md#what-ci-needs) (or `-- --skip apk::tests` behind it), and on a Mac somebody logged in: small windows open | half an hour |
| run them several files at a time: `cargo run -p xtask -- tests` | the same, with those tools | less |
| see whether a change is ready: `cargo run -p xtask -- ci` | also rustfmt and clippy | half an hour |
| see whether the tests notice bugs: `cargo run -p xtask -- mutants` | a driver, and those tools | five hours; with names, as in `mutants land_,gpu_mask`, minutes |
| see it on [a phone](docs/FIRST_START.md) | the tools for Android, and a cable | two phones have shown it yet |
| find out [what goes wrong on a phone](docs/parts/debug.md) | the phone, and nothing else | a second package, with a panel over the map and a log that it hands on. One phone has run it so far |

(The shell of a Mac takes a remark after a `#`, as some documents have behind their commands, for a part of the
command, until it is told `setopt interactive_comments`.)

All of it was made with Rust 1.100. `Cargo.toml` asks for 1.85 or later, which nobody has tried.

## Documents

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): how it is made, and what a new part touches.
- [docs/ROADMAP.md](docs/ROADMAP.md): what is done, what comes next, and what is not planned.
- [docs/TESTING.md](docs/TESTING.md): every step of the tests, and what they find.
- [docs/DATA.md](docs/DATA.md): which open data the Earth is and will be made of, under which licences, and
  what of it fits into 100 GB.
- [docs/DRIVERS.md](docs/DRIVERS.md): drivers, bundling, HDR displays, the choice of language.
- [docs/RELEASES.md](docs/RELEASES.md): how programs are made for others, and what that may do.
- [SECURITY.md](SECURITY.md): how to tell us in private that something can do harm.
- [docs/PHONES.md](docs/PHONES.md): what the GPUs of phones will do with this engine: reckoned, and what the
  first one said.
- [docs/parts/](docs/parts): one document per part.
- [docs/port/streets-gl.md](docs/port/streets-gl.md): what will be ported from streets.gl, and what will not.
- [CLAUDE.md](CLAUDE.md): the standing rules (no dependencies, tests are never deleted, measure then adopt, ...).

## Licence

Copyright (C) 2026 the Atlas engine authors.

This program is free software: you can redistribute it and/or modify it under
the terms of the GNU General Public License, version 3, as published by the
Free Software Foundation. It is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY
or FITNESS FOR A PARTICULAR PURPOSE. See [LICENSE](LICENSE) for the details.

Land, lakes, ice, rivers, borders and names in `assets/`, the land in `assembler/tests/data/`, and the land in
the [icon](docs/parts/icon.md) come from Natural Earth, which is in the public domain. The letters in `assets/open_sans.letters`
are made from Open Sans (Copyright 2020 The Open Sans Project Authors), and are under the SIL Open
Font License 1.1, which is beside them in [assets/open_sans.txt](assets/open_sans.txt). The heights
of the ground in `assets/` were made from ETOPO 2022, which its makers have given to the public (CC0
1.0): NOAA National Centers for Environmental Information. 2022: ETOPO 2022 15 Arc-Second Global
Relief Model. [DOI: 10.25921/fd45-gt74](https://doi.org/10.25921/fd45-gt74). The stars in
`assets/stars.lights` are made from the list of Sky Map (Stardroid), Copyright (c) 2026 Penterakt LLC,
GPL-3.0-or-later, which goes back to the Yale Bright Star Catalogue:
[assets/stars.txt](assets/stars.txt).
