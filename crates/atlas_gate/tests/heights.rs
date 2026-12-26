//! Heights in tiles, out of files that are written here after what the documents say
//! (`docs/parts/heights.md`, `crates/atlas_gate/src/heights.rs`): place by place, slowly. The engine
//! must have the same heights, to the last digit.
#![forbid(unsafe_code)]

use atlas_gate::{Heights, Refused, Unpacked, Why};
use atlas_geo::cube::{FACES, Tile};
use atlas_geo::heights::{Bounds, CELLS, Grid, Room, SIDE};
use atlas_measure::{AllocScope, CountingAlloc, HeldScope};
use std::collections::HashMap;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// SplitMix64: the same numbers on every machine.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    /// From `-most` to `most`.
    fn within(&mut self, most: i64) -> i64 {
        self.below(2 * most as u64 + 1) as i64 - most
    }
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |sum, byte| (0..8).fold(sum ^ u32::from(*byte), |sum, _| sum >> 1 ^ (0xedb8_8320 & (sum & 1).wrapping_neg())))
}

/// 64ths of a metre: rows from below, each from the left.
type Rows = Vec<Vec<i64>>;

/// A number of steps, how much it was in doubt, and which one it is in its row.
type Number = (i64, usize, usize);

/// Kinds of numbers, and for each doubt their chances.
const KINDS: usize = 63;
type Chances = Vec<Vec<u64>>;

/// To the nearest whole number, halves up.
fn rounded(x: f64) -> i64 {
    (x + 0.5).floor() as i64
}

/// What the curve of the lowest degree through these heights, two places from each to the next, has
/// so many places behind the first (after Lagrange).
fn curve(heights: &[i64], x: f64) -> f64 {
    let weight = |i: usize| -> f64 {
        let other = |j: usize| (x - 2.0 * j as f64) / (2.0 * i as f64 - 2.0 * j as f64);
        (0..heights.len()).filter(|j| *j != i).map(other).product()
    };
    // Weights are whole 256ths. With that every digit is right.
    heights.iter().enumerate().map(|(i, height)| (256.0 * weight(i)).round() / 256.0 * *height as f64).sum()
}

/// What is expected at an odd place of a line whose even places are known: by six of them, beside
/// the ends by four, at the ends by three.
fn between(line: &dyn Fn(usize) -> i64, at: usize) -> i64 {
    let (first, count) = match at {
        1 => (0, 3),
        3 => (0, 4),
        125 => (122, 4),
        127 => (124, 3),
        _ => (at - 5, 6),
    };
    let heights: Vec<i64> = (0..count).map(|i| line(first + 2 * i)).collect();
    rounded(curve(&heights, (at - first) as f64))
}

/// The heights of a quarter of a tile. `tell` says of each place by how many steps it is off, if it
/// is told where that is, what is expected there, and how much that is in doubt.
fn told(coarse: &Rows, quarter: usize, step: i64, tell: &mut dyn FnMut([usize; 2], i64, usize) -> i64) -> Rows {
    let mut heights = vec![vec![0i64; SIDE]; SIDE];
    let mut off = vec![vec![0i64; SIDE]; SIDE];
    let digits = |n: i64| (0..63).filter(|digit| n >> digit > 0).count();
    for (first_x, first_y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        for y in (first_y..SIDE).step_by(2) {
            for x in (first_x..SIDE).step_by(2) {
                // By how many steps one was off. Beside the ends of a row the last one stands for the next,
                // and before the first row there are none.
                let near = |right: i64, up: i64| -> i64 {
                    let (x, y) = (x as i64 + right, y as i64 + up);
                    let end = x.rem_euclid(2);
                    if y < 0 { 0 } else { off[y as usize][x.clamp(end, CELLS as i64 - end) as usize] }
                };
                // Together, each so many times.
                let sum = |all: &[(i64, i64, i64)]| -> i64 { all.iter().map(|(times, right, up)| times * near(*right, *up)).sum() };
                let (expected, bend, others) = match (first_x, first_y) {
                    (0, 0) => {
                        let (x, y) = (quarter % 2 * 64 + x / 2, quarter / 2 * 64 + y / 2);
                        let here = coarse[y][x];
                        let across = if x % CELLS == 0 { 0 } else { coarse[y][x - 1] + coarse[y][x + 1] - 2 * here };
                        let up = if y % CELLS == 0 { 0 } else { coarse[y - 1][x] + coarse[y + 1][x] - 2 * here };
                        let bend = (across.abs() + up.abs()) as f64;
                        (here + rounded((across + up) as f64 / -16.0), bend, 8 + sum(&[(4, -2, -2), (4, 0, -2), (4, 2, -2)]))
                    }
                    (1, 0) => {
                        let expected = between(&|x| heights[y][x], x);
                        let bend = (2 * expected - heights[y][x - 1] - heights[y][x + 1]).abs() as f64 * 4.5;
                        (expected, bend, 1 + sum(&[(4, -2, -2), (10, 0, -2), (4, 2, -2), (2, -1, 0), (2, 1, 0)]))
                    }
                    (0, 1) => {
                        let expected = between(&|y| heights[y][x], y);
                        let bend = (2 * expected - heights[y - 1][x] - heights[y + 1][x]).abs() as f64 * 6.5;
                        let around = [(1, -1, -1), (1, 0, -1), (1, 1, -1), (1, -1, 1), (1, 0, 1), (1, 1, 1)];
                        (expected, bend, sum(&[(2, -2, -2), (7, 0, -2), (2, 2, -2)]) + sum(&around))
                    }
                    _ => {
                        let [row, column] = [heights[y][x - 1] + heights[y][x + 1], heights[y - 1][x] + heights[y + 1][x]];
                        let corners = heights[y - 1][x - 1] + heights[y - 1][x + 1] + heights[y + 1][x - 1] + heights[y + 1][x + 1];
                        let around = sum(&[(1, -1, 0), (1, 1, 0), (1, 0, -1), (1, 0, 1)]) as f64 * 2.25;
                        let others = sum(&[(2, -2, -2), (4, 0, -2), (2, 2, -2)]) + around.floor() as i64;
                        (rounded((2 * (row + column) - corners) as f64 / 4.0), (row - column).abs() as f64 * 0.5, others)
                    }
                };
                // In parts of a step, but of the power of two that is not above it.
                let bend = (bend / f64::from(1 << (digits(step) - 1))).floor().min(4095.0) as i64;
                let steps = tell([x, y], expected, digits(others + bend).min(12));
                heights[y][x] = expected + steps * step;
                off[y][x] = steps.abs().min(255);
            }
        }
    }
    heights
}

