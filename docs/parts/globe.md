# Globe (`atlas_globe`, `shaders/globe.*`)

Renders the WGS84 ellipsoid exactly, per pixel, by ray casting in the
fragment shader of one screen-covering triangle. No vertex buffers, no
textures, no descriptor sets.

- **Space.** "Unit space": ECEF scaled by (1/a, 1/a, 1/b), in which the
  ellipsoid is the unit sphere. The geodetic normal is recovered as
  `normalize(s * (1, 1, a/b))`.
- **Precision.** The CPU packs the camera in unit space and the term
  `c = |o|² − 1` computed in `f64`; the shader uses the cancellation-free near
  root `t = c / (−b + √(b² − c))`.
- **Graticule** (optional): 10° parallels and meridians at *geodetic*
  coordinates, antialiased with an analytic pixel footprint (no screen
  derivatives, so it is identical on every GPU and stable at the limb).
- **Surface.** A constant ocean-like albedo until data layers exist.

## Budget (asserted by tests)

| per frame | value |
|-----------|-------|
| passes / draws / vertices | 1 / 1 / 3 |
| push constants | 80 bytes |
| uploads, heap allocations | 0 |
| GPU memory of its own | 0 (only the pipeline) |

## Measured

SwiftShader (CPU Vulkan) on an 8-core Apple M1 Pro VM, 1280x720, median of 9
frames, including the read-back copy. CPU-driver numbers only rank
configurations; they are not GPU frame times.

| configuration | frame |
|---------------|-------|
| globe + graticule, atmosphere off | 7.0 ms |
| CPU: build packets | 0.3 - 0.7 µs |
| CPU: record + submit | 13 - 15 µs |

## Known flaws

- Camera position reaches the shader as `f32` in unit space (~0.4 m). The
  horizon and silhouette are protected by the `f64` `c` term, but the hit
  *point* jitters by up to ~0.5 m. Irrelevant for the base globe; real
  geometry (tiles, buildings) must use relative-to-centre coordinates.
- A camera below the ellipsoid (inside the Earth) is not handled: the globe
  disappears. The free-fly floor prevents it; "into the Earth" is a roadmap
  item.
- Meridians stop at ±85°; the pole shows the 90° "parallel" as a dot.
- The graticule line width uses the conservative (tangential) pixel
  footprint, so lines are slightly wider than 1.5 px away from the image
  centre at wide fields of view.
- Night-side ground is exactly black (no ambient, no city lights yet), so
  tests cannot tell night ground from space without the atmosphere.
