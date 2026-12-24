//! Areas cut into tiles of the globe, once for every level of detail. That is how
//! they are stored for drawing: whoever looks at the whole Earth needs few corners of
//! a coast, whoever stands on it needs few tiles.

use crate::cube::{Tile, face_of, to_face};
use alloc::vec::Vec;
use atlas_math::DVec3;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;
use core::ops::Range;

/// Steps along a side of a tile. The corners of outlines are on whole steps.
pub const STEPS: u16 = 4096;
/// Levels a mosaic can have. On the last of so many a step is 10 cm.
pub const MAX_LEVELS: u8 = 16;
/// The largest that a tile is drawn, in pixels in the middle of the picture, if there are finer
/// ones that show the same. Whoever makes tiles leaves out what nobody can see at that size.
pub const PIXELS: f64 = 724.0;

/// A corner of an outline: steps to the right of the tile's lower left corner, and
/// up from it. Both borders belong to the tile, 0 and [`STEPS`].
pub type Corner = [u16; 2];

/// How much of a tile belongs to the areas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cover {
    None,
    All,
    /// What is on the left of the outlines. `corner` says whether the areas reach the
    /// border of the tile where its lower side begins, just right of its lower left
    /// corner. (Outlines may run along the border. They have it on their right.)
    Part {
        corner: bool,
    },
}

/// One tile of a [`Mosaic`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub tile: Tile,
    pub cover: Cover,
    /// Where its quarters begin. 0, which is nobody's quarter, if it has none.
    quarters: u32,
    /// Where its chains end. They begin where those of the piece before end.
    chains: u32,
}

impl Piece {
    /// The first of the four finer pieces that show the same, if there are any. They
    /// follow each other in the order of [`Tile::quarter`].
    pub fn quarters(&self) -> Option<usize> {
        (self.quarters != 0).then_some(self.quarters as usize)
    }
}

/// How much there is of what a mosaic is made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub pieces: usize,
    pub chains: usize,
    pub corners: usize,
}

impl Size {
    /// Memory for it. `None` if no number says how much.
    pub fn bytes(self) -> Option<usize> {
        let pieces = self.pieces.checked_mul(size_of::<Piece>())?;
        let chains = self.chains.checked_mul(size_of::<u32>())?;
        self.corners.checked_mul(size_of::<Corner>())?.checked_add(chains)?.checked_add(pieces)
    }
}

/// Areas in tiles. The pieces stand level by level: the six faces first, then the
/// quarters of those that have any, in the same order, and so on. What a piece shows is
/// shown again by its quarters, twice as fine.
///
/// The outlines in a piece are chains of corners, straight from one to the next, with
/// the area on their left. A chain begins and ends on the border of the tile, or it ends
/// where it began. All the way round the border, inside and outside take turns.
///
/// What is in one tile may be a mosaic of its own. It begins with the four quarters of that
/// tile instead of the faces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mosaic {
    levels: u8,
    tile: Option<Tile>,
    pieces: Vec<Piece>,
    chain_ends: Vec<u32>,
    corners: Vec<Corner>,
}

impl Mosaic {
    pub fn levels(&self) -> u8 {
        self.levels
    }

    /// The tile whose quarters the first pieces are. `None` if they are the faces.
    pub fn tile(&self) -> Option<Tile> {
        self.tile
    }

    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    /// The outlines in piece `i`. Panics if there is no such piece.
    pub fn chains(&self, i: usize) -> impl ExactSizeIterator<Item = &[Corner]> {
        self.numbers(i).map(|n| self.chain(n))
    }

    /// Which of all chains the outlines in piece `i` are. Panics if there is no such piece.
    pub fn numbers(&self, i: usize) -> Range<usize> {
        let first = if i == 0 { 0 } else { self.pieces[i - 1].chains as usize };
        first..self.pieces[i].chains as usize
    }

    /// One of all chains. Panics if there are not so many.
    pub fn chain(&self, n: usize) -> &[Corner] {
        let first = if n == 0 { 0 } else { self.chain_ends[n - 1] as usize };
        &self.corners[first..self.chain_ends[n] as usize]
    }

    pub fn size(&self) -> Size {
        Size { pieces: self.pieces.len(), chains: self.chain_ends.len(), corners: self.corners.len() }
    }

