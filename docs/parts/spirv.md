# Cutting and packing GPU programs (`atlas_spirv`)

A shader holds all of its optional parts. Which of them are on, how many samples
they take and what the output is are its *settings*: its specialization constants.
Vulkan would leave them to the driver, which gets the whole program and the values,
and makes of them what it likes. SwiftShader keeps the code of a part that is off
and decides again for every pixel not to run it.

So no driver hears of settings. When a pipeline is made, `atlas_spirv::cut`
writes the values into the program and leaves out the code that can then never
run:

- settings, and what is computed from them alone, become plain constants;
- an `if` that they decide becomes a jump to the side that is taken;
- blocks that nothing leads to any more go, loops and all;
- a value chosen by where control came from (`OpPhi`) forgets the ways that are
  gone;
- a variable that only code that is gone has mentioned goes: a program without land does
  not ask for the image that says where land is. What the vertex stage works out for a part goes
  from both programs with that part, and from the list where a program begins. (What no code at
  all mentions stays there.) Not every number in what is left is an id: which part of a vector is
  meant, or which function of GLSL, is as small a number, and no mention;
- what is said at the beginning about a value that is gone goes with it: its name,
  and that it need not be exact (`mediump`) or has to be (`precise`).

Everything else is copied as it is. The program is not optimised again.

## What it understands

What `glslc -O` makes of this repository's shaders, and no more: one function; an
`if` on a setting, on a comparison of settings, or on two of them joined by "and".
Anything else is an error with a reason, not a guess: a setting that decides whether
a loop runs or begins again, an `if` that would never be over, an operation or a way
to end a block that it does not know, a setting without a value or of 64 bits, a
block that stands before all that still lead to it.

Such an error cannot reach a user. `xtask shaders` cuts every shader in every
combination of its settings that the engine can ask for (53,761 for the globe, whose
roads and [what covers the ground](cover.md) are off without land, and whose air comes out of no table without air; [photos](photos.md) are off without a ground that has a surface) and has
`spirv-val` check each result before anything is written, and `ci` does it again. The
last word is `spirv-val`'s, not this list's, so it is made sure that it is heard: a
unit test says "invalid" in its place, and it has to find something wrong with half of
every shader. If a program could not be cut on a device after all, `render` would say
why. The driver never gets a whole one.

It is handed nothing from outside: the only programs are those in the binary. One in
SPIR-V newer than 1.3 is refused: nobody has looked at what is different there.

## Packed

The fifteen programs have 185,588 bytes. In the application they take 64,867 (`pack.rs`). A word
of a program is a small number for the most part, or an id: the number of a value that an
instruction has made. `xtask shaders` numbers the ids in the order in which they first appear
(`spirv-opt --compact-ids`), so most of them are new, or were a moment ago. So:

- a byte below 96 is that number;
- a byte from 96 to 127 is an id, so many before the next new one;
- everything else takes groups of seven bits, as many as it needs;
- the first word of an instruction, which has its length in the upper half, is turned so that it
  fits into two or three of them.

