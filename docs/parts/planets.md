# The planets, and points of light

Mercury, Venus, Mars, Jupiter and Saturn where the real ones stand, as bright, and in their colours:
points of light behind the air, the Moon, the sun and the Earth. The part is `Features::PLANETS` (not
one of `Features::ALL`). The program has it on; `--no-planets` and the key O switch it off. What draws
them draws any point of light, [the stars](stars.md) too.

## Where they are

`atlas_geo::planets::planets` gives, for any time, the direction to each in ECEF, how much light comes
from there as a part of the sun's, and its colour.

- **Their orbits** are the approximate elements that the [Jet Propulsion
  Laboratory](https://ssd.jpl.nasa.gov/planets/approx_pos.html) gives for the years 1800 to 2050 (its
  table 1): six numbers for each and by how much they grow in a century, and the same for the Earth.
- **Light takes its time**, 8 minutes for each distance from the Earth to the sun. A planet is seen where it
  was then, and as if the Earth were where it was then. The second half of that is why the stars seem to
  be shifted towards where the Earth is going.
- **The axis of the Earth goes round** among the stars, once in 26,000 years. Since the year 2000, with
  which the elements begin, that has shifted all places by a third of a degree. Then the Earth turns by its
  sidereal time, as for the [sun](geo.md). The same function does that for the stars
  (`atlas_geo::stars::to_ecef`).

