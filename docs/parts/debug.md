# The debug package (`atlas_window::debug`)

Until now a log came from a phone only with a cable, `adb` and eight commands ([the first start](../FIRST_START.md)).
The debug package does it with a finger: another program beside the one for everybody, with [a panel](panel.md) over the
picture, a log that is kept, and a way to hand it on. One phone has run it so far, for eight minutes, and [its
log](../PHONES.md#what-the-second-phone-said-the-next-day) has come out of it.

## How to get one

- **Every [release](../RELEASES.md) has one**, from 0.2.0 on, for everybody: `atlas-VERSION-android-arm64-debug.apk`.
- **On GitHub** the workflow "debug package" (`.github/workflows/debug-package.yml`) makes it out of any branch, when
  somebody of the project says so: `gh workflow run debug-package.yml`, or "Run workflow" on [its
  page](https://github.com/atlas-maps-app/atlas-engine/actions/workflows/debug-package.yml). The page of that run then
  has it, for 90 days and for whoever is signed in to GitHub, as one file and not in an archive, and says its SHA-256.
- **Here** `cargo run -p xtask -- apk --debug` makes it, out of what is here:

```sh
cargo run -p xtask -- apk --debug                    # makes target/apk-debug/atlas-debug.apk
cargo run -p xtask -- apk --debug --out FOLDER       # and puts it there as atlas-debug-COMMIT.apk
cargo run -p xtask -- apk --debug --finer FILE       # with finer ground for a part of the Earth in it (more than once: for more parts)
cargo run -p xtask -- apk --debug --internet         # one that can use the internet as well, if somebody turns that on (internet.md)
cargo run -p xtask -- apk --debug --check FILE       # looks at one that is there
```

**How it gets onto a phone**, without a cable: open the page of the release or of the run in the phone's browser and
tap the file, and then the file that it has fetched. Android asks once whether the browser may install programs, and
each time whether this one is to be installed. It asks for no rights. (Android wants to know who has made a program,
[from 2027 on](https://developer.android.com/developer-verification) everywhere. Of this one nobody can say that. It
will then take [`adb install`, or a switch for people who know what they do, which takes a
day](https://developer.android.com/developer-verification/guides/faq).)

## The package

It is made as [the one for everybody](android.md#the-package) is, by the same compiler with the same settings, and out
of the same files. So what it measures is what the other one would. What is not the same:

| | for everybody | the debug package |
|---|---|---|
| what Android calls it | `io.github.atlas_maps_app.atlas` | `io.github.atlas_maps_app.atlas.debug` |
| [its icon](icon.md) | the bar of the A is green | the bar of the A is orange |
| what is under its icon | Atlas | Atlas Debug |
| its version | `0.1.0` | `0.1.0-debug-0123abcd`: from which commit it is |
| its number for Android | a larger one for each version | always 1 |
| the names of its functions | in a file beside it | in its library |
| its key | in a release [one that lasts](../RELEASES.md#the-key-of-androids-packages), else of the machine that has made it | [in this repository](../../xtask/src/apk/public-key-proves-nothing.txt) |

- **Both can be on one phone.** For Android they are two programs, each with files of its own.
- **Each debug package takes the place of any other**, and the logs stay. For that Android wants [the same
  key](https://developer.android.com/studio/publish/app-signing) and [no smaller
  number](https://developer.android.com/studio/publish/versioning), so one can also go back to an older one. The key is
  there for everybody, wherever a package is made. So **it says nothing about who has made one**: whoever wants to know
  that has to compare the SHA-256 of the file with what its maker says. The one for everybody is refused if it is signed
  with this key, for then anybody's could take its place.
- **It says from which commit it is**, in its version, in the first line of its log and in the name of its file; if
  something is in it that is in no commit, with `-changed` behind it. All three have to be the same.
- **Android's report of a crash has the names of our functions**, for they stay in the library. That is what takes most
  of what it is larger.
- **It finds out whether the GPU draws right**, as far as that can be told: after `--measure` and after MEASURE it draws the same
  pictures twice, and the log says which of them [were not the same](panel.md#the-same-picture-twice).
- **Finer ground is there for whoever has a surface**, and needs no cable: if there is a file for that in the package,
  the ground [with a surface](ground.md) has it, whether that was switched on in the panel (DO, Everest) or by
  [`--ground`](android.md#what-else-is-asked-of-the-system). `--finer` can still name others, and then only those are drawn. The log says at each
  start that it is there. If the file is damaged the panel says so, and the land stays. Nothing switches the surface on
  by itself: such a package starts like every other, with land, lines and names. (Nothing lies on a surface yet, and
  from 2,000 km up one sees only sea on it.)

| bytes | for everybody | the debug package |
|---|---|---|
| the library | 675,064 | 1,083,072 |
| of that: the log, the panel, and the page after a start that has failed | | 136,160 |
| of that: the names of its functions | | 271,848 |
| all of it | 10,286,359 | 10,691,863 |
| budget for the library and for all of it | 676,000 and 10,287,000 | 1,100,000 and 10,710,000 |

It is read back like the other one, against [a manifest of its own](../../xtask/src/apk/manifest_debug.txt). In its
library there have to be some words that only the log has, and in the one for everybody there may be none of them.
`xtask ci` makes and checks both and the one [with internet](android.md#the-one-that-can-use-the-internet), and so does `xtask release --phone` for a release, with
nothing in it that belongs to somebody else: `--finer` is for a phone of one's own.

## Off means absent

All of it is behind cargo features, and nothing for everybody enables them:

| | |
|---|---|
| `atlas_android/debug` | the library for the debug package. It is `atlas_app/debug` |
| `atlas_app/debug` | the panel, with what the next two have for it |
| `atlas_window/debug` | the log: what this page is about |
| `atlas_engine/panel` | what draws the panel |

Cargo unites the features of all that it builds in one call. So no package asks for one of these, not even for its tests
(`e2e_what_only_the_debug_package_has_is_asked_for_by_name`): the tests of the debug package are in files of their own,
`tests/debug*.rs`, which cargo leaves out without the feature. `xtask tests` and `xtask ci` build and run them in a
second call, and clippy looks at both programs, here and for Android.

The library for everybody has none of it. It had as many bytes with the log and with handing it on as before, 636,152 at that
time, and `xtask apk` refuses a package for everybody in whose library there is a word of the log, of the panel or of Java.

```sh
cargo test -p atlas_window --features debug --test 'debug*'
cargo test -p atlas_android --features debug,e2e/debug --test debug_ground --test debug_finer
```

What this package asks of Android beyond what every one does is declared in `ndk/debug.rs` and compared with the NDK's
headers like all the rest ([android](android.md#sources)), what it asks Java for in `ndk/java.rs`
([below](#without-any-java-of-our-own)), and how Java is asked at all in [`atlas_sys`](sys.md#java). In tests `stand_in/debug.rs` and `stand_in/java.rs` play both.

## The last lines

`debug::lines` hands over the last lines of the log, each with its number, and `debug::newest` says the number of the
newest: a panel looks there before each picture and draws anew only if it is another one. They are those that go to the
system's log, whoever writes them, word for word. One kind is left out: while something moves the program says every two
seconds where the camera is and how quick the pictures are. The panel shows the same, and after a few minutes there would
be nothing else.

The newest 200 are there, or fewer if these are more than 32 KB. The memory for them, 35 KB, is asked for once. A line
that comes and a panel that reads ask for none. A reader has a copy of each line and holds no lock while it does
something with it, so it may write to the log itself.

## A file for each start

The lines in memory are gone with the process, and one looks for a log when that has gone wrong. So each start has a
file of its own in the folder that Android gives to the program alone, which no other program can look into: `log.0` is
the one that is on now, `log.1` the one before it, and so on. The first lines say which program it is, from which
commit, when and as which process it starts, on what phone, and with which options. Then comes every line that goes to
the system's log, with the time of day in front as the clocks of the place show it, and an `E` before what says that
something is wrong:

    14:03:12.408 Atlas 0.2.0, commit 0123abcd, starts on 2026-12-25, UTC+01:00, as process 12345

- **A line is in the file as soon as it is said**, with one call of the system. A crash of the program takes none away.
  It does not wait for the disk: if the phone itself stops, the last lines may be missing.
- **Another activity goes on with the file.** Android ends an activity and begins another one in the same process when
  the language changes, for instance. That is no start of the program.
- **There is an end to all of it.** Eight starts are kept, and 4 MB of all together. One of them has 1 MB: what is said
  again and again while something moves ends 256 KB before the rest does, and the last 8 KB are for a crash alone. Between
  the two there are 16 KB more, [for marks](#what-was-marked) and nothing else, about twenty of them. The file says when
  one of the three ends. (While something moves that is 100 bytes every two seconds, so it takes four hours. Until
  2026-12-25 it was twice a second, and seven of ten lines in the first log that somebody has handed on.) The oldest files
  go. Beside them there is what the system's log had of the last crash (below), 1,500 lines at most.
- **On a phone that is full the oldest log makes room for the new one.** The old files move on only once there is
  something in the new one. If the phone is full the oldest of the eight goes first, as it does at every start in any
  case, and it is tried once more. If that was not room enough no other one goes: then this start has no log, and the
  system's log says why. (Without a file there is no page either [after a start that has
  failed](#after-a-start-that-has-not-gone-well), neither in this one nor because of it.)
- **A line asks for no memory.** If the phone gets full while the program runs, the log says so once, and the program
  goes on.

## What it says when it crashes

    14:05:59.071 == The program has crashed: signal 11 (SIGSEGV), code 1, address 0x0000000000000008, in thread 12367
    pc  0x0000007b52123456
    lr  0x0000007a1009abcd is library + 0x000000000009abcd
    sp  0x0000007ff0123450
    x0  0x0000000000000000  x1  ...
    7a10080000-7a10123000 r-xp 00084000 fe:2e 7311    /data/app/.../base.apk
    7b52000000-7b52400000 r-xp 00000000 fe:09 1822    /vendor/lib64/hw/vulkan....so

These are the signal and what the system says of it; where the thread was (`pc`), and where it was to go back to (`lr`),
which says whom of us the driver was working for (a newer processor [signs such an
address](https://docs.kernel.org/arch/arm64/pointer-authentication.html) in its upper bits, so that nobody can put
another one in its place, and the signature is taken off here); x0 to x30, as they were; and the lines of the system's
own list (`/proc/self/maps`) that say whose code was at these two places. What is said of the library is what
`llvm-symbolizer` takes. Then Android makes its own report, as ever, and ends the program. (A failure of the program
itself has said why before that, in the lines above, and ends as signal 6.)

This runs on the thread that has crashed, wherever it was, and is written with that in mind:

- **It asks for nothing that somebody may have.** The thread may have been in the middle of asking for memory, and
  another one in the middle of writing a line. So all that it needs is made ready at the start, it takes no lock and no
  memory, and its numbers become text in its own few lines, not in `core::fmt`.
  `e2e_what_runs_after_a_crash_asks_for_nothing_that_may_be_taken` knows by name everything that is called there. Of the
  system these are calls that [may be made there](https://man7.org/linux/man-pages/man7/signal-safety.7.html), or that
  are one call of the kernel and nothing else [in Android's
  library](https://android.googlesource.com/platform/bionic/+/refs/heads/main/libc/SYSCALLS.TXT).
- **It runs on another stack** (`SA_ONSTACK`), for the thread's own one may be what is used up. The program does not
  have to make one: Android's library gives [each thread that is started through
  it](https://android.googlesource.com/platform/bionic/+/refs/heads/main/libc/bionic/pthread_create.cpp) one of [32
  KB](https://android.googlesource.com/platform/bionic/+/refs/heads/main/libc/bionic/pthread_internal.h), and [the first
  one](https://android.googlesource.com/platform/bionic/+/refs/heads/main/libc/bionic/__libc_init_main_thread.cpp) too,
  so also those of the driver and of Java. That is so in Android 10 as well. The handler takes 592 bytes of it, and what
  it calls less than 200.
- **It hands on.** Those who were called for these signals before come back first. To return would then be enough for
  what the processor has found wrong: it comes to the same place again. A signal that somebody has sent, as `abort`
  does, would be lost. So every one is sent on to the same thread, with all that the system knows of it (that is why it
  is asked for the upper bits of an address as well, which say to what piece of memory it belongs:
  [`SA_EXPOSE_TAGBITS`](https://man7.org/linux/man-pages/man2/sigaction.2.html)), as [Android's
  own](https://android.googlesource.com/platform/system/core/+/refs/heads/main/debuggerd/handler/debuggerd_handler.cpp)
  does it, and comes there when the handler returns, with the registers as they were.
- **Android's Java comes before it.** Java uses such signals for its own work, and [asks
  first](https://android.googlesource.com/platform/art/+/refs/heads/main/sigchainlib/sigchain.cc) whether one is its
  own. Only what is not gets here.
- **Only the first crash is written down.** If another thread crashes meanwhile it waits, for a tenth of a second at
  most, and is handed on. If the same thread comes to another mistake while it writes, Android hears of that one. If it
  is the same signal again, the system ends the program at once.

`debug::crash` writes where nothing is, as a mistake in a driver would. It is there to see what a log says after a
crash.

## What the system's log has of it

The driver of the GPU says what is wrong in the system's log, and Android's report of a crash is there too: whose
functions the thread was in, one above the other. A program without any permission gets [the lines of its own user from
there](https://source.android.com/docs/core/tests/debug/understanding-logging), which has been so in all versions. So
the start after a crash runs `/system/bin/logcat` once, for the newest 1500 lines of its three parts (`main`, `system`,
`crash`), and keeps what it says in `system.1`, until there is another crash. A start knows that by the end of the file
of the one before it.

- **Nothing waits for it.** A thread of its own asks and then ends.
- **It has two seconds.** Then it is ended, and what there is by then stays. Its words go into the file at once, so
  there is no pipe that somebody would have to empty, and it is waited for in every case, so that nothing of it is left
  in the system's list.
- **It is started with
  [`posix_spawn`](https://android.googlesource.com/platform/bionic/+/refs/heads/main/libc/bionic/spawn.cpp)**, because
  there are other threads: between the two programs only Android's library does something, and only what may be done
  there.
- **It may be missing.** Nobody here can say whether every phone lets a program start it. The log says so then, but not
  why: Android's library makes a copy of the process first, and only that one learns that there is nothing to run. It
  ends with 127, which is all that comes back. If the system does not say how it has ended, the log does not say that
  all is well.

## Why it has ended

If the system ends a program it does not ask it before, and there is nothing in its own log. From Android 11 on [Android
remembers it](https://developer.android.com/reference/android/app/ApplicationExitInfo): a number for the reason, one
that goes with it (the signal, for instance), when that was, and sometimes a sentence. The first start in a process has
the last of these in its log, with the reason in words:

    the last time, process 12345 ended on 2026-12-25 14:05:59: it has crashed (reason 5, status 11): crash

If something went wrong then, the system is asked for its log as after a crash that the program has seen itself. That is
so for a signal, a crash, a program that did not answer any more, and one that could not begin; not if somebody has
swept it away or Android needed the memory (which some phones [can only
say](https://developer.android.com/reference/android/app/ApplicationExitInfo#REASON_LOW_MEMORY) as signal 9). A reason
that is newer than this list stays a number.

## After a start that has not gone well

A driver that fails before there is anything to see does that each time, and nobody ever gets to a panel. So every start
makes an empty file, `starting`, and writes into it once it is clear that it goes well:

- when its first picture has been there for ten seconds, for a driver may also fail with the second one, or when more
  comes into the picture a moment later;
- when somebody has left the program, if there was a picture;
- when it ends because it was told to, or because it had nothing more to do.

A program that has ended itself because something was wrong does not count as good, whether there was a picture before
that or not: Android says of that one, too, that it cannot be seen any more. It writes its last words into the file
instead, for Android keeps the process, and there may be other starts in the same log soon. If the next start finds
that, or an empty file, the last one has not gone well, and `debug::last_start_failed` says how it has ended: with these
words, or, if it was cut off, with those at the end of its log, and whether it has crashed. (If the last one is still on
its way out nothing was wrong with it: Android may begin a new activity before the old one is gone.)

That is for a page that asks whether somebody wants to hand on the log. It may not need anything that the start before
it has used, for that may be what fails:

- **It is painted by hand** (`Window::paint`). Android has [functions for
  that](https://developer.android.com/ndk/reference/group/a-native-window), which give the memory of a picture and show
  it, and neither Vulkan nor the engine is asked for anything. That happens if something on the page is new or the
  system wants a picture, and not again and again. What counts is what the window says of each picture, and not what was
  asked for: if it is of another kind, or its rows are too short, nothing is written there.
- **Nothing is asked before it is there**, neither how hot the phone is nor anything of Java. Then the system is asked
  for its log, for there may be more in it than in ours.
- **It comes once.** The empty file is taken away before anything else happens, and a start with a page makes none. So
  the next one is like any other, whatever has become of the page, also if that has crashed itself.
- **The program ends with it.** A window that was painted by hand is the processor's for as long as it is there, and
  Vulkan [cannot have it](https://registry.khronos.org/vulkan/specs/latest/man/html/VkResult.html) any more.
- **If a phone cannot do that**, the log says why, and the program does what it always does. That may fail just because
  of this: Android [gives the window to the
  processor](https://android.googlesource.com/platform/frameworks/native/+/android10-release/libs/gui/Surface.cpp)
  before it looks for the memory. So this start makes no file either. Else the next one would try the page again, and
  nobody would ever see the globe.
- **If nobody shows a page** the start is like any other as soon as the window goes to Vulkan: only then does it ask how
  hot the phone is, and how the last one has ended. From then on no page can come any more, whoever asks for one.

## How hot the phone is

A phone that is hot runs more slowly, and then a slow picture is no fault of the program. From Android 11 on it says so
in [seven steps](https://developer.android.com/ndk/reference/group/thermal), from `none` to `shutdown`. The program asks
once to be told, and does not ask again: the step is kept in one number, which `Window::heat` looks at, so a panel may
do that for each picture. A step that is another one is a line of the log.

## Handing it on

`Window::export` puts all of this into one file of text in the folder `Download/Atlas`, where whoever has the phone
finds it like any other file, and says how it is called: `atlas-log-20261225-140559.txt`. With `Export::Share` the
phone then asks whom to give it to, and shows all programs that take a text. Neither of the two happens unless
somebody asks for it. **The program does not send it anywhere itself**, and a debug package of a release cannot: it
has no permission for that. One that was built with [the internet](ask.md) as well can ask one server for one number,
and tells nobody anything else. (What the program keeps is in its own folder. If its owner moves to a new phone
Android may carry that over. This program does not want that, but [on the phones of some
makers](https://developer.android.com/guide/topics/manifest/application-element) that is not for a program to say.)

What was last comes first in the file, for that is what one looks for:

| | at most |
|---|---|
| what this is, and what is in it and what not, for whoever hands it on; when it was written, and by which commit | |
| what the program says of itself and of the GPU | 16 KB |
| what was marked, in any of the last eight starts | 16 KB |
| what went wrong in them, and which programs the GPU was to make | 16 KB |
| the last eight times that it has ended | |
| this start | 384 KB |
| what the system's log has of it now, which is asked for that | 192 KB |
| what the system's log had after the last time that something went wrong | 192 KB |
| the starts before this one | 96 KB each |

All of it is a megabyte at most, so that it fits into a mail. Of a piece that is longer the beginning is there and the
end, in whole lines, and between them a line that says how many bytes are left out.

### What was marked

**What somebody has marked is always in the file that they hand on.** A mark is set in the moment in which something looks
wrong, and that is the middle of a long log, far from its beginning and from its end. The first log that came from a phone
had lost both of its marks like that. So the lines of all marks are looked for in the files of all eight starts, each
file from its end to its beginning, and stand before all else, below the first line of their start: that says which program it
was, and on which day. What is left out in the middle of a start says that no mark is among it.

- **What somebody has switched on the panel stands among them** (`switched: air off`): two marks may differ in nothing else.
- **They are told by their words** (`mark 1: ...`), as [the panel](panel.md) says them. So nothing is kept twice, and a new
  package finds the marks that an old one has written. The test that has somebody press the buttons on a phone that is played
  compares the two.
- **The newest win.** Where there are more than 16 KB of them a line says that older ones are left out.
- **What goes wrong again and again takes no room from them.** Errors, the loss of the surface, a crash, and each program
  that the GPU's driver was to make have 16 KB of their own.

**There is only what one can see in it.** What the system says, a driver or Java goes through
[`atlas_gate::plain`](gate.md): letters, digits and signs of ASCII and Latin-1. For everything else stands a `?`, so
that nothing in a log can tell a terminal to do something, or hide something from whoever looks at it before they hand
it on.

**It says when it does not work, and why**, on the panel and in the log, and nobody finds half a file: until it is whole
it is [marked as not done](https://developer.android.com/training/data-storage/shared/media), which others do not get to
see, and if something goes wrong it is taken away again.

### Without any Java of our own

[No permission is needed](https://developer.android.com/training/data-storage/shared/media) to put a file of one's own
there from Android 10 on, which is our oldest. But only Java can do it, and there is none in this package. So it is
asked through the functions that Java has for [programs that are not written in
it](https://developer.android.com/ndk/guides/jni-tips): each class and each method by its name, and each method with
what it takes and gives, as a text.

- **A wrong text would be found by a phone only.** So all of them stand in one table, `ndk/java.rs`, with the oldest
  Android that is asked for each. `xtask abi` looks for every one in Android's own classes, which the SDK has
  (`android.jar`, read by `javap`), and in its list of what is there since when (`api-versions.xml`). It compares the
  numbers of the reasons, too, and where in Java's own table each function is with the NDK's `jni.h`. The result is
  `abi/java.txt`, and a test compares the program with that. Where there is no SDK `xtask abi` says that nobody has
  looked.
- **After each call it is asked whether something was thrown.** Then nothing else is asked, and what was thrown becomes
  a sentence, in Java's own words. If a method gives nothing where there has to be something, that is one, too.
- **Nothing is kept.** The thread that asks says so before and after, and gives back all that it has got. It says what
  it is called, too. Else [Java gives it another
  name](https://android.googlesource.com/platform/art/+/refs/heads/main/runtime/thread.cc), which every report of a
  crash would have from then on.
- **Java opens the file and closes it.** In between its number is asked for (`getFd`), and the program writes there
  itself. `detachFd` would be one call less, but then the one who keeps the files does not hear when it is done ("[You
  should not detach](https://developer.android.com/reference/android/os/ParcelFileDescriptor) when the original creator
  of the descriptor is expecting a reliable signal").
- **Whom to give it to is asked by the application**, not by the activity, which may do that on its own thread only. So
  it has to say that what begins there [stands for
  itself](https://developer.android.com/reference/android/content/Context). Whoever is chosen may read this one file.

The stand-in's Java is as strict as Android is when it [looks for such
mistakes](https://developer.android.com/ndk/guides/jni-tips), and stricter: a reference belongs to the thread and the
step that got it, there are no more of them than were asked for, every argument is of the class that the text says, and
nothing may be left at the end. A test has it refuse each of the 167 steps of an export, once by throwing something and
once by giving nothing: every time there is either a whole file, or none and a sentence.

## Known flaws

- **What the stand-in cannot say:** that Android calls the handler as its sources say, that `/proc/self/maps` can be
  read then, how long a phone takes for a line, whether its Java does what its documentation says, and how a window
  looks that was painted by hand. One phone has run this package, and there it has written its log and handed it on. Nothing has
  crashed and no start has failed there, so nobody knows the rest of this from a phone.
- **Whoever is given the file may read what is in it**: the kind of phone, when the program was used, in which time
  zone, and which places of the map it has shown. Its first lines say so.
- **An export takes as long as it takes**, and the picture stands still meanwhile: up to two seconds for the system's
  log alone, if that hangs. After something has gone wrong it may be four, for the first question has to be answered
  before the second one.
- **Whoever leaves before there is a picture gets the page the next time**, and so does whoever sweeps the program away
  in the first ten seconds. Nobody can tell that from a start that hangs, so the page may not say that the program has
  crashed if nobody knows.
- **If the system ends the program without a signal that can be caught**, because it needs the memory or because
  somebody has swept it away, the file just ends.
- **Nothing is written of what happens before the first line**: if Android cannot load the library, only its own log
  says so.
- **Some mistakes Android finds itself**: in one start of a hundred it watches [how memory is
  used](https://developer.android.com/ndk/guides/gwp-asan), from Android 14 on. It lets the program go on then and does
  not call its handler, so that only its own report has it.
- Only ARM's processors with 64 bits have this. There is no package for others.