It is packed while the engine is compiled, by a `const fn`, and unpacked when a pipeline is
made. What comes out is what `xtask` made, word for word: tests look at each of the fifteen on its
way into the driver (`e2e_the_driver_gets_the_programs_of_the_land_as_they_are`,
`…_of_names_as_they_are`, `…_of_buildings_without_what_is_off`, `…_the_program_of_the_ground_as_it_is`, and the one below for the globe's and
those that fill the table of the air). On Android there are two more, for names on a display that is
turned: 13,280 bytes, packed 4,207 (`e2e_names_have_a_program_for_each_way_a_display_is_turned`). And there are two that
[enlarge a world](pace.md#a-smaller-world-enlarged) which is drawn smaller: 1,492 bytes, packed 517. Bytes
that are no packed program are an error, as everything is here that cannot happen.

The seven programs that there were before names, in other ways:

| | bytes |
|---|---:|
| as they are | 81,828 |
| groups of seven bits, nothing else | 38,408 |
| and the first word of an instruction turned | 34,042 |
| **and ids by how new they are** | **27,137** |
| DEFLATE, as the gate undoes it, each program by itself | 27,889 |
| DEFLATE, after ids were numbered anew | 26,847 |

(Until 2026-12-24 the bytes from 64 on were ids. The types that nearly every instruction names have
low numbers as well, right behind all that the head of a program says something about. With one image
more those of the globe's came to be more than 63, and the eleven programs would have taken 51,476
bytes. With 72 to 100 in place of 64 it is 49,158 to 49,336, whichever it is, and 96 leaves the most room.)

A general compression would be no better, and the gate's decompressor is for what comes from
outside. Without this the lines would have made the application larger than its budget: 635,248
bytes instead of 585,712.

## Budget

- It runs when a pipeline is made, which a steady frame never does: 17 µs to unpack the
  globe's two programs and 123 to 140 µs to cut them, a thousandth of what the driver then takes to
  compile them. With all of it in `mediump`, which makes 840 names and decorations of 14, it took
  0.23 ms.
- It allocates nothing (`e2e_offscreen_pipeline_cache_evicts_and_recompiles_the_same_program`
  asserts it): 85 KB of stack for the globe's two unpacked programs and as much for the result, 13 KB for up
  to 320 blocks, 2 KB for two sets of up to 8192 ids.
- A pipeline keeps nothing of it. The shader modules are gone when the pipeline is
  made; before, two stayed for as long as the engine.

## Measured

SwiftShader on an 8-core Apple M1 Pro VM. The version before, which left the
settings to the driver, against this one.

One view (dusk from 900 km, 960 x 600, linear output): the time of a frame, best of
60 in five runs, and what the first frame takes longer than that, which is mostly
the compiler:

| parts | frame before | now | | first frame before | now |
|-------|---:|---:|---:|---:|---:|
| none | 7.2 ms | 1.8 ms | -75% | +118 ms | +35 ms |
| graticule | 8.1 ms | 2.7 ms | -67% | +133 ms | +41 ms |
| atmosphere, tier 1 | 15.1 ms | 10.4 ms | -31% | +132 ms | +67 ms |
| both, tier 1 | 15.5 ms | 11.0 ms | -29% | +138 ms | +72 ms |
| both, tier 3 | 31.3 ms | 25.9 ms | -17% | +138 ms | +72 ms |
| aurora, tier 1 | 30.7 ms | 28.8 ms | -6% | +124 ms | +86 ms |
| all, tier 1 | 39.4 ms | 38.8 ms | -1% | +139 ms | +129 ms |

The aurora alone, in seven kinds of views at night: CPU time per frame in ms, summed
over all cores, smallest of four runs.

| | off | tier 0 | tier 1 | tier 2 | tier 3 |
|---|---:|---:|---:|---:|---:|
| before | 60 to 61 | 86 to 173 | 90 to 222 | 98 to 299 | 115 to 482 |
| now | 15 to 17 | 73 to 154 | 77 to 200 | 85 to 275 | 102 to 457 |
| | -72% to -75% | -10% to -16% | -10% to -15% | -8% to -13% | -5% to -12% |

It mends something that had gone wrong unnoticed. The bare globe with its graticule
took 7.0 ms (1280 x 720, SDR) before there was an aurora in the shader. With the
aurora and the dithering in it, both off or as good as free by themselves, the same
frame had come to take 14 to 15 ms. It takes 4.7 ms now, and no part that is added
can make it slower again.

Nothing here says what a GPU gains. A driver that writes the settings in by itself
and then drops what cannot run gains a shorter way through its compiler, no more.
What does not depend on the driver any more is that a part that is off is not there.

The program the driver gets, for linear output:

| parts | words | instructions that do work |
|-------|---:|---:|
| the whole shader | 19,096 | |
| all | 11,883 | 1,390 |
| all but the roads | 11,841 | 1,384 |
| nor relief | 11,119 | 1,275 |
| nor the planets | 10,836 | 1,238 |
| nor the Moon | 9,675 | 1,068 |
| nor rivers and borders | 9,573 | 1,058 |
| nor ice | 9,496 | 1,048 |
| nor any land | 9,331 | 1,034 |
| nor the sun | 9,024 | 991 |
| aurora | 6,620 | 638 |
| atmosphere and graticule | 5,351 | 431 |
| atmosphere | 4,764 | 337 |
| atmosphere out of a table | 4,360 | 265 |
| relief | 3,669 | 187 |
| Moon | 3,863 | 218 |
| planets | 3,230 | 115 |
| sun | 3,254 | 121 |
| graticule | 3,534 | 172 |
| land, rivers, borders and roads | 3,256 | 108 |
| land, rivers and borders | 3,214 | 102 |
| land and ice | 3,189 | 102 |
| land | 3,112 | 92 |
| land and what covers it | 5,310 | 404 |
| none | 2,947 | 78 |

When a part comes into the shader, every program without it stays as it was, but for words that
declare constants and types: 40 for the sun, 58 for the land, 29 for the ice, 21 for rivers and
borders, 48 more for northern lights since they [keep fewer numbers](aurora.md#measured), 52 for the
Moon, whose light leaves 39 more in the air, 37 for the planets and their glare, 61 for relief, 156
for the formula that says [how deep the air is on the way to the sun](atmosphere.md#the-way-to-the-sun),
33 for [roads](roads.md), 67 for [the table of the air](atmosphere.md#the-table), which leaves 46 more in
the air without a table, 57 for [an image of the aurora](aurora.md#out-of-an-image), which leaves 29 more in an
aurora that every pixel works out, and 58 for [the ground's surface](ground.md), which leaves 5 to 14 more where there is air
or an aurora, and 66 for [what the ground is made of](ground.md#what-it-is-made-of). (Of those that do work it leaves one or two: a value that would have come two ways and now comes one. That is
no work for a GPU.) And it is 259 for [what covers the ground](cover.md#the-picture), which has colours, a table and a
block of numbers to declare, and leaves 9 more in land without it: a jump, and a choice with one way left. (Beside borders roads that are off leave 22 more: labels, between which nothing is left
to do.)
To a pixel a star is what a planet is, so stars are not in this table. What knows them is the program for the
corners of triangles: it has 946 words and 44 instructions that do work without points of light, 1,987 and 183
with planets, and 2,279 and 222 with stars, with planets or without. With everything but relief on it has 2,580
and 266: it knows the air and the sun then, and the Moon, whose [glare](moon.md#its-glare) it works out as well.
Relief takes 110 and 18 more there. The table of the air takes 1,438 and 215 more, which say where in it which ray is.
24 pictures without the sun were the same as before it came, to the last bit, 48 without the Moon
the same as before its light did, and 48 without planets the same as before they came. (Lakes
are not in this table: the globe's program does not know of them.) A test holds this table, what is said
here of the program for corners, and the two sizes above against the programs
(`e2e_the_document_says_how_large_the_programs_are`).

## Tried and rejected

- **Looking through all removed code for each name and decoration** is six lines
  shorter and as fast for the shader as it is (57 to 77 µs, now 54 to 73), but takes
  up to 2.4 ms when all of it is `mediump`.
- **A list of the instructions that compute nothing** would have to be complete. Every
  other one names the type of its result first, so that is what is looked for.
- **Writing the values in without cutting** takes the same time off a frame and
  leaves the code of the parts that are off in the program (6,461 of 6,745 words with
  nothing on, before the sun came), for the next driver to do with as it likes.
- **Optimising again** (`spirv-opt -O` on the result, also before the sun): 461 words
  instead of 591 with nothing on, counted without unused constants, 6,103 instead of
  6,213 with everything, and no measurable time, for a tool that would have to ship.

## Tests

`tests/e2e/tests/programs.rs` looks at every program on its way into the driver, for all 576
sets of parts without planets and relief that there can be (the 96 without lines or the Moon with all 4 outputs,
the others with one of them, in turn), for one in four of those with planets, stars or both, and for one in five
of the 1,152 with relief: it is exactly the code of which the tests' own reader of SPIR-V says that it can
run, in both stages. For all 2,304 of them, with every output and every tier, 36,864 programs, it is made sure
that none asks for an image that it does not look at. The pictures are those of the whole
program, whose settings the driver works out by itself, up to rounding (at most 0.07% of the
numbers of a picture differ, almost all by the last bit). The unit tests hold every rule, and
everything that must be refused, on small programs written out by hand.

An independent review wrote 400 random shaders with `if`s, loops, `break`, `continue`
and `return` on settings and on values. Of 4800 ways to cut them 255 are refused, and
`spirv-val` finds nothing wrong with the other 4545, which draw what the whole ones
draw. It also found four kinds of programs, none of them in use here, that came out
invalid and without an error. They are now cut right (`mediump` and `precise`) or
refused, and in the unit tests.

Another one, when rivers and borders came, found that pictures without land asked for the image
of the land: all with dithering, and all with an aurora. The id of that image is 10, and so is
the number of GLSL's `fract`, which both of them use. No picture was wrong, but a program may
not ask for what nobody gives it. So `names` knows now which words of an instruction are ids.

No program asks whether an unsigned number is 0. Samsung's drivers for Xclipse before version 25
may get that wrong: they are in [the list of what Dawn goes round in
drivers](https://raw.githubusercontent.com/google/dawn/main/src/dawn/native/Toggles.cpp)
(`vulkan_rewrite_unsigned_compare_zero`). Three places in the shaders did. They ask whether it is
less than 1 now, as Dawn does, and a test looks at all programs, those for Android too
(`e2e_no_program_asks_whether_an_unsigned_number_is_nothing`). Whether anything was wrong on such
a phone is not known: none has drawn this yet.

No program for corners has a way out (`return`) before its end. glslc puts all of a program that has
one into a `switch` with nothing but a default case, and if a loop comes after the way out Mesa's
compiler for Mali goes down with it ([how that was found](../PHONES.md#what-compilers-say)). The
program for lines had four of them. They are ifs around the rest now, and a test looks at all five
programs for corners (`e2e_no_program_for_corners_is_left_before_its_end`).

Since 2026-12-25 that holds for all programs, and for every function in them. A phone's GPU drew blocks of one colour where
every pixel works out northern lights ([which one](../DRIVERS.md#known-of-phones-drivers)), and that loop had a `switch` of
this kind in it. It also began with a value that nobody had set, which is no fault as long as nobody reads it, but a compiler has to
understand that. No program does either now (`e2e_no_program_has_a_switch_or_a_value_that_nobody_has_set`). That took 14 words
off the globe's program, and changed no picture.

## Known flaws

- **Unused values stay.** Constants, inputs and types that only an absent part used
  are still declared: with nothing on 2,312 words instead of some 970. They cost no
  time that could be measured.
- **A condition with a computed half is not followed.** For `if (F_PART && x)` the
  part's code would stay. The shaders write `if (F_PART) { if (x) ... }` instead, and
  `e2e_disabled_parts_are_unreachable_in_the_gpu_program` fails if one does not.
- A setting cannot choose the case of a `switch`, nor whether a loop runs at all or
  begins again. (How often one runs may depend on a setting.)
- It has to be extended when a shader needs more: a second function that is not
  inlined, `discard`, arithmetic on settings, "not" and "or".
- That blocks stand in an order SPIR-V allows is asked of all that run, whether or not
  something was cut there: a program may be refused that would have come out valid.
- Measured on one driver, which runs on the CPU.
