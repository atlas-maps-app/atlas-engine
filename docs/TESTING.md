# Testing

```
cargo test --workspace          # everything
cargo run -p xtask -- ci        # tests + release build + Android type-check
```

## Edge to edge

`tests/e2e` drives the engine the way an application does: a camera goes in, a
frame is built, executed on a real Vulkan implementation, and the pixels are
read back and judged. Three kinds of judgement, in order of preference:

1. **Independent reference.** `tests/e2e/src/reference.rs` renders the globe
   on the CPU in `f64`, in real ECEF space, through `atlas_geo`. It shares no
   code and no coordinate system with the shader path (which works in scaled
   unit space from packed `f32`). Agreement is evidence of geometric truth.
2. **Physical property.** Where no closed form exists (atmosphere): the limb
   is blue by day and dark by night, sunsets are red low and blue high, the
   midnight sky is exactly black, nadir radiance matches the single-scattering
   estimate, quality tiers converge.
3. **Exact accounting.** Draw calls, bytes, allocations, GPU memory and
   object counts are asserted as equalities.

Golden images are avoided: they pin whatever the code did the day they were
taken, on one driver.

## Vulkan driver for tests

GPU tests never skip. They look for, in order:

1. `ATLAS_VK_LIB=/path/to/library` (a Vulkan loader or a bare driver),
2. a SwiftShader CPU driver (`libvk_swiftshader.dylib`) inside any
   Chromium-based application in `/Applications`,
3. the engine's default search (bundled, then system `libvulkan`).

SwiftShader is a complete, deterministic CPU implementation of Vulkan, which
makes the suite runnable on machines and CI runners without a GPU. Timings
from it say nothing about real GPUs; only *ratios between configurations* are
asserted (`e2e_parts_that_are_off_cost_nothing`).

Not covered yet: validation layers (none installed here), real mobile GPUs.
Both are roadmap items; until then Vulkan usage is checked by review.

## The ledger

`tests/e2e/LEDGER.txt` lists every test in the workspace and is append-only.
`e2e_test_ledger_is_append_only` fails when a listed test disappears and when
a new test is not listed yet. Register new tests with:

```
ATLAS_LEDGER_UPDATE=1 cargo test -p e2e --test ledger
```

## Artefacts

Tests write the frames they judged to `target/e2e-artifacts/*.png` (tone
mapped) so a failure can be looked at.

## What the suite pins today

| area | tests |
|------|-------|
| Vulkan ABI | `e2e_vk_abi_matches_c_header`: 570 entries against `vulkan_core.h` |
| Ellipsoid | reference match from orbit; flattening (a sphere fails); 48 random poses from 30 m to 30 000 km at any attitude; horizon within 1 px from 2 m |
| Graticule | lines on *geodetic* parallels/meridians (geocentric fails by ~11 px) |
| Atmosphere | limb colours day/night, orbital sunset by altitude, nadir magnitude, sky from the ground, 64 random poses finite and bounded, tier convergence |
| Output | SDR = sRGB(ACES(linear)) within 1.5 codes; HDR10 = PQ(BT.2020(linear)) within 1.5 codes; highlights above reference white; exposure linear |
| Budgets | 200 steady frames with 0 allocations; 1 draw / 3 vertices / 80 bytes; GPU memory = target + readback; disabled parts absent; pipeline cache bounded; clean teardown |
| Repository | no external dependencies; SPIR-V matches sources; ledger append-only |
