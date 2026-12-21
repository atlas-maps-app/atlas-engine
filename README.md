# Atlas engine

A map engine built from scratch around an exact globe: pure Rust, native
Vulkan, zero dependencies, designed for ARM mobile GPUs first.

**Status: increment 1 of the roadmap (globe foundation).** It renders the
WGS84 ellipsoid with a graticule and a physically based atmosphere, headless,
in SDR, HDR10 or scene-linear float, and reports exactly what each frame
costs. There is no window, no map data and no 3D world yet; see
[docs/ROADMAP.md](docs/ROADMAP.md).

![Globe at the terminator](docs/images/globe_terminator.png)

![Sunset seen from a 400 km orbit](docs/images/orbit_sunset.png)

## What exists

- **No dependencies at all.** `Cargo.lock` contains only this workspace. The
  Vulkan bindings are written by hand and verified, 570 entries, against the
  real `vulkan_core.h`. The release binary is about 400 KB.
- **An exact globe.** The ellipsoid is ray cast per pixel; the equatorial
  bulge, geodetic (not geocentric) coordinates and the horizon from 2 m above
  the ground are all tested against an independent `f64` reference.
- **Atmosphere.** Rayleigh, Mie and ozone single scattering with four quality
  tiers: blue limb, red orbital sunsets, black midnight sky.
- **HDR.** Scene-linear pipeline; HDR10 (BT.2020 PQ, 10-bit) and SDR outputs
  verified numerically.
- **A frame builder with contracts.** One draw, three vertices, 80 bytes per
  frame; zero heap allocations in steady state; GPU memory accounted to the
  byte; parts that are off are not in the GPU program.
- **Free-fly camera** logic with six degrees of freedom, and an adaptive
  quality controller (both tested; not yet attached to a window).
- **78 tests**, edge to edge where it matters, in an append-only ledger.

## Try it

```
cargo build --release -p atlas_app
ATLAS_VK_LIB=/path/to/libvulkan-or-driver \
  target/release/atlas --out globe.png --measure
target/release/atlas --help
```

`ATLAS_VK_LIB` may name a Vulkan loader or a bare driver; without it the
engine looks for a bundled, then a system `libvulkan`. On macOS the intended
driver is KosmicKrisp bundled with the application; the test suite runs on
SwiftShader (see [docs/TESTING.md](docs/TESTING.md)).

```
cargo test --workspace
cargo run -p xtask -- ci
```

## Documents

- [CLAUDE.md](CLAUDE.md): the standing rules (no dependencies, tests are never
  deleted, measure then adopt, ...).
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- [docs/ROADMAP.md](docs/ROADMAP.md)
- [docs/TESTING.md](docs/TESTING.md)
- [docs/parts/](docs/parts): one document per part, each with its budget,
  measurements and known flaws.

## Licence

Copyright (C) 2026 the Atlas engine authors.

This program is free software: you can redistribute it and/or modify it under
the terms of the GNU General Public License, version 3, as published by the
Free Software Foundation. It is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY
or FITNESS FOR A PARTICULAR PURPOSE. See [LICENSE](LICENSE) for the details.
