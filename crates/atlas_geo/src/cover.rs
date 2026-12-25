//! What covers the ground, in tiles of [`CELLS`] x [`CELLS`] cells with one class each, and how a tile is
//! told after the coarser one that it is a quarter of.
//!
//! Round its own cells a tile has one more row and column on every side, the *hem*: the cells of its
//! neighbours. With that a border between two classes can be drawn round, or a picture made smaller, without
//! asking for another tile. What is cell (0, 0) here belongs to the hem, and the tile's own first cell is (1, 1).
//!
//! **How a tile is told.** By questions with yes or no for an answer, each after a guess how likely a yes is.
//! The cells come row by row from below, each from the left. Everything that was told before them is known,
//! and the whole coarser tile. For each of its cells there are four here.
//!
//! 1. The tile is cut into blocks of 16 x 16 cells, those over 8 x 8 coarser ones. If all of these and all around them
//!    are of one class, it is asked whether the whole block is. That comes before all cells, block by block.
//! 2. For every cell that is not in such a block: is it of the class of the coarser cell that it is in?
//! 3. If not: is it of the class of one of its neighbours? They are asked one by one, each class once: the cell to the left, the one
//!    below, the coarser neighbour on its own side across, the one up or down, the cell below to the right, the one below to
//!    the left, the coarser neighbour at its corner.
//! 4. If not: is it 0, is it 1, and so on, but for the classes that were asked for already. If only one is left it is that.
//!
//! "On its own side" is: of the four cells in a coarser one, the right ones look to the right, the upper ones up. So the
//! four are told alike.
//!
//! **How likely a yes is** is a sum of learned numbers ([`Weights`]), one out of each of a few tables. [`Tables`] says which
//! number is taken, by what is around. The sum, in 16ths, is the logarithm of how much more likely a yes is than a no
//! ([`chance`]). The numbers stand in the file. Who makes it learns them from its tiles.

use alloc::{vec, vec::Vec};
use core::ops::Range;

/// Cells along a side of a tile.
pub const CELLS: usize = 256;
/// The same with the hem.
pub const SIDE: usize = CELLS + 2;
/// Levels that there can be. On the last of so many a cell is 1.2 m wide.
pub const MAX_LEVELS: u8 = 16;

/// Nobody knows what is there.
pub const UNKNOWN: u8 = 0;
pub const TREES: u8 = 1;
pub const SHRUBS: u8 = 2;
pub const GRASS: u8 = 3;
pub const CROPS: u8 = 4;
pub const BUILT: u8 = 5;
/// Rock, sand, and what else has hardly any plants.
pub const BARE: u8 = 6;
pub const ICE: u8 = 7;
pub const WATER: u8 = 8;
/// Wet ground with herbs.
pub const WETLAND: u8 = 9;
pub const MANGROVES: u8 = 10;
/// Moss and lichen.
pub const MOSS: u8 = 11;
/// Classes that there are.
pub const CLASSES: u8 = 12;

/// Stands where there is no cell: beyond the hem.
const NONE: u8 = CLASSES;
const KINDS: usize = CLASSES as usize;
/// With [`NONE`].
const OR_NONE: usize = KINDS + 1;

/// Cells along a side of a block that is told at once, and coarser cells.
const BLOCK: usize = 16;
const UNDER: usize = BLOCK / 2;
/// Blocks along a side of a tile. The first has 15 cells, the last one 3.
const BLOCKS: usize = SIDE.div_ceil(BLOCK);

/// The classes of the cells of a tile with its hem.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cells(Vec<[u8; SIDE]>);

impl Cells {
    /// So many bytes it takes.
    pub const BYTES: usize = SIDE * SIDE;

    /// All of them of one class.
    pub fn all(class: u8) -> Self {
        Self(vec![[class.min(CLASSES - 1); SIDE]; SIDE])
    }

    /// Of so many classes, row by row from below. There are none of a tile if one of them is no class, or if there
    /// are not as many as a tile has.
    pub fn of(classes: &[u8]) -> Option<Self> {
        let right = classes.len() == Self::BYTES && classes.iter().all(|class| *class < CLASSES);
        right.then(|| Self(classes.chunks_exact(SIDE).filter_map(|row| row.try_into().ok()).collect()))
    }

    /// Row by row from below, each from the left, with the hem.
    pub fn rows(&self) -> &[[u8; SIDE]] {
        &self.0
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_flattened()
    }

    /// Takes the classes of other cells, and no memory.
    pub fn copy_from(&mut self, other: &Self) {
        self.0.copy_from_slice(&other.0);
    }

