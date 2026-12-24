//! The heights of the ground, on the tiles of the globe.
//!
//! A tile has a height at each corner of its 128 x 128 cells: a [`Grid`]. Its borders belong to it
//! and to its neighbours, who have the same heights there. Every level has all its tiles.
//!
//! A level is told by how far it is off what the one before it lets expect ([`finer`]). There are
//! four kinds of places, told one after the other, each row by row:
//!
//! 1. those that the coarser grid has too, every second column of every second row;
//! 2. in the same rows those between two of them;
//! 3. in the rows between, those between two of the first;
//! 4. what is left, each in the middle of four of the others.
//!
//! The first are expected where the coarser grid has them, but a little against the bend that the
//! ground has there: that grid is an average, which cuts peaks and fills valleys. The others are
//! expected on smooth curves through those that are known by then. For each height there is a number
//! of whole steps by which it is off. So it is never farther from the truth than half a step, and
//! smooth ground stays smooth: not the height is rounded to steps, only how far it is off.
//!
//! **No cracks.** What is expected on the border of a tile comes from that border alone, and on the
//! edge of a face from the edge. So the tiles on both sides expect the same, are told the same, and
//! have the same. Neither has to look at the other.
//!
//! How far off a height may be is known before it is told, by how far those around it were off, and
//! by how much the ground bends. That is its doubt. It says how the number of steps is packed, not
//! what it is.
//!
//! # Exactly
//!
//! Columns `x` go from the left, rows `y` from below, both from 0 to 128. All numbers are whole,
//! heights are in 64ths of a metre, and `[a / b]` is rounded down, also below 0.
//!
//! ```text
//! height   e + n * step, but not above 2^21 or below -2^21. n is what is told, e what is expected:
//!   1. x, y even       c + [(8 - u - v) / 16]
//!   2. x odd, y even   the curve through the places of the first kind in this row
//!   3. x even, y odd   the curve through those in this column
//!   4. x, y odd        [(2 (l + r + b + a) - q + 2) / 4]
//! c        the coarser grid at column x / 2, 64 more in a right quarter, and row y / 2, 64 more in
//!          an upper one
//! u        how much more than 2 c the two beside it have together, on the left and right border of
//!          the coarser tile 0. v is the same for those below and above it, on the lower and upper
//!          border 0. A whole face has c = u = v = 0
//! l r b a  the heights to the left and right, below and above; q: the four at the corners together
//! curve    three places on each side:         [(3, -25, 150, 150, -25, 3 of them + 128) / 256]
//!          if one side has only two, two:     [(-1, 9, 9, -1 of them + 8) / 16]
//!          if one side has only one, three from there on:   [(3, 6, -1 of them + 4) / 8]
//!
//! doubt    how many binary digits this has, 12 at most:
//!   1. 4 (A + B + C) + [(|u| + |v|) / s] + 8
//!   2. 4 (A + C) + 10 B + 2 (o(-1, 0) + o(1, 0)) + [9 |2 e - l - r| / 2 s] + 1
//!   3. 2 (A + C) + 7 B + o(-1, -1) + o(0, -1) + o(1, -1) + o(-1, 1) + o(0, 1) + o(1, 1)
//!        + [13 |2 e - b - a| / 2 s]
//!   4. 2 (A + C) + 4 B + [9 (o(-1, 0) + o(1, 0) + o(0, -1) + o(0, 1)) / 4]
//!        + [|l + r - b - a| / 2 s]
//! o(i, j)  how large n is at x + i, y + j, without its sign, 255 at most. Before the first row of a
//!          kind it is 0, beside the ends of a row what the last place of that kind there has
//! A B C    o(-2, -2), o(0, -2), o(2, -2)
//! s        the largest power of two that is not above the step. What is divided by s or 2 s counts
//!          4095 at most
//! ```

use alloc::{vec, vec::Vec};
use core::ops::RangeInclusive;

/// Cells along a side of a tile.
pub const CELLS: usize = 128;
/// Heights along a side of a tile.
pub const SIDE: usize = CELLS + 1;
/// Heights are whole numbers, so many to a metre.
pub const METRE: i32 = 64;
/// No ground is lower or higher than that, in metres, on land or under the sea. (The lowest is at
/// -10,935, the highest at 8,849.)
pub const POSSIBLE: RangeInclusive<i16> = -12_000..=9_000;
/// Levels that there can be. On the last of so many a cell is 3 m wide.
pub const MAX_LEVELS: u8 = 16;
/// Doubts go from 0 to one less than this.
pub const DOUBTS: usize = 13;

