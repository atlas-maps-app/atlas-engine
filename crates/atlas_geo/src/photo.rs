//! Photos of the ground, in tiles of [`CELLS`] x [`CELLS`] cells, and how a tile is told after the coarser one that it is a quarter of.
//!
//! **What is in a cell** is how much of the light the ground gives back, in red, green and blue, as sRGB has it. A tile is told as three planes: brightness
//! `(r + 2 g + b) / 4`, and two differences, `(r - b) / 2` and `(2 g - r - b) / 4`, all three in 16ths of one of the 255 steps.
//!
//! **No seam.** Round its own cells a tile has [`HEM`] more rows and columns on every side, the *hem*: the cells of its neighbours. It is told
//! in blocks of 8 x 8, and these begin with the hem. So a block on the border between two tiles lies half in the one and half in the
//! other, and both have it. What comes out of a block depends on what was expected there and what is told of it. Both are the same in
//! both tiles, so they agree about these cells to the last digit, though each is read by itself. (That is so on a face. Over
//! an edge of the cube a tile has the ground that is there as its own face sees it.)
//!
//! **How a tile is told**
//! 1. *What is expected*: the coarser tile with twice as many cells. Each comes out of 4 x 4 coarser ones around it, with the weights -3, 29, 111,
//!    -9 in 128ths each way, the second heaviest being on the farther side. For a whole face, which is a quarter of nothing, it is grey.
//! 2. *Where there is a photo*: yes or no for each corner of the blocks, 34 x 34 of them. In between it comes in little by little
//!    ([`Cells::share`]), so where a photo ends it goes over into what is under it. A block without any such corner has nothing to show, and nothing is told of it.
//! 3. *By what the photo is different*: for each block, row by row from below, and each plane, brightness first, the 64 waves that it consists of (a
//!    cosine transform), in whole steps of a size that is the same for the whole file. The waves become cells first upwards, and 128 of that are one, then
//!    across, and 256 of that are one ([`cells_of`]). Halves are rounded up.
//!
//! **How likely a yes is** is learned, for each of [`PLACES`] kinds of questions, while a tile is told ([`Chances`]). What it begins with stands in the
//! file.

use alloc::{vec, vec::Vec};

/// Cells along a side of a tile.
pub const CELLS: usize = 256;
/// Rows and columns of its neighbours that a tile has on every side.
pub const HEM: usize = 4;
/// Cells along a side with both hems.
pub const SIDE: usize = CELLS + 2 * HEM;
/// Cells along a side of a block.
pub const BLOCK: usize = 8;
/// Blocks along a side.
pub const BLOCKS: usize = SIDE / BLOCK;
/// Corners of blocks along a side.
pub const CORNERS: usize = BLOCKS + 1;
/// Levels that there can be. On the last of so many a cell is 7 cm wide.
pub const MAX_LEVELS: u8 = 20;
/// The largest step that waves may be told in, in 16ths. (That is as much as from black to white.)
pub const MAX_STEP: u16 = 4096;

/// Brightness halfway between black and white, in 16ths.
const GREY: i16 = 128 * 16;
/// No cell goes further than this from nothing, so nothing that is made of cells can grow without end.
const FARTHEST: i32 = 1 << 14;

/// The cells of a tile with its hem.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cells {
    /// Row by row from below, each from the left.
    planes: [Vec<i16>; 3],
    corners: [[bool; CORNERS]; CORNERS],
}

impl Default for Cells {
    fn default() -> Self {
        Self::none()
    }
}

impl Cells {
    /// Without a photo anywhere. What is not there is grey.
    pub fn none() -> Self {
        Self { planes: [GREY, 0, 0].map(|all| vec![all; SIDE * SIDE]), corners: [[false; CORNERS]; CORNERS] }
    }

    /// Red, green and blue of a cell. Row 0 and column 0 are the first ones of the hem.
    pub fn colour(&self, column: usize, row: usize) -> [u8; 3] {
        let at = row * SIDE + column;
        colour(self.planes[0][at], self.planes[1][at], self.planes[2][at])
    }

    /// Whether there is a photo at a corner of the blocks.
    pub fn corner(&self, column: usize, row: usize) -> bool {
        self.corners[row][column]
    }

    /// Whether there is a photo anywhere.
    pub fn is_some(&self) -> bool {
        self.corners.as_flattened().contains(&true)
    }