    /// The class at a place in the tile. `x` and `y` go from 0 to 1, across and up as in
    /// [`Tile::at`](crate::cube::Tile::at).
    pub fn at(&self, x: f64, y: f64) -> u8 {
        let [x, y] = [x, y].map(|at| 1 + ((at * CELLS as f64) as usize).min(CELLS - 1));
        self.0[y][x]
    }

    /// The class that all of them have, if it is one.
    pub fn one(&self) -> Option<u8> {
        let first = self.0[0][0];
        self.as_bytes().iter().all(|class| *class == first).then_some(first)
    }
}

/// Which number of the [`Weights`] is where: where each table begins.
struct Tables;

impl Tables {
    /// Question 2: by which quarter of its coarser cell it is, which of the eight around that are of another class than that,
    /// and which of its own four neighbours.
    const AROUND: usize = 0;
    /// By which of seven of its own neighbours are of another class than that, which three of the coarser ones, and its quarter.
    const NEAR: usize = Self::AROUND + (1 << 14);
    /// By the class of the coarser cell, and of its own neighbours to the left and below.
    const OWN: usize = Self::NEAR + (1 << 12);
    /// The same with the coarser neighbours on its side.
    const COARSE: usize = Self::OWN + KINDS * OR_NONE * OR_NONE;
    /// Question 3: by which quarter it is, and which of its neighbours are of the class that is asked for.
    const LIKE: usize = Self::COARSE + KINDS * OR_NONE * OR_NONE;
    /// By that class and that of the coarser cell.
    const FROM: usize = Self::LIKE + (1 << 11);
    /// By how many were asked for before it, and how many there are after it.
    const RANK: usize = Self::FROM + KINDS * KINDS;
    /// Question 4: by the class that is asked for and that of the coarser cell.
    const OTHER: usize = Self::RANK + 16;
    /// Question 1: by the class, and what became of the blocks to the left and below: not asked for, no, yes.
    const BLOCK: usize = Self::OTHER + KINDS * KINDS;
    const END: usize = Self::BLOCK + 9 * KINDS;
}

/// So many learned numbers there are.
pub const WEIGHTS: usize = Tables::END;

/// The learned numbers: how much each thing that is known speaks for a yes, in 16ths.
pub type Weights = [i8; WEIGHTS];

/// All chances are parts of this.
pub const WHOLE: u32 = 1 << 15;
/// No sum is counted beyond that. It is a chance of 4 in 32,768, 1 in 8,192.
const SURE: i32 = 143;

/// How likely a yes is by the sum of the numbers that speak for it, in parts of [`WHOLE`].
static CHANCES: [u16; 2 * SURE as usize + 1] = {
    // The root of e that a 16th stands for. (The compiler works these out, the same everywhere.)
    const STEP: f64 = 1.064_494_458_917_859_4;
    let mut chances = [0; 2 * SURE as usize + 1];
    let (mut odds, mut i) = (1.0, 0);
    while i <= SURE as usize {
        let yes = (WHOLE as f64 * odds / (1.0 + odds) + 0.5) as u16;
        chances[SURE as usize + i] = yes;
        chances[SURE as usize - i] = WHOLE as u16 - yes;
        odds *= STEP;
        i += 1;
    }
    chances
};

/// How likely a yes is if the numbers that speak for it are so many 16ths together, in parts of [`WHOLE`]: never none,
/// and never all.
#[inline(always)]
pub fn chance(sum: i32) -> u32 {
    u32::from(CHANCES[(sum.clamp(-SURE, SURE) + SURE) as usize])
}

/// Answers the questions that a tile is told by.
pub trait Answers {
    /// Whether all cells in these rows and columns are of this class. What speaks for it are the numbers at these places among
    /// the [`Weights`].
    fn are<const N: usize>(&mut self, class: u8, columns: Range<usize>, rows: Range<usize>, by: [usize; N]) -> bool;
}

/// Coarser cells along a side of what lies under a tile with its hem, and with one more around that.
const PARENTS: usize = CELLS / 2 + 2;
const AROUND: usize = PARENTS + 2;
/// Cells with room for the neighbours beyond the hem.
const WIDE: usize = SIDE + 4;

/// What is needed while a tile is told.
#[derive(Clone, Debug)]
pub struct Room {
    parents: [[u8; AROUND]; AROUND],
    /// Which of the eight neighbours of a coarser cell are of another class: right, above, both, left, below, left
    /// above, right below, both.
    differ: [[u8; PARENTS]; PARENTS],
    /// Of every block: 0 if nobody asks, 1 for a no, 2 for a yes.
    blocks: [[u8; BLOCKS]; BLOCKS],
}

impl Default for Room {
    fn default() -> Self {
        Self { parents: [[NONE; AROUND]; AROUND], differ: [[0; PARENTS]; PARENTS], blocks: [[0; BLOCKS]; BLOCKS] }
    }
}

