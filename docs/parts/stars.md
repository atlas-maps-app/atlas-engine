# Stars

The stars that eyes can see from a dark place: 5,945 of them, where they stand, as bright as they are, and in their
colours. ([Some doubles](#known-flaws) are missing, or have too little light.) The part is `Features::STARS` (not one
of `Features::ALL`). The program has it on, with the stars in `assets/stars.lights`; `--stars FILE` takes others,
`--no-stars` and the key H switch it off. How a point of light is drawn, and why it has a glare, is said with
[the planets](planets.md#how-a-point-of-light-is-drawn). Here is where so many of them come from, how one draw is
enough for all, and what a night looks like.

## Where they come from

From the list of [Sky Map (Stardroid)](https://github.com/sky-map-team/stardroid), Copyright (c) 2026 Penterakt LLC,
GPL-3.0-or-later (`stardroid-v2/source-data/stars.csv`, as of commit 6210669a651093faad16f9a3a7817c9b55af70a6,
2026-12-15). What is made of it here is under the same licence ([assets/stars.txt](../../assets/stars.txt)). The list
goes back to the Yale Bright Star Catalogue, 5th revised edition, by D. Hoffleit and W. H. Warren Jr.

It has 6,004 stars down to magnitude 6.16: where each is by the Earth's equator of the year 2000, how bright it
is through the filter V, and, but for 135 of them, its colour index B - V. `cargo run -p xtask -- stars stars.csv`
reads it through [the gate](gate.md), which takes exactly such a list, and makes the file that ships. With
`--check` it proves that the file in the repository is what comes out.

**What eyes do not tell apart is one star.** The list has the halves of some double stars, and 95 of its places are
known only roughly: to a hundredth of an hour, which is up to 4.5' off. Most of those are halves of others. Of
all that shines on a pixel the brightest remains here, so two halves would be as bright as one. This is the rule,
and it has no exceptions:

- two that are closer than 1' are one, and closer than 5' if the place of one of them is known only roughly;
- it has the light of both. It stands in the middle of that light, but a rough place says nothing beside one that
  is known well. Its colour is mixed in the same way out of those that are known;
- those that are known well come first, the brightest of them first, and each joins the one that is closest.

That made 58 stars out of 117. 42 of them have a half with a rough place. 50 are as bright as the Yale
catalogue says that both are together, to a tenth of a magnitude. The other eight, with its magnitude in brackets:
γ Virginis 2.74 (2.91; [2.74 elsewhere](https://en.wikipedia.org/wiki/Gamma_Virginis)), θ Orionis 3.83 (4.10),
α Comae 4.32 (4.47), HR 2764 4.52 (4.79), 16 and 17 Draconis 4.52 (4.37), ε Equulei 4.52 (5.23), 104 Tauri 4.90
(5.00), μ Draconis 4.93 (5.06). What the rule costs, and what the list lacks, is [below](#known-flaws).

**How many there are.** The Yale catalogue has 5,080 stars down to magnitude 6.0, this list has 5,063. Brighter
than each magnitude from 1 to 6 are 15, 48, 172, 518, 1,610 and 4,963 of ours; [counted by
others](https://en.wikipedia.org/wiki/Apparent_magnitude) they are 15, 48, 171, 513, 1,602 and 4,800.

**Their colours** are those of bodies that glow, by their colour index, beside one that has the sun's: the same as
for the planets, worked out from Planck's spectra by the assembler. Real stars are not quite such bodies.
Held against colours that were worked out from models of their atmospheres ([J.-V. Harre and R. Heller,
2021](https://arxiv.org/abs/2101.06254)) ours are within 9% in red, 2% in green and 22% in blue. A star of which
nobody has said the colour is as white as the sun.

**Where they are by now.** The sky seems to turn once a day, and the axis of the Earth goes round among the stars
once in 26,000 years, a third of a degree since the year 2000. `atlas_geo::stars::to_ecef` has both in one
quaternion. Against all terms that J. Lieske and others gave in 1977 it is within 0.12" from 1950 to 2050, and within
0.48" from 1900 to 2100. Against what is in use today (IAU 2006, with the sidereal time that belongs to it) it is
within 0.18" from 1950 to 2050. The time of clocks (UTC) is taken for that of the Earth's turning (UT1): up to 0.9 s,
which is 13.5".

## The file

`assets/stars.lights` has 47,576 bytes: 8 for each star, 12 before them and a checksum behind. The brightest come
first. A star is where it is, in steps that put it up to 0.22" beside its place, its magnitude in hundredths,
and its red and blue in 32 and 64 steps. How much green it has follows from its magnitude, so a colour that is
rounded does not make a star brighter; it is up to 3, 2 and 2 hundredths off in red, green and blue. Whatever the
bits of a star are, they are a star. So what [the gate](gate.md) looks at is the order, the number of them, the
checksum, and whether all together are a sky (`crates/atlas_gate/src/stars.rs`).

**A file could ask for too much.** What is brighter than white has a glare around it, of up to 49,000 pixels on an
ordinary screen. If a file could have 65,536 stars as bright as magnitude -2, all in one place, they would fill a
picture of 45° 460 times and one of 10° 3,500 times. So there may be 16,384 stars. All together have no more light than
175 of magnitude 0, twice as much as ours. And no more than 64 are in one place, a cube of a tenth in a sky of
radius 1; of ours up to 21 are. This is the most that is left, whatever a file has in it and wherever one looks, by
night, in full pictures (worked out, and an upper bound):

| picture | 90° | 45° | 10° | 1° |
|---|---:|---:|---:|---:|
| 1280 x 720 | 0.5 | 0.7 | 5.3 | 24 |
| 3840 x 2160, two pixels that look like one | 0.2 | 0.5 | 3.3 | 5 |
| 2400 x 1080, three | 0.6 | 0.8 | 5.6 | 39 |
| 1080 x 2400, three | 0.8 | 1.8 | 13 | 39 |

With the light alone it would be 280 pictures through a lens of 1°. Our own stars fill [a few hundredths](#measured) of
one.

In memory (`atlas_geo::stars::Stars`) a star has 16 bytes, as the GPU reads them: three numbers that are the
direction to it, as long as it is bright, and its colour. That is once 95,120 bytes for the GPU and once for the
program.

## How they are drawn

With one packet, whether there are ten or 5,945. It is the globe's own program once more, as for a
planet, and the draw has three vertices for each star. The vertex stage reads the star from a buffer, turns it, and
makes the triangle around it that is just large enough for its light. [What is not seen has no
triangle](planets.md#how-a-point-of-light-is-drawn): neither a star behind the viewer or the Earth, nor one of which the air
leaves too little. The fragment stage does not know that these are stars.

- **What is sent for them** are 16 bytes: how the sky is turned. (They are a quaternion. How long it is says how
  fine the screen is.) So a sky that goes round costs no more than one that stands still.
- **Those that can be seen are the first ones**, because the brightest come first. How many these are at this
  exposure the frame builder looks up in as many steps as the number of stars has bits. By day there are none, and
  no draw.
- **They do not cut each other, or the planets**, and it does not matter which is drawn first: on every pixel the
  brightest remains.
- **Their buffer is in descriptor set 1.** In set 0 is the land, as before, so the globe's program finds both, and
  the land knows nothing of stars.

## What a night looks like

What is right here is what eyes see at a dark place, and how much light arrives is never changed for it: a star has
as many photons as it has in reality, and [how open the eyes are](window.md#exposure) follows from all the light
around them. What that comes to, for a picture of 45° in 720 lines on a screen whose white has 200 cd/m²,
45° up and away from the sun; how faint a star eyes see is from [A. Crumey, 2014](https://ar5iv.labs.arxiv.org/html/1405.4209)
(equations 32 and 33, with a field factor of 2 and the natural light of the night sky, 0.0002 cd/m²). The last column
asks the same equations about who looks at the screen: how faint a star may be so that eyes see on it what the star's
pixels have more than the sky's, beside the light of that sky on the screen and of its black, 0.5 cd/m²:

| the sun | exposure | the sky, cd/m² | eyes see stars down to | the picture has them down to |
|---|---:|---:|---:|---:|
| 20° up | 1 | 900 | -2.2 | -5.8 |
| on the horizon | 7 | 176 | -0.8 | -3.8 |
| 4° below | 94 | 11 | 1.5 | -0.9 |
| 6° below | 813 | 0.90 | 3.4 | 1.5 |
| 8° below | 13,596 | 0.031 | 4.8 | 4.7 |
| 9° below | 44,996 | 0.0025 | 5.2 | 5.9 |
| 10° below | 99,446 | 0 | 6.2 | 6.6: all of them |
| 14° and more | 1,000,000 | 0 | 6.2 | 9.1 |
| the same with a full Moon 50° up | 200,947 | 0.003 to 0.005 | 5.1 | 7.5 |

So no star is there by day, the first come out at the end of [civil
twilight](https://en.wikipedia.org/wiki/Twilight), and soon all are there. Where the picture is another one than what
eyes see:

- **It has more of them under the Moon.** Eyes lose the faint ones in moonlight, a screen does not.
- **Dusk is over sooner**, as the sky has no light but what comes to the air straight from the sun
  ([atmosphere.md](atmosphere.md#known-flaws)): all stars are out when the sun is 10° below the horizon, in reality at
  14° to 18°.
- **The night sky itself is black.** In reality there is some light in it, and the Milky Way.
- **They do not twinkle.**

The [picture in the README](../images/stars_bear.png) has the Great Bear low in the north, over northern lights as they are at a
Kp of 2.5, from 3 km above the west of Scotland on 2026-10-10 at 23:26 UTC:

```
atlas --size 960x540 --tier 3 --lat 57.7 --lon -5.6 --alt 3000 --heading 3 --pitch 16 --fov 44 \
      --time 1791674760 --exposure 1000000 --aurora 2.5 --no-names --out stars_bear.png
```

## Budget

- Nothing when it is off or when there are no stars: no buffer, no program, no byte, and every word that the driver
  hears is the one that it hears without them.
- When it is on: 95,120 bytes of the GPU's memory, and five objects for them (six with land). For the globe 48
  bytes more of push constants, as with planets. At night one draw with 128 bytes and three vertices for each star that
  can be seen. No pass, no texture. One more specialization constant.
- The fragment shader has not an instruction more than for planets.
- On the CPU 0.2 µs for a picture, by day too: to turn the sky (33 ns), and to look up how many can be seen. Once,
  0.23 ms to read the file.
- The program had 6,792 bytes more with them (before it did without Rust's standard library), and there is a file
  of 47,576 bytes beside it.

## Measured

**How much of a picture is drawn a second time for them**: all pixels in their triangles, by night with eyes as
open as they get, in 400 pictures looking anywhere and in one of Orion.

| picture | stars in it | at most | of its pixels | at most | Orion |
|---|---:|---:|---:|---:|---:|
| 45° in 1280 x 720 | 431 | 746 | 2.3% | 4.5% | 3.8% |
| 45° in 1920 x 1080 | | | 1.6% | 3.3% | 2.7% |
| the same in HDR | | | 2.0% | 3.9% | 3.1% |
| 45° in 2560 x 1440, two pixels that look like one | | | 1.7% | 3.3% | 2.8% |
| 45° in 2400 x 1080, three | | | 3.2% | 6.4% | 4.9% |
| 100° in 1280 x 720 | 1,446 | | 4.7% | 6.4% | |
| 10° in 1280 x 720 | | | 1.4% | 6.8% | |

Without the glare that would be 1.7% in the first and 0.8% in the second.

**How long a picture takes** with everything on, and without Moon, planets and stars. CPU time in ms on SwiftShader,
summed over all cores, 1280 x 720, tier 1, 6 km up and much sky, the smallest of three runs beside other work. It
says nothing about a GPU:

| | without | with |
|---|---:|---:|
| by day | 332 | 363 |
| by night, with northern lights, the Moon has set | 603 | 681 |
| by night, full Moon | 240 | 383 |

By full Moon nearly all of that is [moonlight in the air](moon.md#measured), which had no light at all before.

**How steady they are.** Of a star that wanders over the pixels at 45° in 720 lines, on a screen of 8 bits, all light
that the screen gives off for it stays within 2.4% of its mean, for every magnitude from -2 to 6. With a bell of half
a pixel and no glare it was up to 13.9%. On a screen with two pixels for one it is 0.5% (1.0% without the glare).

**`atlas_geo::stars::to_ecef`** is within 0.112" of all terms from 1950 to 2050, and within 0.468" from 1900 to 2100;
within 0.173" of those of IAU 2006 from 1950 to 2050.

## What the tests prove

`crates/atlas_geo/tests/stars.rs`: how the sky is turned, against a published example (θ Persei in the year 2028, to
0.05") and against all terms at 20,000 moments and places; what is taken for a star, and that it comes out
as it went in.

`crates/atlas_gate/tests/{stars,star_list}.rs`: files and lists that are written there after their description come
out as they were, every rule of them is named when it is broken, whatever is cut off is missed, nothing is reserved
because a number asks for it, and a list with anything wrong in it does no harm. Sirius as often as there may be stars,
more light than a sky has, and too many in one place are refused, at the star with which it is too much.

`assembler/tests/stars.rs`: the rule for doubles at its edges, also for three that are one, the colours, and what the
steps of the file lose. And
what ships is the sky: the 25 brightest stars are within 80" of their published places and 0.06 of their
published magnitudes, the halves of doubles together, and have the colours of their index; six double stars are as
bright as both are together; the 26 brightest stars of Orion, the Plough, the Southern Cross and Cassiopeia are
within 5.5" of places that do not come from this list; and there are as many of each magnitude as others have
counted, within 4%.

`tests/e2e/tests/stars.rs`, about the picture:

- through lenses of 0.5° to 110°, on screens up to the finest, in years from 1950 to 2050, every pixel has the light of
  the stars that a second sky in `f64` puts there, and no other. That sky has all known terms of how the
  Earth's axis goes round;
- the Earth covers them pixel by pixel, from 2 m to 20,000 km up. Their glare lies over the ground until they set, and
  goes with them;
- on 2017 March 5 the Moon went over Aldebaran. It does so here, seen from New York, St. Louis, Denver and Seattle,
  within two or three minutes of the [published times](https://earthsky.org/sky-archive/waxing-moon-near-the-bright-star-aldebaran/),
  which are given to the minute: the places of the star, the Moon and the viewer and the turning of both skies have to
  fit for that;
- by day the picture is the one without them, bit for bit. The darker it gets the more of them are drawn, and no more
  than can be seen;
- they change the pixels around them and no other, not even in the last bit, and do not cut each other or a planet;
- those that nobody sees take no pixel: behind the Earth, in thick air, beside the picture and behind the viewer;
- over a day a star goes once around the pole, against the clock;
- 16,384 of them, as many as there may be, are all there; a sky that is turned by nonsense has none and does no harm.

`tests/e2e/tests/stars_life.rs`, about the engine: what they cost, to the byte and to the object; that nothing of them
is left when they are off or gone; that every call that fails while they are made, or while land or a window comes or
goes beside them, leaves nothing behind; that they stay for as long as a picture on its way needs them; and that a
frame that asks for more of them than there are is refused before the driver hears of it.

`crates/atlas_app/tests/stars.rs`: the option, the file and the key, that they go on with the time that is shown, that the
window stays as it is when they cannot come, and that Sirius is in the middle of the picture for who looks to
where it is.

## Tried and rejected

- **A packet for each**, as for planets: a frame has room for 32, and 5,945 would be 760 KB of push constants a
  frame.
- **An image of all their light**, that they are added up in before the globe is drawn, which was measured [with the
  planets](planets.md#how-else-it-could-be-done): it needs memory on the tile for every pixel, by day too.
- **The stars in ECEF, turned on the CPU**: 95 KB to send for every picture in which the time goes on.
- **A bell that is never narrower than half a pixel of the screen**: while the camera turned, stars got up to 1.29
  times as bright and back ([planets.md](planets.md#measured)).

## Known flaws

- **What they cost on a GPU is not known.** Two phones have run the program, in an older
  version, and their logs do not tell the parts apart ([phones](../PHONES.md#what-the-first-phone-said)).
  All that is said about time is from a driver that runs on the CPU. It has to read
  every star that is bright enough also when it looks the other way.
- **They stand still among each other.** The list does not say how they move. By the end of 2026 that is most for
  61 Cygni, 141", then ε Indi, ο² Eridani, μ Cassiopeiae and α Centauri with 127" to 100"; Arcturus is 61" from here,
  Sirius 36". 11 stars are more than a minute of arc from their places and 198 more than 10". (Two bytes more for the
  50 fastest would mend most of that.)
- **ε Equulei and θ Orionis are too bright**, by 0.7 and 0.3 magnitudes: the list has a part of their light twice.
- **Some doubles have too little light, or none.** Of 22 the list has one half only. The worst are 59 Andromedae with 6.09
  and not 5.09, 19 Lyncis with 5.80 and not 5.11, and 16 Cygni with 5.96 and not 5.32. Ten more, which together are of
  magnitude 5.6 to 6.0, are not there, because each half is too faint for the list (φ² Cancri, 53 Aquarii).
- **52 stars stand up to 4.5' beside their places**, a pixel at 45° in 600 lines. Of 29 of them, and of both halves
  of 23 more, the list knows the place only roughly: ψ¹ Piscium is 248" off, ε Equulei 246", γ Virginis 234". Five
  of the 29 are not in Yale's catalogue at all, and may be mistakes: right ascension 83.10°, 166.05°, 188.70°, 265.20° and
  315.15°, magnitude 6.0 to 6.2.
- **Eight pairs that eyes tell apart are one star**: 42 and 45 Orionis (251" apart, 5 pixels at 10° in 720 lines), HR 2787
  and 2790, HR 3442 and 3448, θ¹ and θ² Orionis (134"), 16 and 17 Draconis, HR 3466 and 3467, κ¹ and κ² Volantis,
  ν¹ and ν² Draconis (61"). What is one star stays one through any lens.
- **There are no fainter ones**, however long the lens is. And through a long one the brightest all look the same,
  because no point is brighter than [2,000 times white](planets.md#what-is-too-bright-for-a-screen): by night, in 720
  lines, magnitude 0 gets there at 4°, and magnitude 5 at 0.4°.
- **Their light is always the same.** Betelgeuse, Algol and Mira have the magnitude that the list gives them.
- **They stand where they are for who does not move.** Because the Earth does, they are up to 20.5" beside that. The
  nodding of the Earth's axis, up to 10", is left out, and so is the difference between UTC and UT1, up to 13.5". And
  there is no refraction: near the horizon they stand up to 0.6° too low.
- **Under the Moon there are too many of them**, dusk is too short, and the night sky has no light of its own
  ([above](#what-a-night-looks-like)).
- **By day** the brightest may cost a draw in HDR, where the darkest that can be seen is much darker, and in pictures of
  very many lines.
- In the window they move in steps of 0.01° of the sun's way, as [the sun](sun.md#known-flaws) does. Through a
  telescope one can see that.
- Two that overlap have the light of the brighter one where they do, not of both.
- **A file that wants to do harm** can still ask for six full pictures at 10° and for forty at 1° ([above](#the-file)).
