# Atlas engine

A map engine built from scratch around an exact globe: pure Rust, native
Vulkan, zero dependencies, designed for ARM mobile GPUs first.

**Status: the foundation, and the first layers of a map.** It renders the WGS84 ellipsoid with the
land of the Earth, its coasts, lakes, ice, rivers and borders, a graticule, a physically based
atmosphere, northern lights and the disc of the sun, in SDR, HDR10 or scene-linear float, and
reports what each frame costs. On a Mac you can fly around it in a window. There are no roads or
names yet and no 3D world, and it has not run on a real GPU: every picture and number here comes
from a CPU implementation of Vulkan. What comes next is in [docs/ROADMAP.md](docs/ROADMAP.md).

![Globe at the terminator](docs/images/globe_terminator.png)

![Rivers and borders of Europe from 700 km](docs/images/lines_europe.png)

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
  real `vulkan_core.h`: 824 layouts and constants, 474 field types, 90
  function signatures. The release binary has about 590 KB on a Mac (`ci`
  refuses one over 600 KB).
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
  sample. All three are chosen in the time that land alone took before.
- **Rivers and borders**, as wide as they should be on the screen, with smooth edges. Each
  begins as nothing and grows as you come closer, so nothing is there all at once. A border on
  which countries do not agree is dashed. A line is drawn as one small triangle for every edge,
  and a pixel works out how much of its square the line covers. Held against rays in 2,724
  pictures, from 10 cm to 30,000 km up and through lenses of up to 170 degrees, lines cover 98%
  to 100% of what they should, and a pixel is usually off by 0.075 or less. (Only an extreme lens
  can make a line wider than a picture shows. Then parts of it are missing.) Both cost 4 to
  5% of a frame, and nothing where none is in sight ([docs/parts/lines.md](docs/parts/lines.md)).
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
- **HDR.** Scene-linear pipeline; HDR10 (BT.2020 PQ, 10 bit) and SDR (8 or
  10 bit) outputs verified numerically. A fine pattern hides the steps of each:
  over 8 x 8 pixels, slow gradients are about ten times as exact as without it
  ([docs/parts/output.md](docs/parts/output.md)).
- **A frame builder with contracts.** One draw, three vertices and 80 bytes per frame for the globe;
  20 bytes and a draw for each tile of land, lakes, ice or lines. A steady frame allocates nothing
  and creates nothing, and that is counted at the driver, not only by the engine. The code of a part
  that is off is cut out of the GPU program before the driver sees it, and what is left is held to
  an instruction budget ([docs/parts/spirv.md](docs/parts/spirv.md)).
- **A window to fly in** (macOS on Apple silicon so far), with six degrees of
  freedom, from orbit down to two metres above the ground. A frame is drawn
  only when it would differ from the one on show, so at rest the program
  sleeps; in motion the quality follows the time the GPU needs, by a
  controller with a proven bound on how often it changes its mind. The exposure
  follows the light as eyes do ([docs/parts/window.md](docs/parts/window.md)).
- **A gate for data from outside**, the only way in: strict readers in safe
  Rust, with limits set by the caller. So far it reads OpenStreetMap's files
  (PBF), and areas and lines out of zipped shapefiles with the tables beside them, the way
  Natural Earth's land and rivers come.
  Its decompressor says the same as the original zlib about 23,000 damaged
  streams ([docs/parts/gate.md](docs/parts/gate.md)).
- **An assembler** that makes the world's files. So far those are five: land, lakes, ice,
  rivers and borders, 6.2 MB for seven levels of detail, made from
  [Natural Earth](https://www.naturalearthdata.com/) (public domain). The land's area agrees
  with published ones to 0.3%. Areas that touch or overlap in the files become one
  ([docs/parts/assembler.md](docs/parts/assembler.md)).
- **687 tests**, edge to edge where it matters, in an append-only ledger, and
  **962 deliberate defects** that the tests are required to notice.

Every part has a document with its budget, its measurements and a list of
known flaws. They are worth reading before relying on anything.

## Try it

```
cargo build --release -p atlas_app
ATLAS_VK_LIB=/path/to/libvulkan-or-driver \
  target/release/atlas --out globe.png --measure
target/release/atlas --window
target/release/atlas --window --lat 69.6 --lon 19 --alt 400 --pitch 30 \
  --time 1700000000 --aurora 6    # midnight in northern Norway
target/release/atlas --help
```

`ATLAS_VK_LIB` may name a Vulkan loader or a bare driver; without it the
engine looks for a bundled, then a system `libvulkan`. On macOS the intended
driver is KosmicKrisp bundled with the application
([docs/DRIVERS.md](docs/DRIVERS.md)); the test suite runs on SwiftShader
([docs/TESTING.md](docs/TESTING.md)).

```
cargo test --workspace
cargo run -p xtask -- ci
cargo run -p xtask -- mutants
```

## Documents

- [CLAUDE.md](CLAUDE.md): the standing rules (no dependencies, tests are never
  deleted, measure then adopt, ...).
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- [docs/ROADMAP.md](docs/ROADMAP.md)
- [docs/TESTING.md](docs/TESTING.md)
- [docs/DRIVERS.md](docs/DRIVERS.md): drivers, bundling, HDR displays, the
  choice of language.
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

Land, lakes, ice, rivers and borders in `assets/`, and the land in `assembler/tests/data/`, come
from Natural Earth, which is in the public domain.
