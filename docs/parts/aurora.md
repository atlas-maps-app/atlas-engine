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

The aurora comes [out of an image](#out-of-an-image) that every picture fills first, with air and without. Where
that is turned off, and from so far away that a pixel sees 9 km of it, every pixel works out its own, and how
well is said by the [tier](#quality-tiers). (Not on PowerVR's GPUs, which do that wrongly. There it comes out of the image
from everywhere, or not at all.)

## Model

| quantity | value | where it comes from |
|----------|-------|---------------------|
| magnetic poles | 80.8° N 72.8° W and the opposite point | dipole of 2025, [Kyoto, IGRF-14](https://wdc.kugi.kyoto-u.ac.jp/poles/polesexp.html) |
| the oval's outer edge at magnetic midnight | 23.5° + 2.04° Kp from the pole: magnetic latitude 66.5° at Kp 0, 48.1° at Kp 9 | [NOAA](https://www.spaceweather.gov/content/tips-viewing-aurora): "approximately 66 degrees" at Kp 0, two less for each step, 48 at Kp 9 |
| outer edge at magnetic noon | (8 + 0.7 Kp)° nearer to the pole | estimate; within 1° of [Xiong et al. 2014](https://angeo.copernicus.org/articles/32/609/2014/) |
| inner edge | 17.4° from the pole at midnight, whatever the activity; (8.1 + 1.03 Kp)° at noon | fitted to table 1 of Xiong et al. 2014: at midnight it "does not depend on" the activity, at noon it is 9.1°, 11.2° and 13.9° for Kp below 2, 2 to 4 and above 4 |
| strength around the oval | at noon a quarter of that at midnight | estimate |
| height of the curtains | brightest at 114 km, scale height 14 km, Chapman layer | peak: median of [Whiter et al. 2023](https://angeo.copernicus.org/articles/41/1/2023/), whose mean is 114.8 km; width: estimate |
| how curtains and rays stand | along the magnetic field: a line of a dipole that is 114 km high 20° from the pole has come 0.34° further from it at 330 km | the field of a dipole, sin² of the angle from the pole ~ distance from the Earth's centre |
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

### The pattern

It is computed from two numbers: `u`, how far a place lies between the outer edge
of the oval (0) and the inner one (1), and `φ`, its angle around the magnetic pole
from midnight, in turns. Both are those of the point where the field line through
the place is 114 km high. `t` is the time in units of 1024 s, `n` is 0 at magnetic
midnight and 1 at noon, (1 − cos φ) / 2, and

    w(x) = 8 x − 16 x |x|     for x from −1/2 to 1/2, and again for every whole number more

is a sine made of two parabolas. A GPU computes it alike for any number of turns;
how exact `sin` is, Vulkan promises between −π and π only.

    folds  = 0.60 w(7φ + 3t)
           + 0.30 w(19φ − 7t + 0.32 w(5φ + t))
           + 0.10 w(67φ + 19t + 0.32 w(23φ − 5t))
           + 0.03 w(251φ − 41t + 0.32 w(89φ + 13t))
    number = (degrees from the outer edge) / 2.2 + folds
    rays   = 1 + 0.35 (w(414φ + b + 23t) − w(1988φ + b − 23t)),   b = w(173φ + 31t) / 2
    lively = 1 + 0.6 w(4φ − 2t + 0.27 w(3φ)) w(11φ + 5t)
    band   = S(u / 0.3) (1 − S((u − 0.6) / 0.4)) (1 − 0.75 n),    S = smoothstep

A curtain stands wherever `number` is a whole number and a half, with a brightness
across it of (1 − x²)², 0.09 to either side. `rays` breaks it up, `lively` makes some
stretches brighter than others, `band` fades both edges and the day.

Every frequency around the pole and in time is a whole number. So the pattern
closes around the pole, and it repeats after 1024 s without a jump.

## How it is drawn

The view ray's way through the layer from 80 to 330 km is divided at its lowest
point. On either side of that, one after the other in the same loop:

1. **Skip.** If the oval cannot be anywhere on this side, nothing is computed.
   Seen from the Earth's centre, the distance to the pole changes at most as fast
   as the direction does; that bounds it on the whole way, from both sides.
2. **Samples lie where the light is.** At what height a curtain begins to glow and
   up to where most of its light comes from is known in closed form, and from a
   height follows the distance along the ray. The samples begin at the first of
   these two places (1% of the light is below it), half of them lie before the
   second (61%), and the others further and further apart, by the simplest curve
   that does so: `x = k s / (1 + k - s)`, one division. Each sample gives the place
   among the curtains (`number`), the angle around the pole, and the height.
3. **Between two samples the light is integrated, not sampled**: across the
   curtains and over height it is the difference of two antiderivatives. A
   curtain thinner than a step is neither missed nor counted twice. The light
   comes from the heights at which the way is inside the curtain, on average over
   each half of that stretch, and the half with more of the curtain counts more.
   The height is that of a straight way over a round Earth.
4. **Every pixel shifts its samples** by up to half a step, neighbours by
   different amounts. What few samples get wrong becomes fine grain, not stripes
   and false edges.
5. **A pixel is not a ray.** From far away it covers several folds of a curtain, or
   more than all of its height. So its size widens curtains and rays and takes away
   the folds that are finer than it is; over height the light is the mean of what the
   pixel sees. The layer grows by half a pixel above and below: a ray that passes just
   over it stands for light from there too. No light is lost that way, and none comes
   and goes while a small Earth moves through the picture.

Air dims what lies behind it: seen from the ground all of the aurora, seen from space
only what stands behind the limb. That light is multiplied by what the atmosphere
lets through along the whole ray.

**In the globe's program it comes first**, before the ground and the air, although its light
goes through them. Light from in front of the air waits until the air is done, as two numbers:
that of the curtains, and the red glow. Light from behind the air stands in the place of the
ground, for a ray meets the one or the other. So nothing of the ground and the air has to be
kept while the program is on its way through the layer, and it keeps little itself: a phone's
GPU has few registers ([measured](#measured)).

## Out of an image

What few samples get wrong they get wrong along the ray. There is nothing to gain from more pixels: no
part of the model is finer than some 5 km, and from low orbit a phone's pixel sees 1 km of the farthest
curtains. So a picture first fills an image with fewer texels than it has pixels
(`atlas_globe::aurora`), and each of them gets as many samples as its ray needs. The globe's own program
does that, with everything off but the aurora. Then the program of the picture looks into it once.

It has a switch of its own (`Features::AURORA_IMAGE`, `--no-aurora-image`), and needs neither [the table of the air](atmosphere.md#the-table)
nor any air. Until 2026-12-25 it came only with the table, and so there was none in a picture without air, or where
[the ground has a surface](ground.md). Then a phone was seen that draws lights wrongly which every pixel works out
([drivers](../DRIVERS.md#known-of-phones-drivers)), and measured what that costs.

- **A texel is 10 km wide** where the farthest curtains are that can be seen: √(|o|² − 1) radii of the
  Earth and 1,211 km away. But it is never more than 10 pixels wide, and never less than 2.
- **From one sample to the next it is 0.7% of that distance**, on average: 10 km from the ground, 25 km
  from 400 km up, 99 km from 8,000. So from 400 km a ray that comes down steeply takes 10 of them, and one
  that passes the Earth up to 73 on each side of its lowest point. Six it always takes. They lie as
  described above, but not shifted: that would hide nothing any more.
- **Neither is a whole number**, so nothing leaps when a viewer climbs or takes another lens. The last
  of 20.3 samples is at the end of the way.
- **It is the same at every tier**, in motion and at rest. Nothing changes when a finger lets go, and for
  a whole flight there is one program for a picture with northern lights, and one that fills the image.
- **It is there where it is of use.** Where a pixel is wider than 9 km at the farthest curtains two of
  them are too wide for a texel, and every pixel works out its own aurora. (A pixel of the picture: whether there is an
  image does not change when [the world is drawn smaller](pace.md#a-smaller-world-enlarged) and enlarged.) A picture that is a radian
  high and has 2,340 rows has the image up to 14,500 km, one with 1,080 rows up to 4,300
  km, and one with 385 up to 390 km. On a phone the program looks through 35 degrees along the shorter side. With 1,080
  pixels there the image ends at 9,200 km, and its texels are two pixels wide from 3,400 km on.
  Without an aurora in the picture, or with
  the part off, there is no image either, no pass and no command, and the program does not know of it.
- **On PowerVR's GPUs it is there from everywhere** (`Features::AURORA_IMAGE_ALWAYS`, which `Engine::parts` puts on), with texels
  of two pixels from where there is none on others. From 40,000 km that shows: all of the lights are some hundred
  pixels wide there. A flight on a phone begins at 17,000 km with 13.8 km to a pixel, so its first picture by night
  comes about like that, and is most like the last row of the second table below. If such a GPU cannot make the image there are no
  lights, and nothing waits for any. (`--measure` has a line without the image,
  "aurora no lights image", which says what the image saves. On such a GPU that line is about noise, on purpose.)
- **In it is light in kilorayleighs**, as four half floats: of the curtains and of the red glow, in front
  of the air and behind it. The most there can be is 21,000 ([below](#when-it-is-drawn)), and a half
  float holds 65,504.
- **The edge of the Earth.** A pixel reads between four texels, and right above the edge some of these
  have their middle on the ground. So the light behind the edge goes on for a texel and a half in the
  image, as if there were no ground, and every pixel says itself whether it sees the ground or what is
  behind it. From 2 km up the ground is what it is without an aurora, bit for bit. In each row of pixels
  near the edge is 0.99 to 1.05 of the light that belongs there, and in the two rows that the edge
  goes through at least 0.91 of what they have together
  (`e2e_the_edge_of_the_earth_is_neither_lit_from_behind_nor_dark`, also from 300 and 2,000 km).

**How exact.** Against four rays a pixel, followed on the CPU in `f64` in steps of 2 km, in steps of an
8-bit display: single pixels / means of 4 x 4 / the worst mean of 8 x 8
(`e2e_an_aurora_out_of_an_image_is_what_many_rays_see`). There are 3,120 pixels to a radian here.

| | out of the image | tier 0 | tier 3 |
|---|---:|---:|---:|
| from 2 km, near the horizon | 0.6 / 0.6 / 2.7 | 3.8 / 2.9 / 15 | 1.4 / 0.7 / 3.0 |
| from 2 km, higher in the sky | 0.5 / 0.5 / 3.4 | 13.2 / 12.2 / 52 | 4.7 / 2.4 / 14 |
| the limb from 300 km | 3.5 / 3.3 / 19 | 22.7 / 16.7 / 66 | 7.2 / 5.9 / 28 |
| the limb from 2,000 km | 5.1 / 3.9 / 25 | 17.0 / 12.7 / 77 | 5.1 / 3.5 / 24 |

It has 1.001 to 1.017 of the light, and from the two places far away in the second table 1.05 and 1.09, of which nobody knows
yet how much is due to the choice of what is compared (only what shows light). Air hides much of what is near the horizon. Without any, and from farther away
(`e2e_an_aurora_without_air_is_what_many_rays_see`, `e2e_an_aurora_out_of_an_image_from_afar_is_nearly_what_many_rays_see`):

| without air | out of the image | tier 0 | tier 3 |
|---|---:|---:|---:|
| from 2 km, near the horizon | 4.3 / 3.6 / 12 | 13.6 / 9.8 / 33 | 4.6 / 2.6 / 10 |
| from 2 km, higher in the sky | 0.7 / 0.7 / 3.6 | 14.1 / 10.7 / 41 | 4.9 / 3.5 / 14 |
| the limb from 300 km | 5.3 / 4.9 / 18 | 28.5 / 20.9 / 100 | 7.7 / 6.0 / 27 |
| the limb from 2,000 km | 4.2 / 3.6 / 13 | 20.1 / 14.8 / 80 | 6.2 / 4.4 / 26 |
| from 17,000 km | 8.8 / 5.1 / 13 | 11.9 / 7.0 / 41 | 2.7 / 1.1 / 3.9 |
| from 40,000 km, where only PowerVR's GPUs have an image | 16.5 / 7.4 / 23 | 12.7 / 4.6 / 11 | 3.8 / 1.0 / 2.9 |

Where the image ends the picture changes at once, from the image to tier
0 by 1.2 times as much as from there to tier 3
(`e2e_the_end_of_the_image_is_no_more_than_a_change_of_tier`).

**In motion.** From one picture to the next it is off by something else, and that flickers. Here somebody
climbs from 50 to 2,500 km, or takes a lens from a third to six times the angle of a
phone's, by 1.5% from each picture to the next. What a picture changes by, less what it changes by with 256
samples in every pixel, single pixels / means of 4 x 4:

| | out of the image | tier 0 | tier 3 |
|---|---:|---:|---:|
| a climb | 1.6 / 1.4 | 9.9 / 3.4 | 5.9 / 0.9 |
| another lens | 1.9 / 1.6 | 4.5 / 1.5 | 2.4 / 0.6 |

No picture changes by more than 1.4 times what those around it do, though the number of texels and of samples is
another one in each, and no pixel of a climb changes by more than it should at most
(`e2e_no_northern_light_leaps_as_a_viewer_climbs`, `…_as_the_lens_changes`).

**What it costs.** Numbers that are worked out for a pixel of a phone's picture (1080 x 2340, a radian high), if it were
full of northern lights: for a ray 92, for each of its two sides 220, and for each sample 505, over all texels and divided by the
number of pixels. Reading the image takes 44 more, and one look.

| | straight down: image | tier 0 | tier 3 | level with the horizon: image | tier 0 | tier 3 |
|---|---:|---:|---:|---:|---:|---:|
| from 2 km | | | | 214 | 1,528 | 5,064 |
| 400 km | 151 | 3,057 | 10,127 | 362 | 2,645 | 9,008 |
| 2,000 km | 339 | 3,057 | 10,127 | 386 | 1,877 | 6,296 |
| 8,000 km | 1,136 | 3,081 | 10,269 | 614 | 1,668 | 5,557 |
| 12,000 km | 847 | 2,398 | 7,995 | 570 | 1,645 | 5,474 |

On the [first phone](../PHONES.md#what-the-first-phone-said) that this engine ran on a millisecond was enough for some 820
million of such numbers. By that northern lights take it 8 ms at tier 0 in a picture from 400 km that is level with the
horizon, and out of the image one. (That is reckoned.) By what
[Mesa's compilers](../PHONES.md#what-compilers-say) make of the programs a pixel takes 43.9 cycles of a Mali-G52 and 13.4
of a G610 where it looks into the image, and 70.6 and 22.0 where it works out its own, with each loop counted once.

**Measured on a phone** with a PowerVR DXT-48-1536, a picture of 1080 x 2404 from 400 km that is level with the horizon
([all its times](../PHONES.md#what-the-second-phone-said-the-next-day)): northern lights take 2.3 to 2.7 ms of the GPU's time out of the image. Where every pixel
works them out they take 7.8, 10.3, 13.9 and 24.6 ms at the four tiers. (That is with the air off, less what the same picture takes without lights.)

## Quality tiers

They hold where every pixel works out its own aurora: from very far away, and where the image is turned off.

Samples on each side of the ray's lowest point, and the error against 512 samples:
root mean square over everything that is not black, in steps of an 8-bit display, 5
pictures of 480 x 300 per place. "4 x 4" is the error of the mean of 16 pixels, about
what an eye sees that does not make out single pixels.

| | tier 0 | tier 1 | tier 2 | tier 3 |
|---|---|---|---|---|
| samples | 4 | 6 | 9 | 18 |
| ground, pixel / 4 x 4 | 19.2 / 12.5 | 13.7 / 9.6 | 9.0 / 6.9 | 4.2 / 3.1 |
| aircraft | 28.2 / 21.4 | 20.6 / 16.2 | 15.7 / 11.8 | 8.0 / 6.1 |
| inside the layer | 9.5 / 5.5 | 7.8 / 4.3 | 6.6 / 4.1 | 3.9 / 2.1 |
| limb from low orbit | 25.9 / 18.3 | 19.3 / 14.9 | 15.1 / 12.4 | 9.1 / 7.3 |
| low orbit | 18.0 / 12.2 | 13.3 / 8.8 | 9.8 / 6.3 | 5.1 / 3.0 |
| high orbit | 7.4 / 3.3 | 4.4 / 1.9 | 2.7 / 1.1 | 1.1 / 0.4 |
| far away | 4.2 / 1.2 | 2.1 / 0.5 | 1.2 / 0.3 | 0.4 / 0.1 |
| share of the light, all places | 0.99 to 1.08 | 1.00 to 1.04 | 1.00 to 1.03 | 1.00 to 1.01 |

`e2e_every_tier_of_the_aurora_is_as_exact_as_documented` holds these numbers,
with 10% to spare, and prints them with `--nocapture`.

**Against exact rays.** 512 samples are the best that the program can do, not the
truth. The truth is what many rays through a pixel see on average: here 36, followed
on the CPU in `f64`, in 320 blocks of 4 x 4 pixels from four views each.

| | tier 0 | tier 1 | tier 2 | tier 3 |
|---|---|---|---|---|
| high orbit, pixels of 3 to 18 km and more | 8.2 / 4.1 | 5.3 / 2.6 | 3.7 / 1.8 | 2.1 / 0.9 |
| from 15 000 to 25 000 km, pixels of 36 to 61 km | 5.3 / 1.2 | 5.1 / 1.1 | 5.1 / 1.1 | 5.1 / 1.1 |

With 512 samples it was off by 0.5 / 0.3 at the limb, 1.5 / 0.5 in low orbit and 1.3 /
0.4 in high orbit: there the program is right, and what the tiers are off by is what
they save. From far away 5 steps stay whatever the tier. A pixel there covers several
folds of a curtain, and the program knows only how steep they are on average
(`e2e_aurora_from_far_away_is_what_many_rays_see`).

**From the Moon and beyond**, through lenses that are long enough: seen from the side from
60, 157 and 600 radii it gives 0.996 to 1.002 of its light, and at most 0.8% of that in
other rows than it should. Until ways along a ray were counted from its place nearest to
the Earth's centre ([globe](globe.md)) a quarter was in other rows from 600 radii
(`e2e_aurora_is_as_tall_from_the_moon`).

**In motion** the grain stays on the screen while the sky moves past, so a place shows
another error in every picture. Here the camera turns by a pixel per picture. Four
views each from the ground, an aircraft and low orbit, there also of the limb, all
together:

| | tier 0 | tier 1 | tier 2 | tier 3 |
|---|---|---|---|---|
| change from one picture to the next, pixel / 4 x 4 | 28.6 / 2.3 | 19.0 / 1.6 | 15.1 / 1.2 | 9.7 / 0.7 |
| error of one picture | 24.2 / 17.2 | 18.9 / 15.0 | 15.5 / 12.9 | 8.7 / 6.7 |
| error of the mean of four, for an eye that follows the turn | 18.5 / 17.1 | 15.8 / 14.9 | 13.4 / 12.8 | 7.1 / 6.7 |

Single pixels flicker, as the grain of a film does. A few of them together hardly do,
and what one sees over four pictures (67 ms at 60 a second) is 14% to 24% closer to the
truth than any one of them (`e2e_grain_of_the_aurora_averages_out_as_the_camera_turns`).

## Budget

- **Out of an image**: one pass, one draw of 3 vertices and 80 bytes more per picture
  (`e2e_an_image_of_the_aurora_costs_what_it_says`). The image has room for a texel for 2 x 2 pixels,
  of 8 bytes: 5 MB for a picture of 1080 x 2340. It is made with the first aurora in sight, and goes when
  the picture gets another size. A frame allocates nothing. When [the world is drawn smaller](pace.md#a-smaller-world-enlarged) the
  image stays as large as the picture needs it, and only as much of it is drawn on as the smaller world needs
  (`e2e_a_smaller_world_has_its_northern_lights_out_of_the_same_image`). If it went by the world, every other scale would make
  another image, in the middle of a flight. At half the width and height a quarter of it would do: of the 5 MB 3.8 are not
  touched then. If there is no memory for it a picture comes all
  the same (`e2e_an_image_of_the_aurora_that_fails_anywhere_leaves_nothing_behind`): every pixel works out its own, and on
  PowerVR's GPUs there are no lights. With another size or another surface the program asks for it anew. It cannot tell
  whether it was this image or a table of the air that failed, and does without both until then.
- **Without**: no pass, no draw, no texture, no memory of its own, no byte more per frame. Kp
  and time share the one float of the 80-byte block that was unused
  (`pack_sky`), Kp in tenths and the time in 1/128 s.
- Three more specialization constants: on or off, the number of samples, and what the image is to the
  program. Off, neither the packet nor the program knows of the sky, and the packet of a still
  picture does not change.
- Instructions that can run, per `e2e_the_gpu_program_stays_within_its_budget`:
  637 alone, 1,273 with everything else on (713 without it). What fills the image has 631, and a picture
  that reads it 24 more than one without an aurora.
- Numbers that it keeps at a time, per `e2e_no_program_keeps_more_than_a_phone_has_room_for`:
  54 alone, 56 with everything else on, 54 in what fills the image, and 32 in what reads it with everything else on.
- Up to 3 µs per frame on the CPU, to find out whether it would show (below).

## When it is drawn

Only when it would show. The frame builder (`atlas_engine::build_frame_under`)
asks `atlas_globe::look::aurora_in_sight` and leaves the part out otherwise, as if
it were off: the packet is the same, byte for byte. When this was built, a frame
with the oval out of view took 134 ms of CPU time on SwiftShader without it, and 60
with it.

- **Out of view** (`oval_in_view`). Balls with a radius of 320 km cover all places
  where the light of the two ovals can be, at any time of the day. If none of them
  touches the picture above the horizon, there is no aurora in it: "no" is certain.
  "Yes" is also said where an oval only comes within some 300 km of the picture. It
  takes 0.1 µs where an oval is in view and up to 3 µs where none is.
  `e2e_no_place_with_an_aurora_is_overlooked` aims pictures, some only a tenth of a
  degree wide, at 100 000 places with light in them, half of them the outermost there
  are, and half of those seen just over the edge of the Earth.
  `e2e_no_aurora_is_overlooked_from_anywhere` holds the answer against what the
  GPU draws in 1800 views from the ground to the Moon: 773 show an aurora, 1038 are
  suspected to.
- **Too faint** (`aurora_shows`). What counts is the brightest point there can be:
  240 times an average stretch of the oval seen from below. It gets so bright where
  a line of sight follows a curtain along the edge of the Earth; two searches through
  36 000 and 58 000 views, and from the best of them uphill, found 228 and 211. An SDR
  picture leaves the aurora out if that point would change it by less than half a
  step, even where steps are finest: at a hundredth of white, where the tone curve
  and sRGB together rise 6.4 times as fast as the light. HDR10 and linear output do so
  below 0.004 cd/m²: curtains overhead are then as dark as what the best displays
  show as black, 0.0005 cd/m²
  ([VESA DisplayHDR True Black](https://displayhdr.org/performance-criteria-cts1-1/)).
  So by day it costs nothing, but for storms in HDR10 and linear output (Kp 5.8 and
  more) and in SDR of 10 bits (Kp 8.2).

  At dusk it is often drawn for nothing. Of 150 pictures each with an oval in them, at
  Kp 3 and with the sun 4, 5 and 6 degrees down, 57, 90 and 121 have it drawn, and 57,
  71 and 70 change at all, 2, 3 and 7 of them by more than one step of 255. None that
  does is left out.

A window asks the same question, and sleeps when there is nothing that moves:

- **Exposure.** It follows the light as eyes do, up to 1 000 000 in the dark
  ([window](window.md#exposure)).
- **How often.** Over a camera at rest, 15 times a second. Between two such
  pictures, from the ground and from low orbit, 0.05% of the values change by more
  than 2 of 255 steps at Kp 3, 0.5% at Kp 6 and 0.8% at Kp 9, and in no pair of 36
  more than 1.6%.

## Measured

CPU time per frame in ms on SwiftShader, summed over all cores, 960 x 600,
without the atmosphere, smallest of four runs. It ranks the tiers; it says
nothing about a GPU. SwiftShader goes through the code of what is skipped, without
effect, where a GPU jumps over it: about 50 ms of every number but "off".

| | off | tier 0 | tier 1 | tier 2 | tier 3 |
|---|---:|---:|---:|---:|---:|
| ground | 16 | 147 | 168 | 198 | 287 |
| aircraft | 16 | 150 | 171 | 204 | 299 |
| inside the layer | 16 | 161 | 188 | 225 | 339 |
| limb from low orbit | 16 | 228 | 281 | 361 | 595 |
| low orbit | 16 | 124 | 142 | 167 | 243 |
| high orbit | 16 | 119 | 128 | 141 | 182 |
| far away | 16 | 79 | 82 | 87 | 101 |

These numbers are from before the change that is described next, which took 0% to 2%
more.

**What a pixel sees** (5 above) replaced height profiles that were wider by up to 40 km
around the one ray; a ray that missed the layer showed nothing. Along the edge of the
Earth, with the rows of the picture in four positions, against many exact rays:

| a pixel is | light in the wrong rows | now | light in all | now |
|---|---|---|---|---|
| 10 km high | 0.9% to 1.1% | 0.3% | 1.00 | 1.00 |
| 20 km | 1.8% to 2.8% | 0.1% to 0.3% | 1.00 | 1.00 |
| 31 km | 2.5% to 6.2% | 0.4% to 0.6% | 0.99 to 1.01 | 1.00 |
| 51 km | 6% to 20% | 0.3% to 1.2% | 0.92 to 1.11 | 0.99 to 1.01 |
| 102 km | 9% to 85% | 0.6% to 1.8% | 0.42 to 1.77 | 0.99 to 1.01 |
| 205 km | 53% to 263% | 0.4% to 2.2% | 0.02 to 3.63 | 0.99 to 1.02 |

A picture of the whole Earth, 1080 pixels high, has pixels of 12 km and more; one of
an Earth 60 pixels high has the last. The aurora of a small Earth flickered as it
moved, and does not now (`e2e_aurora_is_as_tall_from_far_away`). The error of whole
pictures from 15 000 to 25 000 km fell from 6.4 / 1.8 to 5.1 / 1.1, and is the same as
before from nearer by.

**The way the samples are placed, and what counts within a step** (2 and 3 above)
replaced an older scheme with 4, 7, 12 and 24 samples, which spread them by squares,
whatever the heights. It treated rays that pass below the layer and those that do not
in different ways. The same 8 pictures per place, error of a pixel / of 4 x 4 pixels:

| | tier 0 | tier 1 | tier 2 | tier 3 |
|---|---|---|---|---|
| samples | 4, now 4 | 7, now 6 | 12, now 9 | 24, now 18 |
| ground | 13.7 / 8.7, now 11.9 / 7.8 | 9.1 / 6.4, now 8.4 / 5.9 | 6.0 / 4.4, now 5.5 / 4.2 | 2.6 / 1.9, now 2.5 / 1.9 |
| aircraft | 28.4 / 20.1, now 24.4 / 16.8 | 21.1 / 15.4, now 17.9 / 13.2 | 14.1 / 10.8, now 12.9 / 9.9 | 8.6 / 6.5, now 7.7 / 5.7 |
| inside the layer | 15.8 / 10.8, now 12.4 / 8.8 | 11.4 / 8.0, now 9.7 / 6.9 | 8.3 / 5.9, now 7.4 / 5.2 | 5.1 / 3.4, now 4.2 / 2.8 |
| limb from low orbit | 46.2 / 31.9, now 21.9 / 11.6 | 25.3 / 11.6, now 14.8 / 8.3 | 15.7 / 7.3, now 10.0 / 6.1 | 8.9 / 4.9, now 4.4 / 2.6 |
| low orbit | 23.0 / 16.3, now 15.2 / 10.4 | 15.2 / 10.3, now 11.0 / 7.6 | 9.8 / 6.6, now 8.1 / 5.4 | 5.3 / 3.3, now 4.3 / 2.7 |
| high orbit | 19.9 / 11.7, now 13.0 / 7.1 | 12.1 / 6.8, now 8.6 / 4.7 | 7.2 / 3.8, now 6.0 / 3.1 | 3.7 / 1.9, now 3.0 / 1.4 |
| far away | 7.1 / 1.6, now 4.1 / 1.0 | 3.3 / 0.8, now 2.1 / 0.5 | 1.4 / 0.3, now 1.2 / 0.3 | 0.5 / 0.1, now 0.5 / 0.1 |
| CPU time, all but the limb | +7% to +22% | +6% to +18% | +1% to +12% | -4% to +11% |
| CPU time, the limb | +48% | +40% | +31% | +30% |

Fewer samples now give less error, but each is dearer: the curtains lean along the
field lines, and a step looks at both halves of the way through a curtain. Along the
limb a ray that stays inside the layer takes its samples on both sides of its lowest
point, like any other. The older scheme gave it half as many, had up to 46% too much
light there at tier 0, and drew a line along the whole edge of the Earth, at 80 km,
where the light jumped by 9%. Now it changes by less than 3% there, no more than
elsewhere, and is at most 5.3% too bright, at 78 km in tier 0
(`e2e_aurora_has_no_seam_along_the_limb`, 60 places).

**Few registers** (2026-12-24). In a phone's GPU numbers that are worked with are kept in
registers, of which there are few. The program kept 74 of them at a time with an aurora, and a
Mali has room for some 60. By [compilers for such GPUs](../PHONES.md#what-compilers-say) it wrote
62 to 85 of them to memory in every pixel, and read them again. Now the aurora comes before the
ground and the air instead of after them; light is two numbers, not two colours; and what takes
a step or two to work out is worked out again wherever it is needed, as how deep the folds are is
at every sample. What compilers say of tier 0 to tier 3:

| | before | now |
|---|---:|---:|
| numbers at a time | 74 | 55 |
| Mali-G52, cycles for a pixel | 148 at each tier | 49.3 to 60.0 |
| Mali-G610, cycles for a pixel | 186 to 190 | 15.2 to 18.9 |
| on both, numbers written to memory and read again | 62 to 85, 88 to 107 | 0, 0 |
| Adreno 618, instructions; pixels at work side by side | 1,991 to 2,240; 640 | 2,017 to 2,261; 768 |
| Adreno 730, the same | 1,774 to 2,035; 640 | 1,774 to 2,019; 768 |

The pictures are the same: of 384 at night, from the ground to the Moon, 0.02% of the values
differ, by one step of 255. SwiftShader, which has registers and memory of another kind, takes as
long as before: 0.6% more on average over 36 kinds of pictures, and the measurement is as rough
as that.

## Tried and rejected

Each on the version of the part that was there at the time. The numbers compare with
that one only.

| idea | result |
|------|--------|
| the light at the samples instead of its mean between them (first version) | needs about three times the samples for the same error |
| samples spread evenly | 30% to 60% more error |
| samples placed exactly by the share of the light below them, by two logarithms each | 4% to 11% less error with 6 samples, 7% to 22% with 10, and a quarter more time |
| one more sample where a step crosses a curtain | 5% to 16% less error with 4 or 6 samples, up to 13% of the light lost, costs more than more samples |
| one mean over all heights of a step instead of one for each half | 14% too much light along the limb with 4 samples instead of 3% |
| heights between two samples on a straight line, as over a flat Earth | 12 instructions less and the same errors, but up to 12% too much light along the limb with 4 samples, and a line there |
| fading out folds that a step cannot resolve | 3% to 40% more error |
| blurring the curtain by them instead | up to 14% less error per pixel, up to 40% more over 4 x 4 pixels |
| the same, only for folds clearly shorter than a step | up to 14% less per pixel, from 9% less to 5% more over 4 x 4, and more work in every step |
| sines for the waves, with the angle first brought back to between −π and π | the same look, 5% to 6% more time than parabolas |
| the loop written out twice, once for each side of the lowest point | 547 instructions instead of 463, the same time |
| a 4 x 4 ordered pattern for the shift | the same errors as the noise |
| no shift | nothing flickers when the camera turns, but every place keeps its error: for an eye that follows, 10% to 100% more per pixel and 2% to 42% more over 4 x 4. In a still picture false shapes with sharp edges |
| half of the shift | 12% to 29% less flicker of single pixels, 3% to 50% more error for an eye that follows |
| a shift that is fixed to the sky: three waves across it, 3 to 6 pixels long | no flicker, the same error over 4 x 4 pixels, 12% to 100% more per pixel for an eye that follows, and visibly coarser grain in a still picture. Fixed to the sky in cells of a pixel it flickers again, up to a sixth as much |
| how steep the folds are at every sample, instead of on average | 20% less error from far away, the same from nearer by, 1% to 2% more time everywhere |
| widening each half of the way through a curtain by the pixel, exactly | the same errors, 3% to 6% more time |
| samples that begin lower by half of the pixel's height, however small it is | up to 9% more error in orbit |
| fading rays only for the part of the way inside the curtain | the same errors within 2%, one instruction more |
| always taking the light from the nearest curtain, also where a step crosses several | three instructions less and the same errors, but 2% less light at tier 0 along the limb |
| taking the angle around the pole as it comes, with its leap of a whole turn at magnetic noon | one instruction less, but 32% to 80% more error where a ray crosses noon, as over Svalbard at midday in December (`e2e_aurora_has_no_seam_at_magnetic_noon`) |
| leaving the loop as soon as no light can follow | no gain on SwiftShader |
| keeping how deep the folds are, instead of working it out at every sample | 58 numbers at a time instead of 55, which leaves 2 of room instead of 5, and on an Adreno 618 640 pixels at work side by side instead of 768. Only SwiftShader is faster with it, by 2.8%: a Mali takes the same cycles |
| the aurora after the ground and the air, as before, but keeping as little itself | 57 numbers at a time: the air has to keep what the aurora needs after it |
| the waves of the folds one after another, instead of four side by side | no number less, and 45 instructions more in the program |
| how wide a pixel makes curtains and rays, worked out again at every step | 2 numbers less without the air and as many with it, which is where most are kept now |

About half of the error that is left comes from the two finest folds, with 67 and 251
waves around the pole: without them it would be 13% to 72% smaller.

## Known flaws

- **Not a forecast.** The oval is a statistical one and Kp is what the program is
  told, as a number (`--aurora`), as an answer of GFZ that somebody has fetched
  (`--kp`), or by [asking GFZ](ask.md), if somebody has turned that on: one number for the
  whole Earth and three hours.
- **From space it looks drawn.** Five to eight curtains stand 2.2° apart all the way
  around the pole, and all fold alike. A real oval has fewer, uneven arcs that begin
  and end, with a faint glow between them. From the ground, where one or two are in
  view, it does not show.
- **It lights nothing.** Snow, sea, haze and clouds stay dark under the brightest
  storm.
- **It is sometimes computed for nothing**: at dusk, when an oval is just outside the
  picture, and by day during a storm in outputs that are finer than SDR of 8 bits,
  when nobody sees such faint light next to a bright picture.
- **With the four samples of tier 0 single pixels are brighter than anything there
  is**, up to 383 times an average stretch where 228 is the most. When the aurora
  begins to be drawn, they may change by one step at once.
- **It is always in colour.** People see faint auroras in grey; the exposure here
  is that of a camera.
- **Out of the image folds melt a little** at the limb, where many stand behind each other: seen from low orbit
  it is off by some 3.5 steps there, and texels half as wide would take four times the work.
- **From far away the image is less sharp than what every pixel could work out at the best tier.** Its texels are two pixels wide
  there, and from 5,000 km up it is off by 7 to 9 steps, single pixels (tier 0 by 10 to 12, tier 3 by 2.5). It is there all the same for as
  long as a pixel sees less than 9 km, in motion and at rest. PowerVR's GPUs have it from beyond that, too, and from
  40,000 km it is off by 16 steps (tier 0 by 13).
- **Where the image ends** ([above](#out-of-an-image)) the picture changes at once, as with a change of tier, and
  from there on it goes by the tier again.
- **Grain at the lowest tiers**, where every pixel works out its own, most of all at the limb seen from low orbit,
  where a sight line runs through the layer for up to 3600 km and a step is
  longer than the folds. A change of tier shows there. When the camera turns, single
  pixels flicker with it (numbers [above](#quality-tiers)); how that looks at few
  pictures a second or on a large screen has not been judged by eyes. Of pictures of
  a small piece of the limb, 1.7 degrees wide, nine in ten have between 0.8 and 1.8
  times the light they should have at tier 0, and between 0.83 and 1.16 at tier 3.
  Only on average over many places is it right.
- **From far away single pixels are off by 5 steps at every tier**, means of 4 x 4 by
  one: where a curtain lies within a pixel of 36 km or more is known on average only.
- The exposure is estimated from where the sun stands, not measured in the
  picture ([window](window.md#known-flaws)). Something small and bright that is not at
  the edge of the Earth would be missed.
- The first aurora of a flight compiles its program on the render thread: a
  hitch. Out of an image it compiles two, one after the other, and later no more: not with another tier.
- The two spheres that bound the layer are spheres in unit space: 80 and 330 km
  at the equator, 0.27 and 1.1 km less at the poles. The height within the layer is
  geodetic.
- The atmosphere dims the aurora by the transmittance of the whole ray, also for a
  camera between 80 and 100 km up, which is inside both. The air there is too
  thin to matter.
- Accuracy and cost are known for SwiftShader only. HDR output has been compared
  with numbers, never seen on a display.
