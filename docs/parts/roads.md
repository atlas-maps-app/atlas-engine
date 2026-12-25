# Roads (`atlas_land`, `shaders/line.*`)

The roads of the Earth as lines on the ground, motorways in a colour of their own.

| part | off with | key | drawn is |
|---|---|---|---|
| `Features::ROADS` | `--no-roads` | Y | `--roads FILE`, or `roads.strokes` beside the program |

It is not one of `Features::ALL`. The program has it on, but **no roads come with it** yet: without
a file there are none. This makes one, out of a map that is in the public domain (`ne_10m_roads`,
9.1 MB, 1:10 million, [Natural
Earth](https://www.naturalearthdata.com/downloads/10m-cultural-vectors/roads/)):

```sh
cargo run --release -p xtask -- roads ne_10m_roads.zip roads.strokes
cargo run --release -p atlas_app -- --roads roads.strokes
```

Roads are lines as [rivers and borders](lines.md) are, and all that is said there of how lines are
drawn, how wide they are on a dense screen and where they are cut holds for them. Here is what is
different, and what it costs.

## What is a road, and which kind

The table that comes with the map has a word for the kind of each of its 56,600 lines, but only for
Europe and North America does it mean something: 1.11 of 2.50 million kilometres are `Unknown`,
nearly all of them elsewhere. What means the same everywhere is the column `expressway`. So there
are two kinds:

- **motorways**: what has `expressway`, and what is a `Beltway`;
- **other roads**: all else, but for ferries (314 lines, 63,000 km) and tracks (39 lines, 4,700 km),
  which are left out.

## From when on

A road is seen from the level on that the map's table names for it (`min_zoom`), in quarters of a
level. The first ones begin on the third, where a pixel shows 19.6 km, and the last ones a little
before the eighth. Kilometres that are seen:

| up to level | motorways | other roads |
|---:|---:|---:|
| 3 | 152,240 | 296,833 |
| 4 | 201,940 | 521,186 |
| 5 | 230,457 | 648,556 |
| 6 | 263,776 | 888,897 |
| 7 | 286,743 | 1,552,782 |
| 8 | 292,988 | 2,137,913 |

**It was planned otherwise.** A map on which all roads of one rank begin at once, so the plan said,
is black where there are many and empty where there are few. So a road was to begin where it has 30
pixels of room beside the next one that is more important, and a step that works out how much room
each has was written and tested. Then both ways were drawn from the same places. Here is a part of
what is seen from 1,700 km, on the left as it was planned and on the right by the table:

![Roads between Denver and Minneapolis, by room and by the table](../images/roads_two_ways.png)

By room no country is fuller than another, as planned. But roads end in open country, because the
one that they lead to has no room yet, and a map of roads is there to show how to get from place to
place. Counted over all of the Earth:

| up to level | of the places where a road ends, the map goes on at, by room | by the table | the ten largest nets have, by room | by the table |
|---:|---:|---:|---:|---:|
| 3 | 15% | 11% | 33% | 39% |
| 4 | 15% | 9% | 20% | 58% |
| 5 | 17% | 8% | 17% | 64% |
| 6 | 17% | 6% | 21% | 66% |
| 7 | 17% | 3% | 36% | 59% |

And what the plan was to prevent does not happen: from 3,400 km down to 425 it is not black in
Germany by the table, and not empty in West Africa. So the table decides, and the step that measured
room is gone again. The price was a file of 4,758,710 bytes instead of 3,232,824, and more edges in a
picture: at most 32,850 at 1280 x 720 instead of 8,527. (Since [every tile is made of what touches
it](assembler.md#a-tile-by-itself) the file has 4,758,967, for 57 strokes and 26 corners more, and at most
32,853 edges are in a picture.)

A stroke in a file of roads has a rank as every line has, but it says two things: the last bit is 1
for a motorway, and the others count quarters of a level from the third on
(`atlas_geo::strokes::road_rank`). So motorways and other roads that begin at the same time stand
side by side in a tile, and one draw is enough for both. No road is a dash: a file with one is
[refused](land.md).

## What they look like

| | for each level | up to | colour (linear) |
|---|---:|---:|---|
| a motorway | 1.0 pixels | 3 | 0.80, 0.56, 0.20 |
| another road | 0.6 pixels | 1.8 | 0.42, 0.40, 0.36 |

They go over rivers and ice, over lakes, the sea and the graticule, motorways over other roads, and
borders over all of them: a border is as narrow as a small road, and nobody would see one that runs
along a road under it. (`e2e_what_is_over_what_where_lines_cross`)

How much of a pixel is covered by motorways, and how much by other roads, are two more numbers in
the image that rivers and borders have theirs in: a land with roads has four for each pixel, any
other two, as before. Of all edges the most remains, for each kind. So where roads of one kind meet
there is no seam.

**Off, they are absent.** Whether the image has four numbers says the land, when the engine gets it.
For a land without roads the programs that draw lines are cut to what rivers and borders need, and
the globe's has nothing of roads in it as long as none is in sight. (In motion it has, whenever the
land has some: [one program for a whole flight](gpu.md#one-program-for-a-whole-flight).)
(`e2e_roads_that_are_off_are_not_there`, `e2e_the_driver_gets_roads_only_where_there_are_some`)

## Budget (asserted by tests)

| per frame | |
|---|---|
| passes, pipeline binds | none more than with rivers or borders |
| draws | one more for each tile with roads in sight, at most 128 |
| push constants | 20 bytes for each of those tiles |
| uploads, heap allocations, new Vulkan objects | 0 |

| while the engine has a land with roads | |
|---|---|
| corners | 8,702,452 bytes for the file that `xtask` makes, beside 3.6 MB for rivers and borders |
| the image for lines | 4 bytes for each pixel instead of 2: 3.7 MB at 1280 x 720 instead of 1.8, and 10.4 MB at 1080 x 2400 instead of 5.2. In memory that takes no place until it is used, if the GPU has such |
| Vulkan objects | none more than with rivers or borders |
| the lists, for the CPU | they have room for 2,094 KB, 1,132 without roads |

The globe's program does 8 instructions more for a pixel with roads in the picture, and 6 if
borders are in it as well. If the land has roads the two programs that draw lines do more for
rivers and borders, too: 834 instructions instead of 822 for a corner, and 165 instead of 151 for a
pixel. (An instruction is counted once here, whether it works on one number or on four. By single
numbers, as [lines.md](lines.md#room-for-64-numbers) counts them where registers are the matter, it is
878 instead of 862 for a corner.) How many numbers they keep at a time is the same (50 and 38). By
[compilers for phones](../PHONES.md#what-compilers-say) that is up to 1.5% more for a corner, 2 to 9%
for a pixel of a line, and up to 3% for one of the globe that has everything on it.

## What it costs

A triangle for each edge. How many there are, and in how many tiles, was counted with the file above
for a picture of 1280 x 720, and for one of 1080 x 2400 on a screen with 2.6 pixels for one. The
rivers and borders of the same picture are there to compare with.

| straight down on | from | roads | rivers and borders | on the phone: roads | rivers and borders |
|---|---:|---:|---:|---:|---:|
| Western Europe | 3,400 km | 21,807 in 18 | 13,533 in 31 | 8,259 in 29 | 6,787 in 38 |
| | 850 km | 11,509 in 13 | 7,502 in 21 | 10,810 in 28 | 5,106 in 39 |
| | 100 km | 2,364 in 4 | 680 in 4 | 1,893 in 3 | 449 in 2 |
| the plains of North America | 3,400 km | 12,776 in 13 | 8,276 in 23 | 4,851 in 22 | 3,953 in 25 |
| | 850 km | 13,859 in 11 | 4,783 in 11 | 9,755 in 25 | 2,067 in 20 |
| India | 3,400 km | 25,552 in 16 | 12,329 in 25 | 7,196 in 20 | 5,552 in 26 |
| | 850 km | 4,850 in 9 | 4,998 in 12 | 2,156 in 16 | 1,919 in 16 |
| the most of 187,200 views of all lands | | 32,853 in 29 | | 21,226 in 35 | |

(Those views are from every second degree of latitude and longitude, from 20 km to 8,000, straight
down and towards the horizon. The most tiles with roads in one of them are 41, and 54 on the phone.)

Every edge has three corners, and each corner takes 834 instructions of the program as it ships: 82
million in the picture with the most of them. How long that takes on a phone nobody knows yet. The
driver that draws on the CPU, which says nothing about a real GPU, takes so much of all its threads'
time for a picture of 1280 x 720 (the least of two rounds of 20 pictures each; the relief, the air and
names are off). That was measured before an edge was [raised for somebody far
away](lines.md#how-it-is-drawn) in a way of its own, which has made the program for corners 5%
longer, with roads and without, and with the file as it was cut then:

| | without roads | with them | more edges | more draws |
|---|---:|---:|---:|---:|
| the Rhine from 850 km | 92 ms | 165 ms | 11,509 | 13 |
| India from 850 km | 62 ms | 82 ms | 4,849 | 9 |
| the Rhine from 200 km | 46 ms | 58 ms | 5,293 | 9 |

## Tests

- `tests/e2e/tests/roads.rs`: roads that no map has, on every level the same, seen from 1 km to
  10,000 km, are held against 64 rays through every pixel. Motorways and other roads are 0.025 of a
  pixel off, as a usual distance, and cover 99.8% of what they should. What is over what at the 16
  crossings of four lines, by the colour of a pixel: on land, in a lake, at sea and on ice, and where
  the graticule runs along one of them. From where on there are any, and how wide they are from there
  on.
- `tests/e2e/tests/lines_life.rs`: off, too far away, or on nothing they are not there, in what the
  driver is told and in the picture; what they cost in memory, draws and bytes, as equalities; every
  call that fails once; frames that do not fit are refused before the driver hears of them.
- `tests/e2e/tests/in_motion.rs`: while somebody flies one program draws them, whether any is in
  sight or not, and the picture is the one at rest.
- `tests/e2e/tests/programs.rs`, `rules.rs`, `registers.rs`: what the driver gets, how much work it
  is, and how many numbers a program keeps.
- `crates/atlas_land` (`every_road_that_shows_is_drawn_and_few_others`): 6,000 views of roads of
  every rank. In tiles that are all lake or all ice the same are drawn as elsewhere, and roads that do
  not fit the land are refused by themselves.
- `assembler/tests/strokes.rs`, `xtask/src/roads.rs`: roads are cut like other lines, and what is
  made of a table.
- `crates/atlas_app/tests/options.rs`, `window.rs`: the switch, the key and the file.

## Known flaws

- **There are none in [the Earth out of one file](store.md)** yet (`--world`): they are drawn with the land that is in
  memory as a whole.
- **They are plain bands.** A road with a darker edge, as printed maps have it, is a step of its
  own, and so are ferries.
- **Not all countries have the same share of their roads in the map.** Where two of them meet one has
  1.42 times as many as the other, on average over 245 borders. No choice of levels mends that.
- **When a road begins to be seen is as the map says**, and that is a scale made by hand for a print.
  They come in seven steps: on the seventh level 1.6 times as many kilometres are seen as just
  before it. (Nothing jumps there: where a road begins it has no width yet, and grows.)
- **Some roads end where the map goes on**, because what they lead to begins later: up to the third
  level at 11% of the places where one ends, up to the seventh at 3%.
- A place where a road crosses another one over a bridge looks like any other crossing: the map does
  not know bridges.
- **With roads in the land another program draws its rivers and borders**, also while roads are off. A
  compiler may round the last bit of a number the other way in it: with Mesa's driver on the CPU some
  pixels with lines are one step of 255 off then, with the one that the tests have on a Mac none. (At
  most 640 of the 256,000 numbers of a picture may be, says the test.)
- **A file of lines does not say what it holds.** Roads that are given as rivers (`--rivers`) or as borders are
  taken and drawn as those: when each is seen and how wide it gets is wrong then, and nothing says why. The other
  way round the files that ship are refused, but only because no road is a dash. To say it the format would need a
  mark, and all that write or read it.
- What is a flaw of [lines](lines.md#known-flaws) is one of roads as well.
