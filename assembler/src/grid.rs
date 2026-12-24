//! The borders between the tiles of a level, in whole units, and what is cut at them.

use crate::whole::{HALF, Point, Segment};
use atlas_geo::cube::{ABOVE, BELOW, FACES, LEFT, RIGHT, Tile};
use atlas_geo::mosaic::{MAX_LEVELS, STEPS};
use std::ops::RangeInclusive;

/// The tiles of a level. Border `k` is on the lower or left side of row or column `k`.
#[derive(Clone, Copy)]
pub struct Grid(pub u8);

impl Grid {
    /// How long a side of a tile is, as a power of 2.
    fn bits(self) -> u32 {
        HALF.ilog2() + 1 - u32::from(self.0)
    }

    pub fn side(self) -> i64 {
        1 << self.bits()
    }

    /// How long a step of a tile is.
    pub fn step(self) -> i64 {
        self.side() / i64::from(STEPS)
    }

    /// Where border `k` is.
    pub fn border(self, k: i64) -> i64 {
        (k << self.bits()) - i64::from(HALF)
    }

    /// The last border that is not beyond a place.
    pub fn before(self, at: i64) -> i64 {
        (at + i64::from(HALF)) >> self.bits()
    }

    pub fn is_border(self, at: i64) -> bool {
        self.border(self.before(at)) == at
    }

    /// The borders between two places, the first one with it, without the second one.
    pub fn between(self, a: i64, b: i64) -> RangeInclusive<i64> {
        self.before(a.min(b) - 1) + 1..=self.before(a.max(b) - 1)
    }

    /// A point in steps from the middle of its face.
    pub fn in_steps(self, p: Point) -> [f64; 2] {
        p.map(|at| f64::from(at) / self.step() as f64)
    }

    /// If all of a segment lies on a border: the tiles on one side of it, and which of their sides that is.
    pub fn sides(self, segment: &Segment) -> Option<impl Iterator<Item = (Tile, u8)>> {
        let ([a, b], face) = (segment.ends(), segment.face);
        let axis = (0..2).find(|axis| a[*axis] == b[*axis] && self.is_border(a[*axis]))?;
        let along = 1 - axis;
        // Those before it. Only the first border of a face has none there.
        let before = self.before(a[axis]) - 1;
        let side = if before < 0 { [LEFT, BELOW] } else { [RIGHT, ABOVE] }[axis];
        let tiles = self.before(a[along].min(b[along]))..=self.before(a[along].max(b[along]) - 1);
        Some(tiles.map(move |k| {
            let mut at = [k; 2];
            at[axis] = before.max(0);
            (self.tile(face, at), side)
        }))
    }

    /// Cuts a segment where it goes from one tile to the next: in which column and row it is, from where
    /// to where. A border that it goes along belongs to the tile after it, or to the last one there is.
    /// What has no length once its ends are rounded is left out.
    ///
    /// Every tile that it passes comes in turn, told by which border is next. (Told by its rounded ends, a
    /// part may be on both sides of a border, or lie on it.) Two tiles that share a border get the same
    /// point on it, whichever way the segment goes.
    pub fn cut(self, segment: &Segment, mut say: impl FnMut([i64; 2], Point, Point)) {
        let [a, b] = segment.ends();
        let way = [0, 1].map(|axis| b[axis] - a[axis]);
        let end = i64::from(HALF);
        // On a border it is in the tile that it goes to, or comes from.
        let mut tile = [0, 1].map(|axis| self.before(a[axis] - i64::from(way[axis] < 0 || a[axis] == end)));
        let last = [0, 1].map(|axis| self.before(b[axis] - i64::from(way[axis] > 0 || b[axis] == end)));
        let mut from = segment.from;
        let mut part = |tile, to| {
            if to != from {
                say(tile, from, to);
                from = to;
            }
        };
        while tile != last {
            let next = [0, 1].map(|axis| self.border(tile[axis] + i64::from(way[axis] > 0)));
            // How far it is to the next one, as parts of the way: each times both ways.
            let far = [0, 1].map(|axis| (next[axis] - a[axis]).abs() * way[1 - axis].abs());
            let axis = usize::from(tile[0] == last[0] || (tile[1] != last[1] && far[1] < far[0]));
            let mut to = [segment.at(axis, next[axis]) as i32; 2];
            to[axis] = next[axis] as i32;
            part(tile, to);
            tile[axis] += way[axis].signum();
        }
        part(tile, segment.to);
    }

    /// The tile in a column and a row of a face.
    pub fn tile(self, face: u8, [x, y]: [i64; 2]) -> Tile {
        Tile { level: self.0, face, x: x as u32, y: y as u32 }
    }
}

/// The last one of so many levels, if there can be as many: of all the Earth, or of what is in a tile of the
/// level `above`.
pub fn last(above: Option<u8>, levels: u8) -> Result<u8, String> {
    if above.map_or(0, |level| level + 1) < levels && levels <= MAX_LEVELS {
        Ok(levels - 1)
    } else {
        Err("no such number of levels".into())
    }
}

