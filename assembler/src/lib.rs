//! Makes the engine's world files out of map data. A developer's tool: what ships is what
//! comes out of it.
//!
//! [`mosaic`] turns areas on a map into tiles of the globe, in these steps:
//!
//! 1. The rings are turned so that the area is on their left ([`union`]), and joined where the
//!    map ends but the land does not: at 180 degrees and at the poles.
//! 2. They are cut where they go from one face of the cube to the next.
//! 3. For every level they are cut at the borders of its tiles. In each tile corners are
//!    left out that nobody would miss at the size at which it is drawn.
//!
//! Neighbours of one level agree about their border to the last step, because it is cut
//! before anything is simplified. Every tile is made from what is in it alone.
//!
//! [`write`] makes a file of them. `atlas_gate::mosaic` reads it.
//!
//! Areas that overlap have to become one before that, with [`union`]. [`filled`] and
//! [`up_to_the_end`] repair what does not fit in a map.
//!
//! [`strokes`] does the same for lines, rivers and borders: courses that go on where others end are
//! joined, then cut as outlines are, and those that are to be dashed become dashes before anything
//! is left out. [`write_strokes`] makes a file of them, `atlas_gate::strokes` reads it.
//!
//! [`mosaic_of`] and [`strokes_of`] make what is in one tile alone, out of what touches it and of nothing
//! else. That is the same, to the last corner, as what somebody makes there who makes all of the Earth in this
//! way. [`tiles_near_areas`] and [`tiles_near_lines`] say what has to be known for a tile. (What ships is made by
//! [`mosaic`] and [`strokes`], which want to know everything before they begin.)
//!
//! [`write_world`] puts any number of both into one file, in blocks of which whoever looks at the
//! globe has to read only a few. `atlas_gate::world` reads it.
//!
//! [`heights`] makes a file of the heights of the ground out of a picture of the Earth. It is read by
//! `atlas_gate::Heights`.
//!
//! [`buildings()`] makes solids out of what is a building in OpenStreetMap.
//!
//! [`stars`] makes of what a list says about stars what eyes see of them. [`write_stars`] makes a file
//! of that, `atlas_gate::stars` reads it.
#![forbid(unsafe_code)]

pub mod buildings;
mod cells;
mod curve;
mod edges;
mod faces;
mod file;
mod grid;
mod ground;
mod heights;
mod inside;
mod letters;
mod lines;
mod mosaic;
mod names;
mod pack;
mod repair;
mod rim;
mod rings;
mod seas;
mod sine;
mod stars;
mod strokes;
mod tiles;
mod union;
mod ways;
mod whole;
mod world;

use atlas_geo::cube::{FACES, Tile};
use atlas_geo::mosaic::{Builder, Corner, Cover, Mosaic, Size};
use atlas_geo::strokes::Strokes;
use atlas_geo::{Areas, Lines, Place, WGS84_A, WGS84_B, ecef_to_geodetic};
use atlas_math::DVec3;
pub use buildings::buildings;
pub use edges::Edges;
pub use file::{write, write_letters, write_names, write_stars, write_strokes};
pub use ground::Picture;
pub use heights::{Level, heights};
use inside::Inside;
pub use letters::letters;
pub use names::{Country, Town, names, names_with_seas};
pub use repair::{filled, holes, square_km, up_to_the_end};
pub use seas::{Dry, Sea};
pub use stars::stars;
pub use strokes::{Kind, strokes, strokes_seen};
pub use union::union;
pub use world::{Content, write_world, write_world_for};

/// So many borders of tiles all outlines together may pass on one level. (Those of Natural Earth's
/// finest land pass 8,000 on their last one.)
const BORDERS: u32 = 2_000_000;