    /// How much of the photo counts in a cell: 255 is all. Between the four corners around it that changes evenly.
    pub fn share(&self, column: usize, row: usize) -> u8 {
        let (i, j) = (column / BLOCK, row / BLOCK);
        // Of the middle of the cell, in 16ths of a block.
        let [x, y] = [column, row].map(|at| (2 * (at % BLOCK) + 1) as u32);
        let of = |i: usize, j: usize| u32::from(self.corners[j][i]);
        let sum = (of(i, j) * (16 - x) + of(i + 1, j) * x) * (16 - y) + (of(i, j + 1) * (16 - x) + of(i + 1, j + 1) * x) * y;
        ((sum * 255 + 128) >> 8) as u8
    }

    /// Writes red, green, blue and [how much of it counts](Self::share) for all cells and `hem` of the neighbours' ([`HEM`] at the most) on
    /// every side, row by row from below. `out` has four bytes for each of these.
    pub fn write(&self, hem: usize, out: &mut [u8]) {
        let hem = hem.min(HEM);
        let (first, wide) = (HEM - hem, CELLS + 2 * hem);
        for (row, line) in out.chunks_exact_mut(4 * wide).take(wide).enumerate() {
            let row = first + row;
            let [light, warm, green] = [0, 1, 2].map(|plane| &self.planes[plane][row * SIDE + first..][..wide]);
            for (((out, light), warm), green) in line.chunks_exact_mut(4).zip(light).zip(warm).zip(green) {
                let [r, g, b] = colour(*light, *warm, *green);
                out.copy_from_slice(&[r, g, b, 255]);
            }
            let near = [self.corners[row / BLOCK], self.corners[row / BLOCK + 1]];
            if near.as_flattened().contains(&false) {
                line.chunks_exact_mut(4).enumerate().for_each(|(column, out)| out[3] = self.share(first + column, row));
            }
        }
    }
}

fn colour(light: i16, warm: i16, green: i16) -> [u8; 3] {
    let [light, warm, green] = [light, warm, green].map(i32::from);
    let rest = light - green;
    [rest + warm, light + green, rest - warm].map(|sixteenths| ((sixteenths + 8) >> 4).clamp(0, 255) as u8)
}

/// How likely a yes is for each kind of question. Every answer moves that a little, on two ways of which one is quick and one slow. Their
/// middle counts.
#[derive(Clone, Debug)]
pub struct Chances([[u16; 2]; PLACES]);

/// All chances are parts of this.
pub const WHOLE: u32 = 1 << 15;
/// None is less than this, and none is so close to [`WHOLE`].
const LEAST: u32 = 40;

impl Chances {
    /// They begin with so many 256ths, and a half of one.
    pub fn new(first: &[u8; PLACES]) -> Self {
        Self(first.map(|first| [u16::from(first) << 8 | 128; 2]))
    }

    /// In parts of [`WHOLE`].
    #[inline(always)]
    pub fn of(&self, place: usize) -> u32 {
        let [quick, slow] = self.0[place].map(u32::from);
        ((quick + slow) >> 2).clamp(LEAST, WHOLE - LEAST)
    }

    #[inline(always)]
    pub fn learn(&mut self, place: usize, yes: bool) {
        let [quick, slow] = &mut self.0[place];
        if yes {
            *quick += (u16::MAX - *quick) >> 4;
            *slow += (u16::MAX - *slow) >> 7;
        } else {
            *quick -= *quick >> 4;
            *slow -= *slow >> 7;
        }
    }
}

/// The waves of a block in whole steps: first how bright it is as a whole, then row by row, and in each those with more hills across behind the
/// others.
pub type Waves = [i32; BLOCK * BLOCK];

/// Answers the questions that a tile is told by.
///
/// Whoever tells a tile knows what is right, and says it with each question. Whoever reads one does not, and says anything. What counts is the answer.
pub trait Answers {
    /// A question of one of [`PLACES`] kinds.
    fn is(&mut self, place: usize, right: bool) -> bool;
    /// One for which a yes is as likely as a no.
    fn either(&mut self, right: bool) -> bool;
    /// Whether there is a photo at a corner of the blocks, if that is known here.
    fn corner(&self, _column: usize, _row: usize) -> bool {
        false
    }
    /// By what waves the photo is different from what is `expected` in a block, if that is known here.
    fn waves(&self, _plane: usize, _column: usize, _row: usize, _expected: &[i16; BLOCK * BLOCK]) -> Waves {
        [0; BLOCK * BLOCK]
    }
}

/// Kinds of questions.
struct Places;

