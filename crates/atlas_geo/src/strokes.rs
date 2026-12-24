//! Lines cut into tiles of the globe, once for every level of detail: for rivers, borders and
//! roads what [`crate::mosaic`] is for areas.

use crate::cube::{FACES, Tile};
use crate::mosaic::{Corner, MAX_LEVELS, STEPS};
use alloc::vec::Vec;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;
use core::ops::Range;

/// How many metres a pixel shows when lines of rank 0 begin to be seen: as many as at the equator
/// of a map of the whole Earth that is 256 pixels wide.
pub const FARTHEST: f64 = 156_543.033_928_041;
/// Ranks go up to this one.
pub const LAST_RANK: u8 = 62;

/// How many metres a pixel shows when lines of a rank begin to be seen. Four ranks further it is
/// half as many: a rank is a quarter of a level of the maps that are usual on the web.
pub fn seen_from(rank: u8) -> f64 {
    FARTHEST * (-0.25 * f64::from(rank)).exp2()
}

/// One tile of [`Strokes`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub tile: Tile,
    /// Where its quarters begin. 0, which is nobody's quarter, if it has none.
    quarters: u32,
    /// Where its strokes end. They begin where those of the piece before end.
    strokes: u32,
}

impl Piece {
    /// The first of the four finer pieces that show the same, if there are any. They
    /// follow each other in the order of [`Tile::quarter`].
    pub fn quarters(&self) -> Option<usize> {
        (self.quarters != 0).then_some(self.quarters as usize)
    }
}

/// A line in one tile, or a part of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stroke<'a> {
    /// From when on it is seen: [`seen_from`].
    pub rank: u8,
    /// Straight from one to the next.
    pub corners: &'a [Corner],
}

/// How much there is of what strokes are made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub pieces: usize,
    pub strokes: usize,
    pub corners: usize,
}

impl Size {
    /// Memory for it. `None` if no number says how much.
    pub fn bytes(self) -> Option<usize> {
        let pieces = self.pieces.checked_mul(size_of::<Piece>())?;
        let strokes = self.strokes.checked_mul(size_of::<End>())?;
        self.corners.checked_mul(size_of::<Corner>())?.checked_add(strokes)?.checked_add(pieces)
    }
}

/// Where a stroke ends, and what it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct End {
    corners: u32,
    rank: u8,
    is_dash: bool,
}

/// Lines in tiles. The pieces stand level by level: the six faces first, then the quarters of
/// those that have any, in the same order, and so on. What a piece shows is shown again by its
/// quarters, twice as fine.
///
/// A stroke has two corners or more, each another place than the one before it. In a piece those of
/// lines that are drawn as a whole come first, and then the dashes of all others. Both stand in the
/// order of their ranks: first what is seen from farthest away.
///
/// (Who makes them gives a dash as many steps on every level, so that one of a coarser level is twice as
/// long on the ground. That is no promise: nobody asks for it.)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Strokes {
    levels: u8,
    pieces: Vec<Piece>,
    ends: Vec<End>,
    corners: Vec<Corner>,
}

impl Strokes {
    pub fn levels(&self) -> u8 {
        self.levels
    }

    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    /// The lines in piece `i`. Panics if there is no such piece.
    pub fn of(&self, i: usize) -> impl ExactSizeIterator<Item = Stroke<'_>> {
        self.within(i).map(|n| self.stroke(n))
    }

    /// Line `n` of those. Panics if there is no such line.
    pub fn one_of(&self, i: usize, n: usize) -> Stroke<'_> {
        self.stroke(self.within(i).nth(n).expect("one of those that are there"))
    }

    fn stroke(&self, n: usize) -> Stroke<'_> {
        let begin = if n == 0 { 0 } else { self.ends[n - 1].corners as usize };
        Stroke { rank: self.ends[n].rank, corners: &self.corners[begin..self.ends[n].corners as usize] }
    }

    /// How many of them are dashes: the last so many. Panics if there is no such piece.
    pub fn dashes(&self, i: usize) -> usize {
        self.ends[self.within(i)].iter().rev().take_while(|end| end.is_dash).count()
    }

    fn within(&self, i: usize) -> Range<usize> {
        let first = if i == 0 { 0 } else { self.pieces[i - 1].strokes as usize };
        first..self.pieces[i].strokes as usize
    }

    pub fn size(&self) -> Size {
        Size { pieces: self.pieces.len(), strokes: self.ends.len(), corners: self.corners.len() }
    }
}

/// Makes [`Strokes`], piece by piece in their order, and sees to it that they are as promised
/// there. What it refuses it says why. After that it must not be used any more.
pub struct Builder {
    all: Strokes,
    size: Size,
    /// Pieces that are finished. Behind them wait those that are announced as quarters.
    done: usize,
}

