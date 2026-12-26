# Names (`atlas_names`, `shaders/name.*`)

The names of countries, seas and towns, over the picture, each at its place on the globe: from all
of the Earth down to the street.

| part | off with | key | drawn is | or other files |
|---|---|---|---|---|
| `Features::NAMES` | `--no-names` | P | `assets/places.names` with `assets/open_sans.letters` | `--names FILE`, `--letters FILE` |

It is not one of `Features::ALL`. The program has it on. Names do not need [the land](land.md): they
stand over the bare globe as well. The files are made by [the assembler](assembler.md#names) and let
in by [the gate](gate.md). There are 7,341 towns in them, 260 countries and other parts of the Earth
with a name of their own, and 294 oceans, seas, bays and straits.

A country's name is `#ffe7b3` and has its middle at its place. So has that of a sea, which is
`#a9d3ff` and leans to the right, by a fifth of how high it is. A town is a white dot with its name
on the right. All are level in the picture, whatever is under them, and have a dark halo that hides
0.72 of what is behind it, so they can be read over anything. Light, air and night do nothing to
them.

## From when on a name is seen

Every name has a **rank**, as [rivers and borders](lines.md#how-wide-and-from-when-on) have: rank 4
n from zoom level n of the maps that are usual on the web, four ranks being twice as close. How
large the ground is seen is asked at the place of the name, not for the picture as a whole. So in a
picture with the horizon in it the towns far away are only the large ones.

- **Towns**: Natural Earth says a level for each. Here it is one level later, for there are more
  names of countries in between than on its maps.
- **Countries**: as soon as the name is not longer than the country is wide, more or less (at level
  5 and a half at the latest), and until the country fills the picture from one end to the other, if
  it is as wide as it is taken to be. In a picture twice as wide that is four ranks later. Then
  nothing is in the picture but a part of the country. (How the assembler knows how wide it is:
  [there](assembler.md#names).)
- **Seas**: from the level on that Natural Earth says, or later, if the name is longer by then than
  the sea is wide. Until the sea fills the picture, as with countries, or until the level that
  Natural Earth says, if that is later. For oceans it is: no picture of a globe shows one as wide as
  it is, and without that they had no name in most views of them.

At **the horizon** all names begin with nothing, whatever their rank. All of a name is there when
the viewer stands a fifth as high above the ground at its place, if that went on straight, as above
the ground right below.

**On high ground.** Where [the ground has a surface](ground.md) every name is put on that, once (`Names::stand_on`), and heights over the ground
count from there. So over plains that are 4,500 m high there are the same names as over the sea, seen from as many metres
over the ground. Without such a surface nothing of that is there. A town that is higher than the viewer has no name: that is
as if it was behind the horizon.

The type of a country is 17 pixels high, of towns that are seen on level 4 already 15, of all others
13, and of a sea 18 if it is seen on level 2 already (the oceans and the Coral Sea), 15 on level 4.5
and 13 otherwise: pixels of an ordinary screen. `View::density` says how many of a screen's own look
like one of those (1 to 8), and names have as many times more then.

## Which names a picture has room for (`choice.rs`)

Anew for every frame, on the CPU, from nothing but the view: no memory of the frame before, no time.
Two things are asked of it. No two names may be in each other's way, and nothing may jump: whoever
moves the camera a little sees every name become a little clearer or fainter, and none appear at
once. A program that keeps a list of what was there, and lets names fade in and out by the clock,
gives the second one as well, but draws frames as long as something fades, and shows another picture
depending on where one came from. Here a camera at rest is a picture at rest, and nothing is drawn.

1. All names are in the order in which they matter: by rank, countries before seas and those before
   towns, then by size. So those that can be seen from here at all are the first so many, and the
   others are not looked at.
2. Each one has a number between 0 and 1 that says **how much there is of it**. By its place alone
   it is 0 behind the horizon, before its rank and after its last one, and beside the picture less
   and less for 32 pixels. From nothing to all of it is half a rank.
3. Then all that matter more take from it, one after the other. What stands in its way, or is closer
   than 8 pixels, takes as much as there is of that one, and less the farther away it is. Of the 128
   names that there can be at most there is less and less of the last eight, so 124 can be seen.
   Then no other name is looked at.
4. **It is seen from one half on**: nothing at 1/2, clear at 1. So of two names in each other's way
   never both are seen, and the one is gone just when the other one comes.

Every step of that is continuous in the camera, so all of it is.

All of it has 64 bits, until the numbers of the names that are seen are written into the frame: that
is the one place where 32 are left of them (`words`).

What is wrong by a little: how large the ground is seen is worked out on a sphere (the space in
which the ellipsoid is one), which is 0.03 of a rank off at most. For a name that is just coming or
going that can be 0.12 of it, for one that is there nothing.

## How it is drawn

1. **One draw for each name**, a strip of pieces from left to right (`name.vert`). There are no
   vertex and no index buffers, no image and no sampler: letters and texts are in one buffer of
   words, and 32 bytes say where a name is, how large, in which colour, how clear, and how far it
   leans.
2. **Each piece looks at two letters** and no more (`name.frag`): of what is in it only those two
   can have a part. It ends in the middle between the letter before its last one, and the one behind
   that. So ink and halo of a whole name come out of one draw: no halo lies over the ink of the
   letter beside it, and none is darker where two of them meet, for the nearer letter counts.
3. **A letter is an image of distances**: 40 samples in the size of the type, a byte each, that say
   how far it is from there to the edge of the ink, up to 0.16 of the size outside and 0.08 inside.
   Between four samples it is read as from a picture. Where that is 0 is the edge, and how much of a
   pixel is ink follows from how far its middle is from it. The same number says where the halo
   ends. All sizes and densities come from the same samples.
4. **Where in the samples** a pixel is follows from its own number (`gl_FragCoord`) and that of the
   letter's first sample, not from numbers at the corners of the piece: a GPU puts corners on a
   grid, which may be as coarse as a sixteenth of a pixel, and letters would stand beside their
   places by that.
5. **A name that leans** is made of the same images. The pieces lean, and a pixel looks into the
   image as much further to the left as it is up. It is no italic, whose letters have other shapes,
   but it needs no second set of letters.
6. **Over what is there**, last in the pass: ink over halo, and both together over the picture, by
   the GPU's blending, in the values that the picture is stored in. There is a program for each kind
   of pass that names are drawn in: without land, with it, and with lines. Each is made when the
   first name is seen there.
7. **On a display that is turned** ([android](android.md#vulkan-on-android)) names are chosen and
   placed in what people see, as on any other, and lie in the image as that does. The same two files
   make a second program for that (`TURNED`), cut to one of the three ways. At its very end the first
   stage turns the corner of the piece. At its beginning the second stage finds out where in the
   picture its pixel is, which takes no rounding: pixels are halves, and the size of the picture is a
   whole number. Between them nothing is different, and so each pixel of a name is the one that it
   would be, to the last bit. How the display is turned is a setting of the program, not one of the
   numbers that a frame hands over (28 bytes, and 32 for each name, of the 128 that every device
   has). So on a display that is not turned it costs nothing. On one that is, a pixel of a name takes
   a few additions more, and the first name that is seen there makes a program. In the library for
   Android the two take 4,207 bytes. In all others there are none.

## Budget (asserted by tests)

| per frame | with n names in the picture | with none in sight |
|-----------|------|------|
| draws | n, at most 128 | 0 |
| pipeline binds | 1 more | 0 |
| push constants | 28 + 32 n bytes | 0 |
| vertices | 6 for every letter, and 6 more for each name | 0 |
| uploads, heap allocations, new Vulkan objects | 0 | 0 |

| only while the engine has names | |
|---|---|
| letters and texts for the GPU | 531,200 bytes, one allocation |
| the list of places, for the CPU | 315,800 bytes, 40 for each name |
| Vulkan objects | 4: the buffer, the pool of the set that leads to it, and two layouts; and a program for each of the three kinds of passes, and on Android for each way that the display is turned, once it was needed |

## Measured

**A frame** in ms on SwiftShader, which draws on the CPU, with land, lakes, ice, rivers and borders
and all other parts off (the lowest of six medians of 15 frames each):

| 1280 x 720 | without | names | letters | with |
|---|---:|---:|---:|---:|
| Africa from 16,000 km | 28.1 | 10 | 67 | 28.0 |
| Europe from 3000 km | 35.9 | 54 | 421 | 36.8 |
| the Great Lakes from 1500 km | 15.4 | 23 | 224 | 15.8 |
| Japan from 700 km | 9.7 | 22 | 163 | 9.9 |
| Italy from 400 km, towards the horizon | 18.1 | 25 | 200 | 18.5 |
| Norway from 400 km, towards the horizon | 25.4 | 4 | 39 | 25.4 |
| the Ruhr from 60 km | 7.9 | 5 | 45 | 8.1 |
| the south of Finland from 20 km | 17.8 | 5 | 32 | 17.8 |
| Antarctica from 8000 km | 17.6 | 6 | 63 | 17.7 |
| together | 176.0 | 154 | | 177.9 |

| 1080 x 2400, three pixels for one | without | names | letters | with |
|---|---:|---:|---:|---:|
| Africa from 16,000 km | 54.9 | 12 | 82 | 54.7 |
| Europe from 3000 km | 37.5 | 33 | 255 | 38.3 |
| the Great Lakes from 1500 km | 25.0 | 12 | 125 | 25.5 |
| Japan from 700 km | 22.6 | 11 | 81 | 22.9 |
| Italy from 400 km, towards the horizon | 30.6 | 10 | 74 | 31.0 |
| Norway from 400 km, towards the horizon | 34.0 | 4 | 38 | 34.0 |
| the Ruhr from 60 km | 21.9 | 2 | 16 | 22.0 |
| the south of Finland from 20 km | 24.7 | 2 | 11 | 24.8 |
| Antarctica from 8000 km | 31.5 | 4 | 45 | 31.9 |
| together | 282.7 | 90 | | 285.0 |

That is 1.1% and 0.8% more, all pictures together. One of these numbers alone changes by as much
from one time to the next: Africa takes 0.1 and 0.2 ms less with its names. Where no name is in
sight the frame is the one without them.

**Choosing them**, on one core of an Apple M1 Pro: µs for 4,000 views from anywhere on Earth, from 2
m up to 50,000 km, and for as many over the towns, from 300 m up to 20,000 km (the lowest of nine
times for each):

| picture | anywhere: half of them | 99% | the longest | over towns: half | 99% | the longest | most names |
|---|---:|---:|---:|---:|---:|---:|---:|
| 1280 x 720 | 7.8 | 15.0 | 23.7 | 8.3 | 18.4 | 27.9 | 62 |
| 1080 x 2400, three pixels for one | 8.2 | 15.9 | 41.2 | 8.3 | 18.8 | 30.5 | 32 |
| 2560 x 1440 | 8.1 | 21.6 | 46.2 | 8.8 | 25.8 | 35.3 | 121 |
| 3840 x 2160 | 8.1 | 25.5 | 62.9 | 9.0 | 32.2 | 59.7 | 124 |
| 7680 x 4320 | 8.1 | 37.7 | 89.4 | 9.8 | 43.9 | 74.9 | 124 |

Close to the ground every one of the 7,895 is asked whether it is in sight: that is where most of
the 8 µs go.

**At the start**: 0.04 ms to read both files, 0.3 and 0.4 ms in the gate, 1.2 ms for the list and
the words, and 0.03 ms for the GPU's copy. The program that draws them is made with the first
picture that has a name in it, which takes 43 ms longer than the next one on this driver.

[**The application's size**](app.md#how-large-it-is) is limited, and with names it was 18,816 bytes
too large. So what runs a few times in a frame is compiled to be small now. That costs no more than
0.6 µs for a frame.

## Ways to draw letters, measured against each other

All of these were built (the prototypes are not in the repository), and drew the 317 letters that
Arial has for Latin script, as they stand in any place between the pixels, against 64 rays for each
pixel. The usual (root mean square) difference over all pixels that the edge of the ink goes through
or comes close to, for type of 10 to 56 pixels, and what the letters take:

| | bytes | 10 | 13 | 16 | 20 | 28 | 40 | 56 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| the exact area, from straight pieces within 0.001 of the size | 142 KB | 0.004 | 0.005 | 0.005 | 0.005 | 0.005 | 0.005 | 0.008 |
| **distances**, 32 samples in the size of the type | 260 KB | 0.054 | 0.049 | 0.041 | 0.035 | 0.035 | 0.047 | 0.072 |
| 48 samples | 564 KB | 0.058 | 0.050 | 0.041 | 0.034 | 0.028 | 0.027 | 0.036 |
| images in the size of the screen, for 4 x 4 places between two pixels | 16 for each size | 0.063 | 0.063 | 0.061 | 0.062 | 0.062 | 0.059 | 0.063 |

And what a hundred names take in ms, over the Great Lakes from 1500 km, all other parts off but
land, lakes, ice and lines (the lowest of three medians of 15 frames, SwiftShader):

| | without | images, at whole pixels | distances, 32 | 48 | exact area |
|---|---:|---:|---:|---:|---:|
| 13 pixels, 1280 x 720 | 17.3 | +1.5 | +2.3 | +1.2 | +3.1 to 3.4 |
| 18 pixels, 1280 x 720 | 16.9 | +1.9 | +2.0 | +2.2 | +5.0 to 5.5 |
| 13 pixels, 1080 x 2400, three pixels for one | 27.7 | +2.8 | +4.0 | +4.3 | +18.1 to 20.2 |

(One of these numbers is up to 1 ms different from one time to the next.) So:

- **The exact area** is ten times as close, and nobody would see that on an ordinary screen. On a
  dense one, as phones have, it costs more than four times as much as distances: every pixel of a
  halo has to ask 18 to 29 pieces of an outline how far away they are.
- **Images** cost the least, as long as letters stand at whole pixels. But the globe does not stop
  at whole pixels: when it turns slowly, a name goes by leaps and not with its town, half a pixel
  beside its place at most and 0.23 of a pixel's light off, usually. For 4 x 4 places between the
  pixels, or for another size or screen, all of them have to be made anew, 0.3 to 2.2 KB for each
  letter, size and place.
- **Distances** are one set of numbers for all sizes, screens and places, with a halo that comes
  with them. At 40 samples they take 213 KB for the 146 letters that names need.

## Tried and rejected

- **Pieces that end in the middle between two images.** A few letters reach over their neighbours,
  and lost ink there. Now a piece goes up to where a third letter could have a part, and none of the
  7,895 names loses any (`e2e_two_letters_are_enough_for_a_piece_of_a_name`).
- **Places in the samples that come from the corners** of a piece, as is usual. A corner is put on a
  grid by the GPU, of 1/16 of a pixel here, so all letters stood beside their places by up to that,
  and it takes the same time.

## How it is judged

- **Pictures against pictures** (`tests/e2e/tests/names.rs`). A reference of its own puts every name
  where the projection of its place says and asks every letter of it for every pixel, in 64 bits. It
  knows nothing of pieces, words and push constants. 27 pictures, from the whole globe down to Tokyo
  from 60 km, upside down, askew, towards the horizon and with 1 to 3 pixels for one, over the bare
  globe, over land and over lines: no pixel is off by more than 0.0055 (0.0165 with three pixels for
  one). And in 36 pictures on all four outputs none is off by more than a step of the output and
  that.
- **Letters against their outlines**: how much of a pixel is ink, asked at 256 places in each. That
  goes all the way, from outlines through the assembler, the file's samples and the shader to the
  picture. The usual difference is 0.018 to 0.026, and together the names have 0.6% more ink than
  they should at most. The most that a single pixel is off is at sharp corners, which are round
  here: 0.19 on an ordinary screen, 0.25 with two pixels for one and 0.46 with three.
- **The dot is where the town is**, to a 20th of a pixel, in 120 views of made-up towns anywhere on
  the globe, with the head on any side.
- **Where a piece ends**: 87 names of which much more of the halo would be missing if the pieces
  ended elsewhere than in the middle, over the bright side of the globe. In none is more of it
  missing than the letters say.
- **Which names** (`names_chosen.rs`, no GPU needed). In 6000 views, half of them of towns, one in
  eight of a place at the horizon and one in 64 as full as a picture can be, with 40,537 names: each
  is in sight, on its ranks and in its order, and no two are closer to each other than the rule
  says. In 1600 views it is asked of all 7,895 names whether they had room: 9,347 surely had, and
  every one of them is there. And how much there is of each is what the rule says as it is written
  above, followed by another program in another space: none of 10,428 is off by more than 0.006.
  That is on the ball for which the engine takes the Earth. At 212,384 places in 1000 views the
  ball's rank is 0.029 off at most.
- **As long as a country is in the picture**: 14 of them, from Nauru to Brazil, whose widths are
  from atlases and not from the map, in pictures of six shapes. When the name goes, the picture
  shows from one end to the other 0.54 to 2.08 times as many kilometres as the country is wide.
- **Whether they are the right ones**: 26 towns, 40 seas and 16 countries stand where an atlas has
  them, by the names that it has. Among them are all that the files call something else (below).
- **As long as an ocean is in the picture**: right above each of the seven, or a little beside, its
  name is there from 19,000 km, where the globe is a bit more than half as high as the picture, down
  to 1,250 km, and on a phone to 2,200. From farther away Brazil's name can hide that of the South
  Atlantic.
- **Countries beside their capitals**: right above 24 capitals of countries with room for two names,
  among them Madrid, Brussels and Tokyo, from a level after its rank on each one is seen, and with
  it the name of its country, until that fills the picture.
- **Nothing jumps**: 48,000 times two views that are a pixel apart, in any direction and turned any
  way, and again a quarter of a pixel, a 16th, a 64th, a 256th and a 1024th. However small the step
  is, a name changes in proportion to how far it goes itself: by 0.29 for a pixel at most, and by
  0.21 or less in all but one of 10,000 views. (A search that goes from view to view to where it is
  worse has found 0.5.) So a 1024th of a pixel makes none clearer or fainter by a thousandth. The
  same along the equator over a crowd of 441 names where more are in the picture than there can be:
  0.006 for a quarter of a pixel.
- **On high ground**: in 3,000 views from 30 m to 100 km above ground that is 4,500 m high there are 2,505 names that are there from so far above
  the sea as well, and 2 that are in one of the two. Each is at its place up there, to 0.013 of a pixel. And a town begins to be seen
  from as far over the ground as over the sea.
- **Whatever a camera is** (a place that is no number, an angle of 0 or of 180 degrees, the middle
  of the Earth, a picture of no size or of four thousand million pixels) there are names that can be
  drawn, or none.
- **On a display that is turned** (`turned.rs`): in 400 views the same names, places, sizes and
  clearness as on one that is not, and in pictures the same pixels, all of it to the last bit. Each
  way has the program that it should have, made once.
- **What it costs, and that nothing is there without it** (`names_life.rs`): the budget above, frame
  by frame; the exact commands of a frame; the same commands and the same picture as from an engine
  that has never had names, when they are off or none is in sight; every Vulkan call failing once
  while they come, are replaced, are drawn, and while land or a window changes under them.

`tests/mutants/name_*.mutant`, `names_*`, `choice_*`, and those of the gate, the assembler, the GPU
crate, the engine and the program with `name`, `letter` or `typeface` in their names: what must be
noticed.

## Known flaws

- **What it costs on a GPU is not known.** Two phones have run the program, in an older
  version, and their logs do not tell the parts apart ([phones](../PHONES.md#what-the-first-phone-said)).
  What is said about costs is from a driver that runs on the CPU. Whether a
  sampled image would be faster than a buffer that the shader reads by itself can only be measured
  on a GPU, which has hardware for the one and not for the other.
- **Latin letters only**, and names as Natural Earth writes them: some in English, others in the
  language of the place, without the dots and strokes that are missing there. No Arabic, Chinese or
  Cyrillic, no text from right to left, no letters that join. No pairs of letters are moved closer
  together (kerning).
- **Whose names?** As with [borders](lines.md#known-flaws), who controls the ground says what is
  there, as Natural Earth sees it, and a name in one language is a decision against others.
- **Towns hide each other.** Of two that are close together the one that matters more hides the
  other, a capital every other town. So Delhi, which has a rank for level 5, is seen from level 8.5
  on, for New Delhi stands beside it; Omdurman beside Khartoum from 10 on instead of 6.5, and Giza
  beside Cairo from 9.5 instead of 7. Of 402 towns with a million people that are no capitals 43
  come a level or more too late, and 13 of them two or more. A name could go to another side of its
  dot.
- **Names stand in the picture, not on the ground.** None goes along a river or fills a country. A
  country has its name in one place: who is close enough and does not have that place in the picture
  does not see it. And there are no names of rivers, mountains and islands (but for those that are a
  part of the Earth of their own).
- **The names of seas** are straight, short and in one place, where a printed map lets them go along
  the sea in wide letters. A sea without a name in Natural Earth's file has none: the Celtic Sea,
  Spencer Gulf, the Bering Strait, those of Dover, Hormuz and Sicily. A strait is narrower than its
  name is long until one is close to it, so its name comes late, that of Gibraltar on level 8.5.
  Four rivers are seas in the file and have a name at their mouths: Amazon, Yangtze, Columbia River
  and Saint Lawrence River. George VI Sound and Peacock Sound are under shelves of ice, and their
  names on it. And "Great Barrier Reef" stands at its southern end only.
- **What leans has edges that are up to a tenth softer or harder** than they should be, by which way
  they go: the images say how far it is to an edge that stands upright.
- **Halves at rest.** A camera that stands still where a name is just coming sees a faint one for as
  long as it stands there.
- **A few names lose a bit of their halo**: 109 of 7,895, where one letter reaches over a narrow one
  and another one under it, as in "Vijayawada", the worst of them (0.76 at one place). None loses
  any ink.
- **Corners are round**, and the more so the larger the type is: see above.
- **Edges are mixed in the values that the picture is stored in**, not in light, as most programs
  do. In a picture of light they are mixed in light. So the edges of white letters on dark ground
  are a little thinner in the one than in the other.
- **Names are not dithered**, and have no light: they are as bright by night as by day.
- **With other names than those that ship**, more than 256 could compete for a picture. The last
  ones are left out then, and those could come and go at once. (Of those that ship it were 129 at
  most in 1600 views.)
- **How large a country is** is a guess, and so is until when its name is seen. Of islands that are
  far apart the name stands on one, and if the towns say nothing better all of it is taken to be as
  large as that one: the name stays longer than the islands are all in the picture.
- **The rank of the ground** is 0.03 off at most, as said above.
- A camera below the ellipsoid sees no names.

## What the reviews found

Four independent reviewers read names before they were published, each a part of it, and tried them
on views and files that were made to break them. This was wrong and is mended, and each has its
test:

| what happened | now |
|---|---|
| A country had its name for 20 ranks, on whatever screen. On one of 1920 x 1080 Iran had none any more from 1,600 km, with all of its borders in the picture, and of 140 countries 133 had lost theirs before they filled a picture of 3840 x 2160. | until it fills the picture |
| A name whose rank had come long ago was there at once when its place came over the horizon: Paris within half a metre of climbing, and 44 of 1,270 names in flights close to the ground. | comes as the viewer climbs, by 14% in that case |
| By a pixel a name could become clearer or fainter by up to five times all there is of it, so by all of it in a fifth of a pixel: where many names give way to each other, and most with the last one of a full picture, which carried what changes in all others. The test had looked at one place only. | 0.5 at the worst that a search has found |
| The test that judges the choice looked at other views on every machine, for its random numbers depended on how many processors there are. | the same ones everywhere |
| Letters without an image that are not a space were let in. A country whose name has nothing but those would have ended the program. | refused by the gate |
| A picture that is no pixel wide had names, with numbers that are none. | has none |
| Names of countries stood on their own capitals, where there is most room for them: 51 of 200 capitals were hidden for a level or more, Madrid for three and a half and Brussels for four and a half. | [they move aside](assembler.md#where-it-hides-least): 26, most of them in countries that are hardly larger |
| Eight of 26 mistakes that the reviewer made on purpose were not noticed. One of them was where the shader ends a piece: the test judged a copy of that rule, not the shader. | noticed, if they change anything, and pieces are judged in the picture |
| Fifteen that two others made were not, either. Names may go while one of two pictures on its way still has them; the program for them may be made for another kind of pass; borders may be left out when a country's name looks for its place. | noticed, all of them. For every draw it is compared what its program was made for and where it draws ([order watch](vk.md#order-watch)) |
| A town in Niger was called Niamey, which is another one: it is Maradi. Eleven others had a name that is wrong or was theirs before, one was there twice, and seven countries lacked an accent or said more than their name ("Macau S.A.R"). | put right by [a list](assembler.md#names) that has to fit the files |
| The names of Svalbard and of Tokelau stood at one of their towns, for one of the files knows both only as parts of others, whose names could have stood there. | in their own middle |
| Whoever switched names off or on with their key while the camera stood still saw nothing of it until it moved. | the picture is drawn at once, and a test presses every key that switches something |
| A frame made by hand could have names so large or so far away that a GPU comes to infinite numbers with them, and then to what is no number. With that it could read anywhere. | refused |
| What chooses names had become a part of the engine, which is compiled to be small: a frame took up to 12% longer to build than it could. | apart, and so is what chooses land |
