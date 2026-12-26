# Android (`atlas_window::android`)

**Two phones have run this so far, and an older version of it.** It started, drew, and followed a finger
([what their logs said](../PHONES.md#what-the-first-phone-said)). There is no phone and no emulator where this
was written. What is said here about Android is taken from its documentation
and its sources ([links](#sources)). What was tested was tested on a Mac, against a
stand-in for Android that is written after the same sources
([below](#the-stand-in)).

An Android program is an *activity*: Android makes it, gives it a window, takes the
window away, and ends it. `NativeActivity` is a class of the system that does all of
that and hands it on to a library in C. So there is no line of Java here, and no glue
from the NDK either (`android_native_app_glue`): only the functions, structures and
constants that are used, declared by hand (`crates/atlas_window/src/ndk.rs`).

## The first run on a phone

**[The first start](../FIRST_START.md) says what to do, step by step**, for somebody who has never used `adb`: what to
switch on, how to see beforehand whether it can work, what should be seen, and one command by which the program
measures itself, and that brings back what it said, what the driver says of the GPU, and a picture. It takes a phone
with Android 10 or later and a 64-bit ARM processor, and a cable. What it takes to make the package is
[below](#the-package). Whoever works on the program needs no more than this:

```sh
cargo run -p xtask -- apk              # makes target/apk/atlas.apk (and with --internet the other one, see below)
adb install -r target/apk/atlas.apk
adb shell am start -S -n io.github.atlas_maps_app.atlas/android.app.NativeActivity
adb logcat -s atlas                    # what the program says; control-C ends it
```

Why those steps are what they are:

- On newer Samsungs nothing can be installed by cable as long as "Auto Blocker" is on, which it
  [is by itself](https://www.samsung.com/uk/support/mobile-devices/protect-your-galaxy-device-with-the-new-auto-blocker-feature/).
- A 64-bit processor is not enough, for some phones have an Android of 32 bits on one. And 4198400 is Vulkan 1.1.
- Older GPUs than a Mali-G57 or an Adreno 660 have drivers that other programs had to go round, and nobody has seen
  yet how this one gets on with them ([drivers](../DRIVERS.md)). On PowerVR's Flutter [has given
  up](https://github.com/flutter/flutter/pull/161841) on Vulkan.
- Since 2026 Google wants to know who makes a program before it lets a phone install it, in more and more ways and
  countries. Of what comes by `adb` it [asks nothing](https://developer.android.com/developer-verification/guides/faq).
- For its first moments a program shows nothing, or from Android 12 on [its icon until there is a
  picture](https://developer.android.com/develop/ui/views/launch/splash-screen). The very first
  time the driver has to make its programs then, and if the phone wants the screen back meanwhile, it may ask whether to
  close this one. So it is best left alone for ten seconds.
- To measure, the program flies by itself over four places, in every quality and then without one part after another,
  and ends. The phone should be cool and should not save its battery.
- The log is read along until the program has ended, at most for five minutes. So nothing of it gets lost, however slow
  the phone is, and what the system and the GPU's driver have to say is in it too. It is read from the phone's own time
  on: the last words of an earlier start would end the waiting at once.
- What the GPU can do and which driver it has is asked first, and the picture is all that was on the screen after eight
  seconds: both are there even if the program is not.
- The last line takes back that the program measures. (Without it that lasts until the phone is started again.)

What should be seen, in full: the Earth, lit as it is right now, with Africa in the middle, the names of a few of its
countries, and space around it. If it is night there, stars are around it, and the planets and the Moon if they are on
that side. In the first seconds light and shadow come on the mountains, little by little. (In release 0.1.0 the whole
picture also gets better when nothing has moved for a moment.) One finger takes hold of the ground and pulls it along; if it lets go in
motion the Earth goes on turning for a while. Two fingers come closer by parting, turn the view by going around each
other, and raise it by going up together. The picture turns with the phone, and is there again after a visit to another
program, and after another wallpaper or another size of everything on the screen (Settings, Display) was chosen meanwhile.

The log begins with the phone, Android and the GPU. Then there is a line for each program that the GPU's driver
has to make, before it does, and one after, with how long that took; and one with the first picture, how
long it was in coming, and how much of that time went into those programs. (`TotalTime` in `start.log` is Android's
own measure of the same, but only up to a second: the program does not let Android wait for longer.)

| the last that `atlas` says | what it is |
|---|---|
| nothing at all | not started, or Android could not load it: `linker` or `AndroidRuntime` says why |
| `makes a program: ...` | the driver crashed or hangs over that one |
| `error: ...` | the program could not go on, and says why. On the screen nothing does: also a phone without Vulkan 1.1, or one whose display takes no picture as the engine makes them, only closes it again |
| `a picture is late`, or an error -4, with words of `Adreno-GSL` beside it | the GPU was stopped because a picture took too long |
| anything, and `ActivityManager` says `ANR in` | the main thread waited for longer than five seconds |
| anything, and `DEBUG` has a list of addresses | it crashed: `ndk-stack -sym target/apk/symbols -dump atlas.log` says where, if nobody has made another package since |
| `measured everything` and `the program has ended` | all is well. If what was seen was wrong all the same: in motion, at rest, or always? Without a table for the air the picture has the best of four qualities at rest, and in motion as good a one as there is time for, and each has a program of its own. Does it stay with `--no-air-table`, `--no-names`, `--no-land`, `--no-relief`, `--no-atmosphere` or `--tier 0` (below)? Khronos's validation layer would say more; it comes in a [package of its own](https://developer.android.com/ndk/guides/graphics/validation-layer) |

Before that, `adb install` may say:

| | |
|---|---|
| `INSTALL_FAILED_UPDATE_INCOMPATIBLE` | the one on the phone has another key: `adb uninstall io.github.atlas_maps_app.atlas` first |
| `INSTALL_FAILED_OLDER_SDK` | Android before 10 |
| `INSTALL_FAILED_NO_MATCHING_ABIS` | not a 64-bit ARM processor, or an Android of 32 bits on one |
| `INSTALL_FAILED_USER_RESTRICTED` | the second switch of a Xiaomi, Redmi or POCO is off: "Install via USB" |

**Each line of measurements** is one flight, in milliseconds:

| | |
|---|---|
| `every` | from one picture to the next, on average |
| `GPU`, `9 in 10` | how long the GPU works on a picture: half of them take no longer, and nine of ten |
| `build`, `record` | how long the processor works on one, before and in the engine: half of them take no longer |
| `programs`, `made in` | so many had to be made for the GPU on the way, and that took so long |
| `longest` | the longest picture was there for so long |

All of it is there twice. First the pictures wait for the display, as in flight. `every` should be
16.7 then at 60 Hz, and 8.3 at 120: more means that the phone does not keep up. A GPU with time to
spare slows down, and `GPU` says more than it could do. The second time nothing waits, and `every`
is what a picture costs. It should not be much more than `GPU`: if it is, the GPU's own clock
misses something ([measure](measure.md)). The last line is the globe once more. If that got slower,
the phone has got warm.

A line ends after ten seconds with what there is by then. Where a picture takes longer than half a second the
better qualities of that place are left out, and the log says so: some drivers take a GPU that works on one for two
seconds for one that hangs, and stop it. What a part costs is measured with the best quality that is left there.

`world at 0.9`, `world at 0.7` and `world at 0.5` are the same view, drawn at so much of its width and height and
[enlarged](pace.md#a-smaller-world-enlarged): 81 %, 49 % and 25 % of the pixels. Beside the line without a name they say what
each pixel costs, and what a picture costs without any. They are there where the four qualities are [one
program](pace.md#what-a-tier-still-says), in the place of three of them: over Europe, over Finland and under northern lights, with the air out of a table. All
lines together have to be over within a minute. With `--scale` it is that size alone, in every quality. Where the GPU cannot enlarge
a picture they are left out, and the log says so.

If programs were made on the way, a picture stood still for that, and `longest` says for how long.
What can be done about it depends on how much of that is `made in`, and only a phone can say so
([gpu](gpu.md#measured-and-not-taken-yet)).

`debug.atlas` takes the options of `atlas --window` too, such as `--tier 2` or `--no-aurora`, up
to 91 characters of them. (The space before the first one is for Android 10, whose `setprop` would
take it for an option of [its
own](https://android.googlesource.com/platform/external/toybox/+/refs/heads/android10-release/lib/args.c).)
With `--ground` and `--measure` all lines are about [the ground with a surface](ground.md#what-a-phone-is-asked), and `xtask apk --finer FILE`
makes a package that has finer ground in it for one part of the Earth.
`--requests` draws nothing and writes [every request that the program could ever
send](ask.md) into the log. It sends none: `--live kp` is refused, since there is no connection in
this program. The package has no permission for one, nobody who asks is in the library, and
`xtask apk` looks for both. ([The other one](#the-one-that-can-use-the-internet) takes `--live kp`,
in every start to which Android hands that.)

## Two threads

Android owns the loop of a program. It calls the activity on the main thread of the
process, and whatever it calls has to come back soon. The engine owns its loop, as it
does everywhere. So the whole program runs on a thread of its own, and the calls leave
word for it in one place behind a lock. It looks there once a round (`Window::poll`),
and sleeps on it when there is nothing to do (`Window::wait`).

Three calls wait for the program:

| call | waits until | for how long |
|---|---|---|
| `onNativeWindowDestroyed` | the program has let go of the window | as long as it takes; if the GPU hangs, four seconds |
| `onNativeWindowRedrawNeeded` | a picture that was begun after the call is on show, in the size that the window has then | a second at most |
| `onDestroy` | the program has ended | as long as it takes |

The first one is what everything else is built around. Nothing may be drawn into a
window once that call has returned. The program asks before each picture, and whenever
it wakes, what there is to draw into (`Window::follow_surface`). Before anything else it
lets go of what is not there any more: the engine waits for the GPU, and gives back its
swapchain and its surface. In the second one people would see an old picture stretched to
a new size. That it does not wait for ever is for programs that hang.

Four seconds are the two that a frame may wait, and the two that letting go of the window may take
after that. When both were in vain, whatever the GPU may still be using is left as it is, and the
program ends: the system takes all of it back with the process. After about five seconds Android
would ask people whether to end it.

The program never waits for the main thread, so the two cannot wait for each other. Input
is taken from its queue on the main thread as soon as it comes, and waits for nothing. Once the
program runs, looking for all of this asks for no memory (0 allocations, whatever happens).

A native window is counted, as most things of the NDK are. The program's thread may have
its address longer than Android says that it is there, so each one is kept in memory until
that thread has ended. Its pictures are not: Android lets go of them with the surface.

## A life

| what happens | what Android calls | what the program does |
|---|---|---|
| started from the launcher | `ANativeActivity_onCreate`, `onStart`, `onResume`, `onInputQueueCreated`, `onNativeWindowCreated`, `onNativeWindowRedrawNeeded` | its thread starts, waits for a window, builds the engine, draws |
| something else comes to the front | `onPause`, `onNativeWindowDestroyed`, `onStop`, `onSaveInstanceState` | lets go of the window, says where it is, sleeps until something happens. All else stays: the land is still on the GPU |
| and it comes back | `onStart`, `onResume`, `onNativeWindowCreated` | makes a surface and a swapchain, draws |
| Android makes it anew | the four above and `onDestroy`, or nothing, if it ends the whole process; then all that a start has, with what `onSaveInstanceState` gave | begins where it was ([below](#where-it-was)) |
| the phone is turned | `onConfigurationChanged`, `onNativeWindowResized` or not (below) | makes the surface anew |
| back | nothing. The system deals with it | ends; [from Android 12 on](https://developer.android.com/about/versions/12/behavior-changes-all) it goes to the background |
| the end | `onNativeWindowDestroyed`, `onStop`, `onDestroy` | ends |

A finger that is down and a key that is held when another program comes to the front are
let go (`Event::FocusLost`): Android tells somebody else when they are up.

If the program ends by itself, because something went wrong, it asks for the end of the
activity. If something in it fails that must not, the log says where and what, and then the
whole process ends at once, for which Android has a report of its own in the log.

## Where it was

Android may end an activity at any time and make another one in its place. That cannot be
[ruled out](https://developer.android.com/guide/topics/resources/runtime-changes), whatever the
manifest says: when the system needs the memory it ends the whole process in the background, which
phones with little of it do every day, and an activity is made anew when something changes that it
does not name. For people the program has never been away. So the flight goes on where it was.

What the flight itself has changed is kept: where the camera is and which way it looks, how far keys
have moved the time, and to what they have fixed the exposure, the parts, the quality and [how large the world is drawn](pace.md#what-chooses-the-scale). That is 92
bytes (`atlas_gate::Flight`). In every round of its loop the program leaves them with the window
(`Window::keep`), so they are there whenever the system asks (`onSaveInstanceState`), whatever the
program is doing, and nobody waits for it. The system keeps them, and hands them to the next activity.
They come from outside then, and are read as strictly as a file ([gate](gate.md)): what is not to the
last bit something that the program could have written is said to be so in the log, and the flight
begins at its start.

The options are kept with them, and compared. With others than before somebody wants to see something
else, and nothing is taken up. A part that somebody wants and whose file could not be read is looked
for again. Nothing else goes on: the ground does not glide any further, and eyes are used to the light.

**A newer package that is installed over an older one** gets what that one has left. What somebody has
switched stays as it is, and a part that is new is as at every start: it was not on when that was left, but nobody
has switched it off. So the flight also says which parts there were. (A version with more to say, such as how large the world is drawn, says it at the
end, and reads what those before it have left.) (Until 2026-12-25 it did not. What such a
version has left is not taken up, and all of it begins once as at the first start.)

## The size of the window

`onNativeWindowResized` is not enough. `NativeActivity` compares the new size with one that
it has remembered, and it remembers one only when it finds another window in the place of the
old one. So the call also comes when nothing has changed, and does not come when a window
is again as large as it was then. The window is measured with every call that may have to do
with its size: that one, `onContentRectChanged`, and `onNativeWindowRedrawNeeded`.

Another size is another surface here. A surface of Vulkan would learn about it too late:
Android's keeps the size that the window had when the surface was made, or when it was last
presented to. So a surface that is resized would first get one picture of the old size.

## Vulkan on Android

On Android the system makes surfaces and swapchains, not the driver. What the engine does
differently there ([present](present.md)) is in no program for another system.

**Pictures are drawn turned.** The display of a phone is read out in the way it was built, however
it is held. When it is turned, somebody has to turn every picture. If the program does not, the
system does: with a part of the display hardware where there is one that can, and with a pass of
its own over the whole screen where there is none, or with too much to do. Google
[writes](https://developer.android.com/games/optimize/vulkan-prerotation) of games on a Pixel 4 XL
that this took 1 to 3 ms from their frames, and that the clock of the GPU went down by 40 % when
they turned their pictures themselves. Arm
[measured](https://github.com/KhronosGroup/Vulkan-Samples/tree/main/samples/performance/surface_rotation)
on a phone with a Mali-G72 how long the GPU stood still for want of memory: 12 % of the time for
reading and 7 % for writing, against 22 % and 17 % when the system turned the pictures.

The surface says how far the display is turned (`Engine::turn`). The camera is rolled by as much,
and the width of the picture becomes its height (`build_frame_turned`). For the world that is all: the
same programs draw the same triangles with the same calls. Names are not of the world. They stand
upright in what people see, and are chosen for the room that there is in that, so the same ones are
in the same places however the phone is held. For each way to turn a display they have a program of
their own, and are the same there to the last bit ([names](names.md#how-it-is-drawn)).

The world is not. Of 192 x 120 pixels of the globe up to 0.3 % differ by one step of 255; with land,
lakes, ice, rivers and borders up to 1.3 % differ, in one of the four samples of a pixel that an
outline goes through. The patterns that follow the pixels of an image (dithering, the grain of the
aurora) lie otherwise.

**When the display is turned**, a quarter turn gives the window another size, and so a new surface
(above). For half a turn Android calls nothing: the size is the same. But it answers the next
present with `VK_SUBOPTIMAL_KHR`, from Android 10 on. Then the engine asks the surface, and makes
a new swapchain before the next frame. One picture is turned by the system meanwhile.

**The size that a surface says may be old** (above). After it has made a swapchain the engine
asks once more, so that a program that only calls `resize` gets there as well, one picture later. What
the land needs for each pixel is made for that one picture, too: without it the picture would be refused,
and the program would take the land away for good. (Here that takes a window that changes in the moment
between its new surface and the first picture on it.) On a Redmi 9A it does not help to ask again:
[PPSSPP](https://github.com/hrydgard/ppsspp/blob/master/Common/GPU/Vulkan/VulkanContext.cpp)
has found that its surface says at once how the display is turned, but keeps the size of before. Here
another size is another surface, so nobody listens to the old one. A test plays such a phone.

**Three images**, or as many as the system wants at least: one is on show, one waits, one is drawn
into. With two, a frame that takes a little too long costs a whole second one. Arm
[shows](https://github.com/KhronosGroup/Vulkan-Samples/tree/main/samples/performance/swapchain_images)
a Mali-G72 going from 30 to 60 frames per second with the third.

**The format** is eight bits per channel (`R8G8B8A8_UNORM`), the first one that every Android
lists. Frames are shown in turn (`FIFO`), one for each refresh of the display. The one way to put
a window over others that Android offers is `INHERIT`; every pixel is opaque.

**Every pixel of the window is drawn**, however many there are: 1440 x 3120 on the first real phone. While something moves the engine may draw the
world smaller than the picture and enlarge it, as far as this GPU would be late for all pixels. Names have all of them also then, and at rest
everything has ([pace](pace.md#what-chooses-the-scale)). `--scale 1` never draws it smaller, and a number from 0.5 on always as much.
(Until 2026-12-25 a picture had no more than 1080 pixels across, and the display enlarged it, unless `--high-density` was given. That option
is still understood. It asks for what there is anyway.)

**Old drivers of PowerVR's** (before 1.386.1368) show garbage if an image is not so many times 32 pixels
wide, and hardly a phone's display is. They get the next narrower ones that are, and lower ones in the
same proportion: 704 x 1564 pixels for a window of 720 x 1600. Android stretches them to the window, by
2.3 % on displays that are 720 or 1080 pixels across, and does it in each direction by itself. So what is
round stays round, to half a pixel. Fingers still have hold of the ground that is seen under them
([drivers](../DRIVERS.md#known-of-phones-drivers)).

**A wait for the next image has a limit**, like every wait of the engine: what is left of the frame's
time, but in whole eighths of the frame's limit for as long as there is one left. So it is the same
number in every ordinary frame. Android's own layer
[hands it on](https://android.googlesource.com/platform/frameworks/native/+/refs/heads/main/vulkan/libvulkan/swapchain.cpp)
to another process whenever it is another one than before. [Android
10](https://android.googlesource.com/platform/frameworks/native/+/refs/heads/android10-release/vulkan/libvulkan/swapchain.cpp)
does not know that limit: it waits as long as it takes, and writes a line into the log each time that it is given
one. That would be a line for every picture, and a phone's log has room for so many. So there the engine says
that it waits without one (`Engine::wait_for_images_without_a_limit`), which is what happens anyway.

## Fingers and keys

Fingers come as `Event::Touch`, in points from the upper left corner, of which there are 160
to an inch (`AConfiguration_getDensity`), with Android's numbers and times. What they do to
the camera is in [camera](camera.md#fingers-touchhand). A finger that has been taken for a
gesture of the system's own, like the one that leaves the program, is `Cancelled`, which is
not the same as `Up`: it does not throw the Earth.

A finger moves up to several hundred times a second. While the program draws only the last place
of each is kept, and nothing is lost by that: what two fingers do begins where it was clear what they want, also
if nobody has looked just then ([camera](camera.md#fingers-touchhand)). If the program does not look for so long
that 256 events are waiting, they are all forgotten, and nothing counts as held.

**The program looks at them last.** A finger goes on while a picture waits for those before it. So the program waits
first, until the GPU is nearly done, and then looks where the finger is
([pace](pace.md#how-old-the-input-is)). Until 2026-12-24 it was the other way round, and the first log of a real phone
came with the words that dragging lags. By the model a picture that takes 20 ms was seen 53 ms after the
program had looked, and is seen after 38 now. If the GPU is quick the program waits for the display, too: it begins a picture
when no more than one finished one waits. And it asks the display when it has shown each. `seen after 47 ms` in the log
means that so much time went by, by the phone's own clock, from when the finger was there until a picture of that was on
the display. With each event Android says when it was. Without a new one, when the Earth goes on by itself, this counts from when the
program looked. It does so, too, if what Android says has not come yet or was more than two seconds ago, for that cannot be right.
It is more than the model says, also if all is as reckoned: that ends when the display takes a picture, and by Android's
own account the glass shows it one or two refreshes later. And the first line of a movement may still speak of a picture from before it.

The log of Atlas Debug has one number more in these lines, where the scale goes by itself. `3 late for no reason` are the pictures of the last minute that came
half a refresh late or more though the GPU says that it had been done in time, and the program had. Something else was busy then, or [what the GPU or the system says is
not so](pace.md#what-it-does-not-see).

**A finger that lies still may go on at any time.** As long as one does nothing better is drawn, and nothing at all if
nothing changes: the best picture comes 0.3 s after it has left. In that log the finger lay still for a moment 150 times in
five minutes. The program was one of before, which drew the best picture at once. It took the GPU 0.11 to 0.16 s each time,
and whoever dragged on waited for it.

Keys come from a keyboard, if there is one, and are the same as on a Mac. All others, like
the volume or the key for back, are left to the system, which does what they are for.

## What the program does differently there

It is `atlas --window` ([window](window.md)), entered another way: `crates/atlas_android` is the
library that Android loads, and has nothing in it but the function that Android looks for.

- **The view is 35 degrees wide along the shorter side** of the screen, however the phone is held,
  and begins 17,000 km up. The globe takes 90 % of that side then, as it does of the height of a
  window on a desk. Nothing gets larger or smaller when the phone is turned.
- **Fingers let go when the phone is turned.** The ground is somewhere else on the screen then.
- **A surface that is lost is given up**, and there will be another one: for the next window, or a
  little later for the same. The first time that is after 50 ms, then after twice as long, and so
  on. After seven times without a picture the program ends, which people see. It does not matter what
  it is that does not work: making the surface, making its swapchain, or getting and showing an image.
  The log says each time what it was, but not more than once in a second. The same holds while the
  engine is still being made.
- **No frame waits for longer than two seconds**, for the GPU or for the display. Then the log says so,
  the program looks what the system wants meanwhile, and tries again. (On a desk that would be half a
  minute.) Before a picture it may also wait a quarter of a second for the GPU and another one for the display. Its last wait,
  when it ends, has the same limit of two seconds. So if all of these come together it is 4.5 of the five seconds after which
  Android asks people whether the program should go.
- **In motion the first pictures are the cheapest ones.** What a GPU can do is only known when it has
  drawn something, and better pictures come as soon as it has shown that it has the time for them
  ([frame](frame.md#adaptive-quality-controller)): after 30 pictures the next quality. A desk begins
  with the third of the four. On phones that are [only computed](pace.md) that would make fewer pictures at
  first, and hardly ever better ones later. At rest the best one follows after 0.3 s, as on a desk, where it
  is another picture ([without a table for the air](pace.md#what-a-tier-still-says)). So what a phone draws first of all is
  cheap, too, and there soon.
- **What it has to say goes to the log.** Before anything else the phone, its Android and the options. As soon as
  there is an engine, and before there is anything to draw: the GPU, the version of its Vulkan, of its driver
  and who made it, size, density and refresh rate of the display, what the images are, and how fine the
  GPU's clock is. Then each program for the GPU, before the driver is given it and once it is there: some drivers
  [crash](https://raw.githubusercontent.com/google/dawn/main/src/dawn/native/vulkan/PhysicalDeviceVk.cpp)
  over one that others take, and the last line says then which it was. With the first picture, how long people
  waited for it, and for how much of that programs were made. Twice a second while something moves, where
  that is, how good and how many the pictures are, how long the GPU works on one, and, where the display tells, how
  long after the finger was there one was seen. What went wrong has the priority of an error (`ANDROID_LOG_ERROR`), and
  all else that of an information. A program for desks has nothing of this.
- **It measures itself** if it is asked to with `--measure` ([above](#the-first-run-on-a-phone)).
  That is a program of its own in `crates/atlas_app/src/fly/measure.rs`, about 9 KB of the library. A
  line takes 1.2 seconds, of which the first 0.3 do not count. Light and shadow on the ground, which come
  little by little otherwise, are all there with the first picture. If the window goes, or the phone is
  turned, the line begins anew. With `--frames 600` it is so many pictures instead, always the
  same ones, with a sixtieth of a second between them. Whatever happens it comes to an end: a line takes ten
  seconds at most (with `--frames` ten seconds since its last picture), what takes longer than half a second is not
  tried any better, and if there has been no picture at all by then the program ends with an error.

There is nothing to press. What the keys do on a desk (parts on and off, the time, the quality)
needs a keyboard here, or an option at the start. Buttons would be places on the screen where a
finger posts the event of a key, which the program takes as it takes one from a keyboard, and what a
part does with its key need not know of them. The letters for what they say are there since there are
names.

## Files

The land, the lakes, the ice, the rivers, the borders, how high the ground is, the names, their letters and
the stars are in the package, and stay there: nothing is copied to anywhere, and nothing else on the phone has a path to
them. Android hands out what is in them (`AAssetManager_open`, `AAsset_read`, `AAsset_close`), and
`atlas_window::Shipped` makes something of it that can be read once, from the beginning to the end,
like any file. From there the bytes go the way that they go everywhere: into memory up to a limit,
and through the gate ([gate](gate.md)). `crates/atlas_app/src/land.rs` is the only place that asks
for them, and a test sees to that.

A file that is not in the package is not shown, one that cannot be read is said to be missing
(`no lakes: ...`), and the rest is drawn. With an option a file from elsewhere can be named, by its
path; a name without a folder is that of a file in the package.

The land and all that is on it may be one file as well (`--world FILE`), of which only what is in view is in memory
([store](store.md#in-the-program)). Out of the package that is all of it, since the system hands out a file from its
beginning to its end, and so it may not have more than 64 MB there. A thread of its own unpacks it. That one has
nothing to do with Android, and is not waited for when the program ends.

The files are in the package as they are. Compressed they would take 10 % less (the heights nothing at
all), and Android would have to unpack them with every start instead of mapping them.

## The package

`cargo run -p xtask -- apk` makes `target/apk/atlas.apk`, for phones with a 64-bit ARM processor and
Android 10 or later. It takes the NDK, the build-tools (35 or later) and a platform (36 or later) of
the SDK, Java, and what Rust has for such phones (`rustup target add aarch64-linux-android`); there is
no Gradle, and nothing comes from the net. (Google makes the first two for Macs, and for Linux and
Windows on Intel's processors. On other machines the command says so, and its tests ask for no more
than that.) What is in it:

| | bytes |
|---|---|
| `AndroidManifest.xml` | 2,796 |
| `assets/`: five maps, the names, the letters, the stars and three texts about licences | 6,694,257 |
| `assets/ground.heights`: how high the ground is, for [light and shadow on it](relief.md) | 2,889,614 |
| `lib/arm64-v8a/libatlas_android.so` | 752,520 |
| `res/` and `resources.arsc`: [the icon](#the-icon) | 6,060 |
| gaps, the directory, the signature | 19,016 |
| all of it (budget: 10,365,000, of which the library 754,000) | 10,364,183 |

The library's budget was 440,000 bytes before it could show [the Earth out of one file](store.md). That takes 50,696
here, and 51,104 [on a Mac](app.md#how-large-it-is). And it was 490,000 before [the air of a picture came out of a
table](atmosphere.md#the-table), which takes 20,648 here, and 19,365 on a Mac. What [the first phone's
log](../PHONES.md#what-the-first-phone-said) asked for takes 6,152, and nothing on a Mac. That was 40 bytes over 510,000, and
all of it was over its 10,100,000. So both budgets became larger, 520,000 and 10,120,000. The image for
[northern lights](aurora.md#out-of-an-image) has taken 3,568 of that. They were 592,000 and 10,190,000 once there were
[buildings](houses.md): what reads and draws them takes 70,616 here, and 63,100 on a Mac, though none come with it. And they
were 616,000 and 10,210,000 once [the ground had a surface](ground.md) if somebody asks for it: 27,440 here, and 18,600 on a Mac. Its finer
levels for a part of the Earth take 20,320 more, and 18,800 on a Mac. Asking a phone what all that costs takes 4,536 here, and the library may have
640,000 since then. The slopes of its corners take 2,840 of them. Both budgets were 656,000 and
10,262,000 once [fingers held that ground and the camera stayed above it](ground.md#the-camera), which takes 11,592 here and 4,700 on a Mac. They were 660,000
and 10,270,000 once [northern lights came out of their image](aurora.md#out-of-an-image) without a table of the air as well, and on some GPUs from everywhere,
which takes 1,040. Both got 6,000 and 4,000 more when the world could be [smaller than the picture](pace.md#a-smaller-world-enlarged): that takes
9,080 here, and 7,300 on a Mac. And as much again when the program [chose by itself how much smaller](pace.md#what-chooses-the-scale), which takes 8,848 here and
6,100 on a Mac. That [names stand on it](names.md) takes 1,600 more. And the option that asks [how strong the northern lights are](ask.md) takes 2,208, although no phone
can ask yet: it is refused, and a number out of a file says more of itself than before.
All of it was 10,230,000 until [all low land was land](heights.md): that takes 6,984 in the heights, and 16,384 here, for the
library begins at a multiple of that. And the budgets were 676,000 and 10,287,000 until that ground could be
[as fine as it was surveyed](ground.md#more-than-one-place), in several places at once, and [was rock and snow](ground.md#what-it-is-made-of) high up:
5,192 here, and 5,300 on a Mac. For all of it that is two steps of 4,096, because the signature begins at a multiple of that.
They were 682,000 and 10,295,000 until the program could show [what covers the ground](cover.md), which takes 45,376 here, and 41,000 on a Mac,
though no map of it comes with it either.
They were 728,000 and 10,340,000 until there were [photos of the ground](photos.md): what reads and draws them takes 26,664 here,
and 24,800 on a Mac. None come with it.

Nothing is compressed, because Android maps the library and the maps from where they are. For that
the library begins at a multiple of 16 KB, and so does each of its parts: since Android 15 there
are phones with
[pages of memory of that size](https://developer.android.com/guide/practices/page-sizes). 67,352
bytes of the library are the tables by which Android finds its way back through the program after
a crash, and writes it down. They are what makes a report from a phone worth something.

### The icon

[The drawing](icon.md) comes with the package as shapes, and Android draws it itself, in every size. So there are no pixels in the
package. It is an [adaptive icon](https://developer.android.com/develop/ui/views/launch/icon_design_adaptive): space behind, the globe
with the A in front, and the phone cuts out its own shape of both. A third layer is the A in its ring in one colour, for the phones on which every
icon can take the colour of the wallpaper (Android 13 and later).

| | bytes |
|---|---|
| `res/drawable/foreground.xml`: the globe and the A | 2,824 |
| `res/drawable/one_colour.xml`: the A in its ring | 1,188 |
| `res/drawable/background.xml` | 572 |
| `res/mipmap-anydpi-v26/icon.xml`: which layer is which | 548 |
| `resources.arsc`: the list by which the manifest names it | 928 |

They lie in the gap before the library. So the package became larger by 355 bytes, and not by 6,060. That gap has 7,285 bytes left:
with more than that before the library the package becomes larger by 16,384 at once. `aapt2` compiles all of them out of what
[`android.rs`](../../xtask/src/icon/android.rs) writes. Before a package is signed they are read back out of it: they have to be the shapes of
this program's drawing, and nothing else may have a number in the list. The debug package's has a
bar of another colour. No phone has shown the icon yet.

**Android 10** (API level 29) is the oldest because 64-bit phones that are not short of memory have to
have [Vulkan 1.1](https://source.android.com/docs/core/graphics/implement-vulkan) from then on, because Google
[recommends](https://developer.android.com/games/develop/vulkan/native-engine-support) no older
one for it, and because the display only says from then on that it has been turned (above). The
functions of the system that the program uses have all been there since API level 24.

**The manifest** ([`xtask/src/apk.rs`](../../xtask/src/apk.rs)) says that the program is a
`NativeActivity` of the system's without any Java of its own, that it asks for no rights, and that it
needs Vulkan 1.1. It is written for Android 16 (API level 36): a newer Android treats it as one that
knows what has changed until then, and nothing after. With `adb` one can put Vulkan's validation layer
in front of the driver, although nobody can look into the program otherwise.

**When something changes** Android ends an activity and makes another one, unless the manifest says that
the activity sees to that change itself. This one does for all that Android 16 has a word for, among them
the phone being turned, a keyboard, another language and the night, but for two:

- `density`. A living activity would not be told the new one: whoever has the files of an activity keeps
  the numbers of the time when it was made ([links](#sources)).
- `resourcesUnused`, which stands for every change that there is or will be. Its own
  [page](https://developer.android.com/guide/topics/manifest/activity-element) calls it "probably not the
  flag you want", because it puts all the others out of force.

A new wallpaper is the doubtful one. Since Android 12 the system takes its colours from it, and
[makes activities anew](https://commonsware.com/blog/2021/10/31/android-12-wallpaper-changes-recreate-activities.html)
for that: the change is one of `assetsPaths`. Programs may name it since Android 16. Android 12 knew it by
[the same number](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android12-release/core/java/android/content/pm/ActivityInfo.java),
but did not want programs to use it. Whether Android 12 to 15 go by it all the same, only a phone can show.

If the activity is made anew, for this or for whatever a later Android has thought of, a few seconds are
lost and nothing else: the flight goes on where it was ([above](#where-it-was)).

**The key** that it is signed with is made when there is none (`target/apk/key.p12`), and is worth
nothing. A phone takes a package in the place of another only if both have the same key. If it is
gone, the program has to be removed from the phone first. That holds as well for going from a release to a package that you have made, and back:
releases are signed with [a key that lasts](../RELEASES.md#the-key-of-androids-packages), which is not in here.

**It is read back** before it gets its name, with the tools of the SDK and the gate
([gate](gate.md)). There may be nothing in it but the files above; those of the repository are
compared with it byte for byte. What the manifest says is compared, line by line, with
[what it should say](../../xtask/src/apk/manifest.txt), which is written down a second time for
that. The library may show nothing but the one function that Android
looks for, may need no other library than five that every Android has, and no function that
Android 10 does not have (the NDK has a list for every version). Large pages, both budgets, and
that no path of this machine is in there, are looked at as well. A test makes a
package with each of these mistakes, 21 of them in the manifest. `apk --check FILE` does the same
with a package that is there, and `xtask ci` makes and checks the real one.

**For finding out what is wrong on a phone** `apk --debug` makes [another one](debug.md#the-package) in the
same way, which can be there beside this one, and has a key that is the same everywhere.

### The one that can use the internet

`apk --internet` makes `target/apk/atlas-internet.apk`: the same program, and in it [a page with a switch](internet.md). Whoever turns
that on has the northern lights as strong as they are now, for which [one server](ask.md) is asked 24 times a day at most. It is a package of
its own so that nobody has to believe a switch: **the one for everybody has no permission for a connection, and nobody in it who could
ask for one.** Android asks nobody about this permission. It [gives it when a program is
installed](https://developer.android.com/guide/topics/permissions/overview#normal), and its page about the program names it.

| | for everybody | with internet |
|---|---|---|
| what Android calls it, its icon, its number, its key | the same | the same |
| its version, which Android's page about the program shows | the number alone | with `-internet` at its end |
| what it asks Android for | nothing | `android.permission.INTERNET`, and nothing else |
| connections that are not secret | nobody has any | forbidden (`android:usesCleartextTraffic="false"`) |
| its library | 725,856 bytes | 808,744 |
| all of it | 10,339,607 bytes | 10,421,527 |

- **Each goes over the other** if somebody changes their mind, for both have the same number and the same key. What the program
  has kept stays then. So whoever has turned the switch on, goes to the package for everybody and comes back finds it turned on.
- **Both are read back.** The one for everybody is refused if it asks for any permission, or if in its library there is one of five
  words that only the other one has: the names of the two threads that ask, two that Java is asked for, and what somebody agrees to who
  turns the switch on. The other one is refused if one of these is missing, if it asks for anything but this one permission, or
  if it does not forbid connections that are not secret. Neither of them may have one of the system's own functions with which a
  connection begins (`socket`, `connect` and what looks for addresses): that is Java's business, which asks Android whether the
  program may.
- **Neither can hand anything to another program**, which could carry it away without any permission, as a browser does. The one for
  everybody has no word in it with which Java could be asked for something (`java/`), and the one with internet none of what it takes
  to start others (`android/content`). Only the debug package has that: it hands on its log.
- **What it takes more**: [83,000 bytes of the library](internet.md#what-it-costs). Its library may have 100,000 more than the one for everybody. All
  of it may have 16,384 more than that: the manifest is longer, and the library behind it begins at a multiple of 16 KB.
- The debug package can have all of it, too (`apk --debug --internet`). No release has such a one.

A release has three packages: this one, the one for everybody, and the debug package (`xtask release --phone`).

`target/apk/symbols` has the library with the names of its functions, and `target/apk/symbols-internet` that of the other
one. In the report of a crash there are only addresses; `ndk-stack -sym target/apk/symbols` puts the names to them.

## What else is asked of the system

- **The refresh rate**, by `AChoreographer_registerRefreshRateCallback`. It is there from
  Android 11 on, so it is looked for by name when the program starts. Before that, and until
  it has called, the rate is taken to be 60, and also if there should be nobody to ask. Pictures
  are begun by it only if it was said ([pace](pace.md#how-old-the-input-is)).
- **Options**, which a phone has no command line for: the property `debug.atlas`, which `adb` may
  [write](https://android.googlesource.com/platform/system/sepolicy/+/refs/heads/main/private/shell.te)
  and every program may
  [read](https://android.googlesource.com/platform/system/sepolicy/+/refs/heads/main/private/domain.te).
- **That the screen stays on** while the program measures itself: nobody touches the phone then.
- **The log**, under the name `atlas`.

## The declarations are those of the headers

As for Vulkan ([vk](vk.md)), nothing is trusted to memory. `cargo run -p xtask -- abi` has
the NDK's own C compiler compare every function, field, callback and constant with the
headers, for the oldest Android that the program is for (API level 29), and writes down what
it accepted (`crates/atlas_window/abi/ndk.txt`). It also has to reject fourteen tables with one
mistake each. A test requires that the declarations are, line for line, what was accepted.

That compiler also knows from which version on each function is there. What is not in the
oldest one is refused, unless it is declared as something to be looked for when the program
runs, and then it has to be there from exactly the version that it names.

`xtask ci` does none of this, because the headers are not on every machine.

## The stand-in

`crates/atlas_window/src/android/stand_in.rs` plays Android: a main thread, whoever calls the
activity on it, and the 35 functions of the NDK. With the feature `stand-in` those take the place
of Android's, so that the very code that runs on a phone runs on this machine, call by call.
Only tests ask for that feature, and a test sees to it.

It is strict where a phone would crash or let a mistake pass for the moment. Windows, queues,
events, configurations and open files are addresses with nothing behind them, and no address is ever
that of something else again. Using one that is gone, giving one back twice or not at all, touching an
event that went to the keyboard on the screen first, or asking on the wrong thread is a fault, and
every fault fails the test. The names that people type, and the numbers of the keys, are written out in
it or in its tests: taken from the program they would have its mistakes. What is in a file comes in
pieces that are smaller than what was asked for. What an activity leaves has to be in
memory that `malloc` gave, and is copied and given back; what is left to the next one is written over
as soon as `ANativeActivity_onCreate` has returned. Whoever has an activity's files keeps the density
of the time when that was made.

Its Vulkan is `crates/atlas_vk/src/trace/android.rs`. It stands before the driver of this machine
and does what Android's own layer does, on top of a surface without a window:

- a window has one surface, and a surface one swapchain that can be used;
- the size of the window and how far the display is turned are known to a surface from when it was
  made, or given a swapchain or a picture last;
- a present says that the display is turned another way than its picture, and is silent about
  another size;
- what it offers (formats, present modes, numbers of images, ways to be put over others) is on
  Android's lists, and a swapchain that asks for anything else is a broken rule;
- whatever is done with a window that is gone is a broken rule, and fails the test;
- a test can look at what people would see: the picture that is presented, turned back as the
  display does it;
- a test can hold the GPU, which is then done with nothing that it is given: whoever waits for it waits until the test
  lets it go on, also if they wanted to wait for less. Vulkan allows that;
- a display may have refreshes, as many in a second as a test wants and not as many as Android says. Then it takes one picture at each,
  gives an image back when it takes the next, and tells of a picture as Android does: when four others have come after it, in
  Android's numbers, and to somebody who has asked how many there are. (Android 10 [looks for news only
  then](https://github.com/LineageOS/android_frameworks_native/blob/lineage-17.1/vulkan/libvulkan/swapchain.cpp).)

Where it could differ from a phone:

- It does what the sources of Android's main branch do, as they were read in December 2026.
  Older versions, and what manufacturers have changed, may call in another order. So the tests do not
  only take the usual ones, but also 1,000 random ones of up to 100 calls and twelve of 400, the same
  with every run.
- Its clock goes on when it plays that the phone sleeps, and the program adds the time of the sleep:
  what a real phone's clocks do then is not played.
- The driver under it is one for the CPU, and draws into its own images. What a phone's driver
  does with the engine's programs, how it shares memory with the display, and whether its
  tiles, its compression or its clock like what they are given is not known.
- Pictures are on show at once, but in the tests of that. On a phone they wait for the display, and for the system. How long
  it is from when a display takes a picture until it is seen is a guess: two refreshes.
- Its main thread has nothing else to do. On a phone the same thread also lays out the window,
  and has a limit: when it does not come back for about five seconds people are asked whether
  they want to end the program.
- Its functions cost nothing. How long a finger takes to the program is unknown.

`crates/atlas_window/tests/android.rs` has a program in it that draws nothing, but keeps to all
that `Window` asks for. It is started, given windows, turned, paused, sent away in the middle of a
picture, brought back and ended, once in the way that phones do it and then in 1,000 random ones
with fingers on the screen, more than 25,000 calls. After each of them it holds that nothing has
a window that is gone, that what people see has the size of their window, and in the end that
every window was given back and every finger arrived. And whoever gets what one of them has left finds
what that had kept last.

`crates/atlas_android/tests/program.rs` has the program itself in it, entered as Android does, with
the engine and a driver. What people see is held against the same picture drawn beside it, on no
display at all:

- with the phone held in all four ways, and turned from each to the next, also if it is one whose surfaces
  keep their old size;
- after a finger has pulled the ground along, and two have parted and gone around each other: the
  camera is where these fingers would have put it by themselves;
- after each thing that Vulkan says of a surface on a bad day (lost, out of date, not quite
  right, no image to be had), also while the engine is being made;
- after Android has made it anew, for another wallpaper, for a larger density with the phone turned
  meanwhile, and when the process had ended: the very first picture is the last one of before, and it
  goes on from there;
- after a finger has gone on while the program waited for the GPU: the next picture has its last place. And after it
  has lain still for 0.1, 0.5 and 3 s without anything being drawn;
- with what keys have changed, and with the sun where it should be after half a day of sleep;
- whatever the driver refuses to make: the log has the GPU and the name of that program by then;
- with the land, all that is on it and the stars out of the package, and with one of its files damaged;
- with the land and what is on it as one file, also if the GPU is late for it, and with one that is too large;
- with names, held in all four ways, and with the file of their letters damaged;
- while it measures itself, from one picture to the next: a line of the table is about the place,
  the quality and the parts that it names. The GPU's clock is played then, so what the line has to say
  of its times is known; the others agree with how long the processor was held up, and with the clock on
  the wall. And also if the display never has an image for it, or takes too long for each: then it ends all
  the same, and says so;
- while the display changes how often it shows a picture: the quality follows;
- when the program is started a second time before the first one has ended.

A window is taken away while a frame waits for the display. Nothing of the engine's is left on it
when that call returns; and it does return, if the display never has an image again. If the GPU never
finishes anything again it returns too, after no more than one further wait of two seconds, nothing that
the GPU may be using is destroyed, and the next activity in the same process draws. And in twelve
lives of 400 random calls each, with fingers and bad days, more than 500 windows go. After every
call nothing is left of a window that is gone, and every 50 calls people look at the right
picture. (In December 2026 another 288 such lives were run once, 115,200 calls, with the same
result.)

With the Vulkan SDK at hand, `xtask validate` ([TESTING](../TESTING.md)) has Khronos's validation
layer watch this file and `tests/e2e/tests/turned.rs`, as it does all that draw. About what the engine
does differently on Android it has nothing to say. It found a mistake in the stand-in, which is
mended. And it says of each swapchain that the driver's surface does not have its format, which is
true: it is from Android's list. Another layer of the SDK takes away what a device does not have.
With no more than Android's profile of 2022 asks for, or than Vulkan 1.1 does and a swapchain, both
files passed as well (once, in December 2026).

## Known flaws

- What has changed since the logs of the first two phones has not run on any (above).
- On Android 10 the log does not say after how long a picture was seen. That system would tell, but from then on it calls a
  window through a null pointer when a swapchain is replaced, as when the phone is turned upside down, and the program is
  gone. So its display is not asked. (A reviewer found this in [its
  source](https://android.googlesource.com/platform/frameworks/native/+/refs/heads/android10-release/vulkan/libvulkan/swapchain.cpp),
  `DestroySwapchainKHR`, before it had happened to anybody.)
- **What Android says of the refresh rate is believed.** If it named a lower one than the display has there would be fewer
  pictures, for none is begun while more than one finished one waits: with a quick GPU and 120 Hz 107 in a second if it said 100, and 75 if it said
  60, by a reviewer's simulation around this queue. The program itself does the same in front of a display of 30 Hz that is played here:
  with 20 Hz said it makes 22.9 pictures in a second, and with 10 Hz 12.6 to 13.0. Whether a phone ever says it wrong is not known.
- At 120 Hz the processor and the GPU have to be done within two refreshes together, for the program looks at the fingers only when
  the GPU is nearly done. By the same simulation 8 ms for each make 111 pictures in a second, where it was 120 before.
- A finger that begins at the left or right edge of the screen may belong to the system: there it
  means "back".
- Where the camera of the phone is cut out of the screen, Android 10 to 14 leave a black bar: the
  window ends [before it](https://developer.android.com/develop/ui/views/layout/display-cutout).
  From Android 15 on it is all of the screen.
- Only the ground goes on when a finger lets go in motion. Pinching, turning and raising stop at
  once.
- **Where a finger is the program learns 5 ms late, and up to one refresh more.** Android keeps moves until the next refresh, and
  then says where the finger was 5 ms before that. So the place is 5 to 13 ms old at 120 Hz when the program looks, and 5 to 22 at 60 Hz.
  (Both were read in a public copy of Android 14:
  [ViewRootImpl](https://github.com/LineageOS/android_frameworks_base/blob/lineage-21.0/core/java/android/view/ViewRootImpl.java),
  through which the events of an activity without Java go as well, and
  [InputTransport](https://github.com/LineageOS/android_frameworks_native/blob/lineage-21.0/libs/input/InputTransport.cpp).) The log counts it,
  the model of a phone does not. What the touch screen itself needs neither has. Since Android 11 a view can ask for moves as they come
  (`requestUnbufferedDispatch`). Here nobody asks, for that is a call into Java, and no log has shown yet what it would be worth.
- A picture shows where the fingers were when it was begun, not where they will be when it is seen. That is as long as it
  takes the GPU, and one or two refreshes of the display more. With a GPU that is quick it is three refreshes, for one finished picture
  always waits, so that none is missing if the next takes longer ([pace](pace.md#how-old-the-input-is)).
- Nothing can be switched on or off by touch (above).
- If the GPU stops working (`VK_ERROR_DEVICE_LOST`) the program ends, and has to be started again.
- In motion the quality may stay the lowest one on phones that could do better. Many GPUs slow down until
  the work at hand keeps them busy, and then nobody can tell how much room there is: of the phones that
  are [only computed](pace.md#governors) none gets beyond the first one. If a GPU does not say how long a
  picture took, nothing better is even tried.
- At rest without [a table for the air](atmosphere.md#the-table) a phone draws the best of the four qualities, however long
  its GPU takes for that, and a
  finger that comes down meanwhile waits for it. It should be the best one that takes less than a tenth of a second, by
  the last time of the GPU and by what the qualities cost. It takes 0.4 seconds on the weak one of the phones that are only
  [computed](pace.md#the-phone).
- A driver may take a GPU that works on one picture for two seconds for one that hangs, and stop it
  ([Qualcomm's](https://android.googlesource.com/kernel/msm/+/a80b2e0035e75c0460b54e2217ca0104631d547d/drivers/gpu/msm/adreno_dispatch.c)
  does). By our reckoning none comes near that, and where a phone that measures itself needs more than half a second
  it does not try anything better. But nothing measures before the first picture.
- On a phone without Vulkan 1.1, or whose display takes no picture as the engine makes them, the program
  closes again. Why is only in the log: a message on the screen would take Java. (Stores go by the
  manifest, and `adb` [does
  not](https://developer.android.com/guide/topics/manifest/uses-feature-element).)
- Whoever has flown higher than 1,000,000 km, which takes a keyboard, begins at the start when Android
  has made the program anew. And what Android keeps is gone when people wipe the program away.
- When memory is low the program is told, says so in the log, and does nothing about it.
- It has no picture of its own among the programs of a phone: Android shows its usual one.
- While the engine is being built the main thread waits if the window is taken away. On a slow
  phone that may be long enough for Android to ask whether the program should be ended.
- A mouse is a finger while its button is down. Its wheel does nothing.
- One activity has one window. Presentations on a second display are not known to it.
- What chooses how large the world is drawn in flight has been tried on phones that are only computed ([pace](pace.md#what-chooses-the-scale)), and on no real
  one. `measure it` has lines with a smaller world, for the first log that can say more.
- Frames follow the display and nothing else. The system's hints about heat are not used, and neither are those about when to
  begin a picture (`Choreographer`): the program reckons that by itself. On Android 10 it does not, for there it does not know
  how long a refresh is.

## Sources

- [`NativeActivity` in the NDK](https://developer.android.com/ndk/reference/group/native-activity):
  which calls there are, and on which thread.
- [`android_app_NativeActivity.cpp`](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/core/jni/android_app_NativeActivity.cpp)
  and
  [`NativeActivity.java`](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/core/java/android/app/NativeActivity.java):
  what they do, and when `onNativeWindowResized` comes.
- [`android_view_InputQueue.cpp`](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/core/jni/android_view_InputQueue.cpp):
  the input queue.
- [`Surface.cpp`](https://android.googlesource.com/platform/frameworks/native/+/refs/heads/main/libs/gui/Surface.cpp)
  and
  [`swapchain.cpp`](https://android.googlesource.com/platform/frameworks/native/+/refs/heads/main/vulkan/libvulkan/swapchain.cpp),
  the latter also as it was in Android 10 and 13: when a surface learns about a new size, what it
  offers, and what presents and waits answer.
- [Vulkan pre-rotation](https://developer.android.com/games/optimize/vulkan-prerotation), and the
  samples of Khronos and Arm for [turned
  surfaces](https://github.com/KhronosGroup/Vulkan-Samples/tree/main/samples/performance/surface_rotation)
  and [numbers of
  images](https://github.com/KhronosGroup/Vulkan-Samples/tree/main/samples/performance/swapchain_images).
- [`ActivityInfo`](https://developer.android.com/reference/android/content/pm/ActivityInfo): what may
  change without an activity being made anew. That whoever has its files keeps the old density is in
  [`ResourcesManager.java`](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/core/java/android/app/ResourcesManager.java);
  that its window goes before `onStop` in
  [`Activity.java`](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/core/java/android/app/Activity.java)
  and
  [`ViewRootImpl.java`](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/core/java/android/view/ViewRootImpl.java).
- What changes for programs that are written for [Android
  15](https://developer.android.com/about/versions/15/behavior-changes-15) and [Android
  16](https://developer.android.com/about/versions/16/behavior-changes-16): they always have the
  whole screen, and the key for back does not come any more.