/// Cuts areas into the tiles of so many levels. A tile has finer ones if there is anything
/// of a real outline in it. The areas may touch each other, but must not overlap.
pub fn mosaic(areas: &Areas, levels: u8) -> Result<Mosaic, String> {
    let (one, overlap) = union::united(std::slice::from_ref(areas))?;
    if overlap {
        return Err("areas that overlap do not fit together".into());
    }
    let inside = Inside::of(inside::edges(&one));
    let lines = faces::lines(rings::rings(&one)?);
    if tiles::borders(&lines, levels.saturating_sub(1)) > f64::from(BORDERS) {
        return Err(format!("outlines that pass more than {BORDERS} borders of tiles"));
    }
    let mut pieces: Vec<(Tile, Cover, bool, Vec<Vec<Corner>>)> = Vec::new();
    let mut tiles: Vec<Tile> = (0..FACES).map(Tile::whole).collect();
    for level in 0..levels {
        let mut outlines = tiles::cut(&lines, level);
        let mut finer = Vec::new();
        for tile in tiles {
            let here = outlines.remove(&tile).unwrap_or_default();
            let corner = here.corner_inside(tile, |[x, y]| holds(&inside, tile.at(x, y))).map_err(|why| format!("{why} in {tile:?}"))?;
            let cover = match corner {
                corner if !here.drawn.is_empty() => Cover::Part { corner },
                true => Cover::All,
                false => Cover::None,
            };
            let more = !here.real.is_empty() && level + 1 < levels;
            if more {
                finer.extend([0, 1, 2, 3].map(|i| tile.quarter(i)));
            }
            pieces.push((tile, cover, more, here.drawn));
        }
        if let Some((tile, _)) = outlines.iter().find(|(_, here)| !here.drawn.is_empty()) {
            return Err(format!("an outline in {tile:?} that is not in the tile before it"));
        }
        tiles = finer;
    }
    let chains = || pieces.iter().flat_map(|piece| &piece.3);
    let size = Size { pieces: pieces.len(), chains: chains().count(), corners: chains().map(Vec::len).sum() };
    let mut builder = Builder::new(levels, size)?;
    for (tile, cover, more, chains) in &pieces {
        let mut put = || {
            for chain in chains {
                chain.iter().try_for_each(|corner| builder.corner(*corner))?;
                builder.end_chain()?;
            }
            builder.end_piece(*cover, *more)
        };
        put().map_err(|why| format!("{why} in {tile:?}"))?;
    }
    Ok(builder.finish()?)
}

/// What is in one tile, made of all that touches it and of nothing else: the same as somebody makes there
/// who makes the whole Earth, `None`. The areas may overlap. Each has a number of its own, its id, which is
/// the same for everybody, in whatever order he has them.
///
/// Whoever makes one tile has to know what [`tiles_near_areas`] says: all that comes closer to it than a
/// 64th of its side, or than a tile of the last level if that is more, and what holds all of it.
pub fn mosaic_of(tile: Option<Tile>, areas: &Areas, ids: &[u64], levels: u8) -> Result<Mosaic, String> {
    mosaic::made(&union::each(areas, &in_order(ids, areas.len())?)?, tile, levels)
}

/// The same for lines ([`tiles_near_lines`]). Those that are to be dashed are drawn as a whole, and it is
/// said in every tile which ones they are: dashes begin where a line begins, and that may be far away.
pub fn strokes_of(tile: Option<Tile>, lines: &Lines, kinds: &[Option<Kind>], ids: &[u64], levels: u8) -> Result<Strokes, String> {
    lines::made(lines, kinds, &in_order(ids, lines.len())?, tile, levels)
}

/// Which of so many things has the smallest id, and which ones come then.
fn in_order(ids: &[u64], things: usize) -> Result<Vec<usize>, String> {
    if ids.len() != things {
        return Err(format!("{things} things, and ids for {}", ids.len()));
    }
    let mut order: Vec<usize> = (0..things).collect();
    order.sort_unstable_by_key(|i| ids[*i]);
    match order.windows(2).find(|two| ids[two[0]] == ids[two[1]]) {
        Some(two) => Err(format!("two things with the id {}", ids[two[0]])),
        None => Ok(order),
    }
}

/// For each area the tiles of a level for which somebody has to know it, if they are made alone
/// ([`mosaic_of`]) and have finer ones up to so many levels.
pub fn tiles_near_areas(areas: &Areas, level: u8, levels: u8) -> Result<Vec<Vec<Tile>>, String> {
    mosaic::tiles_near(areas, level, levels)
}

/// For each line the tiles of a level for which somebody has to know it, if they are made alone
/// ([`strokes_of`]) and have finer ones up to so many levels.
pub fn tiles_near_lines(lines: &Lines, level: u8, levels: u8) -> Result<Vec<Vec<Tile>>, String> {
    lines::tiles_near(lines, level, levels)
}

/// Whether the areas hold a place on the unit sphere.
fn holds(inside: &Inside, s: DVec3) -> bool {
    let place = ecef_to_geodetic(s.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B)));
    let steps = |radians: f64| (radians.to_degrees() * f64::from(Place::DEGREE)).round() as i64;
    inside.any(steps(place.lat), steps(place.lon))
}
