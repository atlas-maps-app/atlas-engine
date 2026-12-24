//! Lines cut into tiles of the globe, once for every level of detail: for rivers, borders and
//! roads what [`crate::mosaic`] is for areas.

use crate::cube::Tile;
use crate::mosaic::{Corner, STEPS, WHOLE, check, enough, quarters};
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

/// Of roads a rank says two things. Its last bit is 1 for a motorway, which is for cars alone, and 0 for any
/// other road. The rest says from when on it is seen, as ranks of other lines do, but begins with this one:
/// on level 3 of the maps that are usual on the web.
pub const ROADS_FROM: u8 = 12;

/// The rank of a road that is seen as from the rank `seen` of other lines on: at least [`ROADS_FROM`], and 30
/// more at most.
pub const fn road_rank(seen: u8, is_motorway: bool) -> u8 {
    (seen - ROADS_FROM) << 1 | is_motorway as u8
}

/// How many metres a pixel shows when roads of a rank begin to be seen.
pub fn road_seen_from(rank: u8) -> f64 {
    seen_from(ROADS_FROM + (rank >> 1))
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
///
/// What is in one tile may be strokes of its own. They begin with the four quarters of that tile
/// instead of the faces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Strokes {
    levels: u8,
    tile: Option<Tile>,
    pieces: Vec<Piece>,
    ends: Vec<End>,
    corners: Vec<Corner>,
}

impl Strokes {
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

