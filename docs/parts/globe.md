# Globe (`atlas_globe`, `shaders/globe.*`)

Renders the WGS84 ellipsoid exactly, per pixel, by ray casting in the
fragment shader of one screen-covering triangle. No vertex buffers, no
textures, no descriptor sets. (With [land](land.md) in the picture there is one, for the
image that says how much of each pixel is land, and how much ice, and for the one that says how
much of it [rivers and borders](lines.md) cover, and [roads](roads.md). And there are some that are read
through a sampler: the image of how steep the ground is, with [light and shadow on it](relief.md), the one of
[what covers it](cover.md), and that of [photos of it](photos.md), each with a block of numbers beside it, and the small [tables of the air](atmosphere.md#the-table).)

- **Space.** "Unit space": ECEF scaled by (1/a, 1/a, 1/b), in which the
  ellipsoid is the unit sphere. The geodetic normal is recovered as
  `normalize(s * (1, 1, a/b))`.
- **Rays.** Where a ray goes follows from which pixel it is for (`gl_FragCoord`): from how many
  pixels that is beside the middle of the picture, which is exact, and how far a ray goes aside for
  each. Nothing comes from the corners of the triangle. A GPU puts those on a grid, of 1/16 of a pixel
  with SwiftShader and of 1/256 with Mesa, and all that it works out between them goes with them. To the
  triangle over the whole screen that does nothing, as its corners are on whole pixels. But there is
  one more for every [light in the sky](planets.md), and until 2026-12-24 the rays in those were up to
  1/32 of a pixel beside the others. Where one lay over the edge of the Earth that was there once more,
  beside itself: a star right above the ground was missing, and another one stood on it. Now a
  pixel has the same ray in every triangle that there is, to the last bit.
  What 32 bits leave out of it is this much of a pixel at most, in 400,000 rays through lenses of 0.01°
  to 127° for each number; in brackets for a GPU that divides as badly as Vulkan allows (2.5 units in the last
  place):

  | picture | 1280 x 720 | 3840 x 2160 | 8192 x 4320 |
  |---|---:|---:|---:|
  | at the edge | 0.0001 (0.0003) | 0.0004 (0.0009) | 0.0006 (0.0018) |
  | close to the middle | 0.000004 (0.00001) | 0.00002 (0.00004) | 0.00002 (0.00009) |
  | the same between three corners, at the edge | 0.0003 | 0.0007 | 0.0016 |
  | close to the middle | 0.0001 | 0.0003 | 0.0006 |

  It takes 5 instructions, and a dozen that fetch numbers or pick some out of a vector.
- **Precision.** The CPU packs the camera in unit space and the term
  `c = |o|² − 1` computed in `f64`; the shader uses the cancellation-free near
  root `t = c / (−b + √(b² − c))`.
- **From far away** (c > 1, more than 2,600 km up) that is not enough. `b² − c` is a
  difference of two numbers as large as the square of the distance, and what 32 bits leave
  out of a ray's direction, some 2e-8 radians, is multiplied by the distance on the way. So the CPU
  hands over another place: the one straight ahead of the viewer that is nearest to the Earth's
  centre, worked out in `f64`, and how far ahead it is. A pixel works out how far its ray goes
  aside on every step ahead, not where it goes, and that is a small number when the lens is long.
  From both follows where the ray passes that place, then its own place nearest to the
  centre, and all ways are counted from there: ground, air and aurora are small numbers, however
  far away the viewer is. In `f32`, how far a ray passes from the centre is off by this much
  (rms, in units of a; 100,000 rays at the globe's edge for each, from the real push constants):

  | distance from the centre | 1.02 | 1.3 | 2 | 10 | 60 | 1000 | 4500 |
  |---|---:|---:|---:|---:|---:|---:|---:|
  | by `b² − c` | **6e-9** | **5e-8** | 1.8e-7 | 7e-6 | 2.1e-4 | 6e-2 | – |
  | every ray from the viewer to its nearest place, until 2026-12-23 | | | 5e-8 | 2.5e-7 | 1.5e-6 | 2.5e-5 | 1.1e-4 |
  | by the place ahead | | | **4e-8** | **4e-8** | **4e-8** | **4e-8** | **4e-8** |

  4e-8 is 24 cm. It costs 17 of the bare globe's 77 instructions, and no time that can be
  measured: 23 to 24 ms of all processors together for a picture of 1280x720 before and after,
  best of five runs of 15 frames, SwiftShader.
- **Angles** (latitude and longitude for the graticule, the way around the pole and the distance from
  it for the aurora) are polynomials of the shader's own, `angle` and `degrees_off`. Vulkan has
  functions for them, but asks for no more than an error of 4096 times that of a rounding, and drivers
  make use of that: Mesa's `atan` puts the 40th parallel 8 m beside its place, and its
  `asin` the outer edge of an aurora 1.4 km. Those here are right to 3e-7 radians and 3e-5
  degrees (to 4e-7 radians on a GPU that divides as badly as Vulkan allows), and no slower than
  SwiftShader's: with the graticule a picture takes 30 ms of processor time instead of 33, with an
  aurora 355 instead of 365. They choose between two numbers with `mix`, not with `?:`, of which
  the compiler makes branches. In the aurora there is a loop around them, which has eight branches
  as it is, and Qualcomm's compiler is
  [said](https://github.com/google/dawn/blob/main/src/dawn/native/vulkan/PhysicalDeviceVk.cpp) to
  crash at some loops. The pictures are the same to the last bit (60 compared).
- **Graticule** (optional): 10° parallels and meridians at *geodetic*
  coordinates, 2 px wide (the coverage integrated across the line: 1 px fully
  covered, fading out over 1 px on each side), in a neutral grey of
  reflectance 0.9 laid over the ground at 60 %. Meridians stop at ±85°. The
  antialiasing uses an analytic pixel footprint instead of screen derivatives,
  so it does not depend on how a GPU forms them. The footprint grows with the
  slant of the ground by up to 20 times, which is reached 2.9° above the
  horizon; seen at a lower angle, lines across the view get thinner in
  proportion, to 1 px at 1.4°.
- **Surface.** One colour for the sea and lakes, one for land and one for ice, mixed by how
  much of the pixel each has. Without the land part all of it is sea. Rivers have the colour of
  the sea and go over the land, but not over the ice. Relief makes all of this lighter or darker. Then
  the graticule goes over it. Roads, motorways and borders come last, in this order.
  The colours are numbers at the top of `shaders/globe.frag`, where they are drawn from, and the same are in
  `crates/atlas_globe/src/lib.rs`, for the tests and for whoever is not a shader; the sea is in the tests'
  model of the air once more (`tests/e2e/src/atmosphere_reference.rs`). Who changes one of them changes all
  and compiles the shader anew. `e2e_colours_are_the_same_in_the_shader_and_in_the_engine` says which differ.
- **Optional parts** in the same program, each with its own document:
  [land and ice](land.md), [rivers and borders](lines.md), [roads](roads.md), [relief](relief.md), [what covers the ground](cover.md),
  [photos of it](photos.md),
  [atmosphere](atmosphere.md), [aurora](aurora.md), [sun](sun.md), [Moon](moon.md),
  [planets](planets.md), [stars](stars.md) and [dithering](output.md#dithering).
  Specialization constants (`SPEC_WORDS`) switch them, set their sample counts, say how large an image is and choose
  the output. The driver gets the program without the parts that are off ([spirv](spirv.md)).
- **`atlas_globe::look`** tells on the CPU, before anything is drawn, how bright
  the view is (`brightest`: at most 96 rays, 5 to 11 µs at dusk and by night, 0.1
  to 4 µs by day), whether the sun blinds in it
  (`light_in_view`) and whether an aurora would show in it (`aurora_in_sight`: up to
  3 µs). A window sets its exposure by the first two
  ([window](window.md#exposure)); by the third the frame builder leaves an aurora
  out that nobody would see ([aurora](aurora.md#when-it-is-drawn)). Nothing is read
  back from the GPU. `tests/e2e/tests/look.rs` and `sun.rs` hold them against what
  the engine then draws, in some 5800 views.

## Budget (asserted by tests)

Without land and relief, whose budgets are in their own documents ([land](land.md#budget-asserted-by-tests),
[relief](relief.md#budget-asserted-by-tests)):

| per frame | value |
|-----------|-------|
| passes / draws / vertices | 1 / 1 / 3 |
| push constants | 80 bytes, 112 with the Moon, 128 with planets or stars |
| uploads, heap allocations | 0 |
| GPU memory of its own | 0 (only the pipeline) |

## Measured

SwiftShader (CPU Vulkan) on an 8-core Apple M1 Pro VM, 1280x720, median of 9
frames, including the read-back copy. CPU-driver numbers only rank
configurations; they are not GPU frame times.

| configuration | frame |
|---------------|-------|
| globe + graticule, everything else off | 4.7 ms |
| CPU: build packets | 0.3 - 0.7 µs |
| CPU: record + submit | 12 - 19 µs |

(7.0 ms when the globe was the only part, and 14 to 15 ms after the aurora had come,
although it was off: see [spirv](spirv.md#measured).)

## What the geometry tests prove

`tests/e2e/tests/geometry_strict.rs`, about 4 s on SwiftShader. Every number
was measured there.

| test | expectation comes from | result |
|------|------------------------|--------|
| `e2e_horizon_is_exact_under_a_telephoto_lens` | geodetic altitude along the ray, `f64` | 0.25° field of view, 2 m up, 5 places: horizon 0 px off. `f32` `c` would be 4 to 6 px off, and the test asserts at least 2 px at each place |
| `e2e_silhouette_matches_geodetic_reference_to_a_tenth_of_a_pixel` | the same | 75 poses, 2 m to 30 000 km, sun behind the camera so that no ground is black: 99.94 % of the pixels judged, none wrong |
| `e2e_silhouette_is_as_exact_from_far_away` | the same | 100 poses, 1.3 to 4500 radii, pixels of 3.3e-6 radians and more: none wrong. By `b² − c`, up to a pixel beside its place from the Moon, 47 from 1000 radii |
| `e2e_silhouette_is_as_exact_through_a_telescope` | the same | 100 poses, 1.3 to 4500 radii, pixels that show 100 m and more: none wrong. With every ray starting out from the viewer 21 of the 100 had wrong ones, up to 305 where 155 are on the edge |
| `e2e_limb_has_the_closed_form_size` | tan θ = a / √(d² − b²) from the polar axis, semi-axes a, b / √(d² − a²) from the equatorial plane; no ray casting | 6 views: centre and semi-axes within 0.046 px, no judged pixel wrong |
| `e2e_graticule_lines_have_true_places_and_one_width` | forward projection of the geodetic line; the 2 px stated above | from above, latitudes 0° to 80°: centres within 0.04 px, widths 1.994 to 2.013 px |

"Judged" leaves out pixels whose expected value changes within 0.05 px of the
pixel centre. The older tests in `globe_geometry.rs` compare colours too, but
their reference shares the pixel-ray model, the unit-sphere intersection and
the antialiasing formula with the shader. The defects these tests must notice
are in `tests/mutants/geometry_*.mutant`.

And `tests/e2e/tests/graticule.rs`, under a second:

| test | expectation comes from | result |
|------|------------------------|--------|
| `e2e_meridians_end_at_85_degrees` | the 85° stated above, projected | north and south: full width up to 2 px (0.0025°) before the end, nothing from 2 px beyond it |
| `e2e_lines_across_the_view_keep_their_width_down_to_the_footprint_floor` | 2 px, times 20 sin(elevation) where that is below 1 | 30° to 1° above the horizon: within 0.6 % |
| `e2e_lines_keep_their_width_near_the_corner_of_a_wide_picture` | 2 px | 90° field of view, up to 48° off the axis: 2.000 to 2.012 px |
| `e2e_lines_are_a_neutral_grey_over_the_ground` | the reflectances stated above | all three channels within 0.2 %, on the line and beside it |

From far away `globe_geometry.rs` also compares light, colours and lines, up to 1000 radii,
[atmosphere_reference.rs](atmosphere.md#accuracy) the air and `aurora.rs` the aurora, up to 600.
Nothing of the Earth is seen when it is behind the viewer.

`tests/e2e/tests/light.rs` renders with a sun of 2π, 10 and 1 instead of the
usual π: ground and sky are proportional to it within 0.1 %, and right in
absolute terms.

## Known flaws

- The *hit point* is less exact than the silhouette, which the `f64` `c` term
  protects. The shader's `f32` arithmetic, repeated on the CPU from the real
  push constants for 200 000 near-vertical rays per altitude and compared with
  `f64`, puts it off by:

  | camera altitude | rms | worst | worst across the ray |
  |-----------------|-----|-------|----------------------|
  | 2 m to 10 km | 0.2 m | 0.6 m | 0.6 m |
  | 1 000 km | 0.3 m | 0.9 m | 0.6 m |
  | 3 000 km | 0.5 m | 1.7 m | 1.1 m |
  | 10 000 km | 0.5 m | 1.7 m | 1.1 m |
  | 380 000 km (the Moon), or 28 million | 0.5 m | 1.6 m | 1.2 m |

  (With every ray starting out from the viewer, until 2026-12-23, it was 1.5 m from 10 000 km
  and 39 m from the Moon, 137 m at worst.)
  Narrowing the camera position explains up to 0.4 m of it. The rest is rounding in the
  shader's root, mostly along
  the ray, where it does not show. Irrelevant for the base globe; real
  geometry (tiles, buildings) must use relative-to-centre coordinates.
- **Pixels of less than 3.3e-6 radians** (a lens of 0.2° on 1080 rows) are finer than what `f32`
  makes of a ray's direction, for viewers up to 2 640 km: at a fifth of that up to 3 % of the pixels
  at the globe's edge are wrong. From further away that begins at pixels that show less than about
  10 m there.
- **Lenses of more than 179°.** Rays of a viewer above 2 640 km start out beside the Earth, and the
  widest of them run far past it. At 179.9° that puts 0.5 % of the pixels at the globe's edge up to
  half a pixel beside their places. `atlas` takes lenses of 1° to 170°.
- **Graticule lines break up close to the ground.** One step of
  `f32` longitude is 0.8 m at the equator beyond 57° east or west, 1.5 m
  beyond 115°. Seen from 200 m, straight down, at 36 meridians
  and 8 latitudes: at 0.4 m per pixel 8 of 288 lines were missing, at 0.1 m
  per pixel 135, at 0.05 m per pixel 186; lines still drawn were up to
  1.6 m out of place. At 0.8 m per pixel none was missing, but 38 were not
  2 ± 0.5 px wide. With a 50° field
  of view and 1080 rows, 0.4 m per pixel is an altitude of about 460 m.
- A camera below the ellipsoid (inside the Earth) is not handled. Every ray
  that points down shows the surface overhead, mirrored through the camera,
  without graticule lines; every ray that points up misses the ground and is
  black. With the atmosphere on, the sky shines through from just below the
  surface, fades out within some 30 km, and from about 107 km down pixels are
  NaN, because the density grows past what `f32` holds. (Seen by rendering
  from 10 m to 1000 km below 40° N; no test pins it.) The free-fly floor
  prevents it; "into the Earth" is a roadmap item.
- Meridians stop at ±85°; the pole shows the 90° "parallel" as a dot.
- Graticule lines that run away from the camera are too wide. The footprint is
  that of the foreshortened direction, for every line. Lines across the view
  keep their 2 px at any slant down to 2.9° above the horizon, but receding
  ones grow as 1 / sin(elevation angle): 2.3 px at 60°, 2.9 px at
  45°, 4.1 px at 30°, up to 20 times the width at the limb, where the factor is
  capped. Who looks along a parallel close to the ground sees that best: from 100 m or
  1 km up the 40th is a grey band of 50 px that goes up to the horizon, 3° wide at 45°
  in 720 lines, where a line of 2 px should be.
- Night-side ground is exactly black (no ambient, no city lights yet), so a
  test can tell it from space without the atmosphere only by putting the sun
  behind the camera, as the silhouette test does.
