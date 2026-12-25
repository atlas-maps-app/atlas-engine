# The Earth in one file

The land, the lakes, the ice, the rivers and the borders come as five files of 6.2 MB, which
are read whole when the program starts. That ends when there are roads and houses: the whole
Earth shall fit in [100 GB](../ROADMAP.md#the-100-gb-budget), and nobody has as much memory.
What is wanted is one file with all layers, as small as can be, of which only that is read,
unpacked and kept which is in view. There is one, and `atlas --world FILE` shows what is in it.

## What exists

**The file.** Its first bytes, 4 KB at most, name the layers: each has a kind (areas or lines), a
version, a number of levels, and the place of its first block. All others are blocks of one
layer each. A block has the pieces of a few levels, one above the other, and says where the
blocks below it are: whoever wants to see a place goes down from the first, and touches nothing
else. Places have 64 bits.

**The same bytes, wherever they stand.** All places count from the first byte of the head, not from that of
the file that they are in. So a file like this can stand inside of another as it is, and whoever reads it
there adds where it begins. The head has room to say which tile a file is about, so that one day a part of
the Earth can have one of its own. So far that is always the whole Earth: nothing writes anything else,
and the reader refuses it with words that say so.

**A piece says only what the one above it does not**, and that holds from block to block as well: the
first pieces of a block are quarters of one that is in the block above it. So a block can be
read only by somebody who has read those on the way to it. That is no loss: only the block above
says where this one is, and it is what is shown until this one is there. What has to be kept of it is
not all that is in it, but the corners of those pieces that have a block below them.

**Each block belongs to one place.** Its sum is made of its own bytes, of the name of the layer and the
tile, and of all that the piece above it has. With another piece above it, or none, it is refused as if
it were damaged, instead of being unpacked into something else. That costs no byte. It is looked at when
the block is read, so whoever keeps what is above many blocks cannot take the wrong one either. The sum
has 32 bits: of all wrong ones it lets one in 4.3 billion through, whatever they differ in.

**Where a block stands in the file does not matter**, as long as it is behind the head. So a file can be
brought up to date by adding to it: a block that has changed is written behind the end, then the one
that has its place and its sum, and so on up to the first of the layer. At last the head is written
anew. Whoever has read the old one can go on reading, because all that it leads to is still there. What
is no longer used stays until somebody writes the whole file again. (Nothing does that yet. The writer
makes whole files, in which every block stands behind the one that has its place.)

The place of a block comes with what is in it: bytes, pieces, chains, corners, blocks below, and
how much has to be kept for these. And the head says of each of these numbers the largest there is in a
layer. So a program knows when it opens the file how much memory the largest block will ever take, and
can reserve that once.

A layer of a kind or version that a program does not know keeps it from nothing else in the file,
however many levels it has and whatever its numbers mean there. Names, houses and heights can come later
as kinds of their own.

**Where the data come from** does not stand in the file yet. OpenStreetMap asks to be named. That will
be a layer of a kind of its own, with one block: for each of the other layers a text that has to be
shown, the date of the data, and the licence with its address. A program that does not know it passes
over it. One that does reads it when it opens the file. It has to be there, and `atlas` has to show it,
before the first file with such data is made. What ships now is in the public domain.

The format is written down in `crates/atlas_gate/src/world.rs`, bit by bit.

**The reader** (`atlas_gate`) opens no file. It says which bytes it needs, and gets them from
whoever has them:

```rust
let world = atlas_gate::world(&the_first_4096_bytes)?;
let land = world.layer("land").ok_or("no land")?;
let mut room = Room::of(&[*land], limit)?;                      // all memory that it takes
let first = land.first();                                       // first.range(): which bytes
let (content, below) = first.read(&bytes_of_it, &mut room)?;
let below = below.clone();                                      // the next one comes into the same room
for block in below.blocks(land) {                               // block.tile(): it has the quarters of that
    let (content, below) = block.read(&bytes_of_that, &mut room)?;
}
```

`content` is a [`Mosaic` or `Strokes`](geo.md) like that of the whole Earth, but of what is in one
tile: its first pieces are the quarters of that. `below` is what has to be kept for as long as somebody
may ask for the blocks below: their places, and what the pieces above them have.

**The writer** ([assembler.md](assembler.md#one-file)) and a command that makes one file of these
five: `cargo run -p xtask -- world earth.world`, and with `--check` before the name it proves that
a file was made of them. The file is not in the repository yet: without `--world` the program takes the five.

**What is in memory** (`atlas_store`) of a file that is far larger than that. For every picture a
`Store` is told which tiles are wanted, and how much of the picture each of them is. It says of each
what the finest is that is there, which blocks to read, in the order in which they matter, and which to
give up for them. It opens no file, knows no GPU and starts no thread:

```rust
let limits = Limits { blocks: 96, words: 384 << 10, orders: 4, memory: 8 << 20 };
let mut store = Store::new(&world.layers, &limits)?;            // all memory that it ever takes

// Whoever draws, for every picture:
for mut order in come_back.try_iter() {
    if let Some(slot) = store.arrived(&mut order) {
        copy(order.number(), slot);                             // what was made of it, to where it is drawn from
    }
    store.give_back(order);                                     // (when nobody needs its place any more)
}
store.begin();
for (layer, tile, weight) in the_view {
    let found = store.want(layer, tile, weight);                // slot, piece, level, and whether there is finer
}
while let Some(order) = store.next(|slot| forget(slot)) {
    to_read.send(order)?;
}

// Another thread, which has the file and a Room, for every order that it gets:
let range = order.place().range();
if file.seek(SeekFrom::Start(range.start)).and_then(|_| file.read_exact(order.bytes())).is_ok() {
    match order.unpack(&mut room) {
        Ok(content) if make(content, order.number()) => {}      // what is drawn, into the place of this order
        Ok(_) => order.refuse(),                                // there is no room for that
        Err(damaged) => say(damaged),                           // (and it counts as refused)
    }
}
come_back.send(order)?;                                         // whatever became of it
```

What is in the pieces does not stay in a store. Whoever draws has it, by the number of the slot. What
stays is what it takes to go down to a tile: of every piece where its quarters are, of every block
the places of those below it, and what the pieces above these have. `limits` says how many blocks may be
there with those that are on their way, how many words may be kept of all of them together, how many
orders may be out, and how much memory all this may take.
[What is in view](#what-is-in-view) says how it decides, and why so.

**An order goes round.** `next` gives it out, with memory for the bytes of the largest block. It is
unpacked elsewhere, comes back, and `arrived` takes from it what the store needs. But it belongs to
whoever holds it until `give_back`: `Order::number` is less than the number of orders, so there can be a
place for each of them in which the words for the GPU are made and wait until they are copied, for as
many pictures as that takes. An order of another store goes nowhere and changes nothing.

**What cannot be had.** An order may come back unread, because a disk was busy: then it is as if it had
never been given out, and the next `next` gives it out again. Whoever does not want to try again at once
waits before giving it back, or refuses it. What was damaged, or `refuse`d, is not ordered again as
long as the block above it is there, and `want` says so (`Finer::Refused`), until somebody calls
`try_again`: a while has passed, or there is a net again. `counts` says exactly how many blocks are
there, on their way, waiting for an order, without room, and refused. So whoever wants to know if the
picture is finished need not guess: it is when none is on its way and none is waiting.

## What comes out

| | blocks | bytes | its own file now | bits for each corner | memory to read any of them |
|---|---:|---:|---:|---:|---:|
| borders | 14 | 172,063 | 479,799 | 7.48 | 225,212 |
| ice | 32 | 345,223 | 928,916 | 6.58 | 276,648 |
| lakes | 25 | 292,508 | 819,981 | 6.59 | 264,652 |
| land | 92 | 931,075 | 2,619,004 | 6.63 | 335,352 |
| rivers | 51 | 541,229 | 1,389,985 | 7.62 | 177,900 |
| all | 214 | 2,282,484 | 6,237,685 | 6.89 | 453,316 |

Every corner of every tile comes out as it went in, and so does which of the 31,517 strokes are dashes
(8,481). To say that takes 125 bytes, because most strokes go on where one of the piece above does, and are
what that is. (The files that are compared below are older than that, and than the room for a tile in the
head. They have 135 bytes less.)

## Budget

- **Memory** to read blocks, one after the other: a `Room`. Its size is known from the head,
  `Room::memory()`, because that says how much of everything a block has at most. It is reserved once,
  if it is not more than the caller allows, and after that no block takes any, whatever becomes of it
  (asserted, to the byte): 21 bytes for each piece of lines and 25 of areas, 16 for each line and 28
  for each outline (without what is over 256 KB for all of these to check the borders with), 8 for
  each corner, and what is kept. Of that 20 or 24, 8 or 4, and 4 bytes are what comes out. Tables of
  14 KB are on the stack.
- **What has to be kept** of a block for those below it: `Extent::kept()`, known from its place as
  well: 56 bytes for each of them, 8 for each chain above them and 4 for each corner.

  | | blocks | kept if all of them are | of one, at most |
  |---|---:|---:|---:|
  | borders | 14 | 57,484 | 20,380 |
  | ice | 32 | 469,792 | 60,752 |
  | lakes | 25 | 196,672 | 52,164 |
  | land | 92 | 898,400 | 94,644 |
  | rivers | 51 | 146,224 | 15,844 |
  | the detailed map below, 14 levels | 11 | 187,684 | 43,808 |
  | the same, 16 levels | 17 | 287,936 | 43,808 |

  Of the blocks that a view of the five layers needs that is 366 KB on average, less than 669 KB in 19
  of 20 cases, and 915 KB at most (the 400 views below).
- **What is in memory** (`atlas_store`) is taken at the beginning, as a whole, and known before:
  `Store::memory()`. After that nothing is taken, whatever comes and goes (asserted, to the byte). With
  four orders, and room for all that any of the pictures below needed at once, it is 2.17, 2.50 and 2.63
  MB for the five layers, in 1440 x 900, 2880 x 1800 and 3840 x 2400. The four orders are 0.52 MB of
  that, and what is kept for the blocks below most of the rest. The thread that unpacks has a `Room` as
  well, 0.45 MB. In the made-up city it is 4.33, 7.50 and 10.28 MB, nearly all of it for that. What
  blocks keep comes in parts of 4 KB, so that nothing ever has to be moved: of the parts that are taken
  91% is used if all blocks of the five layers are there.
- **Time**: 15 ns for each corner on one core of an Apple M1 Pro. It grows with the bits of a block
  and not faster (asserted for pieces and for ways). Making the tables of a block takes as long as
  200 corners.
- **Time for a picture** (`atlas_store`), to want its tiles from all layers and to order what is
  missing, in flights with room for everything: 5 µs for half of the pictures of 1440 x 900 and 7 for 19
  of 20, 8 and 13 at 2880 x 1800, 9 and 20 at 3840 x 2400. That is 22 ns for each tile of a layer. Over
  the city, with two layers of 16 levels in 504 blocks, it is 9, 22 and 30 µs for 19 of 20. It grows
  with how many blocks there are whose places are known, and not with how many the file has. (The least
  of five times for each picture, on one core of an M1 Pro that had other work.)
- **Machine code.** All that it takes for `atlas` to show the Earth out of this file is 36,160 bytes ([where
  they go](app.md#how-large-it-is)). The reader has 8,700 of them, and was meant to have 4 KB.

This part began with the question what a corner of an outline or a line has to cost.

## Ways to write corners, measured against each other

What was measured is what shipped then: the five layers with 2,649,531 corners in 28,782 pieces. They have
2,649,507 since [every tile is made of what touches it](assembler.md#a-tile-by-itself). (The prototypes are not
in the repository.)

**What says something about a corner?** Bits for each, with all that belongs to its piece and its
chain:

| | land | lakes | ice | rivers | borders | all, bytes |
|---|---:|---:|---:|---:|---:|---:|
| now: how far from the corner before, 7 bits in a byte | 18.7 | 18.5 | 17.7 | 19.6 | 20.9 | 6,237,740 |
| direction and length of the steps before, whether it is on the border of its tile, its level | 13.8 | 13.7 | 12.9 | 14.4 | 15.0 | 4,583,000 |
| and the piece above, which shows the same more coarsely | 6.1 | 6.0 | 6.1 | 7.2 | 8.6 | 2,153,000 |
| **the piece above, and one symbol for each corner** | 6.6 | 6.6 | 6.5 | 7.6 | 7.5 | 2,267,329 |

(The first and the last row were written and read again. The second and the third are what chances
that adapt, bit by bit, in many contexts say about it: about the best that can be had from what is
known. The third was made before the last, which finds more of the borders again in the piece
above.)

The piece above is worth more than everything else together. Each level is cut from the same map
and simplified by itself, but simplifying leaves out corners and moves none: 91 to 97% of the
corners of a piece are there again in its quarters, at the same place but for what rounding does,
a step to each side at most. That says 48% (from the first level to the second) to 77% (from the
sixth to the last) of the corners of the land. What a rounded corner still needs is 3 bits, which
nothing predicts. A new corner is close to the straight way between two old ones, and needs how
far along and how far beside it.

**The neighbour that shares a border** has the same corners on it, but these are few, and that a
corner is on the border is half of what there is to say: 1% at most, for which neither of two
neighbours could be read without the other. Not done.

**Which coder?** The same symbols, about 1.2 for each corner, and 0.4 numbers of which each is as
likely as any other, on one core of an Apple M1 Pro, only read and not made into corners:

| | all, bytes | ns for each corner | machine code |
|---|---:|---:|---:|
| **canonical Huffman codes**, none longer than 9 bits | 2,269,077 | 5.2 to 6.1 | 0.8 KB, of which 0.5 make the tables |
| range coder, bit by bit, with chances that adapt | 2,202,877 | 29.5 to 32.5 | 0.4 KB |
| range asymmetric numeral systems, tables of 4096 | 2,225,344, and the tables | 8.0 to 9.7 | 1.3 KB, of which 0.8 make the tables |

3% fewer bytes are not worth six times the time. With one symbol for each corner there is little
left that a better coder could win: where one of four things is nearly as likely as the others,
a code of whole bits is nearly as good as any.

How long the longest code may be hardly matters: the land has 922 KB with 8 bits and 918 with
12. With 9 a table has 1 KB, and all fourteen fit into the first cache.

**A step from corner to corner** without the piece above (new islands, the six faces), bits for each
corner of the land if all were written so:

| | |
|---|---:|
| to the right and up, each by itself | 14.8 |
| how many bits both have, in one symbol | 14.6 |
| both, seen from the direction of the step before | 14.5 |
| how many bits both have, and their signs, in one symbol | 14.2 |
| **how long it is, and into which sixteenth it goes, seen from the step before** | 14.0 |
| the same in one symbol | 13.7 |

The last one has tables of 224 symbols, for a third of a bit in the few places that need it.

**Tables for each block, or one set for a layer?** The same within 0.5% with blocks of 64 KB: what
is won because each has the codes that suit it is lost because it has to bring them. So a block
brings its own.

## How large a block should be

A block is read, checked and unpacked as a whole. Large ones are fewer, and have more in them that
nobody asked for. 400 views of coasts from 20 to 12,700 km up, in every direction, in a picture of 1440
x 900, with all five layers, and nothing in memory yet: the blocks above those that are in view have to
be read as well.

| blocks of | all together | blocks | a view needs | one after the other | KB, on average | and 19 of 20 | corners to unpack | and 19 of 20 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 4 KB | 2,361,016 | 800 | 23.5 | 4.3 | 132 | 243 | 116,000 | 234,000 |
| 8 KB | 2,306,079 | 406 | 20.5 | 4.0 | 154 | 286 | 142,000 | 291,000 |
| 16 KB | 2,281,107 | 204 | 17.3 | 3.6 | 207 | 407 | 208,000 | 425,000 |
| 32 KB | 2,270,245 | 97 | 13.5 | 3.2 | 311 | 625 | 332,000 | 705,000 |
| 64 KB | 2,266,198 | 48 | 11.3 | 2.7 | 507 | 1,027 | 570,000 | 1,192,000 |
| 128 KB | 2,265,097 | 24 | 8.8 | 2.2 | 844 | 1,408 | 980,000 | 1,665,000 |
| one for each layer | 2,267,329 | 5 | 4.8 | 1 | 2,131 | 2,214 | 2,550,000 | 2,650,000 |
| **16 KB, and fits into a [slot](#what-is-in-view)** | 2,282,149 | 214 | 17.4 | 3.6 | 203 | 392 | 203,000 | 412,000 |

(There are 11,454 corners in the 10.9 tiles that such a view has. A corner takes as long to unpack in
blocks of any of these sizes, to 3%.) What a smaller block costs are the codes that it brings and its
own place, some 170 bytes. The step from 64 to 16 KB makes the file 0.7% larger, and a view 2.7 times
cheaper to unpack. The next one costs 1.1% and wins a factor of 1.5. So it is 16 KB, and less where the
GPU would need more than a slot for what is in it: that is 10 blocks more, and a view gets cheaper by
that as well. Both are numbers that whoever writes the file can choose, not a part of the format.

**What the piece above is worth** to the first pieces of a block: without it blocks of 16 KB took
3,007,524 bytes, a third more, and those of 64 KB 2,436,383. That was measured before a block could
look at the one above it.

**What a view costs** with blocks of 16 KB, to somebody who arrives from nowhere:

| picture | tiles | at most | blocks | 19 of 20 | KB | 19 of 20 | corners to unpack | 19 of 20 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 1440 x 900 | 10.9 | 38 | 17.4 | 34 | 203 | 392 | 203,000 | 412,000 |
| 2880 x 1800 | 24.3 | 79 | 21.8 | 48 | 251 | 543 | 258,000 | 599,000 |
| 3840 x 2400 | 34.0 | 116 | 23.5 | 58 | 269 | 654 | 280,000 | 727,000 |
| 5760 x 3600 | 53.2 | 128 | 25.3 | 70 | 288 | 800 | 304,000 | 909,000 |

(There are never more than 128 tiles in a picture: `docs/parts/land.md`.) On the machine where this was
measured that is 3 to 5 ms on average. Now all five files are read at the start, with 2,649,507
corners, in 24 ms.

**On a small phone.** Nothing of this was measured on one. Phones that have nothing but Cortex-A53 or
A55 cores reach 131 to 178 points on one core in
[Geekbench 5.5](https://www.notebookcheck.net/Smartphone-Processors-Benchmarks.149513.0.html), an M1
[1,687](https://www.macrumors.com/2020/11/11/m1-macbook-air-first-benchmark/): 9.5 to 13 times as
many. A corner takes 15 ns here. If the points hold for this code, that is 140 to 195 ns there, 5 to
7 ms for the block that takes longest, and 45 to 60 ms for a view with up to 128 tiles, or in 19 of 20
cases less than 180, once, when somebody arrives from nowhere. That is up to eleven frames. So blocks
have to be unpacked beside the frames, on a thread of their own, while a coarser one is shown.

## What a detailed map costs

Measured with the one that is at hand, OpenStreetMap's Monaco (708,902 bytes with all names and other
tags): 6,307 ways with 50,868 corners, as three layers of lines. 3,692 are roads, each seen from where
its kind is usual on the maps of the web. 1,650 are houses and 965 something else, which are on the
last six of 16 levels.

| levels | the last step | corners in tiles | bytes, a block for each layer | blocks of 32 KB | **16 KB** | 8 KB | 4 KB |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 13 | 76 cm | 60,873 | 63,715 | 63,715 | 63,604 | 64,493 | 65,190 |
| 14 | 38 cm | 94,544 | 86,716 | 86,678 | 87,188 | 88,238 | 89,583 |
| 15 | 19 cm | 133,977 | 113,049 | 112,829 | 113,777 | 115,147 | 117,163 |
| 16 | 10 cm | 180,041 | 146,163 | 146,626 | 146,903 | 147,943 | 151,768 |

As the present files are written, 16 levels would take 573,464 bytes. In blocks of 16 KB a corner of a
tile takes 7.6 bits if it is of a road, 5.3 of a house and 6.9 of the others, which is like the coarse
layers. A corner of a way is in several levels, and takes 1.7 bytes in all of 14, or 2.9 in all of 16.

**What it takes in memory** with 14 levels, in blocks of 16 KB, if all is there: the corners of all
tiles 378,176 bytes, and 187,684 more for what is kept for the blocks below. That is much for eleven
blocks, because a single tile has half of the city in it (43,808 bytes).

**The planet** has [11,083,243,435 nodes](https://planet.openstreetmap.org/statistics/data_stats.html)
(24 December 2026), Monaco's file 41,911, on some two square kilometres. That is 270 times as dense as
the planet's land is on average. What a node costs where there is less can be tried with the same map:
its ways spread over more land, as they are, or made larger, so that their corners lie farther apart.
Bytes for each node, in blocks of 16 KB:

| | as dense | 14 levels | 15 levels | 16 levels |
|---|---:|---:|---:|---:|
| as it is | 1 | 2.08 | 2.71 | 3.51 |
| the same things on 4 times as much land | 1 / 4 | 2.25 | 2.92 | 3.73 |
| on 16 times as much | 1 / 16 | 2.38 | 3.08 | 3.92 |
| on 64 times as much | 1 / 64 | 2.47 | 3.19 | 4.10 |
| twice as large | 1 / 4 | 2.60 | 3.39 | 4.43 |
| twice as large, on 16 times as much | 1 / 64 | 2.90 | 3.74 | 4.88 |
| four times as large, on 16 times as much | 1 / 256 | 3.52 | 4.62 | 6.26 |

A house is not larger where there are fewer. But the corners of a road are farther apart, and one that
is farther from the next stays on more levels. So all shapes of the planet would take **23 to 39 GB
with 14 levels, 30 to 51 with 15, and 39 to 69 with 16**: the first if everything were like Monaco, the
second if every node were as lonely as on the average of all land. Most nodes are where many are, which
speaks for the lower half.

What one small city does not say:

- what the tags take: names, heights, kinds. None of it was tried.
- how dense a map is where its nodes are, and what they are there: forests, coasts, tracks, fields.
- what areas cost that are areas: houses were taken for lines here, and the 354 relations left out.
  Lines inside of a block of houses that touch would go away, tiles covered as a whole would come.

## Where in the file

Whoever looks at a place needs blocks of all layers there. If these are next to each other they are
one long read instead of many short ones. For an Earth that is everywhere as dense as it is
detailed at all (15 levels, three in a block, five layers), and 600 views from 640 m to 6400 km
up, which need 19.1 blocks for 17.3 tiles:

| | reads for each view | if gaps of up to 16 blocks are read as well |
|---|---:|---:|
| **level by level, along Hilbert's curve, the layers of a tile side by side** | 2.2 | 1.9 |
| the same along a Z | 2.7 | 1.9 |
| each block followed by all that is below it, along Hilbert's curve | 3.5 | 3.4 |
| the same along a Z | 3.6 | 3.4 |
| one layer after the other, level by level, along Hilbert's curve | 11.1 | 7.5 |
| one layer after the other, each block followed by all that is below it | 17.4 | 16.5 |

That, too, is up to whoever writes the file: a reader goes where the places say.

## What is in view

What to read first, how much at a time, how much room there has to be and what goes for what was tried
out in flights: jumps to another coast every second, from far above down to one place, low along the
ground, from place to place, and turning round. 40 of each kind, of 12 seconds, with 60 pictures a
second. All ways fly the same ones, so that behind each number stands by how much it differs from the
way that was taken, and how much of that may be chance: the standard error, from flight to flight.
Whoever wants to look again runs

```
cargo run --release -p xtask -- world earth.world
cargo run --release -p atlas_store --example what_first -- earth.world
cargo run --release -p atlas_store --example what_first
```

The first judges with the five layers, the second with a city that it makes up: 16 by 16 km with 400
streets and 400,000 houses, in 16 levels. The numbers are the same on every machine, because how long a
block takes to come is reckoned: on a PC 0.1 ms, 1 GB a second, and 15 ns for each corner; on a small
phone 2 ms, 30 MB a second and 170 ns; over a net 40 ms and 2 MB a second. The reckoning knows ways that
a store does not have. So that it does what a store does is looked at as well: one flies along on every
flight, and has to come out the same to the last digit.

What is judged is how much of the picture is **not sharp**: drawn from something coarser than there is,
on average over all pictures after the first second. The picture has 1440 x 900 pixels if nothing else
is said.

**What a picture needs** at once, for all of it to be sharp, each time for half of the pictures, for 19
of 20, and the most:

| | tiles of each layer | blocks | corners in these | parts of 4 KB for those below them | a store for the most |
|---|---:|---:|---:|---:|---:|
| the five layers, 1440 x 900 | 45 / 67 / 83 | 28 / 53 / 77 | 340,409 / 649,739 / 990,343 | 136 / 237 / 324 | 2.17 MB |
| 2880 x 1800 | 78 / 130 / 172 | 25 / 75 / 106 | 297,716 / 935,099 / 1,376,911 | 114 / 295 / 376 | 2.50 MB |
| 3840 x 2400 | 96 / 180 / 226 | 23 / 85 / 117 | 274,645 / 1,064,301 / 1,523,001 | 109 / 314 / 398 | 2.63 MB |
| the city, 1440 x 900 | 66 / 170 / 189 | 19 / 37 / 48 | 298,362 / 661,125 / 836,168 | 222 / 541 / 766 | 4.33 MB |
| 2880 x 1800 | 92 / 363 / 386 | 30 / 68 / 84 | 459,093 / 1,229,652 / 1,540,738 | 321 / 986 / 1496 | 7.50 MB |
| 3840 x 2400 | 136 / 524 / 550 | 37 / 90 / 106 | 565,543 / 1,643,054 / 2,187,535 | 361 / 1339 / 2147 | 10.28 MB |

(The judge takes a ball around each tile to see if it is in the picture. So it wants more tiles than the
engine, which would have 10.9 on average and 38 at most at 1440 x 900: the table under "What a view
costs".)

**What to read first.** A block matters as much as all tiles that are wanted from it or from one below
it: so much of the picture is not sharp without it. So none matters more than the one above it, and what
is needed to read others comes before these by itself. In percent of the picture, for the five layers:

| | jumps, PC | jumps, phone | jumps, net | the others, PC | the others, phone | the others, net |
|---|---:|---:|---:|---:|---:|---:|
| **how much of the picture needs it** | 1.217 | 1.217 | 4.167 | 0.032 | 0.032 | 0.125 |
| the same, twice as much for each level that is missing | 1.221 (+0.3 ± 0.1%) | 1.221 (+0.3 ± 0.1%) | 4.178 (+0.3 ± 0.1%) | 0.032 (-0.0 ± 0.0%) | 0.032 (-0.0 ± 0.0%) | 0.125 (-0.0 ± 0.0%) |
| how many levels are missing, whatever part of the picture it is | 1.325 (+8.8 ± 1.0%) | 1.325 (+8.8 ± 1.0%) | 4.536 (+8.9 ± 0.9%) | 0.035 (+8.8 ± 2.5%) | 0.035 (+8.8 ± 2.5%) | 0.144 (+15.3 ± 3.4%) |
| how much of the picture needs it, for each byte | 1.219 (+0.2 ± 0.1%) | 1.219 (+0.2 ± 0.1%) | 4.129 (-0.9 ± 0.2%) | 0.033 (+0.6 ± 0.2%) | 0.033 (+0.6 ± 0.2%) | 0.123 (-1.3 ± 0.2%) |
| the coarsest | 1.462 (+20.2 ± 1.5%) | 1.462 (+20.2 ± 1.5%) | 5.028 (+20.7 ± 1.3%) | 0.033 (+0.7 ± 0.4%) | 0.033 (+0.7 ± 0.4%) | 0.126 (+1.1 ± 0.4%) |
| the first in the file | 1.604 (+31.8 ± 1.9%) | 1.604 (+31.8 ± 1.9%) | 5.510 (+32.2 ± 1.7%) | 0.035 (+8.8 ± 2.5%) | 0.035 (+8.8 ± 2.5%) | 0.144 (+15.3 ± 3.4%) |

And in the city:

| | jumps, PC | jumps, phone | jumps, net | the others, PC | the others, phone | the others, net |
|---|---:|---:|---:|---:|---:|---:|
| **how much of the picture needs it** | 2.004 | 2.215 | 7.898 | 0.186 | 0.214 | 0.797 |
| the same, twice as much for each level that is missing | 2.030 (+1.3 ± 0.2%) | 2.245 (+1.4 ± 0.2%) | 8.015 (+1.5 ± 0.2%) | 0.186 (+0.0 ± 0.0%) | 0.214 (-0.0 ± 0.0%) | 0.797 (-0.0 ± 0.0%) |
| how many levels are missing, whatever part of the picture it is | 2.558 (+27.6 ± 1.8%) | 2.906 (+31.2 ± 1.8%) | 10.118 (+28.1 ± 1.7%) | 0.214 (+15.3 ± 1.8%) | 0.249 (+16.3 ± 1.9%) | 0.971 (+21.7 ± 2.5%) |
| how much of the picture needs it, for each byte | 2.053 (+2.4 ± 0.3%) | 2.188 (-1.2 ± 0.3%) | 7.564 (-4.2 ± 0.3%) | 0.198 (+6.3 ± 0.7%) | 0.213 (-0.7 ± 0.2%) | 0.785 (-1.6 ± 0.2%) |
| the coarsest | 2.581 (+28.8 ± 2.1%) | 2.926 (+32.1 ± 2.6%) | 10.176 (+28.8 ± 2.4%) | 0.186 (+0.0 ± 0.0%) | 0.214 (+0.0 ± 0.0%) | 0.799 (+0.2 ± 0.1%) |
| the first in the file | 2.978 (+48.6 ± 3.0%) | 3.422 (+54.5 ± 3.5%) | 11.739 (+48.6 ± 3.2%) | 0.214 (+15.3 ± 1.8%) | 0.249 (+16.4 ± 1.9%) | 0.971 (+21.7 ± 2.5%) |

So it is the simplest one. To count the levels that are missing as well makes no difference, or a small
one for the worse. To look at the bytes, too, is better where these take long, by 1 to 4%, and worse
where they do not, by 2 to 6% in the city. To begin with what is coarsest costs those who jump a fifth,
or in a city more. (On a PC and on a phone it often takes as long: either has read four blocks before
the next picture begins.)

**How many at a time.** An order is not free when its block has come: what was made of it waits in its
place until the next picture copies it to where the GPU draws from. So there are never more blocks for
each picture than orders, however often one asks. The five layers:

| orders | jumps, PC, asked once | jumps, phone, asked once | jumps, net, asked once | jumps, PC, whenever one has come | jumps, phone, whenever one has come | jumps, net, whenever one has come |
|---|---:|---:|---:|---:|---:|---:|
| 1 | 3.134 (+157.5 ± 7.7%) | 3.134 (+157.5 ± 7.7%) | 10.249 (+146.0 ± 6.4%) | 3.134 (+162.3 ± 8.0%) | 3.134 (+162.3 ± 8.0%) | 10.249 (+146.9 ± 6.5%) |
| 2 | 1.781 (+46.4 ± 2.4%) | 1.781 (+46.4 ± 2.4%) | 5.623 (+34.9 ± 1.8%) | 1.781 (+49.1 ± 2.6%) | 1.781 (+49.1 ± 2.6%) | 5.623 (+35.4 ± 1.9%) |
| 3 | 1.389 (+14.1 ± 0.7%) | 1.389 (+14.1 ± 0.7%) | 4.607 (+10.6 ± 0.6%) | 1.375 (+15.1 ± 0.8%) | 1.375 (+15.1 ± 0.8%) | 4.601 (+10.8 ± 0.6%) |
| **4** | 1.217 | 1.217 | 4.167 | 1.195 | 1.195 | 4.152 |
| 6 | 1.130 (-7.2 ± 0.5%) | 1.140 (-6.3 ± 0.4%) | 4.006 (-3.9 ± 0.3%) | 1.036 (-13.3 ± 0.9%) | 1.079 (-9.7 ± 0.7%) | 3.928 (-5.4 ± 0.4%) |
| 8 | 1.114 (-8.4 ± 0.5%) | 1.143 (-6.1 ± 0.4%) | 3.977 (-4.6 ± 0.4%) | 0.937 (-21.6 ± 1.4%) | 1.075 (-10.0 ± 0.7%) | 3.879 (-6.6 ± 0.5%) |
| 12 | 1.108 (-8.9 ± 0.6%) | 1.191 (-2.2 ± 0.6%) | 4.018 (-3.6 ± 0.3%) | 0.801 (-33.0 ± 1.9%) | 1.133 (-5.2 ± 0.9%) | 3.896 (-6.2 ± 0.5%) |
| 16 | 1.108 (-9.0 ± 0.6%) | 1.195 (-1.8 ± 0.7%) | 4.027 (-3.4 ± 0.3%) | 0.726 (-39.3 ± 2.0%) | 1.140 (-4.6 ± 0.9%) | 3.908 (-5.9 ± 0.5%) |

Four are enough, then: with six or eight 4 to 8% less is not sharp, and each more takes 130 KB of the
store and 128 KB for the words that wait. To ask again whenever a block has come, and not only once for
each picture, wins 2% at most with four orders. It would win more only if the words had not to wait:
with 16 orders on a PC, which is nearly the same, a third.

**How much room.** The five layers on a PC, where a block is there soonest:

| blocks | jumps | the others | read by jumps (and again) | by the others | 2880 x 1800: jumps | the others | read by jumps (and again) | by the others |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 16 | 14.655 | 18.086 | 119.7 (43.4) | 26.3 (1.4) | 12.444 | 17.442 | 117.5 (41.7) | 24.7 (0.9) |
| 24 | 4.610 | 6.352 | 168.5 (64.7) | 42.2 (4.5) | 3.564 | 6.982 | 157.7 (55.2) | 37.7 (2.3) |
| 32 | 2.891 | 2.328 | 194.2 (73.5) | 52.5 (6.3) | 2.531 | 3.526 | 170.7 (55.1) | 47.8 (3.1) |
| 48 | 2.078 | 0.261 | 190.6 (61.0) | 59.5 (4.9) | 2.034 | 0.994 | 160.1 (39.6) | 61.0 (4.2) |
| 64 | 1.688 | 0.043 | 168.1 (38.4) | 57.5 (0.8) | 1.700 | 0.214 | 142.1 (21.6) | 67.1 (4.2) |
| 96 | 1.307 | 0.032 | 138.3 (8.7) | 56.9 (0.0) | 1.422 | 0.014 | 124.0 (3.5) | 65.9 (0.1) |
| 128 | 1.224 | 0.032 | 130.2 (0.6) | 56.9 (0.0) | 1.373 | 0.013 | 120.7 (0.2) | 65.8 (0.0) |
| all | 1.217 | 0.032 | 129.7 (0.0) | 56.9 (0.0) | 1.368 | 0.013 | 120.5 (0.0) | 65.8 (0.0) |

So with room for 64 blocks in a picture of 1440 x 900, or for 96 in one of 2880 x 1800, whoever flies
sees nearly as much as if everything were there. More than that is for those who jump back to where they
have been.

**What to give up.** First what nobody wants any more, beginning with what has not been wanted for
longest. If that is not enough, what is wanted but matters less than half as much as what comes for it.
The five layers with 24 blocks, which is less than half of the pictures need:

| what is wanted goes for what matters | jumps, PC | jumps, phone | jumps, net | the others, PC | the others, phone | the others, net | blocks read by the others, PC (and again) |
|---|---:|---:|---:|---:|---:|---:|---:|
| never | 7.570 (+64.2 ± 11.1%) | 7.570 (+64.2 ± 11.1%) | 13.830 (+27.1 ± 4.5%) | 11.424 (+79.8 ± 8.5%) | 11.424 (+79.8 ± 8.5%) | 11.680 (+80.8 ± 8.6%) | 37.7 (2.0) |
| 8 times as much | 4.940 (+7.1 ± 2.7%) | 4.940 (+7.1 ± 2.7%) | 11.169 (+2.7 ± 0.9%) | 7.865 (+23.8 ± 2.2%) | 7.865 (+23.8 ± 2.2%) | 7.978 (+23.5 ± 2.1%) | 38.9 (2.6) |
| 4 times as much | 4.728 (+2.6 ± 1.3%) | 4.728 (+2.6 ± 1.3%) | 10.998 (+1.1 ± 0.5%) | 7.005 (+10.3 ± 1.0%) | 7.005 (+10.3 ± 1.0%) | 7.121 (+10.2 ± 1.0%) | 40.0 (3.1) |
| **twice as much** | 4.610 | 4.610 | 10.879 | 6.352 | 6.352 | 6.461 | 42.2 (4.5) |
| more | 4.577 (-0.7 ± 0.2%) | 4.577 (-0.7 ± 0.2%) | 10.887 (+0.1 ± 0.2%) | 5.964 (-6.1 ± 0.9%) | 5.964 (-6.1 ± 0.9%) | 6.089 (-5.8 ± 0.9%) | 55.4 (15.9) |

So what is wanted has to go, too. If it went for everything that matters more, 6% less would not be
sharp for those who fly, but three to four times as many blocks would be read again: what has just gone
for something else is wanted again soon after. With twice as much two blocks never go for each other.

A block that has others below it stays for as long as these do. If what matters most has no room,
because it would take too much from what matters nearly as much, the next one is looked at. So **nothing
that somebody wants is given up, and nothing read twice while it is wanted, as long as there is room for
all that is wanted** (asserted). With less, what matters most has the room, and whoever stands still is
left in peace after a while (asserted as well).

**Which tiles to want.** All that a view asks for, down to the size that it asks for. But where `want`
or `find` says of every layer that nothing is finer the quarters need not be looked at, if the tile is wanted for
as much of the picture as they would be together. It saves an engine every tenth tile over the five layers, and
over the city more than a third.

**A block has to matter as much when it is there as while it is missing.** Else two of them can go for each other:
one comes, matters less now that it is known what is in it, goes for the other, matters more again, and comes back,
for ever, and with nobody moving. That happened twice here, and each time a review found it. First a block mattered
twice as much for each level that was missing. Then an engine wanted only the tiles that it draws. But while a block is
missing everything below it is wanted, because nobody knows that most of it is empty. So a tile with nothing in it is wanted
like any other, and a large one for as many pixels as its quarters would have in the picture (`atlas_land/src/choice.rs`).
In 150 views from 1 to 30,000 km up, each of them once with all blocks and then without one after the other, 329 of
1,020 blocks mattered more than twice as much while they were missing. Now all of them matter the same, to the pixel.

And should somebody get that wrong once more: a picture may say that it shows the same view as the last one
(`Store::again`, and not `begin`). For as long as that goes on nothing comes back that came for this view and had to go. So
each block comes once at most, and whoever stands still comes to rest in however little room, whatever they say that matters
(asserted, with tiles that matter up to 22 times as much while something of them is missing).

**On the GPU.** The engine draws land that is there as a whole (`atlas_land::Land`), or out of such a file
(`atlas_land::blocks::Blocks`). Both are the same code. A list says what each piece has, and there is one
for every layer that is there as a whole, or one for every slot (`atlas_land/src/pieces.rs`). Which tiles
are drawn, what of them, and what the shaders get to know is asked of these lists
(`atlas_land/src/choice.rs`). Only where the quarters of a tile are has another answer: for blocks the store
gives it. `atlas` has the land as a whole, and in blocks with `--world`.

- *One buffer*, made with the land and gone with it. It begins with the corners of tiles that are covered
  as a whole. Behind them are as many slots of the same size as there may be blocks. The number of a slot
  says where the words of its block are, and nothing ever has to be moved.
- *A slot has 128 KB.* What the words of a tile take is counted by `atlas_land::size`, and the writer
  ends a block before it has more. That costs next to nothing:

  | slot | the five layers, bytes | blocks | what the largest needs | the city, bytes | what its largest needs |
  |---|---:|---:|---:|---:|---:|
  | however large | 2,281,107 | 204 | 167,424 | 5,973,545 | 133,868 |
  | 160 KB | 2,281,218 | 205 | 159,264 | 5,973,545 | 133,868 |
  | 144 KB | 2,281,417 | 207 | 146,424 | 5,973,545 | 133,868 |
  | **128 KB** | 2,282,149 | 214 | 130,644 | 5,980,727 | 127,792 |
  | 112 KB | 2,283,799 | 226 | 112,676 | there is none | |

  Slots of less than 104 KB cannot be had: so much do the six faces of the land take, which are always
  in one block. 64 slots of 128 KB are 8.4 MB, and 96 are 12.6, in place of the 15.6 MB that all of it
  takes now. That is not much less, but it stays so when there are roads and houses. The four quarters
  of a tile are always in one block, too. If a map is so dense that they need more there is no file, but
  an error with the name of the tile: with the houses of that city in tiles of 2.4 km as well, where
  nobody could tell them apart, four tiles would take 501 KB. Whoever makes such a layer has to leave
  some out there.
- *In every picture* first the corners that have come are copied (`Blocks::put` with
  `Engine::put_corners`). Then `build_frame_of_blocks` chooses the tiles, adds what is there of them, and
  wants what is missing. Then `Blocks::to_read` says what to read, four at a time at most.
- *Who reads makes the corners*: a `Job` has room for the bytes of a block, for its words, and for a list
  of what each of its pieces has, with a box around it. It needs nothing of what draws, so it can go to
  another thread and come back. What takes more than a slot is refused there, whoever made the file, and
  so is an outline or a line that nobody could see any closer.
- *The processor copies them* to where the GPU reads, before the picture is recorded, as the whole buffer
  is filled when it is made: four blocks at most, because there are four orders. That takes no call that
  the engine did not have, but it waits for the last picture but one, as the next one would. Behind the
  words goes one that ends the last line, whatever was there before.
- *A slot that is still drawn from* has to wait. Two pictures are on their way at a time, and when one
  begins the last but one is done. So corners for a slot from which the last one drew stay with their order
  until the next. The engine notes for each slot which picture drew from it, and how many words are in it:
  it refuses to overwrite what is in use, and a tile that names words that nobody put there. It does not
  have to trust whoever calls it.
- *Which tiles* says the view alone, whatever is there: those of today's picture if all of it were. Each is
  wanted for every layer that is on, with the part of the picture that it takes, also if there is nothing in it.
- *The coarsest is always there*: of every layer that is on the six faces, and of areas their quarters, whatever
  is in view. They matter more than anything else. So they are read first, 21 blocks of the five layers, and stay.
  Wherever somebody looks next there is something of everything, and never a hole. It takes the quarters because
  a face cannot be drawn as a whole while the place opposite the viewer is in it, or less than 7.2 degrees beside
  it: its outlines would go round the whole picture.
- *Where something finer of a layer is missing* the finest tile above it is drawn that is there, once for
  all that are missing below it. The four quarters of a tile are always in one block, so what is drawn of a
  layer covers everything once. Each layer goes by itself.
- *Beside a tile that is coarser than it should be* the borders have to fit. They do if the two are not
  more than two levels apart, or three or four beside the coarsest ones. That is so if each tile is as
  fine as it should be, but not while blocks are missing. Then what touches the coarse one is drawn coarser
  as well, until it is so everywhere.
- *Closer to the viewer than a square of the coarser tile* the two have to be of one level. The finer one puts its
  corners on the line between two corners of the coarser one ([land.md](land.md#nothing-is-open)). Where that side goes
  past the viewer one of the two is far ahead and the other far behind. In the picture they are next to each other
  then, and where the line through them goes depends on how they are rounded. In a flight 14 m over the ground they
  were 0.56 pixels apart, 33 km ahead and 20 km behind: the line was off by 0.2 to 0.4 pixels, and sea showed there in the
  middle of land. Three metres over the ground both can be rounded to one point, and the line goes anywhere: in one
  picture 1,154 of 43,200 pixels were open (by a model of the shader on the CPU). A square away or more it is off
  by 0.08 pixels at most, in a picture of 80 degrees from corner to corner, and the finer tile goes an eighth of a
  pixel beyond it. Where nothing is missing no coarser tile is as close as that.
- *What covers what*: under ice as large as its tile no land is drawn, nor under such a lake. While any
  layer is drawn coarser than it should be nothing is left out for that: the coarser ice may end earlier.
- *When a block has come* there has to be another picture, even if nobody moves. And when any job comes
  back, read or not, `to_read` has to be asked again: its place is free, and something else may be missing. As
  long as `counts` says that something is on its way, waiting or refused, there is something to wait for.
- *Land that is new to the engine* (`set_land`) begins with empty slots. So whoever sets it begins with new
  `Blocks`: pictures of the old ones are refused, and their jobs change nothing in the new ones.
- *What will soon be in view* can be wanted with a small weight: it is read after all that is in the
  picture. With a weight of 0 a tile is not read, but what is there of it stays for as long as there is
  room. Nobody does that yet.

What it takes, for the five layers, however large the file is that they are in:

| | room for 64 blocks | for 96 |
|---|---:|---:|
| memory: what is there and what is in it, four orders, and room for their corners | 6,761,432 bytes | 9,518,040 |
| memory of the GPU | 8,388,608 | 12,582,912 |

A thread that unpacks them needs 453,316 bytes more. All five layers as a whole take 800,560 bytes and
15,622,760 of the GPU's. So this saves next to nothing with the Earth of today. But it stays as it is when there
are roads and houses.

To choose the tiles takes longer than with [land that is there as a whole](land.md#measured), because each layer
has to be asked what is there of it. With everything there, half of 3,000 times for each (one core of an Apple M1 Pro,
measured on 2026-12-24 at 989647c7, before the roads came):

| | tiles of land | as a whole | in blocks |
|---|---:|---:|---:|
| the globe, 1440 x 900 | 5 | 3.0 µs | 4.0 µs |
| Europe from 2000 km | 23 | 13.8 µs | 16.1 µs |
| Norway from 400 km | 21 | 12.9 µs | 16.4 µs |
| Norway from 50 km, along the ground | 21 | 13.3 µs | 17.0 µs |
| Norway from 400 km, 2880 x 1800 | 46 | 24.7 µs | 32.6 µs |
| the same, with two pixels where others have one | 46 | 27.1 µs | 37.7 µs |

It takes no longer while something is missing: 28 µs for half of the pictures of the last kind on the way to 150
places, and 83 at most, and with 10, 30 or 60 of 100 blocks that cannot be read 28 to 32, and 76 to 88.

What came after that commit takes 4% longer for land as a whole, and 10% in blocks. (On average over 3,000 and 2,304
pictures, three runs of each in turns with the code of then, on a machine that had other work.)

## In the program

`atlas --world FILE` shows the land and what is on it out of one file, in place of the five
(`crates/atlas_app/src/world.rs`). A thread opens the file and looks at its first 4 KB.

- *The thread* reads and unpacks one block after the other, and makes corners of it. It has the file and a
  `Room`. What goes there and what comes back are two short lists behind one lock, which nobody holds while
  they read, unpack or draw. It asks for a whole block at a time, and is not told whether the bytes are in a
  file or, as on a phone (below), in memory.
- *The first picture waits* for all that is in it, as it does for the five files. So does every picture of a
  script: the same script gives the same pictures, however long the disk takes. (And so do those with which a
  phone [measures itself](android.md#the-first-run-on-a-phone): a coarser one would cost less.) It waits for all
  that has been ordered before it orders more. So it is not up to the disk which blocks are there in the end where
  there is no room for all that is in view (asserted).
- *Whoever flies waits for nothing*, and sees something coarser until a block has come. While one is on its way
  the window looks every 2 ms whether it is there, and less often if that takes long: after an eighth of the time that it
  has taken, down to four times a second. When it is there is another picture, even if nobody moves, and
  when nothing is on its way any more it sleeps as it did. A window that nobody can see looks at nothing. After a flight
  the best picture comes when nothing has come for [0.3 s](window.md#when-a-frame-is-drawn), and it stays: what comes
  later is drawn as well as that.
- *Nobody waits for a disk that does not answer*, or for no longer than a second: that is how long the first picture
  in a window waits, and whoever switches the ground on with a key. What has not come by then is shown when it comes.
  Only at the start of the program and for the pictures of a script there is no such end.
- *What cannot be read* is said once, and tried again: after a quarter of a second, then after twice as long each
  time, up to 4 s. So long that place stays coarse. But whoever starts the program with this very file gets an error
  if something of the first picture cannot be had, and no picture that is not what the file says.
- *Room* is there for 96 blocks, which is what a picture of 2880 x 1800 needs to read nothing again that it has
  just had, and four orders. That is 8,468,440 bytes of memory and 12,582,912 of the GPU's.
- *The start* is 100 to 120 ms shorter than with the five files, since little is read and few corners are made.
  A picture of 640 x 360, from the start of the program to its end, with the most memory that it had (half of five
  runs each, SwiftShader on an Apple M1 Pro, measured on 2026-12-24 at 989647c7, before the roads came):

  | | five files | one | no land at all |
  |---|---:|---:|---:|
  | the globe | 590 ms, 127 MB | 470 ms, 95 MB | 150 ms, 37 MB |
  | Europe from 3000 km | 670 ms, 128 MB | 560 ms, 98 MB | 220 ms, 44 MB |
  | Norway from 300 km | 640 ms, 123 MB | 540 ms, 93 MB | 220 ms, 40 MB |

  (Most of what is left is the driver's, which compiles programs for land and lines.)
- *Roads* are in no such file yet. Those of [a file of their own](roads.md) are drawn with the land that is in memory as a
  whole: `--roads` beside `--world` is refused, and whoever presses the key of something that is not in the file is told so.
- *On a phone* a name without a folder is that of a file in the program's package
  ([android](android.md#files)). The system hands such a file out from its beginning to its end, and only to the
  program's own thread. So all of it is in memory there: 2.3 MB for the Earth. A file of 64 MB or more is refused,
  and that is said. (`AAsset_openFileDescriptor64` would say where in the package it is, which would do for reading
  block by block.) A file that is on the phone by itself is read as it is here. And if the GPU is late for corners,
  that is no more than when it is late for a picture: the next one goes on from there.

## How it is judged

The reader is held against files that its tests write themselves, after the description, by a writer
that lets chance decide wherever that leaves a choice: [gate.md](gate.md#how-it-is-judged).

`atlas_store` flies over the Earth that ships, in blocks of 16 and of 3 KB, on 25 flights of 200
pictures each, with a reckoning beside it that is written in another way: it knows the tiles of all
blocks, and goes through all of them for every question. For each tile of each picture both have to find
the same, order the same block next, give up the same one for it, and count the same. Orders take up to
8 pictures to come back, some of them unread or with a bit wrong, and some when their slot has another
block; and they are given back up to 4 pictures after that. With room for everything nothing is read
twice, and whoever stands still has all. With half of what a flight would take, of blocks, of words or
of both, there is never more than there may be, never a hole where there was something, and whoever
stands still is left in peace. No picture takes memory.

The same goes for 200 small worlds, made by chance, of up to 16 levels, with room for a single block or
for more, with tiles that matter nothing or as much as a number can say, with orders that never come
back, and in every third of them with calls in any order, for tiles and layers that do not exist. Then a
thread reads a real file while somebody flies. Its disk fails now and then and a block is damaged, and
it goes on until everything that can be had is there.

What is drawn of blocks is held against what is drawn of land that is there as a whole: 400 views from
anywhere, in four sizes and up to three pixels where an ordinary screen has one. Once all has come that
a view asks for, both frames have the same tiles, and every tile the same corners, to the last bit.
While something is missing no place is drawn twice in a layer, what is drawn is what the file has in
that tile, the sides of neighbours have the same corners, and at 50,160 places on lakes, ice and land
one sees what the finest says that is there. In a made-up world that has something close to every side
of every tile it is known what has to be drawn, whatever is missing: 182 pictures have just those tiles,
and no coarser ones. Whoever stands still never sees a place get coarser. What is read first, after the
coarsest of everything, is what most of the picture waits for: 90% of what it could be, as a grid of
2,560 places in it says.

Then somebody flies 12 times, with room for 3 to 40 blocks beside the coarsest ones, which is less than
539 of the 1,200 pictures ask for. Blocks come late, or not at all because every third is bad for a
while, and the GPU is still busy with some of the slots. At 37,827 places of these pictures that are
land, lake or ice in every tile that has them nothing is open. Nothing is drawn twice or wrong, the
coarsest blocks are read once and stay, nothing is copied to where the last picture has something from,
and neither a picture nor a block that has been there before takes memory. And whoever waits for all
that has been ordered sees the same in every picture, in whatever order the blocks come, with too little
room and with blocks that never come.

On the GPU both make the same picture, to the last pixel, for the same work, whatever was in the slots
before. Of a world of nothing but land, of which something is always missing, no pixel is open. On a
surface, where pictures are in flight, the engine refuses corners for a slot that one of them reads.

The program has to show the same out of one file as out of the five, to the last byte: seven pictures, and a flight
with parts that go and come back and a window that changes its size. A file that ends too early or late, or is damaged
where the first picture needs it, is refused by name. If it goes bad while somebody flies the program says so once and goes
on, shows the same coarse pictures every time, and the sharp ones when the file is good again. And a window over which
nobody moves comes to rest with nothing left to be read. On [the stand-in for a phone](android.md#the-stand-in) the
file comes out of the package. People see the same there, and the first picture with land has all of it, also if the GPU
was late for its corners three times.

The writer is asked for slots of many sizes, and no block may need more than one, nor be cut off if it
would have fitted into the one above it. And `xtask world` counts for each block of the file that it has
made, after reading it, that it fits: a file for which that is not so is not written.

## Known flaws

- The Earth that comes with the program is still in five files, and there are no roads in one.
- Out of the package of a phone a file is in memory as a whole. What reads it was never tried on a phone.
- **What comes late is shown late, and at once.** An outline moves by 1.4 pixels then where one level was
  missing, twice as much as it does anyway from level to level, and a river that begins to be seen is there
  all at once. Nobody asks for what will soon be in view. From a disk that would win next to nothing: it was
  reckoned for 12 flights of 20 seconds, 60 pictures a second of 2880 x 1800 pixels and the 0.76 ms that the
  thread took for a block beside much other work. Something is too coarse in 0.5% of the pictures, for one or two
  of them each time and for nine at most, and in none if it is asked for a quarter of a second ahead. If a block
  takes 50 ms, as over a net, that is 2.6% of them and 0.8.
- Two levels of a layer that are both there are never drawn over each other, or blended.
- **At the horizon there can be sea where a coarser tile stands for finer ones.** It ends behind the horizon in straight
  lines as long as its own squares, and the tiles beyond were left out because the squares of the finer ones are small. By a
  model of the shader on the CPU that was so in 6 of 697 pictures of 240 x 180 pixels with something missing, in the first
  one or two rows that show ground: in 251 pixels together, 107 at most in one picture. Never where nothing is missing.
- **Where a picture would need more than 128 tiles** those with dashes could be others than they are with the land as a
  whole. Whether there are dashes in the quarters of a tile is not known here if these are in another block, so more tiles
  are looked at. (Another difference was seen there, in every layer. A tile that stays too large may have no quarter that is in
  the picture. It counted for nothing then, was never read, and a much coarser one was drawn for it and for all others in that.
  At 7680 x 4320 that was so in 3 of 250 views, though beside the picture, and in a view that was looked for 2.4% of the picture
  were up to three levels too coarse. Now it is read. With room for
  all blocks none of 1,250 views from 2880 x 1800 to 7680 x 4320 differs.)
- **96 blocks are too few for a display with 5K or more**, and the program does not say so. Then some of the picture stays
  coarser than it is with the five files, however long somebody stands still. Of 400 views each over land, straight down
  or not, from 100 to 20,000 km up, 45 degrees high:

  | | views without room for all | tiles missing in the worst | levels too coarse, at most | blocks wanted, at most |
  |---|---:|---:|---:|---:|
  | 2880 x 1800 | 0 | 0 | 0 | |
  | 3840 x 2160 | 1 | 3 | 1 | 99 |
  | 5120 x 2880 | 8 | 17 | 2 | 107 |
  | 6016 x 3384 | 10 | 71 | 3 | 118 |
  | 7680 x 4320 | 19 | 70 | 3 | 118 |

- **The program refuses a file that is longer than its head says**, though that is what one is while somebody adds to it,
  and for good if that breaks off before the head is written. It cannot tell such a file from one that is damaged.
- In little room a block that went for another does not come back while the view stays the same, not even if the other one
  cannot be read. Then a slot is free, and `counts` says that there is no room.
- **A disk that never answers is not spoken of.** The program says something when a block is refused, and
  here none is: what is new just stays coarse.
- The head of a file is read once. If somebody writes a file anew in its place, and not beside it to give it the name afterwards,
  all that has not been read yet is refused, until the land is switched off and on.
- While anything is refused the window looks four times a second whether something has come, though it is tried again
  only every 4 s.
- With the five files of the program nobody has a thread: whoever switches the ground on with a key waits for the disk, however
  long that takes.
- The reader is almost four times as large as it was meant to be.
- **Nothing can be read without all that is above it**: a view has to read 3.6 blocks one after the
  other on average, and six at most. From a disk that is nothing. Over a net each of them is a way
  there and back.
- What is kept for the blocks below is a copy. Whoever keeps the pieces as well has those corners
  twice.
- A layer has all six faces in its first block, however much that is: 32,348 bytes for the land. Those
  of the land and of the lakes have nothing else.
- **Where the quarters of a face cannot be read**, because the file is damaged there, land can be missing at
  the edge of the globe: the face is not drawn while the place opposite the viewer is in it or close beside
  it. From 25,000 km up that is so in one of 15 directions, for 0.3% of the globe's disc on average and 0.8
  at most, and from 64,000 km in one of six, for 0.6 and 1.7% (reckoned, for a globe that is land everywhere).
- What ways through the piece above there are is known only when its corners are. So a block is read
  from its beginning to its end, on one core. Whoever has more can read several blocks at once.
- **What is kept for the blocks below is most of the memory over a dense city**: up to 8.8 of 10.3 MB.
- With less room than all views need, a block may take the place of several that matter less than half
  as much each, but more than it does together.
- With very little room the first blocks of some layers may have none, and others may fill all of it.
  Then these layers are not there at all, and `counts` says so. (What `atlas_land::blocks` wants of the five
  layers in every picture takes 21 blocks.)
- A block is given up when the order for the next one goes out, and not when that has come. Until then
  the slot is of no use to anybody.
- An order that never comes back keeps its slot, its memory and its place among those on their way,
  until its block has to go for another. And there is one less from then on.
- What was refused is not ordered again before somebody calls `try_again`. A coarser one is drawn there.
- Four quarters are always in one block. If there is more in them than a slot has room for, there is no
  file with them: whoever makes a map of every house has to thin them out where they are too small to be
  seen.
- A block has 131 bytes at least, most of them for the lengths of its codes. A layer with very little
  in each of its tiles would be better off with tables of its own for all blocks.
- An odd bit in a file, or a block that belongs elsewhere, is noticed by a sum of 32 bits. That is
  meant for accidents, and lets one in 4.3 billion of them through. Whoever wants to change a file can
  make the sum fit. What comes out is still checked, but it is what they wrote.

### Before the first large file is made

None of this matters for 2.3 MB that come with the program. Once there are files of 100 GB it cannot be changed without
making them again, or can only with two ways to read them.

- **The size of a slot belongs into the head.** A block is cut so that its corners fit into 128 KB, and the largest one here takes
  130,644 of these 131,072 bytes. The file does not say for which size it was made. If corners ever take 0.4% more, or a phone
  is to have smaller slots, its blocks are refused one by one, in flight.
- **Two heads, each with a number**, of which the newer one holds whose sum fits. There is one, and it is written over: if that
  breaks off nothing in the file can be found any more.
- **The first block at byte 4096**, where the longest head ends. It stands right behind the head now. With one more layer the head is
  longer, and is written over a block that others are still reading.
- **Room behind what is in a block**, with its length, that a program may skip. Whatever is there now is "more after the end".
  So a line that is to have a name, or to be a tunnel, needs a new version of its layer, and older programs lose all of that.
- **Longer names.** They have 8 letters, and "buildings" has 9.
- **Layers of different depth.** The format has room for them, and `atlas_land::blocks` refuses the whole file: land with 7
  levels cannot be shown with roads that have 16. That can be mended without another format.
