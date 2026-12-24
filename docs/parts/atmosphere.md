# Atmosphere (inside the globe pass)

Single scattering, ray-marched in the globe's fragment shader: Rayleigh, Mie
(Henyey-Greenstein) and ozone absorption in a 100 km shell around the WGS84
ellipsoid. Sun optical depth is marched per view sample with quadratically
spaced samples. The planet's shadow is hard. Whether a sample lies in it is
decided by exact ray/ellipsoid intersection (in `f64` the same formula agrees
with ECEF at all of 200 000 random points); where the edge falls between two
samples it is not resolved.

## Model

Bruneton 2017 / Hillaire 2020 Earth parameters, channels at 680, 550 and
440 nm. "Height" is geodetic height above the ellipsoid.

| quantity | value |
|----------|-------|
| Rayleigh scattering (= extinction) at the ground | (5.802, 13.558, 33.1) 1e-6 / m, i.e. 1.24062e-6 / λ⁴ (λ in µm) |
| Rayleigh profile, phase | exp(-h / 8000 m), 3/(16π) (1 + µ²) |
| Mie extinction, scattering at the ground | 4.440e-6 / m (= 5.328e-3 / 1200 m), 3.996e-6 / m (albedo 0.9) |
| Mie profile, phase | exp(-h / 1200 m), Henyey-Greenstein, g = 0.8 (not the cited models' form, see known flaws) |
| Ozone absorption at its peak | (0.650, 1.881, 0.085) 1e-6 / m |
| Ozone profile | tent: 1 at 25 km, 0 at 10 km and 40 km |
| Ground | Lambertian on the geodetic normal, albedo (0.020, 0.060, 0.140) |
| Sun | parallel light, illuminance π: a white surface facing it has radiance 1 |

µ is the cosine between the direction of view and the direction to the sun.

## Space

The shader marches in unit space (ECEF scaled so the ellipsoid is the unit
sphere, see globe.md). Angles and lengths do not survive that scaling, so:

- the sun's direction is mapped into unit space for the sun paths and the
  planet's shadow: `normalize(l * (1, 1, a/b))`. The ECEF direction used
  unchanged is up to 0.096° off, 10.7 km on the ground;
- the scattering angle is taken between the real (ECEF) directions;
- each ray has its own factor from unit-space length to metres, between b
  and a;
- height = `(|p| - 1) * a * (1 - e²/2 * z²)`. `|p| - 1` alone is up to 0.34%
  too large (336 m at 100 km above a pole); the factor leaves 1e-4 (10 m).

The ground's Lambert term uses the true normal and the true sun direction.

## Quality tiers

`ATMOSPHERE_TIERS` sets the sample counts through specialization constants;
with the part off no path in the shipped SPIR-V leads to its code
(`e2e_disabled_parts_are_unreachable_in_the_gpu_program`). A pixel that shows
sky costs
`view * (1 + sun)` density evaluations; one that shows ground costs `sun` more,
for the sunlight on the ground.

| tier | view x sun samples | density evaluations, sky pixel | ground pixel |
|------|--------------------|-----|-----|
| 0 | 6 x 2 | 18 | 20 |
| 1 | 10 x 3 | 40 | 43 |
| 2 | 16 x 4 | 80 | 84 |
| 3 | 32 x 8 | 288 | 296 |

## Accuracy

Measured against an independent reference
(`tests/e2e/src/atmosphere_reference.rs`): `f64`, ECEF metres, geodetic
heights, adaptive Gauss-Legendre panels cut at every kink. Doubling its step
counts changes it by at most 5e-5, and for sunlight on the ground it agrees
with the closed Beer-Lambert form to 0.03% (sun 20° up or higher). Its
constants are held to their sources by tests of their own, so that the same
slip in the shader and in the reference cannot pass: the three profiles and the
haze's asymmetry exactly, ozone within 0.2% of 300 Dobson units times the cross
sections. That sky and ground are proportional to the sun's illuminance is
tested in `tests/e2e/tests/light.rs`.

Errors are the worst of the three channels, relative to the reference; below a
radiance of 1e-4 they are relative to 1e-4.

**The model.** With 1024 x 128 samples the shader equals the reference within
0.14% (mean 0.03%) over 5278 pixels in 21 scenes, from 2 m to 4 radii, equator
to poles, day to night. Storing a half float accounts for 0.05% of that. What
each correction above is worth, as the largest error without it:

| without | converged shader | tier 3 |
|---------|------------------|--------|
| all four (the shader before) | 30.5% (twilight, sun 2° down) | 33.3% |
| sun direction mapped | 30.2% | 32.9% |
| height factor | 3.5% (limb at 78 km) | 3.5% there, instead of 2.0% |
| real scattering angle | 0.64% (0.30% if both directions are taken in unit space) | lost in its own error |
| length factor per ray | 0.40% | lost in its own error |

**The tiers.** Largest and mean error in percent:

| seen from, sun | tier 0 | tier 1 | tier 2 | tier 3 |
|----------------|--------|--------|--------|--------|
| space, sun 10° up or more | 17.3 / 11.9 | 12.7 / 7.5 | 5.7 / 2.7 | 2.0 / 0.8 |
| space, sun lower (terminator, twilight) | 77 / 29 | 49 / 16 | 18.7 / 6.6 | 4.8 / 1.6 |
| 10 km, day | 32.8 / 16.7 | 13.6 / 7.8 | 5.8 / 3.2 | 1.4 / 0.7 |
| 2 m, more than 30° from the sun | 61 / 24 | 25.6 / 10.9 | 18.0 / 5.8 | 4.5 / 1.6 |
| 2 m, within 30° of the sun | 78 / 44 | 67 / 27 | 46 / 18 | 17.6 / 5.7 |
| 2 m, sun below the horizon | 246 / 70 | 48 / 33 | 36 / 10 | 6.7 / 2.7 |

Nadir radiance over the day side, seen from orbit, is off by at most 11.1%,
6.3%, 2.1% and 0.5% in tiers 0 to 3; at slant angles tier 3 stays within
0.84%, and at the limb right around the sun within 2.7%. Sunlight on the
ground (tier 3) is off by 0.5% with the sun overhead, 1.0% at 30°, 2.5% at 10°
and 3.6% at 5°.

The sky inside the planet's shadow is exactly black in every tier.

**From far away** the air at the globe's edge is as exact as from near by: tier 3 is within
1.3% from 3, 60 and 157 radii, and within 0.8% from 600, where a pixel is 13 km high. With as many
samples as one likes it is 0.1% from everywhere. That is because rays start out beside the Earth
([globe](globe.md)). When they came from the viewer it was 4.6% from 600 radii, and with ways along
them counted from there, too, 29% from the Moon's distance and 89% from 157 radii.

## Light that turns more than once

The engine does not have it yet. What will judge it is there: random walks
(`tests/e2e/src/walks.rs`) that go backwards from the eye through the reference's air, in `f64`,
and ask at every turn what comes there from the sun. No table, no integral and no formula stands in
for the way through the air. Every answer comes with its error, one standard deviation. The Earth
is a ball for them, as large as at the equator.

They were held against what is known without them (`tests/e2e/tests/walks.rs`: 16 million walks, 12
s of one core; 25 times as many with `ATLAS_WALKS=25`). The same digits come out on a Mac and on
Linux, on ARM and on Intel:

| | walks | 25 times as many | known |
|---|---:|---:|---:|
| light back from a deep layer that scatters to all sides alike, for three pairs of slants, albedo 0.9, 0.9 and 0.99 ([Chandrasekhar's H](https://arxiv.org/abs/1611.10197), table 3) | 0.12269 ± 0.00022 | 0.12256 ± 0.00004 | 0.12257 |
| | 0.05049 ± 0.00013 | 0.05051 ± 0.00003 | 0.05050 |
| | 0.14542 ± 0.00028 | 0.14564 ± 0.00006 | 0.14561 |
| a layer of haze (g = 0.75, albedo 0.9, 2 deep) straight below the sun: sent back, and scattered through ([van de Hulst](https://omlc.org/software/mc/mcml/MCman.pdf), table 6.1) | 0.0976 ± 0.0004 | 0.09742 ± 0.00007 | 0.09739 |
| | 0.5255 ± 0.0013 | 0.5252 ± 0.0003 | 0.5256 |
| under a sky that is bright all over, on an Earth where nothing takes any light: 8 rays in three colours, off from what they would bring if nothing were there, all together | -0.05% ± 0.09% | -0.02% ± 0.02% | 0 |
| the first turn on 16 rays in three colours, off from the reference above, all together | -0.001% ± 0.027% | -0.009% ± 0.005% | 0 |

So much of all light has turned more than once, and is missing in the picture (all ± 0.9% or better):

| seen from, looking, sun | red | green | blue |
|---|---:|---:|---:|
| the ground, 60° up, sun 60° high | 2% | 8% | 22% |
| the ground, 5° up, sun 50° high | 12% | 22% | 41% |
| the ground, 3° up, sun 0.5° high in front | 4% | 14% | 59% |
| the ground, 8° up, sun 4° down in front | 9% | 13% | 29% |
| 10 km, the horizon, sun 60° high | 12% | 23% | 40% |
| 400 km, straight down, sun 80° high | 5% | 11% | 24% |
| 400 km, through the edge of the air by day | 8% | 15% | 29% |
| 400 km, through the edge of the air at dusk | 5% | 11% | 43% |
| 13 000 km, straight down, sun 45° high | 7% | 14% | 28% |

## Budget

No GPU memory, no textures, no extra pass, no extra bytes: only fragment
shader time.

## Measured

SwiftShader on an 8-core Apple M1 Pro VM, 1280x720 (ranking only, see
globe.md). With the part off a frame takes 4.7 ms. The tables below were made before
the code of parts that are off was cut out of the program ([spirv](spirv.md)); a
frame with the atmosphere as its only part has taken about 30% less since.

Before and after the corrections under "Space": smallest of 16 medians of 60
frames each, builds alternating, on a machine busy with other work. The noise
of the frame time (a typical run is 27% to 40% above the smallest, the worst
2.7 times it) is far larger than the difference. CPU time per frame, summed
over all cores, repeats to 1% to 3% and resolves it:

| tier | frame before | frame after | CPU before | CPU after | |
|------|--------------|-------------|------------|-----------|---|
| 0 | 14.0 ms | 14.4 ms | 96.6 ms | 100.4 ms | +3.9% |
| 1 | 19.5 ms | 20.0 ms | 133.8 ms | 138.4 ms | +3.4% |
| 2 | 28.0 ms | 29.4 ms | 200.6 ms | 207.3 ms | +3.3% |
| 3 | 65.1 ms | 68.1 ms | 486.8 ms | 503.6 ms | +3.4% |

In tiers 2 and 3 nearly all of it is the height factor, evaluated at every
density sample: without it they cost 0.1% to 0.7% more than before (tier 0, 2%
to 3%: the set-up per pixel). What it buys at
tier 3 is the mean error from space by day, 1.04% to 0.80%; one more view step
costs about the same and brings 1.04% to 1.01%. From inside the atmosphere,
and in tiers 0 and 1, it buys nothing that can be told from the tier's own
error. Computing it once per view sample instead of per density sample would
save about 1% and adds up to 0.11 points of error on long north-south sun
paths; not adopted.

**Blocked sun paths are not marched.** Where the planet hides the sun, the path
towards it brings no light, so its depth is not computed. The pictures are the
same, byte for byte (five views, four tiers, SDR and HDR10). CPU time per frame,
smallest of four runs:

| view | tier 2 before | after | tier 3 before | after |
|------|------|------|------|------|
| day side | 281 ms | 284 ms (+1%) | 718 ms | 725 ms (+1%) |
| terminator | 282 ms | 252 ms (-11%) | 716 ms | 600 ms (-16%) |
| night side | 282 ms | 166 ms (-41%) | 715 ms | 269 ms (-62%) |

## Known flaws

- **The haze does not scatter quite as in the cited models.** Both use the
  Cornette-Shanks form of the phase function, also with g = 0.8
  ([Bruneton](https://ebruneton.github.io/precomputed_atmospheric_scattering/atmosphere/functions.glsl.html),
  [Hillaire](https://github.com/sebh/UnrealEngineSkyAtmosphere/blob/master/Resources/RenderSkyCommon.hlsl)),
  the engine Henyey-Greenstein. That is 1.76 / (1 + µ²) of theirs: 12% less
  towards the sun and away from it, 76% more at right angles.
- **A change of tier is a visible step in brightness.** Too few samples make
  the haze too dark or too bright by a few percent (table above); in SDR over
  the day side, going from tier 1 to 2 changes two thirds of the lit channels
  by 2 or more codes, up to 18. The controller changes tiers in motion only,
  but does not hide the step. Matching the tiers' mean brightness, or fading
  between them, is not done yet.
- **This is the baseline, not the destination.** Per-pixel marching costs
  fragment time proportional to resolution. The planned replacement
  (roadmap increment 3) is the Hillaire 2020 scheme: a 256x64 transmittance
  LUT, a 32x32 multi-scattering LUT and a ~200x100 sky-view LUT, which moves
  almost all of this cost off the per-pixel path. It will be adopted only if
  it measures faster on the target GPUs, and this marcher stays as the
  zero-memory tier.
- Single scattering only: no multiple scattering, so twilight and the sky near the horizon are too
  dark, and the Earth's shadow edge is too hard ([how much is
  missing](#light-that-turns-more-than-once)). The accuracy above is against the single-scattering
  model, not against nature.
- **The sky gives the ground no light.** Only what comes straight from the sun does, so white ice
  is brown where the sun is low. So much would be added, as a part of the sun's own light on level
  ground, by light that has turned once, and by all of it over the sea's dark ground and over ice
  (albedo 0.8):

  | sun above the horizon | once: red, green, blue | all, over the sea | all, over ice |
  |---|---|---|---|
  | 90 degrees | 3%, 5%, 11% | 3%, 7%, 19% | 6%, 14%, 36% |
  | 60 | 3%, 6%, 13% | 3%, 8%, 21% | 7%, 15%, 39% |
  | 30 | 5%, 11%, 24% | 6%, 13%, 39% | 9%, 21%, 58% |
  | 23, the most at the South Pole | 6%, 14%, 32% | 7%, 17%, 51% | 11%, 25%, 72% |
  | 10 | 15%, 36%, 111% | 17%, 45%, 175% | 21%, 55%, 214% |
  | 5 | 33%, 94%, 475% | 38%, 118%, 751% | 43%, 132%, 872% |

  At the South Pole blue is 59% of red in the light on the ground. With all that comes from the sky
  it would be 92%.
- **Light has no polarisation**, neither here nor for the walks. A turn polarises light, and that
  decides where it goes at the next one. In air that is 1 deep more than a tenth of the light is
  wrong without it in some directions ([Emde and Mayer](https://arxiv.org/abs/1901.01836)).
  Straight up there is 0.27 of it for blue light, and less for the others.
- **The few steps are the largest error of every tier**, not the model.
  Looking toward the sun from the ground it is the view ray: uniform steps of
  3 km and more meet a haze with a scale height of 1.2 km (tier 3 is up to
  17.6% off; 5.4% with fine view steps, 17.5% with fine sun steps). In
  twilight, and by day from 10 km, it is the sun paths: tier 0 is up to 246%
  off in the twilight sky, 164% with fine view steps, 45% with fine sun steps.
  Better placed samples are the obvious remedy and not tried yet.
- The edge of the planet's shadow falls between view samples. That error
  shrinks only linearly with the number of view steps: toward the sun along
  the limb it is still 0.67% at 1024 steps and 0.33% at 2048.
- The top of the shell is a sphere in unit space: 100 km high at the equator,
  99.66 km at the poles. Above 80 km the radiance is below 2.3e-4 and off by at
  most 5e-6, far below the first code of an 8-bit display.
- Accuracy is measured on SwiftShader only. Real GPUs may evaluate `exp` and
  `pow` less precisely.
- No stars and no clouds yet (roadmap). The sun's disc is a part of its own
  ([sun](sun.md)), which the light that this one lets through dims and reddens.
- No aerial perspective on geometry other than the ellipsoid (there is none
  yet).
