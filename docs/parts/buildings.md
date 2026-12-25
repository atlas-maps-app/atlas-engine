# Buildings (`atlas_buildings`, `assembler/src/buildings`)

From what OpenStreetMap says about buildings to the triangles that a GPU gets. This is the
geometry and the data. What draws them is on [a page of its own](houses.md). The rules follow
streets.gl where [its study](../port/streets-gl.md) says so.

```
cargo run --release -p xtask -- buildings FILE.osm.pbf                     # what would be drawn of it
cargo run --release -p xtask -- buildings FILE.osm.pbf TO.houses "NOTICE"  # and write what ships
```

| | what it does |
|---|---|
| `assembler/src/buildings.rs` | from a file of OpenStreetMap to solids in the tiles of the globe |
| `atlas_gate::buildings` | from [what ships](#what-ships) to solids again |
| `atlas_buildings` | from a solid to a mesh, on the device: no files, no Vulkan, no `unsafe`, no allocation, nothing of Rust's `std` |
| `atlas_geo::Plane` | metres to the east, to the north and up, around the middle of a tile |

## From the map to solids

1. **What is a building** (`gather.rs`): closed ways and relations of the type `multipolygon` with
   `building=*` or `building:part=*`, but not `no`. What is not there yet or not any more says so
   (`construction`, `proposed`, `demolished`, `collapsed`, `razed`). It is counted and left out, but
   `ruins` are built. The ways of a relation are joined where they end, in any order and direction.
   (One that it names twice is there once, and is counted.) What lies inside an odd number of
   outlines belongs to it, whatever their roles say. If a way or a node is missing, or an outline
   does not close, it is left out. The file is read three times (relations, ways, nodes), so that
   memory goes by the number of buildings and not by the size of the file.
   - What a relation says of a building, or of a part of one, the way round it often says as well.
     If all of the relation is in the file it knows the holes too, so it takes over: the way is not
     built a second time. How high it is, where it begins and what roof it has come from the way if
     the relation says nothing about that, and that it has no walls (`building=roof`) as well. If the
     outline is made of several ways, the first of them in the relation counts that says something. If
     something is missing, the ways are what they say, without their holes.
   - If there are several outlines, and their ways do not say the same, each is a building of its
     own, with the holes that the relation has in it.
   - A place (`node`) that says it is a building is counted. Nobody knows how large it is, so
     nothing is built of it.
2. **How high it is** (`heights.rs`): `height` or else `est_height`, `min_height`, `roof:height`,
   `building:levels`, `building:min_level`, `roof:levels`. Metres, centimetres, feet and inches are
   read as they are written in practice (`12,5`, `40 ft`, `7'4"`). `3;4` is said of a building with
   parts of 3 and of 4 levels: the larger one counts, but the smaller one for where it begins. `~10`
   is 10, and `10-12` is 10 as well. What is no number, or higher than 1,020 m, or has more than 200
   levels, is as if it had not been said.
   - The height has the roof in it, the levels have not.
   - A level is 3.5 m high. If the height and the levels are known, it is as high as they say.
   - What is said to end below the place where it begins was counted from there: 3 levels from level
     5 on end at level 8. If the height is just that of the beginning, nothing is there, and that is
     counted.
   - Whoever says nothing is as high as others of its kind:
     [a table](#how-high-a-building-is-that-does-not-say-it) has 1, 1.6, 3 or 4 levels for it.
   - What lies in the ground is left out: `location`, `parking` or `underground` say so, a `tunnel`,
     a `level` below 0 (or all of them, as in `-2--1`), 0 levels, and for a part a `layer` below 0.
     For a whole building `layer` does not say so: it orders what crosses.
   - `building=roof` and `carport` have no walls. A flat one is 0.3 m thick.
3. **Which parts belong to it** (`parts.rs`): [see below](#parts).
4. **Where it goes**: to the tile of level 14 that its middle is in (`atlas_geo::cube`; 780 m wide
   in the middle of a face of the cube, 370 m at its corners). Its corners go to the plane that
   touches the ellipsoid in the middle of that tile and are rounded there to steps of 1/32 m. A
   building that reaches farther than 1,024 m from there goes to a tile of a lower level, with twice
   as long steps on each. So everything about it fits in 16 bits. What does not even fit on level 10
   is no building, nor is what has more than 10,000 corners. (That many are cut into triangles at
   once, and it takes as long as their square. The most in Monaco are 109.) Its parts go to the same
   tile, wherever they would be by themselves.
5. **What its outline is** (`outline.rs`). A mesh can be made of an outline that hangs together,
   with the building on its left. Most are like that once they are turned. Those that cross or touch
   themselves or each other are cut where they do, with the same snap rounding in whole numbers that
   [makes one land out of many areas](assembler.md), and traced anew. They may fall apart into
   pieces, each of which is a solid. What is not wider than two steps is left out and counted: it
   comes of rounding.
6. **What roof it has** (`roofs.rs`): [see below](#roofs).

`Counts` says what became of everything, and what is left out is counted by its reason.

**One ground.** Everything of a building stands on one height, which whoever draws it chooses: its
parts too, on a slope as well as on a plain. All heights count from there. (OpenStreetMap counts
them from the lowest place where a building meets the ground:
<https://wiki.openstreetmap.org/wiki/Key:height>.)

### Parts

What `building:part=*` says is a piece of a building with a height of its own
(<https://wiki.openstreetmap.org/wiki/Simple_3D_Buildings>).

**Which building it belongs to.** A relation of the type `building` can say so. (Monaco has none.)
But what is farther from the middle of its first outline than 470 m, and than twice the farthest
corner of that, is as if the relation did not name it. (Somebody had put a house into it that is 60
km away, and then nothing was built of any of them, until a reviewer tried.)

Without a relation it is the building in which most of the part lies, and at least a half of it. If
two have as much of it, it is the smaller one: a house in what is one building all around it keeps
its parts. For that, what is outside of a building counts as the width of a strip round the part, and
12.5 cm more or less are the same. Nobody maps the wall of a part to the centimetre.

What says that it is a building and a part is a part if it lies in another building, and else a
building that can have parts itself. (Monaco's highest tower is mapped like that: it is a part in an
outline that is both.) The parts of a building in the ground are there too, unless they lie in one
that is above it. A part that no building is there for is a building by itself.

**What it takes from its building.** Whoever does not say how high it is, by its height or its
levels, is as high as the building and has its roof. If it begins higher up, it ends there all the
same: what is above a passage does not stand out of its house. Only if less than a metre would be
left of it, it has a level of its own. (What began at level 10 of 10 had ten more until a reviewer
looked.) A part that does say how high it is has a roof of its own, or none. How high a level is, the
building's height and levels say also for its parts: `building:min_level=3` means the same height for
all of them. (The wiki allows one outline for a building. If a relation has more, a part takes from
the one in which most of it lies, or from the first if it is in none.)

**What is left of the building.** The wiki says that the outline of a building with parts is not
drawn. Many map only what stands out of it, so the rest would be missing (streets.gl's issue 3).
Here a part takes the place of the building where it is, and what is left of the outline is drawn as
the building says. If no more than a tenth of its area is left, all of it is left out: then its
parts were meant to be everything (streets.gl's rule, `VectorBuildingOutlinesCleaner.ts`).

**How high that is.** The wiki wants a building to be as high as the highest of its parts. So one
that is as high as that, to half a metre, says nothing about what they leave of it. Nor does one that
says nothing at all. For this only those parts count that say themselves how high they are, and the
highest has to stand on the ground, or with half of it at least above others that do. What hangs over
a passage is as high as its house, and no tower. (The house sank to 5.6 m beside it, until a reviewer
tried.)

- If no more than half of it is left, nobody has mapped that: strips between a nave and the wall of
  its church, which were as high as the tower until a reviewer looked. They are flat, and as high as
  the walls of the lowest part that stands on the ground and goes along them for a metre or more. (If
  there is none, of the lowest that stands on the ground.)
- If more is left, only what stands out of it has been mapped, such as a tower in its block. The
  block is as high as others of its kind, but not higher than it says. Its roof has the shape that it
  names.
- Any other height is its own: that of the wide foot of the tower Odéon in Monaco is 24.5 m, and the
  tower has 170.

Where both are there: if a part begins above the ground and ends above the building, or the other
way round, one stands on the other. Only if one of the two is as high up as the other, or as a piece
of it, the part stands for both: it is higher there, or lower, or leaves a way through below. A
building that does not say how high it is leaves everything to its parts.

### Roofs

`roof:shape` names the shape (<https://wiki.openstreetmap.org/wiki/Key:roof:shape>). Without it a
roof is flat. These are known, 99 of 100 of all that somebody has mapped
(<https://taginfo.openstreetmap.org/keys/roof:shape>, December 2026):

| shape | what it is made of |
|---|---|
| `skillion`, `lean_to`, `shed` … | one plane, up from the wall to which the water runs |
| `gabled`, `pitched` … | two planes that meet in a ridge |
| `gambrel` | the same, but bent: at 0.3 of the way to the ridge it is 0.6 as high |
| `saltbox` | the ridge is at 0.3 of the way across, and the wall that is near to it goes up by 0.2 |
| `double_saltbox` | two planes, each over a quarter of the width, and flat between them |
| `round` | half an ellipse from wall to wall, as 2 to 18 planes |
| `hipped` | a plane from every wall |
| `half-hipped` | the same, but at the end of a ridge there is a gable up to half of its height |
| `side_hipped`, `side_half-hipped` | gabled, but for one end: that one is hipped, or half-hipped |
| `mansard` | hipped, and bent like a gambrel roof |
| `quadruple_saltbox` | hipped up to half of the way, and flat above that |
| `pyramidal`, `cone` | a plane from each wall to a top |
| `dome`, `onion` | the outline again and again, higher up and smaller, up to a top |

**How it lies.** Skillion, round and saltbox roofs lie on the smallest rectangle around the outline.
So does a gabled or gambrel one if the building fills 0.85 of that rectangle, or if somebody says
how its ridge goes and it does not stand round a yard. A ridge goes along the rectangle, or across
it with `roof:orientation=across`. `roof:direction` says where the water runs, in letters (`NNE`) or
in degrees from north. A ridge follows the side of the rectangle that is nearest to that. A skillion
roof does so if the side is not farther off than letters are from each other, or 10 degrees from a
number, and else goes just where it is said. (North is that at the building. Near the poles the tile
has another one.) With `side_hipped` the direction names the end that is hipped. If nobody says it,
it is any.

The top of a pyramid, a dome or an onion is above the middle of the outline's area, if all walls
can be seen from there, or else above the middle of all places from where they can.

All others have a face above every wall, and so has a gabled house with wings or round a yard, but
for its gables: [see below](#a-face-above-every-wall).

**How high it is.** By `roof:height`, or else `roof:angle`, or else `roof:levels`. If nobody says
it, by its shape: 30 degrees up to the ridge, 45 for one that is bent, a fifth of its width for a
skillion roof, as high as half a ball for a dome, and as high as it is wide for an onion. (An angle
says nothing about a dome, an onion or a round roof. There the levels count, if it has both.) The
`height` of a building has its roof in it, `building:levels` have not.

If a building is in several pieces, or its parts leave several of it, all of them have walls of the
same height: so high that the roof of the widest one ends where the building does. If nobody says how
high a roof is, each piece has its own, by how wide that piece is. A shed beside a hall does not have
the roof of the hall.

What is only a guess is no more than 0.4 of the whole. A shed of 2.5 m does not become a tent
(streets.gl's issue 87), and a hall 60 m wide that says no more than `building:levels=1` gets 2.3 m
of roof on its 3.5 m of walls. (It was 17 m until a reviewer looked.) If only the height of the
whole is known, domes and onions can be all there is.

**What becomes of the outline.** Where a ridge or another fold meets a wall, the outline gets a
corner. So every wall ends in a straight line. What is within one and a half steps of a fold is on
it. Where two walls come together in a point, that can lay them on each other. Then there is no roof
with these folds.

**What cannot be made.** Every roof is made here with the code of the device before it is kept: its
mesh has to be closed, and every place of the outline below just one place of the roof (but for
onions). If it is not so, the next best is tried, and at last the roof is flat and as high as the
building. That is counted.

| shape | if there is none like that |
|---|---|
| with a face above every wall | again, with less freedom to round it; then a pyramid; then flat |
| gabled and gambrel, with wings | again, with less freedom; then one ridge over all of it; then flat |
| gabled and gambrel, round a yard | again, with less freedom; then flat |
| pyramidal, but no place sees all walls, or there is a yard | hipped; then flat |
| all others | flat |

### A face above every wall

**The skeleton** (`skeleton.rs`). All walls move inwards at the same speed, like a wave that stays
parallel to them, and what a wall passes is its face. This is the straight skeleton of the outline.
It goes from one time to the next at which a piece of the wave has shrunk to nothing, or a corner
that looks inwards has come to a piece from across. Then everything that is in one place meets there
at once, however much it is. Two pieces that lie on each other are a ridge, and gone. Each that is
left goes on with the first that it meets there, with the clock. Whole numbers decide which that is.
So a square, a cross or a round tower needs no luck, and nobody has to say which of eight things
that happen at once is the first. The only number to choose is how near two things have to be to be
in one place: a thousandth of a step.

**A gable is a wall that stands still**, for ever or until the others have come half of the way. The
faces beside it are made for it, and not bent afterwards. It stands where a ridge ends:

1. The walls beside it go away from it, each at 45 degrees from its direction or more.
2. Its own face, if it had one, would go up at least 0.9 of the way on which it gets narrower: the
   ridge between the walls beside it comes to it, and nothing from the side is in its way.
3. Behind the top of that face it goes on level or upwards, or nearly so: a tenth of the wall's
   length farther in it is lower by no more than 0.3 of that. From the top of a tower it goes down
   as steeply as it went up, so a tower has no gables.
4. Of two such walls that have a corner in common it is the wider one.

A gabled house on which no ridge ends has one over all of it. But round a yard the ridges go round
as well, and one over the yard would be as high as a tower: a block of 60 m with wings of 12 m had
17 m of roof until a reviewer looked. Now it has 3.5 m.

(streets.gl puts one above every wall whose face in the skeleton is a triangle between two faces
with more than three corners: `GabledRoofBuilder.ts`.)

**What is rounded.** Corners that are not farther than two steps from a straight wall give the roof
no face, but stay in the outline. Lines shorter than three steps are drawn together to a place. What
is within one and a half steps of a line is put on it: rounding moves a place by up to 0.71 steps,
so nothing comes to the wrong side of a line. A second attempt leaves out no corner, and draws
together only what is shorter than one and a half steps.

**What has been checked.** The repository's tests compare skeletons and roofs with two rules that
know no faces: with right angles alone, how high a roof is depends on the distance to the walls
measured in squares; on any outline it is the lowest of slabs that stand on the walls and on the
tracks of its inward corners (S.-W. Cheng and A. Vigneron, "Motorcycle graphs and straight
skeletons", 2007). Beyond that, a program that is not in the repository made these once:

- Skeletons of 200,055 outlines of 20 kinds (cells, stars, rings, combs, slits, spirals, noisy
  walls …) with 3 to 128 corners. All of them have one. 2,123,885 heights are what the slabs say, to
  10⁻¹¹ steps, but for those on three outlines. There two inward corners come to one place at the
  same time, twice exactly and once to a thousandth of a step. The slabs are not made for that: they
  take one of the two for the first.
- Roofs of six shapes on 20,014 outlines of these kinds, most of them worse than any house, and on
  all 1,674 of Monaco:

| | hipped | half-hipped | side-hipped | mansard | gabled | gambrel |
|---|---:|---:|---:|---:|---:|---:|
| of 20,014: at the first attempt | 19,175 | 18,992 | 19,157 | 19,010 | 13,606 | 13,451 |
| at the second | 816 | 978 | 830 | 980 | 966 | 1,120 |
| too narrow for a roof, or no ridge that ends | 23 | 44 | 27 | 23 | 5,442 | 5,442 |
| rounding spoils both | 0 | 0 | 0 | 1 | 0 | 1 |
| of Monaco's: at the first attempt | 1,674 | 1,674 | 1,674 | 1,674 | 1,504 | 1,504 |
| at the second | 0 | 0 | 0 | 0 | 1 | 1 |
| no ridge that ends | 0 | 0 | 0 | 0 | 169 | 169 |

  Leaving out corners that hardly turn matters where walls are noisy: a roof has 6.7 faces then and
  not 15.6, and 4.5 places beside the corners of its outline and not 12.6.

## From a solid to triangles

`Mesh::add` puts one building after the other into memory that it is given.

- **A vertex has 8 bytes**: three times 16 bits for steps to the east, to the north and up, and two
  bytes for the way that a surface looks, as a point on an octahedron. That way is off by 0.34
  degrees on average and 0.95 at most, that of a wall by 0.19 and 0.64. Whoever draws gives all 8 to
  the GPU as one `R16G16B16A16_SINT`, and the shader takes the last 16 bits apart. (Vulkan promises
  that format for vertices, and not the one with three numbers of 16 bits:
  <https://docs.vulkan.org/spec/latest/chapters/formats.html>.)
- **A triangle looks where its first vertex says** (Vulkan's provoking vertex). So a corner of the
  building need not be there once for each wall and once more for the roof. An outline with n
  corners has 2 n vertices, not 5 n.
- **The roof is cut into triangles by ears** (`triangles.rs`): three corners that follow each other
  with nothing between them. Holes are joined to the outside by bridges first. All of it is decided
  in whole numbers, so there is no outline that is nearly good enough, and the roof has exactly the
  area of the outline.
- **No outline takes longer than the square of its corners**, however it winds. No corner is asked
  twice whether it is in the way of the same ear, and a hole looks for its bridge straight to the
  west, not at every corner. (Before that a spiral took a time that grew with the cube.) A test
  counts how often it is asked where a corner is: 0.04 to 0.9 times the square of their number, on
  outlines that were made to be hard.
- **The floor is optional.** Whoever stands on the ground hides it.
- **A roof is a list of faces** over the corners of the outline, each with a height of its own, and
  over nodes that are above no wall. A face may have holes. It is cut like a flat roof, as it is
  seen from above, or from the side to which it looks. If all corners of a triangle say already
  that something else looks another way, one of them is there twice.
- **Curved roofs are a list of triangles of their own**, at the end of the same memory. There each
  corner says how the arc looks that it stands for, and what draws them has to go between these.
  They are put there from the end back: that of the building that is added first is the last. So
  whoever wants those of the first ones only draws the end of the list.
  In a test with 15,700 corners they look at most 2.4 degrees another way than the arc does. Where an
  outline turns by less than 40 degrees, a dome is round there too.

Every mesh is closed: whoever goes along an edge in one triangle comes back along it in another. The
whole number that comes out as the volume of one with a flat roof is the area of its outline times
its height. The assembler answers for that. It makes outlines that do not cross themselves, it keeps
no roof without having looked at its mesh, and no file leaves with a solid that has none. A device
does not look at any of it. So a file that somebody else has written can have meshes with holes in
them, but none with a number of something that is not there.

### Seen by somebody else

`tests/e2e/src/eye.rs` draws buildings on the globe with rays, in `f64`, and knows nothing of
triangles. A ray that is seen from above passes over one wall or fold after the other. Between two
of them it is over one face, and there it meets the plane of that face, or it does not. (Faces that
hang over, as an onion's do, are cut from their middle to their sides instead.) It says how far away
something is, what it is, and which way it looks.

- It is held against closed forms itself: 90,000 rays at nine houses that are made of simpler bodies
  meet the same planes to 0.001 mm. A tower of 300 m is hidden by the Earth up to 237.1 m from 60 km
  away and 2 m up, which is what a circle says to 0.1 m. Half a ball looks where a ball does, to
  0.9 degrees.
- Then the meshes are held against that, out of a file and on the ellipsoid: 3,600 houses with 15
  shapes of roofs, 216,000 rays. Ten of them hit an edge or a fold where each of the two sees
  something else, and a little beside it they see the same. All others hit the same or nothing.
  Walls and flat roofs are at their places to the step, a slope is up to 0.80 steps off and a curve
  0.52, and they look up to 0.6, 0.9 and 3.1 degrees another way.

Pictures of the engine are judged by it, too ([houses](houses.md#how-it-is-tested)). Here it was used to look at
Monaco: at the tower Odéon with its grooves on its wider foot, at a house with a bent wing whose
ridge goes around with it and ends at a pyramid on each side, at a round hall with a tent, and at
their shadows. What looks odd there is in the map: some quays are mapped as buildings, so they stand
3.5 m high in the water.

## What ships

```
cargo run --release -p xtask -- buildings FILE.osm.pbf TO.houses \
    "© OpenStreetMap contributors, ODbL 1.0, https://www.openstreetmap.org/copyright, Monaco of December 2026"
```

No meshes, but what they are made of: outlines, heights, and the faces of roofs that are not flat.
A building of Monaco takes 23 bytes like that, a house in a village 8 (`houses.rs` asserts it).
In a whole country, Luxembourg, it is 12.3: 221,465 buildings in 2,727,914 bytes, made of a map of 48 MB
in 11 seconds with 490 MB of memory. Of 212,014 of its 221,814 outlines nobody says how high they are.
A device makes the mesh when it loads a tile, in one microsecond a building.
[Below](#what-ships-1) is what else was tried.

Before the command writes a file it reads it, compares each building in it with what was built, and
makes all the meshes, as a device does. If anything is missing, there twice or not what was meant, if
the head says more than there is, or if a solid has no mesh, it says so and writes nothing.

`crates/atlas_gate/src/buildings.rs` describes the file and reads it,
`assembler/src/buildings/file.rs` writes it. It is made of what houses have in common:

- **Right angles.** A wall goes along the longest wall before it, or at a right angle to it. One
  symbol says which way, and whether it ends just there or a step beside. Then comes its length.
- **The last corner** is where all others leave a place for it, to a step: four corners are a
  parallelogram, and more have right angles at the end. So one symbol is enough for it.
- **Shared walls.** Of the last 256 walls each can be named by a byte. That says two corners of the
  next house in a terrace.
- **Heights** are often one of the nine before. Where they are written out a bit says whether
  somebody has said them, or whether they are only what is usual: so a better source can take the
  place of a guess. That costs 0.04 bytes for a building of Monaco.
- **What is frequent is short.** There are ten tables of symbols, and each symbol has a code of 1 to
  9 bits. The codes are made for a whole file, and the lengths of all of them are said once, in 72
  bytes. A device needs 10 KB for them, and looks up each symbol at once. Every symbol has a code,
  also if it does not occur. That costs 67 bytes in all of Monaco, and a tile that is made anew can
  be written with the codes of the others.
- **Roofs** are told face by face, as the mesh needs them. Their faces were found here, by what no
  device has to do.

The bits of a tile say nothing about where it is and how long they are. So they can live in any
other file that does, and that says somewhere how long the codes and the steps are, and the most
that a solid has of everything. (A file with one container for all that is on the Earth is being
built beside this.)

**Where the map comes from** has to stand in every file: a text of up to 1,000 bytes that names the
source, its licence with the address, and the day of the map. Nothing is written without it.
OpenStreetMap's licence wants it to go wherever the data goes. So whatever else holds these tiles
has to carry it too.

**What is not in the file.** What a building is called, which colour it has and which one it is on
the map: that belongs into something of its own beside these bits. It can say which building it is
about by a number, because that is promised: a building's number in its tile is how many others
begin before it.

**What a reader does not know it refuses.** It cannot pass over it: there is nothing in the file that
would say where it ends. So whatever is new gets another version, and all files are made again out
of the map, which is what the assembler is for. How long a step is stands in the head (1/8, 1/16 or
1/32 m on level 14; it is 1/32 as long as no picture shows that 1/16 is as good, which would save
9%). No file is meant to last yet. How far the buildings of a tile reach out, how high they are, and
how many vertices each class of size has will come in before any is given out. What draws them now
reads a whole file at once, and finds all of that out by itself.

**The large ones come first.** The buildings of a tile are written by powers of two of their size:
their height with the roof, or the side of a square of the same area, whichever is more, of all
their solids together. In each of these classes the next one is near (they follow a curve of
Hilbert's). So the beginning of a mesh is the large part of the picture, and whoever draws only that
needs nothing else. In Monaco:

| buildings at least so large | of the solids | of their corners | of the area | of the volume |
|---|---:|---:|---:|---:|
| 64 m | 3.7% | 10.6% | 24.9% | 33.4% |
| 32 m | 16.7% | 32.5% | 57.1% | 72.4% |
| 16 m | 48.5% | 63.9% | 87.5% | 94.1% |
| 8 m | 86.9% | 92.3% | 99.3% | 99.8% |

That helps between 5 and 10 km. This is Monaco from the south and 30 degrees up, in a picture 1,080
pixels high with a field of view of 60 degrees. If only buildings of at least one, two or four
pixels are drawn, so many of the pixels that show a building show something else (in brackets: how
many vertices are left):

| from | 1 pixel | 2 pixels | 4 pixels |
|---|---:|---:|---:|
| 2 km | 0.0% (100%) | 0.0% (100%) | 0.8% (91%) |
| 5 km | 0.0% (100%) | 2.3% (85%) | 18.4% (50%) |
| 10 km | 2.3% (85%) | 18.9% (50%) | 53.6% (21%) |
| 20 km | 18.8% (50%) | 53.4% (21%) | 86.1% (5%) |

Farther away a town is made of what is small. There something else has to stand for it, such as
blocks of houses in one. That is not here yet.

**What a device does.** `File::new` checks the file as a whole and reserves nothing. It says the
most that any solid has of everything, and so how large a `Room` is needed, and how many links to
make its mesh: 2.4 KB for Monaco. Whoever calls it says how much that may be. And no solid can have
more of anything than the longest tile has bits: so a short file cannot ask for much memory. Then
one solid after the other goes through that room into the mesh of its tile:

```rust
let (mut room, mut links) = (Room::of(&file.size), vec![Link::default(); file.size.links()]);
for (tile, mut solids) in file.tiles() {
    let mut mesh = Mesh::new(&mut vertices, &mut indices);
    while let Some(next) = solids.next(&mut room)? {
        // (`next.joined`: it belongs to the building of the one before, and stands where that is.)
        let mut add = |mesh: &mut Mesh| mesh.add(&next.solid, ground, next.solid.bottom > 0, &mut links);
        match add(&mut mesh) {
            // There is no room for this one. It is the first of another mesh.
            Err(Why::Full) => {
                upload(&mesh);
                mesh = Mesh::new(&mut vertices, &mut indices);
                add(&mut mesh)?;
            }
            added => added?,
        }
    }
    upload(&mesh);
}
```

A mesh has 65,535 corners at most, for its indices have 16 bits: that are 3,600 buildings of Monaco's
kind. `ground` has 16 bits as well, so it is less than 1,024 m above the middle of the tile, or below
it. Where the ground is higher than that the tile itself has to be, and whoever draws puts it there.

Nothing is allocated after the first line. Whatever is in a file, each way that comes out goes
round something, on the right side, all numbers are of things that are there, and nothing that is cut
at once has more than 10,000 corners, nor is a solid [more to cut](gate.md#what-exists) than three
outlines of so many. That ways do not cross each other is not looked at. `Mesh::add`
refuses some of those that do, and nothing of them is there. Of others it makes triangles that lie on
each other: that is not pretty, but does no harm. What is refused in the middle of a tile is the end
of it. Whoever asks for the next solid all the same hears that again.

## Monaco

The file of 2026 that Geofabrik offers (708,902 bytes, © OpenStreetMap contributors, ODbL) was
read while this was made. It is not in the repository.

| | |
|---|---:|
| ways and relations that say they are buildings | 1,622 |
| or parts of one (one says both) | 63 |
| something is made of | 1,672 |
| left out: not there yet, or not any more | 4 |
| left out: not closed, or a piece is not in the file | 1 |
| left out: in the ground | 2 |
| left out: said twice, a sheet, empty, too large | 0 |
| left out: buildings whose parts are there instead | 5 |
| ways that a relation names twice | 0 |
| buildings of which the parts leave something | 10 |
| of these: as high as a part beside it, or as others of its kind | 1 |
| parts that are in no building | 0 |
| repaired: outlines that touch each other | 1 |
| in more than one piece | 0 |
| say nothing about their height, nor does their building | 1,111 |
| numbers that are none (`building:levels=RDC`) | 1 |
| buildings | 1,615 |
| solids that they are made of | 1,674 |
| roofs: hipped, pyramidal, gabled, half-hipped, skillion | 7, 7, 1, 1, 1 |
| roofs of a shape that is not known here (`many`) | 5 |
| roofs that cannot be made on their outline | 0 |
| corners | 14,508 |
| tiles of level 14 | 23 |
| vertices | 29,476 |
| triangles | 40,599 |
| bytes in a file, with a notice of 105 | 37,566: 23 a building |
| bytes for a GPU, with 16-bit indices | 479,402: 297 a building |

Making solids out of the map takes 30 ms. Reading them from their own file takes 0.4 ms, and
reading them and making the meshes 1.6 ms: 1.0 microseconds a building (one core of an Apple
M1 Pro, in a virtual machine that had other work; the least of 20 times).

## What was measured before it was chosen

By programs outside of the repository, with the buildings of Monaco.

**How high a level is.** 46 buildings say both their height and their levels. If the height is
worked out from the levels, it is off on average by:

| a level is | 3 m | 3.4 m | 3.5 m | 4 m |
|---|---:|---:|---:|---:|
| metres | 6.33 | 5.15 | 5.38 | 8.98 |
| of the height | 20.4% | 15.4% | 15.0% | 18.3% |

A half of them have between 3.20 and 4.33 m. OpenStreetMap's wiki names 3 m, streets.gl takes 4 m.

### How high a building is that does not say it

More than 90 of 100 buildings say neither their levels (5.7 do) nor their height (3.4 do:
<https://taginfo.openstreetmap.org/keys/building#combinations>, December 2026). What they are is all
that there is to go by. (What stands beside them is not asked: a building is the same whatever else
is in the file.) So they have as many levels as those of their kind have that do say it, or as the
heights of these make. By the values that taginfo lists:

| | how many | their levels | their heights | here |
|---|---:|---|---|---:|
| `yes` | 567.7 M | 1.7 on average | 5.6 m on average, 5.5 in the middle | 1.6 |
| `house`, `residential`, `detached` | 97.1 M | 1.5 to 1.7 on average | houses 6.1 m on average, 6.0 in the middle | 1.6 |
| `retail`, `commercial`, `school`, `industrial` | | 1.6, 2.1 and 2.2 on average | 5.0, 6.0 and 5.4 m in the middle, but for `retail` | 1.6 |
| `garage`, `shed`, `greenhouse`, `roof` … | 8.4 M garages | 1 for 97 of 100 garages | garages 3.2 m in the middle, sheds 2.5 | 1 |
| `office`, `hotel`, `hospital`, `university` | | 3 in the middle | | 3 |
| `church` … | | 1 for 58 of 100 | | 3 |
| `apartments`, `dormitory` | 8.2 M | 4 in the middle | | 4 |

(Most churches say that they have one level, but it is not as low as others.) 1.6 levels are 5.6 m.
That is also what comes out if the volume of all buildings of the Earth, seen from above, is divided
by their area: 2,850 km³ and 506,640 km²
(<https://essd.copernicus.org/articles/17/6647/2025/>, section 5.1).

491 of the 1,587 ways in Monaco that are buildings do say it. If they did not, this is how far off
their heights would be:

| | on average | half of them less than |
|---|---:|---:|
| one level for all, as it was here first | 17.4 m | 10.5 m |
| 5 m for all | 16.1 m | 9.0 m |
| 3 levels of 3 m, and 1 for sheds and garages | 12.6 m | 5.0 m |
| **the table** | **10.1 m** | **3.5 m** |
| what is in the middle for each kind, in Monaco itself | 8.8 m | 3.5 m |

(5 m is what OpenMapTiles takes, 3 levels OSM2World.) Monaco is higher than most of the Earth: what
says nothing there is 9 m too low on average. No table can know that.

**How long a step is.** "Turned" is what rounding does to walls longer than 1 m. Bytes are what the
differences from corner to corner take at least, by the entropy of their lengths:

| steps in a metre | 8 | 16 | 32 | 64 | 128 | 256 |
|---|---:|---:|---:|---:|---:|---:|
| a corner moves by at most, mm | 88 | 44 | 22 | 11 | 5.5 | 2.7 |
| turned, one half of them, degrees | 0.255 | 0.124 | 0.063 | 0.031 | 0.016 | 0.008 |
| turned, 99 of 100, degrees | 3.28 | 1.63 | 0.82 | 0.40 | 0.20 | 0.10 |
| bytes a building | 18.2 | 20.4 | 22.5 | 24.7 | 26.9 | |

32 is the most for which 16 bits still reach 1,024 m to each side. No choice from 8 on makes an
outline cross itself that did not before.

### Against surveyed houses

Luxembourg gives away its buildings with their roofs as they were surveyed (CC0; [the data of the
world](../DATA.md)). In the commune of Saeul 417 of 536 of them are one building in OpenStreetMap as
well, and 405 of these say nothing about their height there. What is drawn of these today, less what was
surveyed, in metres:

| | in the middle | root of the mean square | worst |
|---|---:|---:|---:|
| top, against the eaves | -0.1 | 1.8 | 6.0 |
| top, against the ridge | -4.3 | 4.9 | -27.1, a tower that is only `building=yes` |
| height at every place of the outline | | 3.0 | |

So 1.6 levels are right **for the walls**, and what is missing is the roof. Of 315 houses of 80 m² or more
that say nothing, 87 of 100 have a gable and 8 a flat roof. A gable of 30 degrees on the walls of today, from
80 m² on, and one level for what is smaller, was tried on half of them: the ridge is off by 2.7 m
instead of 4.6 then, and the shape by 2.2 instead of 2.9. A higher box does nearly as well for the shape, but
its walls are 2.2 m too high. The ridge runs along the longer side for 63 of 100 only, and for 81 if walls that a
house shares with others go first. **None of that is in here yet**: told face by face a gable takes 16 bytes,
which would make the file of a country 2.2 times as large.

One village is no country, and nobody has looked at a town. Of the houses in Luxembourg that do name
their roof, 67 of 100 are gabled, but of its `apartments` only 31.

### What ships

All of Monaco, 1,615 buildings of 1,674 solids, in bytes a building. "Packed" is what zlib at its
best makes of it.

| | as it is | packed |
|---|---:|---:|
| finished meshes | 297 | 175 |
| outlines, heights and roofs as numbers of 16 bits | 43 | 36 |
| the same, but steps from corner to corner | 43 | 32 |
| **the engine's file** | **23.3** | 23.2 |

Finished meshes would take thirteen times the place, and making them is a matter of a millisecond
for all of the town. So they do not ship.

**What each idea saves.** Bytes for a solid of Monaco if every symbol took as many bits as its
chances say:

| walls as steps to the east and to the north | along the walls before | the last corner guessed | shared walls named |
|---:|---:|---:|---:|
| 23.9 | 21.9 | 21.7 | 20.4 |

With codes of whole bits, one set of them for all tiles, and the large ones first it is 21.5. (All of
this is without roofs. With them the solids of Monaco take 22.1 in the file.) A house in a village
takes 7.95 to 8.1. (The villages here are made up: ten to a thousand houses in a tile, a quarter of them
with a wing. If only ten are in a tile, it is 9.4 with the places of the tiles and the head of the
file.) What else was tried, and how much more it takes:

| instead of what is there | Monaco | villages |
|---|---:|---:|
| each wall along the one just before it, not the longest | 0.0 | 0.0 |
| which way it goes and how far beside as two symbols | 0.0 | 0.2 |
| two more bits of the length in its symbol | 0.0 | -0.1 |
| the last corner up to three steps beside its guess, not one | 0.0 | 0.0 |
| buildings in no order of size, each just near the one before | -0.5 | -0.1 |
| codes of as many bits as the chances say, not whole ones | -0.2 | -0.3 |
| codes for each tile that learn as they go, ten houses in a tile | | 1.3 |

**Roofs are told face by face.** A device could make them itself. But the code for it has 65 KB,
and a hipped roof takes 8 microseconds on a house of a village and 51 on an outline of Monaco: 50
and 60 times as long as the mesh of a flat one. What it costs to say them, in bytes more than for a
flat one:

| | on a house of a village | on an outline of Monaco |
|---|---:|---:|
| skillion | 7 | 15 |
| pyramidal | 14 | 78 |
| saltbox | 17 | 27 |
| gabled | 17 | 39 |
| hipped | 21 | 48 |
| gambrel | 33 | 68 |
| half-hipped | 33 | 62 |
| mansard | 47 | 90 |
| round | 116 | 208 |
| dome | 211 | 336 |
| onion | 584 | 675 |

As many as there are of each on the Earth (<https://taginfo.openstreetmap.org/keys/roof:shape>,
December 2026: 7.8 million) they take 0.15 to 0.35 GB, less than half a byte for each building.

**The whole Earth.** 718 million buildings are mapped
(<https://taginfo.openstreetmap.org/keys/building>, December 2026). With 8 bytes for each, as in a
village, they take 6 GB. That is the least, for these houses are made by a program that knows right
angles only: a plain one with four corners takes 9.7 in Monaco, with five 12.6, with six 15.0. With 23
for each, as in Monaco, it would be 17 GB. Something like 10 to 12 GB is a guess (14 to 17 bytes), and
where a tile is found comes on top of it, with 0.1 to 0.25 bytes for each in the container that is
being built. Finished meshes would take 100 GB or 210: 141 bytes for a house in a village, 297 for a
building of Monaco.

## Known flaws

- Two thirds of what there is in Monaco say nothing about their height. They are as high as others
  of their kind are on the Earth, which is a guess: most of them are too low.
- Two buildings that share a wall, but are in different tiles, are up to 4.4 cm apart or in each
  other: each of them is rounded by up to 2.2 cm.
- Walls are upright in the middle of their tile. At its edge the way up is another one: a tower of
  300 m that stands 500 m from the middle leans by 2 cm.
- A tile is flat, as large as on the ellipsoid's surface. Whoever puts it on a mountain has to make
  it larger by the height over the Earth's radius, or the buildings at its edges stand 25 cm beside
  their places at 4,000 m.
- Buildings that are mapped over each other stay in each other.
- A relation that says nothing itself, because the way round it says that it is a building (an old way
  to map yards), is not looked at. So that building has no yard.
- What hangs in the air is taken for the upper floors above a passage. If a tower begins on the roof
  of its nave, nobody has mapped the nave as a part, and the building says how high the tower is, the
  nave is as high as that.
- If two wings are equally high, and only one of them is mapped as a part, the other one looks like the
  block round a tower. If it is more than half of the building, it is as high as others of its kind.
- `roof:levels` has no limit of its own: 200 of them on a house that is 8 m wide make a roof of 700 m. What a map says of the
  whole height is not believed beyond 1,020 m, but nobody looks at a sum.
- Two ways that cross each other all along (two combs of 2,000 corners in one relation) become 500,000 solids, with 482 MB and
  4.6 s of a processor, and 3,000 parts on one outline take 15.6 s. That is the assembler, which nobody waits for in a window.
- A building with `building:levels=0` is in the ground, but a part of it that does not say how high it
  is stands there, as high as a house.
- A way that is an outline in two relations gives what it says to the first of them only.
- `building:levels=5+1` is no number, and is counted as that.
- Parts that are mapped over each other stay in each other. Where they are mapped less exactly than
  their building, thin walls of it stay between them, as high as the lower one beside them. (In
  Monaco 14 of 689 corners of parts are within 1 m of another edge, but not on it.)
- What parts leave of a building has one height, also if it is in several pieces.
- Finding parts needs all buildings of a file in memory: 426 MB for a made-up country of 250,000
  houses, whose map has 11 MB.
- Where a part takes a piece of a house, and one of its corners lies in the middle of a wall, that corner
  goes to a whole step beside the wall. What is left of the house gets a needle along the part's wall
  then, closed and at most a step (3 cm) wide, and two corners too many. Of the 15 buildings of Monaco
  with several solids one has such a needle. Of 4,992 houses of a made-up country with a part in a
  corner, all of them turned some way, 1,614 have one.
- Shapes of which nobody has said how they look are flat, and counted: `many`, `gabled_row`,
  `round_row`, `sawtooth`, `crosspitched` and hundreds of others that are rare. That is one of 100.
- Round and saltbox roofs go over all of the smallest rectangle around the outline, whatever that
  looks like: a house with two wings has one ridge.
- A ridge whose end has its corners cut off, or is round, goes down there in hips, also on a gabled
  house with wings.
- Which end of a `side_hipped` roof is the hipped one is anybody's guess if no direction is said.
- Short walls are not worth much. One of half a metre is 16 steps long, and rounding turns it by up
  to 5 degrees. So the slope above it is off by up to 0.5 m where it is 6 m farther in.
- Which way a face looks is worked out from its rounded corners. Of 83,408 faces on 5,000 houses 63
  were off by more than 5 degrees, 23.5 at worst. They are strips some steps wide, and all but 2 of
  them smaller than 1 m². Faces of more than 5 m² were off by 3.7 degrees at most. (Counted once, by
  a program that is not here.)
- If two things come to a place at nearly the same time, rounding decides which is first, and so
  how the ridges go there.
- An outline with more than 1,000 corners gets no face above every wall.
- A roof with folds is flat instead if they cross two walls that are so near to each other that
  rounding lays them on each other. If the 1,642 of Monaco that have no yard had round roofs, it would
  happen to one: that has a needle 28 m long and at most 9 cm wide. With gambrel ones it would happen
  to five. Of 3,000 that a test makes with needles and slits 10 to 30 cm wide it happens to 283.
- A dome or an onion is a flat roof instead on an outline of which no place sees all walls. Of those
  1,642 as they are 198 can have no dome, and 274 no onion.
- The walls of a round tower are flat, though its dome is not.
- The codes are the same for all of a file. In one with villages and a city both take a little more
  than they would alone.
- Whoever refuses a solid in the middle of a tile loses all that come after it: nobody knows where
  the next one begins.
- What a building is called, what it is for and which material it is made of is not in the file
  ([what could say it](#what-ships)).