impl Places {
    /// Whether there is a photo at a corner: by the ones to the left, below, below to the left and below to the right.
    const CORNER: usize = 0;
    /// Whether a block has any waves: by what is in the blocks to the left and below, for brightness. For the differences there are twice as many, by
    /// whether the brightness has any.
    const ANY: usize = Self::CORNER + 16;
    /// How far the last wave is: by plane, by what is in the blocks around, and by how far it is at least.
    const LAST: usize = Self::ANY + 27;
    /// Whether a wave before the last is there: by plane, by how many hills it has, and by the waves with more hills next to it.
    const THERE: usize = Self::LAST + 42;
    /// Whether it is higher than one step: by plane, by whether it is the first one, and by the waves next to it.
    const HIGHER: usize = Self::THERE + 48;
    /// And than two, likewise.
    const HIGHEST: usize = Self::HIGHER + 24;
    /// And than that: by how much it is at least.
    const MORE: usize = Self::HIGHEST + 24;
    const END: usize = Self::MORE + 15;
}

/// So many kinds of questions there are.
pub const PLACES: usize = Places::END;

/// In which order the waves of a block are told, the last one first: by how many hills they have both ways.
pub const ORDER: [u8; BLOCK * BLOCK] = {
    let mut order = [0; BLOCK * BLOCK];
    let (mut at, mut hills) = (0, 0);
    while hills < 2 * BLOCK - 1 {
        // To and fro along each slant.
        let mut i = 0;
        while i <= hills {
            let (row, column) = if hills % 2 == 1 { (i, hills - i) } else { (hills - i, i) };
            if row < BLOCK && column < BLOCK {
                order[at] = (row * BLOCK + column) as u8;
                at += 1;
            }
            i += 1;
        }
        hills += 1;
    }
    order
};

/// The waves along eight cells, as whole numbers. (64 times the root of 8 would be one.)
pub const WAVES: [[i32; BLOCK]; BLOCK] = [
    [64, 64, 64, 64, 64, 64, 64, 64],
    [89, 75, 50, 18, -18, -50, -75, -89],
    [83, 36, -36, -83, -83, -36, 36, 83],
    [75, -18, -89, -50, 50, 89, 18, -75],
    [64, -64, -64, 64, 64, -64, -64, 64],
    [50, -89, 18, 75, -75, -18, 89, -50],
    [36, -83, 83, -36, -36, 83, -83, 36],
    [18, -50, 75, -89, 89, -75, 50, -18],
];

/// What so many steps of so many 16ths make of a block, in 16ths.
///
/// No wave counts for more than 2^15 - 1. With that nothing here goes beyond 32 bits: 32,767 times 479 is what one way makes at the most, a
/// 128th of that goes on, and 479 times that is 59 million.
pub fn cells_of(waves: &Waves, step: u16) -> [i32; BLOCK * BLOCK] {
    let high = |wave: i32| (wave.clamp(-FARTHEST, FARTHEST) * i32::from(step)).clamp(-32_767, 32_767);
    let mut up = [0; BLOCK * BLOCK];
    for (waves, along) in waves.chunks_exact(BLOCK).zip(&WAVES) {
        if waves.iter().all(|wave| *wave == 0) {
            continue;
        }
        for (up, along) in up.chunks_exact_mut(BLOCK).zip(along) {
            up.iter_mut().zip(waves).for_each(|(up, wave)| *up += along * high(*wave));
        }
    }
    let mut out = [0; BLOCK * BLOCK];
    for (up, out) in up.chunks_exact(BLOCK).zip(out.chunks_exact_mut(BLOCK)) {
        for (up, along) in up.iter().zip(&WAVES) {
            let up = (up + 64) >> 7;
            out.iter_mut().zip(along).for_each(|(out, along)| *out += along * up);
        }
        out.iter_mut().for_each(|out| *out = (*out + 128) >> 8);
    }
    out
}

/// Coarser cells along a side that lie under a tile with its hem, and those around them that count as well.
const UNDER: usize = SIDE / 2 + HEM;

/// What is needed while a tile is told.
pub struct Room {
    /// Coarser rows with twice as many cells, in 128ths of a 16th.
    rows: Vec<[i32; SIDE]>,
}

impl Default for Room {
    fn default() -> Self {
        Self { rows: vec![[0; SIDE]; UNDER] }
    }
}