/// `differ` with the two bits of a pair exchanged, for each of three pairs.
#[inline(always)]
fn exchanged(differ: usize, pairs: [[u32; 2]; 3]) -> usize {
    pairs.into_iter().fold(differ, |bits, [a, b]| {
        let other = (bits >> a ^ bits >> b) & 1;
        bits ^ (other << a | other << b)
    })
}

/// Makes a quarter (as [`Tile::quarter`](crate::cube::Tile::quarter) counts them) of a tile, out of the tile and the answers.
/// A whole face is a quarter of nothing, and told as if that were all [`WATER`].
///
/// Whatever the answers are, every cell gets a class, and there are eleven questions for each at the most.
pub fn finer(coarse: Option<&Cells>, quarter: u32, by: &mut impl Answers, room: &mut Room, out: &mut Cells) {
    let [left, below] = [quarter & 1, quarter >> 1 & 1].map(|i| i as usize * (CELLS / 2));
    // The coarser cells under it, and those around these if there are any.
    for (j, row) in room.parents.iter_mut().enumerate() {
        let there = (below + j).checked_sub(1).filter(|y| *y < SIDE);
        for (i, parent) in row.iter_mut().enumerate() {
            let column = (left + i).checked_sub(1).filter(|x| *x < SIDE);
            *parent = there.zip(column).map_or(NONE, |(y, x)| coarse.map_or(WATER, |coarse| coarse.0[y][x]));
        }
    }
    for (j, row) in room.differ.iter_mut().enumerate() {
        let [below, here, above] = [0, 1, 2].map(|k| &room.parents[j + k]);
        for (i, differ) in row.iter_mut().enumerate() {
            let own = here[i + 1];
            let other = |class: u8| u8::from(class != own && class != NONE);
            *differ = other(here[i + 2])
                | other(above[i + 1]) << 1
                | other(above[i + 2]) << 2
                | other(here[i]) << 3
                | other(below[i + 1]) << 4
                | other(above[i]) << 5
                | other(below[i + 2]) << 6
                | other(below[i]) << 7;
        }
    }

    // The part of a side that a block has.
    let part = |block: usize| (BLOCK * block).saturating_sub(1)..(BLOCK * (block + 1) - 1).min(SIDE);
    for j in 0..BLOCKS {
        for i in 0..BLOCKS {
            let under = |block: usize| UNDER * block..(UNDER * (block + 1)).min(PARENTS);
            // If none has a neighbour of another class, all have the same.
            let alike = room.differ[under(j)].iter().all(|row| row[under(i)].iter().all(|differ| *differ == 0));
            room.blocks[j][i] = if alike {
                let class = room.parents[UNDER * j + 1][UNDER * i + 1].min(CLASSES - 1);
                let before = if i > 0 { room.blocks[j][i - 1] } else { 0 };
                let under = if j > 0 { room.blocks[j - 1][i] } else { 0 };
                let place = (3 * usize::from(before) + usize::from(under)) * KINDS + usize::from(class);
                1 + u8::from(by.are(class, part(i), part(j), [Tables::BLOCK + place]))
            } else {
                0
            };
        }
    }

    // The row that is told, the one below it, and the one below that, with two cells before the first and behind the
    // last one.
    let mut rows = [[NONE; WIDE]; 3];
    for y in 0..SIDE {
        rows.rotate_right(1);
        let [row, lower, lowest] = &mut rows;
        // Of the coarser cells under this row, and whether it is the upper one of two.
        let (j, upper) = (y.div_ceil(2), (y + 1) % 2);
        let (parents, differ) = (&room.parents[j + 1], &room.differ[j]);
        let beyond = &room.parents[j + 2 * upper];
        for (i, block) in room.blocks[(y + 1) / BLOCK].into_iter().enumerate() {
            let columns = part(i);
            if block == 2 {
                row[columns.start + 2..columns.end + 2].fill(parents[UNDER * i + 1].min(CLASSES - 1));
                continue;
            }
            for x in columns {
                let (i, right) = (x.div_ceil(2), (x + 1) % 2);
                let own = parents[i + 1].min(CLASSES - 1);
                let quarter = right + 2 * upper;
                let mut differ = usize::from(differ[i]);
                if differ != 0 {
                    if right == 0 {
                        differ = exchanged(differ, [[0, 3], [2, 5], [6, 7]]);
                    }
                    if upper == 0 {
                        differ = exchanged(differ, [[1, 4], [2, 6], [5, 7]]);
                    }
                }
                // To the left, below, below to the left and to the right, two to the left, two below, below and two to the right.
                let near = [row[x + 1], lower[x + 2], lower[x + 1], lower[x + 3], row[x], lowest[x + 2], lower[x + 4]];
                let other = near.iter().enumerate().fold(0, |bits, (i, class)| bits | usize::from(*class != own && *class != NONE) << i);
                let [across, up, corner] = [parents[i + 2 * right], beyond[i + 1], beyond[i + 2 * right]];
                let from = usize::from(own);
                let two = |a: u8, b: u8| (from * OR_NONE + usize::from(a)) * OR_NONE + usize::from(b);
                let places = [
                    Tables::AROUND + (quarter | differ << 2 | (other & 15) << 10),
                    Tables::NEAR + (other | (differ & 7) << 7 | quarter << 10),
                    Tables::OWN + two(near[0], near[1]),
                    Tables::COARSE + two(across, up),
                ];
                row[x + 2] = if by.are(own, x..x + 1, y..y + 1, places) {
                    own
                } else {
                    another(own, quarter, &near, [across, up, corner], |class, places| match places {
                        Asked::Neighbour(places) => by.are(class, x..x + 1, y..y + 1, places),
                        Asked::Other(place) => by.are(class, x..x + 1, y..y + 1, [place]),
                    })
                };
            }
        }
        out.0[y].copy_from_slice(&row[2..SIDE + 2]);
    }
}