/// The kind of a number, the digits behind it, and how many there are.
fn kind(number: i64) -> (usize, u64, u32) {
    if number.abs() <= 7 {
        return ((number + 7) as usize, 0, 0);
    }
    let digits = format!("{:b}", number.abs());
    let more = &digits[2..];
    let kind = 15 + 4 * (digits.len() - 4) + 2 * usize::from(&digits[..2] == "11") + usize::from(number < 0);
    (kind, u64::from_str_radix(more, 2).unwrap(), more.len() as u32)
}

/// Numbers as they are in the file. The last one is put into its state first.
fn packed(chances: &Chances, numbers: &[Number]) -> Vec<u8> {
    let mut states = [65_536u64; 4];
    let mut words: Vec<u16> = Vec::new();
    for (number, doubt, place) in numbers.iter().rev() {
        let (kind, more, digits) = kind(*number);
        let (chance, begin) = (chances[*doubt][kind], chances[*doubt][..kind].iter().sum::<u64>());
        assert!(chance > 0, "nobody expects {number}");
        let state = &mut states[place % 4];
        // What comes out of a state is below 65536 after that exactly if a word has to be put behind it.
        let mut given = |state: u64, after: &dyn Fn(u64) -> u64| {
            let whole = after(state);
            if whole < 1 << 32 {
                return whole;
            }
            words.push((state % 65_536) as u16);
            after(state / 65_536)
        };
        *state = given(*state, &|state| (state << digits) + more);
        *state = given(*state, &|state| state / chance * 1024 + state % chance + begin);
    }
    let states = states.into_iter().flat_map(|state| (state as u32).to_le_bytes());
    states.chain(words.into_iter().rev().flat_map(u16::to_le_bytes)).collect()
}

/// A file before it is written.
#[derive(Clone)]
struct File {
    steps: Vec<u16>,
    chances: Chances,
    /// What each has, and in halves of a metre how far it is off the ground.
    tiles: Vec<(Vec<u8>, Bounds, u16)>,
}

impl File {
    fn beginning(&self) -> Vec<u8> {
        let mut out = b"HEIGHTS\x01".to_vec();
        out.extend([self.steps.len() as u8, 1]);
        out.extend(self.steps.iter().flat_map(|step| step.to_le_bytes()));
        out.extend(self.chances.iter().flatten().flat_map(|chance| (*chance as u16).to_le_bytes()));
        for (bytes, bounds, off) in &self.tiles {
            out.extend((bytes.len() as u16).to_le_bytes());
            out.extend(bounds.lowest.to_le_bytes());
            out.extend(bounds.highest.to_le_bytes());
            out.extend(off.to_le_bytes());
            out.extend(crc32(bytes).to_le_bytes());
        }
        out
    }

    /// Where the bytes of a tile are.
    fn range(&self, tile: usize) -> std::ops::Range<usize> {
        let begin = |tile: usize| self.beginning().len() + 4 + self.tiles[..tile].iter().map(|tile| tile.0.len()).sum::<usize>();
        begin(tile)..begin(tile + 1)
    }

    fn written(&self) -> Vec<u8> {
        let mut out = self.beginning();
        out.extend(crc32(&out).to_le_bytes());
        out.extend(self.tiles.iter().flat_map(|tile| &tile.0));
        out
    }
}

/// All tiles in the order of the file.
fn tiles(levels: u8) -> Vec<Tile> {
    let mut all: Vec<Tile> = (0..FACES).map(Tile::whole).collect();
    let mut i = 0;
    while all[i].level + 1 < levels {
        all.extend([0, 1, 2, 3].map(|quarter| all[i].quarter(quarter)));
        i += 1;
    }
    all
}

/// Chances of which some are a hundred times the others. No kind has none.
fn chances(r: &mut Random) -> Chances {
    let one = |_| {
        let weights: Vec<u64> = (0..KINDS).map(|_| 1 << r.below(7)).collect();
        let sum: u64 = weights.iter().sum();
        let mut chances: Vec<u64> = weights.iter().map(|weight| 1 + weight * (1024 - KINDS as u64) / sum).collect();
        chances[7] += 1024 - chances.iter().sum::<u64>();
        chances
    };
    (0..13).map(one).collect()
}

/// A file of heights that some program in the world might have written, and what is in its tiles.
fn example(r: &mut Random, levels: u8) -> (File, Vec<Rows>) {
    let chances = chances(r);
    let mut steps = vec![];
    for _ in 0..levels {
        let digits = 1 + r.below(15);
        steps.push(1 + r.below(1 << digits) as u16);
    }
    // From mountains without any order to a plain. (What is expected between heights can be 1.4 times
    // as far from 0, and it must be possible.)
    let (mut middle, mut rough) = (0, 0);
    file_of(steps, chances, &mut |_, place, expected, step| {
        if place == [0, 0] {
            (middle, rough) = (r.within(2500 * 64), r.below(2500 * 64) as i64 >> r.below(20));
        }
        let height = middle + r.within(rough);
        rounded((height - expected) as f64 / step as f64).clamp(-32_767, 32_767)
    })
}

/// The file in which every place of every tile is so many steps off: `tell` is told which tile it is,
/// where in it, what is expected there, and how long a step is.
fn file_of(steps: Vec<u16>, chances: Chances, tell: &mut dyn FnMut(usize, [usize; 2], i64, i64) -> i64) -> (File, Vec<Rows>) {
    let all = tiles(steps.len() as u8);
    let mut file = File { steps, chances, tiles: vec![] };
    let mut heights: Vec<Rows> = Vec::new();
    for (i, tile) in all.iter().enumerate() {
        let flat = vec![vec![0; SIDE]; SIDE];
        let (coarse, quarter) = if i < 6 { (&flat, 0) } else { (&heights[(i - 6) / 4], (i - 6) % 4) };
        let step = i64::from(file.steps[usize::from(tile.level)]);
        let mut numbers = Vec::new();
        let rows = told(coarse, quarter, step, &mut |place, expected, doubt| {
            let steps = tell(i, place, expected, step);
            numbers.push((steps, doubt, place[0] / 2));
            steps
        });
        file.tiles.push((packed(&file.chances, &numbers), bounds(&rows), 0));
        heights.push(rows);
    }
    // A tile has room for everything that is in its quarters.
    for i in (6..all.len()).rev() {
        let (own, coarser) = (file.tiles[i].1, &mut file.tiles[(i - 6) / 4].1);
        *coarser = Bounds { lowest: coarser.lowest.min(own.lowest), highest: coarser.highest.max(own.highest) };
    }
    // Any number that is possible: nothing here says where the ground is.
    for (i, (_, bounds, off)) in file.tiles.iter_mut().enumerate() {
        *off = (7919 * i % most_off(*bounds)) as u16;
    }
    (file, heights)
}