/// How long segments are, to the side and up. In tiles that is how many borders all of them together pass,
/// give or take one for each.
pub fn long(segments: &[Segment]) -> i64 {
    let long = |segment: &Segment| {
        let [a, b] = segment.ends();
        (b[0] - a[0]).abs() + (b[1] - a[1]).abs()
    };
    segments.iter().map(long).sum()
}

/// The tile of a level that has this number ([`Tile::number`]).
pub fn numbered(level: u8, number: u64) -> Tile {
    /// Takes away every second digit, which stands before one that stays.
    fn together(mut x: u64) -> u32 {
        x &= 0x5555_5555;
        x = (x | x >> 1) & 0x3333_3333;
        x = (x | x >> 2) & 0x0f0f_0f0f;
        x = (x | x >> 4) & 0x00ff_00ff;
        ((x | x >> 8) & 0xffff) as u32
    }
    let on_face = number & ((1 << (2 * level)) - 1);
    Tile { level, face: (number >> (2 * level)) as u8, x: together(on_face), y: together(on_face >> 1) }
}

/// The tile of a coarser level in which a tile is.
pub fn above(tile: Tile, level: u8) -> Tile {
    let by = tile.level - level;
    Tile { level, face: tile.face, x: tile.x >> by, y: tile.y >> by }
}

/// All tiles of a mosaic, or of strokes, in their order: the faces, or the quarters of one tile, then the
/// quarters of those that have any, and so on to the level `last`. And whether each has quarters: if there
/// is anything in it. `passed`: the numbers of the tiles of the last level in which something is, in their
/// order.
pub fn tree(tile: Option<Tile>, last: u8, passed: &[u64]) -> Vec<(Tile, bool)> {
    let quarters = |tile: Tile| [0, 1, 2, 3].map(|i| tile.quarter(i));
    let mut tiles = tile.map_or((0..FACES).map(Tile::whole).collect(), |tile| quarters(tile).to_vec());
    let mut all = Vec::new();
    while !tiles.is_empty() {
        let mut finer = Vec::new();
        for tile in tiles {
            let (number, below) = (tile.number(), 2 * (last - tile.level));
            let first = passed.partition_point(|cell| cell >> below < number);
            let has_quarters = below > 0 && passed.get(first).is_some_and(|cell| cell >> below == number);
            if has_quarters {
                finer.extend(quarters(tile));
            }
            all.push((tile, has_quarters));
        }
        tiles = finer;
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_that_of_its_tile() {
        for level in 0..=16u8 {
            for i in 0..1000u32 {
                let last = (1u32 << level) - 1;
                let tile = Tile { level, face: (i % 6) as u8, x: i.wrapping_mul(2_654_435_761) & last, y: i.wrapping_mul(40_503) & last };
                assert_eq!(numbered(level, tile.number()), tile);
            }
        }
    }

    /// All parts of segments on small squares, where every place is near a border: each is in its tile and
    /// not far from the segment, one begins where the other ends, and the way back is the same.
    #[test]
    fn a_segment_is_cut_where_it_goes_from_tile_to_tile() {
        let grid = Grid(15);
        let side = grid.side();
        let mut corners = 0;
        for i in 0..200_000i64 {
            // Some hundreds of units, and some of its ends on borders and in corners of tiles.
            let number = |k: i64| (i * [7919, 104_729, 1_299_709, 15_485_863][k as usize] / 7) % (3 * side) + 5 * side - i64::from(HALF);
            let on = |k: i64, at: i64| if (i >> k) % 4 == 0 { grid.border(grid.before(at)) } else { at } as i32;
            let segment = Segment { face: 0, from: [0, 1].map(|k| on(k, number(k))), to: [2, 3].map(|k| on(k, number(k))) };
            if segment.from == segment.to {
                continue;
            }
            let parts = |segment: &Segment| {
                let mut parts = Vec::new();
                grid.cut(segment, |tile, from, to| parts.push((tile, from, to)));
                parts
            };
            let there = parts(&segment);
            assert_eq!((there[0].1, there[there.len() - 1].2), (segment.from, segment.to));
            assert!(there.windows(2).all(|two| two[0].2 == two[1].1 && two[0].0 != two[1].0));
            let back = parts(&Segment { from: segment.to, to: segment.from, face: 0 });
            let turned: Vec<_> = back.iter().rev().map(|(tile, from, to)| (*tile, *to, *from)).collect();
            assert_eq!(there, turned, "{segment:?}");
            let [a, b] = segment.ends();
            for (tile, from, to) in &there {
                for (axis, at) in [(0, from), (1, from), (0, to), (1, to)] {
                    let low = grid.border(tile[axis]);
                    assert!((low..=low + side).contains(&at[axis].into()), "{at:?} is not in {tile:?}");
                }
                // Twice the area between the segment and the point, against half a unit to a side.
                let [x, y] = to.map(i64::from);
                let area = (b[0] - a[0]) * (y - a[1]) - (x - a[0]) * (b[1] - a[1]);
                assert!(2 * area.abs() <= (b[0] - a[0]).abs().max((b[1] - a[1]).abs()));
                corners += u32::from(grid.is_border(x) && grid.is_border(y));
            }
        }
        assert!(corners > 1000, "{corners}");
    }
}