/// Cells between the places of the first kind, and places in such a row.
const HALF: usize = CELLS / 2;
const EVEN: usize = HALF + 1;
/// No height goes farther from 0, whatever a tile is told. With that no sum here is too large.
const FAR: i32 = 1 << 21;

/// The heights of a tile, in 64ths of a metre.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grid(Vec<[i32; SIDE]>);

impl Grid {
    /// So many bytes it takes.
    pub const BYTES: usize = SIDE * size_of::<[i32; SIDE]>();

    /// All of them 0.
    pub fn flat() -> Self {
        Self(vec![[0; SIDE]; SIDE])
    }

    /// Row by row from the lower border on, each from the left.
    pub fn rows(&self) -> &[[i32; SIDE]] {
        &self.0
    }

    /// How high the ground is at a place in the tile, in metres, as it is to be drawn. Whoever puts
    /// something on it, or must not get below it, asks for this. `x` and `y` go from 0 to 1, across and up
    /// as in [`Tile::at`](crate::cube::Tile::at).
    ///
    /// Each cell is two triangles, always cut from its lower left corner to the upper right one. So every
    /// triangle of a coarser level consists of whole ones of the next finer level, and one surface can
    /// become the other without a jump.
    pub fn ground(&self, x: f64, y: f64) -> f64 {
        let ([a, b, c, d], [x, y]) = self.around(x, y);
        let height = if x >= y { a + (b - a) * x + (d - b) * y } else { a + (d - c) * x + (c - a) * y };
        height / f64::from(METRE)
    }

    /// A height between the four of a cell, straight across and straight up. It takes no side: whichever
    /// way the cell is cut into two triangles, it is between what both ways say. So it is not on the
    /// ground that is drawn, which [`Grid::ground`] knows, and can be 100 m off it in mountains.
    pub fn height(&self, x: f64, y: f64) -> f64 {
        let ([a, b, c, d], [x, y]) = self.around(x, y);
        ((a * (1.0 - x) + b * x) * (1.0 - y) + (c * (1.0 - x) + d * x) * y) / f64::from(METRE)
    }

    /// The heights at the corners of the cell that a place in the tile is in, lower left, lower right,
    /// upper left, upper right, and where between them it is, from 0 to 1 across and up. What is beyond
    /// the tile is at its end.
    fn around(&self, x: f64, y: f64) -> ([f64; 4], [f64; 2]) {
        let place = |at: f64| {
            let at = at.clamp(0.0, 1.0) * CELLS as f64;
            let cell = (at as usize).min(CELLS - 1);
            (cell, at - cell as f64)
        };
        let ((column, x), (row, y)) = (place(x), place(y));
        let [below, above] = [&self.0[row], &self.0[row + 1]];
        ([below[column], below[column + 1], above[column], above[column + 1]].map(f64::from), [x, y])
    }

    /// The lowest and the highest of them.
    pub fn extent(&self) -> [i32; 2] {
        // As two numbers and row by row the compiler takes several heights at once. As one fold over all
        // it took half as long as unpacking the tile.
        let (mut lowest, mut highest) = (i32::MAX, i32::MIN);
        for row in &self.0 {
            for height in row {
                lowest = lowest.min(*height);
                highest = highest.max(*height);
            }
        }
        [lowest, highest]
    }
}

/// Between which heights a tile is, in whole metres: its own, those of all finer tiles in its place,
/// and all that they were made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub lowest: i16,
    pub highest: i16,
}

impl Bounds {
    /// Whether nothing between the other ones is beyond these.
    pub fn hold(self, other: Self) -> bool {
        self.lowest <= other.lowest && other.highest <= self.highest
    }
}

/// Knows by how many steps the heights of a tile are off what is expected.
pub trait Steps {
    /// For a row of places, every second one from `first` on (column and row in the tile): what is
    /// expected there, and the doubts. Fills in the `steps`.
    fn row(&mut self, first: [usize; 2], expected: &[i32], doubts: &[u8], steps: &mut [i32]);
}

/// How many steps heights of a row were off, up to 255. They stand between two copies of those at
/// the ends.
type Off = [u8; EVEN + 2];

/// What [`finer`] works with. Whoever keeps it saves its memory for the next tile.
pub struct Room {
    /// For the four kinds of places.
    heights: [Vec<[i32; EVEN]>; 4],
    off: [Vec<Off>; 4],
}

impl Room {
    /// So many bytes it takes.
    pub const BYTES: usize = 4 * EVEN * (size_of::<[i32; EVEN]>() + size_of::<Off>());
}

impl Default for Room {
    fn default() -> Self {
        Self { heights: [(); 4].map(|()| vec![[0; EVEN]; EVEN]), off: [(); 4].map(|()| vec![[0; EVEN + 2]; EVEN]) }
    }
}