/// A tile and the ground are not farther apart than from its lowest to its highest place, and in halves
/// of a metre that is one less than this.
fn most_off(bounds: Bounds) -> usize {
    2 * (i32::from(bounds.highest) - i32::from(bounds.lowest)) as usize + 1
}

/// In whole metres.
fn bounds(rows: &Rows) -> Bounds {
    let metres = || rows.iter().flatten().map(|height| *height as f64 / 64.0);
    Bounds { lowest: metres().fold(f64::MAX, f64::min).floor() as i16, highest: metres().fold(f64::MIN, f64::max).ceil() as i16 }
}

fn same(grid: &Grid, rows: &Rows) -> bool {
    grid.rows().iter().flatten().map(|height| i64::from(*height)).eq(rows.iter().flatten().copied())
}

/// Enough memory for all files here.
const LIMIT: usize = 2 << 20;

fn open(file: &[u8]) -> Result<Heights, Refused> {
    let beginning = Heights::beginning(file, LIMIT)?.min(file.len());
    Heights::new(&file[..beginning], file.len() as u64, LIMIT)
}

/// What is wrong with a file, for somebody who reads all of it.
fn wrong(file: &[u8]) -> Option<Refused> {
    let heights = match open(file) {
        Ok(heights) => heights,
        Err(refused) => return Some(refused),
    };
    let mut way = heights.way(file);
    tiles(heights.levels()).into_iter().find_map(|tile| way.to(tile).err())
}

#[test]
fn e2e_heights_in_tiles_come_out_as_they_went_in() {
    let mut r = Random(1);
    for levels in [1, 2, 3, 1, 1, 2] {
        let (file, expected) = example(&mut r, levels);
        let written = file.written();
        let heights = open(&written).unwrap();
        assert_eq!(heights.levels(), levels);
        for (level, step) in file.steps.iter().enumerate() {
            assert_eq!(heights.error(level as u8), Ok(f64::from(*step) / 128.0), "half a step");
        }
        let (all, mut way) = (tiles(levels), heights.way(&written));
        // One after the other, then as they come. (The same one twice, and one after its own quarter.)
        let order: Vec<usize> = (0..all.len()).chain((0..2 * all.len()).map(|_| r.below(all.len() as u64) as usize)).collect();
        for i in order {
            assert!(same(way.to(all[i]).unwrap(), &expected[i]), "{:?} of {levels} levels", all[i]);
            let (_, bounds, off) = file.tiles[i];
            assert_eq!((heights.bounds(all[i]), heights.off(all[i])), (Ok(bounds), Ok(f64::from(off) / 2.0)));
        }
    }

    // Ground of which nothing is as it is expected, and then all of it. Its bends are the only doubt.
    let chances = chances(&mut r);
    let (file, expected) = file_of(vec![7, 1], chances, &mut |tile, _, _, _| if tile < 6 { r.within(9000) } else { 0 });
    let written = file.written();
    let heights = open(&written).unwrap();
    let mut way = heights.way(&written);
    for (tile, expected) in tiles(2).into_iter().zip(&expected) {
        assert!(same(way.to(tile).unwrap(), expected), "{tile:?}");
    }

    // Nothing else can be: every number has all of the chances, and nothing has to be said.
    let sure: Vec<u64> = (0..KINDS).map(|kind| if kind == 7 { 1024 } else { 0 }).collect();
    let (file, _) = file_of(vec![1, 1], vec![sure; 13], &mut |_, _, _, _| 0);
    assert!(file.tiles.iter().all(|tile| tile.0 == [0, 0, 1, 0].repeat(4)));
    let written = file.written();
    let heights = open(&written).unwrap();
    let mut way = heights.way(&written);
    assert!(tiles(2).into_iter().all(|tile| way.to(tile).unwrap().extent() == [0, 0]));
}

/// Whoever asks for tiles knows at once what has to be read, and may read it in any order, several tiles
/// at the same time. Nothing goes wrong by that, and nothing is waited for but what a tile is told by.
#[test]
fn e2e_only_the_part_of_a_file_that_is_asked_for_is_read() {
    let mut r = Random(2);
    let (file, expected) = example(&mut r, 3);
    let written = file.written();
    let beginning = Heights::beginning(&written[..10], LIMIT).unwrap();
    assert_eq!(beginning, file.beginning().len() + 4, "ten bytes say how long it is");
    let heights = Heights::new(&written[..beginning], written.len() as u64, LIMIT).unwrap();
    let all = tiles(3);
    let of = |i: usize| (all[i], file.range(i).start as u64..file.range(i).end as u64);
    // The third face, its second quarter, the fourth quarter of that, and the last tile of all.
    let quarter = 6 + 4 * 2 + 1;
    let quarters = 30 + 4 * (quarter - 6);
    for parts in [&[2][..], &[2, quarter], &[2, quarter, quarters + 3], &[5, 29, 125]] {
        let tile = all[parts[parts.len() - 1]];
        assert!(heights.parts(tile).unwrap().eq(parts.iter().map(|part| of(*part))), "{tile:?}");
        assert_eq!(heights.range(tile), Ok(of(parts[parts.len() - 1]).1));
    }

    // Everything is under way. What comes before the tile that it is a quarter of has to wait.
    let mut under_way: Vec<usize> = (0..all.len()).collect();
    let mut there: HashMap<Tile, Unpacked> = HashMap::new();
    let (mut room, mut waited) = (Room::default(), 0);
    while !under_way.is_empty() {
        let i = under_way.swap_remove(r.below(under_way.len() as u64) as usize);
        let above = all[i].within().map(|(coarser, _)| there.get(&coarser));
        if matches!(above, Some(None)) {
            under_way.push(i);
            waited += 1;
            continue;
        }
        let mut own = Unpacked::default();
        assert_eq!((own.tile(), own.grid()), (None, None));
        let grid = heights.read(all[i], &written[file.range(i)], above.flatten(), &mut room, &mut own).unwrap();
        assert!(same(grid, &expected[i]), "{:?}", all[i]);
        assert!(own.tile() == Some(all[i]) && same(own.grid().unwrap(), &expected[i]));
        there.insert(all[i], own);
    }
    assert!(waited > 20 && there.len() == all.len(), "{waited}");

    // Nor does it change anything in what is known of the file: two may ask at once.
    std::thread::scope(|scope| {
        for turn in [1, 5] {
            let (heights, written, all, expected) = (&heights, &written, &all, &expected);
            scope.spawn(move || {
                let mut way = heights.way(written);
                assert!((0..all.len()).all(|i| same(way.to(all[turn * i % 126]).unwrap(), &expected[turn * i % 126])));
            });
        }
    });
}

