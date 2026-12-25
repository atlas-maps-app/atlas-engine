//! What is looked at for what is in a tile: the tile, and a rim all round it.
//!
//! Outlines around almost nothing are left out where nobody would miss them. Whether one is like that only
//! those can say who see all of it. If all of it is in the tile that is so. If not, that is what the rim is for:
//! one that goes on in another tile is never left out if it is as long as [`LONG`] steps, however little it
//! goes round, and the rim is as wide as that. So whoever makes the tile alone sees all of an outline, or knows
//! that it is not one of those: it is drawn there as it is by somebody who sees the whole Earth.
//!
//! So there is one number for whoever gathers what a tile is made of: all that comes closer to it than a
//! 64th of its side, but one tile of the last level at least. And what holds all of it, of course. (Half of
//! that would do, for what is made begins with the quarters of the tile, whose steps are half as long.)

use crate::BORDERS;
use crate::grid::{Grid, above, long};
use crate::whole::{Segment, on_a_face};
use atlas_geo::Place;
use atlas_geo::cube::{FACES, Tile};
use atlas_geo::mosaic::STEPS;

/// No outline that goes on in another tile is left out if it is longer than so many steps, to the side, up and
/// out together.
pub const LONG: i64 = 64;

/// Columns and rows of the cells of a face: from the first ones to before the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    pub from: [i64; 2],
    pub to: [i64; 2],
}

/// Which cells of each face, or none.
pub type Fields = [Option<Field>; FACES as usize];

impl Field {
    pub fn has(&self, at: [i64; 2]) -> bool {
        (0..2).all(|axis| (self.from[axis]..self.to[axis]).contains(&at[axis]))
    }

    /// The tiles of the level `last` in a tile.
    fn of(tile: Tile, last: u8) -> Self {
        let cells = 1i64 << (last - tile.level);
        let from = [tile.x, tile.y].map(|at| i64::from(at) * cells);
        Self { from, to: from.map(|at| at + cells) }
    }

    /// With so many more on both sides, as far as the face goes.
    fn wider(mut self, axis: usize, wide: i64, last: u8) -> Self {
        self.from[axis] = (self.from[axis] - wide).max(0);
        self.to[axis] = (self.to[axis] + wide).min(1 << last);
        self
    }
}

/// The cells, tiles of the level `last`, that are looked at for what is in a tile, or on all of the Earth.
pub fn fields(tile: Option<Tile>, last: u8) -> Fields {
    let Some(tile) = tile else { return [0, 1, 2, 3, 4, 5].map(|face| Some(Field::of(Tile::whole(face), last))) };
    let wide = ((LONG << (last - tile.level)) / i64::from(STEPS)).max(1);
    let mut fields = [None; FACES as usize];
    fields[usize::from(tile.face)] = Some(Field::of(tile, last).wider(0, wide, last).wider(1, wide, last));
    for side in 0..4 {
        let (other, back) = tile.beside(side);
        if other.face != tile.face {
            // On the next face the strip along that side of it.
            let (mut strip, axis) = (Field::of(other, last), usize::from(back / 2));
            if back % 2 == 0 {
                strip.from[axis] = strip.to[axis] - wide;
            } else {
                strip.to[axis] = strip.from[axis] + wide;
            }
            fields[usize::from(other.face)] = Some(strip.wider(1 - axis, wide, last));
        }
    }
    fields
}

/// The tiles of a level that have something of these segments in them or in their rim, or one of these
/// places, if cells are the tiles of the level `last`.
pub fn near(segments: &[Segment], places: &[Place], level: u8, last: u8) -> Result<Vec<Tile>, String> {
    let grid = Grid(last);
    // (What is too much here is too much for whoever makes a tile, too: he has all of the thing.)
    if long(segments) / grid.side() > i64::from(BORDERS) {
        return Err(format!("one thing that passes more than {BORDERS} borders of tiles"));
    }
    let cell = |place: &Place| {
        let (face, at) = on_a_face(*place);
        grid.tile(face, at.map(|at| grid.before(at.into()).min((1 << last) - 1)))
    };
    let mut cells: Vec<Tile> = places.iter().map(cell).collect();
    for segment in segments {
        match grid.sides(segment) {
            Some(sides) => cells.extend(sides.flat_map(|(cell, side)| [cell, cell.beside(side).0])),
            None => grid.cut(segment, |at, _, _| cells.push(grid.tile(segment.face, at))),
        }
    }
    cells.sort_unstable();
    cells.dedup();
    // Each comes once from every cell that is near it. So there is room for as many as there are, and as many
    // again.
    let (mut tiles, mut room) = (Vec::new(), 1 << 16);
    for cell in cells {
        // It is in one tile, and may be in the rim of those that are beside that, or beside one of these.
        let beside = [0, 1, 2, 3].map(|side| above(cell, level).beside(side).0);
        let around = beside.iter().flat_map(|tile| [0, 1, 2, 3].map(|side| tile.beside(side).0)).chain(beside);
        let has =
            |tile: &Tile| fields(Some(*tile), last)[usize::from(cell.face)].is_some_and(|field| field.has([cell.x, cell.y].map(i64::from)));
        tiles.extend(around.filter(has));
        if tiles.len() > room {
            tiles.sort_unstable();
            tiles.dedup();
            room = room.max(2 * tiles.len());
        }
    }
    tiles.sort_unstable();
    tiles.dedup();
    Ok(tiles)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All cells of a level whose distance from a tile, measured over the edges of the cube, is less than
    /// the rim are in the fields, and no others: found by going from cell to cell.
    #[test]
    fn a_rim_goes_round_a_tile_over_the_edges_of_faces() {
        for (level, last) in [(0, 3), (1, 4), (2, 5), (1, 8)] {
            let wide = ((1u32 << (last - level)) / 64).max(1);
            for number in 0..6u64 << (2 * level) {
                let tile = crate::grid::numbered(level, number);
                let fields = fields(Some(tile), last);
                let cells =
                    |field: Field| (field.from[1]..field.to[1]).flat_map(move |y| (field.from[0]..field.to[0]).map(move |x| [x, y]));
                let mut found: Vec<Tile> = (0..FACES)
                    .zip(fields)
                    .filter_map(|(face, field)| Some((face, field?)))
                    .flat_map(|(face, field)| cells(field).map(move |at| Grid(last).tile(face, at)))
                    .collect();
                found.sort_unstable();
                // Step by step: so many times to the side, and in between as often up or down.
                let mut there: Vec<Tile> = cells(Field::of(tile, last)).map(|at| Grid(last).tile(tile.face, at)).collect();
                there.sort_unstable();
                let mut newest = there.clone();
                for _ in 0..wide {
                    let mut next: Vec<Tile> = Vec::new();
                    for cell in &newest {
                        let beside = [0, 1, 2, 3].map(|side| cell.beside(side).0);
                        next.extend(beside);
                        // Round the corner, unless three faces meet there.
                        next.extend(beside.iter().flat_map(|other| [0, 1, 2, 3].map(|side| other.beside(side).0)).filter(|corner| {
                            let both = |tile: &Tile| [0, 1, 2, 3].map(|side| tile.beside(side).0);
                            both(corner).iter().filter(|tile| beside.contains(tile)).count() >= 2
                        }));
                    }
                    next.sort_unstable();
                    next.dedup();
                    next.retain(|cell| there.binary_search(cell).is_err());
                    there.extend(&next);
                    there.sort_unstable();
                    newest = next;
                }
                assert_eq!(found, there, "{tile:?} of {last}");
            }
        }
    }
}