/// Four cells after these weights, for the one before the middle of the third, or behind that of the second.
#[inline(always)]
fn before([a, b, c, d]: [i32; 4]) -> i32 {
    29 * b + 111 * c - 3 * a - 9 * d
}

#[inline(always)]
fn behind([a, b, c, d]: [i32; 4]) -> i32 {
    before([d, c, b, a])
}

/// What is expected of a tile that is a quarter of this one.
fn expected(coarse: &Cells, quarter: u32, room: &mut Room, out: &mut Cells) {
    let [left, below] = [quarter & 1, quarter >> 1 & 1].map(|half| half as usize * CELLS / 2);
    for (coarse, out) in coarse.planes.iter().zip(&mut out.planes) {
        for (row, wide) in room.rows.iter_mut().enumerate() {
            let cells = &coarse[(below + row) * SIDE + left..][..UNDER];
            for (two, near) in wide.chunks_exact_mut(2).zip(cells.windows(5)) {
                let near = |i: usize| i32::from(near[i]);
                two[0] = before([near(0), near(1), near(2), near(3)]);
                two[1] = behind([near(1), near(2), near(3), near(4)]);
            }
        }
        for (two, near) in out.chunks_exact_mut(2 * SIDE).zip(room.rows.windows(5)) {
            let (lower, upper) = two.split_at_mut(SIDE);
            for (column, (lower, upper)) in lower.iter_mut().zip(upper).enumerate() {
                let near = |i: usize| near[i][column];
                // (No cell is further from nothing than 2^14, and the weights are 152 together: 379 million at the most.)
                *lower = ((before([near(0), near(1), near(2), near(3)]) + (1 << 13)) >> 14) as i16;
                *upper = ((behind([near(1), near(2), near(3), near(4)]) + (1 << 13)) >> 14) as i16;
            }
        }
    }
}

/// Makes a tile out of the one that it is a quarter of (as [`Tile::quarter`](crate::cube::Tile::quarter) counts them) and the answers. A whole
/// face is a quarter of nothing. Steps are for the brightness and for the differences, in 16ths.
///
/// Without a photo in it (`is_some`) nothing is asked, and what comes out is what is expected of it. That is needed for its own quarters.
///
/// Whatever the answers are something comes out, and there is an end to the questions: for a wave there are 48 at the most.
pub fn finer(
    coarse: Option<&Cells>,
    quarter: u32,
    is_some: bool,
    steps: [u16; 2],
    by: &mut impl Answers,
    room: &mut Room,
    out: &mut Cells,
) {
    match coarse {
        Some(coarse) => expected(coarse, quarter, room, out),
        None => out.planes.iter_mut().zip([GREY, 0, 0]).for_each(|(plane, all)| plane.fill(all)),
    }
    out.corners = [[false; CORNERS]; CORNERS];
    if !is_some {
        return;
    }
    for row in 0..CORNERS {
        for column in 0..CORNERS {
            let at = |column: Option<usize>, row: Option<usize>| {
                let there = row.and_then(|row| out.corners[row].get(column?).copied());
                usize::from(there.unwrap_or(false))
            };
            let (left, below) = (column.checked_sub(1), row.checked_sub(1));
            let near = at(left, Some(row)) | at(Some(column), below) << 1 | at(left, below) << 2 | at(Some(column + 1), below) << 3;
            let right = by.corner(column, row);
            out.corners[row][column] = by.is(Places::CORNER + near, right);
        }
    }

    // How much is in the blocks of the row below, for each plane.
    let mut under = [[0u8; 3]; BLOCKS];
    for row in 0..BLOCKS {
        let mut left = [0u8; 3];
        for (column, under) in under.iter_mut().enumerate() {
            if !(out.corners[row][column]
                || out.corners[row][column + 1]
                || out.corners[row + 1][column]
                || out.corners[row + 1][column + 1])
            {
                (left, *under) = ([0; 3], [0; 3]);
                continue;
            }
            let start = BLOCK * (row * SIDE + column);
            let mut bright = false;
            for plane in 0..3 {
                let cells = &mut out.planes[plane][start..];
                let mut expected = [0; BLOCK * BLOCK];
                for (own, line) in expected.chunks_exact_mut(BLOCK).zip(cells.chunks(SIDE)) {
                    own.copy_from_slice(&line[..BLOCK]);
                }
                let mut waves = by.waves(plane, column, row, &expected);
                let much = told(by, plane > 0, [left[plane], under[plane]], bright, &mut waves);
                (left[plane], under[plane]) = (much, much);
                bright |= much > 0;
                if much > 0 {
                    let change = cells_of(&waves, steps[usize::from(plane > 0)]);
                    for (line, change) in cells.chunks_mut(SIDE).zip(change.chunks_exact(BLOCK)) {
                        for (cell, change) in line.iter_mut().zip(change) {
                            *cell = (i32::from(*cell) + change).clamp(-FARTHEST, FARTHEST) as i16;
                        }
                    }
                }
            }
        }
    }
}