#[test]
fn e2e_every_broken_rule_of_a_file_of_heights_is_named() {
    let mut r = Random(3);
    let (good, _) = example(&mut r, 2);
    let written = good.written();
    assert_eq!(wrong(&written), None);
    let (bad, not) = (Why::Malformed, Why::Unsupported);
    let refuse = |at: usize, why: Why| Some(Refused { at, why });

    // Its first bytes.
    for (at, byte, why) in [
        (0, b'h', bad("something else than heights")),
        (6, b'T', bad("something else than heights")),
        (7, 0, not("another version than 1 or 2")),
        (7, 3, not("another version than 1 or 2")),
        (7, 255, not("another version than 1 or 2")),
        (8, 0, bad("no such number of levels")),
        (8, 17, bad("no such number of levels")),
        (8, 255, bad("no such number of levels")),
        // So many would need more memory than there may be.
        (8, 8, Why::TooLarge),
        (8, 16, Why::TooLarge),
        (9, 0, not("heights that are not over the geoid EGM2008")),
        (9, 2, not("heights that are not over the geoid EGM2008")),
        (9, 255, not("heights that are not over the geoid EGM2008")),
    ] {
        let mut file = written.clone();
        file[at] = byte;
        assert_eq!(wrong(&file), refuse(if at < 7 { 0 } else { at }, why), "{byte} at {at}");
        assert_eq!(Heights::beginning(&file[..10], LIMIT).err(), wrong(&file));
    }
    let end = good.beginning().len();
    let mut file = written.clone();
    file[end] ^= 1;
    assert_eq!(wrong(&file), refuse(end, Why::Damaged));

    // What follows them. (Every other sum is right.)
    let with = |change: &dyn Fn(&mut File)| {
        let mut file = good.clone();
        change(&mut file);
        wrong(&file.written())
    };
    for level in 0..2 {
        assert_eq!(with(&|file| file.steps[level] = 0), refuse(10 + 2 * level, bad("a step of 0")));
    }
    let others = bad("chances that are not 1024 together");
    let table = |doubt: usize| 10 + 4 + 2 * KINDS * doubt;
    for doubt in [0, 5, 12] {
        // What is missing is noticed in the end, what is too much where it does not fit.
        assert_eq!(with(&|file| file.chances[doubt][20] -= 1), refuse(table(doubt), others));
        assert_eq!(with(&|file| file.chances[doubt][20] += 1), refuse(table(doubt) + 2 * 62, others));
        assert_eq!(with(&|file| file.chances[doubt][20] = 65_535), refuse(table(doubt) + 2 * 20, others));
    }
    let entry = |tile: usize| table(13) + 12 * tile;
    let impossible = bad("no possible heights");
    let farther = bad("a tile that is farther off the ground than both can be apart");
    let beyond = bad("a tile beyond the heights of the one it is a quarter of");
    for tile in [0, 5, 6, 29] {
        let bounds = |lowest: i16, highest: i16| with(&|file| file.tiles[tile].1 = Bounds { lowest, highest });
        assert_eq!(bounds(5, 4), refuse(entry(tile) + 2, impossible));
        assert_eq!(bounds(-12_001, 4), refuse(entry(tile) + 2, impossible));
        assert_eq!(bounds(5, 9_001), refuse(entry(tile) + 2, impossible));
        assert_eq!(bounds(i16::MIN, i16::MAX), refuse(entry(tile) + 2, impossible));
        let off = |off: usize| with(&|file| file.tiles[tile].2 = off as u16);
        let most = most_off(good.tiles[tile].1);
        assert_eq!(off(most - 1), None);
        assert_eq!(off(most), refuse(entry(tile) + 6, farther));
        assert_eq!(off(65_535), refuse(entry(tile) + 6, farther));
    }
    // The last quarter of the third face, a metre lower or higher than what the face says.
    let quarter = 6 + 4 * 2 + 3;
    let Bounds { lowest, highest } = good.tiles[2].1;
    for (low, high, refused) in
        [(lowest, highest, false), (lowest - 1, highest, true), (lowest, highest + 1, true), (lowest + 1, highest - 1, false)]
    {
        let mut file = good.clone();
        file.tiles[quarter] = (vec![], Bounds { lowest: low, highest: high }, 0);
        let opened = open(&file.written()).err();
        assert_eq!(opened, refuse(entry(quarter) + 2, beyond).filter(|_| refused), "{low} to {high} in {lowest} to {highest}");
    }
    let mut longer = written.clone();
    longer.push(0);
    assert_eq!(wrong(&longer), refuse(written.len(), bad("more after the end")));

    // Tiles.
    let begin = |tile: usize| good.range(tile).start;
    let elsewhere = bad("numbers that end elsewhere than their bytes");
    for tile in [0, 3, 6, 29] {
        let long = good.tiles[tile].0.len();
        let change = |change: &dyn Fn(&mut Vec<u8>)| with(&|file| change(&mut file.tiles[tile].0));
        let mut file = written.clone();
        file[begin(tile) + long / 2] ^= 0x10;
        assert_eq!(wrong(&file), refuse(begin(tile), Why::Damaged));
        for short in [0, 1, 15] {
            assert_eq!(change(&|bytes| bytes.truncate(short)), refuse(begin(tile) + short, Why::Truncated), "{short} bytes");
        }
        // With a word less the last numbers are others, or the states do not end as they began.
        assert_eq!(change(&|bytes| bytes.truncate(long - 2)), refuse(begin(tile) + long - 2, elsewhere));
        assert_eq!(change(&|bytes| bytes.truncate(long - 1)), refuse(begin(tile) + long - 1, elsewhere));
        assert_eq!(change(&|bytes| bytes.truncate(16)), refuse(begin(tile) + 16, elsewhere));
        assert_eq!(change(&|bytes| bytes.push(0)), refuse(begin(tile) + long, elsewhere));
        assert_eq!(change(&|bytes| bytes.extend([0, 0])), refuse(begin(tile) + long, elsewhere));
    }

    // With another bit somewhere a number is another one, and all that follow are, or it is only a
    // digit of one. The last words change only what is told last, and that may be possible: then nothing
    // but the states says that something is wrong.
    let (good, _) = example(&mut r, 1);
    let (last, bits) = (Tile::whole(5), 8 * good.tiles[5].0.len());
    let mut ends = 0;
    for bit in bits - 200..bits {
        let mut file = good.clone();
        file.tiles[5].0[bit / 8] ^= 1 << (bit % 8);
        let written = file.written();
        ends += usize::from(open(&written).unwrap().way(&written).to(last).is_err_and(|refused| refused.why == elsewhere));
    }
    // (In this file 44 of these bits are such digits. Without the states 119 would pass.)
    assert!(ends > 120, "{ends} of 200");

    // Zeros at the end say something too. If they are missing, whoever reads zeros behind the end has
    // the same numbers as before, and four states that end as they should.
    let mut rare = vec![1; KINDS];
    rare[7] = 1024 - 62;
    let last_eight = |[x, y]: [usize; 2]| y == CELLS - 1 && x % 2 == 1 && x > CELLS - 16;
    let (mut file, _) = file_of(vec![1], vec![rare; 13], &mut |_, place, _, _| if last_eight(place) { -7 } else { 0 });
    let long = file.tiles[5].0.len();
    assert!(wrong(&file.written()).is_none() && file.tiles[5].0.ends_with(&[0; 8]));
    file.tiles[5].0.truncate(long - 2);
    assert_eq!(wrong(&file.written()), refuse(file.range(5).end, elsewhere));
}