impl Builder {
    /// For strokes of exactly this size, whose memory is taken now.
    pub fn new(levels: u8, size: Size) -> Result<Self, &'static str> {
        if levels == 0 || levels > MAX_LEVELS {
            return Err("no such number of levels");
        }
        if size.pieces < FACES as usize {
            return Err("fewer pieces than faces");
        }
        if [size.pieces, size.strokes, size.corners].iter().any(|n| u32::try_from(*n).is_err()) {
            return Err("more than can be counted");
        }
        let mut pieces = Vec::with_capacity(size.pieces);
        pieces.extend((0..FACES).map(|face| Piece { tile: Tile::whole(face), quarters: 0, strokes: 0 }));
        let all = Strokes { levels, pieces, ends: Vec::with_capacity(size.strokes), corners: Vec::with_capacity(size.corners) };
        Ok(Self { all, size, done: 0 })
    }

    /// The tile of the piece in work, or `None` if all are finished.
    pub fn tile(&self) -> Option<Tile> {
        self.all.pieces.get(self.done).map(|piece| piece.tile)
    }

    /// Corners of the stroke in work.
    fn stroke(&self) -> &[Corner] {
        &self.all.corners[self.all.ends.last().map_or(0, |end| end.corners as usize)..]
    }

    /// The next corner of the stroke in work.
    pub fn corner(&mut self, corner: Corner) -> Result<(), &'static str> {
        if corner.iter().any(|steps| *steps > STEPS) {
            return Err("a corner outside of its tile");
        }
        if self.stroke().last() == Some(&corner) {
            return Err("the same corner twice");
        }
        if self.all.corners.len() == self.size.corners {
            return Err("more corners than announced");
        }
        self.all.corners.push(corner);
        Ok(())
    }

    /// The stroke in work is finished. It is of a line that is drawn as a whole.
    pub fn end_stroke(&mut self, rank: u8) -> Result<(), &'static str> {
        self.end(rank, false)
    }

    /// The stroke in work is finished, and is a dash.
    pub fn end_dash(&mut self, rank: u8) -> Result<(), &'static str> {
        self.end(rank, true)
    }

    fn end(&mut self, rank: u8, is_dash: bool) -> Result<(), &'static str> {
        if self.stroke().len() < 2 {
            return Err("a stroke of fewer than two corners");
        }
        if rank > LAST_RANK {
            return Err("no such rank");
        }
        let first = if self.done == 0 { 0 } else { self.all.pieces[self.done - 1].strokes as usize };
        if self.all.ends[first..].last().is_some_and(|before| (before.is_dash, before.rank) > (is_dash, rank)) {
            return Err("strokes that are not in the order of their ranks");
        }
        if self.all.ends.len() == self.size.strokes {
            return Err("more strokes than announced");
        }
        self.all.ends.push(End { corners: self.all.corners.len() as u32, rank, is_dash });
        Ok(())
    }

    /// The piece in work is finished. If it is `finer`, its quarters come later.
    pub fn end_piece(&mut self, finer: bool) -> Result<(), &'static str> {
        let Some(tile) = self.tile() else { return Err("more pieces than there are tiles") };
        if !self.stroke().is_empty() {
            return Err("a stroke without an end");
        }
        let announced = self.all.pieces.len();
        if finer {
            if tile.level + 1 >= self.all.levels {
                return Err("a finer piece than there are levels");
            }
            if announced + 4 > self.size.pieces {
                return Err("more pieces than announced");
            }
            self.all.pieces.extend([0, 1, 2, 3].map(|i| Piece { tile: tile.quarter(i), quarters: 0, strokes: 0 }));
        }
        let quarters = if finer { announced as u32 } else { 0 };
        self.all.pieces[self.done] = Piece { tile, quarters, strokes: self.all.ends.len() as u32 };
        self.done += 1;
        Ok(())
    }

    /// The strokes, if everything that was announced is there.
    pub fn finish(self) -> Result<Strokes, &'static str> {
        if self.done != self.size.pieces {
            return Err("fewer pieces than announced");
        }
        if self.all.size() != self.size {
            return Err("fewer strokes or corners than announced");
        }
        Ok(self.all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: u16 = STEPS;

    #[test]
    fn a_rank_is_a_quarter_of_a_level() {
        // The equator, on a map of the whole Earth that is 256 pixels wide.
        assert!((seen_from(0) - core::f64::consts::TAU * crate::WGS84_A / 256.0).abs() < 1e-6);
        for rank in 0..=LAST_RANK - 4 {
            assert!((seen_from(rank) / seen_from(rank + 4) - 2.0).abs() < 1e-12 && seen_from(rank) > seen_from(rank + 1));
        }
        assert!((seen_from(LAST_RANK) - 3.378).abs() < 0.001, "{}", seen_from(LAST_RANK));
    }

    /// Whether a piece has quarters, and its strokes.
    type Content<'a> = (bool, &'a [(u8, &'a [Corner])]);

    /// Puts the pieces of one face in, and the others as empty.
    fn build(levels: u8, pieces: &[Content]) -> Result<Strokes, &'static str> {
        let empty: [Content; 5] = [(false, &[]); 5];
        let all: Vec<_> = pieces[..1].iter().chain(&empty).chain(&pieces[1..]).collect();
        let strokes = || all.iter().flat_map(|piece| piece.1);
        let size = Size { pieces: all.len(), strokes: strokes().count(), corners: strokes().map(|(_, corners)| corners.len()).sum() };
        let mut b = Builder::new(levels, size)?;
        for (finer, strokes) in all {
            for (rank, corners) in *strokes {
                corners.iter().try_for_each(|corner| b.corner(*corner))?;
                b.end_stroke(*rank)?;
            }
            b.end_piece(*finer)?;
        }
        assert_eq!(b.tile(), None);
        b.finish()
    }

    const ACROSS: &[Corner] = &[[0, 2000], [T, 2100]];
    const BEND: &[Corner] = &[[10, 10], [500, 20], [500, 900]];
    /// One that goes round.
    const ROUND: &[Corner] = &[[10, 10], [20, 10], [10, 20], [10, 10]];

    #[test]
    fn strokes_give_back_what_went_in() {
        let quarters: [Content; 4] =
            [(false, &[]), (false, &[(3, BEND)]), (false, &[(0, ACROSS), (0, ROUND), (LAST_RANK, BEND)]), (false, &[(7, ROUND)])];
        let mut pieces = vec![(true, [(3, ACROSS)].as_slice())];
        pieces.extend(quarters);
        let s = build(2, &pieces).unwrap();
        assert_eq!((s.levels(), s.size()), (2, Size { pieces: 10, strokes: 6, corners: 2 + 3 + 2 + 4 + 3 + 4 }));
        assert_eq!(s.size().bytes(), Some(10 * size_of::<Piece>() + 6 * 8 + 18 * 4));
        assert_eq!(s.pieces()[0].quarters(), Some(6));
        assert!(s.pieces()[1..].iter().all(|piece| piece.quarters().is_none()));
        assert!((0..6).all(|i| s.pieces()[i].tile == Tile::whole(i as u8)));
        let of = |i: usize| s.of(i).map(|stroke| (stroke.rank, stroke.corners)).collect::<Vec<_>>();
        assert_eq!(of(0), [(3, ACROSS)]);
        assert!((1..6).all(|i| s.of(i).len() == 0));
        for (i, (_, strokes)) in quarters.iter().enumerate() {
            assert_eq!(s.pieces()[6 + i].tile, Tile::whole(0).quarter(i as u32));
            assert_eq!(of(6 + i), *strokes);
        }
    }

    #[test]
    fn every_broken_promise_is_noticed() {
        let one = |strokes: &[(u8, &[Corner])]| build(1, &[(false, strokes)]).map(|_| ());
        assert_eq!(one(&[(0, ACROSS), (5, BEND), (5, ACROSS), (6, ROUND)]), Ok(()));
        assert_eq!(one(&[(5, ACROSS), (4, BEND)]), Err("strokes that are not in the order of their ranks"));
        assert_eq!(one(&[(LAST_RANK, ACROSS)]), Ok(()));
        assert_eq!(one(&[(LAST_RANK + 1, ACROSS)]), Err("no such rank"));
        assert_eq!(one(&[(0, &[])]), Err("a stroke of fewer than two corners"));
        assert_eq!(one(&[(0, &[[5, 5]])]), Err("a stroke of fewer than two corners"));
        assert_eq!(one(&[(0, ACROSS), (0, &[[5, 5]])]), Err("a stroke of fewer than two corners"));
        assert_eq!(one(&[(0, &[[5, 5], [5, 5]])]), Err("the same corner twice"));
        // Where one ends another may begin.
        assert_eq!(one(&[(0, &[[5, 5], [6, 5]]), (0, &[[6, 5], [6, 9]])]), Ok(()));
        assert_eq!(one(&[(0, &[[0, 5], [T + 1, 5]])]), Err("a corner outside of its tile"));
        assert_eq!(one(&[(0, &[[0, 5], [5, T + 1]])]), Err("a corner outside of its tile"));

        // The order begins anew in every piece.
        let empty: Content = (false, &[]);
        assert!(build(2, &[(true, &[(9, BEND)]), (false, &[(3, BEND)]), (false, &[(1, BEND)]), empty, empty]).is_ok());
        assert_eq!(build(1, &[(true, &[]), empty, empty, empty, empty]), Err("a finer piece than there are levels"));
        assert_eq!(build(2, &[(true, &[]), empty, empty, empty]), Err("more pieces than announced"));
        assert_eq!(build(2, &[empty, empty]), Err("more pieces than there are tiles"));
        assert_eq!(build(0, &[empty]), Err("no such number of levels"));
        assert_eq!(build(MAX_LEVELS + 1, &[empty]), Err("no such number of levels"));
        assert!(build(MAX_LEVELS, &[empty]).is_ok());
    }

    /// Dashes come after everything that is drawn as a whole, whatever their ranks are, and are in an
    /// order of their own. In the next piece it all begins anew.
    #[test]
    fn dashes_stand_behind_what_is_drawn_as_a_whole() {
        // The strokes of the first two faces: ranks, and whether each is a dash.
        let build = |pieces: [&[(u8, bool)]; 2]| {
            let strokes = pieces.concat().len();
            let mut b = Builder::new(1, Size { pieces: 6, strokes, corners: 2 * strokes })?;
            for n in 0..6 {
                for (rank, is_dash) in *pieces.get(n).unwrap_or(&[].as_slice()) {
                    ACROSS.iter().try_for_each(|corner| b.corner(*corner))?;
                    if *is_dash { b.end_dash(*rank)? } else { b.end_stroke(*rank)? }
                }
                b.end_piece(false)?;
            }
            b.finish()
        };
        const ORDER: Result<(), &str> = Err("strokes that are not in the order of their ranks");
        let of = |pieces| build(pieces).map(|_| ());
        let both: &[(u8, bool)] = &[(5, false), (9, false), (0, true), (7, true), (7, true), (LAST_RANK, true)];
        let strokes = build([both, &[(3, false), (4, false)]]).unwrap();
        let ranks = |i: usize| strokes.of(i).map(|stroke| stroke.rank).collect::<Vec<_>>();
        assert_eq!((ranks(0), strokes.dashes(0)), (vec![5, 9, 0, 7, 7, LAST_RANK], 4));
        assert_eq!((ranks(1), strokes.dashes(1), strokes.dashes(2)), (vec![3, 4], 0, 0));
        // And one by one, in any order.
        assert_eq!([5, 2, 0].map(|n| strokes.one_of(0, n).rank), [LAST_RANK, 0, 5]);
        assert_eq!([1, 0].map(|n| strokes.one_of(1, n).rank), [4, 3]);
        // A dash is another thing than a line as short.
        assert_ne!(build([&[(5, false)], &[]]), build([&[(5, true)], &[]]));
        assert_eq!(build([&[(5, true)], &[(5, true), (6, true)]]).unwrap().dashes(1), 2);
        assert_eq!(of([&[(5, true)], &[(5, false)]]), Ok(()));
        assert_eq!(of([&[(5, true), (5, false)], &[]]), ORDER);
        assert_eq!(of([&[(5, true), (6, false)], &[]]), ORDER);
        assert_eq!(of([&[(5, false), (6, true), (5, true)], &[]]), ORDER);
        assert_eq!(of([&[(LAST_RANK + 1, true)], &[]]), Err("no such rank"));
    }

    #[test]
    fn strokes_have_the_size_that_was_announced() {
        let two = |size: Size| {
            let mut b = Builder::new(1, size)?;
            for corners in [BEND, ACROSS] {
                corners.iter().try_for_each(|corner| b.corner(*corner))?;
                b.end_stroke(0)?;
            }
            (0..6).try_for_each(|_| b.end_piece(false))?;
            b.finish().map(|strokes| strokes.size())
        };
        let right = Size { pieces: 6, strokes: 2, corners: 5 };
        assert_eq!(two(right), Ok(right));
        assert_eq!(two(Size { pieces: 5, ..right }), Err("fewer pieces than faces"));
        assert_eq!(two(Size { pieces: 7, ..right }), Err("fewer pieces than announced"));
        assert_eq!(two(Size { strokes: 1, ..right }), Err("more strokes than announced"));
        assert_eq!(two(Size { strokes: 3, ..right }), Err("fewer strokes or corners than announced"));
        assert_eq!(two(Size { corners: 4, ..right }), Err("more corners than announced"));
        assert_eq!(two(Size { corners: 6, ..right }), Err("fewer strokes or corners than announced"));
        for more in [Size { corners: 1 << 32, ..right }, Size { strokes: 1 << 32, ..right }, Size { pieces: 1 << 32, ..right }] {
            assert_eq!(two(more), Err("more than can be counted"));
        }
        // A stroke that is begun and not ended.
        let mut b = Builder::new(1, right).unwrap();
        b.corner([1, 1]).unwrap();
        assert_eq!(b.end_piece(false), Err("a stroke without an end"));
        for endless in [Size { corners: usize::MAX, ..right }, Size { strokes: usize::MAX, ..right }, Size { pieces: usize::MAX, ..right }]
        {
            assert_eq!(endless.bytes(), None);
        }
    }
}
