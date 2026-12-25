# streets.gl as the first 3D-world reference

Status: **the port has begun** (roadmap increment 9): of the order below, steps 1 to 4 are
there as geometry (`docs/parts/buildings.md`), and the engine draws it (`docs/parts/houses.md`).
Studied on 2026-12-21 from the public repositories, by a research agent that
read the sources and issue threads. No code of streets.gl is in this
repository. Rules that follow it are written anew and name the file they follow; its
licence is in `streets-gl-LICENSE.txt`. Items the study could not confirm are listed at the end.

- Renderer and world: <https://github.com/StrandedKitty/streets-gl> (branch `dev`)
- Tile generator: <https://github.com/StrandedKitty/planetiler> ("Streets GL Edition")
- Roof skeletons: <https://github.com/StrandedKitty/straight-skeleton>

## Verdict

**Not a good candidate for a whole port. A good candidate for a partial one.**

streets.gl contains two things of very different value to this engine:

| part | value here | why |
|------|-----------|-----|
| The **rules**: how OSM tags become buildings, roofs, roads, fences, trees | high | Years of tag handling and defaults, MIT licensed, independent of the renderer |
| The **geometry builders**: roofs, walls, road intersections, power lines | high | Plain algorithms on polygons; they translate to Rust directly |
| The **world model**: flat Web Mercator, one zoom level, 4 km view distance | none | This engine is an exact globe from orbit to the ground; a flat world cannot be extended into it |
| The **renderer**: WebGL2 deferred, six render targets, RGBA32F HDR and TAA history | none on mobile | Its own README asks for "a modern discrete GPU"; the frame is the opposite of what a tile-based mobile GPU wants |
| The **data services**: Esri elevation, tiles.streets.gl | none | Elevation terms forbid offline export; the tile service is stale and fragile |
| The **assets**: 19 models, about 170 textures | none | No licence stated; models point to a game's workshop items |

So the port is: **take the rules and the builders, rewrite them in Rust on the
globe, and build everything around them new.** The result should fix the
problems streets.gl is known for (list below) instead of inheriting them.

## What streets.gl is

- TypeScript and WebGL2, MIT licence. Last commit 2025-08-21; about 100 open
  issues; an open request for maintainers; served map data reported stale.
  Treat as unmaintained.
- A flat world in Web Mercator metres (x, z on the plane, y up, no
  curvature). Building heights are multiplied by the Mercator scale factor to
  keep proportions.
- One data zoom level (16, tiles of about 611 m) for all 3D features, at most
  150 tiles loaded, camera distance capped at 4000 m. No level of detail for
  features.
- Geometry is generated in the browser, in up to four Web Workers, one tile
  per worker.
- Terrain: six flat clipmap rings sampling height textures on the GPU.
- The atmosphere is the only spherical part.

### Data it uses, and whether this engine can

| source | what | usable here |
|--------|------|-------------|
| Own vector tiles (planetiler fork, Apache-2.0) from planet OSM + OSM water polygons | Mapbox Vector Tile protobufs with layers `point, highways, barriers, powerLines, natural, water, common, buildings`; buildings embedded whole in every tile they touch; precomputed minimum-area rectangle and pole of inaccessibility per polygon | The **schema ideas** yes (whole buildings per tile, precomputed rectangle and pole). The files no: this engine has its own container (increment 5). Whole planet is reported as about 220 GB, more than twice this engine's budget for everything |
| Esri Terrain3D elevation (LERC tiles) | Heights | **No.** Esri licence; the service is not meant for exporting tiles for offline use |
| tiles.streets.gl vehicle endpoint | Aircraft positions | No. Not a public data source; the feature is switched off upstream |
| Nominatim, tile.openstreetmap.org | Search, 2D raster mode | Not needed; both have usage policies that exclude bulk use |

### Third-party code inside it

| dependency | role | note |
|------------|------|------|
| `straight-skeleton` 2+ | Hipped, gabled, mansard, gambrel roofs | A WebAssembly build of CGAL's `Straight_skeleton_2` plus Boost, GMP, MPFR. CGAL packages of that kind are normally GPL; the MIT label on the wrapper probably does not cover the binary. The GPL is no obstacle since this engine is GPL 3 itself, but a C++ binary is (rule 1). **Not used**, and not needed: see "Redesign" |
| earcut, polybooljs, polylabel, rbush, simplify-js, pbf | Triangulation, polygon boolean operations, label point, spatial index, simplification, protobuf | Small algorithms; each gets an own Rust implementation where needed (rule 1: no dependencies) |
| lerc (WebAssembly) | Esri elevation decoding | Dropped with the Esri source |