/// By what a class is asked for that is not the one of the coarser cell.
enum Asked {
    Neighbour([usize; 3]),
    Other(usize),
}

/// The class of a cell that has not that of the coarser one. (Few cells come here, so it is not made a part of the one
/// who calls it.)
#[inline(never)]
fn another(own: u8, quarter: usize, near: &[u8; 7], coarse: [u8; 3], mut is: impl FnMut(u8, Asked) -> bool) -> u8 {
    let from = usize::from(own);
    // One bit for each class that was asked for.
    let mut asked = 1u16 << own | 1 << NONE;
    let around = [near[0], near[1], coarse[0], coarse[1], near[3], near[2], coarse[2]];
    let like = [near[0], near[1], near[2], near[3], coarse[0], coarse[1], coarse[2], near[4], near[5]];
    let mut before = 0;
    for class in around {
        if asked >> class & 1 == 1 {
            continue;
        }
        asked |= 1 << class;
        let alike = like.iter().enumerate().fold(0, |bits, (i, other)| bits | usize::from(*other == class) << i);
        let after = around.iter().filter(|class| asked >> **class & 1 == 0).count().min(3);
        let places =
            [Tables::LIKE + (alike | quarter << 9), Tables::FROM + usize::from(class) * KINDS + from, Tables::RANK + before * 4 + after];
        if is(class, Asked::Neighbour(places)) {
            return class;
        }
        before = (before + 1).min(3);
    }
    // There are twelve, and no more than eight were asked for.
    let mut left = (0..CLASSES).filter(|class| asked >> class & 1 == 0);
    let mut last = left.next().unwrap_or(own);
    for next in left {
        if is(last, Asked::Other(Tables::OTHER + from * KINDS + usize::from(last))) {
            return last;
        }
        last = next;
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chances_are_what_the_logarithms_say() {
        for sum in -400..=400 {
            let sure = f64::from(sum).clamp(-143.0, 143.0) / 16.0;
            let right = 32_768.0 / (1.0 + (-sure).exp());
            assert!((f64::from(chance(sum)) - right).abs() <= 0.5 + 1e-6, "{sum}: {} and not {right}", chance(sum));
            assert_eq!(chance(sum) + chance(-sum), WHOLE);
        }
        // Never none and never all, for nothing could be told by such a chance.
        assert_eq!([chance(i32::MIN + 1), chance(i32::MAX)], [4, WHOLE - 4]);
    }

    #[test]
    fn a_tile_is_made_of_as_many_cells_as_it_has() {
        assert_eq!(Cells::of(&[3; 258 * 258]), Some(Cells::all(3)));
        assert_eq!(Cells::of(&[3; 258 * 258 - 1]), None);
        assert_eq!(Cells::of(&[3; 258 * 259]), None);
        let mut classes = vec![3; 258 * 258];
        classes[1000] = 12;
        assert_eq!(Cells::of(&classes), None);
        classes[1000] = 11;
        let cells = Cells::of(&classes).unwrap();
        assert_eq!((cells.rows()[3][226], cells.one(), Cells::all(5).one()), (11, None, Some(5)));
        // The hem is not a part of the tile.
        classes[259] = 1;
        classes[256 * 258 + 256] = 2;
        let cells = Cells::of(&classes).unwrap();
        assert_eq!([(0.0, 0.0), (0.0039, 0.0039), (0.004, 0.0), (1.0, 1.0), (0.996, 0.997)].map(|(x, y)| cells.at(x, y)), [1, 1, 3, 2, 3]);
    }
}