    /// The piece that shows what is seen from the centre in the direction `s` (unit space):
    /// the one of this level, or the finest there is before it. And where in it that is, in
    /// steps. Panics if the mosaic is of one tile, and that is not in it.
    pub fn find(&self, s: DVec3, level: u8) -> (usize, [f64; 2]) {
        let face = face_of(s);
        let q = to_face(face, s);
        let [mut x, mut y] = [q.x / q.z, q.y / q.z].map(|at| (at + 1.0) * 0.5);
        let mut i = face as usize;
        // The first pieces are the quarters of the mosaic's tile, as others are those of a piece.
        let mut finer = self.tile.map(|tile| {
            [x, y] = [(x, tile.x), (y, tile.y)].map(|(at, tiles)| at * f64::from(tile.level).exp2() - f64::from(tiles));
            assert!(tile.face == face && [x, y].iter().all(|at| (0.0..=1.0).contains(at)), "a place that is not in the tile");
            0
        });
        while let Some(quarters) = finer.or_else(|| self.pieces[i].quarters().filter(|_| self.pieces[i].tile.level < level)) {
            let (right, upper) = (x >= 0.5, y >= 0.5);
            x = 2.0 * x - f64::from(right);
            y = 2.0 * y - f64::from(upper);
            i = quarters + usize::from(right) + 2 * usize::from(upper);
            finer = None;
        }
        (i, [x, y].map(|at| at * f64::from(STEPS)))
    }

    /// How often the areas in piece `i` hold a place in it, given in steps: once or not at
    /// all. Only where outlines were simplified so much that they cross each other it may be
    /// another number, and then the place is inside unless that is 0.
    pub fn winding(&self, i: usize, place: [f64; 2]) -> i32 {
        match self.pieces[i].cover {
            Cover::None => 0,
            Cover::All => 1,
            Cover::Part { corner } => winding(self.chains(i), corner, place),
        }
    }
}

/// [`Mosaic::winding`] of a piece that has these outlines.
pub fn winding<'a>(chains: impl Iterator<Item = &'a [Corner]>, corner: bool, place: [f64; 2]) -> i32 {
    // What is on the right or the upper border counts as just inside of it.
    let [x, y] = place.map(|at| at.min(f64::from(STEPS) - 1e-9));
    // From the place to the right. Crossing an outline that goes up leads out of the area.
    let mut winding = i32::from(corner);
    for chain in chains {
        for two in chain.windows(2) {
            let [[ax, ay], [bx, by]] = [two[0], two[1]].map(|corner| corner.map(f64::from));
            if (ay <= y) != (by <= y) && ax + (y - ay) / (by - ay) * (bx - ax) > x {
                winding += if by > ay { 1 } else { -1 };
            }
        }
        // And there round the border, from its beginning to where that way meets it.
        let ends = [(chain[0], -1), (chain[chain.len() - 1], 1)];
        let before = |corner| along(corner).is_some_and(|at| at > 0 && f64::from(at) <= f64::from(STEPS) + y);
        if chain[0] != chain[chain.len() - 1] {
            winding += ends.iter().filter(|end| before(end.0)).map(|end| end.1).sum::<i32>();
        }
    }
    winding
}

/// Makes a [`Mosaic`], piece by piece in its order, and sees to it that it is as promised
/// there. What it refuses it says why. After that it must not be used any more.
pub struct Builder {
    mosaic: Mosaic,
    size: Size,
    /// Pieces that are finished. Behind them wait those that are announced as quarters.
    done: usize,
    /// Ends of chains on the border of the piece in work: how far round it, against the
    /// clock from just behind the lower left corner, and whether the areas begin there (1)
    /// or end (-1). [`ENDS`] at most, each made by [`turn_at`].
    ends: Vec<u64>,
}

/// Where on a way round areas begin or end, and how many more of them there are from there
/// on, as one number, by which the places stand in order. (Sorting pairs takes no longer,
/// but three times as much code as sorting numbers.)
pub fn turn_at(place: u32, more: i32) -> u64 {
    u64::from(place) << 32 | u64::from(more as u32)
}

/// What [`turn_at`] put into one number.
pub fn place_and_turn(turn: u64) -> (u32, i32) {
    ((turn >> 32) as u32, turn as u32 as i32)
}

/// Twice as many as there are steps round a tile.
pub const ENDS: usize = 8 * STEPS as usize;

/// What a mosaic or strokes begin with, if they are not of one tile.
pub(crate) const WHOLE: [Tile; 6] = [Tile::whole(0), Tile::whole(1), Tile::whole(2), Tile::whole(3), Tile::whole(4), Tile::whole(5)];

pub(crate) fn quarters(tile: Tile) -> [Tile; 4] {
    [0, 1, 2, 3].map(|i| tile.quarter(i))
}

/// Whether so many levels and pieces are enough for what is in this tile, or on the faces.
#[inline(never)]
pub(crate) fn enough(tile: Option<Tile>, levels: u8, pieces: usize) -> Result<(), &'static str> {
    let (level, first, few) = match tile {
        None => (0, 6, "fewer pieces than faces"),
        Some(tile) => (tile.level + 1, 4, "fewer pieces than quarters"),
    };
    if level >= levels || levels > MAX_LEVELS {
        return Err("no such number of levels");
    }
    if pieces < first {
        return Err(few);
    }
    Ok(())
}