## What to take

Rewritten in Rust, not transliterated, each with tests against hand-checked
geometry. The streets.gl MIT notice is kept for these parts when the port
starts.

1. **Tag rules** ("qualifiers", `vector/qualifiers/factories/*/helpers/*`):
   roof, facade and path parameters; building height and level defaults;
   feature classes (`descriptors.ts`).
2. **Roof builders** (`tile3d/builders/roofs/`): flat, gabled, hipped,
   gambrel, pyramidal, onion, dome, round, skillion, mansard, saltbox,
   quadruple saltbox. Oriented roofs from the minimum-area rectangle;
   `splitPolygon`; curved roofs.
3. **Walls and facades** (`WallsBuilder`, `Tile3DExtrudedGeometryBuilder`):
   extrusion, window layout, texture coordinates.
4. **Roads** (`RoadBuilder`, `road-graph/`): road graph, intersection
   polygons, lane-marking coordinates from lane counts.
5. **Power lines** (`PowerlineGraph`, `WireGroupBuilder`), fences and walls.
6. **Building parts** (`VectorBuildingOutlinesCleaner`): removing an outline
   that its parts cover.
7. **Vegetation scatter** (`populateWithPoints`) for forests and shrubs.
8. **Precomputation in the tile build** (planetiler profile): minimum-area
   rectangle, pole of inaccessibility, underground filtering rules.
9. **Cascaded shadow split logic** and the **Hillaire atmosphere LUT maths**,
   as references to measure against (increments 10 and 3).

## What to redesign

| streets.gl | here | reason |
|-----------|------|--------|
| Flat Web Mercator, heights scaled by the Mercator factor | Geometry built in the local tangent frame (east, north, up) of a tile anchor on the WGS84 ellipsoid, in real metres; world placement in f64 ECEF | A globe; true proportions everywhere; no polar distortion |
| One zoom level, no level of detail, 4 km view | A tile pyramid with simplified far levels (footprint prisms, then merged blocks), so a city is visible from the air and from orbit | "Fly around in every angle" from space to street |
| Geometry generated on the device for every tile, every visit | Generated once by the world assembler and stored compact; the device decodes into GPU buffers. An on-device path stays possible for live edits | Low-end phones should not run polygon booleans and skeletons while flying; also what makes a 100 GB world possible |
| Each building part gets its own terrain offset | One base height per building or building relation | Fixes broken buildings on slopes (their issue 58), floating and sinking buildings |
| Ground geometry clipped on the CPU against the terrain triangle grid | Measured choice between draping in the vertex stage from the terrain height data and a decal pass | CPU clipping per tile is expensive and tied to one terrain resolution |
| Flat clipmap rings, Esri heights | Globe-aware terrain from open elevation data (increment 8) | Licence, globe |
| CGAL straight skeleton in WebAssembly | Own straight skeleton in Rust, f64, with a robust fallback (hipped falls back to pyramidal or flat when the skeleton fails a validity check) | No dependencies (rule 1); their version 1 was a pure implementation that was faster but less robust, so robustness is the thing to test |
| Deferred shading, six render targets + depth, RGBA32F HDR, full-resolution TAA history, SSAO, SSR, DoF | One render pass; either forward+ or a small G-buffer kept on-tile through subpass inputs (at most 128 bits per pixel); 16-bit float or 10/11-bit HDR; chosen by measurement on mobile GPUs | Tile memory and bandwidth on mobile; each extra full-screen target is paid on every frame |
| 3 shadow cascades at 2048 or 4096, 32-bit depth | 1 or 2 cascades, 16-bit depth, sized by measurement, off by default on the lowest tier | Same |
| Bitmap font atlas (about 3 MB) | Own glyph pipeline (increment 7) | Size and sharpness |
| PNG textures, no licence | Own or openly licensed materials in GPU-compressed formats (ASTC, ETC2) | Licence; memory |
| Game-derived models | Own models (procedural or authored) per region | Licence |

## Licence of ported code

streets.gl is MIT, which may be part of a GPL 3 program as long as its notice
stays. A ported file names the upstream file it comes from and keeps the
upstream copyright notice.

