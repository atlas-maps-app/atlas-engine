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
mod edges;
mod faces;
mod file;
mod ground;
mod heights;
mod inside;
mod letters;
mod names;
mod pack;
mod repair;
mod rings;
mod seas;
mod stars;
mod strokes;
mod tiles;
mod union;
mod world;

use atlas_geo::cube::{FACES, Tile};
use atlas_geo::mosaic::{Builder, Corner, Cover, Mosaic, Size};
use atlas_geo::{Areas, Place, WGS84_A, WGS84_B, ecef_to_geodetic};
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

/// Whether the areas hold a place on the unit sphere.
fn holds(inside: &Inside, s: DVec3) -> bool {
    let place = ecef_to_geodetic(s.mul_elem(DVec3::new(WGS84_A, WGS84_A, WGS84_B)));
    let steps = |radians: f64| (radians.to_degrees() * f64::from(Place::DEGREE)).round() as i64;
    inside.any(steps(place.lat), steps(place.lon))
}
