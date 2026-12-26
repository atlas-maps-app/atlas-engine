# The system (`atlas_sys`)

The program is made without Rust's standard library. What it needs of the operating system it has from this crate, on
macOS, Linux and Android: files, time, arguments and the environment, output, memory, threads, and the functions of numbers
that come with the system. Only Vulkan's loader and the window ask the system for something themselves.

**Why.** The standard library comes compiled. With it come 138 KB of machine code that say where a program failed, whether
it ever fails or not, and none of that can be left out. Without the library `atlas` had 335 KB instead of 570, and did the
same ([what it consists of](app.md#how-large-it-is)).

- Every crate of the program is `#![no_std]`, with `alloc` for memory. In their own tests they are not: there std is at
  hand, and other programs that use the crates may have it as well.
- `crates/atlas_app/src/bin/atlas.rs` is what is left of a program's beginning: a `main` with C's name, the handler of
  failures, the allocator, and the names of two functions that would unwind the program, which Rust's other libraries ask
  for. (On a Mac one of them would not be missed. Elsewhere the program could not be linked.) A build for tests unwinds when
  something fails. That takes the standard library, and so such a build has it, but only its handler of failures is used.
- `crates/atlas_android/src/lib.rs` has the same for the library that Android loads, which begins with another name
  ([android](android.md)). What it has to say when it fails goes to the log.
- If a crate of the program needs std after all, the release build fails: it names the crate, and says that there are two
  handlers (`duplicate lang item`). `rules.rs` finds the word before that.

## What it has

| | |
|---|---|
| `read_file`, `write_file`, `File`, `Path` | a file as a whole, or what is at some place of it, which several threads may read at once |
| `replace_file` | a file that takes the place of another one, whole or not at all, which only its user may read |
| `Growing` | a file that is added to, piece by piece, which only its user may read |
| `write_to` | a file that somebody else has opened, by its number: [Java's](debug.md#handing-it-on), on Android |
| `rename_file`, `remove_file` | as in std, but that a file that is to go may be gone already |
| `make_folder` | a folder that only its user may look into, if there is none |
| `Alone` | what only one can have at a time, of all programs that run, and whether anybody had it before |
| `args`, `variable`, `program_file` | what the program is told, and which file it is itself |
| `print!`, `println!`, `eprint!`, `eprintln!`, `ExitCode` | as in std |
| `Instant`, `unix_time` | [the clock for measuring](window.md) and the one on the wall |
| `System` | the system's allocator |
| `PerThread` | numbers that every thread has for itself, for [the counting of allocations](measure.md) |
| `Thread`, `Shared`, `Guard` | a thread that works for another one, and what they share |
| `Float` | `sqrt`, `sin`, `floor` and the like of an `f64` |
| `https`, `java::https` | on a Mac, and on a phone with the feature `internet`: one question to a server, and its answer ([below](#a-question-by-https)) |
| `java` | with the feature of that name, which nothing for everybody has: how a program without any Java asks Java for something, which is the only one on Android that has it ([below](#java)) |
| `start`, `fail` | how the program begins, and how it ends if something in it is wrong |

`c.rs` declares the functions of the system, and nothing else in the program does. The list of them is in
`tests/e2e/tests/rules.rs`, so that one more is seen in the review.

## What std does without being asked

| what happens | what the program does |
|---|---|
| **A word on the command line is no UTF-8.** | It says which one, and ends with 2. (std: a failure.) It would be the name of another file if it were made text by force. `ATLAS_VK_LIB` counts as not set then. |
| **Nobody reads what it prints** (`atlas --measure \| head -1`). | The rest is not printed, and the program goes on: that is no mistake, and a picture may still be wanted. For that the signal SIGPIPE is ignored, as std does. (`println!` of std fails then.) |
| **What it prints cannot be written** for another reason: the disk is full. | It goes on, and says so at the end, on standard error: `error: standard output: No space left on device`. It ends with 1. If standard error cannot be written there is nowhere to say it. (If file 1 is open, but not for writing, std takes that for well done.) |
| **Files 0, 1 and 2 are closed** at the start. | They are opened on `/dev/null`, as std does. Otherwise the next file would get one of these numbers, and errors would be printed into it. |
| **A signal interrupts a call**, or it does **a part** of what was asked. | It is asked for the rest, until everything is read or written, or the file ends. Writing that gets nowhere and gives no reason is an error, since one would try for ever. Nobody asks for more than 1 GB at once: macOS refuses 2. |
| **The program ends early** with something still to be printed. | There is never anything left: `println!` returns when all of it is written. Up to 1 KB is written at once, so that a line does not mix with those of another program. (A Mac keeps no more than 512 bytes together in a pipe: a longer line may be mixed there.) |
| **Something cannot be shown**: its `Display` returns an `Err`. | The text ends there. (`println!` of std fails then.) Nothing in the program does so. |
| **There is no memory left.** | A failure, as below. To say it takes no memory. (std has its own way, which ends the program with the same signal.) |
| **More than 16 bytes of alignment.** | `malloc` does not know of alignment. Beyond that of two addresses, or if a block is smaller than its alignment, `posix_memalign` is asked. |
| **The stack is used up.** | The system ends the program: behind each stack is a page that nobody may touch, and Rust's code touches every page of a large frame in turn, so that none is jumped over ([but for ARM with 32 bits](#known-flaws)). std prints a line before, which takes a second stack and a handler of signals. Here it is SIGSEGV or SIGBUS without a word. |
| **A clock** that is set, or a machine that sleeps. | `Instant` is on the clock that std has it on (`CLOCK_UPTIME_RAW` on a Mac, else `CLOCK_MONOTONIC`): nobody can set it, and it stands still while the machine sleeps, as [the window](window.md) wants it. |
| **A name with a 0 in it.** | "Invalid argument", as in std. For the system the name would end there. |
| **A folder, a pipe or a device instead of a file.** | It is not opened, but refused as "not a file". (std opens everything: for a pipe that nobody writes to one waits for ever.) So a script of `--script` has to be a file as well. What the system makes up while one reads has no size, such as the files in Linux's `/proc`: that comes out empty, or is refused. (`File::read_at` does not ask for the size, and reads them piece by piece.) |
| **A file grows or shrinks** while it is read. | One gets what it had when it was opened, or less. |
| **Whether a file was written** may only be known when it is closed. | That is asked too. (std does not.) |
| **The program ends while it writes a file**, or the machine does. | `write_file` leaves half of it, as std does. `replace_file` writes beside it, waits until the disk has it (`fsync`), and only then gives it its name. `keep_file`, for what somebody has chosen [on a phone](ask.md#on-a-phone-a-switch), waits for that name as well, or until the disk knows that a file is gone. On a Mac the disk may still have it in a memory of its own then. (`F_FULLFSYNC` would wait for that as well. If the power fails in that moment, what is kept so far is an older one, or damaged, which its reader has to notice.) A `Growing` does not wait for the disk: if only the program ends all is there that was added, and if the machine does the last of it may not be. |
| **Something is in the place of a file already**: a pipe, or a link to somewhere else. | `write_file` opens it, as std does. `replace_file` never opens what it finds: it makes a new file, and that takes the place. |

**A failure** says what and where in one line, and ends the program by the signal SIGABRT, which is what the caller saw
before:

    failed at crates/atlas_app/src/lib.rs:123:9: what the message says

It is written at once, without any memory. If something fails while that is said, this is said as well, and then it is
over. Failures of a thread end the whole program, too: nobody could take their result, and what a thread shares may be
half done.

## Numbers

What core lacks for an `f64` comes from where std has it: the system's library, or one instruction for `sqrt`, `floor`,
`ceil` and `round`. `Float` has the names of std's functions, so that the code that calculates is what it was. Where std is
there (in tests) its own functions come first, which is why the crates import `Float` behind `#[cfg(not(test))]`.

`tests/numbers.rs` compares every one of them with std's, bit by bit: for infinities, NaN, −0, the smallest numbers and
what lies around whole ones, all pairs of these where a function takes two, and 300,000 more by chance; with the crate
compiled for tests and as it ships. For a number that stands in the code the compiler may take another function, such as
`exp10(x)` for `10.0.powf(x)`. It takes the same one for both, with two exceptions: std's `x.powf(0.5)` and `x.powf(2.0)`
become the square root and `x * x`, which are exact, and ours stay what they are, one step off for some numbers. Nobody in
the program says it that way.

There is a third exception. If somebody asks std for the sine and the cosine of the same number, the compiler makes one call
of it, `sin_cos`. Of ours it does not, and on a Mac `sin` by itself is one step beside that for one or two numbers of 1,000. So
whoever wants both has to say `sin_cos`. That is how the program says it now, and it gets what it got before.

The results are std's, but not always the time. Of std's `exp2` the compiler knows that it only calculates: if a loop asks
for the same one again and again, it is calculated once. The library's own might also set `errno`, and so it is called each
time. (`sqrt`, `floor`, `ceil` and `round` are as with std.) Where that counts, keep the result, or say it without a function:
because of one `exp2` of a whole number, which is a shift now, choosing the land took 6 % longer.

## Threads

`Thread::start(c"name", stack, work)` starts one, `wait` waits for its end, and who drops it lets it go. What threads hand
to each other is in a `Shared`: `lock` gives the value to one of them at a time, `Guard::wait` and `wait_for` give it back
and sleep, and `wake` wakes all that sleep. There is nothing else, on purpose:

- **`wake` wakes everybody**, not one. If several wait for different things, one call could reach the wrong one, which goes
  back to sleep, and the right one would never hear of it. For the few threads there are it costs nothing.
- **To wait is to look, and to look again**: a thread may wake for nothing. `while !there { guard.wait() }` is right, and
  loses no call, since the lock is given back and the sleep begins in one step.
- **The size of the stack has to be said.** A Mac gives 512 KB if nobody asks, where the first thread has 8 MB, and other
  systems have other ideas. It is 128 KB at least: GNU's library
  [refuses less on ARM](https://github.com/bminor/glibc/blob/master/sysdeps/unix/sysv/linux/aarch64/bits/pthread_stack_min.h),
  where the thread would never start. Only what is touched of it takes memory.
- **`wait_for` keeps its time whatever happens to the clock on the wall.** On a Mac there is a call for that; on Linux and
  Android the condition is told which clock it goes by.
- **A `Guard` cannot go to another thread.** Only the one that locked may unlock.
- **Who has the value and locks once more** would wait for itself for ever. It is a failure, `to lock: Resource deadlock
  avoided`, for the lock is of the kind that looks (`PTHREAD_MUTEX_ERRORCHECK`). With the usual kind nobody promises even
  that one waits. GNU's library
  [can be told](https://sourceware.org/glibc/manual/2.42/html_node/Elision-Tunables.html) not to take such a lock, but only to
  watch it, and then the same thread would have the value twice.
- An error of these functions means that they are used wrongly, and what they should have done was not done: a failure.

They are built on the system's own (`pthread_…`), and take memory only for what is shared, and for what a thread begins with.

The program for Android was the first to need them: all of it runs on a thread of its own
([android](android.md#two-threads)). `atlas` starts one with `--world`, which [reads the Earth out of one
file](store.md#in-the-program), and one with `--live`, which [asks how strong the northern lights are](ask.md#when-it-asks-atlas_live).
Without these two options it starts none.

## A question by HTTPS

`https(host, text, room, limit, wanted)` in `connection.rs` sends a text to a server that has shown a good certificate for
its name, and puts what comes back into a room. **It takes any text for anybody, so it may be called in one place only**,
`crates/atlas_live/src/wire.rs`, which has nothing to say but [what may be asked](ask.md): `rules.rs` holds that place, and
what is handed over there. (This crate cannot do that itself: what may be asked is in the gate, which is built on this crate.) What is
promised of the connection, and how each of it is tested, is in [ask.md](ask.md#the-connection).

- **Network.framework does it**, and all that is used of it is there since macOS 11. It has threads of its own, and calls closures when something has
  happened. Rust has no word for C's closures ("blocks"), so they are put together by hand, as
  [clang describes them](https://clang.llvm.org/docs/Block-ABI-Apple.html): five fields, and what the closure needs.
- **Nobody waits for the system to clean up.** What its threads and ours share is counted: each closure has a share, which it
  takes when the system copies it and gives back when the system lets it go. So a call that comes late, after the one who
  asked has gone, writes to a place that is still there, and that nobody looks at. Room for the whole answer is taken
  before anybody is asked.
- **Nothing is left behind.** What the system remembers of a connection it keeps for as long as the program runs, 7 KB for
  each, unless it is told that nobody needs it. A hundred questions in a row leave nothing now (looked at once, with the
  system's `heap` and `leaks`; no test holds it).
- **"Waiting" is an end.** The system calls it that when a connection has failed and it would try again as soon as something
  changes, for ever.
- **On Android it is Java that does it**, and `java::https` asks it to (`java/connection.rs`), behind the feature
    `internet`. It takes the same, and the same comes of it. If nobody could be asked it says why, in the words of a Mac or in
  one of five of its own, for Java can refuse more. What waits for the server and for whoever asks is one piece of code
  for both (`question.rs`). How Java is asked, and what for, is in [ask.md](ask.md#on-a-phone-java).
- On other systems there is no such function yet.

## Java

Some of what Android has only Java can ask for, and there is none in any of our programs. Java has functions for [those
that are not written in it](https://developer.android.com/ndk/guides/jni-tips), in a table that it hands out: `java.rs`
says at which place each one is that is needed. A `Machine` is the Java of the process, with the age of this Android,
and `Java::new` makes the thread that asks for it one that may ask Java for something, until that goes. Then `ask` calls
whatever has a name there: a `Member` says of which class it is, what it takes and gives, and since which Android it is
there. After each call it is asked whether something was thrown, and that is what comes out then. Nothing of Java's is
kept: what a call gives belongs to a frame, and goes with it (`apart`). (But for one thing, while a question is on its
way: the socket, which two threads have to do with.)

**It is behind a feature, `java`**, which the [debug package](debug.md#without-any-java-of-our-own) switches on, and
`internet` as well, and is not in what everybody gets. What is asked for by its name stands with whoever asks, in one
list for each (`members!`), so that `xtask abi` can look for all of it in Android's own classes.
(`atlas_window/src/ndk/java.rs` has the one of the debug package, and `java/names.rs` here the one of the connection.)
The places of the functions and the types that they take are in the table of the window's side of Android, and compared
with the NDK's `jni.h` with that ([android](android.md#sources)). In tests Java is played (`stand_in/java.rs` in
`atlas_window`), and the connection also has a real one, which `begin` starts for them.

## How the declarations are known to be right

A wrong number or a wrong size would be silent. So `cargo run -p xtask -- abi` reads `c.rs` as it stands, writes every
function, number and structure in it as C, and lets the compilers of macOS's SDK and of Android's NDK compare it with their
own headers: macOS on ARM and x86, Android on ARM and x86 with 64 and 32 bits, and on RISC-V. It also has them judge 19
wrong ones, such as Linux's numbers on a Mac, a field in another place, an argument too few, a closure that is told less: each
has to be refused, or the comparison proves nothing. What was accepted is in `crates/atlas_sys/abi/accepted.txt`. A test compares `c.rs` with that
file on every machine, and does all of this again where the headers are. On a Linux with GNU's library it asks the headers of
that. (Three lines are not as for Android there: a key has no sign, and `errno` is found by another name.) Nobody has asked
the headers of iOS, and so the crate does not compile for it.

A function may be declared as it should be, and not be there. Where the NDK is, ci also links `atlas` in release for
Android 10 on ARM, and the tests of `atlas_sys` and `ends`, which between them call every function that it declares. This
has found two things that the standard library used to bring along: the library with `dlopen`, and somebody to unwind the
program. What ships there is the library in the package. That is linked for Android 10 as well, and what it asks the system
for is looked up in the NDK's lists ([android](android.md#the-package)).

What the program has instead of the latter is nobody else's. Android has a function of the same name since its version 11,
and if a program is linked for that, the linker offers the program's own to every library in it: a driver in C++ that unwinds
would come to us, and not get any further. So the name is hidden, and ci links for Android 15 as well, and looks whether
the program offers anything.

## Tests

- `crates/atlas_sys/tests`: files (places beyond 4 GB, 8 threads in one file, a pipe that takes a file in pieces while
  signals come in between, errors in std's words, a file in the place of another one, of a pipe and of a link), memory,
  numbers, threads, the clocks.
- What only one can have at a time is tried by 8 threads at once, 200 times, and by another program that is stopped while it
  has it (`alone.rs`).
- **The moment in which a call to wake up could be lost** is too short to be met by chance: threads that took turns 100,000
  times did not notice a planted bug there. So `falling_asleep.rs` makes it last. It has functions of its own with the
  names of the system's, which wait for 5 ms before they call those.
- **What nobody sees from outside**, or on one system only, `unseen.rs` sees in the same way: that files are closed and
  threads let go, that the disk has a file before it gets its name, that it is said if any of this goes wrong for a file, how much is written at once, and how large a stack is
  asked for.
- `tests/ends` is a program that is linked as `atlas` is and does what `atlas` cannot be made to do: it fails, by itself,
  in a thread and while it says why, wants more memory than there is, uses up its stack. Its tests look at how it ends and at
  what is left to see, with files that are closed, pipes that nobody reads and words that are no text. (A Mac keeps a report
  of every program that ended like that, in `~/Library/Logs/DiagnosticReports`: these are among them.)
- **What ships is tested as it ships.** What cargo builds for tests has the standard library and unwinds, and is compiled in
  another way. So `xtask ci` makes the release builds, and runs the tests that start a program with those
  (`ATLAS_PROGRAMS` names their folder), and the tests of this crate compiled as it ships. Only those are left out that have
  the driver answer something wrong: what ships cannot be told to. `rules.rs` holds the lists of both against what is there.
  `xtask tests` does the same, and so do [the machines with Linux](../TESTING.md#on-other-machines) after every push.

## Known flaws

- **No part of this has run on Android yet.** It is compared with the headers there, and linked. On a Mac with ARM and on
  Linux (Ubuntu 24.04, ARM and Intel) all tests have run, also with the program as it ships.
- **What differs with musl** was read in the `libc` crate (0.2.191), and neither compared nor linked. Nor was GNU's library
  for 32 bits.
- Nothing was linked for 32 bits at all. (On Linux with ARM such a program needs two more names for unwinding,
  `__aeabi_unwind_cpp_pr0` and `…pr1`. On Android it needs none.)
- On ARM with 32 bits the compiler does not touch every page of a large frame. One that is larger than the page behind a stack
  may jump over it, and into what lies there. It is no better with std.
- On 32 bits the clock on the wall ends in 2038, as it does for every program that uses these functions.
- A failure names the place, but not the calls that led there, which std lists if it is asked to (`RUST_BACKTRACE`). The
  system's own report of the crash has them as numbers, for there are no names in the program.
- A stack that is used up says nothing. If that ever happens to somebody: it is the signal, and the place is in the same
  report.
- A name on the command line has to be text. On Linux a file may have one that is none, and cannot be named then.
- The program looks whether something is a file, and then opens it. If somebody puts a pipe in its place between the two,
  it waits until somebody writes to that.
- The lock does not lend its owner the priority of who waits for it.
- **A program that is started has all that is open for a moment**, until it has begun: also what `Alone` has locked. So
  somebody may find it taken about 10 ms longer than it is. (Seen on a Mac, where a test started other programs all the time.)
- `Alone` is `flock`. On a disk of another machine it may not work, or only among the programs of one machine.