## What to drop

The React interface, the render-graph viewer, the WebGL wrapper and worker
messaging, the unused Overpass and Mapbox providers, screen-space reflections
and depth of field, the Esri fetcher, the vehicle endpoint, every model and
texture.

## Problems streets.gl is known for, as acceptance tests for the rewrite

The port is established when each of these has an edge-to-edge test:

| their issue | what goes wrong there | test here |
|-------------|----------------------|-----------|
| 58, 35, 94 | Buildings break on slopes, float, sink into water | A multi-part building on a slope keeps its parts aligned; no part base above ground or below water |
| 136, 71 | No bridges; road layers ignored | A way with `bridge=yes` and `layer=1` is rendered above the way it crosses |
| 41 | No tunnels through buildings | A `tunnel=building_passage` way leaves an opening |
| 98, 144 | Building parts do not inherit tags; `min_level` ignored | Parts inherit; a part with `min_level` starts at the right height |
| 26, 15, 178 | Roof shapes missing: side-hipped, half-hipped, round row | Each shape produces a closed, correctly oriented mesh |
| 158, 124, 153, 111, 87 | Gabled roofs turn into hipped; wrong normals; roof height logic | Shape-specific checks on ridge direction, normals and heights |
| 77 | Lane markings and driving side | Markings follow `lanes` and the country's driving side |
| 3 | Building pieces that are not parts | Relations and multipolygons with holes produce watertight meshes |
| 171, 70, 37, 197 | Heavy memory use, long loads | Budgets: bytes per building, tiles per frame, zero steady-state allocations (rule 7) |

## Order of the port (sub-increments of increment 9)

Each is small, tested on its own, and needs increments 4 to 8 first (gate,
container, 2D vectors, terrain).

1. Footprint prisms with heights from tags (flat roofs), tile-local frame,
   one base height per building.
2. Building parts and outline cleaning.
3. Roofs that need no skeleton: skillion, gabled and round on the
   minimum-area rectangle, pyramidal, dome, onion.
4. Straight skeleton; hipped, mansard, gambrel; fallbacks.
5. Facades: window layout, materials.
6. Roads: surfaces, intersections, markings.
7. Bridges, tunnels, underpasses, layers (new; not in streets.gl).
8. Fences, walls, power lines, street furniture, trees.
9. Far levels of detail for all of the above.

## Reading order in the streets.gl source

1. `src/app/Config.ts`: tile size, endpoints, constants, settings.
2. `src/lib/tile-processing/tile3d/providers/Tile3DFromVectorProvider.ts`: the per-tile pipeline.
3. `src/lib/tile-processing/vector/providers/PBFVectorFeatureProvider.ts`, `pbf/PBFTileDecoder.ts`: tile decoding and attribute schema.
4. `src/lib/tile-processing/vector/qualifiers/factories/vector-tile/*`, `helpers/*`, `descriptors.ts`: the tag rules.
5. `src/lib/tile-processing/tile3d/handlers/VectorAreaHandler.ts`, `VectorPolylineHandler.ts`: buildings, land cover, roads, fences.
6. `src/lib/tile-processing/tile3d/builders/`: `Tile3DMultipolygon.ts`, `roofs/`, `WallsBuilder.ts`, `Tile3DExtrudedGeometryBuilder.ts`, `RoadBuilder.ts`, `GeometryGroundProjector.ts`.
7. `src/lib/road-graph/IntersectionPolygonBuilder.ts`.
8. `src/lib/tile-processing/vector/VectorBuildingOutlinesCleaner.ts`.
9. `src/lib/tile-processing/tile3d/buffers/Tile3DFeaturesToBuffersConverter.ts`: vertex layouts.
10. `src/app/render/PassManager.ts` and `render/passes/*`: what the frame costs.
11. planetiler fork: `StreetsProfile.java`, `StreetsUtils.java`: tile schema and filters.

## Not verified

- The licence of CGAL as it applies to that particular WebAssembly build
  (stated from general knowledge of CGAL, not from the repository).
- Provenance and licence of the textures, the star map and the font.
- Terms of the tiles.streets.gl server and its vehicle feed.
- Performance on any mobile GPU: the repository has no measurements.
- Dates, issue numbers and counts above were read once on the day of the
  study and not rechecked.