/// Asks for the waves of a block. `near` is how much is in the blocks to the left and below, 0 to 2, and that is what comes back for this one: nothing,
/// up to three steps together, more. `bright`: the brightness has some there.
fn told(by: &mut impl Answers, differs: bool, near: [u8; 2], bright: bool, waves: &mut Waves) -> u8 {
    let near = near.map(usize::from);
    let plane = usize::from(differs);
    let kind = if differs { 1 + usize::from(bright) } else { 0 };
    if !by.is(Places::ANY + 9 * kind + 3 * near[0] + near[1], waves.iter().any(|wave| *wave != 0)) {
        *waves = [0; BLOCK * BLOCK];
        return 0;
    }
    let last = last(by, Places::LAST + 21 * plane + 7 * (near[0] + near[1]).div_ceil(2), waves);

    // How high each is, up to 4, with room for those that would be beyond the block.
    const WIDE: usize = BLOCK + 2;
    let mut heights = [0u8; WIDE * WIDE];
    let mut sum = 0;
    for (i, at) in ORDER.iter().enumerate().rev() {
        let wave = &mut waves[usize::from(*at)];
        if i > last {
            *wave = 0;
            continue;
        }
        let (column, row) = (usize::from(*at) % BLOCK, usize::from(*at) / BLOCK);
        let here = row * WIDE + column;
        // Those with one or two hills more.
        let more = [1, 2, WIDE, 2 * WIDE, WIDE + 1].iter().map(|further| usize::from(heights[here + further])).sum::<usize>();
        let hills = match column + row {
            0 => 0,
            1..=2 => 1,
            3..=5 => 2,
            _ => 3,
        };
        let right = wave.unsigned_abs();
        if i < last && !by.is(Places::THERE + 24 * plane + 6 * hills + [0, 1, 2, 3, 4, 4, 5][more.min(6)], right > 0) {
            *wave = 0;
            continue;
        }
        let place = 12 * plane + 6 * usize::from(i == 0) + [0, 1, 2, 3, 3, 4, 4, 4, 5][more.min(8)];
        let mut height = 1;
        if by.is(Places::HIGHER + place, right > 1) {
            height = if by.is(Places::HIGHEST + place, right > 2) { 3 + high(by, right.saturating_sub(3)) } else { 2 };
        }
        let falls = by.either(*wave < 0);
        *wave = if falls { -(height as i32) } else { height as i32 };
        heights[here] = height.min(4) as u8;
        sum += height;
    }
    if sum > 3 { 2 } else { 1 }
}

/// How far the last wave of a block is in the [`ORDER`], if there is one: 0, 1, 2, 3 to 4, 5 to 8, and so on up to 33 to 63, and then which of these.
fn last(by: &mut impl Answers, place: usize, waves: &Waves) -> usize {
    let right = ORDER.iter().rposition(|at| waves[usize::from(*at)] != 0).unwrap_or(0);
    let mut kind = 0;
    while kind < 7 && by.is(place + kind, right > if kind < 2 { kind } else { 1 << (kind - 1) }) {
        kind += 1;
    }
    if kind < 3 {
        return kind;
    }
    let first = (1 << (kind - 2)) + 1;
    let more = (0..kind - 2).rev().fold(0, |more, digit| more << 1 | usize::from(by.either(right.wrapping_sub(first) >> digit & 1 == 1)));
    (first + more).min(BLOCK * BLOCK - 1)
}

