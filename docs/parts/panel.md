# The debug panel (`atlas_frame::panel`, `atlas_engine::panel`, `shaders/panel.*`)

A phone in the hand has no terminal and no keyboard. The panel is what stands in for both in [the debug package](debug.md):
characters over the picture, and buttons for fingers.

**The package without internet has none of it.** All of it is behind the cargo feature `panel` of `atlas_engine` and
`atlas_frame`, which `atlas_app/panel` enables. Two things enable that, and nothing else does: `atlas_app/debug`, for the panel that this
page is about, and `atlas_app/internet`, for [the page on which somebody turns the internet on](internet.md). What the two share is there once.

## What people see (`atlas_app/src/fly/panel.rs`)

(What is not about its four pages has a file of its own, `atlas_app/src/fly/sheet.rs`: where it lies, what is written on it, its
buttons, the fingers on it, and when there is a picture for it. The page about the internet is made of that as well.)

It is there on phones alone. **Closed** it is a button in the upper left corner, 24 points off it, with the pictures a second and the GPU's time of the
last movement on it. **Open** it covers the lower half of a picture that stands, or the left half of one that lies, and a little more. The other
half goes on being a map (one that is hardly wider than high has it below as well): a finger belongs to where it went down, until it leaves. One that began on the panel never moves the
camera, wherever it goes, and one that began on the map never presses a button.

**A little more**, for phones with three buttons to go back and home may have a bar with them over the picture, 48 points high: below,
or at one side of a phone that lies. Nobody can press what is under it. So that much of the panel is empty, below or on the left. On
a usual phone it begins two rows higher for that, or is three letters wider, and the closed button of one that lies is 48 points off
the left edge. A large display (600 points and more along its shorter side) has the bar below however it is held. The page after a
failed start stays off it as well. The program does not know whether there is such a bar, for only Java could ask. (That is worked
out from how Android lays them. No phone with three buttons has shown it yet.)

Letters have as many pixels to a dot as the display has to a point, rounded: 9 points wide and 18 high on a phone with 2.6. If
36 characters and 18 rows do not fit they are smaller, down to half of that. Every button is at least 48 points high. What has
no room on a page is reached by moving it with a finger, and a small triangle on the right says that there is more. On phones
as long as those of today all of it fits but the log; on one of 16 to 9 pages have to be moved. Nothing of the map is
seen through it: its names are as white as what is written here.

