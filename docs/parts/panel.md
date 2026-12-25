# The debug panel (`atlas_frame::panel`, `atlas_engine::panel`, `shaders/panel.*`)

A phone in the hand has no terminal and no keyboard. The panel is what stands in for both in [the debug package](debug.md):
characters over the picture, and buttons for fingers.

**The program for everybody has none of it.** All of it is behind the cargo feature `panel` of `atlas_engine` and
`atlas_frame`, which `atlas_app/debug` enables and nothing else does.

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
characters in one buffer. The rules of order (`atlas_vk::trace::order`) know from the number of the first vertex which words
a draw reads, and every test of the panel is under them.

An engine has nothing of it, no buffer and no program, until `Engine::set_panel(true)`. A frame with a panel is refused
before that, and so is a panel that does not fit: more than 2,048 characters, a character that does not exist.

## Budget

| | |
|---|---|
| memory | 18,560 bytes: 2,048 for the letters, and 8,256 for each picture that may be in flight |
| a frame with it | one draw, 6 vertices, 32 bytes of push constants, 4 bytes for each character and 64 for the colours |
| allocations and new objects in a steady frame | none |
| the program for everybody | nothing, tested call by call |
| the GPU | for each pixel under it three words out of a buffer and whole numbers, no image, no loop |

Open on a phone that stands (1080 × 2340) that is a little less than half of all pixels, closed one in 70. On SwiftShader the
quickest of 60 pictures of that size with land, lines and names took 179.9 ms without a panel, 176.7 ms with a closed one and
179.5 ms with an open one, on a machine that had much else to do: what it takes is less than what one picture differs from the
next. That is no phone. There the panel can say it itself: the GPU's time with it open and closed.

## How it is tested

```sh
cargo test -p e2e --features debug --test debug_panel --test debug_panel_turned
```

- Every dot of every character in every colour, over all that a picture can have, in all six kinds of passes and all four
  turns, compared with a second way to work it out (`e2e::panel::over`), and on all four outputs.
- What was asked for is read out of the picture as text again (`e2e::panel::read`), by whoever knows the letters and where to
  look. Some letters are drawn once more by hand in the test, so that a font in a mirror is noticed.
- A frame without a panel is told to the driver word for word as by an engine that has never heard of one.
- Each call that it consists of fails once, and nothing is left behind.

## Known flaws

- There is ASCII and nothing else: no name of a town with an accent could be written with it.
- No phone has drawn it yet.