/// Whether these corners, of which there may be so many, can be a chain.
#[inline(never)]
pub(crate) fn check(corners: &[Corner], most: usize) -> Result<(), &'static str> {
    let mut before = &[u16::MAX; 2];
    for corner in corners {
        if corner[0].max(corner[1]) > STEPS {
            return Err("a corner outside of its tile");
        }
        if corner == before {
            return Err("the same corner twice");
        }
        before = corner;
    }
    if corners.len() > most {
        return Err("more corners than announced");
    }
    Ok(())
}

impl Builder {
    /// For a mosaic of exactly this size, whose memory is taken now.
    pub fn new(levels: u8, size: Size) -> Result<Self, &'static str> {
        Self::of(None, levels, size)
    }

    /// The same for what is in one tile, if there is one: a mosaic that begins with its quarters.
    pub fn of(tile: Option<Tile>, levels: u8, size: Size) -> Result<Self, &'static str> {
        let mut builder = Self::with_room(Size::default());
        builder.begin(tile, levels, size)?;
        Ok(builder)
    }

    /// One that makes mosaics of up to this size, one after the other, in memory that is taken now:
    /// that of a mosaic, and 8 bytes for each of two ends of a chain, but not for more than [`ENDS`].
    /// It has to [`begin`](Self::begin) each of them.
    pub fn with_room(size: Size) -> Self {
        let mosaic = Mosaic { levels: 0, tile: None, pieces: Vec::new(), chain_ends: Vec::new(), corners: Vec::new() };
        // (What has not begun lacks a piece: it is not finished.)
        let nothing = Size { pieces: 1, chains: 0, corners: 0 };
        let mut builder = Self { mosaic, size: nothing, done: 0, ends: Vec::with_capacity(ENDS.min(size.chains.saturating_mul(2))) };
        builder.clear(size);
        builder
    }

    /// Forgets what is there, and has room for so much.
    #[inline(never)]
    fn clear(&mut self, size: Size) {
        let Mosaic { pieces, chain_ends, corners, .. } = &mut self.mosaic;
        self.ends.clear();
        pieces.clear();
        pieces.reserve_exact(size.pieces);
        chain_ends.clear();
        chain_ends.reserve_exact(size.chains);
        corners.clear();
        corners.reserve_exact(size.corners);
    }

    /// Forgets what is there and begins another one. Memory is taken only if there has never been as
    /// much.
    pub fn begin(&mut self, tile: Option<Tile>, levels: u8, size: Size) -> Result<(), &'static str> {
        enough(tile, levels, size.pieces)?;
        if [size.pieces, size.chains, size.corners].iter().any(|n| u32::try_from(*n).is_err()) {
            return Err("more than can be counted");
        }
        self.clear(size);
        (self.mosaic.levels, self.mosaic.tile, self.size, self.done) = (levels, tile, size, 0);
        match tile {
            None => self.announce(&WHOLE),
            Some(tile) => self.announce(&quarters(tile)),
        }
        Ok(())
    }

    /// The tiles of the pieces that come next.
    #[inline(never)]
    fn announce(&mut self, tiles: &[Tile]) {
        self.mosaic.pieces.extend(tiles.iter().map(|tile| Piece { tile: *tile, cover: Cover::None, quarters: 0, chains: 0 }));
    }

    /// The tile of the piece in work, or `None` if all are finished.
    pub fn tile(&self) -> Option<Tile> {
        self.mosaic.pieces.get(self.done).map(|piece| piece.tile)
    }

    /// What is there already. Of the pieces that are not finished nothing is known but their
    /// tiles.
    pub fn so_far(&self) -> &Mosaic {
        &self.mosaic
    }

    /// Corners of the chain in work.
    fn chain(&self) -> &[Corner] {
        &self.mosaic.corners[self.mosaic.chain_ends.last().map_or(0, |end| *end as usize)..]
    }

    /// The next corner of the chain in work.
    pub fn corner(&mut self, corner: Corner) -> Result<(), &'static str> {
        if corner.iter().any(|steps| *steps > STEPS) {
            return Err("a corner outside of its tile");
        }
        if self.chain().last() == Some(&corner) {
            return Err("the same corner twice");
        }
        if self.mosaic.corners.len() == self.size.corners {
            return Err("more corners than announced");
        }
        self.mosaic.corners.push(corner);
        Ok(())
    }

    /// All corners of a chain, and its end.
    pub fn chain_of(&mut self, corners: &[Corner]) -> Result<(), &'static str> {
        if !self.chain().is_empty() {
            return Err("a chain without an end");
        }
        check(corners, self.size.corners - self.mosaic.corners.len())?;
        self.mosaic.corners.extend_from_slice(corners);
        self.end_chain()
    }

    /// The chain in work is finished.
    pub fn end_chain(&mut self) -> Result<(), &'static str> {
        // (Before its ends are kept: there is no room for those of one too many.)
        if self.mosaic.chain_ends.len() == self.size.chains {
            return Err("more chains than announced");
        }
        let (from, to) = match *self.chain() {
            [first, .., last] if first == last => (None, None),
            [first, .., last] => (along(first), along(last)),
            _ => return Err("a chain of fewer than two corners"),
        };
        match (from, to) {
            (Some(from), Some(to)) => {
                self.end(from, -1);
                self.end(to, 1);
            }
            (None, None) if self.chain().first() == self.chain().last() => {
                if self.chain().len() < 4 {
                    return Err("a closed chain of fewer than three corners");
                }
            }
            _ => return Err("a chain that ends inside of its tile"),
        }
        self.mosaic.chain_ends.push(self.mosaic.corners.len() as u32);
        Ok(())
    }

    /// The piece in work is finished. If it is `finer`, its quarters come later.
    pub fn end_piece(&mut self, cover: Cover, finer: bool) -> Result<(), &'static str> {
        let Some(tile) = self.tile() else { return Err("more pieces than there are tiles") };
        if !self.chain().is_empty() {
            return Err("a chain without an end");
        }
        let chains = self.mosaic.chain_ends.len();
        let before = if self.done == 0 { 0 } else { self.mosaic.pieces[self.done - 1].chains as usize };
        match cover {
            Cover::Part { corner } => {
                if chains == before {
                    return Err("a part without an outline");
                }
                self.check_border(corner)?;
            }
            _ if chains != before => return Err("an outline around nothing or all"),
            _ => {}
        }
        let announced = self.mosaic.pieces.len();
        if finer {
            if tile.level + 1 >= self.mosaic.levels {
                return Err("a finer piece than there are levels");
            }
            if announced + 4 > self.size.pieces {
                return Err("more pieces than announced");
            }
            self.announce(&quarters(tile));
        }
        let quarters = if finer { announced as u32 } else { 0 };
        self.mosaic.pieces[self.done] = Piece { tile, cover, quarters, chains: chains as u32 };
        self.done += 1;
        Ok(())
    }

    /// A chain begins or ends on the border.
    fn end(&mut self, at: u32, turn: i32) {
        if self.ends.len() == ENDS {
            self.join_ends();
        }
        // What happens at the lower left corner itself comes last.
        self.ends.push(turn_at(if at == 0 { 4 * u32::from(STEPS) } else { at }, turn));
    }

    /// Puts them in order, and those at the same place into one.
    fn join_ends(&mut self) {
        self.ends.sort_unstable();
        self.ends.dedup_by(|next, end| {
            let ((at, more), (before, turn)) = (place_and_turn(*next), place_and_turn(*end));
            if at == before {
                *end = turn_at(at, turn + more);
            }
            at == before
        });
    }

    /// Whether inside and outside take turns round the border.
    fn check_border(&mut self, corner: bool) -> Result<(), &'static str> {
        self.join_ends();
        let mut inside = i32::from(corner);
        for turn in self.ends.drain(..) {
            inside += place_and_turn(turn).1;
            if !(0..=1).contains(&inside) {
                return Err("outlines that do not fit together");
            }
        }
        Ok(())
    }

    /// The mosaic, if everything that was announced is there.
    pub fn finish(self) -> Result<Mosaic, &'static str> {
        self.finished()?;
        Ok(self.mosaic)
    }

    /// The same, but its memory is still here for the next.
    pub fn finished(&self) -> Result<&Mosaic, &'static str> {
        if self.done != self.size.pieces {
            return Err("fewer pieces than announced");
        }
        if self.mosaic.size() != self.size {
            return Err("fewer chains or corners than announced");
        }
        Ok(&self.mosaic)
    }
}

