//! Makes the engine's world files out of map data. A developer's tool: what ships is what
//! comes out of it.
//!
//! [`mosaic`] turns areas on a map into tiles of the globe, in these steps:
//!
//! 1. The rings are turned so that the area is on their left, and joined where the map ends
//!    but the land does not: at 180 degrees and at the poles.
//! 2. They are cut where they go from one face of the cube to the next.
//! 3. For every level they are cut at the borders of its tiles. In each tile corners are
//!    left out that nobody would miss at the size at which it is drawn.
//!
//! Neighbours of one level agree about their border to the last step, because it is cut
//! before anything is simplified. Every tile is made from what is in it alone.
//!
//! [`write`] makes a file of them. `atlas_gate::mosaic` reads it.
#![forbid(unsafe_code)]

mod faces;
mod file;
mod inside;
mod rings;
mod tiles;

use atlas_geo::cube::{FACES, Tile};
use atlas_geo::mosaic::{Builder, Corner, Cover, Mosaic, Size};
use atlas_geo::{Areas, Place, WGS84_A, WGS84_B, ecef_to_geodetic};
use atlas_math::DVec3;
pub use file::write;
use inside::Inside;

/// Cuts areas into the tiles of so many levels. A tile has finer ones if there is anything
/// of a real outline in it.
pub fn mosaic(areas: &Areas, levels: u8) -> Result<Mosaic, String> {
    let inside = Inside::new(areas);
    let lines = faces::lines(&rings::rings(areas, &inside)?);
    let mut pieces: Vec<(Tile, Cover, bool, Vec<Vec<Corner>>)> = Vec::new();
    let mut tiles: Vec<Tile> = (0..FACES).map(Tile::whole).collect();
    for level in 0..levels {
        let mut outlines = tiles::cut(&lines, level);
        let mut finer = Vec::new();
        for tile in tiles {
            let real = outlines.contains_key(&tile);
            let mut here = outlines.remove(&tile).unwrap_or_default();
            // Outlines tell what is on their two sides. Without any the tile is the same all
            // over, and any place tells. Not its middle: there are the poles and the meridian
            // where maps end.
            let corner = here.corner_inside().unwrap_or_else(|| holds(&inside, tile.at(0.37, 0.61)));
            let cover = match corner {
                corner if !here.chains.is_empty() => Cover::Part { corner },
                true => Cover::All,
                false => Cover::None,
            };
            let more = real && level + 1 < levels;
            if more {
                finer.extend([0, 1, 2, 3].map(|i| tile.quarter(i)));
            }
            pieces.push((tile, cover, more, std::mem::take(&mut here.chains)));
        }
        if let Some((tile, _)) = outlines.iter().find(|(_, here)| !here.chains.is_empty()) {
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
