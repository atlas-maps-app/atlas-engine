# The application (`atlas_app`)

`atlas` is the program that everything else is tried with. It draws a picture into a file, says what
a frame costs, or opens [a window to fly in](window.md). It puts the parts together, and knows none
from the inside. `atlas --help` lists what can be said to it.

## What comes in

- **Files.** What the program needs of the world comes with it: the land and what is on it, how high the
  ground is, names, the letters for them, and the stars. It looks for them beside itself, then two folders up in `assets`, where
  the repository has them, or in an application bundle inside of that. Every one is read once, as a
  whole, 64 MB of it at most, and goes [through the gate](gate.md). Without one of them the program
  shows what it can, and says what is missing. But if somebody names a file of their own (`--land
  FILE`), nothing else is shown in its place. The land and what is on it may come out of one file as
  well (`--world FILE`), of which only what is in view is read ([how](store.md#in-the-program)).
- **Numbers**, in options and in scripts (`numbers.rs`). Each has to be one, and within limits that
  make sense. With up to 15 digits it is the nearest one that there is.
- **Keys and the pointer**, or a script in their place (`--script`): a file, of 1 MB at most
  ([window](window.md)). It does not go through the gate, for it is no data from outside: it stands
  for the one at the keyboard, and is trusted as the command line is. **It can write files**: its
  `capture FILE.png` puts a picture wherever it says, over what is there, as `--out` does. So play
  only what you could have typed yourself. It is read as a whole before a window opens, and
  if there is one line in it that the program does not know, nothing of it is done.
- **The driver.** `--vulkan` or `ATLAS_VK_LIB` name one. A program in an application bundle takes
  its own and no other ([drivers](../DRIVERS.md)). [Where a library is looked for](vk.md#loader)
  is never the current folder, nor the program's own. None of the files above is taken from the current
  folder either, unless somebody names one so.

What goes wrong is said in one line (and what can be said to it follows if an option was wrong). A
file's name may be in it, or a line of a script, which somebody else may have thought up: characters
that would command the terminal, or turn the direction of writing around, are left out, and seen to
be. So they are in the name that a driver gives its device.

`--help` goes to where a pager can read it. Who names nothing to do (`--window`, `--out`, `--measure` or
`--requests`) is told so, and no picture is drawn that nobody would see.

## How large it is

**The limit is 437,000 bytes**, for `atlas` in a release build on a Mac with everything there is
(`xtask ci` checks it). It has 435,680. The file grows in steps of 16 KB, and there is room
for 10.7 KB more of code and constants before the next one. A part that needs more than the limit raises
it, and says here what for:

- It was 350,000 before the [Moon](moon.md), the [planets](planets.md) and the [stars](stars.md) came, which take 17 KB.
- It was 370,000 before [light and shadow on the ground](relief.md) did. These take 23 KB of code, 14 of them to unpack
  heights and to make slopes of them, and 3 KB of constants.
- It was 386,000 before the program could show [the Earth out of one file](store.md), of which only what is in view is in
  memory. That takes 51,072 bytes, 40,960 of them machine code. In which part of the source each byte of that began:

| | |
|---|---:|
| the reader of a block, and the builders of `atlas_geo` that are now begun anew for each of them | 11,200 |
| which blocks there have to be, what is read first and what goes for it (`atlas_store`) | 9,000 |
| what becomes of a block: its place in the GPU's memory, lists and boxes, what a picture copies | 7,600 |
| the application: the option, the thread, what is tried again, what is said | 6,000 |
| the choice of tiles, which has to ask what is there | 2,600 |
| the engine | 1,200 |
| less of what comes with Rust | -700 |

None of that is there a second time. Corners are made by the same code whatever the pieces were read from, and one
thread reads out of a file and out of [a phone's package](android.md#files).

What its machine code consists of, in bytes:

| | |
|---|---:|
| the application: options, files, flying, exposure, and what it gives the engine of heights | 89,200 |
| the engine, and what is said to the driver | 61,200 |
| what comes with Rust: texts, sorting, memory | 34,600 |
| land, lines, names, and what they are read into | 29,800 |
| and to write and read numbers | 15,300 |
| the globe, the sky, frames, the camera | 11,100 |
| the window, pictures, the gate | 7,000 |
| pieces that the compiler found in several of these, and wrote down once | 6,100 |
| [what is asked of the system](sys.md) | 4,600 |
| together | 258,900 |

There are 75 KB of constants besides (38 of them are [the GPU's programs](spirv.md#packed)), 9 KB
of texts, 5 KB of tables that say how functions use the stack, and 9 KB of data that can change.

**What keeps it small:**

- **It is made without Rust's standard library** ([the system](sys.md)). With that it had 569,712 bytes,
  and 218,200 of the 401,300 of its machine code were this library's: 138,500 alone to say where a
  program failed.
- **What runs seldom is compiled to be small** (`opt-level = "z"`): the application itself, the
  window, the engine and the GPU's crate. What works through thousands of tiles, corners or names is
  not.
- **Numbers are read by the program itself.** Rust's own way has tables of 13 KB, for numbers with
  more than 15 digits.
- **The tables of checksums are made when they are needed first**, which takes 2 µs. (They were 8 KB
  of constants. Read from a disk they take longer.)
- [The GPU's programs are packed](spirv.md#packed), and there are no names of functions in the file.

**What it costs that the engine is compiled to be small**, in µs for a frame with names in it
(medians of seven runs with nothing beside them, on an Apple M1 Pro, and commands that do nothing):

| | to build it | to check and record it | with the engine and the GPU's crate compiled to be fast |
|---|---:|---:|---:|
| Europe from 3000 km, 112 draws | 14.4 | 1.15 | 14.5 and 0.54 |
| Italy from 400 km, towards the horizon, 117 draws | 31.0 | 1.08 | 30.9 and 0.53 |
| the Ruhr from 60 km, 10 draws | 14.9 | 0.26 | 15.0 and 0.17 |

What chooses the land and the names for a frame is compiled to be fast, and must not become a part
of the one who calls it, for that would make it small as well: `#[inline(never)]` keeps them apart.
Without it a frame takes 15.0, 33.5 and 16.7 µs to build, 5 to 12% more.

**Tried, and not taken**: to make land, names and what they consist of small, too: 5 to 7 µs more
for a frame, 12 to 24%. With the gate and the writer of pictures a start takes 19 to 34 ms longer,
and a picture 27.

## Known flaws

- Every file is read as a whole before the first picture, but for one that is named with `--world`
  (which is [meant to ship](../ROADMAP.md) in place of the five).
- An option that is given twice counts as the last one says.
- Numbers with more than 15 digits, or with a last digit that is farther than 22 places from the
  point, are up to one part in 10^15 off.