/// Where a tile was unpacked before there is nothing then. Nor is a quarter told by another tile than the
/// one that it is a quarter of, whoever holds it.
#[test]
fn e2e_a_broken_tile_does_not_pass_for_another() {
    let mut r = Random(9);
    let (mut file, expected) = example(&mut r, 2);
    let long = file.tiles[1].0.len();
    file.tiles[1].0.truncate(long / 2);
    let written = file.written();
    let (heights, all) = (open(&written).unwrap(), tiles(2));
    let mut room = Room::default();
    let mut read = |i: usize, above: Option<&Unpacked>, own: &mut Unpacked| {
        let read = heights.read(all[i], &written[file.range(i)], above, &mut room, own);
        read.map(|grid| assert!(same(grid, &expected[i]), "{:?}", all[i]))
    };
    let missing = Err(Refused { at: 0, why: Why::Missing });
    let (mut face, mut own) = (Unpacked::default(), Unpacked::default());
    assert_eq!(read(0, None, &mut face), Ok(()));
    assert_eq!(read(6, Some(&face), &mut own), Ok(()));
    for (i, above) in [(6, None), (10, Some(&face)), (0, Some(&face)), (0, Some(&own)), (7, Some(&own)), (6, Some(&Unpacked::default()))] {
        let mut own = own.clone();
        assert_eq!(read(i, above, &mut own), missing, "{:?}", all[i]);
        assert_eq!((own.tile(), own.grid()), (None, None));
    }
    assert!(read(1, None, &mut face).is_err());
    assert_eq!((face.tile(), face.grid()), (None, None));
    // What it left behind is no tile, neither for a quarter nor for a whole face, which has none above.
    assert_eq!(read(6, Some(&face), &mut own), missing);
    assert_eq!(read(10, Some(&face), &mut own), missing);
    assert_eq!(read(2, Some(&face), &mut own), Ok(()));
    // The same tile out of another file. That it is as high there, nobody here can know.
    let mut other = file.clone();
    other.steps[1] ^= 1;
    let of_other = open(&other.written()).unwrap();
    let grid = of_other.read(all[0], &written[file.range(0)], None, &mut room, &mut face).unwrap();
    assert!(same(grid, &expected[0]));
    assert_eq!(heights.read(all[6], &written[file.range(6)], Some(&face), &mut room, &mut own).err(), missing.err());

    // On the way from tile to tile it is the same, and all others are read as before.
    let mut way = heights.way(&written);
    assert!(same(way.to(all[0]).unwrap(), &expected[0]));
    assert!(way.to(all[1]).is_err() && way.to(all[1]).is_err() && way.to(all[10]).is_err());
    for i in [14, 0, 5, 6, 29] {
        assert!(same(way.to(all[i]).unwrap(), &expected[i]));
    }
}

/// The bounds of a tile hold all of its heights, to a 64th of a metre.
#[test]
fn e2e_no_height_is_beyond_the_bounds_of_its_tile() {
    let mut r = Random(4);
    let file = File { steps: vec![1], chances: chances(&mut r), tiles: vec![] };
    let flat = vec![vec![0; SIDE]; SIDE];
    // A plain at 100 m with one place that is as low or as high as is asked for.
    let mut plain = |height: i64, bounds: Bounds| {
        let mut file = file.clone();
        for face in 0..6 {
            let there = [r.below(129) as usize, r.below(129) as usize];
            let mut numbers = Vec::new();
            let rows = told(&flat, 0, 1, &mut |place, expected, doubt| {
                let steps = if place == there && face == 4 { height } else { 6400 } - expected;
                numbers.push((steps, doubt, place[0] / 2));
                steps
            });
            assert_eq!(rows.iter().flatten().filter(|height| **height != 6400).count(), usize::from(face == 4 && height != 6400));
            file.tiles.push((packed(&file.chances, &numbers), bounds, 0));
        }
        wrong(&file.written()).map(|refused| (refused.at - file.range(4).start, refused.why))
    };
    let why = Why::Malformed("a height beyond the bounds of its tile");
    let bounds = Bounds { lowest: 90, highest: 110 };
    assert_eq!(plain(6400, bounds), None);
    assert_eq!(plain(90 * 64, bounds), None);
    assert_eq!(plain(90 * 64 - 1, bounds), Some((0, why)));
    assert_eq!(plain(110 * 64, bounds), None);
    assert_eq!(plain(110 * 64 + 1, bounds), Some((0, why)));
}

