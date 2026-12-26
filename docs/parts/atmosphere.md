# Atmosphere (inside the globe pass)

Single scattering: Rayleigh, Mie (Henyey-Greenstein) and ozone absorption in a
100 km shell around the WGS84 ellipsoid. A pixel of the globe reads its air from
[a small table](#the-table) that is filled before the picture is drawn. With the table off it
goes through the air itself, in [6 to 40 steps](#quality-tiers): "the march". How deep the air is
from a sample to the sun, a formula says in both ([below](#the-way-to-the-sun)).
The planet's shadow is hard. Whether a sample lies in it is decided by exact
ray/ellipsoid intersection (in `f64` the same formula agrees with ECEF at all of
200 000 random points). The table cuts every ray where the shadow begins and
where it ends. In the march the edge falls between two samples and is not
resolved.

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

Rays go through the air in unit space (ECEF scaled so the ellipsoid is the unit
sphere, see globe.md). Angles and lengths do not survive that scaling, so:

- the sun's direction is mapped into unit space for the sun paths and the
  planet's shadow: `normalize(l * (1, 1, a/b))`. The ECEF direction used
  unchanged is up to 0.096° off, 10.7 km on the ground;
- the scattering angle is taken between the real (ECEF) directions;
- each ray has its own factor from unit-space length to metres, between b
  and a;
- height = `(|p| - 1) * a * (1 - e²/2 * z²)`. `|p| - 1` alone is up to 0.34%
  too large (336 m at 100 km above a pole); the factor leaves 1e-4 (10 m). On the
  way to the sun it is that of the place where the way begins.

The ground's Lambert term uses the true normal and the true sun direction.

## The way to the sun

Every sample along the view ray has to know how deep the air is from there to
the sun. The tiers went there in 2, 3, 4 and 8 steps, from each of their
samples. That was most of their work, and in twilight and from 10 km most of
their error. Now a formula says it, for the whole way in one
(`depth_to_space` in `shaders/globe.frag`):

- Along a straight line the square of the distance from the Earth's centre is a
  parabola, and a height is about half of what that square is above 1. So
  whatever gets thinner as exp(-height / H) is a bell curve along the line. The
  rest of such a curve from a place on, over its value there, is the ratio of
  Mills, here as a fraction that is within 7.4e-5 of it.
- Where the sun is below the horizontal the way goes down before it goes up:
  the whole curve but for the rest on the other side. How high its lowest place
  is has to be known better: c / 2 - 0.1234 c², for c = |p|² - 1, times the factor
  above.
- Heights grow along the line by a little less than half of the square of a
  distance: by the share c / 2, and by what the factor takes away. So the curves
  are wider, by half of that.
- Ozone gets denser and thinner in straight lines over the height. That is a sum
  of three parabolas along the line, each from the place on to where the line
  leaves a ball.

Held against 128 steps in its place it is 0.10% off on average and 0.65% at
most, over 5,612 pixels in 22 scenes
(`e2e_atmosphere_formula_to_the_sun_is_as_good_as_many_steps`). In `f64`, 3264
rays at random, from the ground, 10, 20 and 400 km up, with the sun between 8°
below the horizontal and 12° above it, are off by 0.8% at most. The steps are
still in the program, for more than one of them: with 1024 x 128 samples it has
to come to the truth (see "Accuracy"), and that is how the formula is held
against them.

Its first form took the Earth for a ball on that way, and only the whole curve
was wider than a bell. An independent review found what came of that: up to 3.2%
too much blue 10 km above 80° north with the sun 2° down, and an edge in the sky where
light comes in level, straight up at a right angle to the sun: a step of 0.2% at the equator
and of up to 1.9% near a pole. Now it is 0.06% at most
(`e2e_atmosphere_has_no_edge_where_light_is_level`).

The program keeps fewer numbers at a time, too: 43 where most of them are alive
instead of 53, and 39 without the Moon instead of 49 (see
[phones](../PHONES.md#how-many-numbers-a-program-keeps)). For the formula needs
fewer than the steps did, and the air comes before the ground now, so that nothing
of the ground has to be kept on the way through it.

## The table

What the air sends to the viewer along a ray, and what it lets through, depends on where the viewer is, where
the sun is, and the ray. The first two are the same for a whole picture. So a small program fills a table
before the picture is drawn, one ray for each texel (`shaders/air_table.frag`), and a pixel reads between
the four texels around its own ray (`shaders/globe.frag`). It is a switch of its own, `Features::AIR_TABLE`: without it, or
without air, nothing of it is there, and with air every pixel marches.

- **What is in it:** three images of 64 x 96 texels, four half floats each. The first has the light out of the
  air itself, the second that out of the haze, both without how much of it is thrown to the viewer's side: a
  pixel works that out for itself, for around the sun it changes from one to the next. The third has what comes
  through. (The fourth number of each texel is free.) Light is held times 524288: as it is, half floats
  would have few bits left for that of dusk. And it is the root of it that is held, and the pixel squares what it reads:
  where the shadow of the Earth ends on a dark sky light falls by powers of ten from one texel to the next, and the square of a line
  between two roots is nearer to that than a line. By day that would do harm, for through thin air a ray to the ground brings as
  much light as its way is long. So the root is that of light over this length, and the pixel, which knows it, puts it back.
- **Which ray is where:** 32 rows are for rays that end on the ground, and 64 for those that leave the air. So
  nothing is ever mixed across the horizon, and in both parts the rows are finest next to it. Columns say how high the sun
  stands over the place that the ray hits, or over the horizon in its direction. They reach from the lowest that is in
  sight to the highest, and are finest where the sun has just set. Two rays on either side of the sun share a texel.
  Where a ray lies in the table follows from 12 numbers, the same for a whole picture. The corners' programs work them out, that
  of the picture and that of the table by the same lines (`shaders/air.glsl`), and hand them on as they are: no buffer,
  nothing to upload.
- **How it is filled:** 8 samples in each of four pieces of a ray, before the planet's shadow and after it, each cut
  at its lowest place. In each they lie evenly in the logarithm of the way from there, by Gauss and Legendre.
- **When:** only if it would be another one, because the viewer is somewhere else or the sun is. Not when somebody looks
  around, zooms, or gets used to the dark. For the table the sun's direction is rounded to 1/16384, 0.0035 degrees, and it is
  the rounded one that counts for where a ray lies in it, too. So while a picture follows the real time it is filled about once
  a second. When it is filled anew light leaps by what it has changed meanwhile: by less than a step of a display in seven of the
  eight views that a test looks at, and by 1.9 through a lens of 2 degrees, where the shadow of the Earth ends
  (`e2e_when_a_table_is_filled_anew_light_leaps_by_what_it_has_changed`).
  There is one table, however many pictures are on their way. Each finds it as the one before has left it, or waits until that has
  read it and fills it again.
- **By moonlight** there is a second one, for the light of the Moon in the same air, from the first picture on in which anybody
  sees that light (`docs/parts/moon.md`). It has the same rows, so a pixel reads two more texels and adds what it finds there.
  Without moonlight nobody makes it, fills it or reads it.
- **If the GPU cannot make one**, for want of memory or because its driver refuses anything that it takes, that is not the end, as it is with
  other errors: the engine says that it was the table (`Engine::lacks_table`), and the program draws the same picture without. Every
  pixel goes through the air itself then. The program asks for a table anew when the picture has another size or another surface (so
  whenever a phone is turned, or somebody comes back to the program), and after the key that switches the air.

**What a tier says then:** how many samples northern lights get where they do not come [out of an
image](aurora.md#out-of-an-image), which is far away, and nothing else. All four are the same program and the
same picture of the air. So nobody sees any more that the tier changes ([below](#known-flaws)), and when the picture comes
to rest it does not have to get better, and is [not drawn again](window.md). The [controller](frame.md#adaptive-quality-controller) goes on choosing. Where no northern
lights are in sight that costs nothing, and saves nothing: what it could choose then is how many pixels there are
([pace](pace.md#what-a-tier-still-says)).

## Quality tiers

Without the table, `ATMOSPHERE_TIERS` sets the sample counts through specialization constants;
with the part off no path in the shipped SPIR-V leads to its code
(`e2e_disabled_parts_are_unreachable_in_the_gpu_program`). One sample towards the
sun stands for the formula. A pixel that shows sky looks at the air
`view * (1 + sun)` times; one that shows ground once more, for the sunlight on the
ground.

| tier | view x sun samples | looks at the air, sky pixel | ground pixel |
|------|--------------------|-----|-----|
| 0 | 6 x 1 | 12 | 13 |
| 1 | 10 x 1 | 20 | 21 |
| 2 | 16 x 1 | 32 | 33 |
| 3 | 40 x 1 | 80 | 81 |

Tier 3 took 32 steps along the ray as long as it went to the sun in steps, too. Those 8 made the air
a little too bright, and too few along the ray make it a little too dark. In five places it was only the
two together that kept the error within what the tests allow. So a part of what the formula saves goes
into 40 steps. No number between does: where between two steps the planet's shadow begins is chance, and
with each of 34 to 39 one place or another is over its limit.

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
0.14% (mean 0.025%) over 5,612 pixels in 22 scenes, from 2 m to 4 radii, equator
to poles, day to night. Storing a half float accounts for 0.05% of that. What
each correction above is worth there, as the largest error without it:

| without | converged shader |
|---------|------------------|
| all four (the first shader) | 30.5% (twilight, sun 2° down) |
| sun direction mapped | 30.2% |
| height factor | 3.5% (limb at 78 km) |
| real scattering angle | 0.64% (0.30% if both directions are taken in unit space) |
| length factor per ray | 0.40% |

**The table and the tiers.** Largest and mean error in percent:

| seen from, sun | table | tier 0 | tier 1 | tier 2 | tier 3 |
|----------------|-------|--------|--------|--------|--------|
| space, sun 10° up or more | 1.2 / 0.15 | 16.8 / 9.6 | 10.1 / 4.5 | 5.8 / 2.1 | 1.2 / 0.4 |
| space, sun lower (terminator, twilight) | 4.2 / 0.7 | 47 / 12 | 29 / 6.3 | 14.0 / 2.6 | 2.5 / 0.5 |
| 10 km, day | 0.4 / 0.2 | 28.8 / 3.2 | 10.7 / 1.2 | 4.2 / 0.5 | 0.7 / 0.2 |
| 10 km, 80° north, sun 2° down | 4.8 / 0.4 | 93 / 11 | 50 / 5.0 | 21.5 / 2.0 | 5.4 / 0.5 |
| 2 m, more than 30° from the sun | 0.6 / 0.1 | 59 / 16 | 20.0 / 7.5 | 12.3 / 3.9 | 3.0 / 0.9 |
| 2 m, within 30° of the sun | 0.6 / 0.2 | 78 / 32 | 66 / 22 | 46 / 13.7 | 11.9 / 3.2 |
| 2 m, sun below the horizon | 3.3 / 1.8 | 45 / 22 | 13.7 / 7.5 | 5.4 / 3.3 | 2.0 / 0.8 |

Light below 1e-4 is not judged in these rows: at their exposure, that of a day, a display shows nothing there. In the last row this leaves out 51
of 432 pixels, but both of its views look towards the sun, 2 and 6 degrees below the horizon. Most of dusk is darker: with the
sun 8 degrees down 1,802 of 5,376 pixels of sky are above it in that direction, 2 to the side, and none away from the sun.

The table has the same rows and columns for every view. So it is also held against the reference from 13 heights between 2 m
and 4,500 radii, with the sun from 85 degrees high to 12 down (80 down for a viewer in space), to all sides, through lenses
from 0.01 to 90 degrees, and each time for eyes that are used to the view: what is too dark to be judged there is too dark to be seen. At 2,744 pixels of
236 such pictures it is off by 1.0% on average, 99 of 100 are within 4.3%, and none is more than 2.1 steps of an ordinary display off, which has 255.
For tier 0 that is 16%, 98% and 103 steps, for tier 3 0.8%, 6.6% and 6.5 (`e2e_atmosphere_out_of_a_table_holds_everywhere`). (In percent the
farthest is off by 556, and by 60 in tier 3. It looks through the air over a place where the sun is 17 degrees below the horizon, and what it
should show is a tenth of a step.)

What of that one sees is how many steps of an ordinary display lie between a pixel and a thousand steps along its own ray, for
eyes that are used to the view. 24 views of each kind, which nobody chose, say this: on average, at 99 of 100 pixels, at most, and in how many
of the 24 a pixel is more than 2.5 off (`e2e_air_out_of_a_table_in_views_that_nobody_chose`):

| from, sun, looking, lens | table | 6 steps, as tier 0 | 40 steps, as tier 3 |
|---|---:|---:|---:|
| 2 m to 400 km, 5 to 80° high, anywhere, 3 to 70° | 0.09, 0.4, 0.9, 0 | 10.3, 70, 87, 22 | 0.37, 2.6, 3.1, 6 |
| 2 m to 20 km, up to 18° down, anywhere, 5 to 70° | 0.15, 1.4, 1.9, 0 | 3.9, 45, 108, 15 | 0.13, 1.3, 2.7, 1 |
| 2 m to 12 km, up to 6° down, away from it, 10 to 60° | 0.18, 0.8, 1.6, 0 | 4.5, 16, 22, 23 | 0.25, 1.3, 3.7, 1 |
| 2 m to 3 km, 1° high to 4 down, away from it, 1 to 15° | 0.11, 1.2, 9.3, 3 | 3.1, 20, 33, 19 | 0.18, 1.6, 3.5, 2 |
| 110 to 600 km, 3° high to 8 down, away from it, 3 to 45° | 0.28, 5.6, 12.2, 7 | 6.0, 174, 227, 15 | 0.23, 5.0, 27, 4 |
| 200 to 2,000 km, up to 40° down, anywhere, 0.5 to 10° | 0.11, 2.7, 6.3, 1 | 2.8, 43, 103, 8 | 0.05, 1.1, 2.0, 0 |

And where the shadow of the Earth ends on a dark sky, away from the sun, the table is at its worst. An independent review found these five: at most,
and on average (`e2e_a_table_is_weakest_where_the_shadow_of_the_earth_ends`):

| from, sun, lens | table | 6 steps | 40 steps |
|---|---:|---:|---:|
| 149 km, 6.7° down, 4.5° | 5.7, 2.1 | 149, 52 | 26, 8.0 |
| 226 km, 5.4° down, 25° | 6.3, 0.7 | 67, 6.8 | 4.5, 0.1 |
| 242 km, 0.5° down, 3.2° | 1.4, 0.9 | 71, 31 | 4.4, 0.6 |
| 400 km, 2° down, 45° | 1.3, 0.2 | 23, 2.8 | 0.9, 0.1 |
| 859 m, 1.2° down, 2° | 16, 1.3 | 30, 1.2 | 5.1, 0.2 |

So by day the table is nearer to the truth than 40 steps, and at dusk about as near. From orbit, and in four of these five views, 40 steps are
nearer on average, and 6 steps are nearer than the table in the last one only.

In views that somebody chose the table is within 0.4 steps by day and 1.9 at dusk, the horizon included. Only from orbit, where a pixel
at the horizon is up to 40 km high and one ray through its middle says little, a few are further off: there all the light within such a pixel is
the same within 0.3 steps, but for two that show the rising sun ([below](#known-flaws);
`e2e_air_out_of_a_table_is_what_a_ray_goes_through`).

When the way to the sun was gone in steps, too, tier 0 was off by 12, 29, 17, 24, 44 and
70% on average in the six rows but that of the dusk, and tier 3 by 0.8, 1.6, 0.7, 1.6, 5.7 and 2.7%.

Nadir radiance over the day side, seen from orbit, is off by at most 9.6%,
3.9%, 1.6% and 0.3% in tiers 0 to 3; at slant angles tier 3 stays within
0.3%, and at the limb right around the sun within 0.9%. Sunlight on the
ground is off by 0.1% with the sun overhead, 0.2% at 30°, 0.4% at 10° and 0.7% at
5°, in every tier.

The sky inside the planet's shadow is exactly black in every tier. (With a Moon it has
[its light](moon.md#moonlight), by the same model.)

**From far away** the air at the globe's edge is as exact as from near by: tier 3 is within
0.7% from 3, 60 and 157 radii, and within 0.3% from 600, where a pixel is 13 km high. With as many
samples as one likes it is 0.1% from everywhere. That is because rays start out beside the Earth
([globe](globe.md)). When they came from the viewer it was 4.6% from 600 radii, and with ways along
them counted from there, too, 29% from the Moon's distance and 89% from 157 radii.

## Light that turns more than once

The engine does not have it yet. What will judge it is there: random walks
(`tests/e2e/src/walks.rs`) that go backwards from the eye through the reference's air, in `f64`,
and ask at every turn what comes there from the sun. No table, no integral and no formula stands in
for the way through the air. Every answer comes with its error, one standard deviation. The Earth
is a ball for them, as large as at the equator.

They were held against what is known without them (`tests/e2e/tests/walks.rs`: 19 million walks, 14
s of one core; 25 times as many with `ATLAS_WALKS=25`). The same digits come out on a Mac and on
Linux, on ARM and on Intel:

| | walks | 25 times as many | known |
|---|---:|---:|---:|
| light back from a deep layer that scatters to all sides alike, for three pairs of slants, albedo 0.9, 0.9 and 0.99 ([Chandrasekhar's H](https://arxiv.org/abs/1611.10197), table 3) | 0.12269 ± 0.00022 | 0.12256 ± 0.00004 | 0.12257 |
| | 0.05049 ± 0.00013 | 0.05051 ± 0.00003 | 0.05050 |
| | 0.14542 ± 0.00028 | 0.14564 ± 0.00006 | 0.14561 |
| a layer of haze (g = 0.75, albedo 0.9, 2 deep) straight below the sun: sent back, and scattered through ([van de Hulst](https://omlc.org/software/mc/mcml/MCman.pdf), table 6.1) | 0.0976 ± 0.0004 | 0.09742 ± 0.00007 | 0.09739 |
| | 0.5255 ± 0.0013 | 0.5252 ± 0.0003 | 0.5256 |
| light that has turned twice in a layer of air and haze (0.4 and 0.6 deep), for three pairs of slants, against an integral over both turns | 0.01155 ± 0.00004 | 0.01157 ± 0.00001 | 0.01156 |
| | 0.01154 ± 0.00004 | 0.01152 ± 0.00001 | 0.01153 |
| | 0.02016 ± 0.00004 | 0.02011 ± 0.00001 | 0.02011 |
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

| | with the table | by moonlight | without it |
|---|---|---|---|
| memory of the GPU | 147,456 bytes, three images of 64 x 96 | as much again | none, if there never was one (below) |
| a pixel reads | 3 texels | 5 | none |
| a picture with the viewer or the light somewhere else | one pass of one triangle, 6,144 pixels, and 32 bytes that say from what | two | nothing |
| any other picture | with stars: where in the table each of their corners is, some 18,000 times | the same | nothing |
| the first picture | one program more is made | and a second table | nothing |
| numbers that the globe's program keeps at a time ([why that counts](../PHONES.md#how-many-numbers-a-program-keeps)) | 31 | 32 | 39, and 43 with a Moon |

Nothing is uploaded and nothing allocated, whatever changes (`e2e_a_table_costs_what_it_says`). Who has the table switched
off from the start has nothing of it. Once it has been on, its images, the pass that fills them and its programs stay until the
engine ends, 147,456 bytes, and twice that after moonlight.

In the march the program keeps 39 numbers at a time with the air as the only part, and 43 with
everything that shows by day ([why that counts](../PHONES.md#how-many-numbers-a-program-keeps)).
For that the sun's direction in unit space is worked out again at every step, and the
light on the ground after the last one.

## Measured

SwiftShader on an 8-core Apple M1 Pro VM, 1280x720 (ranking only, see
globe.md): processor time for a picture, summed over all cores, the smallest of twelve runs in turns, in ms.
First with the formula, then as it was when the way to the sun was gone in 2, 3, 4 and 8 steps, and the way
through the air in 32 at tier 3.

| | without air | tier 0 | tier 1 | tier 2 | tier 3 |
|---|---:|---:|---:|---:|---:|
| the globe by day | 25 | 90, was 109 | 115, was 161 | 151, was 260 | 295, was 672 |
| the globe at its terminator | 26 | 92, was 100 | 115, was 143 | 152, was 216 | 295, was 507 |
| the globe at night | 24 | 90, was 86 | 115, was 111 | 152, was 148 | 292, was 249 |
| from 400 km, to the horizon, by day | 24 | 90, was 105 | 112, was 157 | 147, was 248 | 284, was 643 |
| from 10 km, to the horizon, by day | 26 | 123, was 159 | 169, was 261 | 238, was 443 | 509, was 1,224 |
| from 2 m, over the horizon, by day | 25 | 124, was 156 | 169, was 261 | 237, was 439 | 509, was 1,217 |

**A formula is not dearer than two steps, and much cheaper than eight.** What a pixel computes, all
sides of all branches, with ground, air and dithering and nothing else: 1,403, 2,099, 3,143 and 7,319
numbers in tiers 0 to 3, and 1,577, 2,849, 5,043 and 15,411 with steps. By Mesa's compilers for phones
([phones](../PHONES.md#what-compilers-say)) tier 0 takes as long as before on two Mali GPUs, 2% more or
less, tier 1 takes 9 to 12% less, and the saving grows from there. So on a phone that has to stay at tier 0 a picture
does not come sooner for it: it is nearer to the truth.

**A night is a little slower than it was**: by 5% at tier 0 and 17% at tier 3, for its 8 steps more. Where
the planet hides the sun nobody went there in steps either, so nothing is saved, and to know that it is
hidden takes a pixel a little more now. A night was a third of a day at tier 3. Now a day is as cheap.

**The table.** A pixel computes 226 numbers and reads 3 texels for its air, where the march computes 1,231 to 7,147. Filling the table
takes 2,200 numbers a texel on average, 13.5 million for all of it. So by what is computed it pays from 13,500 pixels on against tier 0, and from 2,000
against tier 3: every picture larger than a stamp. By Mesa's compilers a pixel by day, without the Moon,
takes 27 cycles of a Mali-G52 and 7.7 of a G610. The march with its steps written out takes 49 and 15 in tier 0, and 69 and 22 in
tier 1, and that without points of light, and light and shadow on the ground ([phones](../PHONES.md#what-compilers-say)). While somebody moves at 60 pictures a second 8.8 MB a second
are written to the table; the picture itself is 620 at 1080 x 2400.

And in processor time here, as above, in ms:

| | without air | tier 0 | tier 3 | out of the table | and the table filled for it |
|---|---:|---:|---:|---:|---:|
| the globe by day | 23 | 90 | 295 | 56 | 59 |
| the globe at its terminator | 23 | 88 | 295 | 55 | 58 |
| the globe at night | 25 | 89 | 294 | 54 | 57 |
| from 400 km, to the horizon, by day | 25 | 88 | 284 | 55 | 58 |
| from 10 km, to the horizon, by day | 23 | 122 | 506 | 71 | 73 |
| from 2 m, over the horizon, by day | 25 | 124 | 509 | 68 | 73 |

So the air takes half as long as in the cheapest tier, and a tenth of what it takes in the best one. To fill the table takes 3 ms.

*What only a phone could tell:* the price of a pass. Its few pixels are cheap, but a phone's GPU has work with every pass, whatever its size, and no maker
says how much. One has told since (a PowerVR DXT-48-1536, [phones](../PHONES.md#what-the-second-phone-said-the-next-day)). Where the ground or the sky fills
the picture, that takes half as long with the table as at tier 0. With all of the globe in sight, most of it space, it takes as long as at tier 0 or 1. Other
makers' GPUs have not been asked: `atlas --measure`, once with the table and once with `--no-air-table`.

## Ways not taken

- **A table for the way to the sun**, over the height and the sun's angle, made once: 64 x 64 texels are
  off by 0.04% on average and 2.6% at most in what comes through, and the formula by 0.01% and 0.06%
  (12,000 places up to 80 km, the sun from overhead to grazing, on a ball). The Earth is none, and a table
  would have to be told, too: there the formula is off by 0.01% of the sun's light on average and 0.52% at
  most. A table saves a pixel more, 38% of what tier 0 computes, and asks for an image and for 7 to 33 reads.
- **Better placed samples along the ray.** Cut where the planet's shadow begins and ends, and at the ray's
  lowest place, with samples by Gauss and Legendre that lie evenly in the logarithm of the way from there: 5
  of them in each piece are 1.4% off on average over 21 scenes and 15% at most, 8 of them 0.44% and 3.9%,
  where tier 3 is up to 11.9% off. But a pixel has to keep 70 numbers at a time for that, more than a phone's
  GPU has room for (it would write them to memory, and that is slow), the program is 3 KB larger, and it takes
  as long as tier 2 does (5 samples), or nearly as long as tier 3 (8). What does not do for a pixel does for
  [the table](#the-table): it is filled in just this way, for 6,144 rays.
- **The rows and columns that Hillaire's table of 2020 has**, by the angles of a ray. Near the ground they are as good. At the edge of the Earth seen from space light is up to
  22% off from 100 to 2,000 km, and up to 200 times what it should be from 60 radii on.
- **A table for each picture that is on its way**, so that none has to wait for the one before: twice the memory, and filled twice for a viewer who stands still.
- **The table's numbers in a buffer**, made in `f64` by the CPU: 144 bytes for every picture on its way and a set that leads there. The corners' programs work them out
  as well: the errors are the same.
- **The volume that such tables come with**, for the air in front of things that stand on the ground: two samples along the way there do, when there are such things.

## Known flaws

- **The haze does not scatter quite as in the cited models.** Both use the
  Cornette-Shanks form of the phase function, also with g = 0.8
  ([Bruneton](https://ebruneton.github.io/precomputed_atmospheric_scattering/atmosphere/functions.glsl.html),
  [Hillaire](https://github.com/sebh/UnrealEngineSkyAtmosphere/blob/master/Resources/RenderSkyCommon.hlsl)),
  the engine Henyey-Greenstein. That is 1.76 / (1 + µ²) of theirs: 12% less
  towards the sun and away from it, 76% more at right angles.
- **Without the table a change of tier is a visible step in brightness.** Too few samples make
  the haze too dark or too bright by a few percent (table above); in SDR over
  the day side, going from tier 0 to 1 changes half to three quarters of the lit channels
  by 2 or more codes, up to 38, and from tier 1 to 2 one in twenty at most, up to 14. The controller changes tiers in motion only,
  but does not hide the step. Matching the tiers' mean brightness, or fading
  between them, is not done yet.
- **Where the table is weak:** where the shadow of the Earth ends on a dark sky, or on the ground seen from space, away from the sun and a while
  after it has set. Light falls by powers of ten within a few texels there, and the table is off over whole areas, smoothly. Eyes that are
  used to that dark may see it. How far and how often: [above](#accuracy).
- **The table's rows leap at 100 km**, where the air ends. Just under it rays that go straight up still meet some, and the rows for the sky have
  to reach that far; just above it they end at the edge of the air, and are 2.6 times as close. So on the way out the picture gets better by a
  leap: just under 100 km the table is up to 0.7, 1.3 and 2.9 steps of a display off (sun 50 degrees high, at the horizon, and 4 below), just above 0.2,
  0.2 and 0.7. (Rows that end sooner would be no mend: from 60 to 99 km one sees what light comes from straight above.)
- **Below the sea** the table does not know the air there: it is made for 3 cm at least. At -10 m that is 0.3 steps of a display by day and 1.8
  at dusk. On the shore of the Dead Sea, at -430 m, the horizon is up to 24 steps from what a pixel finds on its own way, and at -1,000 m, where no
  land is, 56. (`--alt` takes -10,000 and more.)
- **Between two texels a GPU may know only 16 places.** Vulkan promises no more
  ([4 bits](https://docs.vulkan.org/spec/latest/chapters/limits.html)), and nearly all GPUs have 256 ([relief](relief.md)). With 16
  the picture by day is up to 1.4 steps of a display off instead of 1.0, and that from orbit away from the sun by a fifth more on average.
  That is reckoned, by running the programs on the CPU with such weights. No GPU like that has been here.
- **The sun's disc through the air just above the horizon** is up to 3% off in its brightest colour, seen from 10 to 90 km. From 400 km, where all of
  that air is two pixels high, its blue is 3.7 to 4.1 steps of a display too bright. (Red and green are as bright as a display can be.)
- **Two rays beside each other on either side of the sun share a texel,** although the Earth is not quite as high above its middle under both. The table
  takes the mean of the two. (What that costs is in the errors above.)
- **It is made for one viewer.** A second view in the same picture would need a table of its own.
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
- **Without the table the few steps along the ray are the largest error of every tier**, not the model and not the
  way to the sun. Looking toward the sun from the ground, uniform steps of 3 km and more meet a haze that
  gets thinner by 1/e every 1.2 km: tier 3 is up to 11.9% off there.
- Without the table the edge of the planet's shadow falls between view samples. That error
  shrinks only linearly with the number of view steps: toward the sun along
  the limb it is still 0.67% at 1024 steps and 0.33% at 2048.
- The top of the shell is a sphere in unit space: 100 km high at the equator,
  99.66 km at the poles. Above 80 km the radiance is below 2.3e-4 and off by at
  most 5e-6, far below the first code of an 8-bit display.
- Accuracy is measured on SwiftShader only. Real GPUs may evaluate `exp` and
  `sqrt` less precisely.
- No clouds yet (roadmap). The sun's disc is a part of its own
  ([sun](sun.md)), which the light that this one lets through dims and reddens.
- No aerial perspective on geometry other than the ellipsoid (there is none
  yet).