/// The row in work.
struct Row {
    expected: [i32; EVEN],
    /// How much the ground bends there.
    bend: [i32; EVEN],
    doubts: [u8; EVEN],
    steps: [i32; EVEN],
}

impl Row {
    /// Finishes the row, which has so many places, `EVEN` at the most. (Once for all four kinds of them. With what `by`
    /// does it is a large part of [`finer`], and it would be in there four times.)
    #[inline(never)]
    fn told(&mut self, places: usize, by: &mut impl Steps, first: [usize; 2], step: i32, heights: &mut [i32; EVEN], off: &mut Off) {
        let n = places.min(EVEN);
        by.row(first, &self.expected[..n], &self.doubts[..n], &mut self.steps[..n]);
        for i in 0..n {
            heights[i] = self.expected[i].wrapping_add(self.steps[i].wrapping_mul(step)).clamp(-FAR, FAR);
        }
        for i in 0..n {
            off[i + 1] = self.steps[i].unsigned_abs().min(255) as u8;
        }
        off[0] = off[1];
        off[n + 1] = off[n];
    }
}

/// What is to be expected, in 32nds of a step, as a doubt: each stands for twice as much as the one
/// before.
#[inline(always)]
fn doubt(off: u16) -> u8 {
    (16 - off.leading_zeros()).min(DOUBTS as u32 - 1) as u8
}

/// A bend in parts of a step. What is beyond this has the last doubt anyway.
#[inline(always)]
fn bent(bend: i32, shift: u32) -> u16 {
    (bend >> shift).min(4095) as u16
}

/// One in the middle and those beside it.
#[inline(always)]
fn three(off: &Off, i: usize) -> [u16; 3] {
    [off[i], off[i + 1], off[i + 2]].map(u16::from)
}

/// Between a place and the next, on the curve of the fifth degree through six in a row. Beside the
/// ends there are not so many: it is the third degree through four, or the second through three.
#[inline(always)]
fn between(row: &[i32; EVEN], out: &mut [i32; EVEN]) {
    for i in 2..HALF - 2 {
        out[i] = (150 * (row[i] + row[i + 1]) - 25 * (row[i - 1] + row[i + 2]) + 3 * (row[i - 2] + row[i + 3]) + 128) >> 8;
    }
    for i in [1, HALF - 2] {
        out[i] = (9 * (row[i] + row[i + 1]) - (row[i - 1] + row[i + 2]) + 8) >> 4;
    }
    out[0] = (3 * row[0] + 6 * row[1] - row[2] + 4) >> 3;
    out[HALF - 1] = (3 * row[HALF] + 6 * row[HALF - 1] - row[HALF - 2] + 4) >> 3;
}

/// The same between row `j` and the next.
#[inline(always)]
fn between_rows(rows: &[[i32; EVEN]], j: usize, out: &mut [i32; EVEN]) {
    if (2..HALF - 2).contains(&j) {
        let [a, b, c, d, e, f] = [0, 1, 2, 3, 4, 5].map(|i| &rows[j - 2 + i]);
        for i in 0..EVEN {
            out[i] = (150 * (c[i] + d[i]) - 25 * (b[i] + e[i]) + 3 * (a[i] + f[i]) + 128) >> 8;
        }
    } else if j == 1 || j == HALF - 2 {
        let [a, b, c, d] = [0, 1, 2, 3].map(|i| &rows[j - 1 + i]);
        for i in 0..EVEN {
            out[i] = (9 * (b[i] + c[i]) - (a[i] + d[i]) + 8) >> 4;
        }
    } else {
        let [a, b, c] = if j == 0 { [0, 1, 2] } else { [HALF, HALF - 1, HALF - 2] }.map(|j| &rows[j]);
        for i in 0..EVEN {
            out[i] = (3 * a[i] + 6 * b[i] - c[i] + 4) >> 3;
        }
    }
}