/// How much more it is: up to 14 one by one. Then how many binary digits one more than the rest has, and those behind the first.
fn high(by: &mut impl Answers, right: u32) -> u32 {
    for more in 0..15 {
        if !by.is(Places::MORE + more as usize, right > more) {
            return more;
        }
    }
    let rest = right.saturating_sub(15) + 1;
    let mut digits = 0;
    while digits < 15 && by.either(rest >> (digits + 1) != 0) {
        digits += 1;
    }
    15 + (0..digits).rev().fold(1, |number, digit| number << 1 | u32::from(by.either(rest >> digit & 1 == 1))) - 1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the definition says, with fractions.
    fn wave(hills: usize, cell: usize) -> f64 {
        let turn = (2 * cell + 1) as f64 * hills as f64 * core::f64::consts::PI / 16.0;
        turn.cos() * if hills == 0 { (1.0f64 / 8.0).sqrt() } else { 0.5 }
    }

    #[test]
    fn whole_numbers_make_the_waves_that_the_definition_says() {
        for (hills, waves) in WAVES.iter().enumerate() {
            for (cell, own) in waves.iter().enumerate() {
                let right = wave(hills, cell) * 64.0 * 8f64.sqrt();
                // (36 is what is furthest off. With it two and six hills have nothing in common, as it has to be.)
                assert!((f64::from(*own) - right).abs() < 1.4, "{hills} {cell}: {own} and not {right}");
            }
        }
        for (one, other) in (0..8).flat_map(|one| (0..one).map(move |other| (one, other))) {
            let common: i32 = WAVES[one].iter().zip(&WAVES[other]).map(|(a, b)| a * b).sum();
            assert!(common.abs() <= 50, "{one} and {other}: {common} of 32,768");
        }
        let mut seed = 5u32;
        let mut random = |below: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) % below
        };
        for _ in 0..500 {
            let (mut waves, step) = ([0; 64], 1 + random(400) as u16);
            for _ in 0..1 + random(12) {
                waves[random(64) as usize] = random(41) as i32 - 20;
            }
            let own = cells_of(&waves, step);
            for (at, own) in own.iter().enumerate() {
                let sum = |(i, high): (usize, &i32)| f64::from(*high) * wave(i / 8, at / 8) * wave(i % 8, at % 8);
                let right = f64::from(step) * waves.iter().enumerate().map(sum).sum::<f64>();
                let most = f64::from(step) * waves.iter().map(|wave| f64::from(wave.abs())).sum::<f64>();
                assert!((f64::from(*own) - right).abs() < 1.0 + 0.004 * most, "{own} and not {right}");
            }
        }
    }

    #[test]
    fn no_wave_is_too_high() {
        for sign in [[1, 1], [-1, -1], [1, -1]] {
            for step in [1, 16, MAX_STEP, u16::MAX] {
                for high in [1, 1000, 1 << 14, i32::MAX] {
                    let mut waves = [0; 64];
                    waves.iter_mut().enumerate().for_each(|(i, wave)| *wave = sign[(i / 8 + i % 8) % 2] * high);
                    assert!(cells_of(&waves, step).iter().all(|cell| cell.abs() < 1 << 18));
                }
            }
        }
    }

    #[test]
    fn what_changes_evenly_is_expected_to_go_on() {
        let mut coarse = Cells::none();
        let slope = |column: f64, row: f64| 3.0 * column - 5.0 * row + 1000.0;
        for (at, cell) in coarse.planes[0].iter_mut().enumerate() {
            *cell = slope((at % SIDE) as f64, (at / SIDE) as f64) as i16;
        }
        let (mut out, mut room) = (Cells::none(), Room::default());
        for quarter in 0..4 {
            expected(&coarse, quarter, &mut room, &mut out);
            for (at, own) in out.planes[0].iter().enumerate() {
                // Where the middle of the finer cell is among the coarser ones. Both begin with a hem of 4 of their own cells.
                let on = |at: usize, half: u32| ((at as f64 + 0.5 - 4.0) / 2.0 + 128.0 * f64::from(half)) + 4.0 - 0.5;
                let right = slope(on(at % SIDE, quarter & 1), on(at / SIDE, quarter >> 1));
                assert!((f64::from(*own) - right).abs() <= 1.0, "{quarter} {at}: {own} and not {right}");
            }
            assert!(out.planes[1].iter().all(|cell| *cell == 0));
        }
    }

    #[test]
    fn colours_come_back_from_their_planes() {
        for (r, g, b) in
            (0..=255).step_by(15).flat_map(|r| (0..=255).step_by(17).flat_map(move |g| (0..=255).step_by(5).map(move |b| (r, g, b))))
        {
            let [light, warm, green] = [4 * (r + 2 * g + b), 8 * (r - b), 4 * (2 * g - r - b)];
            assert_eq!(colour(light, warm, green).map(i16::from), [r, g, b]);
        }
        assert_eq!([colour(i16::MAX, 0, 0), colour(i16::MIN, 0, 0)], [[255; 3], [0; 3]]);
    }
}
