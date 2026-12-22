# Aurora (inside the globe pass)

Northern and southern lights: green curtains on an oval around each magnetic
pole and a red glow above them. The same program draws them from the ground, an
aircraft, low orbit and far away. The part is `Features::AURORA` (not one of
`Features::ALL`); what it needs to know is `Sky { kp, seconds }`: the
geomagnetic activity from 0 (quiet) to 9 (extreme storm), and a time that moves
the curtains.

It is a picture with physical places, heights, colours and brightness. The
shape of the curtains and how they move are invented. It is neither a
simulation nor a forecast.

## Model

| quantity | value | where it comes from |
|----------|-------|---------------------|
| magnetic poles | 80.8° N 72.8° W and the opposite point | dipole of 2025, [Kyoto, IGRF-14](https://wdc.kugi.kyoto-u.ac.jp/poles/polesexp.html) |
| the oval's outer edge at magnetic midnight | 23.5° + 2.04° Kp from the pole: magnetic latitude 66.5° at Kp 0, 48.1° at Kp 9 | [NOAA](https://www.spaceweather.gov/content/tips-viewing-aurora): "approximately 66 degrees" at Kp 0, two less for each step, 48 at Kp 9 |
| outer edge at magnetic noon | (8 + 0.7 Kp)° nearer to the pole | estimate |
| inner edge | 19° from the pole at midnight, 14° at noon | estimate |
| strength around the oval | at noon a quarter of that at midnight | estimate |
| height of the curtains | brightest at 114 km, scale height 14 km, Chapman layer | peak: mean of [Whiter et al. 2023](https://angeo.copernicus.org/articles/41/1/2023/); width: estimate |
| light of the curtains | the green line of oxygen, 557.7 nm, and a fifth as much of the violet band of nitrogen, 427.8 nm | a ratio of 5; a [simulation of 2024](https://doaj.org/article/67332219f1af4fcaa97c0005750a2430) finds 2 to 7 |
| red glow | the red line of oxygen, 630 nm, from 130 to 330 km, brightest at 230 km; (0.02 + 0.015 Kp) of the curtains' light | estimate |
| brightness | 0.5 · 10^(Kp/4) kR straight up, on average; the middle of a curtain has ten times that: 5 kR at Kp 0, 29 at Kp 3, 160 at Kp 6, 930 at Kp 9 | chosen to span the four classes of brightness, [1 to 1000 kR](https://www.sws.bom.gov.au/Educational/1/1/8) |
| curtains | 2.2° (244 km) apart, 44 km thick, folded at four scales, with rays 38 and 8 km apart | invented |

One kilorayleigh is 1e9 photons per second from a column of one square
centimetre. Its radiance goes through the CIE 1931 colour matching functions to
linear BT.709, on the engine's scale (1 = a white surface in full sun of
133 300 lx). The test works the same numbers out from the table. The table's
values were written down from memory; nothing here compares them with the CIE's.

Spectral lines lie outside BT.709, so the red glow has negative green and blue.
The linear output keeps them and HDR10 converts them to BT.2020 first. SDR clips
them at zero before the tone curve, which would turn a negative into light.

Every frequency around the pole and in time is a whole number. So the pattern
closes around the pole, and it repeats after 1024 s without a jump.

## How it is drawn

The view ray passes the layer from 80 to 330 km in at most two stretches. For
each:

1. **Skip.** If the oval cannot be anywhere on the stretch, nothing is computed.
   Seen from the Earth's centre, the distance to the pole changes at most as fast
   as the direction does; that bounds it on the whole way.
2. **Samples**, closer together near the stretch's lowest point, where the light
   is. Each gives the place among the curtains (a number that grows by one from
   curtain to curtain), the angle around the pole, and the height.
3. **Between two samples the light is integrated, not sampled**: across the
   curtains and over height it is the difference of two antiderivatives. A
   curtain thinner than a step is neither missed nor counted twice. The height is
   that of a straight way over a round Earth.
4. **Every pixel shifts its samples** by up to half a step, neighbours by
   different amounts. What few samples get wrong becomes fine grain, not stripes.
5. **Far away** the pixel's own size widens curtains, rays and layers and keeps
   their light, so nothing flickers and the oval stays as bright as it is.

From the ground the light passes the air: it is multiplied by what the
atmosphere lets through along the whole ray. Seen from space it is not.

## Quality tiers

Samples per stretch, and the error against 512 samples: root mean square over
everything that is not black, in steps of an 8-bit display, 6 pictures of
480 x 300 per place. "4 x 4" is the error of the mean of 16 pixels, about what
an eye sees that does not make out single pixels.

| | tier 0 | tier 1 | tier 2 | tier 3 |
|---|---|---|---|---|
| samples | 4 | 7 | 12 | 24 |
| ground, pixel / 4 x 4 | 21.6 / 13.3 | 14.3 / 9.9 | 9.8 / 7.2 | 4.4 / 3.2 |
| aircraft | 33.5 / 25.5 | 24.1 / 18.8 | 15.8 / 12.3 | 8.7 / 6.6 |
| limb from low orbit | 33.6 / 23.4 | 27.7 / 21.9 | 20.3 / 16.1 | 13.1 / 10.8 |
| low orbit | 25.2 / 16.8 | 17.7 / 11.4 | 12.3 / 7.6 | 7.2 / 4.1 |
| high orbit | 12.4 / 5.6 | 6.7 / 3.1 | 3.4 / 1.6 | 1.3 / 0.5 |
| far away | 7.8 / 2.0 | 3.6 / 0.8 | 1.5 / 0.3 | 0.5 / 0.1 |
| share of the light, all places | 0.93 to 1.03 | 0.98 to 1.03 | 0.98 to 1.01 | 0.99 to 1.00 |

`e2e_every_tier_of_the_aurora_is_as_exact_as_documented` holds these numbers,
with 10% to spare, and prints them with `--nocapture`.

## Budget

- No pass, no draw, no texture, no memory of its own, no byte more per frame: Kp
  and time share the one float of the 80-byte block that was unused
  (`pack_sky`), Kp in tenths and the time in 1/128 s.
- Two more specialization constants: on or off, and the number of samples. Off,
  neither the packet nor the program knows of the sky, and the packet of a still
  picture does not change.
- Instructions that can run, per `e2e_the_gpu_program_stays_within_its_budget`:
  535 alone, 777 with everything else on (284 without it).
- Up to 3 µs per frame on the CPU, to find out whether it would show (below).

## When it is drawn

Only when it would show. The frame builder (`atlas_engine::build_frame_under`)
asks `atlas_globe::look::aurora_in_sight` and leaves the part out otherwise, as if
it were off: the packet is the same, byte for byte. Without that a frame with the
oval out of view took 134 ms of CPU time on SwiftShader instead of 60.

- **Out of view** (`oval_in_view`). Balls with a radius of 320 km cover all places
  where the light of the two ovals can be, at any time of the day. If none of them
  touches the picture above the horizon, there is no aurora in it: "no" is certain.
  "Yes" is also said where an oval only comes within some 300 km of the picture. It
  takes 0.1 µs where an oval is in view and up to 3 µs where none is.
  `e2e_no_aurora_is_overlooked_from_anywhere` holds it against what the GPU draws
  in 1800 views from the ground to the Moon: 747 show an aurora, 1015 are
  suspected to. A longer run overlooked none in 90 000 views.
- **Too faint** (`aurora_shows`). What counts is the brightest point there can be:
  240 times an average stretch of the oval seen from below. It gets so bright where
  a line of sight follows a curtain along the edge of the Earth; a search through
  24 000 views, and from the best of them uphill, found 222. An SDR picture leaves
  the aurora out if that point stays below half of the first step above black. An
  HDR10 picture does so below 0.004 cd/m²: curtains overhead are then as dark as
  what the best displays show as black, 0.0005 cd/m²
  ([VESA DisplayHDR True Black](https://displayhdr.org/performance-criteria-cts1-1/)).
  So by day it costs nothing, but for storms in HDR10 (Kp 5.8 and more).

A window asks the same question, and sleeps when there is nothing that moves:

- **Exposure.** It follows the light as eyes do, up to 1 000 000 in the dark
  ([window](window.md#exposure)).
- **How often.** Over a camera at rest, 15 times a second. Between two such
  pictures 99.9% of the values change by at most 2 of 255 steps at Kp 3. In a storm
  more do so: 0.8% of them at Kp 6, 1.7% at Kp 9.

## Measured

CPU time per frame in ms on SwiftShader, summed over all cores, 960 x 600,
without the atmosphere, smallest of four runs. It ranks the tiers; it says
nothing about a GPU. (Measured before the code of parts that are off was cut out of
the program, [spirv](spirv.md): "off" has come down to 16 since, and the rest by
about 20.)

| | off | tier 0 | tier 1 | tier 2 | tier 3 |
|---|---:|---:|---:|---:|---:|
| ground | 61 | 213 | 272 | 371 | 608 |
| aircraft | 61 | 206 | 260 | 349 | 562 |
| low orbit | 60 | 161 | 203 | 271 | 436 |
| high orbit | 60 | 153 | 189 | 247 | 386 |
| far away | 62 | 108 | 120 | 138 | 184 |

**The shift, the two sets of rays and the round Earth** came last (steps 3 and 4
above). Before them the tiers had 6, 9, 14 and 24 samples. Error over 4 x 4
pixels before and after, and the cost:

| | tier 0 | tier 1 | tier 2 | tier 3 |
|---|---|---|---|---|
| samples | 6, now 4 | 9, now 7 | 14, now 12 | 24 |
| ground | 16.6, now 13.3 | 12.3, now 9.9 | 8.2, now 7.2 | 4.9, now 3.2 |
| aircraft | 26.6, now 25.5 | 20.0, now 18.8 | 14.6, now 12.3 | 9.0, now 6.6 |
| limb from low orbit | 27.2, now 23.4 | 24.5, now 21.9 | 17.8, now 16.1 | 13.0, now 10.8 |
| low orbit | 14.9, now 16.8 | 11.3, now 11.4 | 7.9, now 7.6 | 5.0, now 4.1 |
| high orbit | 3.8, now 5.6 | 2.2, now 3.1 | 1.2, now 1.6 | 0.6, now 0.5 |
| CPU time | 2% to 9% less | 0% to 5% less | the same | 9% to 13% more |

With the same number of samples the error of a single pixel is about what it was
(from 14% less to 14% more). What changed is that it cancels between neighbours:
over 4 x 4 pixels it is 10% to 36% less, from the ground to low orbit. Before, it
lined up into saw teeth along the curtains, which were the first thing one saw at
tiers 0 and 1.

## Tried and rejected

The first four, and leaving the loop early, on earlier versions of the part.

| idea | result |
|------|--------|
| the light at the samples instead of its mean between them (first version) | needs about three times the samples for the same error |
| samples spread evenly | 30% to 60% more error |
| one more sample where a step crosses a curtain | 10% less error, costs more than more samples |
| fading out folds that a step cannot resolve | 3% to 40% more error |
| blurring the curtain by them instead | up to 14% less error per pixel, up to 40% more over 4 x 4 pixels |
| the same, only for folds clearly shorter than a step | up to 14% less per pixel, from 9% less to 5% more over 4 x 4, and more work in every step |
| a 4 x 4 ordered pattern for the shift | the same errors as the noise |
| a sample exactly at the lowest point | nothing, once the height follows the Earth's curve |
| leaving the loop as soon as no light can follow | no gain on SwiftShader |

## Known flaws

- **Not a forecast.** The oval is a statistical one and Kp is what the program is
  told: there is no live source yet (it will come through `atlas_gate`).
- **It lights nothing.** Snow, sea, haze and clouds stay dark under the brightest
  storm.
- **It is sometimes computed for nothing**: when an oval is just outside the
  picture, and in HDR10 by day during a storm, when nobody sees such faint light
  next to a bright picture.
- **It is always in colour.** People see faint auroras in grey; the exposure here
  is that of a camera.
- **Grain at the lowest tiers**, most of all at the limb seen from low orbit,
  where a sight line runs through the layer for up to 3600 km and a step is
  longer than the folds. A change of tier shows there, by up to 5% in brightness.
- The exposure is estimated from where the sun stands, not measured in the
  picture ([window](window.md#known-flaws)). Something bright that all 160 rays
  miss is not noticed.
- The first aurora of a flight compiles its program on the render thread: a
  hitch.
- The two spheres that bound the layer are spheres in unit space: 80 and 330 km
  at the equator, 0.27 and 1.1 km less at the poles. The height within the layer is
  geodetic.
- The atmosphere dims the aurora by the transmittance of the whole ray, also for a
  camera between 80 and 100 km up, which is inside both. The air there is too
  thin to matter.
- Accuracy and cost are known for SwiftShader only. HDR output has been compared
  with numbers, never seen on a display.