#[test]
fn e2e_there_are_no_tiles_but_those_of_the_file() {
    let mut r = Random(5);
    let (file, _) = example(&mut r, 2);
    let written = file.written();
    let heights = open(&written).unwrap();
    let missing = Refused { at: 0, why: Why::Missing };
    let there = Tile { level: 1, face: 5, x: 1, y: 1 };
    let (mut room, mut face, mut own) = (Room::default(), Unpacked::default(), Unpacked::default());
    let mut way = heights.way(&written);
    way.to(there).unwrap();
    for tile in [
        Tile { level: 2, ..there },
        Tile { level: 255, ..there },
        Tile { face: 6, ..there },
        Tile { face: 255, ..there },
        Tile { x: 2, ..there },
        Tile { y: 2, ..there },
        Tile { x: u32::MAX, ..there },
        Tile { level: 0, ..there },
    ] {
        assert_eq!(heights.bounds(tile), Err(missing), "{tile:?}");
        assert_eq!(heights.off(tile), Err(missing));
        assert_eq!(heights.range(tile), Err(missing));
        assert_eq!(heights.parts(tile).err(), Some(missing));
        assert_eq!(heights.read(tile, &[], None, &mut room, &mut own), Err(missing));
        assert_eq!(way.to(tile), Err(missing));
    }
    assert_eq!(heights.error(2), Err(missing));
    // A file that has become shorter meanwhile.
    let range = file.range(29);
    let short = &written[..range.end - 1];
    assert_eq!(heights.way(short).to(there), Err(Refused { at: short.len(), why: Why::Truncated }));
    // Fewer bytes than were asked for, or more of them.
    heights.read(Tile::whole(5), &written[file.range(5)], None, &mut room, &mut face).unwrap();
    let part = &written[range.clone()];
    let more = Why::Malformed("more bytes than the tile has");
    for (wrong, at, why) in [
        (&part[..part.len() - 1], range.end - 1, Why::Truncated),
        (&[], range.start, Why::Truncated),
        (&[part, &[0]].concat(), range.end, more),
        (&part.repeat(2), range.end, more),
    ] {
        assert_eq!(heights.read(there, wrong, Some(&face), &mut room, &mut own), Err(Refused { at, why }));
    }
    // That has not changed anything.
    assert!(heights.read(there, part, Some(&face), &mut room, &mut own).is_ok());
}

#[test]
fn e2e_no_damaged_file_of_heights_is_let_in() {
    let mut r = Random(6);
    let (file, _) = example(&mut r, 1);
    let written = file.written();
    let beginning = file.beginning().len() + 4;
    // Every single bit of the beginning, and some of the others.
    for bit in 0..8 * written.len() {
        if bit < 8 * beginning || r.below(500) == 0 {
            let mut damaged = written.clone();
            damaged[bit / 8] ^= 1 << (bit % 8);
            assert!(wrong(&damaged).is_some(), "bit {bit}");
        }
    }
    for long in (0..beginning).chain((0..500).map(|_| r.below(written.len() as u64) as usize)) {
        let refused = open(&written[..long]).err();
        assert_eq!(refused, Some(Refused { at: long, why: Why::Truncated }), "{long} bytes");
    }
}

/// Whoever writes a file on purpose makes its sums right. What is let in then is within its bounds, and
/// everything else is refused, without a panic.
#[test]
fn e2e_a_file_of_heights_can_say_anything() {
    let mut r = Random(7);
    let (mut let_in, mut room, mut own) = (0, Room::default(), Unpacked::default());
    let good: Vec<File> = (0..16).map(|_| example(&mut r, 1).0).collect();
    for n in 0..400 {
        let mut file = good[r.below(16) as usize].clone();
        // The longest steps, the highest numbers everywhere, or bounds that hold all.
        if n % 4 == 0 {
            file.steps = vec![65_535];
        }
        if n % 4 == 1 {
            for chances in &mut file.chances {
                *chances = vec![1; KINDS];
                chances[59 + r.below(4) as usize] += 1024 - KINDS as u64;
            }
        }
        if n % 4 == 2 {
            file.tiles[0].1 = Bounds { lowest: -12_000, highest: 9_000 };
        }
        for _ in 0..r.below(4) {
            let bytes = &mut file.tiles[r.below(6) as usize].0;
            match r.below(4) {
                0 => bytes.truncate(r.below(bytes.len() as u64 + 1) as usize),
                1 => bytes.iter_mut().for_each(|byte| *byte = r.next() as u8),
                2 => bytes.iter_mut().for_each(|byte| *byte = 255),
                _ => {
                    let at = r.below(bytes.len() as u64 + 1) as usize;
                    bytes.iter_mut().skip(at).take(1).for_each(|byte| *byte = r.next() as u8);
                }
            }
        }
        let written = file.written();
        let heights = open(&written).unwrap();
        for (i, tile) in tiles(1).into_iter().enumerate() {
            let bounds = heights.bounds(tile).unwrap();
            if let Ok(grid) = heights.read(tile, &written[file.range(i)], None, &mut room, &mut own) {
                let [lowest, highest] = grid.extent();
                assert!(lowest >= 64 * i32::from(bounds.lowest) && highest <= 64 * i32::from(bounds.highest));
                let_in += 1;
            } else {
                assert_eq!(own.grid(), None);
            }
        }
    }
    assert!((400..2000).contains(&let_in), "{let_in} of 2400");
}

#[test]
fn e2e_heights_take_no_more_memory_than_they_may() {
    let mut r = Random(8);
    for levels in 1..=3 {
        let (file, _) = example(&mut r, levels);
        let written = file.written();
        let beginning = &written[..Heights::beginning(&written, LIMIT).unwrap()];
        let new = |limit: usize| {
            let held = HeldScope::begin();
            let heights = Heights::new(beginning, written.len() as u64, limit);
            (heights, held.peak() as usize)
        };
        let (_, needed) = new(LIMIT);
        let too_large = Refused { at: 8, why: Why::TooLarge };
        // Hardly more than that is asked for.
        assert_eq!(new(needed - 1).0.err(), Some(too_large));
        assert_eq!(Heights::beginning(&written, needed - 1), Err(too_large));
        assert_eq!(new(needed - 1).1, 0, "nothing is taken before that is known");
        let (heights, held) = new(needed + 100);
        assert_eq!(held, needed);
        // Everything is there now, as soon as there is something to go with.
        let (heights, all) = (heights.unwrap(), tiles(levels));
        let held = HeldScope::begin();
        let mut way = heights.way(&written);
        let tiles = usize::from(levels) * (Grid::BYTES + size_of::<Unpacked>());
        assert_eq!(held.peak() as usize, tiles + Room::BYTES);
        let scope = AllocScope::begin();
        for tile in all {
            way.to(tile).unwrap();
        }
        assert_eq!(scope.allocs(), 0);
    }
}

