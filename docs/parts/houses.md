# Houses (`atlas_houses`, `houses.rs` in `atlas_engine`, `shaders/house.*`)

Buildings, drawn: walls and roofs that stand on the globe, in the light of the sun, the Moon and the sky.
What they are made of (outlines, heights, roofs, meshes) is [buildings](buildings.md), and what they
hide things with is [depth](depth.md).

```sh
# Out of a map of OpenStreetMap, with whom to thank for it.
cargo run --release -p xtask -- buildings FILE.osm.pbf MAP.houses "© OpenStreetMap contributors, https://www.openstreetmap.org/copyright"
cargo run --release --bin atlas -- --window --buildings MAP.houses --lat 43.7335 --lon 7.4205 --alt 400
```

No buildings come with the program. Whoever has a map makes the file, and the program says whose map it is, though
[not in the picture](#known-flaws).

On a phone the option goes into `debug.atlas` ([android](android.md)) and takes a path too. A place that needs no
permission is [the program's own folder](https://developer.android.com/training/data-storage/app-specific), which
is there once the program has been started: `adb push MAP.houses /sdcard/Android/data/io.github.atlas_maps_app.atlas/files/`.
With that path 11 of the 91 characters are left for other options. Nobody has tried it.

## How a house is drawn

1. **When the file is read** (`atlas_houses::Maker`): the mesh of every building is made
   (`atlas_buildings::Mesh`), and all meshes go into one block of memory for the GPU: 8 bytes for a corner
   (steps to the east, north and up, and which way it looks), and 2 for each of the three numbers of a
   triangle. A tile that has more than 65,535 corners is drawn in pieces.
2. **For a picture** (`Houses::emit`): every tile whose box is not farther than 5 km, not beside the picture and
   not hidden by the Earth as a whole gets one draw, or two if some of its roofs are curved. If there are
   more than 128, the nearest ones. This is also where houses are narrowed to `f32`: where the viewer is in the
   axes of the tile, and what a step along each of them is in the picture. That is worked out in `f64`, with the
   middle of the tile as its origin. So a corner is within 0.2 mm of its place in the tile where the viewer is, and
   within 1 mm at 5 km, wherever on the Earth it is.
3. **The vertex program** gives a corner its place, the light on it, and what the air between it and the viewer
   does to that. What the Earth hides it lifts to where it can be seen (see below).
4. **The fragment program** adds the two and goes through the curve of the output: the same text as in the
   globe's, so that a wall and the ground beside it are parts of one picture.

On a curved roof light goes evenly from corner to corner, all but that of the sun or the Moon. There a corner
says how far it is turned to them, which goes evenly too, and is less than nothing on the other side. So each pixel
knows where their light ends. (If a corner said how much of it there is, it would go on to the next one,
which is up to 40 degrees farther round.)

They stand on the ellipsoid, at height 0, as all else on this globe does. Where somebody asks for
[the ground with a surface](ground.md#beside-other-parts) there are none yet.
Each building stands level, where its first corner is.

**The globe is not touched.** Its program is the same to the last bit, and in every pixel without a house
the picture is, too. A picture in which no house is to be seen is drawn as if there were none.

**Without room** for the images with four samples ([depth](depth.md)) the program says so and goes on without
buildings. The land stays. Key Z asks for them again.

## What is behind the horizon

The globe is drawn behind all houses and writes no depth, so it hides none. (A program that says how far away the
ellipsoid is would have to run before anybody knows what it hides, for every pixel behind every house.)
Whoever stands at the sea and looks at a town 15 km away sees only what is higher than 7.8 m there.

All lines from the viewer that touch the Earth on their way make a cone. What is below it, seen from behind the
horizon, is hidden. For a tile the program takes the plane that touches this cone in the direction of the
tile, worked out in `f64` on the ellipsoid itself: three numbers. A corner below that plane goes up to it.
Seen from the viewer the whole plane is one line, that of the horizon, so walls become shorter from
their foot up, and what is hidden as a whole has no height left and covers no pixel. It costs one product and one
comparison for a corner, no pixel has anything to do with it, and a tile on this side of the horizon has a
plane far below everything.

- **How exact it is.** In the direction of the middle of the tile it is right. Beside that the plane is above the cone,
  by the square of how far beside over the diameter of the Earth: 15 mm at most in a tile of level 14. A building
  10 m high that is 15 km away, one of 828 m at 100 km, and one seen from 1,000 km above are cut where a
  ray in `f64` meets the ellipsoid.
- **What it gets wrong.** A roof that the horizon cuts, between its eaves and its ridge, is drawn as wide there as its
  eaves are, for it is the corners at the eaves that go up. Of a pyramid 20 m wide and 6 m high half of the height is to be
  seen from 13.8 km away, 10 m wide. It is drawn 20 m wide, twice as large. That is 0.02 degrees on each side,
  a third of a pixel in a picture 60 degrees and 1000 pixels wide. The height is right, and flat roofs behind the horizon are
  never seen from above.

As long as houses are drawn up to 5 km only, and nobody looks from lower than 2 m, the horizon is farther away
(5.05 km) than nearly all of them. This is for what comes next, houses that can be seen from farther away.

## Light

`atlas_houses::light` works it out in `f64`, once for a picture, for the place below the viewer:

- **The sun**, through all of the air that is above the ground there, or the part of its disc that is above
  the horizon. By night the Moon, as bright as it is on that night.
- **The sky.** On the ground of this globe there is no light but that of sun and Moon. A wall in the shade
  would be black, so houses get what the sky sends: a table by the height of the sun, worked out from the
  air of `globe.frag` over the whole sky. For a surface it is one number from everywhere, one for how
  far it looks up, one for how far it looks to the side of the sun, and what is bright around the sun
  counts as if it came from the sun itself. This is right within 10% of that light for walls and flat roofs, and
  within 20% for slopes, down to a sun 2 degrees below the horizon. Later in the dusk light comes from a narrow
  strip above the horizon only. Then up to 14% are too much or too little on walls and slopes at 4 degrees below
  it, and up to 27% at 5.2. (Closer to 6 nobody has compared it.)
- **From day to night.** Between 6 and 7 degrees below the horizon the light in the side of the sky where the sun has set
  fades, and the sky comes that the Moon lights. Between 7 and 8 the Moon itself comes. So at no time does the light
  on a wall jump, and at none is there less than none.
- **The ground around**, which gives back what the sun throws on it, in the colour of the land.
- **The air between** the house and the viewer takes some of the light and adds its own, in a closed form for
  the density along the way. The light in it is the same all the way: the mean of what there is between the
  viewer and the ground, where there is much air more of it. That is right within 3% down to a sun 10 degrees
  high (`street.rs`, against small steps).

All walls have one colour, and so have all roofs, until the map's own colours are used.

## Budget

| | |
|---|---|
| no houses, or none in the picture | no call, no byte, no object, the same picture |
| memory on the GPU | 8 bytes a corner, 2 bytes a number: 479,420 for the 1,615 buildings of Monaco |
| a picture | one draw for each tile, one more for its curved roofs; 60 bytes of push constants, and 68 for each draw |
| uploads, memory asked for, objects made in a frame | 0 after the first |
| programs | the globe's once more, one for flat faces, one for curved ones, if there are any |
| `atlas` | 66,256 bytes more, four steps of 16 KB: [what for](app.md#how-large-it-is) |

What the GPU has to do (instructions that run, with air, in HDR10; `programs.rs` holds this table against them):

| | flat faces | curved ones |
|---|---:|---:|
| instructions for a corner | 163 | 165 |
| instructions for a pixel | 37 | 44 |

Compilers for the GPUs of phones say more ([phones](../PHONES.md#what-compilers-say)). On a Mali-G52 it takes 3 cycles
to say where a corner is, 8 for the rest of a corner (10 on a curved roof), and 2.4 to 2.6 for a pixel. The globe's
program takes 43 there by day, with the air [out of a table](atmosphere.md#the-table). For a corner it is memory that takes
longest, not arithmetic.

Monaco from 400 m above it, in 1280 x 720 (`--measure --lat 43.7335 --lon 7.4205 --alt 400`), takes 5 draws with
10,382 triangles more than the same picture without buildings, and 400 bytes of push constants. On the GPU it takes
those meshes and 29,491,200 bytes for the images with four samples, to which a GPU that draws in tiles need not
give any memory. Eight programs are made instead of one before the first picture, because all others are needed once
more for a pass with depth.

## How it is tested

`tests/e2e/tests/street.rs` holds pictures against somebody who stands there (`e2e::eye`, which knows outlines
and roofs and nothing of triangles). There are seven, each on one of the four outputs: from a street, at dusk,
by moonlight and without air in 8 bits, from above in 10, from a roof in HDR10, and from 5 km away in linear
numbers. They show a village with 13 of the 16 shapes of roofs. (No picture of the other three is judged,
`side_half-hipped`, `double_saltbox` and `quadruple_saltbox`, only their meshes: [buildings](buildings.md).) Two
more show a single building from close by, without air: where the light of a low sun ends on a dome, and the
floor of a house on stilts. And one shows what is too large for a tile of level 14, a pier of 2.4 km and a wall of 5,
between small houses. Every one of the four samples of a pixel shows what its ray meets, in light between
a least and a most that are worked out from how exactly a corner and a direction are known. **No pixel may be
outside.** The light itself is held against the sky of the tests, summed up over 960 directions. (SwiftShader
decides beside a sample which surface is the closest one there, [depth](depth.md). For a picture that it has
drawn the eye does the same, up to three quarters of a pixel away. A wall that is seen from its side may be
narrower in the picture than its corners are exact. Then nobody knows how fast its plane goes on there, and the
sample may show the wall or what is behind it. Other drivers have to be right where the sample is.)

`tests/e2e/tests/houses_life.rs`: what they cost, that they are not there when they are not seen (every
word that the driver is told, on all outputs), the order in which all is drawn, frames that do not fit, every
call that fails once, and 160 changes in any order.

What the Earth hides is held against rays that meet the ellipsoid: in pictures (`street.rs`), and for 4,000 places of
viewers and tiles, from 2 m to 2,000 km above the ground (`atlas_houses`).

## Known flaws

- **No shadows.** A house throws none, and stands in full sun behind another one.
- **They appear at once** where their tile comes closer than 5 km, and are as detailed there as from next door. Levels of
  detail are the next step.
- **More than 128 tiles** in 5 km are more than a picture has room for. On level 14 there are up to about 210 all around,
  and about 60 in a picture of 90 degrees.
- **All meshes of a file are made when it is read** and stay in the GPU's memory, up to 64 MB, about 200,000
  buildings. More are refused. They have to come and go with the viewer. The window waits meanwhile: 2 ms
  for Monaco. That grows with [the square of the corners](gate.md#what-exists) that go round one thing, so a file is
  refused, too, if these squares come to more than 8 for each byte of the 64 MB. (Monaco's come to 0.5 for each of its own
  bytes.) The slowest that was tried and gets in takes 2 s on an M1 Pro: five combs of 10,000 corners each, on stilts.
- **The land is coarser than they are.** Its coast is that of a map of 1:10,000,000, so the old town of Monaco stands
  in the sea.
- **Height 0.** They know nothing of the ground's [surface](ground.md), so the houses of a hill stand in a plane, and in Monaco the lower ones
  are not hidden by the rock.
- **The sky does not light the ground** (a flaw of the globe's), only the houses. After sunset they stand in the last light
  on a black ground.
- **What looks down is too bright**: the floor of a house on stilts gets two to fifteen times what the ground gives back, about
  as much as a wall in the shade.
- **The light is that of the place below the viewer.** At 5 km the sun is 0.045 degrees higher or lower. That is up to 3% of its
  light when it is 5 degrees high.
- **Between the corners of a curved roof it is a little too dark.** What it gets there is the light on the mean of the ways that its
  corners look, and the mean of two directions is shorter than either. With 33 degrees from corner to corner, as on a dome of
  three rings, that is 4%, and 10% if the outline turns by nearly 40 degrees as well.
- **The air before a surface is worked out at its corners**, and whatever is between them gets something in between. The
  middle of a roof that is 1 km long, seen from 100 m above it, has the air of 510 m before it: 1.5% too much of
  its blue light is lost, and the air adds as much too much.
- **The air before houses is too bright or too dark while the sun is low.** Its light grows with height then, and dust, which
  sends most of it on, is lower down than air. The program has one light for both: up to 5% of what the air adds
  is wrong at a sun 5 degrees high, 9% at 2, and 14% at half a degree.
- **No light from streets and windows.** At night a town is as dark as the Moon lets it be.
- **Whose map it is stands in the terminal only**, or in a phone's log, and not in the picture, where
  [it has to be shown](../DATA.md#27-notices-word-for-word) with its link: that takes a line of text in a corner of the
  window, which the engine can draw, since it draws names, and the same in a picture that is saved.
- **A program may still be made in flight.** Those for the quality with which a flight begins, and for a rest, are there
  before the first picture. As long as the air comes [out of a table](atmosphere.md#the-table) all qualities have the same.
  Without one, and if the program has chosen another quality meanwhile, the first building in sight needs the globe's once
  more for that one. And of [the Earth in one file](store.md) nothing has been read when they are made. So on a desk the first
  rest with buildings in sight may need one for the land below them.
- **A foot of a wall is up to 1.6 cm above or below the ellipsoid**, because heights are whole steps.
- **Nobody has measured it on a phone.** The corners come out of a storage buffer, and are not described to the
  driver as attributes. A Mali that sorts triangles by tiles reads places before all else, and that may be quicker with
  attributes. Both have to be tried there.
- **Inside a house** nothing of it is seen: walls are drawn from outside only.
