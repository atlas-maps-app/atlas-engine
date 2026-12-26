# Roadmap

Small increments. Each one ends green, documented, reviewed, and adds
edge-to-edge tests that stay forever. They land one at a time, none before the one
before it is established. Parts that have nothing to do with each other may be built
side by side until then. Order within a later phase may change when
measurements say so; the rules in `CLAUDE.md` do not.

Legend: ✅ established (tests in the ledger) · ▶ next · ◻ planned

## Phase A: foundation

1. ✅ **Globe foundation.** Zero-dependency workspace; hand-written Vulkan ABI
   verified against the C header; run-time loader; counted GPU objects; frame
   builder with fixed packets; exact WGS84 ellipsoid by ray casting;
   graticule; single-scattering atmosphere with quality tiers; SDR / HDR10 /
   linear output; 6-DoF fly camera (logic); measure mode and budgets;
   adaptive tier controller (logic); independent f64 reference; ledger.
2. **Window and presentation**, in two steps.
   - 2a ✅ **Presentation.** Surface and swapchain, two frames in flight,
     rebuild on resize / suboptimal / out-of-date, capture on request,
     deferred pipeline destruction, surface format choice including HDR10
     and scRGB. Established on a headless surface
     (`docs/parts/present.md`).
   - 2b ✅ **Window and fly controls on macOS.** Cocoa through the
     Objective-C runtime; keyboard, mouse and trackpad; adaptive tiers driven
     by GPU timestamps; a frame is drawn only when it would differ from the
     one on show (`docs/parts/window.md`). Tests post scripted input through
     the system's event queue.
   - 2c ✅ **An application bundle** that carries its own driver, enters it
     without a loader and opens no other (`docs/DRIVERS.md`).
   - 2d ▶ **On a real GPU.** KosmicKrisp from the bundle, first numbers from
     Apple silicon. Needs a physical Mac. (The validation layer watches the tests
     already, with the CPU driver behind it: `docs/TESTING.md`.)
   - 2e ▶ **Android.** The program in an activity without Java or Gradle: its
     window coming and going, the flight that goes on when it is made anew,
     touch, pictures drawn turned, maps out of the package, the package itself
     (`docs/parts/android.md`). Established against a stand-in for Android.
     Two phones have run it, and what their logs said is mended by reckoning
     alone (`docs/PHONES.md`, "What the first phone said"). Next their word on
     the mends, and numbers from Mali and Adreno, for which the program
     flies and measures by itself, and what the controller of the
     resolution does there (`docs/parts/pace.md`), which has met computed phones only.
3. **Sky done properly**, in steps.
   - 3a ✅ **Aurora.** Emissive curtains on the auroral oval, driven by a Kp
     index, integrated in closed form between samples; exposure that adapts to
     the light (`docs/parts/aurora.md`).
   - 3b ◻ **Atmosphere from tables.** There is: a formula for how deep the air is on the way to the sun; the air of a
     picture out of a small table, with rows and columns of its own; random walks as the judge of light that turns more than once
     (`docs/parts/atmosphere.md`). Next: that light in the tables, and the light that the sky gives the ground.
     *Adoption rule:* it was to ship only on devices where it measures faster. The table is what every device starts with now, for it
     wins by counting in every picture of more than 2,000 to 13,500 pixels, and by the compilers for phones that could be asked.
     What a pass as small as that costs a phone is not known. A phone that measures the march faster gets the march:
     `Features::AIR_TABLE` is the switch.
   - 3c ✅ **Sun, Moon, stars and planets.** The disc of the sun (`docs/parts/sun.md`), the Moon
     with its phases and its light on ground and air (`docs/parts/moon.md`), the planets as points of
     light with their glare (`docs/parts/planets.md`), and all stars that eyes can see
     (`docs/parts/stars.md`): by night they are what gives a sense of direction.
   - 3d ◻ **Pipelines compiled in the background**, so that the first aurora, or
     the first use of a tier, is not a hitch. Planned and measured; it waits for a
     phone's word that it hides something
     (`docs/parts/gpu.md`, "Measured and not taken yet").
   - 3e ✅ **Dithering.** Slow gradients without bands in 8 and 10 bit
     (`docs/parts/output.md`).

## Phase B: data and 2D

