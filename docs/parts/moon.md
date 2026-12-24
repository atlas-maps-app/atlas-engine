# The Moon

A ball of grey dust where the real one stands, as large, as bright, and lit from the same side:
hidden by the Earth, dimmed and reddened by the air, in front of the sun in an eclipse. By night it
lights the ground and the air, and eyes get used to that. The part is `Features::MOON` (not one of
`Features::ALL`). The program has it on; `--no-moon` and the key M switch it off.

## Where it is

`atlas_geo::moon::moon_ecef` gives the place of its centre in ECEF at any time. A place, not a
direction: the Moon is only 60 radii of the Earth away, so it stands up to a degree beside where
the middle of the Earth sees it, and it is up to 1.8% larger for who has it overhead. Both come out
by themselves when the place of the viewer is subtracted.

It is a series: 84 waves of four angles that grow evenly, for longitude, latitude and distance, and
three waves more. The numbers are those of chapter 47 of Meeus, *Astronomical Algorithms* (second
edition), which come from the theory ELP-2000/82 of Chapront-Touzé and Chapront. A wave is 8 bytes
large. The Moon keeps an even time, and our clocks follow the turning of the Earth, which falls
behind: by 29 s in 1950, 64 s in 2000 and 69 s now. In 69 s the Moon goes 38" further.

How many waves, against the whole chapter (120 of them, nine more, and nutation) at 9872 moments
from 1950 to 2050, and against 92 places from the ephemeris DE441 of the
[Jet Propulsion Laboratory](https://ssd.jpl.nasa.gov/horizons/). For comparison: at its mean
distance the Moon is 1865" wide.

| waves | bytes | worst | rms | worst against DE441 |
|------:|------:|------:|----:|--------------------:|
| 41 | 328 | 107" | 27" | 77" |
| 52 | 416 | 73" | 18" | 41" |
| 69 | 552 | 32" | 10" | 22" |
| **84** | **672** | **18"** | **8"** | **15"** |
| 120 | 960 | 12" | 6" | 12" |

The whole chapter as it is printed, with nutation, is 11" off from DE441.

The distance is within 31 km of the whole chapter's, and within 69 km of DE441's.

92 places are too few to find the worst one. A second ephemeris, fitted to DE441, was asked every six
hours from 1950 to 2050: **the Moon is up to 23" beside its place** (1955-12-01; more than 18" for 0.2% of the
time), and its distance up to 73 km off (1989-04-29). From 1800 on that is 57". Far outside of that it is
only roughly right: 0.22° beside its place in the year 1000 and 0.13° in the year 3000, and the sun 0.05° in both.

