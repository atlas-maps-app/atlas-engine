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
  coordinates, 2 px wide (the coverage integrated across the line: 1 px fully
  covered, fading out over 1 px on each side). The antialiasing uses an
  analytic pixel footprint instead of screen derivatives, so it does not
  depend on how a GPU forms them. That does not make it bit-identical on
  every GPU: see the known flaws.
- **Surface.** A constant ocean-like albedo until data layers exist.
- **Optional parts** in the same program, each with its own document:
  [atmosphere](atmosphere.md) and [aurora](aurora.md). Seven specialization
  constants switch them, set their sample counts and choose the output.
- **`atlas_globe::look`** tells with 160 rays on the CPU (4 µs) how bright the
  view is and whether the aurora can be in it, before anything is drawn. A
  window sets its exposure by it ([window](window.md)). Nothing is read back
  from the GPU. `e2e_the_exposure_fits_the_picture` and
  `e2e_an_aurora_in_the_picture_is_always_noticed` hold it against what the
  engine then draws, in 160 and 250 random views.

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

## What the geometry tests prove

`tests/e2e/tests/geometry_strict.rs`, about 4 s on SwiftShader. Every number
was measured there.

| test | expectation comes from | result |
|------|------------------------|--------|
| `e2e_horizon_is_exact_under_a_telephoto_lens` | geodetic altitude along the ray, `f64` | 0.25° field of view, 2 m up, 5 places: horizon 0 px off. `f32` `c` would be 4 to 6 px off, and the test asserts at least 2 px at each place |
| `e2e_silhouette_matches_geodetic_reference_to_a_tenth_of_a_pixel` | the same | 75 poses, 2 m to 30 000 km, sun behind the camera so that no ground is black: 99.94 % of the pixels judged, none wrong |
| `e2e_limb_has_the_closed_form_size` | tan θ = a / √(d² − b²) from the polar axis, semi-axes a, b / √(d² − a²) from the equatorial plane; no ray casting | 6 views: centre and semi-axes within 0.046 px, no judged pixel wrong |
| `e2e_graticule_lines_have_true_places_and_one_width` | forward projection of the geodetic line; the 2 px stated above | from above, latitudes 0° to 80°: centres within 0.04 px, widths 1.994 to 2.013 px |

"Judged" leaves out pixels whose expected value changes within 0.05 px of the
pixel centre. The older tests in `globe_geometry.rs` compare colours too, but
their reference shares the pixel-ray model, the unit-sphere intersection and
the antialiasing formula with the shader. The defects these tests must notice
are in `tests/mutants/geometry_*.mutant`.

## Known flaws

- The *hit point* is less exact than the silhouette, which the `f64` `c` term
  protects. The shader's `f32` arithmetic, repeated on the CPU from the real
  push constants for 200 000 near-vertical rays per altitude and compared with
  `f64`, puts it off by:

  | camera altitude | rms | worst | worst across the ray |
  |-----------------|-----|-------|----------------------|
  | 2 m to 10 km | 0.2 m | 0.6 m | 0.5 m |
  | 1 000 km | 0.3 m | 0.8 m | 0.6 m |
  | 10 000 km | 1.7 m | 7.3 m | 1.9 m |
  | 30 000 km | 12 m | 49 m | 5.3 m |

  Narrowing the camera position explains up to 0.4 m near the surface and
  2.1 m at 30 000 km. The rest is rounding in the shader's root, mostly along
  the ray, where it does not show. Irrelevant for the base globe; real
  geometry (tiles, buildings) must use relative-to-centre coordinates.
- **Graticule lines break up close to the ground.** One step of
  `f32` longitude is 0.8 m at the equator beyond 57° east or west, 1.5 m
  beyond 115°. Seen from 200 m, straight down, at 36 meridians
  and 8 latitudes: at 0.4 m per pixel 8 of 288 lines were missing, at 0.1 m
  per pixel 135, at 0.05 m per pixel 186; lines still drawn were up to
  1.6 m out of place. At 0.8 m per pixel none was missing, but 38 were not
  2 ± 0.5 px wide. With a 50° field
  of view and 1080 rows, 0.4 m per pixel is an altitude of about 460 m.
- The graticule is not the same on every GPU. Vulkan allows `atan` an error of
  4096 ULP, which at longitude 180° is up to 1e-3 rad, 6 km. Drivers are
  normally far better; only SwiftShader has been measured.
- A camera below the ellipsoid (inside the Earth) is not handled: the globe
  disappears. The free-fly floor prevents it; "into the Earth" is a roadmap
  item.
- Meridians stop at ±85°; the pole shows the 90° "parallel" as a dot.
- Graticule lines that run away from the camera are too wide. The footprint is
  that of the foreshortened direction, for every line. Lines across the view
  keep their 2 px at any slant (measured down to 30° above the horizon), but
  receding ones grow as 1 / sin(elevation angle): 2.3 px at 60°, 2.9 px at
  45°, 4.1 px at 30°, up to 20 times the width at the limb, where the factor is
  capped.
- Night-side ground is exactly black (no ambient, no city lights yet), so a
  test can tell it from space without the atmosphere only by putting the sun
  behind the camera, as the silhouette test does.