    /// The lines in piece `i`. Panics if there is no such piece.
    pub fn of(&self, i: usize) -> impl ExactSizeIterator<Item = Stroke<'_>> {
        self.numbers(i).map(|n| self.stroke(n))
    }

    /// Line `n` of those. Panics if there is no such line.
    pub fn one_of(&self, i: usize, n: usize) -> Stroke<'_> {
        self.stroke(self.numbers(i).nth(n).expect("one of those that are there"))
    }

    /// How many of them are dashes: the last so many. Panics if there is no such piece.
    pub fn dashes(&self, i: usize) -> usize {
        self.ends[self.numbers(i)].iter().rev().take_while(|end| end.is_dash).count()
    }

    /// Which of all strokes the lines in piece `i` are. Panics if there is no such piece.
    pub fn numbers(&self, i: usize) -> Range<usize> {
        let first = if i == 0 { 0 } else { self.pieces[i - 1].strokes as usize };
        first..self.pieces[i].strokes as usize
    }

    /// One of all strokes. Panics if there are not so many.
    pub fn stroke(&self, n: usize) -> Stroke<'_> {
        let begin = if n == 0 { 0 } else { self.ends[n - 1].corners as usize };
        Stroke { rank: self.ends[n].rank, corners: &self.corners[begin..self.ends[n].corners as usize] }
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
        Self::of(None, levels, size)
    }

    /// The same for what is in one tile, if there is one: strokes that begin with its quarters.
    pub fn of(tile: Option<Tile>, levels: u8, size: Size) -> Result<Self, &'static str> {
        let mut builder = Self::with_room(Size::default());
        builder.begin(tile, levels, size)?;
        Ok(builder)
    }

    /// For strokes of up to this size, some after the others, in memory that is taken now. It has to
    /// [`begin`](Self::begin) each time.
    pub fn with_room(size: Size) -> Self {
        let all = Strokes { levels: 0, tile: None, pieces: Vec::new(), ends: Vec::new(), corners: Vec::new() };
        // (What has not begun lacks a piece: it is not finished.)
        let mut builder = Self { all, size: Size { pieces: 1, strokes: 0, corners: 0 }, done: 0 };
        builder.clear(size);
        builder
    }

    /// Forgets what is there, and has room for so much.
    #[inline(never)]
    fn clear(&mut self, size: Size) {
        let Strokes { pieces, ends, corners, .. } = &mut self.all;
        pieces.clear();
        pieces.reserve_exact(size.pieces);
        ends.clear();
        ends.reserve_exact(size.strokes);
        corners.clear();
        corners.reserve_exact(size.corners);
    }

    /// Forgets what is there and begins others. Memory is taken only if there has never been as much.
    pub fn begin(&mut self, tile: Option<Tile>, levels: u8, size: Size) -> Result<(), &'static str> {
        enough(tile, levels, size.pieces)?;
        if [size.pieces, size.strokes, size.corners].iter().any(|n| u32::try_from(*n).is_err()) {
            return Err("more than can be counted");
        }
        self.clear(size);
        (self.all.levels, self.all.tile, self.size, self.done) = (levels, tile, size, 0);
        match tile {
            None => self.announce(&WHOLE),
            Some(tile) => self.announce(&quarters(tile)),
        }
        Ok(())
    }

    /// The tiles of the pieces that come next.
    #[inline(never)]
    fn announce(&mut self, tiles: &[Tile]) {
        self.all.pieces.extend(tiles.iter().map(|tile| Piece { tile: *tile, quarters: 0, strokes: 0 }));
    }

    /// The tile of the piece in work, or `None` if all are finished.
    pub fn tile(&self) -> Option<Tile> {
        self.all.pieces.get(self.done).map(|piece| piece.tile)
    }

    /// What is there already. Of the pieces that are not finished nothing is known but their
    /// tiles.
    pub fn so_far(&self) -> &Strokes {
        &self.all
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

    /// All corners of a stroke, and its end. It is of a line that is drawn as a whole.
    pub fn stroke_of(&mut self, corners: &[Corner], rank: u8) -> Result<(), &'static str> {
        self.all_of(corners, rank, false)
    }

    /// All corners of a dash, and its end.
    pub fn dash_of(&mut self, corners: &[Corner], rank: u8) -> Result<(), &'static str> {
        self.all_of(corners, rank, true)
    }

    fn all_of(&mut self, corners: &[Corner], rank: u8, is_dash: bool) -> Result<(), &'static str> {
        if !self.stroke().is_empty() {
            return Err("a stroke without an end");
        }
        check(corners, self.size.corners - self.all.corners.len())?;
        self.all.corners.extend_from_slice(corners);
        self.end(rank, is_dash)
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
            self.announce(&quarters(tile));
        }
        let quarters = if finer { announced as u32 } else { 0 };
        self.all.pieces[self.done] = Piece { tile, quarters, strokes: self.all.ends.len() as u32 };
        self.done += 1;
        Ok(())
    }

    /// The strokes, if everything that was announced is there.
    pub fn finish(self) -> Result<Strokes, &'static str> {
        self.finished()?;
        Ok(self.all)
    }

    /// The same, but their memory is still here for the next.
    pub fn finished(&self) -> Result<&Strokes, &'static str> {
        if self.done != self.size.pieces {
            return Err("fewer pieces than announced");
        }
        if self.all.size() != self.size {
            return Err("fewer strokes or corners than announced");
        }
        Ok(&self.all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mosaic::MAX_LEVELS;

    const T: u16 = STEPS;

    #[test]
    fn a_rank_is_a_quarter_of_a_level() {
        // The equator, on a map of the whole Earth that is 256 pixels wide.
        assert!((seen_from(0) - core::f64::consts::TAU * crate::WGS84_A / 256.0).abs() < 1e-6);
        for rank in 0..=LAST_RANK - 4 {
            assert!((seen_from(rank) / seen_from(rank + 4) - 2.0).abs() < 1e-12 && seen_from(rank) > seen_from(rank + 1));
        }
        assert!((seen_from(LAST_RANK) - 3.378).abs() < 0.001, "{}", seen_from(LAST_RANK));
        // A pixel of level 3 is an eighth of one of level 0.
        assert_eq!([road_rank(ROADS_FROM, false), road_rank(ROADS_FROM, true)].map(road_seen_from), [seen_from(12); 2]);
        assert!((road_seen_from(0) - FARTHEST / 8.0).abs() < 1e-9);
        for seen in ROADS_FROM..=ROADS_FROM + 30 {
            let [road, motorway] = [false, true].map(|is_motorway| road_rank(seen, is_motorway));
            assert_eq!((road & 1, motorway & 1, road_seen_from(road), road_seen_from(motorway)), (0, 1, seen_from(seen), seen_from(seen)));
            assert!(motorway <= LAST_RANK && (seen == ROADS_FROM || road_rank(seen - 1, true) < road), "in their order");
        }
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
    fn what_is_in_one_tile_are_strokes_of_their_own() {
        let none: Content = (false, &[]);
        let second: [Content; 8] = [
            none,
            (false, &[(1, BEND), (1, ROUND)]),
            (true, &[(3, ACROSS)]),
            none,
            none,
            (false, &[(0, ACROSS)]),
            (false, &[(4, ROUND), (9, BEND)]),
            none,
        ];
        let mut pieces = vec![(true, [(3, ACROSS)].as_slice()), none, none, (true, &[(7, ROUND)]), none];
        pieces.extend(second);
        let whole = build(4, &pieces).unwrap();
        let tile = Tile::whole(0).quarter(2);

        let strokes = || second.iter().flat_map(|piece| piece.1);
        let size = Size { pieces: 8, strokes: strokes().count(), corners: strokes().map(|(_, corners)| corners.len()).sum() };
        let mut b = Builder::of(Some(tile), 4, size).unwrap();
        for (i, (finer, strokes)) in second.iter().enumerate() {
            strokes.iter().for_each(|(rank, corners)| b.stroke_of(corners, *rank).unwrap());
            b.end_piece(*finer).unwrap();
            // All of it can be seen at once.
            assert_eq!(b.so_far().of(i).map(|stroke| (stroke.rank, stroke.corners)).collect::<Vec<_>>(), *strokes);
        }
        let part = b.finish().unwrap();
        assert_eq!((part.tile(), part.levels(), part.size(), whole.tile()), (Some(tile), 4, size, None));
        for (i, piece) in part.pieces().iter().enumerate() {
            let same = whole.pieces().iter().position(|other| other.tile == piece.tile).expect("the same tile");
            assert_eq!(piece.quarters().is_some(), whole.pieces()[same].quarters().is_some());
            assert!(part.of(i).eq(whole.of(same)));
        }
        assert_eq!(part.pieces()[0].tile, tile.quarter(0));
        assert_eq!((part.pieces()[2].quarters(), part.pieces()[4].tile), (Some(4), tile.quarter(2).quarter(0)));
        let short = Size { pieces: 3, ..size };
        assert_eq!(Builder::of(Some(tile), 4, short).err(), Some("fewer pieces than quarters"));
        assert_eq!(Builder::of(Some(tile), 2, size).err(), Some("no such number of levels"));
    }

    #[test]
    fn nothing_is_left_of_the_strokes_before() {
        // Some that are given up after each of these.
        type Step = fn(&mut Builder) -> Result<(), &'static str>;
        let steps: [Step; 7] = [
            |b| b.corner([0, 9]),
            |b| b.corner([9, 0]),
            |b| b.end_stroke(20),
            |b| b.stroke_of(BEND, 21),
            |b| b.end_piece(true),
            |b| b.end_piece(false),
            |b| b.stroke_of(ACROSS, 30),
        ];
        let next = |b: &mut Builder| {
            b.stroke_of(ACROSS, 2)?;
            b.stroke_of(ROUND, 3)?;
            (0..4).try_for_each(|_| b.end_piece(false))
        };
        let (tile, size) = (Tile::whole(4).quarter(3), Size { pieces: 4, strokes: 2, corners: ACROSS.len() + ROUND.len() });
        let mut alone = Builder::of(Some(tile), 5, size).unwrap();
        next(&mut alone).unwrap();
        let alone = alone.finish().unwrap();
        for given_up in 0..=steps.len() {
            let mut b = Builder::with_room(size);
            assert_eq!((b.tile(), b.finished()), (None, Err("fewer pieces than announced")));
            b.begin(None, 3, Size { pieces: 10, strokes: 3, corners: 20 }).unwrap();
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
    fn a_whole_stroke_is_the_same_as_its_corners() {
        let strokes: [(u8, &[Corner]); 11] = [
            (0, ACROSS),
            (0, BEND),
            (4, ROUND),
            (LAST_RANK, ACROSS),
            (LAST_RANK + 1, ACROSS),
            (0, &[]),
            (0, &[[0, 5]]),
            (0, &[[7, 5], [7, 5]]),
            (1, &[[0, 5], [T + 1, 5]]),
            (1, &[[0, 5], [1, u16::MAX]]),
            (1, &[[0, 5], [1, 5], [2, 5], [3, 5], [4, 5]]),
        ];
        for first in strokes {
            for second in strokes {
                // As lines that are drawn as a whole, and as dashes.
                for are_dashes in [[false, false], [false, true], [true, false], [true, true]] {
                    let size = Size { pieces: 6, strokes: 2, corners: 7 };
                    let mut at_once = Builder::new(1, size).unwrap();
                    let mut one_by_one = Builder::new(1, size).unwrap();
                    let both = || [first, second].into_iter().zip(are_dashes);
                    let a = both().try_for_each(
                        |((rank, corners), is_dash)| {
                            if is_dash { at_once.dash_of(corners, rank) } else { at_once.stroke_of(corners, rank) }
                        },
                    );
                    let b = both().try_for_each(|((rank, corners), is_dash)| {
                        corners.iter().try_for_each(|corner| one_by_one.corner(*corner))?;
                        if is_dash { one_by_one.end_dash(rank) } else { one_by_one.end_stroke(rank) }
                    });
                    assert_eq!(a, b, "{first:?} {second:?} {are_dashes:?}");
                    if a.is_ok() {
                        assert_eq!(at_once.so_far(), one_by_one.so_far());
                    }
                }
            }
        }
        let mut b = Builder::new(1, Size { pieces: 6, strokes: 2, corners: 7 }).unwrap();
        b.corner([0, 5]).unwrap();
        assert_eq!(b.stroke_of(ACROSS, 0), Err("a stroke without an end"));
        assert_eq!(b.dash_of(ACROSS, 0), Err("a stroke without an end"));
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
