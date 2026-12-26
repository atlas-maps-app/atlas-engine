# Window and flying (`atlas_window`, `atlas --window`)

`atlas --window` opens a window and flies around the globe with six degrees of
freedom. Two parts: `atlas_window` opens the window and reports input, without
knowing what is drawn; `crates/atlas_app/src/fly.rs` turns the input into a
flight (through `atlas_camera::FlyControls`) and decides when to draw.

## The window

- **macOS on Apple silicon**: Cocoa through the Objective-C runtime, with a
  `CAMetalLayer`. No library beyond what comes with the system. The
  application owns the loop: `poll` hands over what has happened, `wait`
  sleeps until something does. There are no callbacks into Rust.
- **Android** has a document of its own, [android](android.md): an activity, touch, and a
  window that comes and goes. What a program asks of it is the same (`follow_surface`,
  `wants_picture`, ...), and on a desk the answers are known when the program is built, so
  that nothing of it is in the program there.
- **Elsewhere** `Window::open` returns `Unsupported`.
- **Displays with several pixels where others have one** are given one pixel for each point, and
  the system makes them larger. With `--high-density` all of them are drawn: four times as many
  on most. (A phone draws every pixel without it, too: [android](android.md#vulkan-on-android).)
  `Window::density` says how many there are along a point, and
  [lines](lines.md) are as many times as wide and [names](names.md) as large, so that they look the
  same.

A message to an Objective-C object is a C call whose types nobody checks. The
`msg!` macro states them, and debug builds compare them with the ones the
runtime has for the method, before the first call from each place in the code.
Every test runs in a debug build.

The interface is safe: a window can only be opened on the main thread and
cannot leave it; `Window::surface` keeps the layer alive for good, so an
engine may outlive the window.

## When a frame is drawn

- **Only when it would differ from the one on show** (camera, size, parts,
  tier, exposure, or the sun by more than 0.01 degrees). At rest the program
  sleeps until something happens; with the real time running it draws a new
  frame every few seconds, as the sun moves. The Moon, the planets and the stars go no faster than that.
- **The sun and all else in the sky are where the clock says**, which is asked before each picture. What
  tells how long something lasts, a flight or the drift of an aurora, is another
  clock: that one stands still while the machine sleeps, and does not care when
  somebody sets the time. By that one alone the sun would be hours behind after
  a night.
- **An aurora over a camera at rest** is drawn 15 times a second, which is all
  its slow drift needs ([aurora](aurora.md)). In between the program sleeps.
  It has a quality controller of its own: the work on a picture should take the
  GPU a quarter of the time, 17 ms. But a picture is late, and costs a tier, only
  after 57 ms: with so little to do a GPU slows down, and takes several times as
  long ([frame](frame.md#adaptive-quality-controller)). By day, or with the oval out
  of view, there is nothing to draw.
- **While light and shadow on the ground come** ([relief](relief.md#in-the-program)), at the start and
  after their key, every frame brings some of them along. So one is drawn after the other until all are
  there: 85 of them, or more if the processor needs longer than 2 ms for what comes with one.
- **While the eyes adapt** (below) every frame is another one. Once they have
  settled they rest until the light has changed by 2%. At dusk, when it changes
  all the time, that is a new picture every few seconds, as for the sun itself.
- **Not while nobody can see it**: covered window, locked screen, hidden or
  minimised application.
- **In motion** the world is drawn with [as many pixels as the GPU does in time](pace.md#what-chooses-the-scale), from all of them to
  half the width and height, and enlarged. That and the quality tier follow the time the GPU works on a frame
  (`docs/parts/measure.md`). Names and the panel have all pixels. The key 5 and `--scale 1` want them for the world, too, always, and `--scale 0.7` that share.
  The tier alone follows then, with 85% of the refresh interval as the target, and
  a time counts only if its frame was drawn with the present tier. The GPU's program draws all that
  is on and may come into sight ([gpu](gpu.md#one-program-for-a-whole-flight)).
- **After a moment of rest**, 0.3 s, one more frame is drawn with all pixels and at the best tier, if that is another picture. (With the air
  out of [a table](atmosphere.md#the-table) no tier is, though with northern lights on it is drawn all the same.) Until then it is the tier
  that motion has, and so it is for the very first picture and whenever the system wants another one. A
  picture at the best tier takes a GPU several times as long: who begins to move, or strokes again, does not
  have to wait for one that nobody would have looked at. A finger that lies on the screen holds it back as
  well, until 0.3 s after it has left, however long that takes. A stroke that came and went while a picture
  was being drawn is a movement like any other, though it is over when the program looks. If a finger comes
  when the best picture is on show already, that stays, and as long as it lies there no other is drawn only
  because the sun has moved. (The title says the tier of the flight for up to a second longer.)
- **Over northern lights there is no such rest**, for they move. As long as they are in sight a still camera
  has the tier that their own controller finds, and [the program of a
  flight](gpu.md#one-program-for-a-whole-flight).
- **After a pause** (asleep, or the window being dragged) the flight and the eyes
  go on from where they were: a round never counts for more than 0.1 s.

## Exposure

By default the exposure follows the light as eyes do: 1 where the sun shines, up
to 1 000 000 in the dark. `atlas_globe::look::brightest` estimates the light
before anything is drawn:

- along 48 rays through the picture, for sunlit ground and air and for the last glow
  of the day. The brightest one counts;
- along the edge of the Earth. From space the last glow is a line there, thinner than
  those rays are apart: by them alone the exposure leapt up to a thousandfold with
  every turn of the camera, as they met the line or missed it. So rays go to 24
  places all around the edge, 10 and 25 km up, whether they are in the picture or not;
- light beside the picture counts too, a tenth of it for every ten degrees. Nothing
  comes into the picture that has not counted before;
- what fills a hundredth of the picture's height counts a tenth. A line of light in a
  black picture may be brighter than a whole sky: what matters is the root mean square;
- by night the light of the [Moon](moon.md#moonlight) counts, too, and twice: a night by full Moon
  is shown half as bright as a day, at an exposure of 211 000.

The sun blinds whoever looks into it ([sun](sun.md#the-eyes)). Towards light the eyes
take 0.15 s to cover two thirds of the way, towards darkness 0.5 s. So by night the
northern lights come out after a moment, and a sunrise does not blind for long. A
window opens with eyes that are used to what there is to see.

Measured: a camera in orbit that looks towards the sunset, and tilts by six degrees,
keeps its exposure to within 1%, at any height; before, it went from 87 to 98 923
within three. Of 20 000 turns by a twentieth of a degree, from anywhere and about any
axis, one in a hundred changes the exposure by more than 2.6%, one in a thousand by
more than 11%, the worst by 1.46 times. In 300 pictures of the glow from 100 to
50 000 km its brightest pixel is between 0.04 and 3 times white, 0.77 in the middle one.

Minus and equals fix the exposure and halve or double it, X holds it where it is
or lets it follow again. `--exposure` fixes it from the start. In a script the
eyes adapt by 1/60 s per frame, however long the frame took, so that its pictures
are always the same.

## Keys

| | |
|---|---|
| W S, A D, R F | forwards and back, left and right, up and down |
| arrows | turn, look up and down |
| Q E, L | bank left and right, level the horizon |
| drag | look around; what is under the pointer stays there |
| wheel, pinch | push forwards or back |
| shift, control | 4 times faster, 4 times slower |
| comma, period | turn time back or forward, an hour per second: sun, Moon, planets and stars go with it |
| 1 to 4, 0 | fix the quality tier, or let the program choose |
| 5 | draw the world with all pixels in flight, too, or with [as many as the GPU does in time](pace.md#what-chooses-the-scale) |
| G, T, N, U, M, O, H | graticule, atmosphere, northern lights, sun, Moon, planets, stars on or off |
| C, K, I | land (its coasts), lakes, ice on or off |
| V, B, Y | rivers, borders, roads on or off |
| P | names of places on or off |
| J | light and shadow on the ground on or off |
| Z | buildings on or off, if `--buildings` says where some are |
| minus, equals | darker, brighter |
| X | the exposure follows the light, or stays |
| home, escape | back to the start, quit |

Keys are places on the keyboard, not letters: W is above S on every layout.
How the movement feels (easing, following the ground) is `docs/parts/camera.md`.

## Measured

SwiftShader (CPU) on an 8-core Apple M1 Pro virtual machine that was busy with
other work, 1280 x 720, release build. CPU time of the whole process, less the
0.88 s that starting and drawing the first frame take:

| | CPU time | frames |
|---|---|---|
| at rest for 10 s | 0.07 s | 0 |
| turning for 8 s, tier chosen by the controller | 20.5 s | 327 |

At rest it uses under 1% of one core. The frame rate says nothing about a GPU.

## Tests

`crates/atlas_app/tests/window.rs` starts the real program with `--script`. Keys and pointer
movements are posted to the system's event queue and come back the way a person's would. The test
works out the same flight from the camera's rules, draws it offscreen, and requires the same camera,
to the last bit, and the same picture, byte for byte. Two more tests cover drawing only when
something changes, and resizing, switching parts and closing. One draws all pixels of the display
that there is, and lines as wide as it says. Six are about the land: switched off, it leaves nothing
behind on the GPU (the step `memory` of a script says how many bytes and objects there are, and the
test knows how many there have to be); lakes, ice, rivers and borders come and go by themselves, and
each takes its own memory along; a window that grows until there is no memory for it goes on
without; so does one that has no memory for [the table of the air](atmosphere.md#the-table); and if a key asks
for ice and its file has gone bad, or there is no memory, all else stays
on show and the program says why. The order of all Vulkan calls is watched in the program itself
(`docs/parts/vk.md`). `names.rs` beside it does the same for [names](names.md): on and off with
their key, with the memory they take, and a window that goes on without them if their files are
gone. And it presses each key that switches something while the camera stands still and nothing
is drawn any more (the step `press KEY at rest`): one picture has to come, another one than before.
`relief.rs` does it for [light and shadow on the ground](relief.md), which come little by little: the
pictures on the way, those that it takes until a window is at rest, and a file that turns out to be
damaged in the middle of it. `live.rs` does it for [northern lights as strong as they are now](ask.md):
the step `answer` of a script waits until somebody has answered.

`crates/atlas_app/tests/moon.rs` switches the Moon off and on, turns time and looks where it is then,
and lets eyes get used to its light, to the dark without it, and to its light again.
`crates/atlas_app/tests/planets.rs` does the first two of these with the planets, and `stars.rs` with the stars,
whose memory comes and goes with their key. If they cannot come, the window goes on without them.
`crates/atlas_app/tests/night.rs` does the same at midnight in northern Norway: the pictures
while the eyes adapt, with the lights on and off, byte for byte; what the keys do to the
exposure; a sun that blinds until it is switched off; how many frames and rounds of the loop a
still aurora takes, eyes that adapt, and an evening at dusk; and that neither the flight nor the
eyes leap after a pause. The sun does, if the clock has: by a night, as while the machine slept, or
back, as when somebody sets it. Rounds that something outside began, like a pointer that moves over
the window, are counted apart.

A small window appears several times, for up to ten seconds, and does not take
the keyboard.
The tests need somebody logged in at the screen, but the screen may be locked.

## Known flaws

- **Only the window of a Mac has been seen here.** Android's side has run on two phones, in an
  older version, and else against a stand-in ([android](android.md)).
- **On a Mac it has never run on a GPU.** The CPU driver copies each frame into the window.
- **While the window's edge is dragged, the picture is stretched** and nothing
  is drawn until the button is released: the system keeps the event loop to
  itself meanwhile.
- A weak GPU may be kept busy by a still aurora for up to 57 of every 67 ms, where every pixel [works out its
  own](aurora.md#out-of-an-image): that a
  picture takes long because the clock is low, or because it is hard work, looks the
  same from here.
- The interactive loop is tested through scripts only: the choice of tier, the
  sleeping and the title have no test that a person's view of them is right.
- `is_visible` (nothing is drawn when hidden) is tested as a rule, not with a
  window that is really covered.
- The exposure is an estimate, not a measurement of the picture. Held against
  what the engine then draws in 2000 views at dusk, the brightest 2% of the
  picture come to 4% to 9% of white in the middle one of all views of the same
  brightness, and to 0.7 times white in the worst one. A single view can be darker
  than it should be. Just after sunset, from space, the glow is up to five times
  fainter than the estimate, so its line is shown at a quarter of white.
- When the Earth's shadow reaches the camera the light can go quickly: in 3000
  evenings, watched from the ground up to 12 km, by up to 3.4 times within 12
  seconds, in nine out of ten by less than 1.21 times. The eyes follow within a
  second or two.
- **A sunset seen from orbit goes back and forth between the best tier and that of a flight.** The light goes
  by up to 4 % in a second there, the eyes let 2 % pass, and while they follow the picture counts as moving.
  Calculated for a still camera 400 km up, in the ten minutes around it: 33 times, 27 s in all. From 1,000 km
  8 times and 36 s, from 11 km never. It would end on a quick GPU if the second counted for the eyes that the
  program sleeps between two looks. But then the light would go in steps of 4 % each second, from 1,000 km of
  7 %, and on the weak one of the [computed phones](pace.md) 7 of 35 times would be left. Nobody has watched
  either.
- The exposure is made for the sun's light. The aurora, the brightest thing in
  the night, does not lower it, so a great storm (Kp 9) is overexposed.
- No gamepad, no key bindings to change, no menu bar. Command-Q and Command-W
  close the window.
- A window without Metal support underneath (some virtual machines) fails when
  the engine starts, not when the window opens.
- The layer of every `Window::surface` call stays allocated until the program
  ends.
- macOS on Intel is not supported: the message calls assume Apple silicon's
  calling convention.
