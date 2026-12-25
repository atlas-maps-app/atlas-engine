# The debug package (`atlas_window::debug`)

Until now a log came from a phone only with a cable, `adb` and eight commands ([the first start](../FIRST_START.md)). A
debug package is to do it with a finger: another program beside the one for everybody, with a panel over the picture, a
log that is kept, and a way to hand it on. **This is the beginning of it: there is no such package yet, and no phone has
run any of this.**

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

The library for everybody has as many bytes as it had before any of this, 636,152. With the feature it has 652,320.

```sh
cargo test -p atlas_window --features debug --test 'debug*'
```

What this package asks of Android beyond what every one does is declared in `ndk/debug.rs` and compared with the NDK's
headers like all the rest ([android](android.md#sources)); in tests `stand_in/debug.rs` plays it.

## The last lines

`debug::lines` hands over the last lines of the log, each with its number, and `debug::newest` says the number of the
newest: a panel looks there before each picture and draws anew only if it is another one. They are those that go to the
system's log, whoever writes them, word for word. One kind is left out: while something moves the program says twice a
second where the camera is and how quick the pictures are. The panel shows the same, and after two minutes there would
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
  again and again while something moves ends 256 KB before the rest does, and the last 8 KB are for a crash alone. The
  file says when one of the two ends. (While something moves that is 100 bytes twice a second, so it takes more than an
  hour.) The oldest files go.
- **A line asks for no memory**, and if there is nothing to write to, the log says why, and the program goes on.

## What it says when it crashes

    14:05:59.071 == The program has crashed: signal 11 (SIGSEGV), code 1, address 0x0000000000000008, in thread 12367
    pc  0x0000007b52123456
    lr  0x0000007a1009abcd is library + 0x000000000009abcd
    sp  0x0000007ff0123450
    x0  0x0000000000000000  x1  ...
    7a10080000-7a10123000 r-xp 00084000 fe:2e 7311    /data/app/.../base.apk
    7b52000000-7b52400000 r-xp 00000000 fe:09 1822    /vendor/lib64/hw/vulkan....so

These are the signal and what the system says of it; where the thread was (`pc`), and where it was to go back to (`lr`),
which says whom of us the driver was working for; x0 to x30; and the lines of the system's own list (`/proc/self/maps`)
that say whose code was at these two places. What is said of the library is what `llvm-symbolizer` takes. Then Android
makes its own report, as ever, and ends the program. (A failure of the program itself has said why before that, in the
lines above, and ends as signal 6.)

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
  so also those of the driver and of Java. That is so in Android 10 as well. The handler takes 576 bytes of it, and what
  it calls less than 200.
- **It hands on.** Those who were called for these signals before come back first. To return would then be enough for
  what the processor has found wrong: it comes to the same place again. A signal that somebody has sent, as `abort`
  does, would be lost. So every one is sent on to the same thread, with all that the system knows of it, as [Android's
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
`crash`), and keeps what it says in `system.1`, until there is another crash. A start knows that by the end of the
file of the one before it.

- **Nothing waits for it.** A thread of its own asks and then ends.
- **It has two seconds.** Then it is ended, and what there is by then stays. Its words go into the file at once, so
  there is no pipe that somebody would have to empty, and it is waited for in every case, so that nothing of it is left
  in the system's list.
- **It is started with
  [`posix_spawn`](https://android.googlesource.com/platform/bionic/+/refs/heads/main/libc/bionic/spawn.cpp)**, because
  there are other threads: between the two programs only Android's library does something, and only what may be done
  there.
- **It may be missing.** Nobody here can say whether every phone lets a program start it. The log says so then, with the
  reason that the system gives.

## Known flaws

- `Window::export` says "not yet", and `Window::heat` nothing. Nobody can get at the files without a cable so far.
- **What the stand-in cannot say:** that Android calls the handler as its sources say, that `/proc/self/maps` can be
  read then, and how long a phone takes for a line. No phone has run this.
- **If the system ends the program without a signal that can be caught**, because it needs the memory or because
  somebody has swept it away, the file just ends.
- **Nothing is written of what happens before the first line**: if Android cannot load the library, only its own log
  says so.
- **Some mistakes Android finds itself**: in one start of a hundred it watches [how memory is
  used](https://developer.android.com/ndk/guides/gwp-asan), from Android 14 on. It lets the program go on then and does
  not call its handler, so that only its own report has it.
- Only ARM's processors with 64 bits have this. There is no package for others.
