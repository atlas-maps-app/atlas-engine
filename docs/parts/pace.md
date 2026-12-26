# Pace: a phone that is only computed (`tests/pace`)

What chooses the quality of a picture is pure logic. So it can be judged before there is a phone: on
one that is only computed. A flight of two minutes takes it less than a millisecond, needs no GPU
and no window, and comes out the same on every machine.

**Real** are the camera with its keys, the flights over the Earth, the eyes, and
[the controller](frame.md#adaptive-quality-controller): they are the engine's own. **A model** is the
phone: what a picture costs, the GPU's clock and what sets it, heat, and the display. **None of that
was measured on a phone.** The model is good for comparing one controller with another on the same
flights. It promises no number of pictures a second to anybody.

It is a crate of tests. Nothing that ships depends on it: it has no byte in the program.

## What today's controller does

(It chose tiers alone, on every phone and every desk, until 2026-12-25. Since then a window in which something moves has [another
one](#what-chooses-the-scale), that says how many pixels there are, too. This one still chooses the tier over a camera at rest, and where somebody has said how
large the world is.)

Eight flights, nearly six minutes together, each three times with other chance: over the whole globe,
Europe, Finland and an aurora, down from 17,000 km and up again, turning at the height of an
aeroplane, twenty strokes of a finger with rests between them, and around the Earth over both poles.
`cargo run -q -p pace --release` prints this table, and a test holds the two against each other:

| phone | pictures a second | late | longest | tier | changes a minute | delay | answer | GPU busy | on a table | the tenth minute |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| weak, small | 36.8 | 57 % | 217 ms | 0.00 | 0.0 | 57 ms | 267 ms | 88 % | 8 % | 25.5 |
| weak | 18.2 | 94 % | 317 ms | 0.00 | 0.0 | 84 ms | 333 ms | 95 % | 15 % | 10.7 |
| example | 28.2 | 81 % | 250 ms | 0.00 | 0.0 | 66 ms | 283 ms | 92 % | 10 % | 19.1 |
| middle | 71.6 | 22 % | 189 ms | 0.00 | 0.0 | 34 ms | 211 ms | 82 % | 6 % | 54.0 |
| strong | 114.1 | 4 % | 158 ms | 0.09 | 0.2 | 26 ms | 142 ms | 69 % | 2 % | 118.6 |
| example, says 0 | 28.2 | 81 % | 217 ms | 0.00 | 0.0 | 96 ms | 283 ms | 92 % | 10 % | 18.7 |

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

**A real phone** has been heard of once ([its log](../PHONES.md#what-the-first-phone-said)), with a program of before most
of what is on this page. For a picture of ground, with 4.5 million pixels, its GPU took 20 ms. By what is counted here that
is 360 to 400 thousand million instructions a second, and the middle one of these phones does 300. It showed 50 pictures a second
where the GPU took 20 ms for each, 39 where it took 26, and 20 where it took 50. So they come one after the other there, as here. In the
middle of a movement half of the lines had 45 or more. Of the delay that log has no word. A new one would.

**What it says.** Tier 0 is the cheapest there is, and that is not cheap enough for the first three.
Nothing else gives way: the pictures simply come late. The strong phone is twenty times as fast as the
weak one and has the lowest tier nearly all the time, for a governor hides how much room there is (see
"Governors").

**More pictures than before, but only here.** Since a formula says how deep the air is on the way to the
sun ([atmosphere](atmosphere.md#the-way-to-the-sun)) tier 0 has 7% fewer instructions, and instructions are what
a phone is charged for here. So the weak one showed 18.3 pictures a second and had shown 17.2, and the middle one 71.6 after 62.6.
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

All of this was reckoned with the loop of that morning. It read the input before it waited (next section).

## How old the input is

What a picture shows is as old as its input when it is seen. Until 2026-12-24 the program read the input, built the
picture, and only then waited for the one before last. Now it waits first
([`Engine::catch_up`](present.md#what-it-does)): for the one before last, and then for the last one, but not until that is
done. It reads the input so long before as it needs itself for the next picture, and 2 ms earlier. When that is it knows
from how long the newest picture took whose time is known. After the best picture it waits until that is done, and never longer than
a quarter of a second. On the five phones, from weak to strong, with as many pictures a second:

| from the input to where it is seen | on average |
|---|---|
| before | 79, 135, 96, 43 and 28 ms |
| now | 57, 84, 66, 34 and 26 ms |

**Why 2 ms.** Pictures that all take the same but for chance, on a display of 120 Hz with five images. That is what
the first real phone had whose log was seen, where a picture of ground took 20 ms and one with northern lights 50. The
processor is said to need 3 ms for each, which is a guess. How old the input is, and pictures a second:

| the program reads the input | the GPU takes 11.5 ms | 20 ms | 50 ms |
|---|---:|---:|---:|
| at once, and waits then | 36 ms, 86.6 | 53 ms, 49.9 | 113 ms, 20.0 |
| when the GPU is done | 27 ms, 68.7 | 36 ms, 43.4 | 66 ms, 18.8 |
| so early that the next picture is there just then | 27 ms, 84.2 | 36 ms, 48.7 | 67 ms, 19.6 |
| 1 ms earlier | 28 ms, 86.2 | 37 ms, 49.5 | 67 ms, 19.7 |
| 2 ms | 29 ms, 86.4 | 38 ms, 49.8 | 68 ms, 19.8 |
| 3 ms | 30 ms, 86.4 | 39 ms, 49.8 | 69 ms, 19.9 |

This counts on Android to hold a program up until the picture before is done (below). If it did not, the first line
would have 46, 71 and 161 ms, and the others the same as here.

How old a finger's place is already when the program reads it is in none of these numbers ([android](android.md#known-flaws)).

A GPU that says no times gets the first half of this only: the program waits for the one before last. That is no more than
what Android does anyway.

**A quick GPU** is done with a picture long before the display takes it. Until 2026-12-24 the program began one as soon as there
was an image for it. Then all of them were full, and a picture was seen when the display had gone through those before it.
Now it reads the input when the display has taken the picture before the last. So no more than one finished picture waits,
and that covers for the next if it takes longer. On the same phone, with a hiccup now and then as below:

| the program reads the input | the GPU takes 5 ms | 8 ms | 11.5 ms and more |
|---|---:|---:|---:|
| as soon as there is an image | 45 ms, 120.0 | 38 ms, 120.0 | as above |
| when the display has taken the one before the last, as far as anybody can reckon | 29 ms, 119.9 | 29 ms, 119.6 | the same |
| the same, and the display tells of the pictures before | 25 ms, 119.7 | 25 ms, 119.3 | the same |

Nobody knows when the display takes a picture, as long as that matters. The program reckons
([`Queue`](../../crates/atlas_frame/src/queue.rs)): not before the GPU was done with it, and not sooner than one refresh after the
one before. That is never too late, and too early by less than a refresh, as long as the display is as quick as the
system says. None is, quite: with one that is a thousandth slower all images are full again after half a minute without
rest. But a display may tell, four or five pictures later, when a picture was seen and how long it had waited
(`VK_GOOGLE_display_timing`). From there the program reckons on. Then it is three refreshes from the input to the light, and with one
picture that waits it cannot be less. Of the Androids in a [public list](https://vulkan.gpuinfo.org/listextensions.php?platform=android)
98 % have that. The others are left with the second line, and a phone that does not say how long a refresh is, as before Android 11,
with the first.

## The phone

Every number of the model, and where it is from. *Guess*: nobody has looked. *Reckoned*: it follows
from something else. *Source*: somebody has published it. *Engine*: as it is in the engine.

| what | number | from |
|---|---|---|
| pixels with ground or air | 371 instructions, and for the air 1,231 / 1,927 / 2,971 / 7,147 at tiers 0 to 3 | reckoned: counted in the GPU's programs, all sides of all branches, by day. A compiler that joins multiplications and additions may need 40 % fewer |
| pixels with an aurora | 5,500 / 7,470 / 10,430 / 19,300 more | reckoned, likewise: the most that it can be. ([Out of an image](aurora.md#out-of-an-image) it is 151 to 1,136 on average at every tier, which the phones here do not know yet) |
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
| and reads the input again | 2 ms before the GPU needs the next picture, going by how long the one before took; after the best picture when that is done, or a quarter of a second later | engine. A test looks whether it is still so |
| the display | takes one finished picture at a refresh, shows it from the next one on, and only then the image before it is free again | reckoned |
| and tells of it | when four others have come after it | source: [Android's way][told] |
| two pictures on their way, times that come two pictures late, 0.85 of the time for each, tier 0 at first, and tier 3 when nothing has moved for 0.3 s | | engine. A test looks whether they are still so |
| a picture at rest is drawn again after | 3 s | reckoned, and tested: by then the sun has moved 0.01 degrees. That takes it 2.4 to 2.6 s, and the program sleeps for a second at a time |

[ops]: https://community.arm.com/support-forums/f/graphics-gaming-and-vr-forum/55094/confusion-of-fp32-operations-per-cycle
[gov]: https://raw.githubusercontent.com/torvalds/linux/master/drivers/devfreq/governor_simpleondemand.c
[arm]: https://nest-open-source.googlesource.com/manifest_repos/mali-driver/+/268e43036ceb1097d004fa09786438f2319a2a0e/mali/linux/mali_devfreq.c
[pan]: https://raw.githubusercontent.com/torvalds/linux/master/drivers/gpu/drm/panfrost/panfrost_devfreq.c
[tap]: https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/core/java/android/view/ViewConfiguration.java
[hot]: https://developer.android.com/games/optimize/adpf/thermal
[ndk]: https://developer.android.com/ndk/reference/group/a-native-window
[told]: https://android.googlesource.com/platform/frameworks/native/+/refs/heads/main/vulkan/libvulkan/swapchain.cpp

## What holds it

- **Physics.** One picture after the other: 20 ms are 50 a second, and 40 with three images, for the
  GPU has to wait for one. In time, it is three refreshes from the input to the light, however many images there are: until the
  display takes the picture before, until it takes this one, and until that is seen. Half the clock takes twice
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

## What is left to mend

- **Room that nobody sees.** The strong phone could draw better pictures, and does not learn it: its
  governor slows it down until tier 0 keeps it busy. (With all of the globe in sight it is tier 1.) For the size of the world that is mended: its controller
  [pushes](#what-chooses-the-scale) now and then. Tiers are not tried like that.
- **Rest at tier 3.** On the weak phone such a picture takes 0.4 s. It is in the way of a movement that
  begins meanwhile, and on a table the GPU works for a seventh of the time. (Now that the air comes out of a table there is
  such a picture under northern lights only.)

## What a tier still says

With the air out of [a table](atmosphere.md#the-table) all four tiers are the same program and the same picture. So they
are with northern lights, since these come [out of an image](aurora.md#out-of-an-image). Only from so far away that a pixel sees
9 km of them, on a phone from 14,500 km up, a tier still says how many samples they get. So

- by day and by night the controller has nothing left to choose. It goes on, and it does
  no harm: a pixel has no other price at another tier, and nobody sees one come or go. But it does no good either. A
  picture that comes late at tier 3 comes as late at tier 0;
- at rest the picture is the one in motion, so it is not drawn again: the program asks whether another tier is another
  picture before it draws one (`e2e_on_android_a_picture_out_of_a_table_is_shown_once`). Tier 3 no longer means a second at
  full load every three seconds;
- under northern lights it is drawn again all the same. The program asks by the parts that are on, and does not know that
  there is an image. But it costs no more than the one in motion, and these pictures come 15 times a second anyway.

The phones above are reckoned with the march, for that is what a tier is about. With the table a pixel computes 226
numbers for its air at every tier, instead of 1,231 to 7,147, and reads three texels. What is left to choose is how many pixels
there are, and [another controller](#what-chooses-the-scale) does that.

## A smaller world, enlarged

On a weak phone what helps is to draw fewer pixels. So the world may be drawn smaller than the picture, into an image of its own,
and a second pass enlarges it. Names are drawn after that, as large and as sharp as ever: they are what people read.

`Frame::scale` is the wish, from 0.5 to 1 of the width and the height, and `Frame::world` what came of it when the frame was built
([`scale`](../../crates/atlas_frame/src/scale.rs)). A window chooses it by itself while something moves ([below](#what-chooses-the-scale)), or
somebody says it: `atlas --scale 0.7`, on every system. Pictures without a window have all pixels unless somebody does. At the scale of 1 a frame
is as it was before: with the same commands to the driver, and with no image, sampler, pass or program of all this
(`e2e_a_world_that_is_not_enlarged_costs_nothing`).

**What is where.** The image is as large as the picture, and each world is drawn in its upper left corner. The world's
sides are multiples of 16 pixels. So another scale makes no object, writes no descriptor and allocates nothing, however often it changes
(`e2e_another_scale_makes_nothing`: 500 pictures at scales by chance, some with something that stands). Between 0.9 and 1 it is drawn at 0.9, for at 0.95 it would
have nine tenths of the pixels, and a pass more. On 1080 x 2400 the world has 976 x 2160 pixels at 0.9, 768 x 1680 at 0.7 and
544 x 1200 at 0.5. On 1440 x 3120 it has 1296 x 2800, 1008 x 2176 and 736 x 1568.

One factor holds for both directions, or what is round would not stay round. The height is rounded to its step, and the width is then as
many steps as cover the picture. The factor is a little less than that of the sizes, so that half a pixel at least is left at each
edge: reading between four pixels never comes to one that this world has not drawn. The view is as much wider as that rim takes
(`View::smaller`). A display that is turned has the same world, turned.

**The world is the one of the picture.** What is there does not go by the scale, or coasts and mountains would jump whenever that changes.
What a pixel shows does, or everything would flicker that is finer than a pixel. So each number that has to do with pixels belongs to
one of the two:

| the number | counts the pixels of | why |
|---|---|---|
| how fine the [tiles](land.md) of land, water, ice and lines are (`Eye::largest`), and which blocks of them are read | the picture | another scale would change coasts and read files |
| from how far away a river, a border or a road is there, and how large the tiles of dashes are (`Eye::ordinary`: a pixel of an ordinary screen) | the picture | else some of them would come and go, on every screen that is less than twice as fine as an ordinary one |
| how far the pieces of the [ground](ground.md) may be off (`Lens::pixels` over `Frame::share`) | the picture | another scale would change mountains |
| how wide lines are (`View::density`) | the picture | enlarged they are as wide as before |
| size, place and choice of [names](names.md), and the [panel](panel.md) | the picture | they are drawn into it |
| `cam_u.w`, how wide a pixel looks (`pixel_angle` in `atlas_globe`) | the world | the program goes by it wherever something would be finer than a pixel: the level of the [slopes](relief.md), the edge of the Earth, the graticule, the curtains of the [aurora](aurora.md), the least size of a star. Data on the ground whose level is chosen in the program belong here, too |
| whether northern lights come out of an image | the picture | every pixel that works out its own takes several times as long, so a smaller world would cost more than the picture |
| how many pixels a texel of that image has | the world | with that a texel is as wide as before, 10 km at the farthest curtains (from far away it is wider, see below). The image itself has room for the whole picture. The program cannot reckon how large it is from the pixels that it draws, so it is told: the number of the instance says it (`aurora::told`) |

[Buildings](houses.md) go by metres and not by pixels, and the number of steps through the air by the tier. Two tests hold this:
`a_world_drawn_smaller_has_the_same_tiles` that of land, and `e2e_a_smaller_world_has_the_detail_of_the_picture_and_the_pixels_of_its_own`
that of the ground and `cam_u.w`. Else the world is what the engine draws in a picture of that size: tests compare them bit by bit
(`e2e_the_world_is_what_is_drawn_in_a_picture_of_its_size`, `e2e_a_street_lights_and_mountains_are_drawn_in_a_picture_of_its_size`).

**Every kind of pass has one like it for the world**: without land, with land, and with lines; the same three with a [depth
buffer](depth.md); and the two parts of the [ground's](ground.md#the-picture). It is made when the first frame of its kind has a smaller world, and draws to
the images that are there for the picture, as large as they are, in the upper left corner. The program of the globe reads the mask, the lines and how far
away the ground is at the pixel that it is at (`subpassLoad`), so it finds the same corner. Names and the panel are drawn after the last part of such a
pass otherwise. Here they are drawn after the world is enlarged, with every pixel of the picture, over buildings with one sample instead of four.

**Enlarging** is one triangle and one read a pixel, between the four nearest ones, by how near they are. It is held to an f64 reference in
every kind of output, and in the 8 and 10 bits that a display gets it is within a step (`e2e_enlarging_is_the_mean_of_the_four_around_a_place`:
0.51 steps at the most, on SwiftShader. Vulkan leaves a GPU room for 1/256 of the way between two pixels, and most take it). What is
in the picture stays where it was, to 0.03 pixels (`e2e_an_enlarged_picture_is_where_it_was`).

**What the driver is told.** The world's pass is like the engine's other passes but for how it leaves its image, and Vulkan calls such passes
compatible. So the programs that are there draw in it, too. Then comes one barrier: what was drawn is written before a pixel of the
next pass reads it, and the corners of that need not wait. The next frame may draw over the same image although this one is still read:
its pass begins after the last stage of what was submitted before. That is why there is one image, and not one for each frame in flight.
(`e2e_an_enlarged_frame_is_these_commands_in_this_order` has all of it, word for word. No test can show that a real GPU waits: the one that
these run on draws one thing after the other.)

**If it cannot be made**, for want of memory or because a device cannot read this format between pixels, `Engine::render` says
`NoSmallerWorld`, nothing of all this is left, not even what was there before, and a frame at the scale of 1 is drawn as before. The program says so once and
goes on with that, whether a picture was refused or what it gets ready before the first one.
Vulkan promises such reading for all formats that the engine draws to but `A2R10G10B10_UNORM_PACK32`, so the device is asked.

### Budget

| what | at the scale of 1 | enlarged | held by |
|---|---:|---:|---|
| memory of the GPU | 0 | 4 bytes for each pixel of the picture: 10.4 MB for 1080 x 2400, 18.0 MB for 1440 x 3120, 4.6 MB for 720 x 1600. 8 bytes in a linear target | `e2e_an_enlarged_world_costs_what_it_says` |
| the same after 600 frames in a row with all pixels, some ten seconds of flight | 0 | the image has gone, with the passes that draw to it. The program stays, and four objects that read the image | `e2e_the_image_of_the_world_goes_when_nobody_enlarges` |
| Vulkan objects | 0 | 8, the program that enlarges and the image's memory among them, and 2 for each kind of pass that a frame has needed | the same |
| programs | 0 | 1, and the ones for names and for the panel in a pass without land, unless they are there | the same |
| a frame: passes, draws, bytes of push constants | as before | 1, 1 and 16 more | the same |
| pixels drawn | all | those of the world, for each layer that covers it, and once all of the picture with one read each | the same |
| written to memory and read again, for each picture | 0 | reckoned: 2 x 4 bytes for each pixel of the world, 10.3 MB for 768 x 1680. A GPU that packs its images needs less | nobody |
| of the program, on macOS | 6,272 bytes of code and 1,028 of constants | | `xtask claims` holds all of it |

**What it brings has not been measured**, on a phone or on any other GPU. `atlas --measure` with `--scale` says it.

### Known flaws

- A phone that this is for has not drawn with it. What the second pass costs there is a guess: a GPU that draws in tiles has to write
  the world to memory and to fetch it back, which it need not do for a picture of one pass.
- The image is made for the first frame that wants it, and with it up to three programs. In the middle of a movement that would be a hitch. So a window
  that chooses the scale by itself has them made right before its first picture, also where none will ever be enlarged. That one comes so much later, and the
  line in a phone's log that says when it came counts these programs with the others. The first smaller picture of a movement makes a pass and a framebuffer all the same, for
  each kind of pass that it needs. How long a phone takes for these two is not known.
- That image goes when all pixels were drawn for long, and is made anew when they do not fit any more, in the middle of a movement. No program is. How long
  a phone takes for these 10 to 18 MB is not known, and so it stays ten times as long as [those of depth](depth.md#what-exists-when).
- Enlarging mixes the numbers that a display gets, and not light. Between a bright pixel and a dark one that is a little too dark. Mixing light would take
  four reads and a curve for each. (In a linear target it is light.)
- On an ordinary screen a line of one pixel stays one pixel of the world, which is up to two of the picture: no line is drawn narrower than that. (Which lines there are does not go by it.) On a phone, where it
  is 2 and more, lines keep their width. In the same way no star and no planet is smaller than 1.4 pixels of the world, and the graticule's lines are one
  wide.
- Northern lights get softer in a smaller world where a pixel of it is wider than 5 km at the farthest curtains, as from some thousand kilometres up: a
  texel of their image is never narrower than two pixels, and here those are pixels of the world. At the scale of 0.5 it is up to twice as wide as in the picture.
- The pattern that hides the steps of colour is enlarged with the world, and so it is weaker and coarser.
- The land's own images are as large as the picture, though a smaller world uses a part of them only. They need no memory on a GPU that draws in tiles.
  The world's image is as large, too, though none is drawn that needs more than 0.83 of it on a phone (0.81 on 1080 x 2400). With one that small a pass would have images of two sizes. Vulkan
  allows that. But where samples are resolved, SwiftShader takes no notice of how large the framebuffer is and works on all of the larger image. Nobody
  knows which phone's driver does the same, and 3.5 MB on 1440 x 3120 are not worth finding out.
- The world of a small picture may be no smaller: below 336 pixels a step of 16 can be more than the tenth that it saves. Then it is
  drawn as large as the picture.

## What chooses the scale

[`atlas_frame::pace::Pace`](../../crates/atlas_frame/src/pace.rs) does, for every window in which nobody has said it: `--scale auto`, or nothing at all.
`--scale 1` draws all pixels always, a number below that always so many, and the key 5 changes between all of them and as many as fit. (What
somebody has chosen stays so [when Android has ended the program](android.md#where-it-was), and when a newer package is installed.) **Only while
something moves**, and for 0.3 s after that. At rest every pixel is drawn, by the best tier, as before. An aurora over a camera
at rest has 1/15 s for each picture, and all pixels. (A finger that lies still on the screen may go on at any time, so the picture stays as it is until 0.3 s
after that has left, with the tier that it had and as many pixels. Under northern lights, which move by themselves, it has all pixels as soon as the finger
pauses, and fewer again when it goes on.) Land that has just come, light and shadow that get finer, and eyes that get used to the dark count as something that
moves: the world stays as small as it was until 0.3 s after the last of them.

The key 5 draws nothing by itself when all is at rest: with all pixels that picture is the same. So what enlarges is made with the next picture then, which may
be the first of a movement. That is so only for who has begun with `--scale 1`: else it was made before the first picture of all.

A phone draws every pixel of its window. Until 2026-12-25 it drew no more than 1080 across, and the display enlarged that, with names, at rest and in
motion, whether the GPU was quick or not.

**What it learns** is one number: how much the GPU does in a second. A picture of so many pixels at such a tier took so long, and that makes
the size of the next one. It wants the GPU busy for 88 % of the time, for that is what the rule wants that sets the clock of most: with less the clock goes
down, and nobody ever sees that there was room for more ([governors](#governors)).

- **Down** quickly, by no more than 6 % of the width from one picture to the next, also when a tier changes. **Up** slowly: from half to all pixels across in
  3 s, and in 1.2 s where the clock has just gone up. What is seen is a scale that glides (`no_scale_leaps`). Three things are no glide. After a rest a movement
  begins with the scale that fits. A GPU that says no times has steps, see below. And between 0.9 and 1 nothing is drawn.
- **It pushes** where not all pixels fit, but more than the fewest do: for 0.3 s the GPU gets 3 % more of the width to do than it should. For the rule that sets the clock is
  content with a GPU that has just enough to do, at whichever clock that is, and nobody would ever see that there is a higher one. If it does no more in a
  second then, this is all there is. The controller forgets that bit by bit, and pushes again after ten seconds. A push does not bring back all pixels: the
  step to those from nine tenths is a quarter more to do. They come back when they fit without one. So nothing goes to and fro there, whatever the second
  pass costs (`a_dear_second_pass_makes_nothing_swing`).
- **Where even the fewest pixels take a little more than a refresh** every other picture takes two. So the GPU is busy for about 71 % of the time, and the rule
  leaves its clock where it is, though with a higher one it might do far more. The push above changes nothing there, for the fewest pixels are more to do than that
  already. So once the world is as small as it gets the GPU gets as many pixels for 0.3 s as fill two refreshes. The world glides there, by 6 % a picture. If the clock comes up,
  the scale goes on from there. Then this may be done again after 4 s, and if it was of no use after 4, 8, 16 s and so on up to 64. (Until 2026-12-26 it was not
  done, and models of phones that are a little slower or quicker than *weak* had half the width for two minutes in a row and more, and 40 pictures a second, though they could show 58 at 0.7.
  Now it is three seconds in a row at the most in those flights: `no_gpu_is_caught_at_a_low_clock`.)
- **A GPU for which the fewest pixels are too many at its highest clock, too,** keeps the fewest. All pixels would be sharper, and far fewer pictures: half as quick
  as *weak* it shows 40 a second over Europe, and 15 with all pixels (`a_gpu_that_is_too_slow_for_the_fewest_pixels_has_these`). Where they are just about right at the highest clock,
  what is tried helps each time and not for long. There the world gets sharper and coarser again every four or five seconds.
- **After a rest** the clock is low and climbs. The scale of the first pictures is the one that fits what the GPU did in the first picture after the rests before,
  whichever time went by until that was known. A slower one is believed at once, and of a quicker one half. All pixels are drawn
  for up to 0.3 s if three quarters of the width fit, for the picture at rest has them, and a clock that has come up may well do them, too.
- **A rest of 0.2 s is one like any other.** (From 0.15 s without a picture on it is one.) So after it the scale is again what fitted the first picture after
  the last rests, and not what the movement before had. Rests in a row mostly are of one kind, and then that is right: with a clock that
  is still up as many pixels as in flight, and after long rests fewer. When short ones follow on long ones the first is
  as coarse as after a long one, once, and the next is halfway to what would fit. When a long one follows on short ones its first pictures are too large, and
  late, once (`the_first_pictures_after_a_rest_go_by_those_after_the_rests_before`).
- **The very first picture says nothing.** It may wait for much that no other waits for. Nor does one for which a program was made, and what a
  picture from before a rest took says nothing about after it.
- **A GPU that says how long it took is believed.** If pictures come late all the same it has another reason, and fewer pixels would not help: something
  else keeps the processor busy, or the display is slower than it was said to be. (Until 2026-12-25 such a picture was taken for a proof that the GPU says too little.
  Then the world got small when something else was busy for a moment, and stayed small for good.)
- **A display that is slower than the system says** is found out when 26 of 32 pictures take the same whole number of refreshes, two to five, and their mean is
  that number to within 4 %, though the GPU would have been done after the first or is not even busy with the fewest pixels. Then a picture has so much time, for a minute.
  After that it is found out anew, and as soon as pictures come quicker nothing of it is left. The system is asked how often the display shows a picture before each picture on
  a phone, and once a second on a desk, where a window may be dragged to another display.
- **A driver that says no times** gets four steps in the place of a glide: all pixels, then 0.85, 0.7 and 0.5 of the width. As long as nothing is late it keeps all of them, and the
  tier that it began with. If 8 % of the time of 32 pictures is lost it goes a step down, and after 4 s in which none is a step up. That fewer pixels help is a guess
  there, for lost time may have any reason. So it is a trial that can fail: if with the fewest still more than half as much is lost as before, all pixels come back at once, and lost
  time says nothing for 8 s. When it fails again that is 16 s, and so on up to 64.
- **Tiers** are left to [the controller that was there](frame.md#adaptive-quality-controller), which hears whether this one fits. A better one is tried after
  it would have fitted with all pixels for two seconds, or at once if twice its work would: light and shadow come to the ground with 85 pictures, and a quick
  GPU has a better tier after them. A tier that somebody has fixed stays, and only the scale changes. Where all tiers are one program, as by day with the
  air out of a table, a better one costs nothing. So the best one is there after two seconds, also where the rule for tiers alone would stay at the lowest.

What it does on the phones of this page, as the program is now: with the air out of a table, and so 672 instructions for a pixel by day. Two of them are real as far
as [their logs](../PHONES.md#what-the-first-phone-said) say anything: their displays, their five images, and what their GPUs do in a second, reckoned from how
long pictures took of which it is known what was in them. The rest of them is guessed as for the others. `cargo run -q -p pace --release` prints this, and a test
holds the two against each other. **It is a model**, and none of it has been seen on a phone:

| phone | pixels | pictures a second | late | longest | delay | scale | swings a minute | GPU busy | the tenth minute | with short rests |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| weak, small | all | 56.7 | 6 % | 183 ms | 45 ms | 1 |  | 77 % | 53.0 | 7 % late |
| weak, small | by itself | 58.6 | 2 % | 200 ms | 44 ms | 0.83 | 9.2 | 75 % | 59.0 at 0.90 | 10 % late at 0.56 |
| weak | all | 37.8 | 55 % | 217 ms | 56 ms | 1 |  | 87 % | 27.3 | 81 % late |
| weak | by itself | 57.3 | 5 % | 200 ms | 44 ms | 0.69 | 14.5 | 79 % | 58.4 at 0.60 | 11 % late at 0.54 |
| example | all | 47.1 | 26 % | 200 ms | 52 ms | 1 |  | 78 % | 40.1 | 52 % late |
| example | by itself | 58.4 | 2 % | 183 ms | 43 ms | 0.79 | 11.0 | 78 % | 59.5 at 0.80 | 27 % late at 0.57 |
| middle | all | 86.4 | 4 % | 167 ms | 32 ms | 1 |  | 72 % | 89.3 | 9 % late |
| middle | by itself | 87.7 | 2 % | 167 ms | 31 ms | 0.90 | 6.7 | 74 % | 89.2 at 0.90 | 8 % late at 0.74 |
| strong | all | 117.2 | 1 % | 167 ms | 28 ms | 1 |  | 46 % | 117.8 | 1 % late |
| strong | by itself | 116.9 | 1 % | 158 ms | 28 ms | 1.00 | 2.0 | 45 % | 117.8 | 1 % late at 1.00 |
| Mali-G710 | 1080 across | 118.0 | 1 % | 158 ms | 25 ms | 1 |  | 75 % | 119.4 | 10 % late |
| Mali-G710 | all | 115.2 | 3 % | 167 ms | 25 ms | 1 |  | 86 % | 93.1 | 10 % late |
| Mali-G710 | by itself | 118.9 | 1 % | 167 ms | 25 ms | 0.81 | 8.8 | 78 % | 119.4 at 0.81 | 1 % late at 0.55 |
| PowerVR DXT-48 | 1080 across | 117.9 | 1 % | 167 ms | 25 ms | 1 |  | 60 % | 118.2 | 0 % late |
| PowerVR DXT-48 | all | 118.7 | 1 % | 158 ms | 25 ms | 1 |  | 71 % | 118.9 | 3 % late |
| PowerVR DXT-48 | by itself | 117.3 | 1 % | 158 ms | 25 ms | 0.99 | 2.5 | 70 % | 118.9 | 4 % late at 1.00 |
| example, says 0 | all | 47.3 | 26 % | 183 ms | 66 ms | 1 |  | 78 % | 40.1 | 52 % late |
| example, says 0 | by itself | 57.6 | 4 % | 167 ms | 56 ms | 0.65 | 13.1 | 71 % | 59.2 at 0.50 | 32 % late at 0.81 |
| example, says a third | all | 46.9 | 26 % | 217 ms | 64 ms | 1 |  | 78 % | 40.1 | 52 % late |
| example, says a third | by itself | 46.9 | 25 % | 200 ms | 63 ms | 1.00 | 0.2 | 77 % | 40.1 | 52 % late |

- *Pixels*: *1080 across* is what a phone drew until 2026-12-25, for the two that have more. *All*: every pixel, always (`--scale 1`). *By itself*: this.
- *Scale* is that of the width and of the height, on average, and only while something moves. *Swings*: how often in a minute it has gone one way by a tenth and then turns.
  These flights have a movement that begins every four seconds, and a new one begins with another scale than a rest: 13 of them.
- *Delay*: from reading the input to where it is seen.
- *The tenth minute* of a flight without a rest, when the phone is hot, and at which scale.
- *With short rests*: how much is late, and at which scale, in 40 s over Europe with a finger that is on the screen and off it again: five rests of 0.2 s, one of half a second, one of a whole one
  and one of more than three, again and again. It is not in the other columns. The first pictures after a rest are most of what is late there: as the clock falls and climbs within half a second, what fitted after one rest
  does not always fit after the next one.

**Heat.** After ten minutes without a rest the model of the Mali-G710 with all pixels has 93 pictures a second, for the heat holds its clock down. With the
scale by itself it has 119 at 0.81, as many as with 1080 across. What gives way in the heat is the size of the world, and not the number of the pictures. How a
real phone gets rid of its heat is not known here, and a flight of ten minutes on one would say it.

**How far down.** Half the width and the height is a quarter of the pixels. Looked at on 2026-12-25 at 1, 0.9, 0.7 and 0.5, as pictures of 1440 x 3120 at 560 to
an inch: Switzerland by day from 1,500 km and low over the Alps, northern lights from 400 km and from 9,000 km. Names are the same in all of them. At 0.9 no difference
was seen. At 0.5 borders, coasts and rivers are where they were and as wide, with edges that are softer by about a pixel. The narrowest rivers get
paler, and the grid's lines wider. From 9,000 km the northern lights have faint ribs across them at 0.7 and hardly any at 0.5. Why has not been
looked into. (A texel of their image has two pixels of the smaller world there, so it is wider than in the picture.)
All of that was seen side by side and enlarged. A half is taken to be enough for a picture that moves and is there for 8 ms, and to be the end: below
it names would stand sharp over a map that is not. These were pictures in files: what an eye makes of one that moves, gets
softer and is sharp again on a phone, nobody has seen yet.

**On a desk** the picture itself still has one pixel for each point, also on a display that has two or more, unless `--high-density` is given
([window](window.md)). With the scale by itself it could have all of them there, too. That was tried on 2026-12-25 on a Mac with two pixels to a point, on the
program of before this. The tests that open a window compare its pictures with ones that have a pixel for each point. Of the first 20 of them 14 failed that
pass without it, 11 of these in `window.rs`; then the trial was ended. They also draw on a GPU made of software, which would have four times as much to do. So it takes three things: an option that asks for one pixel
for each point, that option in the 15 places where tests of `atlas_app` start a window, and other words for `e2e_window_draws_lines_as_wide_as_its_display_is_dense`,
which holds what is there without an option. None of it has been done.

### What it does not see

- **A GPU that says too short times is not found out.** It gets all pixels, or too many of them, and is late. The model of the example that says a third of its times has 46.9
  pictures a second and 25 % of them late, as with all pixels. Before 2026-12-25 the controller took lost time for a proof, and it had 57.5 and 3 %. That was given up,
  for the same proof was found on phones that say what is so whenever something else was busy, and nobody could tell one from the other. That some GPUs say 0 is known, and 0 counts as no
  time. Various Android devices are said to report suspiciously little, too, when they are asked inside of a render pass ([times of 0](../DRIVERS.md#known-of-phones-drivers)). This engine asks
  outside, and no log of a phone that is known here shows such a GPU. The log of Atlas Debug says how many pictures of the last minute came late though GPU and program say that they were
  quick (`12 late for no reason`). If that is much on a phone in every flight, it is one of these, or its display is slower than the system says.
- **A GPU that says 10 to 20 % too little can be worse off than with all pixels.** When 26 of 32 pictures take two refreshes that counts as a slower display, and then there is more to
  do. The model of the example that says 0.85 of its times has 47.1 pictures a second and 27 % late. While lost time was a proof it had 57.1 and 4 %. The one in the middle that says 0.8 has 78.6 and 13 %, and
  86.4 and 4 % with all pixels. It is the same where the system's own drawing takes 1.5 ms or more of the GPU for each of 120 pictures a second: then there are 60.
- **A GPU without times that is too slow gets all pixels back now and again.** What is lost with the fewest is held against what was lost at first, and that may have been over an easier view. Where all pixels
  take 1.8 refreshes and then 4.2, there are 12 pictures a second and not 30 for 11 to 13 s, again and again: for 16 to 20 % of five minutes. In the flights of this page it
  is 0.5 % of the time, and 9 s at the longest.
- **Android 10 on a display of 90 Hz** is believed to say 60 (read, not seen). A GPU with times that takes 12 to 20 ms for all pixels has 45 pictures a second there at 0.86 to 1. While lost time was a proof it had 90 at 0.63 to 0.83.
- **A driver whose times do not get shorter with fewer pixels**, because it counts the wait for the display, has the fewest pixels soon and for good. That there is one is not known.
- **Pictures that take more than 0.15 s each** all count as the first after a rest. So no tier changes there, and a GPU that would need 0.1 s at the lowest tier stays at
  0.2 s if it began with a better one. Phones begin with the lowest one.
- **Short rests stay the hardest.** The model of the example has 27 % of its pictures late there at 0.57 of the width, and 52 % with all pixels. In a rest of 0.2 s its clock falls to
  the lowest, 0.28 of the highest. A quarter of the pixels then takes nine tenths of the time that all of them take at the highest, which is more than a sixtieth of a second. So every other
  picture is late, and that alone does not bring the clock up, however often its rule looks: it takes more to do, as said above, and that is tried no more than once in four seconds.
- **A slower display costs pixels until it is found out**, and that is up to a second or two in every minute. On the models that are told 120 pictures a second and show 60 the
  scale is up to 0.1 less than on those that are told what is so.

## Known flaws

- It is a model. The GPU's clocks, the heat and the hiccups are guesses, and a real GPU has caches, tiles
  and other programs. Only the log of a phone can tell how far it is off.
- Prices are for a picture by day with land in it, on an ordinary display, and count both sides of every
  branch. By night a pixel may take a shorter way through the program.
- A flight goes on at its own pace, however long a picture takes. In the program no step is longer than
  0.1 s, so there the flight itself slows down.
- An aurora over a camera at rest, which has a controller of its own, is not in it. Nor is the time that
  Android itself needs to bring a picture to the glass.
- What the program does is said twice, in `fly.rs` and here. The tests that compare them know
  some of its lines and an order, not what they mean.