| page | what is on it |
|---|---|
| NOW | How many pictures a second, in large letters, what the GPU takes for one, and **one sentence that says why it lags** (see below). What the GPU took for the last pictures as a graph: the lower two thirds are the time that the display leaves for one, and a picture that came late is orange. "At rest" stands beside it once the movement is over. Then the numbers, with a dash where there is nothing to say yet: GPU and CPU (usual and worst of the last second), how long after a finger a picture is seen, quality, the picture's size, how much of its width and height [the world in it](pace.md) had if that was less than all, and how many the display shows in a second, triangles and draws, GPU memory, heat, the camera, the commit |
| PARTS | A switch for each part of the picture, which does what [its key](app.md) does. ● is on, ○ off, and – is not there: a tap says why, mostly in the words of the log. "Fast air" is the table that the air comes out of, and "fast sky" the image that northern lights come out of ([without it](aurora.md#out-of-an-image) every pixel works them out). "Full res" is off by itself: then the world has [as many pixels as the GPU does in time](pace.md) while something moves, and all of them at rest. On, it always has all. Quality by itself or fixed. In a package that has the internet as well, a switch for that: off with one tap, and before it is on [the panel says what that is](internet.md#what-it-is-made-of). Over them what a picture takes now, so that everybody sees what a part costs |
| LOG | The last 200 lines, moved with a finger. What comes meanwhile does not move what somebody reads |
| DO | MARK THIS MOMENT, save and share [the log](debug.md), measure (as `--measure`, then back to where it was, and [whether the GPU draws right](#the-same-picture-twice)), five places to go to, home, the exposure by itself or fixed, and a crash on purpose, which takes two taps in a row |

**A mark** is two lines in the log, for the moment in which something looks wrong. The first has all of the page with the
numbers, the camera to all digits, and whether the northern lights in the picture come out of an image of so many texels or every
pixel works out its own. The second one has the options with which `atlas` draws the picture that was on show on a desk. Whoever hands
on [the log](debug.md#what-was-marked) finds both before all else in it, however long it is:

```
mark 1 again: --size 1080x2340 --density 2.6 --lat 47.1 --lon 8.2 --alt 6500 --heading 34 --pitch 2 ...
```

If the surface is on, and the package has finer ground in it for a part of the Earth, there is `--finer finer`: that is what the package
calls it. With more than one there is `--finer finer2` as well, and so on. On a desk they are the files that the package was made with.

**A place** is one of those that `--measure` looks at, in its own light: the time goes there, too. That is lent. Whoever goes
on, or home, leaves it there, and a program that is started again goes on in the place that it was in and in the present. The
mountains have the ground's surface lent as well, if it is off, and the camera looks so far past them that they are in the middle of
what the open panel leaves free. So one tap is enough to see them, if the package has finer ground for them
([how](debug.md#how-to-get-one)). With cells of 12.5 km, as in everybody's, Everest is a slope without a peak, and the panel says so.

**The surface** has no key. Its switch reads the file as `--ground` does. An engine has a land or a surface, so the land goes for
it and is – then, and comes back behind it. A program that is started again begins with the land. Names go up onto the surface and
come down again with it, and whoever would be inside of a mountain is lifted, as after a start with `--ground`.

### Why it lags

The first of these that is so, from what the pictures of the last second took. "Usual" is what half of them do not exceed.

| the sentence | when |
|---|---|
| As fast as the display | at least 93 of a hundred pictures that the display could show, and no more than one in twenty late |
| As fast as the finger | most pictures had to wait for the finger to move, and no more than one in twenty was late: some displays show more pictures in a second than the glass feels movements |
| Slow: the driver made programs | the driver made some in this second |
| Slow: too much for the GPU | usually more than 85 % of the time for a picture (another wording if quality is fixed, or if it is the least and the world cannot have fewer pixels either) |
| Slow: the program, not the GPU | the CPU usually takes more than half of that time |
| Uneven: the GPU (or the program), at times | the worst one takes more than the time for a picture |
| Slow: neither GPU nor program | what is left: the system, the display, heat |
| Slow: not the program | the same, if the GPU does not say how long it takes |

**A movement** is over when nothing has moved for 0.3 seconds. A finger that lies still for less goes on with the same one, and
the time in which it lay there counts for nobody. One of two pictures, or of less than 0.1 seconds, tells nothing: then what is
said is still that of the movement before. So whoever drags the map until it lags can look at the panel, take the finger off, which rolls a
little as fingers do, and mark what lagged. (The first version forgot it with the first half of a pixel.)

### At rest

It is written anew twice a second at the most, and only the characters are compared: a picture is drawn for it if one of
them has changed, and none if not. So a phone that lies on the table with the panel open draws nothing. The numbers are
those of the last movement by hand: a picture that is there for the panel alone does not count, and the log says nothing of it.
Neither do northern lights over a globe at rest, which are drawn 15 times a second on purpose: that is not slow. While
something moves the panel is drawn with the pictures that come anyway.

**While the program measures itself nothing of it is drawn**, neither with `--measure` nor from its button.

## The same picture twice

Out of the same numbers come the same bits. That holds for everything that this engine draws, on each GPU that does as it is told: nothing
in a picture is left to chance or goes by a clock. A phone's driver had made something else of one program, and each picture of
northern lights came out in another way. Nobody could say for certain by looking at it whose fault that was. So the debug package looks for
it by itself, as the last thing that measuring does (`fly/measure/twice.rs`):

- Each place of `--measure` is drawn twice with the same camera, time and exposure, and both pictures are read back and compared, byte
  by byte: with everything that is on, without the table of the air, without air, and without each part that is left out there for the
  times. All of that in the quality 1 and 4, or in the one that `--tier` says. That is 44 pictures, twice.
- The world has all pixels in them, also with `--scale`. In one more, of Europe in the least quality, it is [drawn at 0.7 and enlarged](pace.md): that
  is a program as well. If the GPU cannot do that there is no line for it.
- There is one place more, **northern lights from afar**: 12,000 km up, over the middle of the night, where each pixel works them
  out. (PowerVR's GPUs have the image from there as well.) Nothing of the day is in sight, nor its last glow. The eyes would be
  used to that, and the lights would be too dark to be seen.
- With the ground's surface on, the mountains are looked at as well. The others are without the surface.

The log has a line for each, and one for all of them:

```
Europe no names in tier 1: the same twice
northern lights from afar in tier 4: 1304722 of 2527200 pixels differ, first at 12, 0
...
1 of 43 pictures did not come out the same twice, first northern lights from afar in tier 4: this GPU or its driver draws them wrongly
```

or "every picture came out the same twice". Where a pixel is goes by the image as it was drawn: if the display is turned, so is that. The
panel says it in one sentence when it is back, and [a log that is handed on](debug.md#what-was-marked) has the last line at its beginning if
something was wrong.

Those are 43 of the 45. **The two of "aurora no lights image" do not count**, for nobody has northern lights without their image near
them who has not switched it off. A PowerVR draws noise then, and here it is asked to, on purpose. If it was called wrong for that each time, nobody would
believe it any more. Where they differ they have a line of their own, also at the beginning of a log that is handed on, and the panel says
nothing of it:

```
without their image the lights come out wrong on this GPU: Atlas always takes them out of it
every other picture came out the same twice
```

That is what is to be expected of a PowerVR. On any other GPU the first line ends with "from far away Atlas draws them like that". It is news then:
from far away each pixel works them out there, and people see that.

It takes about ten seconds at most, and what there is no time for is left out, as is quality 4 where a picture in quality 1 takes half a second. The log says how
many those were. Pictures of a window can be copied only out of images that were made for that. Afterwards it gets the others
again: what people see then costs what it did before. If a window has none of that kind the log says so, and nothing is compared.

## What the engine draws (`Frame::panel`)

A grid of characters, as in a terminal: where its upper left corner is, how many columns and rows, how many pixels a dot
of a letter has, and one word for each character.

| bits | |
|---|---|
| 0 to 7 | which character: 32 to 126 are ASCII, 1 to 8 are bars of rising height for a graph, 9 to 24 the edges of a button and signs (`panel::glyph`) |
| 8 to 11 | the colour of its ink, one of 16 (`panel::Color`) |
| 12 to 15 | the colour of its ground |
| 16 to 23 | how much of the picture the ground hides, of 255. Ink hides all |
| 24 to 26 | whether it is a quarter of one that is twice as wide and high, and which |

A character is 8 dots wide and 16 high, and a dot is a whole number of pixels: so letters are crisp, and nothing between two
colours has to be worked out. **The letters are drawn by hand for this** (`panel/font.rs`, dots as text). They come from no
other font, and from no file: the panel says something also when no file could be read. They are turned into bits while the
program is compiled, 2 KB.

It is one draw of two triangles, the very last one in the last part of whichever pass the frame has, over the names. The
fragment shader finds out by itself, in whole numbers, which character a pixel is in, which dot of it, and whether that is
ink. So the CPU writes one word for a character and nothing else. The program is made for each kind of pass and each turn
of the display, as those of [names](names.md) are.

**Colours** are said as sRGB has them, and stored as the output has them: with 10 bits, as light without a curve (white is
1), or for a display that is told candela (white is 203, as for paper). They are written with every frame, 16 words. All
that is read stands out from what it stands on by at least 4.5 to 1.

**Pictures on their way** never see it change: each of the two that may be in flight has its own place for colours and
characters in one buffer. The rules of order (`atlas_vk::trace::order`), under which all of its tests are, know from the number
of the first vertex where the words of a draw begin, and of the first three that nobody writes there meanwhile.

An engine has nothing of it, no buffer and no program, until `Engine::set_panel(true)`. A frame with a panel is refused
before that, and so is a panel that does not fit: more than 2,048 characters, a character that does not exist.

## After a start that has failed

Whatever has ended a start before there was anything to see may do so again, and nobody can open a panel then. If the debug package
finds that the last start did not go well ([debug.md](debug.md)), the next one asks nothing of the GPU. It paints one page by hand, with
the letters, the colours and the buttons of the panel: how the last one ended, as far as that is known, SAVE AND SHARE THE LOG, and NOT
NOW. After the first of them the page says what the file is called, or why there is none, and has CLOSE. The program ends with the page,
and the next start is one like any other. (`crates/atlas_app/src/fly/panel/failed.rs`)

- It is painted only if something on it has changed or the system wants a picture. Then every pixel of the window is worked out anew.
- It does not say that the program has crashed unless that is known: somebody may have left before there was a picture.
- A phone that has no memory for such a picture goes on as ever.

## Budget

| | |
|---|---|
| memory | 18,560 bytes: 2,048 for the letters, and 8,256 for each picture that may be in flight |
| a frame with it | one draw, 6 vertices, 32 bytes of push constants, 4 bytes for each character and 64 for the colours |
| allocations and new objects in a steady frame | none |
| the program for everybody | nothing, tested call by call |
| the GPU | for each pixel under it three words out of a buffer and whole numbers, no image, no loop |

Open on a phone that stands (1080 × 2340) that is 53 % of all pixels, closed one in 70. On SwiftShader, when it was two rows less, the
quickest of 60 pictures of that size with land, lines and names took 179.9 ms without a panel, 176.7 ms with a closed one and
179.5 ms with an open one, on a machine that had much else to do: what it takes is less than what one picture differs from the
next. That is no phone. There the panel can say it itself: the GPU's time with it open and closed.

## How it is tested

```sh
cargo test -p e2e --features debug --test debug_panel --test debug_panel_turned
cargo test -p atlas_app --features debug,e2e/debug --test debug_panel
cargo test -p atlas_android --features debug,e2e/debug --test debug_panel
```

- Every dot of every character in every colour, over all that a picture can have, in six kinds of passes and all four
  turns, and in the two that the ground's surface has, with one pixel to a dot and up to 64, compared with a second way to work it out (`e2e::panel::over`), and on all four outputs.
- Where the picture shines through, what is right is right but for the roundings that there are: two of half a step, and four in a
  pass with four samples to a pixel, for a driver may give each sample its own colour and round it by itself (Mesa does). Ink
  has one.
- What was asked for is read out of the picture as text again (`e2e::panel::read`), by whoever knows the letters and where to
  look. Some letters are drawn once more by hand in the test, so that a font in a mirror is noticed, and there is a sum of all of
  them, for two that have changed places.
- A frame without a panel is told to the driver word for word as by an engine that has never heard of one.
- Each call that it consists of fails once, and nothing is left behind.
- On a phone that is played (`crates/atlas_android/tests/debug_panel.rs`) somebody reads the panel out of the picture and taps
  where the words are: every button in all four turns with one to four pixels to a point, every switch against its key, fingers
  that begin on one side and go to the other or that Android takes away, a mark, a place and back, the log in a file, a crash, a measurement, and how nothing
  is drawn at rest.
- Every picture that is drawn twice there is the same. Then each sixth one has a pixel that is wrong the second time
  (`vulkan_trace::answers::misread`): the log says which pictures those are and where the pixel is, also on a display that is
  turned. At both places with northern lights a picture with them and one without them differ, in the same light, with
  an image for them and without.
- Which of them have a smaller world is read out of what Vulkan is told: one, and all others are as large as the display, with `--scale 0.7`. On a GPU that
  cannot enlarge it the log has a line for each of the others, and none for that one.
- A PowerVR that is wrong where each pixel works out northern lights near them, and nowhere else, is not called wrong. The log has the line about that.
- The page after a failed start is read in the same way, out of the memory that it was painted into, and Vulkan is not called once
  while it is there. A crash later on brings none.
- No page cuts anything off or lays anything over a button at any size of a picture, and writing them asks for no memory. Nothing
  is under the bar of the system either, and a finger presses the lowest button on its last row of pixels.
- A driver without a GPU may take seconds for a picture. So these tests ask whether it is at work (`vulkan_trace::is_at_work`)
  before they say that nothing is drawn any more, and a finger waits for a picture in each place that it goes to. And a machine
  that has much to do sees a tap only when it is over. Two of them tap so quickly on purpose (`Person::is_quick`).
- Every number of NOW and every bar of its graph is worked out by hand once more.

## Known flaws

- Names that have stood on the surface come down a little beside where they were when it is switched off (`Names::stand_on` does not
  know their first place any more): 7 m at La Paz, 30 m under Everest, each time.
- What a finger does on it is seen with a picture of the best quality if the map is at rest: on a phone that takes 0.4 seconds for
  one that is how much later a button looks pressed, and the log moves twice a second.
- There is ASCII and nothing else: no name of a town with an accent could be written with it.
- One phone has shown it so far (2026-12-25), and nobody here has seen how it looks there.
- **Back leaves the program**, as it does without a panel, and does not close the panel first. The cross does.
- A start that hung, and that somebody has left with Home, has "cannot be seen" as its last words on the page after it: that is what the
  window says of itself then. The line before that, which says where it hung, is in the log.
- After a failed start the page is there also for a start with `--measure`, which waits until a finger closes it.
- To draw a picture twice does not find what is wrong in the same way both times.
- MEASURE says "It flies by itself now" while it still waits for light and shadow. A tap on "save the log" takes its place until then,
  without a word.
- "GPU memory" is without the pictures of the window: at 1080 × 2340 that is 10 MB more for each, and there are three or four.
- A mark does not say that the GPU could not make the table of the air ("fast air" is – then). On a desk the picture has it.
- On a desk the feature `debug` has no use, and wakes the program every 0.3 seconds once something has moved. Nobody is given such a program.
- With the surface on, the switches of what lies on the land go on saying ●, for they are on, though nothing of it is drawn.
