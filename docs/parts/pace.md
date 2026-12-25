# Pace: a phone that is only computed (`tests/pace`)

What chooses the quality of a picture is pure logic. So it can be judged before there is a phone: on
one that is only computed. A flight of two minutes takes it less than a millisecond, needs no GPU
and no window, and comes out the same on every machine.

**Real** are the camera with its keys, the flights over the Earth, the eyes, and
[the controller](frame.md#adaptive-quality-controller): they are the engine's own. **A model** is the
phone: what a picture costs, the GPU's clock and what sets it, heat, and the display. **Nothing here
was measured on a phone.** The model is good for comparing one controller with another on the same
flights. It promises no number of pictures a second to anybody.

It is a crate of tests. Nothing that ships depends on it: it has no byte in the program.

## What today's controller does

Eight flights, nearly six minutes together, each three times with other chance: over the whole globe,
Europe, Finland and an aurora, down from 17,000 km and up again, turning at the height of an
aeroplane, twenty strokes of a finger with rests between them, and around the Earth over both poles.
`cargo run -q -p pace --release` prints this table, and a test holds the two against each other:

| phone | pictures a second | late | longest | tier | changes a minute | delay | answer | GPU busy | on a table | the tenth minute |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| weak, small | 36.8 | 57 % | 200 ms | 0.00 | 0.0 | 79 ms | 267 ms | 88 % | 8 % | 25.2 |
| weak | 18.3 | 94 % | 300 ms | 0.00 | 0.0 | 135 ms | 333 ms | 96 % | 15 % | 11.2 |
| example | 28.2 | 81 % | 217 ms | 0.00 | 0.0 | 96 ms | 267 ms | 92 % | 10 % | 18.7 |
| middle | 71.6 | 22 % | 178 ms | 0.00 | 0.0 | 43 ms | 200 ms | 82 % | 6 % | 52.2 |
| strong | 114.1 | 4 % | 150 ms | 0.09 | 0.2 | 28 ms | 142 ms | 69 % | 2 % | 118.6 |
| example, says 0 | 28.2 | 81 % | 217 ms | 0.00 | 0.0 | 96 ms | 267 ms | 92 % | 10 % | 18.7 |

- *Late*: at least one refresh of the display after it was due. One is due at every refresh.
- *Longest*: that a picture stood while the camera moved. Then a program was made on the way.
- *Tier*: 0 to 3, on average. *Changes*: on a phone the program begins with tier 0, and only the strong one
  gets beyond it, to tier 1 while all of the globe is in sight.
- *Delay*: from reading the input to where it is seen. *Answer*: the longest time from the beginning
  of a movement to its first picture. It is the longest when the best picture has just been begun, for
  the first time, and its program is being made.
- *On a table*: how much of the time the GPU is busy while nothing moves. By day the picture is drawn
  again every 3 s, for the sun has moved.
- *The tenth minute* of a flight without a rest: pictures a second when the phone is hot.
- *Says 0*: a phone whose GPU says that every picture took it no time. The engine takes that for no
  answer, so nothing better is tried. Here that makes no difference.

**What it says.** Tier 0 is the cheapest there is, and that is not cheap enough for the first three.
Nothing else gives way: the pictures simply come late. The strong phone is twenty times as fast as the
weak one and has the lowest tier nearly all the time, for a governor hides how much room there is (see
"Governors").

**More pictures than before, but only here.** Since a formula says how deep the air is on the way to the
sun ([atmosphere](atmosphere.md#the-way-to-the-sun)) tier 0 has 7% fewer instructions, and instructions are what
a phone is charged for here. So the weak one shows 18.3 pictures a second and had 17.2, and the middle one 71.6 and had 62.6.
Compilers for two real GPUs say something else: tier 0 takes them as long as before, or 1 to 2% longer
([phones](../PHONES.md#what-compilers-say)). At tier 0 the formula makes a picture better, and not sooner.

**Where to begin.** On a desk the program begins with tier 2. From there 39 of the 40 flights on these
phones come down to tier 0 within three seconds, and until then they show few pictures: from tier 0 there
are 1.2 to 1.5 times as many in the first two seconds. So a phone begins at the bottom
([android](android.md)). The fortieth is what that costs: with all of the globe in sight the strong phone
keeps tier 2. From tier 0 it comes to tier 1 within a second, and no further in half a minute.

## How long to wait at rest

The best picture is drawn when nothing has moved for 0.3 s. So long Android waits for another touch that
makes two into a [double tap][tap]. Until 2026-12-24 the best one was drawn at once, and first of all. The
eight flights have 81 rests on each phone, most of them between two strokes of a finger. How long it takes
from the beginning of the next movement to its first picture, on the five phones from weak to strong:

| the best picture comes | in so many rests | on average | at the most |
|---|---:|---:|---:|
| at once, and is the only one (until 2026-12-24) | 81 | 112, 207, 143, 69 and 41 ms | 250, 467, 317, 200 and 175 ms |
| at once, and only the first of all is a cheap one | 81 | 111, 205, 144, 64 and 31 ms | 367, 550, 433, 267 and 183 ms |
| after 0.1 s | 78 | 134, 217, 162, 74 and 34 ms | 450, 583, 500, 256 and 167 ms |
| after 0.2 s | 60 | 108, 151, 130, 57 and 25 ms | 167, 217, 167, 100 and 42 ms |
| after 0.3 s | 60 | 112, 153, 134, 61 and 29 ms | 267, 333, 267, 200 and 142 ms |
| after 0.5 s | 57 | 101, 152, 121, 54 and 24 ms | 133, 233, 167, 67 and 42 ms |
| after 0.7 s | 57 | 110, 172, 128, 59 and 24 ms | 233, 450, 283, 133 and 42 ms |

The first picture of all is seen after 267, 350, 300, 211 and 175 ms. If it were the best one it would be
after 417, 600, 467, 333 and 217 ms. (Of either, 150 ms are the guess for the making of its program.)

When the best picture came to wait, on 2026-12-24, it took twice as long as it does with the
[formula](atmosphere.md#the-way-to-the-sun) that came a day later. So there was more to win: 290 ms on average
for the weak phone at once, and 172 after 0.3 s.

Between 0.2 and 0.5 s chance decides, for somebody always begins to move while the best picture is being
drawn: the flights have the rhythm of one finger, and nobody has watched a real one.

## The phone

Every number of the model, and where it is from. *Guess*: nobody has looked. *Reckoned*: it follows
from something else. *Source*: somebody has published it. *Engine*: as it is in the engine.

| what | number | from |
|---|---|---|
| pixels with ground or air | 371 instructions, and for the air 1,231 / 1,927 / 2,971 / 7,147 at tiers 0 to 3 | reckoned: counted in the GPU's programs, all sides of all branches, by day. A compiler that joins multiplications and additions may need 40 % fewer |
| pixels with an aurora | 5,500 / 7,470 / 10,430 / 19,300 more | reckoned, likewise: the most that it can be |
| pixels with neither | 150 | guess |
| triangles of land, lakes and ice | 1,280 instructions each | reckoned: 1.5 ms for 71,836 of them on the weak phone, where a reviewer expects 1 to 2 |
| how many there are | 0 to 71,836 by height | engine: the harder places in [land](land.md), and what lies between them |
| what is in the picture | 720 rays, 15 times a second | engine: its camera and its Earth. For ground and air a test allows an error of 0.7 % of the picture |
| where an aurora may glow | the oval at its widest, Kp 3 | engine: [aurora](aurora.md) |
| the weak phone | 61 thousand million instructions a second, 60 Hz, 720 x 1600 and 1080 x 2400 | reckoned: a Mali-G57 with 2 cores of 950 MHz and 32 instructions a clock ([a multiply-add counts as two operations][ops]). May be wrong by a factor of 2 |
| the example | 102, 60 Hz, 1080 x 2400 | reckoned: four such cores of 800 MHz |
| the middle one and the strong one | 300 at 90 Hz, 1,200 at 120 Hz, 1080 x 2400 | guess |
| clocks | seven, from 0.28 of the highest up | guess |
| the part of a picture that waits for memory, and not for the clock | 15 % | guess |
| the governor's rule | above 90 % busy the highest clock, above 85 % the same one, else the lowest that is busy for 88 % at the most | source: Linux' [`simple_ondemand`][gov] with what it has by default |
| how often it looks | every 0.1 s | source, but seen in a search result only: [Arm's driver][arm]. Linux' own driver for these GPUs [looks every 0.05 s and has 45 and 5 %][pan] |
| power | clock x voltage squared, the voltage from 0.6 at a clock of 0 to 1 | guess. (That it goes by the square is physics.) |
| heat | nears 0.30 + 1.2 x power, by two thirds in 150 s, from 0.55 on. Above 1 the highest clock goes, one every half second, and below 0.96 they come back | guess. 1 is [what Android calls severe][hot] |
| noise | up to 10 % more or less for each picture | guess |
| something else comes in between | for 6 of 1,000 pictures, for 3 to 12 ms | guess |
| the CPU | 0.5 ms to build a picture, 1 ms to record it | guess |
| making a program for the GPU | 150 ms, the first time that a tier is drawn, with an aurora and without | guess. A reviewer reckons with 50 to 300. That a phone makes no others, in motion or at rest, is so in the engine ([gpu](gpu.md#one-program-for-a-whole-flight)) |
| images | 3 | engine: so many on a phone, unless its display wants more. That none does is a guess |
| the program goes on after a picture | when the GPU is done with the one before | source: [Android's way][ndk], unless it is told otherwise |
| the display | takes one finished picture at a refresh, shows it from the next one on, and only then the image before it is free again | reckoned |
| two pictures on their way, times that come two pictures late, 0.85 of the time for each, tier 0 at first, and tier 3 when nothing has moved for 0.3 s | | engine. A test looks whether they are still so |
| a picture at rest is drawn again after | 3 s | reckoned, and tested: by then the sun has moved 0.01 degrees. That takes it 2.4 to 2.6 s, and the program sleeps for a second at a time |

[ops]: https://community.arm.com/support-forums/f/graphics-gaming-and-vr-forum/55094/confusion-of-fp32-operations-per-cycle
[gov]: https://raw.githubusercontent.com/torvalds/linux/master/drivers/devfreq/governor_simpleondemand.c
[arm]: https://nest-open-source.googlesource.com/manifest_repos/mali-driver/+/268e43036ceb1097d004fa09786438f2319a2a0e/mali/linux/mali_devfreq.c
[pan]: https://raw.githubusercontent.com/torvalds/linux/master/drivers/gpu/drm/panfrost/panfrost_devfreq.c
[tap]: https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/core/java/android/view/ViewConfiguration.java
[hot]: https://developer.android.com/games/optimize/adpf/thermal
[ndk]: https://developer.android.com/ndk/reference/group/a-native-window

## What holds it

- **Physics.** One picture after the other: 20 ms are 50 a second, and 40 with three images, for the
  GPU has to wait for one. In time, a picture waits for those before it: from the input to the light it
  is one refresh more than there are images, less what the GPU takes for one (or the CPU, if that takes
  longer). Half the clock takes twice
  as long, but for what waits for memory. A full load makes the phone hot and then slower, a light one
  does not, and after a rest it is as fast as before.
- **The governor** does in 9,000 looks what the published rule says, in whole numbers and with both
  sets of thresholds.
- **The views** against closed forms: the disc of the Earth with its air from 17,000 km, the horizon
  from 20 km, the ring of the aurora from inside it.
- **The controller's promises** ([frame](frame.md#adaptive-quality-controller)) on this phone: three
  slow pictures cost a tier. Their times come two pictures late, so that is one every five pictures. A
  tier that may fit is tried within the promised time. On sixteen phones, from one for which nothing
  fits to one for which all does, no boundary between two tiers is crossed more than 15 + N/480 times. That is
  asked with today's prices, and with those there were as long as the [air](atmosphere.md#the-way-to-the-sun) was gone
  through in steps towards the sun, too. Then tier 3 took 2.9 times what tier 2 did, and that is harder: 38 times in ten
  minutes, where it takes 2.2 times as much now and it is 28 times.
- **The same numbers on every machine.** The sines of a flight end in whole numbers: rays that hit, and
  triangles. After that there is nothing but `+ - * /`, rounding and comparing. A test begins every
  flight 0.01 mm further north, and makes it a hundred thousandth brighter at every second look of the
  eyes. That is ten thousand times and eighty times what the last bits are worth, and the numbers stay the
  same. (It has found two that hung on the last bit: triangles that were cut off to a whole number where
  they were one already, and a height at which there was half a triangle.) The table above was made on one
  machine, and the test that compares it runs on all.
- **The loop is the program's.** It is said again here, for it is private there. A test looks for the
  lines in `fly.rs` and for the order of the waits in the engine. If one changes, the model has to follow.

## Governors

`simple_ondemand` takes the clock down until the GPU is busy for up to 88 % of the time. So no picture
looks cheap, whatever it is. With tiers that take 0.10, 0.18, 0.30 and 0.55 of the time at the highest
clock, and nothing that comes in between, the best one fits easily. From tier 2 it is tried after 18,398
pictures, five minutes. It is then slow at the clock of the tier before, three times, and the governor has
not looked yet: after five pictures it is gone. In fifty minutes 80 of 180,000 pictures have it. It would
stay if the governor looked twice in every refresh. On the real flights the strong phone has tier 0.09 on average, and is busy for
68 % of the time. With the highest clock all the time it has tier 1.68, and is busy for 60 %.
([Frame](frame.md#known-flaws) says of ideal governors what they hide.)

## Budget

The table takes 0.3 s in a debug build, and most of that are the views of the ten flights. All tests of
the crate together take 3 s of processor time. In the program: nothing.

## What the next step has to mend

- **Room that nobody sees.** The strong phone could draw better pictures, and does not learn it: its
  governor slows it down until tier 0 keeps it busy. (With all of the globe in sight it is tier 1.)
- **The input is read before the waits**, so a picture is older by them than it has to be.
- **Rest at tier 3.** On the weak phone such a picture takes 0.4 s. It is in the way of a movement that
  begins meanwhile, and on a table the GPU works for a seventh of the time. (Now that the air comes out of a table there is
  such a picture under northern lights only.)

## What a tier still says

With the air out of [a table](atmosphere.md#the-table) all four tiers are the same program and the same picture, but for
northern lights: a tier says how many samples these get. So

- by day, and in every night without an oval in sight, the controller has nothing left to choose. It goes on, and it does
  no harm: a pixel has no other price at another tier, and nobody sees one come or go. But it does no good either. A
  picture that comes late at tier 3 comes as late at tier 0;
- at rest the picture is the one in motion, so it is not drawn again: the program asks whether another tier is another
  picture before it draws one (`e2e_on_android_a_picture_out_of_a_table_is_shown_once`). Tier 3 no longer means a second at
  full load every three seconds, but where northern lights are in sight;
- under northern lights all is as it was.

The phones above are reckoned with the march, for that is what a tier is about. With the table a pixel computes 226
numbers for its air at every tier, instead of 1,231 to 7,147, and reads three texels. What the controller should choose
next is how many pixels there are: the next step of the [frame builder](frame.md), and of this crate. Until then it stays
as it is.

## Known flaws

- It is a model. The GPU's clocks, the heat and the hiccups are guesses, and a real GPU has caches, tiles
  and other programs. Only the log of a phone can tell how far it is off.
- Prices are for a picture by day with land in it, on an ordinary display, and count both sides of every
  branch. By night a pixel may take a shorter way through the program.
- A flight goes on at its own pace, however long a picture takes. In the program no step is longer than
  0.1 s, so there the flight itself slows down.
- An aurora over a camera at rest, which has a controller of its own, is not in it. Nor is the time that
  Android itself needs to bring a picture to the glass.
- What the program does is said twice, in `fly.rs` and here. The test that compares them knows thirteen lines
  and an order, not what they mean.
