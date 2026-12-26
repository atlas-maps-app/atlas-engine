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
  well (`--world FILE`), of which only what is in view is read ([how](store.md#in-the-program)). [What covers the
  ground](cover.md) does not come with the program: `--cover FILE` names it, and it is read in the same way. Nor do [photos of it](photos.md)
  (`--photos FILE`).
- **Parts.** Each has an option that leaves it out: `--no-land`, `--no-sun` and so on. `--no-air-table` leaves the air in, but every pixel goes
  through it by itself ([atmosphere](atmosphere.md#the-table)), and `--no-aurora-image` does the same with northern lights
  ([aurora](aurora.md#out-of-an-image)): that is how to find out what the table and the image are worth on a GPU, with `--measure`.
- **Numbers**, in options and in scripts (`numbers.rs`). Each has to be one, and within limits that
  make sense. With up to 15 digits it is the nearest one that there is.
- **How strong the northern lights are now**, from a server, if somebody has turned that on (`--live kp`, or a tap on
  a phone), and never without that: the only thing that the program asks anybody for ([ask](ask.md)). The answer goes
  through the gate.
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

**The limit is 688,000 bytes**, for `atlas` in a release build on a Mac with everything there is
(`xtask ci` checks it). It has 687,728. The file grows in steps of 16 KB, and there is room
for 15 KB more of code and constants before the next one. A part that needs more than the limit raises
it, and says here what for:

- It was 350,000 before the [Moon](moon.md), the [planets](planets.md) and the [stars](stars.md) came, which take 17 KB.
- It was 370,000 before [light and shadow on the ground](relief.md) did. These take 23 KB of code, 14 of them to unpack
  heights and to make slopes of them, and 3 KB of constants.
- It was 386,000 before the program could show [the Earth out of one file](store.md), of which only what is in view is in
  memory. That takes 51,104 bytes, 36,160 of them machine code. What for, by where in the source each byte of it began:

| | |
|---|---:|
| which blocks there have to be, what is read first and what goes for it (`atlas_store`) | 8,500 |
| what becomes of a block: its place in the GPU's memory, lists and boxes, what a picture copies (`atlas_land`) | 5,900 |
| a block out of its bytes, with the builders of `atlas_geo`, which begin anew for each of them | 5,200 |
| the thread, and the disk | 5,000 |
| the head of the file, where its blocks are, checksums, limits and room (`atlas_gate`) | 4,800 |
| the application: the option, what is said, when it looks again | 2,500 |
| the engine: slots, and what may still be read out of them | 2,100 |
| what comes with Rust | 2,000 |

All of that is work that nobody had to do before: files that are read as a whole need no list of what is there, no order
in which to read, no place for each piece, no thread, and nobody who tries again. The way that reads them is still there,
for whoever names files of their own. What both ways need is there once: corners are made by the same code whatever
the pieces were read from, one walk chooses the tiles of both, and one thread reads out of a file and out of
[a phone's package](android.md#files).

It was 437,000 before [the air of a picture came out of a table](atmosphere.md#the-table). That takes 19,365 bytes: 7.6 KB of
machine code, and 11.4 KB of programs for the GPU, the two that fill the table and what the globe's have more. There was
room for 11.1 KB then, so that is one step.

It was 453,000 before there were [buildings](houses.md). They take four steps:

| what buildings take | bytes |
|---|---:|
| reading their file, and making a mesh of each | 35,200 |
| which of them are in the picture, and in what light | 9,900 |
| the engine: a pass with depth and four samples, their corners, programs that are made before they are needed | 6,800 |
| the window: a key, and what to do without memory for them | 1,500 |
| pieces of Rust and of other parts that nobody needed before, or that stand alone now | 3,000 |
| constants: two programs for the GPU (3,400), the light of the sky, the codes of the file | 6,400 |
| texts, and how functions use the stack | 400 |
| together | 63,100 |

(If the two crates that make meshes of them were compiled to be small, they would have 6,500 bytes less, and the file would
be as large, for it grows in steps. They are compiled to be quick, as all is that works through thousands of corners.)

It was 519,000 before [the ground had a surface](ground.md) (`--ground`). That takes 18.6 KB, and one step: 16.1 KB of machine
code, for pieces out of tiles, which of them are in the picture, a pass of its own and the option, and 2.4 KB of constants, most of
them what the globe's program has more, and the one for corners. It was 536,000 before that ground had levels of detail and a file
with [finer ones for a part of the Earth](ground.md) (`--finer`). That takes 18.8 KB and one step more: 17.5 KB of machine code, to choose a
level for each piece, to make walls where two of them meet, to read such a file, and to say whose heights they are, and
1.3 KB of constants. It was 552,000 before [the camera stayed above that ground and fingers took hold of it](ground.md#the-camera). That takes 4.7 KB
of machine code, and there was 1 KB of room, so it is one step more. That [names stand on it](names.md) takes 0.9 KB of that step.

It was 569,000 before the program could [ask how strong the northern lights are](ask.md) (`--live kp`). That is there also if
nobody switches it on, and takes one step: there was room for 12 KB. It is 21,200 bytes of machine code, 2,300 of
constants and 400 of texts:

| what asking takes | bytes of machine code |
|---|---:|
| when somebody is asked, what is kept of it on the disk and what if that is gone, the thread | 7,300 |
| the connection (`connection.rs`) | 2,500 |
| the option, what is said of it and in a picture's file, and a new number that glides in | 2,300 |
| the answer: a reader for HTTP | 1,300 |
| the reader of the Kp index, which stands alone now that two need it | 500 |
| what comes with Rust: memory, texts, parts of them, and who has the last share of something | 7,300 |
| together | 21,200 |

(It was 28,000 at first. What starts a program and what starts a thread are compiled to be quick, as all of `atlas_sys` is, and
`main` and the thread that asks had become a part of them, and were compiled so as well. They stand alone now. And
Rust's `clamp` for numbers of 64 bits brought half a KB along, to say what is wrong with its limits.)

It was 589,000 before [the world could be drawn smaller than the picture and enlarged](pace.md#a-smaller-world-enlarged) (`--scale`). That takes 6.3 KB of
machine code and 1 KB of constants, half of these the two programs that enlarge. There was room for 4 KB, so it is one step. (The table below was made before.)
That the program chooses [by itself how much smaller](pace.md#what-chooses-the-scale) takes 5.7 KB of machine code and 0.5 KB of constants more of that step.

It was 605,000 before [the ground](ground.md) could be as fine as it was surveyed, in several places at once, and was rock and snow high up. That takes
5.3 KB, 4.2 of them machine code, and is one step: 4,000 bytes for more than one place, 700 for cells of 3 m, 400 for what the ground is made of. (What makes
such ground out of surveys is not in the program.)

It was 622,000 before the program could show [what covers the ground](cover.md). That takes 41.0 KB, and since there was room for 14, two
steps. It was 38.9 KB when this was counted, 30,268 bytes of them machine code, by where in the source each of them began:

| what covers the ground takes | bytes |
|---|---:|
| the reader: a thread that reads tiles and keeps the last of them, the option, what is said (`atlas_app`, `atlas_sys`) | 8,300 |
| the gate: the head of the file, where its tiles are, and each out of its bytes (`atlas_gate`, and the questions and tables in `atlas_geo`) | 8,400 |
| the drawing: which tiles a picture reads, and the table by which the program finds them (`atlas_cover`) | 4,800 |
| the drawing: an image with places, the buffer that tiles go through, what each frame is told (`atlas_engine`, `atlas_gpu`) | 4,800 |
| pieces of Rust and of mathematics that nobody needed before | 4,000 |
| constants: what [the globe's program](spirv.md#packed) has more | 6,200 |
| constants: the colours, and the tables of the reader | 1,800 |
| texts, and how functions use the stack | 600 |
| together | 38,900 |

(Compiled to be as small as can be, the gate and the choice of tiles would have 2.9 KB less.)

It was 655,000 before there were [photos of the ground](photos.md) (`--photos`). They take 24.8 KB, and there was room for 7, so that is two steps, the second for 1.1 KB. What their
21,184 bytes of machine code are for, by where in the source each of them began, and what else there is:

| what photos take | bytes |
|---|---:|
| the program: another kind of tile for the thread, the option, what is said (`atlas_app`, `atlas_sys`) | 6,700 |
| a tile out of the answers in the file: waves, colours and which blocks count (`atlas_geo`) | 5,100 |
| the gate: the head of the file, where its tiles are, and the answers (`atlas_gate`) | 4,500 |
| the drawing: a second image with places and what each frame is told (`atlas_engine`, `atlas_gpu`) | 2,200 |
| the drawing: which tiles there are to be read, and a ground that is a surface (`atlas_cover`, `atlas_ground`) | 1,900 |
| pieces of Rust and of mathematics, and all else | 800 |
| constants: what [the globe's program](spirv.md#packed) has more, and texts | 3,600 |
| together | 24,800 |

What its machine code consists of, in bytes:

| | |
|---|---:|
| the application: options, files, flying, exposure, and what it gives the engine of heights | 94,000 |
| the engine, and what is said to the driver | 76,800 |
| land, lines, names, and what they are read into | 47,300 |
| [buildings](houses.md): reading their file, their meshes, their light, and which are in the picture | 44,200 |
| what comes with Rust: texts, sorting, memory | 38,500 |
| and to write and read numbers | 16,200 |
| [what is asked of the system](sys.md), and the thread that unpacks blocks | 12,800 |
| the globe, the sky, frames, the camera | 12,900 |
| the window, pictures, the gate | 10,100 |
| pieces that the compiler found in several of these, and wrote down once | 8,700 |
| [the ground with a surface](ground.md): its pieces and their levels, its files, its pass, its options | 34,400 |
| to ask how strong the northern lights are | 21,200 |
| together | 417,100 |

There are 106 KB of constants besides (55 of them are [the GPU's programs](spirv.md#packed)), 11 KB
of texts, 6 KB of tables that say how functions use the stack, and 9 KB of data that can change.

**What keeps it small:**

- **It is made without Rust's standard library** ([the system](sys.md)). With that it had 569,712 bytes,
  and 218,200 of the 401,300 of its machine code were this library's: 138,500 alone to say where a
  program failed.
- **What runs seldom is compiled to be small** (`opt-level = "z"`): the application itself, the
  window, the engine and the GPU's crate. What works through thousands of tiles, corners or names is
  not.
- **What reads the ground's files and chooses its tiles is compiled at level 2, not 3** (`atlas_gate`, `atlas_land`,
  `atlas_store`), which is 5,200 bytes less. Nothing takes longer that could be measured. At level 3 and at level 2 the
  tiles for a picture take 9.3 and 9.1 µs on average, and 14.3 and 14.3 out of blocks, and to read and unpack all 214
  blocks takes 142 and 140 ms. A start takes 570 to 770 ms of the processor's time, half of 4 to 8 runs each: at level 2
  it is 10 to 25 ms less in three cases (the globe and Norway, out of five files and out of one), and 30 ms more in one.
  (In turns, on an Apple M1 Pro that had other work. When it has none the blocks take 40 ms.)
- **The ground with a surface is compiled to be small as well** (`opt-level = "s"` for `atlas_ground`): 6,800 bytes less, which is one
  step of the file. To choose the pieces of a picture takes as long as before, and a start with a degree of 30 m 1.2 to 1.4 s of the
  processor's time either way.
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
