//! Makes the engine's world files out of map data. A developer's tool: what ships is what
//! comes out of it.
//!
//! [`mosaic`] turns areas on a map into tiles of the globe, in these steps:
//!
//! 1. The areas become one, with what lies in it on the left of its rings ([`union`]).
//! 2. The rings go on the globe and are cut where they go from one face of the cube to the next. From
//!    there on all places are whole numbers.
//! 3. They are cut at the borders of the tiles of the last level. In each of these it is worked out
//!    what is inside, and the outlines of that are joined from tile to tile.
//! 4. For every level they are cut where they come to another tile. In each tile corners are left out
//!    that nobody would miss at the size at which it is drawn.
//!
//! A tile is made of what touches it, and of nothing else. So [`mosaic_of`] makes the same one alone, out
//! of areas that need not be one before. [`tiles_near_areas`] says what it has to know for that.
//! Neighbours agree about their border to the last step, whoever makes them.
//!
//! [`write`] makes a file of them. `atlas_gate::mosaic` reads it.
//!
//! Areas that overlap have to become one before [`mosaic`]. [`filled`] and [`up_to_the_end`] repair what
//! does not fit in a map.
//!
//! [`strokes`] and [`strokes_of`] do the same for lines, rivers and borders: courses that go on where
//! others end are joined, then cut as outlines are, and those that are to be dashed become dashes before
//! anything is left out. [`write_strokes`] makes a file of them, `atlas_gate::strokes` reads it.
//!
//! [`write_world`] puts any number of both into one file, in blocks of which whoever looks at the
//! globe has to read only a few. `atlas_gate::world` reads it.
//!
//! [`heights`] makes a file of the heights of the ground out of a picture of the Earth. It is read by
//! `atlas_gate::Heights`. [`heights_of_a_part`] makes one of finer heights of a part of it. [`to_plane`] says where a place is on the
//! planes in which surveys are made, [`from_plane`] which place is there.
//!
//! [`cover()`] makes a file of what covers the ground out of a map with a class in every cell. It is read by
//! `atlas_gate::Cover`.
//!
//! [`photos()`] makes a file of photos of the ground. It is read by `atlas_gate::Photos`.
//!
//! [`buildings()`] makes solids out of what is a building in OpenStreetMap.
//!
//! [`stars`] makes of what a list says about stars what eyes see of them. [`write_stars`] makes a file
//! of that, `atlas_gate::stars` reads it.
#![forbid(unsafe_code)]

pub mod buildings;
mod cells;
mod code;
mod cover;
mod curve;
mod edges;
mod faces;
mod file;
mod grid;
mod ground;
mod heights;
mod inside;
mod letters;
mod mosaic;
mod names;
mod pack;
mod part;
mod photos;
mod planes;
mod repair;
mod rim;
mod rings;
mod seas;
mod sine;
mod stars;
mod strokes;
mod surveys;
mod tiles;
mod union;
mod ways;
mod whole;
mod world;

use atlas_geo::cube::Tile;
use atlas_geo::mosaic::Mosaic;
use atlas_geo::strokes::{Strokes, seen_from};
use atlas_geo::{Areas, Lines};
pub use buildings::buildings;
pub use cover::{ClassMap, CoverLevel, Extract, LEAST, Left, Shapes, Sheet, Within, cover};
pub use edges::Edges;
pub use file::{write, write_letters, write_names, write_stars, write_strokes};
pub use ground::Picture;
pub use heights::{Level, heights};
pub use letters::letters;
pub use names::{Country, Town, names, names_with_seas};
pub use part::{Around, Cutout, heights_of_a_part, heights_of_surveys};
pub use photos::{NOTHING, PhotoAbout, PhotoLevel, PhotoSources, photos};
pub use planes::{from_plane, to_plane};
pub use repair::{filled, holes, square_km, up_to_the_end};
pub use seas::{Dry, Sea};
pub use stars::stars;
pub use strokes::{Kind, Seen};
pub use surveys::{Piece, Rectangle, Survey};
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
    mosaic::made(&one, None, levels)
}

/// Cuts lines into the tiles of so many levels. A tile has finer ones if there is anything of a
/// line in it. `kinds` says for each line how it is drawn, or that it is not.
///
/// In a tile that has finer ones are only those lines that can be seen in it, however large it is
/// drawn before they take its place. On the last level are all, but for what is there no longer than
/// a step.
pub fn strokes(lines: &Lines, kinds: &[Option<Kind>], levels: u8) -> Result<Strokes, String> {
    strokes_seen(lines, kinds, levels, seen_from)
}

/// The same for lines whose ranks say in another way from when on they are seen: roads
/// (`atlas_geo::strokes::road_seen_from`). `seen_from` gives no more for a rank than for the one before it,
/// and always what `atlas_geo::strokes::seen_from` gives for some rank.
pub fn strokes_seen(lines: &Lines, kinds: &[Option<Kind>], levels: u8, seen_from: Seen) -> Result<Strokes, String> {
    strokes::made(lines, kinds, &(0..lines.len()).collect::<Vec<_>>(), None, levels, true, seen_from)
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
/// `seen_from` is as in [`strokes_seen`].
pub fn strokes_of(
    tile: Option<Tile>,
    lines: &Lines,
    kinds: &[Option<Kind>],
    ids: &[u64],
    levels: u8,
    seen_from: Seen,
) -> Result<Strokes, String> {
    strokes::made(lines, kinds, &in_order(ids, lines.len())?, tile, levels, false, seen_from)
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
/// ([`mosaic_of`]) and have finer ones up to so many levels. What lies in the area as a whole is told by tiles
/// of coarser levels: each of them stands for all of `level` that are in it.
pub fn tiles_near_areas(areas: &Areas, level: u8, levels: u8) -> Result<Vec<Vec<Tile>>, String> {
    mosaic::tiles_near(areas, level, levels)
}

/// For each line the tiles of a level for which somebody has to know it, if they are made alone
/// ([`strokes_of`]) and have finer ones up to so many levels.
pub fn tiles_near_lines(lines: &Lines, level: u8, levels: u8) -> Result<Vec<Vec<Tile>>, String> {
    strokes::tiles_near(lines, level, levels)
}
