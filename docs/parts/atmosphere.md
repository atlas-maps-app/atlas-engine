# Atmosphere (inside the globe pass)

Single scattering, ray-marched in the globe's fragment shader: Rayleigh, Mie
(Henyey-Greenstein, g = 0.8) and ozone absorption with the Bruneton/Hillaire
Earth parameters, in a 100 km shell. Planet shadow is exact (hard). Sun
optical depth is marched per view sample with quadratically spaced samples.

Quality tiers (`ATMOSPHERE_TIERS`) set the sample counts through
specialization constants; with the part off the code is not in the program.

| tier | view x sun samples | density evaluations / pixel |
|------|--------------------|-----------------------------|
| 0 | 6 x 2 | 18 |
| 1 | 10 x 3 | 40 |
| 2 | 16 x 4 | 80 |
| 3 | 32 x 8 | 288 |

## Budget

No GPU memory, no textures, no extra pass, no extra bytes: only fragment
shader time.

## Measured

SwiftShader on an 8-core Apple M1 Pro VM, 1280x720, median of 9 frames
(ranking only, see globe.md):

| configuration | frame |
|---------------|-------|
| off | 7.0 ms |
| tier 0 | 13.7 ms |
| tier 1 | 19.0 ms |
| tier 2 | 28.6 ms |
| tier 3 | 65.5 ms |

Tier convergence (mean absolute difference to tier 3, relative to the mean
level) is asserted by `e2e_atmosphere_tiers_converge`.

## Known flaws

- **This is the baseline, not the destination.** Per-pixel marching costs
  fragment time proportional to resolution. The planned replacement
  (roadmap increment 3) is the Hillaire 2020 scheme: a 256x64 transmittance
  LUT, a 32x32 multi-scattering LUT and a ~200x100 sky-view LUT, which moves
  almost all of this cost off the per-pixel path. It will be adopted only if
  it measures faster on the target GPUs, and this marcher stays as the
  zero-memory tier.
- Single scattering only: no multiple scattering, so twilight and the sky
  near the horizon are too dark, and the Earth's shadow edge is too hard.
- Uniform view sampling: from inside the atmosphere looking at the horizon,
  low tiers under-sample the dense air near the camera (Mie especially).
- The shell is ellipsoidal in real space (spherical in unit space): its
  thickness varies by 0.34% with latitude. Scale heights inherit the same
  distortion.
- No sun disc, no stars, no clouds, no aurora yet (roadmap).
- No aerial perspective on geometry other than the ellipsoid (there is none
  yet).