/// A file about a part of the Earth before it is written: the first level, the face, on every level the first column and row and how
/// many there are of both, and what its heights are said to be from. `file` has the rest, and its tiles in this order.
#[derive(Clone)]
struct Part {
    first: u8,
    face: u8,
    areas: Vec<[u16; 4]>,
    notice: Vec<u8>,
    file: File,
}

impl Part {
    fn tiles(&self) -> Vec<Tile> {
        let of_level = |(i, [left, below, columns, rows]): (usize, &[u16; 4])| {
            let level = self.first + i as u8;
            let (columns, rows) = (u32::from(*left)..u32::from(left + columns), u32::from(*below)..u32::from(below + rows));
            let face = self.face;
            rows.flat_map(move |y| columns.clone().map(move |x| Tile { level, face, x, y })).collect::<Vec<Tile>>()
        };
        self.areas.iter().enumerate().flat_map(of_level).collect()
    }

    /// Where its steps begin.
    fn head(&self) -> usize {
        14 + 8 * self.areas.len() + self.notice.len()
    }

    fn written(&self) -> Vec<u8> {
        let mut out = b"HEIGHTS\x02".to_vec();
        out.extend([self.areas.len() as u8, 1, self.first, self.face]);
        out.extend((self.notice.len() as u16).to_le_bytes());
        out.extend(self.areas.iter().flatten().flat_map(|number| number.to_le_bytes()));
        out.extend(&self.notice);
        out.extend(&self.file.beginning()[10..]);
        out.extend(crc32(&out).to_le_bytes());
        out.extend(self.file.tiles.iter().flat_map(|tile| &tile.0));
        out
    }
}

/// A part of the Earth, with other heights everywhere, and those.
fn example_of_a_part(r: &mut Random, first: u8, face: u8, areas: Vec<[u16; 4]>) -> (Part, Vec<Rows>) {
    let steps = areas.iter().map(|_| 1 + r.below(900) as u16).collect();
    let file = File { steps, chances: chances(r), tiles: vec![] };
    let mut part = Part { first, face, areas, notice: "Whoever measured it, 2026".into(), file };
    let all = part.tiles();
    let mut heights: Vec<Rows> = Vec::new();
    let flat = vec![vec![0; SIDE]; SIDE];
    let above: Vec<Option<(usize, u32)>> = all
        .iter()
        .map(|tile| tile.within().filter(|_| tile.level > first))
        .map(|above| above.map(|(coarser, quarter)| (all.iter().position(|tile| *tile == coarser).unwrap(), quarter)))
        .collect();
    for (tile, above) in all.iter().zip(&above) {
        let (coarse, quarter) = above.map_or((&flat, 0), |(above, quarter)| (&heights[above], quarter as usize));
        let step = i64::from(part.file.steps[usize::from(tile.level - first)]);
        let mut numbers = Vec::new();
        let middle = r.within(2000 * 64);
        let rows = told(coarse, quarter, step, &mut |place, expected, doubt| {
            let steps = rounded((middle + r.within(500 * 64) - expected) as f64 / step as f64).clamp(-32_767, 32_767);
            numbers.push((steps, doubt, place[0] / 2));
            steps
        });
        part.file.tiles.push((packed(&part.file.chances, &numbers), bounds(&rows), 0));
        heights.push(rows);
    }
    for i in (0..all.len()).rev() {
        if let Some((above, _)) = above[i] {
            let (own, coarser) = (part.file.tiles[i].1, &mut part.file.tiles[above].1);
            *coarser = Bounds { lowest: coarser.lowest.min(own.lowest), highest: coarser.highest.max(own.highest) };
        }
    }
    for (i, (_, bounds, off)) in part.file.tiles.iter_mut().enumerate() {
        *off = (7919 * i % most_off(*bounds)) as u16;
    }
    (part, heights)
}

/// Rectangles that are each within the quarters of the one before: in a corner of a face, across the middle of one, and one that has
/// all quarters.
fn parts(r: &mut Random) -> Vec<(Part, Vec<Rows>)> {
    vec![
        example_of_a_part(r, 4, 2, vec![[7, 12, 1, 1], [14, 24, 2, 1], [29, 48, 2, 2]]),
        example_of_a_part(r, 0, 5, vec![[0, 0, 1, 1], [0, 0, 2, 2], [1, 2, 3, 1]]),
        example_of_a_part(r, 3, 0, vec![[6, 5, 2, 3]]),
        example_of_a_part(r, 14, 1, vec![[16_382, 16_383, 2, 1], [32_766, 32_767, 2, 1]]),
    ]
}

#[test]
fn e2e_heights_of_a_part_of_the_earth_come_out_as_they_went_in() {
    let mut r = Random(9);
    for (part, expected) in parts(&mut r) {
        let written = part.written();
        let beginning = Heights::beginning(&written[..Heights::ENOUGH.min(written.len())], LIMIT).unwrap();
        let tiles_at = part.head() + part.file.beginning().len() - 10 + 4;
        assert_eq!(beginning, tiles_at);
        let heights = Heights::new(&written[..beginning], written.len() as u64, LIMIT).unwrap();
        let levels = part.first..part.first + part.areas.len() as u8;
        assert_eq!((heights.first_level(), heights.levels()), (levels.start, levels.end));
        assert_eq!(heights.notice().map(str::as_bytes), Some(&part.notice[..]));
        for (level, step) in levels.clone().zip(&part.file.steps) {
            assert_eq!(heights.error(level), Ok(f64::from(*step) / 128.0), "half a step");
        }
        let all = part.tiles();
        assert!(levels.flat_map(|level| heights.tiles(level)).eq(all.iter().copied()));
        let mut way = heights.way(&written);
        let order: Vec<usize> = (0..all.len()).chain((0..3 * all.len()).map(|_| r.below(all.len() as u64) as usize)).collect();
        for i in order {
            assert!(same(way.to(all[i]).unwrap(), &expected[i]), "{:?}", all[i]);
            let (_, bounds, off) = part.file.tiles[i];
            assert_eq!((heights.bounds(all[i]), heights.off(all[i])), (Ok(bounds), Ok(f64::from(off) / 2.0)));
            // What has to be read begins with the first level, and is where this tile's bytes are.
            let parts: Vec<_> = heights.parts(all[i]).unwrap().collect();
            assert_eq!((parts.len(), parts[0].0.level), (usize::from(all[i].level - part.first) + 1, part.first));
            let begin = tiles_at + part.file.tiles[..i].iter().map(|tile| tile.0.len()).sum::<usize>();
            assert_eq!(parts[parts.len() - 1], (all[i], begin as u64..(begin + part.file.tiles[i].0.len()) as u64));
        }
        // And there are no others.
        for tile in &all {
            let Tile { level, face, x, y } = *tile;
            let mut others = vec![Tile { face: (face + 1) % 6, ..*tile }, Tile { x: x + 9, ..*tile }, Tile { y: y + 9, ..*tile }];
            others.extend(tile.within().map(|above| above.0).filter(|_| level == part.first));
            others.extend([Tile { x: x.wrapping_sub(9), ..*tile }, tile.quarter(3)].iter().filter(|other| !all.contains(other)));
            for other in others.into_iter().filter(|other| !all.contains(other)) {
                assert_eq!(way.to(other).err(), Some(Refused { at: 0, why: Why::Missing }), "{other:?}");
                assert!(heights.bounds(other).is_err() && heights.range(other).is_err());
            }
        }
    }
    // Of the whole Earth nothing has to be said, and all tiles are there.
    let (file, _) = example(&mut r, 2);
    let heights = open(&file.written()).unwrap();
    assert_eq!((heights.first_level(), heights.notice()), (0, None));
    assert!((0..3).flat_map(|level| heights.tiles(level)).eq(tiles(2).into_iter().take(30)));
}