4. **The gate (`atlas_gate`).** The single crate through which foreign bytes
   enter and requests leave (`docs/parts/gate.md`), in steps.
   - 4a ✅ **Decompression** (DEFLATE, zlib) with limits, held against the
     original.
   - 4b ✅ **First shapes.** One file out of a ZIP archive; areas out of a
     shapefile (the format of Natural Earth's land) as places the engine can
     rely on. Held against files the tests write, and Natural Earth's land.
   - 4c ✅ **OpenStreetMap.** PBF blocks: nodes, ways, relations and their tags,
     in order, in memory that is used again. Held against files the tests write; one
     real one, Monaco, was read during development.
   - 4d **Requests** (`docs/parts/ask.md`), in steps. Nothing is sent before the last one, and nothing unless somebody has turned it on.
     - 4d1 ✅ **What may leave the program**, as a type that cannot say anything else, with a test
       that writes out all of it. The first is for the Kp index, which moves the aurora; an answer
       that somebody has fetched themselves is shown.
     - 4d2 ✅ **What comes back**: a reader for HTTP in the gate, which mends nothing and has limits.
     - 4d3 ✅ **When**: a thread of its own, how often, what is kept on the disk. Tested with servers
       that are functions.
     - 4d4 ✅ **The connection** itself, by what the system has for it, on a Mac: tried with servers
       on the same machine, behind a fence.
     - 4d5 ▶ **The first request**, if somebody switches it on. Done: `atlas --live kp`, off without that,
       with servers on the same machine, and [a package for phones](parts/internet.md) with a switch for
       it. To come: the first question to the real one, looked at closely.
5. **World container.** A custom, seekable, compressed container for the tiles
   that 6a introduced, designed against the 100 GB whole-Earth budget (see below), from
   which only what is in view is in memory (`docs/parts/store.md`), in steps.
   - 5a ✅ **The file.** Layers in blocks that are read, checked and unpacked on their own, each
     corner told from what the coarser level says already: 37% of the bytes. Its reader, its
     writer, and a command that makes one file of the five with areas and lines, proved
     corner for corner, and that every block fits into the same place in the GPU's memory.
   - 5b ✅ **What is in view, in memory.** Which blocks to read, in which order, and which to
     give up, in memory that is taken once. It opens no file and knows no GPU. What is best first, how much
     of it at a time and in how much room is judged by flights that anybody can repeat.
   - 5c ✅ **Drawn from blocks.** Corners that come and go on the GPU, in slots of the same size,
     and a coarser tile where the finer one is missing: the same picture as from the whole files, once
     all of it is there.
   - 5d ✅ **The program reads it** (`atlas --world`), on a thread of its own: a first picture that waits for
     all that is in it, something coarser for whoever flies until a block is there, and a file that may go
     bad and be good again.
   - 5e ◻ **It ships** in place of the five files, and what will soon be in view is asked for before it is.
6. **2D vector layers**, in steps.
   - 6a ✅ **Areas in tiles.** The globe as the six faces of a cube, quartered; an
     assembler that cuts areas into them for every level of detail; a file for them, and
     the land of the Earth in it (`docs/parts/assembler.md`).
   - 6b ✅ **Land on the globe.** Its outlines are counted in a stencil and become a mask
     that the globe's program reads in the same pass, so each pixel is lit once. Measured
     against looking up in the globe's program itself on which side of the coast a pixel
     is, and to be measured again on the first GPU (`docs/parts/land.md`).
   - 6c ✅ **Lakes and ice on the land.** Three layers for which the same tiles are chosen
     and that are counted in the same stencil, each with a switch of its own; measured against two
     other ways to draw several kinds of area (`docs/parts/land.md`).
   - 6d ✅ **Lines on the ellipsoid.** Rivers and borders, as wide as they should be on the
     screen, with smooth edges, growing out of nothing as somebody comes closer. One triangle
     for every edge, in a part of the pass of its own; measured against six other ways, and to
     be measured again on the first GPU (`docs/parts/lines.md`).
   - 6e ✅ **Names of countries and towns**, chosen anew for every frame from the view alone: none
     in the way of another, and none that comes or goes at once (`docs/parts/names.md`).
   - 6f ▶ **Many layers.** Done: names of oceans, seas, bays and straits (`docs/parts/names.md`),
     and roads as plain lines, out of a file that does not ship yet (`docs/parts/roads.md`). To
     come: roads with edges, ferries, more kinds of area, names of rivers and mountains, styling, a
     switch for each layer. Base data: OpenStreetMap via Overture / Overpass extracts, ingested
     offline through the gate.
7. **Text**, in steps.
   - 7a ✅ **Latin letters.** Outlines out of a TrueType file, through the gate; from them images of
     how far it is to the edge of the ink, for every size and every place between two pixels;
     measured against images in the size of the screen and against the exact area, and to be
     measured again on the first GPU (`docs/parts/names.md`).
   - 7b ◻ **Other scripts**: letters that join, that stand on top of each other, or run from right
     to left, and names in the languages of the people who live there.

## Phase C: 3D world

8. **Terrain**, in steps.
   - 8a ✅ **Heights in tiles.** The ground of the whole Earth with the floor of the sea, out of
     NOAA's ETOPO 2022: on the tiles of 6a without cracks, every level an average of the next finer
     one, each height within a promised error, read tile by tile (`docs/parts/heights.md`).
   - 8b ✅ **Relief.** Light and shadow on the map as it is, out of one image of slopes on the faces of
     a cube, which a pixel reads once, or four times from close by: from the upper left, as maps have it,
     and weaker on the floor of the sea than on land. To be measured on the first GPU
     (`docs/parts/relief.md`).
   - 8c ▶ **A surface.** The same tiles as ground that is really there, with depth, which buildings need as
     well. There so far, and off unless somebody asks for it: cells of 12.5 km for the whole globe and finer ones for
     parts of it, chosen piece by piece for what is in the picture, with closed borders between all of them, held
     against an eye in 64 bits, and green, rock or snow by how high and how steep it is (`docs/parts/ground.md`).
     Missing: the map on top of it, buildings on it, shadows.
   - 8d ◻ **Over the ellipsoid.** The geoid EGM2008, of which up to 106 m are missing.
   - 8e ▶ **Finer ones.** What makes one ground out of several maps is there: Copernicus GLO-30 with cells of 30 m, and
     in it surveys with cells of 2 m, swisstopo's swissALTI3D and ArcticDEM so far (`docs/parts/heights.md`). Missing: the
     whole Earth in the world container, and more national surveys where licensed.
9. ▶ **Buildings and roads (the streets.gl port).** Assessed in
   `docs/port/streets-gl.md`: a partial port. Its OSM tag rules and geometry
   builders (roofs, walls, road intersections, power lines) are rewritten in
   Rust on the globe; its flat Mercator world, desktop deferred renderer,
   elevation service, skeleton library and assets are not taken. Nine
   sub-increments from footprint prisms to far levels of detail, with its
   known problems (buildings on slopes, bridges, tunnels, building parts) as
   acceptance tests.
   - 9a ✅ **The geometry of buildings** (`docs/parts/buildings.md`): prisms, building parts,
     roofs of all shapes that are often mapped, and a file with 23 bytes for a
     building of Monaco and 8 for a house in a village.
   - 9b ✅ **Buildings that stand on the globe** (`docs/parts/houses.md`): those of one file, up to 5 km
     away, in the light of sun, Moon and sky, behind each other by a depth buffer that is there only
     while there is one in the picture (`docs/parts/depth.md`).
   - 9c ◻ **From afar and from close by.** Levels of detail, tiles that come and go with the viewer,
     what a phone says to all this, colours from the map, windows, shadows.
   - 9d ◻ **On the ground**, once that has a surface (8c), and roads.
   - 9e ◻ **Gables for houses that say nothing.** Measured against 405 surveyed ones
     ([how](parts/buildings.md#against-surveyed-houses)): their walls are right today, and their roofs are missing.
     First a short way to write a plain gable down, or a country's file becomes twice as large.
10. ◻ **Lighting for mobile.** Forward+ or subpass-deferred (input
    attachments keep the G-buffer on-tile), cascaded shadows, measured
    against simpler options per device tier.
11. ◻ **Water, vegetation, land cover.** Water surfaces and sea level /
    flood scenarios, instanced trees and forests from land-cover data,
    ecosystems and climate layers, sun and wind by season. (The colours of what
    covers the ground are there, out of [a file](parts/cover.md) that does not ship yet.)
12. ◻ **Interiors and transparency**, building entry, see-through.
13. ◻ **Below the surface.** Crust, plates, mantle, core as layers; robust
    geodesy near the centre.

## Phase D: the living world

14. ◻ **Live layers.** Aircraft (ADS-B), ships (AIS), trains and buses
    (GTFS-realtime), storms; all through the gate; follow-a-vehicle camera.
15. **World assembler.** The Earth split into independently buildable
    areas; each gathers all sources, reconciles them and writes container
    tiles; region-specific model sets (authored in Blender or procedural);
    surveyed photogrammetry/LiDAR cities where available and current.
    - 15a ✅ **A tile is made of what touches it.** Areas and lines in one tile, and in all that are
      finer there, are the same to the last corner whether they are made alone or with the whole Earth,
      on any machine (`docs/parts/assembler.md`). What ships is made so, too.
    - 15b ◻ **The rest of it.** Things gathered by the tiles that need them, blocks for one tile in a
      file of their own, dashes that the engine makes, areas made again when something there has changed.
16. ◻ **Space.** Planets and moons around the same camera and precision
    scheme.

## Cross-cutting, scheduled when measurements call for them

- GPU sub-allocator, lazily allocated transient attachments, pipeline cache,
  on-screen measure overlay.
- Real-device runs (Mali, Adreno, PowerVR, Apple) in the test matrix, under the
  validation layer too, with the part of it that watches programs on the GPU.
- A pure-Rust SPIR-V emitter to replace the GLSL + `glslc` dev step, so
  shader permutations are generated in-process.
- macOS/iOS bundle with the Vulkan loader and KosmicKrisp.

## Not planned yet

What a map is used for besides looking at it, and what a program owes the people who use it. None of this
has a step above. It is here so that nobody takes it for forgotten, or for promised.

- **Marking a place**, and coming back to it. A mark could be drawn as a name is, out of the same image of
  letters. Where it is kept, and that it never leaves the device unasked, has to be thought about first.
- **What is under a finger.** Which place on the Earth a pixel shows can be calculated exactly
  (`atlas_geo::ray_ellipsoid`). What is there cannot be said yet: the tiles hold shapes without names. It
  belongs after the layers of 6f, which have to bring them.
- **One's own data on the map**: a track, a list of places, an area. It would come through the gate as all
  else does, with limits. Lines and areas are cut into tiles by the assembler, which does not ship; for
  something small the program could do without.
- **Memory that the system wants back.** A phone asks for it all the time, and ends programs that give none. Some
  parts can be given up whole today (`Engine::set_land(None)`), and what is in view will be read into a
  fixed amount of memory (5c). To answer when the system asks belongs to 2e.
- **Text for people who see badly**: letters as large as somebody has set them for the whole system, more
  contrast, colours that can be told apart by those who see fewer of them, and a voice that reads what is in
  view. Letters can be drawn in every size; what a picture has room for is chosen from their size as it is.
  It belongs to 6f, where the map gets styles, and to 7b.
- **Finding a place by its name, and a way from here to there.** The first could be done with the names
  that are there. The second needs roads, and is a program of its own.

## The 100 GB budget

The whole Earth within 100 GB is a target to design against, not a claim.
[The data of the world](DATA.md#3-the-budget-of-100-gb) has it layer by layer, and says of each number
whether it was measured, scaled up from a small piece, or guessed. As far as we know today the base
takes 56 to 82 GB, without the tags of OpenStreetMap, which nobody has measured yet, and without
models, textures and letters. With the 1.8 billion outlines of buildings that OpenStreetMap does not
have it would be 79 to 105 GB. So these are meant to be packages by region from the start.

Dense LiDAR ("as fine as possible") for the whole planet does not fit in
100 GB at any honest quality; it will be an optional, regional, streamed
layer on top of the 100 GB base.
[Photos taken from the air](parts/photos.md) do not count towards the 100 GB of the whole Earth either (decided on 25 December 2026).

The [container](parts/store.md) exists, and the far map in it is measured. How the shapes of
OpenStreetMap were scaled from one small city, and what that cannot say, is written there. Every other
number must be replaced by a measurement as its layer is made.