Against the ephemeris DE441 of the same laboratory ([Horizons](https://ssd.jpl.nasa.gov/horizons/)), seen
from the middle of the Earth, from 1950 to 2050: the root mean square at 37 dates, and the worst at the
moments that a second ephemeris, fitted to that one, found when it was asked every six hours. For
comparison: a pixel of a picture that shows 45° in 1000 lines is 162" wide.

| | worst | when | rms | magnitude, worst | rms |
|---|---:|---|---:|---:|---:|
| Mercury | 54" | 1981-06-24 | 14" | 0.002 | 0.001 |
| Venus | 89" | 1977-04-10 | 19" | 0.154, and 0.46 [between us and the sun](#known-flaws) | 0.033 |
| Mars | 200" | 2001-06-14 | 34" | 0.123 | 0.040 |
| Jupiter | 634" | 2047-11-19 | 210" | 0.003 | 0.002 |
| Saturn | 626" | 2007-02-13 | 340" | 0.013 | 0.004 |

Nearly all of that is along the ecliptic, their common way, and most of all when a planet is near: seen
from the sun the elements are as good then as ever. Across the ecliptic all are within 22", and Saturn
within 39". From the year 1800 on, for which the elements are made, Venus is up to 166" off, Mars 232"
and Saturn 831". Far outside of that they are only roughly right: in the years 1000 and 3000 Jupiter
stands 0.9° and 1.7° beside its place, and Saturn 5.2° and 4.4°.

## How bright, and of which colour

The magnitudes are those of A. Mallama and J. Hilton, [Computing apparent planetary magnitudes for The
Astronomical Almanac](https://arxiv.org/abs/1808.01973), 2018 ([Wikipedia has most of
them](https://en.wikipedia.org/wiki/Absolute_magnitude)): by the distances from the sun and from us, by the
phase, and for Saturn by how far its rings are open. How far that is depends on two heights over the rings, that
of the Earth and that of the sun: it is the root of the product of their sines, and nothing when they stand on
different sides. (Twice in 29 years the rings are lit from the edge. With the height of the Earth alone Saturn was up
to 0.09 magnitudes too bright then.) The sun has -26.74 (Allen, as for the [Moon](moon.md#how-bright-it-is)).

A planet has the colour of a body that glows and has the planet's published [colour
index](https://en.wikipedia.org/wiki/Color_index) B - V, seen beside one that has the sun's, 0.656. In
hundredths of sunlight, for red, green and blue:

| | B - V | colour |
|---|---:|---|
| Mercury | 0.97 | 117, 98, 72 |
| Venus | 0.81 | 108, 99, 85 |
| Mars | 1.43 | 146, 92, 42 |
| Jupiter | 0.87 | 112, 99, 80 |
| Saturn | 1.09 | 124, 96, 63 |

## How a point of light is drawn

It has no size, only light. So that it does not go out between two pixels, its light is spread like a
bell, with a standard deviation of half a pixel of an ordinary screen (`View::density` says how many
pixels look like one), and of no less than 0.7 pixels of the screen itself: [a narrower one
pulsates](#how-wide-a-point-is). All pixels together have as much light as arrives. So beside the sky a planet is
as bright as it is in reality, and a longer lens makes it brighter, as a telescope does. By night, with eyes
that are [as open as they get](window.md#exposure) and 45° in 1000 lines, magnitude 0 is 30 times white in
its middle and magnitude 5 is 0.3 of it. What is brighter than white makes a larger point, as on a star
chart: Venus is more than five pixels wide, magnitude 0 nearly four. And [it has a
glare](#what-is-too-bright-for-a-screen).

**The globe's own program draws it.** A frame has one triangle that covers the screen, and one more for
each planet in the picture, just large enough for all of its light and glare that anybody could see. On an
ordinary screen these are 40 to 60 pixels for a light without a glare, 2,800 for magnitude 0, and 49,000 for Venus.
The same program with the same settings runs in all of them. In the small ones it finds once more
what it found there before, and the light with it: behind the air, which dims and reddens it, and behind
the output's curve, as everything else. The brightest of all that is drawn on a pixel remains
(`VK_BLEND_OP_MAX`). So two points that overlap do not cut each other, no order matters, and a triangle
has no border that could be seen: where its light ends it draws the picture that is there.

- **One pipeline.** Whether a planet is in the picture or not, the program is the same. Nobody waits
  for another one when it rises, and no tier needs two.
- **All else is worked out for the corners** of the triangle, in the vertex shader: where the point is, how
  far its light goes and how strong it is, and the same for its glare. A pixel does an exponential, a logarithm, a
  square root, a few products, and two `if`s: one for the ground, and one that lets every pixel without a point pass.
- **What is not seen has no triangle.** The frame builder does not know whether the Earth is in the way, nor how much the
  air leaves of a light. The vertex shader does: if nobody would see it all three corners are in one place, and no pixel
  is drawn. (For a while a planet kept the corners of the triangle that covers the screen then. It drew the whole
  globe once more, and as the brightest remains the picture was the same. By full Moon, straight down from 300 km up and with
  five planets on the other side of the Earth, it took 2,375 ms of CPU time on SwiftShader, and 550 without planets.)
- **What nobody would see is not drawn.** The frame builder leaves out what has no light in the picture, and
  what would be darker at this exposure than the output shows. That is the limit by which the aurora and the
  Moon's light go, too (`look::unseen`): 0.0003 of white with 8 bits and 0.00008 with 10, half a step where steps
  are finest, and in HDR 0.004 cd/m², 0.00002 of white. The program has that number as a setting. As much is taken
  from all of a point, so that its light ends without an edge. A point whose middle has 3 times the limit keeps 30%
  of its light, with 10 times 67%, with 30 times 85% and with 100 times 94%. For the lower limit a triangle has more
  pixels in HDR than with 8 bits: 81 instead of 66 for magnitude 0 by night, and 55 instead of 39 for magnitude 5.
- **By day** that depends on how much of the sky a pixel shows: the less it is, the more does a point stand
  out in it. At 45° in 160 lines and 8 bits no planet is drawn, and the picture is the one without the part,
  bit for bit. In 720 lines those brighter than magnitude -3.2 are, which is Venus on every day, and in 1080 lines
  those brighter than -2.4: Jupiter on a third of all days, too, and Mars on one in eighty. Eyes would not see that: a
  few pixels of the blue sky are one or two steps of 255 brighter. In HDR the limit is three magnitudes lower,
  because beside a black sky, as from space, there is as little as that to see. But through a long lens Venus is a
  clear point in the blue sky, as in a telescope.
- **The picture begins with the least there is** and not with black, because the brightest remains: a
  colour that BT.709 does not have has less than none of its red in a float target, and keeps it.

The part stays in the GPU program for as long as it is on, as the [sun](sun.md#tried-and-rejected) and
the Moon do.

### What is too bright for a screen

White is the most that a screen can show. By night a point may have a thousand times as much, and all that a bell
makes of that is a point two pixels wider: Sirius looks like fifty others. Eyes do tell them apart. They scatter some of
the light that falls into them, so what is bright has a glare around it, and the brighter it is the further out
one sees that. On a screen that stops at white nothing is left to be scattered, so the program draws it.

- **How it spreads** is one term of the CIE's general equation for that (J. J. Vos and T. J. T. P. van den Berg, CIE
  135/1, 1999; equation 8 [in this program](https://raw.githubusercontent.com/bbonik/retinal-contrast-glare/main/python/retinal_contrast.py)):
  at an angle of θ degrees 1.5·10⁵ / (1 + (θ / 0.045)²)^1.5 of the light per steradian. It is the largest of all
  terms from about 1' to 1°, and 58% of all light is in it. A degree has 47 pixels of [an ordinary
  screen](https://www.w3.org/TR/css-values-3/#reference-pixel).
- **How much of it there is**: that of the light that is over white in the middle of the bell. What a screen can
  show gets no glare, so faint stars stay fine points.
- **How bright it looks** is less than how strong it is: V ln(1 + g / V), where g is that strength for a white of 1, and
  V is 0.01. What is much weaker than a hundredth of white looks as bright as it is, and what is much stronger as its
  logarithm: a hundred times the light is not a hundred times as bright to an eye. It ends where 0.002 of white is left, a
  step and a half of 8 bits where these are finest. So Venus has 0.09 of white around its middle, Jupiter 0.06 and
  Sirius 0.06, and a star of magnitude 2 has 0.02 and nothing 11 pixels further out. The [Moon](moon.md#its-glare)
  has its glare by the same law, and is the reason for it. Of two lights the one that sends more has the brighter glare, as
  far from it.
- **Red says how strong it is**, of which most comes through the air, and all three colours are as much brighter or
  darker as that is. With a logarithm for each the glare of a red light would hardly be red.
- **It belongs to the eye.** So it lies over the ground as well, over sun and Moon too, and when a light sets its glare goes
  with it: there is none if the way to the middle of the light meets the ground, the sun or the Moon. The air has
  dimmed and reddened it where the light came through, not where the pixel looks: the vertex shader works that
  out in [a short way](#through-the-air).
- **Colour** is seen only where there is much light. A light that is no brighter than white in the middle is
  nearly white, and one of four times that has all of its colour. [So it is for
  eyes](https://stardate.org/podcast/2024-03-12), to which only the brightest stars have one.
- **No point is brighter than 2,000 times white**, neither its middle nor what its glare is made of. That is Venus at
  its brightest, by night at 45°. Without that a long lens would fill the picture with its glare.

## Budget

- Nothing when it is off, or when `Scene::planets` is empty: the same program, the same bytes and the same
  pipeline, without blending, as if there had never been one.
- When it is on, 128 bytes for the globe, with the Moon or without, and for each planet that can be seen one
  draw of three vertices and 128 bytes more. No pass, no texture, no memory, no other pipeline. Two more
  specialization constants. A frame has room for 31 of them.
- 37 instructions, of which a pixel without a point goes through a single one: 114 instead of 77 for the bare
  globe, 1,273 instead of 1,236 for everything (`e2e_the_gpu_program_stays_within_its_budget`).
- On the CPU 3 µs for the places, once for every picture, and 20 ns for each packet. If the part is off
  nobody works out where they are.
- The program has 4,264 bytes more: 2 KB for the places, 0.7 KB for shaders, 0.6 KB for the packets,
  0.5 KB for cutting inputs out of programs, and the rest for what makes the pipeline and for the switch.

## Measured

Points in 240 random places each, through lenses of 0.5° to 110°, against the bell in `f64`:

| pixels that look like one | 1 | 1.5 | 2 | 3 | 8 |
|---|---:|---:|---:|---:|---:|
| all of its light | 0.9998 to 1.0003 | 0.9998 to 1.0003 | 0.9998 to 1.0002 | 0.9999 to 1.0002 | 1.0000 to 1.0001 |
| its middle, beside its place, in pixels, at most | 0.0007 | 0.0007 | 0.0010 | 0.0008 | 0.0008 |
| rms | 0.0002 | 0.0002 | 0.0002 | 0.0002 | 0.0002 |
| its width | 0.9999 to 1.0001 | 0.9999 to 1.0001 | 0.9999 to 1.0001 | 0.9999 to 1.0001 | 1.0000 to 1.0001 |
| the light of one pixel, off by so much of the middle, at most | 0.0008 | 0.0007 | 0.0007 | 0.0005 | 0.0004 |
| pixels that show one that is white in its middle | 33 | 36 | 67 | 153 | 1088 |

What is left is what a half float leaves out, and that the light ends where nobody would see it. While a pixel had
its place from the corners of its triangle, which a GPU puts on a grid of up to 1/16 of a pixel, a point stood up to
0.041 pixels beside its place, and had from 0.992 to 1.007 of its light ([globe](globe.md)).

### Through the air

Against the reference's own way through it, from overhead to a planet behind the edge of the Earth, in tiers 0 to
3, a light is off by less than 33%, 13%, 6% and 2%. For its glare the vertex shader has a short way: how much air there
is follows from how high the viewer is and how steeply he looks, and three numbers say what that leaves of red,
green and blue. In brackets what the reference has:

| from | the light is | red | green | blue |
|---|---|---:|---:|---:|
| 2 m | overhead | 0.95 (0.94) | 0.89 (0.87) | 0.77 (0.76) |
| | 45° up | 0.93 (0.92) | 0.84 (0.82) | 0.69 (0.68) |
| | 10° up | 0.75 (0.71) | 0.51 (0.46) | 0.23 (0.22) |
| | 3° up | 0.43 (0.42) | 0.13 (0.14) | 0.01 (0.02) |
| | on the horizon | 0.17 (0.11) | 0.02 (0.01) | 0.00 (0.00) |
| 11 km | on the horizon | 0.64 (0.56) | 0.34 (0.23) | 0.10 (0.09) |
| 400 km | 19.0° down, 1° over the edge of the Earth | 0.93 (0.78) | 0.84 (0.50) | 0.68 (0.66) |
| | 19.4° down | 0.60 (0.41) | 0.29 (0.10) | 0.07 (0.06) |

There is no ozone in it. That is why it is too bright where a light goes through the air high up. Seen from far
away the same air does the same: the ray to the light starts out beside the Earth here, too
([globe](globe.md)).

CPU time per frame in ms on SwiftShader, summed over all cores, 1280 x 720, tier 1, with everything else on, the
smaller one of two runs. (They are up to 8% apart: the machine had other work.) It says nothing about a GPU:

| | off | none in view | five in view |
|---|---:|---:|---:|
| night, 6 km up, much sky | 249 | 253 | 254 |
| night, 300 km up, much sky (one in view) | 160 | 166 | 168 |
| day, 6 km up, much sky | 351 | 352 | 351 |
| night, 300 km up, only ground | 265 | 264 | 265 |

So blending costs up to 3% there, where most of the picture is dark sky, and a planet nothing that could be measured.

### How wide a point is

While the camera turns a point moves over the pixels, and is spread over them in another way every time. All
of them together get as much light as before, but a display cannot show it all: what is over white (over
10,000 cd/m² in HDR10) is lost, and how much that is depends on where between the pixels the middle is. The
light that a display gives off for a point, most over least of 36 places within a pixel, by how bright its middle
is, in pictures of an ordinary screen:

| the middle of the wider bell, in times white | 0.1 | 0.3 | 0.5 | 1 | 3 | 10 | 60 | 300 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 8 bits, a bell of half a pixel | 1.14 | 1.24 | 1.29 | 1.12 | 1.14 | 1.15 | 1.08 | 1.05 |
| 8 bits, of 0.7 pixels | 1.02 | 1.05 | 1.02 | 1.05 | 1.02 | 1.05 | 1.03 | 1.01 |
| HDR10, half a pixel | 1.06 | 1.06 | 1.06 | 1.06 | 1.05 | 1.06 | 1.43 | 1.31 |
| HDR10, 0.7 pixels | 1.01 | 1.01 | 1.01 | 1.00 | 1.00 | 1.00 | 1.06 | 1.09 |

So a bell is 0.7 pixels of the screen wide, or half of what looks like a pixel if that is more, as from 1.4
pixels for one on. That costs twice the pixels on an ordinary screen, and nothing on finer ones. A wider one would
be steadier still, but on ordinary screens points begin to look like discs.

### Built for size

The places of the sun, the Moon and the planets are worked out once for every picture, and the choice of
tiles, which is in the same crate (`atlas_geo`), is much more work. Built for size (`opt-level = "s"`)
it makes the program 1.3 KB smaller and is as fast. For the smallest size ("z") that would be 0.3 KB more,
but take up to a third longer. In ns, on one core of an Apple M1 Pro, two runs each, with everything
else built for speed:

| `atlas_geo` built for | speed (3) | size ("s") | the smallest size ("z") |
|---|---:|---:|---:|
| the place of the Moon | 904, 913 | 906, 909 | 1033, 1058 |
| the planets | 2906, 2910 | 3001, 3057 | 3228, 3241 |
| a frame without land, two planets in view | 836, 847 | 832, 835 | 1081, 1089 |
| a frame with land, 700 km over Europe | 8688, 8710 | 8600, 8605 | 10307, 10622 |
| the same, 30 km up and up to the horizon | 7623, 7826 | 7645, 7666 | 9677, 10006 |

What tells the driver what to draw (`atlas_engine`) is built for the smallest size. That makes the program
13.6 KB smaller, and takes up to 0.4 µs more for a frame.

### How else it could be done

Three ways were built and measured, with made-up points up to as many as there are stars that eyes can see
at once. CPU time per frame in ms as above, without points → with them:

| | five directions in the globe's program | the globe's program again, for 5 and for 2,000 | an image of their light on the tile, for 5 and 2,000 |
|---|---:|---:|---:|
| night, 6 km up, much sky | 272 → 301 | 281 → 287, 305 | 273 → 280, 283 |
| night, 300 km up, much sky | 186 → 217 | 184 → 177, 200 | 188 → 192, 197 |
| day, 6 km up, much sky | 370 → 400 | 372 → 376, 374 | 378 → 387, 386 |
| night, only ground | 284 → 289 | 291 → 290, 310 | 300 → 303, 300 |

- **Directions in the program**: every pixel of the sky compares itself with each of them, by day too. A
  tenth of a frame, and there is no room for more than a few.
- **An image of their light**, half floats that the points are added up in before the globe is drawn, as
  [the land's mask](land.md) is: exact, also where points overlap, and the cheapest for thousands. But every
  pixel on the tile gets 8 bytes more, 23 with land and lines, where many Mali have 16, whether it is night
  or not. And one more part of the pass, with programs of its own.
- **The program again** costs nothing for few points and up to 8% for 2,000, in a picture in which there is
  little else to do. It was taken. For stars the choice is to be looked at again on a GPU.

## What the tests prove

`crates/atlas_geo/tests/planets.rs`:

- the places and magnitudes in the table above, 200 times against DE441, among them the worst moments of a
  hundred years;
- that they keep to their way across the ecliptic, which among the larger errors along it nobody would
  notice: within 12" for Mercury, 13" for Venus, 18" for Mars, 16" for Jupiter and 39" for Saturn;
- from 1800 to 2050 every planet gets as bright and as faint as [it is published to
  get](https://en.wikipedia.org/wiki/Apparent_magnitude), within 0.1 magnitude, and Mercury and Venus
  stay as close to the sun as [they do](https://en.wikipedia.org/wiki/Elongation_(astronomy)), 28° and 47°,
  within 1°;
- the colours are those of glowing bodies with the published indices, worked out from Planck's spectra;
- whatever the clock says, every planet is somewhere.

`tests/e2e/tests/planets.rs`, about the picture:

- a point anywhere in it, through any lens, on any screen and of any colour is where its direction leads, and
  round. Every pixel is held against the bell and the published glare in `f64`, within 0.002 of a pixel;
- who looks where the almanac says that a planet is, from a place in Spain, has it in the middle and as
  bright as it says, 25 times;
- two that overlap: in every pixel the brighter one, whichever is drawn first;
- the Earth covers them pixel by pixel, from 2 m to 20 000 km up, by day and where it is as black as the sky, and
  so do the sun and the Moon, its dark side too;
- the glare is as bright as the law above says for the published one, and lies over the ground until the light has set. From
  0.1° below the horizon on no pixel of the ground has any
  of it, not even in the last bit, seen from 2 m to 400 km up, with air and without. A pixel outside the edge of the sun or
  the Moon a light has all of it, and a pixel inside nothing;
- the air dims and reddens them as the atmosphere's reference says, in every tier, and their glare as well, within
  8% in red, 13% in green and 33% in blue;
- every output shows them as its curve makes them;
- a point is as bright wherever between the pixels it stands: its light, as a display gives it off, stays
  within 9% on a screen of 8 bits, and 17% in HDR10;
- by day they cost no draw and change nothing in a small picture of 8 bits, and by night all five show. In 720 and
  1080 lines, and through a long lens, Venus is in the sky of the day what the bell and the sky together are,
  within 13% of its light, and a draw is made just when a pixel gets more than the output's limit;
- a draw is made for a point in or beside the picture just when some of its light is in it, 4,000 times;
- a light behind the Earth, one of which the air leaves too little, one beside the picture and one that is too faint take no pixel
  at all, and any other no more than the triangle around its light and glare has: 1,440 lights, most of them close to one of
  these limits, on either side;
- a density that is no number, or that no screen has, does no harm;
- a light changes the pixels around it and no other, whatever else is on, not even in the last bit;
- off, or without any, the driver hears nothing of them, not even of blending. On, all draws have one
  program;
- turning around makes nobody wait for a program or ask for memory;
- too many of them are refused, and lights that are no numbers, endless or less than nothing do no harm;
- a device that cannot blend in the picture's format is refused when the engine starts.

`crates/atlas_app/tests/planets.rs`: the option, the key, that they move with the time that is shown, and
that Jupiter is in the middle of the picture when the almanac says so.

## Tried and rejected

- **A pipeline of its own** for the points, with a shorter program: it would have to know the sky, which is
  nearly all of the program. So a second one to compile for every tier, and a hitch when the first planet
  rises.
- **Overwriting instead of the brightest**: where two overlap, the triangle of one cuts a piece out of the
  other. Of 2,000 points anywhere in 1280 x 720 pixels some 170 pairs are closer than 5 pixels.
- **Adding what the light changes behind the output's curve** needs the curve twice for every pixel, and
  where two overlap it adds up to more than both together would be.
- **Drawing over the finished picture**, without knowing the sky: a planet would shine through the blue
  of the day, or need somebody to say how bright the sky is there.
- **A vertex shader of its own** for the points: 431 bytes more in the program than one for both.
- **How Jupiter and Saturn pull at each other**: at the 37 dates four published waves would take the worst
  error of Jupiter from 457" to 147" and two that of Saturn from 582" to 410", for about 200 bytes. At 45° in
  1000 lines that is two pixels.

## Known flaws

- **What it costs on a GPU is not known.** Two phones have run the program, in an older
  version, and their logs do not tell the parts apart ([phones](../PHONES.md#what-the-first-phone-said)).
  What is said about costs is from a driver that runs on the CPU.
- **On Mali the brightest may have to be worked out by a program**, for every pixel of the globe and not only
  of the points, and by day as well, because one pipeline draws both. Mesa's driver says that this hardware
  only adds and subtracts ([lines](lines.md#known-flaws)). If that costs too much there, an image of their
  light is the other way.
- **Jupiter and Saturn stand up to 0.18° beside their places**, four pixels at 45° in 1000 lines: the
  elements do not know how the two pull at each other.
- **They stay points through any lens.** Venus is up to
  [66" wide](https://nssdc.gsfc.nasa.gov/planetary/factsheet/venusfact.html): a pixel at 18° in 1000 lines.
  Through a longer lens it should be a crescent.
- **Seen from the middle of the Earth.** From elsewhere on it Venus is up to 33" beside that, the others less.
  Who is far away from the Earth sees the planets where they are for the Earth.
- **They are always behind the sun.** When Mercury or Venus passes before it, no dark dot is on it.
- **Venus is up to 0.46 magnitudes too faint** when it is almost between us and the sun (2046-01-04): beyond a
  phase angle of 163.7° its magnitude has another formula, which is left out.
- **The magnitude of Mars is up to 0.12 off** (1954-12-04): which side it shows us, and its seasons, are left
  out.
- **Eyes do not count their light**, and no planet blinds. How open eyes are is worked out without them.
- **How bright a glare looks is a choice** that no measurement backs. Eyes do see less of a strong one than its share of the
  light, but the logarithm and its 0.01 were taken by eye, among [five others](moon.md#tried-and-rejected).
- **The glare is that of a screen that ends at white.** In HDR more than white can be shown, and what is shown
  has a glare of its own in the eye. So it counts too much light: 4% for one of 100 times white on a screen that
  goes up to 1,000 cd/m², and nearly twice as much as it should for one of five times white.
- **On a screen of density 1 it is 1.4 times as wide** as published, with the same light in it: it is measured in
  widths of the bell, and that is [so much wider there](#how-wide-a-point-is).
- **At the edge of the Earth seen from space a glare is up to 2.5 times too bright** ([above](#through-the-air)): in green, by 0.04 of
  white at most, from 50 km up on.
- **Its widest part is left out**: some 5% of the light that falls into an eye goes further than a degree and lies as
  a thin veil over all that it sees.
- **The sun has no glare.** By day that of its light would be a pale veil far around it.
- **It lies over the discs of the Moon and the sun**, as over all else: it arises in the eye. (Until the Moon had a glare that of a
  planet ended at their edges.)
- **Where a point is, that of the Moon is not.** Of all that is drawn on a pixel the brightest remains, so a star in the
  Moon's glare is as bright as it is without it, and one that is fainter than the glare there is lost in it.
- **What the Moon, the sun or the Earth covers are pixels, not lights.** The light of a point is spread over some pixels, and
  those beside the edge still have their part of it when its middle is up to four pixels behind it.
- **They do not twinkle**, and there is no refraction: near the horizon they stand up to 0.6° too low.
- In the window they move in steps of 0.01°, as the [sun](sun.md#known-flaws). Through a telescope one can
  see that.
- No nutation, and universal time is taken for the one that clocks show, as for the [Moon](moon.md#known-flaws).
- The elements are made for 1800 to 2050, and [how wrong they are outside](#where-they-are) grows with the
  time. More than a thousand years from the year 2000 the planets stay where they are then among the stars,
  and only the Earth goes on turning, and its axis going round.
