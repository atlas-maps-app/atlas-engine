# Stars

All that eyes can see from a dark place: 5,945 stars where they stand, as bright as they are, and in their
colours. The part is `Features::STARS` (not one of `Features::ALL`). The program has it on, with the
stars in `assets/stars.lights`; `--stars FILE` takes others, `--no-stars` and the key H switch it off. How a
point of light is drawn, and why it has a glare, is said with [the planets](planets.md#how-a-point-of-light-is-drawn).
Here is where so many of them come from, how one draw is enough for all, and what a night looks like.

## Where they come from

From the list that [Sky Map (Stardroid)](https://github.com/sky-map-team/stardroid) by its contributors is made
with (`stardroid-v2/source-data/stars.csv`, as of commit 6210669a651093faad16f9a3a7817c9b55af70a6, 2026-12-15). It
is under the GNU General Public License, version 3, and so is what is made of it here
([assets/stars.txt](../../assets/stars.txt)). The list goes back to the Yale Bright Star Catalogue, 5th revised
edition, by D. Hoffleit and W. H. Warren Jr.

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
(5.00), μ Draconis 4.93 (5.06).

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
quaternion. Against all that is known of that (J. Lieske and others, 1977) it is within 0.12" from 1950 to 2050,
and within 0.48" from 1900 to 2100.

## The file

`assets/stars.lights` has 47,576 bytes: 8 for each star, 12 before them and a checksum behind. The brightest come
first. A star is where it is, in steps that put it up to 0.22" beside its place, its magnitude in hundredths,
and its red and blue in 32 and 64 steps. How much green it has follows from its magnitude, so a colour that is
rounded does not make a star brighter; it is up to 3, 1 and 2 hundredths off in red, green and blue. Whatever the
bits of a star are, they are a star: [the gate](gate.md) has to look at the order, the number of them and the
checksum, and at nothing else (`crates/atlas_gate/src/stars.rs`).

In memory (`atlas_geo::stars::Stars`) a star has 16 bytes, as the GPU reads them: three numbers that are the
direction to it, as long as it is bright, and its colour. That is once 95,120 bytes for the GPU and once for the
program.

## How they are drawn

With one packet, whether there are ten or 5,945. It is the globe's own program once more, as for a
planet, and the draw has three vertices for each star. The vertex stage reads the star from a buffer, turns it, and
makes the triangle around it that is just large enough for its light. A star that is not in the picture has no
triangle, and none is made for what nobody could see. The fragment stage does not know that these are stars.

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
(equations 32 and 33, with a field factor of 2 and the natural light of the night sky, 0.0002 cd/m²):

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

## Budget

- Nothing when it is off or when there are no stars: no buffer, no program, no byte, and every word that the driver
  hears is the one that it hears without them.
- When it is on: 95,120 bytes of the GPU's memory, and five objects for them (six with land). For the globe 48
  bytes more of push constants, as with planets. At night one draw with 128 bytes and three vertices for each star that
  can be seen. No pass, no texture. One more specialization constant.
- The fragment shader has not an instruction more than for planets.
- On the CPU @CPU@.
- The program has @BYTES@ bytes more, and there is a file of 47,576 bytes beside it.

## Measured

**How much of a picture is drawn a second time for them**: all pixels in their triangles, by night with eyes as
open as they get, in 400 pictures looking anywhere and in one of Orion.

| picture | stars in it | at most | of its pixels | at most | Orion |
|---|---:|---:|---:|---:|---:|
| 45° in 1280 x 720 | 431 | 746 | 2.3% | 4.6% | 4.0% |
| 45° in 1920 x 1080 | | | 1.7% | 3.4% | 2.8% |
| the same in HDR | | | 2.0% | 4.0% | 3.2% |
| 45° in 2560 x 1440, two pixels that look like one | | | 1.7% | 3.5% | 3.0% |
| 45° in 2400 x 1080, three | | | 3.3% | 6.5% | 5.0% |
| 100° in 1280 x 720 | 1,446 | | 4.8% | 6.5% | |
| 10° in 1280 x 720 | | | 1.5% | 7.3% | |

Without the glare that would be 1.7% in the first and 0.8% in the second.

@TIME@

**How steady they are.** Of a star that wanders over the pixels at 45° in 720 lines, on a screen of 8 bits, all light
that the screen gives off for it stays within 2.4% of its mean, for every magnitude from -2 to 6. With a bell of half
a pixel and no glare it was up to 13.9%. On a screen with two pixels for one it is 0.2% (1.0% without the glare).

**`atlas_geo::stars::to_ecef`** is within 0.112" of all terms from 1950 to 2050, and within 0.468" from 1900 to 2100.

## What the tests prove

`crates/atlas_geo/tests/stars.rs`: how the sky is turned, against a published example (θ Persei in the year 2028, to
0.05") and against all terms at 20,000 moments and places; what is taken for a star, and that it comes out
as it went in.

`crates/atlas_gate/tests/{stars,star_list}.rs`: files and lists that are written there after their description come
out as they were, every rule of them is named when it is broken, whatever is cut off is missed, nothing is reserved
because a number asks for it, and a list with anything wrong in it does no harm.

`assembler/tests/stars.rs`: the rule for doubles at its edges, the colours, and what the steps of the file lose. And
what ships is the sky: the 25 brightest stars are within 80" of their published places and 0.06 of their
published magnitudes, the halves of doubles together, and have the colours of their index; six double stars are as
bright as both are together; the 26 brightest stars of Orion, the Plough, the Southern Cross and Cassiopeia are
within 5.5" of places that do not come from this list; and there are as many of each magnitude as others have
counted, within 4%.

`tests/e2e/tests/stars.rs`, about the picture:

- through lenses of 0.5° to 110°, on screens up to the finest, in years from 1950 to 2050, every pixel has the light of
  the stars that a second sky in `f64` puts there, and no other. That sky has all known terms of how the
  Earth's axis goes round;
- the Earth covers them pixel by pixel, from 2 m to 20,000 km up. Their glare lies over the ground until they set;
- on 2017 March 5 the Moon went over Aldebaran. It does so here, seen from New York, St. Louis, Denver and Seattle,
  within two or three minutes of the [published times](https://earthsky.org/sky-archive/waxing-moon-near-the-bright-star-aldebaran/),
  which are given to the minute: the places of the star, the Moon and the viewer and the turning of both skies have to
  fit for that;
- by day the picture is the one without them, bit for bit. The darker it gets the more of them are drawn, and no more
  than can be seen;
- they change the pixels around them and no other, not even in the last bit, and do not cut each other or a planet;
- over a day a star goes once around the pole, against the clock;
- 65,536 of them, as many as there may be, are all there; a sky that is turned by nonsense has none and does no harm.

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

- **No GPU has drawn them.** All that is said about time is from a driver that runs on the CPU. It has to read
  every star that is bright enough also when it looks the other way.
- **They stand still among each other.** The list does not say how they move. By the end of 2026 that is most for
  61 Cygni, 141", then ε Indi, ο² Eridani, μ Cassiopeiae and α Centauri with 127" to 100"; Arcturus is 61" from here,
  Sirius 36". 11 stars are more than a minute of arc from their places and 198 more than 10". (Two bytes more for the
  50 fastest would mend most of that.)
- **ε Equulei and θ Orionis are too bright**, by 0.7 and 0.3 magnitudes: the list has a part of their light twice.
- **29 stars stand up to 4.5' beside their places**, a pixel at 45° in 600 lines: those of which the list
  knows the place only roughly, and that are no half of another one.
- **There are no fainter ones**, however long the lens is.
- **Their light is always the same.** Betelgeuse, Algol and Mira have the magnitude that the list gives them.
- **They stand where they are for who does not move.** Because the Earth does, they are up to 20.5" beside that. The
  nodding of the Earth's axis, up to 10", is left out, and there is no refraction: near the horizon they stand up to
  0.6° too low.
- **Under the Moon there are too many of them**, dusk is too short, and the night sky has no light of its own
  ([above](#what-a-night-looks-like)).
- **By day** the brightest may cost a draw in HDR, where the darkest that can be seen is much darker, and in pictures of
  very many lines.
- In the window they move in steps of 0.01° of the sun's way, as [the sun](sun.md#known-flaws) does. Through a
  telescope one can see that.
- Two that overlap have the light of the brighter one where they do, not of both.
