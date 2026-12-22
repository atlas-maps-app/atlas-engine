# Cutting GPU programs (`atlas_spirv`)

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
  gone.

Everything else is copied as it is. The program is not optimised again.

## What it understands

What `glslc -O` makes of this repository's shaders, and no more: one function; an
`if` on a setting, on a comparison of settings, or on two of them joined by "and".
Anything else is an error with a reason, not a guess: a loop that a setting decides,
an `if` that would never be over, an operation or a way to end a block that it does
not know, a setting without a value.

Such an error cannot reach a user. `xtask shaders` cuts every shader in every
combination of its settings (96 for the globe) and has `spirv-val` check each
result before anything is written, and `ci` does it again.

It is handed nothing from outside: the only programs are those in the binary.

## Budget

- It runs when a pipeline is made, which a steady frame never does: 50 to 95 µs
  for the globe's program, a thousandth of what the driver then takes to compile it.
- It allocates nothing (`e2e_offscreen_pipeline_cache_evicts_and_recompiles_the_same_program`
  asserts it): 29 KB of stack for the result, 10 KB for up to 256 blocks.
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
| the whole shader | 7 240 | |
| all | 6 799 | 822 |
| all but the sun | 6 475 | 776 |
| aurora | 4 768 | 536 |
| atmosphere and graticule | 3 202 | 283 |
| atmosphere | 2 955 | 245 |
| sun | 1 819 | 89 |
| graticule | 1 742 | 81 |
| none | 1 495 | 43 |

When the sun came into the shader, every program without it stayed as it was, but for
40 words that declare constants. 24 pictures without it are the same as before, to the
last bit.

## Tried and rejected

- **Writing the values in without cutting** takes the same time off a frame and
  leaves the code of the parts that are off in the program (6 461 of 6 745 words with
  nothing on, before the sun came), for the next driver to do with as it likes.
- **Optimising again** (`spirv-opt -O` on the result, also before the sun): 461 words
  instead of 591 with nothing on, counted without unused constants, 6 103 instead of
  6 213 with everything, and no measurable time, for a tool that would have to ship.

## Tests

`tests/e2e/tests/programs.rs` looks at every program on its way into the driver, for
all 32 sets of parts and all 3 outputs: it is exactly the code of which the tests'
own reader of SPIR-V says that it can run. The pictures are those of the whole
program, whose settings the driver works out by itself, up to rounding (at most 0.14% of
the numbers of a picture differ, almost all by the last bit). The unit tests hold every rule,
and everything that must be refused, on small programs written out by hand.

## Known flaws

- **Unused values stay.** Constants, inputs and types that only an absent part used
  are still declared: with nothing on 1 495 words instead of some 590. They cost no
  time that could be measured.
- **A condition with a computed half is not followed.** For `if (F_PART && x)` the
  part's code would stay. The shaders write `if (F_PART) { if (x) ... }` instead, and
  `e2e_disabled_parts_are_unreachable_in_the_gpu_program` fails if one does not.
- A setting cannot choose the case of a `switch`, nor whether a loop runs at all.
  (How often one runs may depend on a setting.)
- It has to be extended when a shader needs more: a second function that is not
  inlined, `discard`, arithmetic on settings.
- Measured on one driver, which runs on the CPU.