/// How far round the border of its tile a corner is, in steps against the clock from the
/// lower left corner. `None` if it is not on the border.
pub fn along([x, y]: Corner) -> Option<u32> {
    let side = u32::from(STEPS);
    let (x, y) = (u32::from(x), u32::from(y));
    if y == 0 {
        Some(x)
    } else if x == side {
        Some(side + y)
    } else if y == side {
        Some(3 * side - x)
    } else if x == 0 {
        Some(4 * side - y)
    } else {
        None
    }
}

/// The place so far round the border of a tile: the inverse of [`along`]. Once round is
/// four times [`STEPS`].
pub fn border(at: u32) -> Corner {
    let on = (at % u32::from(STEPS)) as u16;
    match at / u32::from(STEPS) % 4 {
        0 => [on, 0],
        1 => [STEPS, on],
        2 => [STEPS - on, STEPS],
        _ => [0, STEPS - on],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: u16 = STEPS;

    #[test]
    fn the_border_is_walked_against_the_clock() {
        let walk = [[0, 0], [1, 0], [T, 0], [T, 1], [T, T], [T - 1, T], [0, T], [0, T - 1], [0, 1]];
        let side = u32::from(T);
        let far = [0, 1, side, side + 1, 2 * side, 2 * side + 1, 3 * side, 3 * side + 1, 4 * side - 1];
        assert_eq!(walk.map(along), far.map(Some));
        assert_eq!([[1, 1], [T - 1, 1], [1, T - 1], [T - 1, T - 1]].map(along), [None; 4]);
        assert!((0..4 * side).all(|at| along(border(at)) == Some(at)));
        assert_eq!(border(4 * side), [0, 0]);
    }

    /// Puts the pieces of one face in, and the others as empty.
    fn build(levels: u8, pieces: &[(Cover, bool, &[&[Corner]])]) -> Result<Mosaic, &'static str> {
        let empty: [(Cover, bool, &[&[Corner]]); 5] = [(Cover::None, false, &[]); 5];
        let all: Vec<_> = pieces[..1].iter().chain(&empty).chain(&pieces[1..]).collect();
        let chains = || all.iter().flat_map(|piece| piece.2);
        let size = Size { pieces: all.len(), chains: chains().count(), corners: chains().map(|chain| chain.len()).sum() };
        let mut b = Builder::new(levels, size)?;
        for (cover, finer, chains) in all {
            for chain in *chains {
                chain.iter().try_for_each(|corner| b.corner(*corner))?;
                b.end_chain()?;
            }
            b.end_piece(*cover, *finer)?;
        }
        assert_eq!(b.tile(), None);
        b.finish()
    }

    const PART: Cover = Cover::Part { corner: false };
    const PART_CORNER: Cover = Cover::Part { corner: true };
    /// The lower half of the tile is inside, or the upper one.
    const LOWER: &[Corner] = &[[T, 2000], [0, 2000]];
    const UPPER: &[Corner] = &[[0, 2000], [T, 2000]];
    const ISLAND: &[Corner] = &[[10, 10], [20, 10], [10, 20], [10, 10]];

    #[test]
    fn a_mosaic_gives_back_what_went_in() {
        let quarters: [(Cover, bool, &[&[Corner]]); 4] =
            [(Cover::All, false, &[]), (PART_CORNER, false, &[LOWER]), (Cover::None, false, &[]), (PART, false, &[UPPER, ISLAND])];
        let mut pieces = vec![(PART_CORNER, true, [LOWER].as_slice())];
        pieces.extend(quarters);
        let m = build(2, &pieces).unwrap();
        assert_eq!((m.levels(), m.size()), (2, Size { pieces: 10, chains: 4, corners: 10 }));
        assert_eq!(m.size().bytes(), Some(10 * size_of::<Piece>() + 4 * 4 + 10 * 4));
        assert_eq!(m.pieces()[0].quarters(), Some(6));
        assert!(m.pieces()[1..].iter().all(|p| p.quarters().is_none()));
        assert!((0..6).all(|i| m.pieces()[i].tile == Tile::whole(i as u8)));
        assert_eq!(m.chains(0).collect::<Vec<_>>(), [LOWER]);
        for (i, (cover, _, chains)) in quarters.iter().enumerate() {
            let piece = m.pieces()[6 + i];
            assert_eq!((piece.tile, piece.cover), (Tile::whole(0).quarter(i as u32), *cover));
            assert_eq!(m.chains(6 + i).collect::<Vec<_>>(), *chains);
        }
    }

    #[test]
    fn a_place_is_inside_what_goes_round_it() {
        // Left to right: water, land with a lake, water, land that ends at the right border,
        // where the outline runs along it for a while.
        let shore: &[Corner] = &[[1000, T], [1000, 0]];
        let lake: &[Corner] = &[[1200, 100], [1200, 300], [1400, 300], [1400, 100], [1200, 100]];
        let other: &[Corner] = &[[2000, 0], [2000, T]];
        let last: &[Corner] = &[[T, 3000], [3000, 3000], [3000, 2000], [T, 2000], [T, 2500], [3500, 2500], [3500, 2600], [T, 2600]];
        let m = build(1, &[(PART, false, &[shore, lake, other, last])]).unwrap();
        let at = |x: f64, y: f64| m.winding(0, [x, y]);
        for y in [0.0, 50.0, 100.0, 200.0, 299.9, 1500.0, 2550.0, 4095.0, 4096.0] {
            assert_eq!(
                [at(0.0, y), at(999.0, y), at(1001.0, y), at(1999.0, y), at(2001.0, y), at(2999.0, y)],
                [0, 0, 1, 1, 0, 0],
                "at {y}"
            );
        }
        assert_eq!([at(1300.0, 99.0), at(1300.0, 101.0), at(1300.0, 299.0), at(1300.0, 301.0)], [1, 0, 0, 1]);
        assert_eq!([at(3100.0, 1999.0), at(3100.0, 2001.0), at(3100.0, 2999.0), at(3100.0, 3001.0)], [0, 1, 1, 0]);
        assert_eq!([at(4000.0, 2499.0), at(4000.0, 2501.0), at(4000.0, 2599.0), at(4000.0, 2601.0)], [1, 0, 0, 1]);
        assert_eq!([at(3499.0, 2550.0), at(3501.0, 2550.0)], [1, 0]);
        assert_eq!([m.winding(1, [5.0, 5.0]), build(1, &[(Cover::All, false, &[])]).unwrap().winding(0, [5.0, 5.0])], [0, 1]);
    }

    #[test]
    fn the_piece_for_a_direction_is_the_finest_there_is() {
        let none: (Cover, bool, &[&[Corner]]) = (Cover::None, false, &[]);
        let more: (Cover, bool, &[&[Corner]]) = (Cover::None, true, &[]);
        // The first face has quarters, the last of them has some too.
        let m = build(3, &[more, none, none, none, more, none, none, none, none]).unwrap();
        for i in 0..400 {
            let [x, y] = [f64::from(i % 20) + 0.5, f64::from(i / 20) + 0.5].map(|at| at / 20.0);
            let s = Tile::whole(0).at(x, y);
            let mut finest = 0;
            for level in 0..5 {
                let (i, place) = m.find(s, level);
                let tile = m.pieces()[i].tile;
                assert!(tile.level <= level && place.iter().all(|at| (0.0..=f64::from(T)).contains(at)));
                assert!((tile.at(place[0] / f64::from(T), place[1] / f64::from(T)) - s).length() < 1e-15);
                finest = tile.level;
            }
            assert_eq!(finest, if x > 0.5 && y > 0.5 { 2 } else { 1 });
        }
        assert_eq!(m.find(-DVec3::X, 2), (1, [2048.0, 2048.0]));
    }

    #[test]
    fn what_is_in_one_tile_is_a_mosaic_of_its_own() {
        // The first face has quarters, and so have the second of these and the last of those.
        let none: (Cover, bool, &[&[Corner]]) = (Cover::None, false, &[]);
        let second: [(Cover, bool, &[&[Corner]]); 8] = [
            (PART, false, &[UPPER, ISLAND]),
            none,
            (Cover::All, false, &[]),
            (PART_CORNER, true, &[LOWER]),
            (PART, false, &[ISLAND]),
            (Cover::All, false, &[]),
            (PART_CORNER, false, &[LOWER, ISLAND]),
            none,
        ];
        let mut pieces = vec![(PART, true, [ISLAND].as_slice()), none, (PART, true, &[UPPER]), none, none];
        pieces.extend(second);
        let whole = build(4, &pieces).unwrap();
        let tile = Tile::whole(0).quarter(1);

        let chains = || second.iter().flat_map(|piece| piece.2);
        let size = Size { pieces: 8, chains: chains().count(), corners: chains().map(|chain| chain.len()).sum() };
        let mut b = Builder::of(Some(tile), 4, size).unwrap();
        for (i, (cover, finer, chains)) in second.iter().enumerate() {
            chains.iter().for_each(|chain| b.chain_of(chain).unwrap());
            b.end_piece(*cover, *finer).unwrap();
            // All of it can be seen at once.
            assert_eq!((b.so_far().pieces()[i].cover, b.so_far().chains(i).collect::<Vec<_>>()), (*cover, chains.to_vec()));
        }
        let part = b.finish().unwrap();
        assert_eq!((part.tile(), part.levels(), part.size(), whole.tile()), (Some(tile), 4, size, None));
        for (i, piece) in part.pieces().iter().enumerate() {
            let same = whole.pieces().iter().position(|other| other.tile == piece.tile).expect("the same tile");
            assert_eq!((piece.cover, piece.quarters().is_some()), (whole.pieces()[same].cover, whole.pieces()[same].quarters().is_some()));
            assert!(part.chains(i).eq(whole.chains(same)));
        }
        assert_eq!(part.pieces()[0].tile, tile.quarter(0));
        assert_eq!((part.pieces()[3].quarters(), part.pieces()[4].tile), (Some(4), tile.quarter(3).quarter(0)));

        // The same place is found in both.
        for i in 0..400 {
            let s = tile.at((f64::from(i % 20) + 0.5) / 20.0, (f64::from(i / 20) + 0.5) / 20.0);
            for level in 2..5 {
                let ((a, place), (b, other)) = (part.find(s, level), whole.find(s, level));
                assert_eq!(part.pieces()[a].tile, whole.pieces()[b].tile);
                assert!((0..2).all(|axis| (place[axis] - other[axis]).abs() < 1e-9));
            }
        }
    }

    #[test]
    #[should_panic(expected = "a place that is not in the tile")]
    fn a_mosaic_of_one_tile_knows_no_other() {
        let mut b = Builder::of(Some(Tile::whole(0).quarter(1)), 3, Size { pieces: 4, ..Size::default() }).unwrap();
        (0..4).for_each(|_| b.end_piece(Cover::All, false).unwrap());
        b.finish().unwrap().find(Tile::whole(0).at(0.4, 0.4), 2);
    }

    #[test]
    fn a_whole_chain_is_the_same_as_its_corners() {
        let chains: [&[Corner]; 15] = [
            LOWER,
            UPPER,
            ISLAND,
            &[],
            &[[0, 5]],
            &[[0, 5], [0, 5]],
            &[[0, 5], [7, 7], [7, 7], [0, 9]],
            &[[5, 5], [6, 6], [5, 5]],
            &[[0, 5], [6, 6]],
            &[[0, 5], [T + 1, 5]],
            &[[0, 5], [5, T + 1], [0, 9]],
            &[[u16::MAX, u16::MAX], [0, 9]],
            &[[0, 5], [T, T]],
            &[[1, 1], [2, 1], [2, 2], [1, 2], [1, 1]],
            &[[0, 5], [1, 5], [2, 5], [3, 5], [4, 5], [5, 5], [0, 6]],
        ];
        for first in chains {
            for second in chains {
                let size = Size { pieces: 6, chains: 2, corners: 9 };
                let mut at_once = Builder::new(1, size).unwrap();
                let mut one_by_one = Builder::new(1, size).unwrap();
                let a = [first, second].iter().try_for_each(|chain| at_once.chain_of(chain));
                let b = [first, second].iter().try_for_each(|chain| {
                    chain.iter().try_for_each(|corner| one_by_one.corner(*corner))?;
                    one_by_one.end_chain()
                });
                assert_eq!(a, b, "{first:?} {second:?}");
                if a.is_ok() {
                    assert_eq!(at_once.so_far(), one_by_one.so_far());
                }
            }
        }
        let mut b = Builder::new(1, Size { pieces: 6, chains: 2, corners: 9 }).unwrap();
        b.corner([0, 5]).unwrap();
        assert_eq!(b.chain_of(LOWER), Err("a chain without an end"));
    }

    #[test]
    fn nothing_is_left_of_the_mosaic_before() {
        // One that is given up after each of these.
        type Step = fn(&mut Builder) -> Result<(), &'static str>;
        let steps: [Step; 7] = [
            |b| b.corner([0, 9]),
            |b| b.corner([9, 0]),
            |b| b.end_chain(),
            |b| b.chain_of(ISLAND),
            |b| b.end_piece(PART, true),
            |b| b.end_piece(Cover::All, false),
            |b| b.chain_of(UPPER),
        ];
        let next = |b: &mut Builder| {
            b.chain_of(ISLAND)?;
            b.chain_of(LOWER)?;
            b.end_piece(PART_CORNER, false)?;
            (0..3).try_for_each(|_| b.end_piece(Cover::All, false))
        };
        let (tile, size) = (Tile::whole(4).quarter(3), Size { pieces: 4, chains: 2, corners: ISLAND.len() + LOWER.len() });
        let mut alone = Builder::of(Some(tile), 5, size).unwrap();
        next(&mut alone).unwrap();
        let alone = alone.finish().unwrap();
        for given_up in 0..=steps.len() {
            let mut b = Builder::with_room(size);
            assert_eq!((b.tile(), b.finished()), (None, Err("fewer pieces than announced")));
            b.begin(None, 3, Size { pieces: 10, chains: 3, corners: 20 }).unwrap();
            steps[..given_up].iter().try_for_each(|step| step(&mut b)).unwrap();
            b.begin(Some(tile), 5, size).unwrap();
            next(&mut b).unwrap();
            assert_eq!(b.finished(), Ok(&alone), "{given_up}");
            // What cannot begin leaves everything as it is.
            assert_eq!(b.begin(Some(tile), 2, size), Err("no such number of levels"));
            assert_eq!(b.finish().as_ref(), Ok(&alone));
        }
    }

    #[test]
    fn a_mosaic_of_one_tile_needs_a_level_below_it() {
        let begin = |level: u8, levels, pieces| {
            let tile = (0..level).fold(Tile::whole(3), |tile, i| tile.quarter(u32::from(i % 4)));
            Builder::of(Some(tile), levels, Size { pieces, ..Size::default() }).map(|b| b.tile().unwrap().level)
        };
        assert_eq!((begin(0, 2, 4), begin(3, 5, 4), begin(MAX_LEVELS - 2, MAX_LEVELS, 8)), (Ok(1), Ok(4), Ok(MAX_LEVELS - 1)));
        assert_eq!(begin(0, 1, 4), Err("no such number of levels"));
        assert_eq!(begin(4, 5, 4), Err("no such number of levels"));
        assert_eq!(begin(3, MAX_LEVELS + 1, 4), Err("no such number of levels"));
        assert_eq!(begin(3, 5, 3), Err("fewer pieces than quarters"));
    }

    #[test]
    fn every_broken_promise_is_noticed() {
        let one = |cover, chains: &[&[Corner]]| build(1, &[(cover, false, chains)]).map(|_| ());
        assert_eq!(one(PART_CORNER, &[LOWER]), Ok(()));
        assert_eq!(one(PART, &[LOWER]), Err("outlines that do not fit together"), "the wrong half");
        assert_eq!(one(PART, &[UPPER]), Ok(()));
        assert_eq!(one(PART, &[UPPER, LOWER]), Ok(()), "a strip without width");
        assert_eq!(one(PART, &[UPPER, UPPER]), Err("outlines that do not fit together"), "twice inside");
        assert_eq!((one(PART, &[ISLAND]), one(PART_CORNER, &[ISLAND])), (Ok(()), Ok(())), "it does not meet the border");
        // From the lower left corner and back to it, against the clock and with it.
        let (all, none): (&[Corner], &[Corner]) = (&[[0, 0], [T, 0], [T, T], [0, T], [0, 0]], &[[0, 0], [0, T], [T, T], [T, 0], [0, 0]]);
        assert_eq!((one(PART, &[all]), one(PART_CORNER, &[none])), (Ok(()), Ok(())));
        // A chain that begins in that corner, with the lower side on its right or its left.
        assert_eq!(one(PART, &[&[[0, 0], [T, T]]]), Ok(()));
        assert_eq!(one(PART_CORNER, &[&[[0, 0], [T, T]]]), Err("outlines that do not fit together"));
        assert_eq!(one(PART_CORNER, &[&[[T, T], [0, 0]]]), Ok(()));

        assert_eq!(one(PART, &[]), Err("a part without an outline"));
        assert_eq!(one(Cover::All, &[ISLAND]), Err("an outline around nothing or all"));
        assert_eq!(one(PART, &[&[]]), Err("a chain of fewer than two corners"));
        assert_eq!(one(PART, &[&[[0, 5]]]), Err("a chain of fewer than two corners"));
        assert_eq!(one(PART, &[&[[0, 5], [0, 5]]]), Err("the same corner twice"));
        assert_eq!(one(PART, &[&[[5, 5], [6, 6], [5, 5]]]), Err("a closed chain of fewer than three corners"));
        assert_eq!(one(PART, &[&[[0, 5], [6, 6]]]), Err("a chain that ends inside of its tile"));
        assert_eq!(one(PART, &[&[[6, 6], [0, 5]]]), Err("a chain that ends inside of its tile"));
        assert_eq!(one(PART, &[&[[6, 6], [7, 7], [8, 6]]]), Err("a chain that ends inside of its tile"));
        assert_eq!(one(PART, &[&[[0, 5], [T + 1, 5]]]), Err("a corner outside of its tile"));
        assert_eq!(one(PART, &[&[[0, 5], [5, T + 1]]]), Err("a corner outside of its tile"));

        let empty: (Cover, bool, &[&[Corner]]) = (Cover::None, false, &[]);
        assert_eq!(build(1, &[(Cover::None, true, &[]), empty, empty, empty, empty]), Err("a finer piece than there are levels"));
        assert_eq!(build(2, &[(Cover::None, true, &[]), empty, empty, empty]), Err("more pieces than announced"));
        assert_eq!(build(2, &[empty, empty]), Err("more pieces than there are tiles"));
        assert_eq!(build(0, &[empty]), Err("no such number of levels"));
        assert_eq!(build(MAX_LEVELS + 1, &[empty]), Err("no such number of levels"));
        assert!(build(MAX_LEVELS, &[empty]).is_ok());
    }

    #[test]
    fn a_mosaic_has_the_size_that_was_announced() {
        let island = |size: Size| {
            let mut b = Builder::new(1, size)?;
            ISLAND.iter().try_for_each(|corner| b.corner(*corner))?;
            b.end_chain()?;
            b.end_piece(PART, false)?;
            (0..5).try_for_each(|_| b.end_piece(Cover::None, false))?;
            b.finish().map(|m| m.size())
        };
        let right = Size { pieces: 6, chains: 1, corners: 4 };
        assert_eq!(island(right), Ok(right));
        assert_eq!(island(Size { pieces: 5, ..right }), Err("fewer pieces than faces"));
        assert_eq!(island(Size { pieces: 7, ..right }), Err("fewer pieces than announced"));
        assert_eq!(island(Size { chains: 0, ..right }), Err("more chains than announced"));
        assert_eq!(island(Size { chains: 2, ..right }), Err("fewer chains or corners than announced"));
        assert_eq!(island(Size { corners: 3, ..right }), Err("more corners than announced"));
        assert_eq!(island(Size { corners: 5, ..right }), Err("fewer chains or corners than announced"));
        for more in [Size { pieces: 1 << 32, ..right }, Size { chains: 1 << 32, ..right }, Size { corners: 1 << 32, ..right }] {
            assert_eq!(island(more), Err("more than can be counted"));
        }
        // A chain that is begun and not ended.
        let mut b = Builder::new(1, right).unwrap();
        b.corner([1, 1]).unwrap();
        assert_eq!(b.end_piece(Cover::None, false), Err("a chain without an end"));
        assert_eq!(Size { corners: usize::MAX, ..right }.bytes(), None);
    }
}