What was left out: the squares of the time in the angles, which are up to 2.4" between 1950 and 2050, and
that the Earth's way around the sun becomes rounder, up to 1.7". Both together are up to 1.3" in this
decade, 3.0" in those hundred years, and 10.5" by 2100. Nutation (up to 10") was left out
although it would take 2.5" from the rms, because the [sun](geo.md) has none either: what counts in
an eclipse is where the two stand to each other.

## How bright it is

| quantity | value | where it comes from |
|----------|-------|---------------------|
| where it stands | `Scene::moon`, its middle in ECEF, less the place of the viewer | above |
| radius | 1737.4 km | [NASA](https://nssdc.gsfc.nasa.gov/planetary/factsheet/moonfact.html) |
| light of the full Moon | 2.49·10⁻⁶ of the sun's, 0.33 lux: magnitudes -12.73 and -26.74 | Allen, *Astrophysical Quantities* |
| at a phase angle of α degrees | 0.026 α + 4·10⁻⁹ α⁴ magnitudes less | the same |
| how that is spread over the ground | 2 μ₀ / (μ₀ + μ) | Lommel and Seeliger's law for dust |
| light from the Earth | 1.19·10⁻⁴ of the sun's, times ((1 - cos α) / 2)² | [NASA](https://nssdc.gsfc.nasa.gov/planetary/factsheet/earthfact.html): the full Earth reflects 0.434, from 60 of its radii away |
| behind the air | that, times what the air lets through along the ray | as for the [sun](sun.md#model) |

The phase angle is the one between sun and viewer, seen from the Moon: 0 at full Moon, 180 at new
Moon. μ₀ and μ are the sines of the heights of sun and viewer above its ground. Dust is not paint. At
full Moon both stand equally high everywhere, so the full Moon is as bright at its edge as in its
middle: a flat disc, 0.12 of a white surface in the sun, or 5200 cd/m². At half Moon the ground is
brightest where the sun stands high and the viewer low, at the bright edge, and fades towards the
night.

A ball of this dust that is half lit would send 0.38 of what it sends when full. The real one sends
0.09: its ground is rough, and full of shadows that nobody sees at full Moon. So the brightness of
the ground depends on the phase, and is such that the whole has the light that Allen says. To the
thinnest crescents, beyond 177°, his law gives more light than they have room for: from there on the
ground is as bright as at full Moon and no brighter.

**The light of the Earth** on its dark side shows from dusk on. By night, to eyes that see an aurora,
it would be 15 times white, and the crescent beside it no longer be one. So it is never shown above a
twentieth of white. How the Earth fades with its own phase is after
[Mallama and Hilton](https://en.wikipedia.org/wiki/Absolute_magnitude), 2018: the square is within 7%
of that from a phase angle of 80° on, and before there is nothing to see.

## How it is drawn

In the globe's program, after the sun and over it, for a ray that misses the Earth:

1. **Where the ray passes**, in a frame that lies across the way to the Moon, in units of its radius
   and with one axis towards the sun. In it everything has a formula: at a height y its edge is
   at ±√(1 - y²), and that between day and night at -cos α √(1 - y²).
2. **How much of the pixel shows its lit side** is the sum over four rows through it, each with the
   share of its width that lies between those two edges, which are smooth steps. A crescent may be
   much thinner than a pixel: a grid of points misses it or finds too much, a row never does. In the
   corners of a picture, where pixels are narrow, the rows are shorter and closer.
3. **How bright that is**, by the law above, in the middle of what the pixel shows of each row.
4. **Its dark side comes first**, over all that is behind it, the sun too, and then the lit one. Both
   are mixed in behind the output's curve, for the reason that the [sun](sun.md#how-it-is-drawn) is.
5. **It is never less than 0.7 pixels in radius**, but fainter instead.

## Its glare

To eyes that are used to the night the Moon is some 25,000 times as bright as white, and a screen ends at white. All that would
be left of it is a small white disc, and a planet beside it, [which has a glare](planets.md#what-is-too-bright-for-a-screen),
would look larger and brighter. So the Moon has one as well, by the same law: what of its light is over white scatters in the
eye, as strongly as published, and looks as bright as the logarithm of that.

**What is cut off by that, and why.** With the glare as strong as it is published the Moon would be a white ball, in which
nobody sees a phase. An eye does see it. And with no glare around the Moon, as it was at first, a planet outshone it: seen from
420 km above 23.84° S, 96.55° E on 2026-11-02 at 18:00 UTC 39% of the Moon are lit, and Jupiter stands 2.0° beside it with a 1,165th of
its light. In 540 lines of 25° the Moon was 9 pixels wide there, and Jupiter with its glare 13 to 19. In a picture of 1,000 lines
of 45° the disc is 5.5 pixels in radius, and

| | times white | the published glare is over white up to | here it is, at the disc's edge | 10 pixels from its middle | 50 | 200 | it ends after |
|---|---:|---:|---:|---:|---:|---:|---:|
| full Moon, eyes used to its light | 26,000 | 87 pixels | 0.12 of white | 0.11 | 0.06 | 0.02 | 670 pixels |
| half Moon, by night | 29,000 | 66 | 0.12 | 0.10 | 0.05 | 0.01 | 510 |
| a crescent 30° from the sun, by night | 11,000 | 24 | 0.08 | 0.07 | 0.02 | none | 180 |

So at every exposure the part that the sun lights can be told from the rest, and as the law is one for all lights no planet
looks brighter than the Moon beside it. That is what the law is for, and what its test says.

- **It comes from one place**: the middle of what the sun lights, 0.8 sin(α / 2) radii beside the middle of the disc. Closer to
  that than half a radius it does not get brighter. In an eye every place of the disc has a glare of its own; how far off that
  is stands [below](#measured).
- **It is no draw.** The globe's own has it: its vertex shader works out colour and strength as it does for a planet's
  triangle, and a pixel adds it where it adds a planet's. Where its light comes from and how much there is stands in the 16 bytes that
  say so for a planet, and that were zeros for the globe.
- **Only with points of light in the sky.** The code is that for planets and stars. When both are off the Moon has no
  glare, and program and bytes are those of the Moon alone.
- **It sets with what the sun lights**, and there is none when all of that is behind the Earth, whatever of the dark part is still there.
  The light is taken to be spread evenly up and down from its middle, as far as the disc goes. The air dims and reddens the glare as it
  does that of [a planet](planets.md#through-the-air).
- **It lies over all of the picture**: the sky, the ground, the sun and the Moon itself.
- **It is not sent when nobody would see it**, as when the Moon stands behind the viewer, or by day when it is darker than white.

The [picture in the README](../images/moon_orbit.png) shows it from 420 km above the southern Indian Ocean on 2026-11-02 at 18:00 UTC:
Jupiter to the lower right of the Moon, Mars to the upper left, and Regulus next to the edge of the Earth. All of it comes
out of the program:

```
atlas --size 960x540 --tier 3 --lat -29.51 --lon 94.27 --alt 420000 --heading 81 --pitch -16.5 --fov 20 \
      --time 1793642400 --exposure 1000000 --aurora 0 --no-names --out moon_orbit.png
```

## Moonlight

A night by full Moon is a day, 400 000 times as dark: the same ground, the same blue sky. So the code
that draws the day draws it, with the Moon as a second sun:

| quantity | value |
|----------|-------|
| where it comes from | where the Moon stands over the ground below the viewer |
| how much | as much as the whole Moon sends by Allen's law, for the distance that it has: at full Moon 2.49·10⁻⁶ of the sun's light, at half Moon a tenth of that |

- **The ground** gets the light of both.
- **In the air** the light of both adds up. Each is read from [a table](atmosphere.md#the-table) of its own; the Moon's is
  there from the first picture on in which anybody sees that light. Without tables a pixel goes through the air
  itself, and every place in it has one light: the sun's where that shines, and the Moon's in the shadow of
  the Earth. (It shines elsewhere too, but there it is a 400 000th of what there is.) So a night takes as
  many steps along the ray as a day, and not twice as many.
- **It is not sent while nobody would see it**: when a white surface in it would be darker than what
  the output can show. By day the picture is the one without a Moon, bit for bit. (For that the constant
  numbers in how much light turns into the ray, `TURN_R` and `TURN_M` in `globe.frag`, stand outside of what is chosen
  between sun and Moon. Drivers put such numbers together where they can: Mesa's did so without a Moon only, and a few pixels
  were others by their last bit.) When eyes open in the dark moonlight begins before it can be seen.
- **Eyes** get used to it half as well as to daylight: they find a night by moonlight half as bright as a
  day with the sun in the place of the Moon. That is how `atlas_globe::look::light_in_view_with` works out
  what they have to get used to: from the same rays through the same picture, by day. It counts where the
  sun has left less than a 100 000th of daylight. At full Moon they are used to a 211 000th, five days later to
  a millionth. Further they cannot open, and from then on the nights get darker.

## When it is drawn

The part stays in the GPU program for as long as it is on, whether the Moon is in the picture or not.
It moves over the Earth 0.84 to 1.06 times as fast as the sun, so what is good enough for
the sun is for the Moon: a picture at rest is drawn anew when the sun has gone on by 0.01°.

## Budget

- Nothing when it is off, or when `Scene::moon` is `None`: the same program and the same 80 bytes as
  if there had never been one.
- 32 bytes more per frame when it is on: 16 for its disc, direction and size in three numbers and brightness
  in the fourth, and 16 for its light. No pass, no draw, no texture, no memory. One more specialization
  constant.
- 140 instructions and two loops, of four rounds and of two, whatever else is on: 217 instead of 77 for the
  bare globe. A pixel of the sky goes through 20 of them if the Moon is somewhere else, one of the ground
  through 8. With an atmosphere there are 30 more, half of them once for every step along the ray: 1,236
  instead of 1,066 for everything (`e2e_the_gpu_program_stays_within_its_budget`).
- Numbers that the program [keeps at a time](../PHONES.md#how-many-numbers-a-program-keeps): by night as many as
  without it (56), by day 43 instead of 39, without air 27 instead of 25.
- Its glare takes no draw, no program and no byte more: 5 of the [37 instructions](planets.md#budget) that points of light take.
  (They are there without a Moon as well. One of them, a `max`, does nothing then.) When there is none a pixel goes through one
  of them, as before there was one. Compilers for phones count 0.3 cycles of 46 for it on a Mali-G52 by day, and 0.1 of 14
  on a G610. **While there is one, every pixel goes through all of the 37**, and not only those around a point: by the same
  count 1.3 of 71 cycles at night on a G52 and 0.4 of 22 on a G610, 2% of a night. On an Adreno 618 the program for a night
  keeps 24 registers instead of 19 since then and has 8 waves instead of 10, and the one for corners has 508 and 600
  instructions instead of 445 and 493.
- On the CPU 0.9 µs for its place, 0.1 µs for its bytes, and by night 1 µs for the eyes. If the part is off
  nobody works out where it is.
- The program is 3,600 bytes larger than before there was a Moon: 1,812 are in the shader (packed), 471 of
  them for its light, 2.0 KB are for its place, the rest for the packet, the eyes, the key and the option. And
  2.1 KB went, because what is worked out for the packet is compiled to be small since (`Cargo.toml`): most
  of it is even faster.

## Measured

Against a ball in the sky, sampled 256 times per pixel in `f64`, in space. 1 is the brightness of the
ground where sun and viewer stand equally high; at a bright edge it is 2:

| | |
|---|---|
| a pixel, radii of 3 to 60 pixels, any phase up to 165° | off by at most 0.23; 0.01 to 0.06 root mean square |
| the same in the corners of a picture of 100° (1200 x 800) | at most 0.27; 0.02 to 0.04 |
| all of its light, together, up to a phase angle of 100° | 0.97 to 1.01 times as much |
| at 130°, 150° and 165°, crescents of 18%, 7% and 2% of its width | 0.92 to 1.01, 0.89 to 1.02, 0.85 to 1.00 |
| as a point of a quarter of a pixel in radius, anywhere between pixels, up to 90° | 0.87 to 1.12 |
| the same as a crescent, at 150°, radii of 0.1 to 0.7 pixels | 0.66 to 1.11 |
| a pixel of its edges as a display shows it, against 64 finer ones | at most 0.10 of white |

Against tables of the [Jet Propulsion Laboratory](https://ssd.jpl.nasa.gov/horizons/), from places on
the ground:

| | |
|---|---|
| a month, 15 pictures from full Moon to full Moon | the middle of its light within 14" of where it should be, 0.7% of its width; 1.00 to 1.03 times the light, 1.04 for the crescent 17 hours after new Moon |
| the eclipses of 2023-10-14 and 2024-04-08, every 20 minutes, from one place each in the middle of their paths | what is left of the sun within 0.014 of what the two circles in the sky say. Total there when it was, and a ring when there was one. [At the edge of the path](#known-flaws) it is not |

Its light behind the air, against the reference's own way through it, in tiers 0 to 3: off by at most
22.7%, 9.4%, 5.3% and 1.5%, near the horizon.

Its glare, in shares of white, against that of 2,800 places on its disc together, each with its own, 21 pictures for each size at
phases of 0.5° to 155°, exposures of 300 to 1,000,000 and on three densities, in space, where it comes to 0.12 at most:

| radius of the disc, pixels | 1.5 | 6 | 20 | 60 |
|---|---:|---:|---:|---:|
| off by at most | 0.0005 | 0.003 | 0.014 | 0.034 |
| root mean square | < 0.0001 | 0.0002 | 0.002 | 0.006 |

These are places all over a picture. Right beside the edge that the sun lights it is worst: the glare in an eye goes along with that edge,
and this one comes from one place. There, on a screen of density 1 by night, it is too dark by so much of white:

| radius of the disc, pixels | 6 | 60 | 280 | 560 |
|---|---:|---:|---:|---:|
| full | 0.005 | 0.028 | 0.043 | 0.051 |
| half | 0.007 | 0.036 | 0.055 | 0.063 |
| a crescent, 30° from the sun | 0.007 | 0.044 | 0.069 | 0.079 |

Moonlight on the ground straight below, without air, in 43 places from full Moon to 150° after it: within
0.1% of what Allen's law says, and from within 0.1° of the Moon's direction. With air, against the `f64`
[reference](atmosphere.md#accuracy) with a sun of that brightness in the place of the Moon, added to one with the
real sun, 1024 x 128 steps, thirteen scenes from the ground, an aircraft and space:

| | worst pixel | mean |
|---|---:|---:|
| nights, from a full Moon to a crescent | 0.32% | 0.08% |
| dusks, with the light of both | 0.86% | 0.07% |

With the few steps of a tier it is as exact as [sunlight](atmosphere.md#accuracy) is: within 0.4% of the sum
of two pictures that have one light each, in every tier.

A month, minute by minute, in four places from the equator to Tromsø: what eyes get used to changes by at
most 1.23 times in a minute when the Moon rises or sets, and by 1.63 times when the sun does.

CPU time per frame in ms on SwiftShader, summed over all cores, 1280 x 720, tier 1. It says nothing
about a GPU. SwiftShader goes through all the code of the part for every pixel, without effect, where
a GPU jumps over it:

| | without | with |
|---|---:|---:|
| the bare globe | 23 | 33 |
| only sky, by day | 282 | 317 |
| sky and ground, by day | 186 | 216 |
| only ground, by day | 294 | 323 |
| the Moon through a telescope, half as high as the picture | 283 | 319 |
| only sky, by night, full Moon | 186 | 322 |
| sky and ground, by night, full Moon | 127 | 217 |
| only ground, by night, full Moon | 185 | 324 |

By day 4% to 5% of a frame are for moonlight that nobody sees: whether a place is in the shadow of the Earth
has to be found out before its light is. By night the air has a light where it had none, and a frame takes as
long as by day. That is with the march. Out of the tables a pixel asks once whether there is moonlight, and by night
it reads 5 texels instead of 3, from two small tables that are filled instead of one.

## What the tests prove

`crates/atlas_geo/tests/moon.rs`, about its place:

| | largest error | rms | allowed |
|---|---:|---:|---:|
| against the whole chapter, 9872 dates in a century | 17.9" | 7.8" | 18.5" |
| against DE441, 92 dates in a century | 15.0" | 8.3" | 15.5" |
| the same, 6 of the worst moments | 22.4" and 72.7 km | | 23" and 73.5 km |
| azimuth and elevation in Tromsø, Sydney and on the equator, 45 times in a century, against DE441 | 14.7" | 8.2" | 18.5" |
| the width of the Moon there | 0.4" | | 0.4" |

The whole chapter reproduces the worked example of the book to its last digit, and DE441 within
11.5".

`tests/e2e/tests/moon.rs`, about the picture: all that is measured above, and that

- the Earth hides as much of it as stands below the horizon, from the ground and from space, within
  0.003 of its disc, and that nothing shines through;
- the path of an eclipse is as far beside where it was as [said below](#known-flaws): of two cities near its edge that
  had none of the sun left one has none, and the other a thin crescent;
- it changes the pixels that it covers and no other, on every output and with everything else on:
  bit for bit the same further away than its edge and one pixel;
- the Earth's light is on its dark side and as bright as published, stays a glimmer by night, and goes through
  the air like that of the lit side;
- off, nowhere, or with the viewer inside of it, it is not there: not in the picture, not in the bytes
  that are sent, not in the program;
- a frame with it is one draw of 112 bytes, allocates nothing, and turning towards it makes nobody
  wait for a program.

`tests/e2e/tests/glare.rs`, about its glare: all that is measured above, and that

- the lit part of the Moon gives off at least three times as much light as its dark part at every exposure, from where it can
  be seen at all to the most that eyes open, by the law in `f64` and in pictures;
- no planet's glare is brighter than the Moon's, as far from the middle of its light, on every third night of a year, but for the three
  days around new Moon (phase angles over 160°), through lenses of 3° to 90°, from an exposure at which the Moon is three times white;
  and that of Jupiter 2° beside it is not in pictures;
- beside the edge of a large Moon it is too dark by what the table above says, and by no more;
- through a lens of 150° it does not flash while the Moon passes beside the viewer;
- it is that of as much of the Moon's light as stands above the horizon, within 0.12 of all of it (without air) at phases of 30° to 110°, from 2 m
  and from 400 km up, and none, not even in the last bit, from the moment on when all that is lit is behind the Earth;
- the air takes from it what the atmosphere's reference says, within 8% in red, 13% in green and 33% in blue;
- it is there whenever somebody could see it, and not sent when nobody would, 2,000 times; by day it changes no bit, and with no
  points of light in the sky the Moon has its 112 bytes and its own program.

`tests/e2e/tests/moonlight.rs`, about its light: all that is measured above, and that

- there is none when the Moon has set, on the ground, and none in the shadow that the Earth has towards it;
- by day it changes nothing beside its disc, bit for bit, and nobody looks for it, and in the dark it begins with less than one
  step of the output (in HDR10 with less than 0.002 cd/m²);
- the picture of a moonlit night is, within 2%, half of that of a day;
- eyes open further every night from full Moon on until they cannot any more, and without a leap.

`crates/atlas_app/tests/moon.rs`: the option, the key, that it moves with the time that is shown, and that
eyes in a window get used to its light and to its going.

## Tried and rejected

- **One sample per pixel**, with the distances to both edges: a full Moon of 0.7 to 2 pixels in radius
  had 0.41 to 0.98 of its light. Nobody can say from one point how a pixel is cut by two edges.
- **16 points in fixed places**: at a phase angle of 160° and a radius of one pixel the crescent had 0
  to 4.4 times its light, depending on where it lay between them. Four rows have 0.75 to 1.00 times.
- **The four rows side by side**, in vectors of four, as they were at first: 8 numbers more to be [kept at a
  time](../PHONES.md#how-many-numbers-a-program-keeps), and with everything on by night 63, where a Mali has 64
  registers and needs some itself. Since the rows come one after another, and the [air](atmosphere.md#budget)
  keeps less too, the pictures are the same: in 48 of them 17 of 9 million values differ, by one step of 255.
- **The Earth's light with the fourth power** of the share that is lit, as if the Earth were as
  rough as the Moon: five times too dark at half Moon.
- **Leaving it out of the program while nobody could see it**, as by day with its disc beside the picture: for the
  reason that the [sun](sun.md#tried-and-rejected) stays. Everybody would wait for another program at dusk, and
  whenever it comes into view. What a pixel goes through then for nothing are 43 of 886 instructions, or 66 where it shows
  the sky ([phones](../PHONES.md#what-compilers-say)). To be looked at again when programs are made beside the pictures.
- **Dark seas.** They would need which way its face is turned: 24 bytes or more to be sent with
  every frame, where 16 are left, a list of circles, and a loop over them. At a field of view of
  50° on 720 lines the Moon is 7 pixels wide. If ever, then with a picture of it.
- **Moonlight with a march of its own**, so that every place in the air has the light of both: 1,762 bytes
  in the program instead of 471. A frame took 1.5 times as long by day as without the Moon, where it is 1.1
  times now, and 2.2 to 2.3 times by night instead of 1.7. The pictures differ by no more than 0.4%.
- **Moonlight on the ground only**: 278 bytes, and it costs nothing that can be measured. But the sky by
  full Moon stays as black as at new Moon.
- **The light on the ground as one more step of the march**, so that one piece of code does what two do now:
  the program would be 66 bytes smaller than before there was moonlight. But every pixel of the sky would take
  that step too: a frame without the Moon took up to 5% longer by day and 12% by night.
- **Eyes that get used to moonlight as well as to daylight**: a night by full Moon looks like a hazy day.
  A quarter as well: as dark as if there were hardly any Moon.
- **Other laws for how bright a glare looks**, tried on [the picture with Jupiter](#its-glare): as strong as published it is
  a white ball. Cut off at a share of white it is a grey patch with an edge. The cube root, by which brightness grows for eyes
  in general, has a white middle and an edge around it. The logarithm with 0.1 and 0.03 of white instead of 0.01 is a fog that fills the
  picture, and with 0.02 still more than one sees.
- **The glare close to the disc as one more draw**, a triangle as a planet has, and only what is further out in the globe's own: on a pixel that
  the triangle covers the globe's whole program runs a second time. With one of 68 pixels around the Moon that is 25,000 pixels of 921,600, or as much
  as 21 instructions more in every pixel of the picture. It saves none of the 5.
- **It with the Moon alone**, without points of light: 16 bytes more for everybody who has a Moon and no sky, and the points' code
  for one light.

## Known flaws

- **No eclipse of the Moon**: in the shadow of the Earth it stays as bright as it was, and so does its light.
- **Moonlight is as colourful as daylight.** In so little light eyes see hardly any colour. How much of
  it they get used to, half as much as to daylight, is a choice that no measurement backs.
- **Moonlight comes from one direction** in the whole picture, the one over the ground below the viewer. At the
  edge of the Earth, seen from far away, it is up to 1° beside the right one. On the ground it is up to 0.1°
  beside it, because the shader has it in the space where the Earth is a ball. The way that it takes through
  the air is up to 0.3% too long or too short, for the same reason.
- **From far away the night side stays black.** From two of the Earth's radii up the last glow of the day around
  it keeps eyes at an exposure of 19. Moonlight shows there only when the exposure is fixed.
- Through a telescope at night it is one white surface: it does not blind eyes that are used to the dark.
- **Its glare is a veil and not rays.** Eyes have some, each other ones. And it is missing where a planet or a star is
  brighter than it, and in space it lies over the Earth as over the sky.
- **Its glare comes from one place**, which shows from close by: the glow does not follow the edge of a large Moon, and beside
  that it is up to 0.08 of white too dark, less than half as bright as it should be next to a crescent of 560 pixels in radius
  ([above](#measured)).
- **Its halo is too narrow.** What is published has a second part, 4 / angle², that is the larger one from 3.4 degrees on, and it is left
  out: with it the glare would be 1.4 times as strong 100 pixels from the Moon (1.5 degrees for the eye), 1.9 times at 200 pixels and 2.8
  times at 400. For a full Moon and eyes used to its light that is 34 of 255 steps instead of 27 at 200 pixels, and 15 instead of 5 at 400. One
  more instruction would have it, but not rightly: the engine measures the angle in pixels of a flat picture, as if that went on beside
  its edge, and a light at the side has the more of them the further out it is. In the part that is taken these two cancel, in
  the second one they do not: by night, while the Moon goes past the viewer, the edge of a picture of 45° would grow as bright as
  0.07 of white (calculated), and dark again at once.
- **Through a very wide lens it goes out at once** when the Moon passes from ahead of the viewer to behind him, because of the same flat
  picture. For a full Moon by night, on a phone's screen of 1080 lines, the edge of the picture then has 0.007 of white at 120° from top to
  bottom and 0.013 at 150° (calculated). At 45° nothing is left of it long before.
- **Seen from orbit the glare goes out before the Moon does**, by 3 to 4 seconds: what the air leaves of it is taken for the middle of the
  light only, which is behind the Earth while the upper edge still shines.
- **By moonlight a night costs a GPU as much as a day**, or with the air out of tables a little more.
- **The path of an eclipse lies beside where it was.** That of 2024-04-08 is 7 to 10 km too far north, a
  twentieth of its width, and all is 18 to 29 s late, because on that day the Moon stands 7.3" beside its place
  and the [sun](geo.md#where-the-sun-is) 3.2". In Little Rock and Paducah, near the southern edge, it was [dark
  for two to three minutes](https://science.nasa.gov/eclipses/future-eclipses/eclipse-2024/where-when/). Here it
  is for 84 s in Little Rock, and in Paducah a crescent of the sun remains, 3.2" wide. In the ring of 2023-10-14
  all is about 24 s late in six cities, as far as times that are printed to the minute can say. (It was 14 s,
  because the error of the sun went the other way.) What helps now is more of the terms of the Moon, about 8
  bytes for each. And the sun is seen from the middle of the Earth here: from its surface it is up to 8.8"
  beside that, which makes 4 to 5 km and up to 15 s of it. How it is with all eclipses of a century is said [where the sun
  is](geo.md#where-the-sun-is).
- **An eclipse of the sun is only seen in the sky.** The day stays as bright, there is no shadow on the
  ground, and no corona. The engine's sun has the same size all year, so in the ring of 2023 a little
  less of it was left than in reality, 0.088 instead of 0.092.
- **It is grey, and the same all over.** The real one is somewhat redder than sunlight (a colour index
  B - V of 0.92 against 0.65), and has dark seas.
- **No refraction**: near the horizon it stands up to 0.6° too low, and is not flattened.
- **It is behind everything.** Who is further away than the Moon, and has it before the Earth, does not
  see it.
- **From close by** the edge between day and night is where it would be seen from far away: 5° of its
  ground beside its place at a distance of 20 000 km, and 26° at 4000 km. The edge of the disc is where it
  should be from everywhere, but soft over some pixels from less than 260 km above its ground.
- The sun is taken to stand in the same direction from the Moon as from the viewer. That is up to
  0.15° wrong, and the phase with it.
- Allen's law is an old one. The one that the *Astronomical Almanac* uses now is up to 0.11 magnitudes
  beside it. And within 7° of full the real Moon is [about 0.12 magnitudes
  brighter](https://ssd.jpl.nasa.gov/horizons/manual.html) than such laws say.
- In the window it moves in steps of 0.01°, as the [sun](sun.md#known-flaws).
- The place is made for 1950 to 2050, and [how wrong it is outside](#where-it-is) grows with the time. How far
  clocks are behind is a straight line there (`69 s` in the future), and nobody knows the future.
- No nutation: the Earth's axis is up to 10" beside where it should be, for the Moon as for the sun.
- Universal time is taken for the one that clocks show, UTC: up to 0.9 s, or 0.5" of the Moon's way,
  but 13" of the turning of the Earth.