#[test]
fn e2e_every_broken_rule_of_a_part_of_the_earth_is_named() {
    let mut r = Random(10);
    let all = parts(&mut r);
    let (good, _) = &all[0];
    let bad = Why::Malformed;
    let with = |change: &dyn Fn(&mut Part)| {
        let mut part = good.clone();
        change(&mut part);
        let written = part.written();
        // Whoever has only as much as says how long the beginning is gets to know the same, but for what is in the notice.
        let opened = open(&written).err();
        if let Err(refused) = Heights::beginning(&written[..Heights::ENOUGH], LIMIT) {
            assert_eq!(Some(refused), opened);
        }
        opened
    };
    let refuse = |at: usize, why: Why| Some(Refused { at, why });
    assert_eq!(with(&|_| {}), None);
    let nowhere = bad("a part of the Earth that is not on it");
    assert_eq!(with(&|part| part.face = 6), refuse(10, nowhere));
    assert_eq!(with(&|part| part.first = 14), refuse(10, nowhere));
    assert_eq!(with(&|part| part.first = 255), refuse(10, nowhere));
    let nobody = bad("nothing that says where the heights come from");
    assert_eq!(with(&|part| part.notice = vec![]), refuse(12, nobody));
    assert_eq!(with(&|part| part.notice = vec![b'a'; 1000]), None);
    assert_eq!(with(&|part| part.notice = vec![b'a'; 1001]), refuse(12, nobody));
    for notice in [&b"two\nlines"[..], b"\x1b[2J", b"\xff\xfe"] {
        assert_eq!(with(&|part| part.notice = notice.to_vec()), refuse(14 + 3 * 8, nobody));
    }
    // Nor will one do that nobody sees, or in which something is that nobody sees.
    for notice in [" ", "\u{2060}", "\u{2800}", "© \u{202e}ydobemos", "two\u{2028}lines"] {
        assert_eq!(with(&|part| part.notice = notice.into()), refuse(14 + 3 * 8, nobody), "{notice:?}");
    }
    let astray = bad("tiles that are not on the face, or not in those of the level before");
    for (level, area) in [
        (0, [7, 12, 0, 1]),
        (0, [7, 12, 1, 0]),
        (0, [16, 12, 1, 1]),
        (0, [7, 15, 1, 2]),
        // One to the left, one below, one too many to the right and above.
        (1, [13, 24, 2, 1]),
        (1, [14, 23, 2, 1]),
        (1, [14, 24, 3, 1]),
        (1, [14, 24, 2, 3]),
        (2, [27, 48, 2, 2]),
        (2, [29, 48, 4, 2]),
        (2, [65_535, 48, 65_535, 2]),
    ] {
        assert_eq!(with(&|part| part.areas[level] = area), refuse(14 + 8 * level, astray), "{area:?} on level {level}");
    }
    // More tiles than there is memory for.
    let many = |part: &mut Part| (part.first, part.areas) = (13, vec![[0, 0, 8192, 8192]; 1]);
    assert_eq!(with(&many), refuse(14, Why::TooLarge));
    let more = |part: &mut Part| (part.first, part.areas) = (13, vec![[0, 0, 400, 400]; 1]);
    assert_eq!(with(&more), refuse(8, Why::TooLarge));
    // The last tile of all, a metre higher than the one that it is a quarter of. There are two on the second level.
    let entries = good.head() + 6 + 2 * 13 * KINDS;
    let last = good.file.tiles.len() - 1;
    let beyond = with(&|part| {
        let above = part.file.tiles[2].1;
        part.file.tiles[last].1 = Bounds { lowest: above.highest, highest: above.highest + 1 };
        part.file.tiles[last].2 = 0;
    });
    assert_eq!(beyond, refuse(entries + 12 * last + 2, bad("a tile beyond the heights of the one it is a quarter of")));
    // Every single bit of its beginning.
    let written = good.written();
    for bit in 0..8 * (good.head() + 8) {
        let mut damaged = written.clone();
        damaged[bit / 8] ^= 1 << (bit % 8);
        assert!(open(&damaged).is_err(), "bit {bit}");
    }
    for long in 0..good.head() + 8 {
        assert_eq!(open(&written[..long]).err(), refuse(long, Why::Truncated), "{long} bytes");
    }
}

#[test]
fn e2e_a_part_of_the_earth_takes_no_more_memory_than_it_may() {
    let mut r = Random(11);
    for (part, _) in parts(&mut r) {
        let written = part.written();
        let beginning = &written[..Heights::beginning(&written, LIMIT).unwrap()];
        let new = |limit: usize| {
            let held = HeldScope::begin();
            let is_there = Heights::new(beginning, written.len() as u64, limit).is_ok();
            (is_there, held.peak() as usize)
        };
        let (is_there, needed) = new(LIMIT);
        assert!(is_there && !new(needed - 1).0);
        // (The rectangles, before anything is known.)
        assert!(new(needed - 1).1 <= 20 * part.areas.len(), "{}", new(needed - 1).1);
        assert!(new(needed + 100).0);
    }
}