/// Makes the heights of a quarter (as [`Tile::quarter`](crate::cube::Tile::quarter) counts them) of
/// a tile, out of the tile's own and of how many steps they are off what is expected. A step is so
/// many 64ths of a metre, 1 at least. A whole face is a quarter of nothing, and told by itself.
pub fn finer(coarse: Option<&Grid>, quarter: u32, step: i32, by: &mut impl Steps, room: &mut Room, out: &mut Grid) {
    let shift = step.max(1).ilog2();
    let flat = [0; SIDE];
    let coarse = |y: usize| coarse.map_or(&flat, |grid| &grid.0[y]);
    // Where the quarter begins in the coarser grid.
    let [left, below] = [quarter & 1, quarter >> 1 & 1].map(|i| i as usize * HALF);
    let [first, across, up, middle] = &mut room.heights;
    let [first_off, across_off, up_off, middle_off] = &mut room.off;
    let mut row = Row { expected: [0; EVEN], bend: [0; EVEN], doubts: [0; EVEN], steps: [0; EVEN] };
    let none: Off = [0; EVEN + 2];

    for j in 0..EVEN {
        let y = below + j;
        let here = coarse(y);
        // How far those beside each are from it, together. On the border of the coarser tile only
        // those along it count, at its corners none.
        let mut bends = [[0; EVEN]; 2];
        for (x, bend) in (left..).zip(&mut bends[0]) {
            if x != 0 && x != CELLS {
                *bend = here[x - 1] + here[x + 1] - 2 * here[x];
            }
        }
        if y != 0 && y != CELLS {
            let (before, next) = (coarse(y - 1), coarse(y + 1));
            for i in 0..EVEN {
                bends[1][i] = before[left + i] + next[left + i] - 2 * here[left + i];
            }
        }
        for i in 0..EVEN {
            row.expected[i] = here[left + i] + ((8 - bends[0][i] - bends[1][i]) >> 4);
            row.bend[i] = bends[0][i].abs() + bends[1][i].abs();
        }
        let before = if j == 0 { &none } else { &first_off[j - 1] };
        for i in 0..EVEN {
            let [a, b, c] = three(before, i);
            row.doubts[i] = doubt(4 * (a + b + c) + bent(row.bend[i], shift) + 8);
        }
        row.told(EVEN, by, [0, 2 * j], step, &mut first[j], &mut first_off[j]);
    }

    for j in 0..EVEN {
        let here = &first[j];
        between(here, &mut row.expected);
        for i in 0..HALF {
            row.bend[i] = (2 * row.expected[i] - here[i] - here[i + 1]).abs();
        }
        let before = if j == 0 { &none } else { &across_off[j - 1] };
        for i in 0..HALF {
            let [a, b, c] = three(before, i);
            let [_, d, e] = three(&first_off[j], i);
            row.doubts[i] = doubt(4 * (a + c) + 10 * b + 2 * (d + e) + bent(9 * row.bend[i], shift + 1) + 1);
        }
        row.told(HALF, by, [1, 2 * j], step, &mut across[j], &mut across_off[j]);
    }

    for j in 0..HALF {
        between_rows(first, j, &mut row.expected);
        for i in 0..EVEN {
            row.bend[i] = (2 * row.expected[i] - first[j][i] - first[j + 1][i]).abs();
        }
        let before = if j == 0 { &none } else { &up_off[j - 1] };
        for i in 0..EVEN {
            let [a, b, c] = three(before, i);
            let ([_, d, _], [_, e, _]) = (three(&first_off[j], i), three(&first_off[j + 1], i));
            let ([f, g, _], [h, k, _]) = (three(&across_off[j], i), three(&across_off[j + 1], i));
            row.doubts[i] = doubt(2 * (a + c) + 7 * b + d + e + f + g + h + k + bent(13 * row.bend[i], shift + 1));
        }
        row.told(EVEN, by, [0, 2 * j + 1], step, &mut up[j], &mut up_off[j]);
    }

    for j in 0..HALF {
        for i in 0..HALF {
            let beside = [up[j][i] + up[j][i + 1], across[j][i] + across[j + 1][i]];
            let corners = first[j][i] + first[j][i + 1] + first[j + 1][i] + first[j + 1][i + 1];
            row.expected[i] = (2 * (beside[0] + beside[1]) - corners + 2) >> 2;
            row.bend[i] = (beside[0] - beside[1]).abs();
        }
        let before = if j == 0 { &none } else { &middle_off[j - 1] };
        for i in 0..HALF {
            let [a, b, c] = three(before, i);
            let ([_, d, _], [_, e, _], [_, f, g]) = (three(&across_off[j], i), three(&across_off[j + 1], i), three(&up_off[j], i));
            row.doubts[i] = doubt(2 * (a + c) + 4 * b + ((9 * (d + e + f + g)) >> 2) + bent(row.bend[i], shift + 1));
        }
        row.told(HALF, by, [1, 2 * j + 1], step, &mut middle[j], &mut middle_off[j]);
    }

    for (j, two) in out.0.chunks_mut(2).enumerate() {
        for (row, (even, odd)) in two.iter_mut().zip([(&first[j], &across[j]), (&up[j], &middle[j])]) {
            for i in 0..HALF {
                row[2 * i] = even[i];
                row[2 * i + 1] = odd[i];
            }
            row[CELLS] = even[HALF];
        }
    }
}
