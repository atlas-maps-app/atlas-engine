# Photos of the ground (`atlas_geo::photo`, `atlas_gate::Photos`)

What the ground looks like from above, out of photos that were taken from satellites and aeroplanes: in cells from some 40 km, for a
whole face of the cube, down to 7 cm, wherever somebody has them. **No such file ships.** The engine reads the form of file that is
described here, one for each area, and says itself nothing about where to get one. Whoever has the photos makes one ([below](#where-they-come-from)).

| | |
|---|---|
| `atlas_gate::tiff::Photo` | lets in swisstopo's photos, part by part ([gate.md](gate.md)) |
| `assembler/src/photos.rs`, `code.rs` | puts photos of any size and plane on the tiles, makes the coarser ones, and packs them |
| `xtask photos` | makes the file, proves it, and says what a file says of itself |
| `atlas_geo::photo` | what a tile has, and which questions it is told by |
| `atlas_gate::Photos`, `PhotoWay` | lets in the file, tile by tile |
| `atlas_cover` | which tiles a picture reads, which place each has in the GPU's memory, and by what the program finds them |
| `atlas_gpu` (`sheets.rs`), `atlas_engine` (`cover.rs`) | the image with these places, and how tiles get there |
| `shaders/ground_photos.glsl`, `ground_tiles.glsl` | the colour of a pixel, for the globe's program |
| `atlas_app` (`cover.rs`, `ground.rs`) | the file, and the thread that reads it |

They lie on [the ground with a surface](ground.md), and are absent without it.

```
cargo run --release -p xtask -- photos --to FILE --name Zermatt --when 2023 --notice "©swisstopo" swissimage-dop10_2023_2617-1091_2_2056.tif ...
cargo run --release -p xtask -- photos --of FILE      # what it says of itself, and whether all of it can be read
```

`--notice` is whose photos they are, in the words that their owner wants ([below](#whose-photos-they-are)). Nothing is made without it.
`--step N` tells the waves in steps of N 16ths instead of 160. Half as much is about twice the bytes.

## Where they come from

From [SWISSIMAGE](https://www.swisstopo.admin.ch/en/orthoimage-swissimage-10), swisstopo's photos from aeroplanes: squares of 1 km in cells of 10 cm or 2 m on Switzerland's plane.
No photo, nor anything made of one, is in this repository. All numbers here are measured on 120 squares around Zermatt in cells of 2 m, and on
four in cells of 10 cm. As swisstopo wrote these squares it has written them from 2017 to 2025: three colours, packed as JPEG. **Those from 2026
on are refused**: they have four colours (the fourth is infrared), packed with DEFLATE.

### Whose photos they are

Nobody can see that in a photo, and nothing here guesses it. Whoever makes a file has to know it, and says it with `--notice`. The file says
it on, and so does whoever shows it.

- [Whoever shows swisstopo's data says "©swisstopo"](https://www.swisstopo.admin.ch/en/terms-of-use-free-geodata-and-geoservices), or one of the
  longer forms on that page.
- **The middle of the 20 largest lakes of Switzerland is not swisstopo's** in photos from 2018 on, but out of pictures of satellites. For these places
  [its page on SWISSIMAGE](https://www.swisstopo.admin.ch/en/orthoimage-swissimage-10) wants "Includes material © (2016-2018) Planet. All rights
  reserved". Whether that comes beside "©swisstopo" or instead of it is not said there. So for squares with such a lake both belong into `--notice`.
- **Photos on the same plane may be somebody else's.** Cantons and towns have some of their own, with other terms. A GeoTIFF that is let in here
  can have been written by anybody, and lie on either of the two planes that are known: Switzerland's, or the one over the North Pole.

### What a number in it means

swisstopo does not say it. (Its page on [SWISSIMAGE RS](https://www.swisstopo.admin.ch/en/orthoimage-swissimage-rs), another product, says that
no colours are corrected by hand there.) Read as sRGB it says how bright a cell looks in the photo: with that day's Sun, on that slope,
under that sky, as somebody liked it. That is not how much light the ground gives back. How far off it is was looked at with OpenStreetMap's kinds of ground, for each the
middle one of all cells (red, green, blue, as parts of all light). Beside it stands what the satellite Sentinel-2, whose numbers do mean that, has for the same kinds in the Lofoten, and for snow
the engine's own colour. (No such picture of Zermatt was at hand, and rock and meadows are not the same everywhere, so this is a comparison and no measurement of these places.)

| | in these photos | what such ground gives back |
|---|---|---|
| woods | 0.046 0.059 0.044 | 0.020 0.047 0.017 |
| meadows | 0.216 0.222 0.133 | 0.037 0.069 0.026 |
| scree | 0.306 0.320 0.286 | 0.055 0.069 0.040 |
| rock | 0.294 0.302 0.250 | 0.055 0.063 0.049 |
| ice and snow | 0.479 0.485 0.475 | 0.70 0.75 0.80 |

So the photos are far brighter than the ground, and snow, which cannot get brighter than white, is not. No curve goes through all of these: one with a power through woods, meadows and ice was
off by a factor of 2.1, and changed colours as well. So all light is taken times **0.584**, which leaves each colour what it is, and fits meadows and ice alike as well as one number can (off by a factor of 2.7 either way).
**Known to be wrong**: scree comes out 3.3 times too bright, rock 3.0 times and meadows 2.7 times, and these are most of such a place. Ice and snow
come out at 0.28, the middle one of all, and not at 0.7 to 0.8: 0.58 is what only pure white in a photo comes to. A camera whose numbers mean light,
as a satellite's do, needs none of this.

**The Sun of that day is in the photos**, with its shadows. Nothing takes it out so far, so a slope that lay in the shade stays dark at any time of the day.

## How a file is made

1. Pictures become light, and are laid on the plane where they were made. Those with cells of one size there are a layer, whichever file they are from. **Copies** of it have cells twice as wide, four times, and
   so on. A cell of a copy is the middle of four, in light and not in the numbers of the photo: half of a cell white and half of it black is 188, not 128.
2. A cell of a tile gets the light at its middle, out of the copy whose cells are about as wide as its own, evenly from cell to cell. The finest level is the one whose cells are about as wide as those of the picture:
   14 for 2 m, 18 for 10 cm. (On average they are 0.9 to 1.8 times as wide: 2.2 m for 2 m, and 14 cm for 10 cm.) Of two layers the finer one counts,
   wherever it has something.
3. There is a photo at a corner of the blocks if all cells of the four blocks around it are known. So nothing that is made up shows.
4. Each tile is told after the coarser one, as whoever reads it will have it and not as it was meant. Else what is lost would add up from level to level.
5. The chances begin with what is learned from some 400 of the tiles.

What a cell becomes depends on the pictures and on where on its face it is, and on nothing else: not on which part of a picture came first, nor on the number of threads.
`xtask photos` reads all of it as the engine will, and compares each border with that of the neighbour, before it writes anything.

**What is not made.** Pictures with more than 537 million cells together, for the maker has to hold them ([below](#budget)). That is said before any
of them is unpacked. And no file without a name, a day and a credit that people can see.

## What a tile has

`Cells`: a colour for each of 256 x 256 cells, and for four more rows and columns on every side, the *hem*, which are the
cells of the neighbours. The tiles are those of everything else on the globe ([geo.md](geo.md)). On level 14 a cell is 3.0 m wide in the
middle of a face of the cube, and 2.2 m on average.

- **A number is light that comes back from the ground**, written down as sRGB does it: 0 for none, 255 for all. It is not what a camera made of a
  view. So the engine's own Sun, sky and shadows can fall on it.
- **There is a photo or there is none**, for each corner of the blocks of 8 x 8 cells that a tile consists of. In between it
  comes in little by little (`Cells::share`), so photos end softly, over a block, and what is under them comes through.
- **Not every place has the same levels.** A tile says which of its quarters have something. The coarse levels of a file about a small area
  have no photo in them at all: there is one at a corner of the blocks only if 16 x 16 cells around it are known. So it is gone long before the photo
  is as small as one cell. The 12 x 10 km around Zermatt are 25 x 21 cells on level 6, and that has none.

## No seams

Tiles are unpacked one by one, in any order, and what two of them have in common has to be the same in both. Else one sees their
borders, as lines through every photo. Pictures that are packed by themselves, as JPEG and its successors do it, are each a little off in
another way.

Here the blocks do not begin at the border of a tile but four cells before it. So a block at the border lies half in one tile and half in the
other. Both have it, both are told the same about it, and both expect the same of it, because the coarser tiles that they come from
agree as well. It is told twice, which costs 6% more blocks (33 x 33 instead of 32 x 32), and in return the borders are the same to the last digit, with no
filter behind it. `crates/atlas_gate/src/photos.rs` cannot know whether a file's maker held to that: a file in which neighbours
differ is let in, and shows it.

It is so on one face of the cube. Over its edges a tile has the ground there as its own face sees it, and the cells of both do not lie on each
other. Nothing can be the same to the last digit there.

## How a tile is told

**After the coarser one.** That is needed first anyway: whoever flies there has it on the screen already. What it says is taken for
the finer one as well, twice as large and with soft steps, and only what is different is told: as waves, 64 for each block of 8 x 8 and each of three
planes (one for the brightness, two for the differences of colour), in whole steps of a size that the file names. Then come questions with yes or no for an answer: is
anything different in this block? How far does it go? Is this wave there, is it higher than one step, does it begin upwards? How likely a yes is depends
on what is around it and is learned as the tile goes on, and the answers are packed by that.

The order of the questions, their kinds and all numbers are in `crates/atlas_geo/src/photo.rs`, the bytes in
`crates/atlas_gate/src/photos.rs`: enough to write another reader, and `crates/atlas_gate/tests/photos.rs` has another writer that was made
after these two alone.

**Why not one of the known ways?** The same 16 tiles of level 14 (Zermatt, 2 m) in each, with bits for a cell. dB say how close the colours are to those of the
photo, more is better, and 3 dB are a factor of 1.4:

| | bits for a cell | dB |
|---|---:|---:|
| **this one, steps of 10** | 0.88 | 38.7 |
| this one, without the coarser tile | 1.21 | 38.5 |
| JPEG, as macOS writes it | 1.60 | 39.2 |
| | 1.23 | 37.4 |
| HEIC, as macOS writes it | 1.05 | 38.7 |
| | 0.79 | 36.9 |
| what GPUs read themselves (ETC2 without alpha), by a quick packer | 4.00 | 38.2 |
| the same, packed once more (xz) | 2.38 | 38.2 |

(An experiment outside of this repository. The coarser levels are not counted in the first row. With all of them it is about 1.2 bits, and none of the others has any: whoever took one of
those would need them as well.) HEIC would be as small. It comes with a reader that is many times as long as this one, with patents, and with seams.

**What was tried and left out**: to weigh each wave by what it costs, as good packers do. A block's price depends on what was told before it, and that is something else
in each of two tiles. So a block at their border would become another one in each. It is worth nothing measurable here either: at the same bytes the colours were as close
without it, once waves below 0.65 of a step are left out.

## Asking for it

```rust
Photos::new(first, size)                         -> Result<Photos, Refused>            // Photos::FIRST bytes are enough
photos.{name, when, notice, frame, levels, bytes}()                                    // what somebody is asked about
photos.place(tile, above)                        -> Result<Option<PhotoPlace>, Refused>
photos.read(tile, bytes, above, &mut room, &mut out) -> Result<&Cells, Refused>        // takes no memory
PhotoWay::new(photos, file).to(tile)             -> Result<Option<&UnpackedPhoto>, Refused>
cells.write(hem, &mut out)                                                             // red, green, blue, and how much of it counts
```

**One reading of the beginning is enough for a question** like "Zermatt, summer of 2023, down to 2 m, 6 MB, ©swisstopo: get it?"
`Photos::FIRST` bytes, 1.5 KB, have all of that, before anybody gets the rest.

## The picture

Where there is a photo the ground has its colour, instead of the green, rock and snow that [height, steepness and latitude make of it](ground.md#what-it-is-made-of).
All else is as it was: the Sun and the shadows, the air, names, and the sea to the bit. Where a photo ends its colour goes over into the other
one, within a block of 8 cells.

**The place on the map** that a pixel is over is straight below it, as on every map, and not on the way to the middle of the Earth. On a mountain of 4,478 m
in the Alps the two are 15 m apart, which is seven cells of a photo of 2 m.

**Which tiles.** The same rule and the same code as for [what covers the ground](cover.md#the-picture) (`atlas_cover::Choice`), with three differences:

- *Not every place has tiles.* What is there is known only from the tile above it. So nobody asks for a tile that the file does not have, and it takes no place
  (`Choice::of_some_places`). A photo of a valley has all 112 places for itself, though the picture shows half of Switzerland: over Zermatt that is worth
  more than a level.
- *The ground is a surface.* It may stand up to the viewer, so a pixel may be longer or shorter than on the ellipsoid. On a slope that is seen from the side a pixel is
  long one way and not the other; the level is that of the root of both. A tile is asked for as if the ground in it were as high as anywhere
  in the area of the photo (`Ground::highest_within`), and as if it were seen straight on: rather one too many than one too few.
- *When all is there a picture is the same, whichever tiles came first.* As long as tiles come, it is not known how many a picture needs. So this is looked at anew with each of
  them, and at rest it is the finest level for which there is room.

**The GPU mixes** the four cells around a place by itself, in light and not in the numbers of the photo (`VK_FORMAT_R8G8B8A8_SRGB`). The hem of one cell has those of the
neighbours, so nothing is seen where two tiles meet. In the last quarter of a level the next one comes in little by little.

### Budget, asserted by tests

| | |
|---|---:|
| the image, 112 places of 258 x 258 cells with 4 bytes each | 29,820,672 bytes |
| the buffer that tiles go through in a window: two for each of three frames | 1,597,536 bytes |
| what the program is told, once for each of two frames | 4,608 bytes |
| pieces of the GPU's memory for these | 3 |
| passes, draws, corners, bytes that are pushed, programs of a picture | none more |
| memory taken in a steady frame, and in flight | none |
| what a steady frame copies | nothing |
| reads of the image for a pixel | 1, or 2 in the last quarter before the next level |
| instructions in the program, all sides of all branches | 183 more (the bare surface has 189) |
| numbers that the program keeps at a time | [49 by day](../PHONES.md#how-many-numbers-a-program-keeps), 29 without anything else |

**No GPU has been asked yet how long it takes.** GPUs can read colours that stay packed (ETC2), in an eighth of the memory. That comes later, and the file stays what it is.

**Off means absent.** Without `--photos` an engine has no image, no buffer and no other kind of descriptor set, and what the driver hears of a frame is the same to the last
word. What is left behind is what [every part leaves](spirv.md#measured).

### In the program

```
cargo run --release -p atlas_app -- --finer HEIGHTS --photos FILE --lat 45.98 --lon 7.78 --alt 3300 --heading 265 --pitch 2 --window
```

`--photos FILE` switches the surface on as well. A thread of its own reads the file, since a tile takes some milliseconds to unpack, and keeps the last 16 of them. A picture of a
flight brings two tiles at the most, 533 KB, and never waits for one: what is not there yet is shown out of a coarser tile, or as the ground is without photos. `--out` waits until all is
there. What the photos are of, from when and whose they are is said when the file is opened, and every picture that the program stores has inside whose they are, as a text called "Copyright".
In the debug package they have a switch on the page with the parts. Off, nothing of them is left in memory, and on, the file is opened again.

## What can go wrong

- **Whose photos they are** stands in the file, and a file without it is refused. So is one in which nobody can see it: a credit of spaces, or
  with signs in it that nobody sees or that turn round what stands beside them ([gate.md](gate.md#texts-that-are-seen)). The same holds for the
  name and the day. Whoever shows the photos has to show the credit as well.
- **A file from anywhere** can say anything. Each beginning and each block has a checksum, against damage and not against
  somebody who wants to do harm. Whoever writes the sums right gets some photo or a refusal: every block ends, by the number of questions, which
  is bounded; no wave, however high, takes a number beyond its bits; unpacking takes no memory. No block may have more than 1 MiB.
- **A small file with more tiles than anybody can count.** Blocks only have to stand before the one that names them, so all tiles of a level can
  name the same four, and 5 KB have 4^19 of them. For whoever asks for single tiles that is nothing: each is read at once. Whoever goes through
  a whole file has to stop by itself. In an honest file each block is named once, so `xtask photos` stops as soon as the blocks that it has
  read are longer together than the file.
- **A small GeoTIFF with more cells than anybody can hold** is the same trick: all of its tiles are the same bytes. It is refused because its
  tiles have more bytes together than the file.
- **A tile in two ways.** As with the ground's cover, a tile can be written in more than one way: with others of the last bytes, and with waves
  that make no difference. What comes out counts.

## Budget

| | |
|---|---:|
| for whoever reads: the first bytes of a file, which say what it is | 1,486 bytes at the most |
| what is kept of them | less than 2,000 bytes (asserted) |
| a tile that is unpacked, with its hem | 419,000 bytes |
| room to unpack in, once for all tiles | 144,000 bytes |
| memory taken to unpack a tile | none (asserted) |
| the block of a tile | 1 MiB at the most (asserted) |
| for whoever makes a file: cells of all pictures together | 537 million at the most (asserted), 8 bytes each |
| for whoever proves one: blocks that are read | as many bytes as the file has at the most (asserted) |

## Measured

On an M1 Pro that had other work as well, by `xtask photos` in the release build. Time is that of all threads together.

| | 120 squares, cells of 2 m | one square, cells of 10 cm |
|---|---:|---:|
| the photos | 19.7 MB | 46.5 MB |
| the file, steps of 10 | 6,493,619 bytes, 54 KB a km2 | 10,150,348 bytes, 10 MB a km2 |
| bits for a cell of the finest level | 1.08 | 0.70 |
| the same with all coarser levels | 1.50 | 1.10 |
| how far the colours of the finest level are off, of 255 | 2.84 (39.1 dB) | 2.58 (39.9 dB) |
| time to make it | 13 s | 23 s |
| memory for that | 363 MB | 1,017 MB |

A tile takes 1.9 ms to unpack on that Mac (the middle one of all, for cells of 2 m; 1.5 ms for cells of 10 cm). **No phone has been asked yet.** Some
5 to 12 ms are a guess. With steps of 5 the 120 squares are 11.5 MB (43.9 dB), with steps of 1 they are 29.5 MB (54.3 dB).

An independent review compared the result with photos that `sips` had unpacked, at 7,400 places, with swisstopo's formulas and without any code from
here. Photos of 2 m lie less than 0.035 cells from where they belong, that of 10 cm less than 0.05 cells. The colours are off by 2.96 of 255 on level
14 and by 5 to 6 on coarser ones, where its filter was another one than here.

## Known flaws

- **A photo shrinks when one flies away from it.** A corner needs 16 x 16 known cells around it on every level, and a coarser cell needs all
  four of the finer ones. Of the 120 km2 around Zermatt the photo counts in full on 119.1 (level 14), 111.5 (11), 102.8 (10), 85.8 (9), 57.5 (8), 18.0
  (7) and 0 (6). A hole grows in the same way: one cell that is not known takes 3 x 3 blocks away on each level, some 700 m on level 10.
  Beyond that border the ground has the colour that height, steepness and latitude give it.
- **High up a photo in cells of 10 cm lies up to one cell off.** The maker takes every place at height 0 over the ellipsoid: 4 cm off at 1,650 m, half
  a cell at 2,050 m, 10.7 cm at 4,400 m. That is less than the 15 cm that swisstopo itself says of its photos, and nothing for cells of 2 m.
- **A tile that is meant to do harm takes some ten times as long as an ordinary one**: 41 bytes can ask for millions of answers, for zeros
  behind the end cost nothing. It was 22 ms where a real one took 1.8. It ends, and takes no memory. But a file can be full of such tiles, and
  `--of` reads them all: up to some ten minutes for each megabyte (reckoned).
- **The maker has all pictures in memory**, 8 bytes for a cell, and all of the file at the end as well. So with cells of 10 cm it ends at five squares of 1 km.
  More would have to be made region by region.
- **Where the photos are, what the place is called and how many levels there are is only what a file says of itself.** One that is called
  Zermatt can have photos of the South Pole. Whoever asks somebody "get it?" asks with a stranger's words.
- **SWISSIMAGE from 2026 on is refused** (four colours, DEFLATE).
- **The light is wrong**, by a factor of about 3 for most kinds of ground, and snow is too dark ([above](#what-a-number-in-it-means)).
- **The Sun of the day of the photo stays in it**, and Atlas's own light falls on it once more. A slope that was in the shade then is too
  dark at any hour.
- **What a cell becomes depends on the machine's sine and power as well**, while a file is made. So two kinds of computer may make files that
  differ in a few bytes. What is in a file is read alike everywhere: there are only whole numbers in that.
- **At the edges of the cube** neighbours are not the same to the last digit ([above](#no-seams)).
- **A text is seen, and that is all that is known of it.** Two letters of two alphabets may look alike. And a name in Persian or Hindi whose letters
  are held apart or together by a sign that nobody sees has to be written without it. So has a "©" from a phone's keyboard, behind which
  another such sign may stand.

And of the picture:

- **Photos with cells of 10 cm are not as sharp as they could be.** The program works out where on the Earth a pixel is with 32 bits. Those are steps of 0.4 m on the ground (worked out, not measured), so what is finer
  is not where it should be, and trembles in flight. Cells of 2 m and more are not touched by that.
- **One file at a time.** Two places in one picture have to be in one file.
- **Only on the ground with a surface**, which has no land with rivers, borders and roads yet, nor what covers the land.
- More tiles are asked for than are seen, because every tile counts as if its ground were as high as the highest of the whole area.
- How long a GPU takes for them, and whether a phone unpacks tiles as fast as somebody flies, is not known.
