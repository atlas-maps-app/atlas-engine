//! Photos of the ground, out of files that are written here after what the documents say (`crates/atlas_geo/src/photo.rs`,
//! `crates/atlas_gate/src/photos.rs`): question by question, cell by cell, slowly. The engine must have the same colours.
#![forbid(unsafe_code)]

use atlas_gate::{PhotoWay, Photos, Refused, UnpackedPhoto, Why};
use atlas_geo::Place;
use atlas_geo::cube::Tile;
use atlas_geo::photo::{PLACES, Room};
use atlas_measure::{AllocScope, CountingAlloc, HeldScope};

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
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |sum, byte| (0..8).fold(sum ^ u32::from(*byte), |sum, _| sum >> 1 ^ (0xedb8_8320 & (sum & 1).wrapping_neg())))
}

/// Cells along a side of a tile with four of its neighbours on both.
const SIDE: usize = 264;
type Grid = Vec<Vec<i64>>;

/// A tile as it should come out.
#[derive(Clone)]
struct Shown {
    planes: [Grid; 3],
    corners: Vec<Vec<bool>>,
}

/// What a tile is told by: where there is a photo, and the waves of block (column, row) of a plane.
struct Meant {
    corners: Vec<Vec<bool>>,
    waves: Box<dyn Fn(usize, usize, usize) -> [i64; 64]>,
}

/// Waves by how many hills they have. A cell has the wave with so many hills times this.
const HILLS: [[i64; 4]; 8] = [
    [64, 64, 64, 64],
    [89, 75, 50, 18],
    [83, 36, -36, -83],
    [75, -18, -89, -50],
    [64, -64, -64, 64],
    [50, -89, 18, 75],
    [36, -83, 83, -36],
    [18, -50, 75, -89],
];

fn wave(hills: usize, cell: usize) -> i64 {
    // The second half is the first one in a mirror, and turned over if the number of hills is odd.
    if cell < 4 { HILLS[hills][cell] } else { HILLS[hills][7 - cell] * if hills % 2 == 1 { -1 } else { 1 } }
}

/// Halves are rounded up.
fn part(number: i64, of: i64) -> i64 {
    (number + of / 2).div_euclid(of)
}

fn cells_of(waves: &[i64; 64], step: i64) -> Grid {
    let high = |across: usize, up: usize| (waves[8 * up + across].clamp(-16_384, 16_384) * step).clamp(-32_767, 32_767);
    let upwards = |across: usize, y: usize| part((0..8).map(|up| wave(up, y) * high(across, up)).sum(), 128);
    (0..8).map(|y| (0..8).map(|x| part((0..8).map(|across| wave(across, x) * upwards(across, y)).sum(), 256)).collect()).collect()
}

/// What is expected of a quarter of a tile.
fn expected(coarse: Option<&Shown>, quarter: usize) -> [Grid; 3] {
    let Some(coarse) = coarse else { return [2048, 0, 0].map(|all| vec![vec![all; SIDE]; SIDE]) };
    // The four coarser cells around the middle of a finer one, and how much each counts.
    let around = |cell: usize, half: usize| -> Vec<(usize, i64)> {
        let middle = (cell as f64 - 4.0 + 0.5) / 2.0 + 128.0 * half as f64;
        let first = (middle - 0.5).floor();
        let weights = if middle - 0.5 - first > 0.5 { [-3, 29, 111, -9] } else { [-9, 111, 29, -3] };
        (0..4).map(|i| ((first as i64 - 1 + i as i64 + 4) as usize, weights[i])).collect()
    };
    let columns: Vec<_> = (0..SIDE).map(|x| around(x, quarter % 2)).collect();
    [0, 1, 2].map(|plane| {
        let along = |row: &Vec<i64>| columns.iter().map(|four| four.iter().map(|(column, by)| by * row[*column]).sum()).collect();
        let rows: Grid = coarse.planes[plane].iter().map(along).collect();
        (0..SIDE)
            .map(|y| {
                let four = around(y, quarter / 2);
                (0..SIDE).map(|x| part(four.iter().map(|(row, by)| by * rows[*row][x]).sum(), 128 * 128)).collect()
            })
            .collect()
    })
}

/// In which order waves are told, but for the direction: by how many hills they have both ways, along slants to and fro.
fn order() -> Vec<(usize, usize)> {
    let mut all: Vec<(usize, usize)> = (0..64).map(|i| (i % 8, i / 8)).collect();
    all.sort_by_key(|(x, y)| (x + y, if (x + y) % 2 == 1 { *y } else { *x }));
    all
}

/// A question: of which kind, or `None` if both answers are as likely, and what is right.
type Question = (Option<usize>, bool);

/// The kinds of questions in their order: where each table begins.
const CORNER: usize = 0;
const ANY: usize = 16;
const LAST: usize = 43;
const THERE: usize = 85;
const HIGHER: usize = 133;
const HIGHEST: usize = 157;
const MORE: usize = 181;

/// All questions for the waves of a block. Back comes how much is in it.
fn block(waves: &[i64; 64], order: &[(usize, usize)], differs: bool, near: [usize; 2], bright: bool, all: &mut Vec<Question>) -> usize {
    let [left, below] = near;
    let is_some = waves.iter().any(|wave| *wave != 0);
    let table = if !differs {
        0
    } else if bright {
        2
    } else {
        1
    };
    all.push((Some(ANY + 9 * table + 3 * left + below), is_some));
    if !is_some {
        return 0;
    }
    let plane = usize::from(differs);
    let at = |(x, y): (usize, usize)| if x < 8 && y < 8 { waves[8 * y + x] } else { 0 };
    let last = (0..64).rev().find(|i| at(order[*i]) != 0).unwrap();
    let groups = [0..=0, 1..=1, 2..=2, 3..=4, 5..=8, 9..=16, 17..=32, 33..=63];
    let group = groups.iter().position(|group| group.contains(&last)).unwrap();
    let near = [0, 1, 1, 2, 2][left + below];
    for i in 0..=group.min(6) {
        all.push((Some(LAST + 21 * plane + 7 * near + i), group > i));
    }
    let digits = [0, 0, 0, 1, 2, 3, 4, 5][group];
    for digit in (0..digits).rev() {
        all.push((None, (last - groups[group].start()) >> digit & 1 == 1));
    }
    let mut sum = 0;
    for i in (0..=last).rev() {
        let (x, y) = order[i];
        let height = at((x, y)).abs();
        let next: i64 = [(1, 0), (2, 0), (0, 1), (0, 2), (1, 1)].iter().map(|(a, b)| at((x + a, y + b)).abs().min(4)).sum();
        let slant = if x + y == 0 {
            0
        } else if x + y < 3 {
            1
        } else if x + y < 6 {
            2
        } else {
            3
        };
        if i < last {
            let next = if next < 4 {
                next
            } else if next < 6 {
                4
            } else {
                5
            } as usize;
            all.push((Some(THERE + 24 * plane + 6 * slant + next), height > 0));
        }
        if height == 0 {
            continue;
        }
        let next = if next < 3 {
            next
        } else if next < 5 {
            3
        } else if next < 8 {
            4
        } else {
            5
        } as usize;
        let kind = 12 * plane + if i == 0 { 6 } else { 0 } + next;
        all.push((Some(HIGHER + kind), height > 1));
        if height > 1 {
            all.push((Some(HIGHEST + kind), height > 2));
        }
        for more in 0..15 {
            if height >= 3 + more {
                all.push((Some(MORE + more as usize), height > 3 + more));
            }
        }
        if height >= 18 {
            // One more than what is left, in binary digits: how many there are behind the first, and then these.
            let number = height - 18 + 1;
            let digits = number.ilog2();
            (0..digits).for_each(|_| all.push((None, true)));
            if digits < 15 {
                all.push((None, false));
            }
            (0..digits).rev().for_each(|digit| all.push((None, number >> digit & 1 == 1)));
        }
        all.push((None, at((x, y)) < 0));
        sum += height;
    }
    if sum > 3 { 2 } else { 1 }
}

/// All questions that tell a tile, and what it is then.
fn told(coarse: Option<&Shown>, quarter: usize, meant: Option<&Meant>, steps: [i64; 2]) -> (Vec<Question>, Shown) {
    let mut planes = expected(coarse, quarter);
    let mut all = Vec::new();
    let Some(meant) = meant else { return (all, Shown { planes, corners: vec![vec![false; 34]; 34] }) };
    let corner = |x: i64, y: i64| (0..34).contains(&x) && (0..34).contains(&y) && meant.corners[y as usize][x as usize];
    for (x, y) in (0..34).flat_map(|y| (0..34).map(move |x| (x, y))) {
        let near = [corner(x - 1, y), corner(x, y - 1), corner(x - 1, y - 1), corner(x + 1, y - 1)];
        all.push((Some(CORNER + near.iter().enumerate().map(|(i, yes)| usize::from(*yes) << i).sum::<usize>()), corner(x, y)));
    }
    let (order, mut much) = (order(), vec![vec![[0usize; 3]; 33]; 33]);
    for (x, y) in (0..33).flat_map(|y| (0..33).map(move |x| (x, y))) {
        let (i, j) = (x as i64, y as i64);
        if ![corner(i, j), corner(i + 1, j), corner(i, j + 1), corner(i + 1, j + 1)].contains(&true) {
            continue;
        }
        for plane in 0..3 {
            let waves = (meant.waves)(plane, x, y);
            let left = if x > 0 { much[y][x - 1][plane] } else { 0 };
            let below = if y > 0 { much[y - 1][x][plane] } else { 0 };
            let bright = plane > 0 && much[y][x][..plane].iter().any(|much| *much > 0);
            much[y][x][plane] = block(&waves, &order, plane > 0, [left, below], bright, &mut all);
            if much[y][x][plane] > 0 {
                for (row, line) in cells_of(&waves, steps[usize::from(plane > 0)]).iter().enumerate() {
                    for (column, change) in line.iter().enumerate() {
                        let cell = &mut planes[plane][8 * y + row][8 * x + column];
                        *cell = (*cell + change).clamp(-16_384, 16_384);
                    }
                }
            }
        }
    }
    (all, Shown { planes, corners: meant.corners.clone() })
}

/// The number that gives these answers, without the zeros at its end: `low` is as long as it has to be, and always whole.
fn packed(questions: &[Question], first: &[u8]) -> Vec<u8> {
    let mut low = vec![0u8; 4];
    let mut range = u64::from(u32::MAX);
    let add = |low: &mut Vec<u8>, number: u64| {
        let mut carry = number;
        for byte in low.iter_mut().rev() {
            if carry == 0 {
                break;
            }
            carry += u64::from(*byte);
            *byte = carry as u8;
            carry >>= 8;
        }
        assert_eq!(carry, 0, "it is never more than all");
    };
    let mut chances: Vec<[u64; 2]> = first.iter().map(|first| [u64::from(*first) * 256 + 128; 2]).collect();
    for (kind, yes) in questions {
        let chance = kind.map_or(16_384, |kind| (chances[kind].iter().sum::<u64>() / 4).clamp(40, 32_728));
        if let Some(kind) = kind {
            for (chance, part) in chances[*kind].iter_mut().zip([16, 128]) {
                *chance = if *yes { *chance + (65_535 - *chance) / part } else { *chance - *chance / part };
            }
        }
        let bound = range / 32_768 * chance;
        if *yes {
            range = bound;
        } else {
            add(&mut low, bound);
            range -= bound;
        }
        while range < 1 << 24 {
            range *= 256;
            low.push(0);
        }
    }
    // The next number with as many zeros as possible that is still in the range.
    for zeros in [3, 2, 1, 0] {
        let step = 1u64 << (8 * zeros);
        let end = low[low.len() - 4..].iter().fold(0u64, |number, byte| number << 8 | u64::from(*byte));
        let up = end.div_ceil(step) * step - end;
        if up < range {
            add(&mut low, up);
            break;
        }
    }
    while low.last() == Some(&0) {
        low.pop();
    }
    low
}

/// A tile, and what is finer in its place.
struct Node {
    shown: Shown,
    /// The answers that tell it, packed, if there is a photo in it.
    answers: Option<Vec<u8>>,
    quarters: [Option<Box<Node>>; 4],
}

struct File {
    levels: u8,
    frame: [i32; 4],
    steps: [u16; 2],
    texts: [String; 3],
    first: Vec<u8>,
    faces: [Option<Box<Node>>; 6],
}

/// Does something to the block of a tile before its sum is taken, or to the beginning.
type Change<'a> = &'a dyn Fn(Option<Tile>, &mut Vec<u8>);

impl File {
    /// The blocks of these tiles, one after the other, and what a list says of them.
    fn together(tiles: &[(Tile, &Option<Box<Node>>)], out: &mut Vec<u8>, change: Change<'_>) -> Vec<u8> {
        let mut blocks = Vec::new();
        for (tile, node) in tiles {
            let Some(node) = node else {
                blocks.push(Vec::new());
                continue;
            };
            let is_finer = node.quarters.iter().any(Option::is_some);
            let mut block = vec![u8::from(is_finer) + 2 * u8::from(node.answers.is_some())];
            if is_finer {
                let quarters: Vec<(Tile, &Option<Box<Node>>)> = (0..4).map(|i| (tile.quarter(i), &node.quarters[i as usize])).collect();
                block.extend(Self::together(&quarters, out, change));
            }
            block.extend(node.answers.iter().flatten());
            change(Some(*tile), &mut block);
            blocks.push(block);
        }
        let first = if blocks.iter().all(Vec::is_empty) { 0 } else { out.len() as u64 };
        let mut list = first.to_le_bytes()[..5].to_vec();
        for block in blocks {
            list.extend(&(block.len() as u32).to_le_bytes()[..3]);
            list.extend(if block.is_empty() { 0 } else { crc32(&block) }.to_le_bytes());
            out.extend(block);
        }
        list
    }

    fn head(&self, size: u64, list: &[u8]) -> Vec<u8> {
        let mut out = b"PHOTOS\x01".to_vec();
        out.extend(&size.to_le_bytes()[..5]);
        out.push(self.levels);
        self.frame.iter().for_each(|degrees| out.extend(degrees.to_le_bytes()));
        self.steps.iter().for_each(|step| out.extend(step.to_le_bytes()));
        self.texts.iter().for_each(|text| out.extend((text.len() as u16).to_le_bytes()));
        self.texts.iter().for_each(|text| out.extend(text.as_bytes()));
        out.extend(&self.first);
        out.extend(list);
        out
    }

    fn changed(&self, change: Change<'_>) -> Vec<u8> {
        let start = self.head(0, &[0; 47]).len() + 4;
        let mut out = vec![0; start];
        let faces: Vec<(Tile, &Option<Box<Node>>)> = (0..6).map(|face| (Tile::whole(face), &self.faces[usize::from(face)])).collect();
        let list = Self::together(&faces, &mut out, change);
        let mut head = self.head(out.len() as u64, &list);
        change(None, &mut head);
        head.extend(crc32(&head).to_le_bytes());
        [&head, &out[start..]].concat()
    }

    fn written(&self) -> Vec<u8> {
        self.changed(&|_, _| {})
    }

    /// All tiles that are in it, with those that they are quarters of before them, and those beside them of which nothing is known.
    fn tiles(&self) -> Vec<(Tile, Option<&Node>)> {
        let mut all: Vec<(Tile, Option<&Node>)> =
            (0..6).map(|face| (Tile::whole(face), self.faces[usize::from(face)].as_deref())).collect();
        let mut next = 0;
        while let Some((tile, node)) = all.get(next).copied() {
            next += 1;
            if let (Some(node), true) = (node, tile.level + 1 < self.levels) {
                all.extend((0..4).map(|i| (tile.quarter(i), node.quarters[i as usize].as_deref())));
            }
        }
        all
    }
}

/// Where there is a photo: everywhere, or in some places.
fn corners(r: &mut Random) -> Vec<Vec<bool>> {
    if r.below(3) == 0 {
        return vec![vec![true; 34]; 34];
    }
    let (x, y, far, noise) = (r.below(34) as i64, r.below(34) as i64, r.below(500) as i64 + 1, r.below(2) * 40);
    let mut all: Vec<Vec<bool>> = (0..34i64).map(|j| (0..34i64).map(|i| (i - x).pow(2) + (j - y).pow(2) < far).collect()).collect();
    for _ in 0..noise {
        let (x, y) = (r.below(34) as usize, r.below(34) as usize);
        all[y][x] = !all[y][x];
    }
    all[y as usize][x as usize] = true;
    all
}

/// Waves of every kind: none, a few low ones, many, and some that are as high as can be told.
fn waves(seed: u64) -> impl Fn(usize, usize, usize) -> [i64; 64] {
    let order = order();
    move |plane, column, row| {
        let mut r = Random(seed ^ (plane * 40_000 + row * 200 + column) as u64);
        r.next();
        let mut out = [0; 64];
        let kind = r.below(12);
        let (some, most) = match kind {
            0..4 => (0, 1),
            4..8 => (1 + r.below(5), 2),
            8..10 => (1 + r.below(20), 6),
            10 => (64, 40),
            _ if r.below(20) == 0 => (3, 70_000),
            _ => (1, 200),
        };
        for _ in 0..some {
            let far = [3, 8, 64][r.below(3) as usize];
            let (x, y) = order[r.below(far) as usize];
            out[8 * y + x] = (r.below(2 * most + 1) as i64 - most as i64).clamp(-65_552, 65_552);
        }
        out
    }
}

fn node(r: &mut Random, coarse: Option<&Shown>, quarter: usize, left: u8, file: (&[u8], [u16; 2])) -> Option<Box<Node>> {
    let is_some = r.below(4) > 0;
    let meant = is_some.then(|| Meant { corners: corners(r), waves: Box::new(waves(r.next())) });
    let (questions, shown) = told(coarse, quarter, meant.as_ref(), file.1.map(i64::from));
    let answers = is_some.then(|| packed(&questions, file.0));
    let mut quarters = [None, None, None, None];
    for (i, finer) in quarters.iter_mut().enumerate() {
        if left > 1 && r.below(3) == 0 {
            *finer = node(r, Some(&shown), i, left - 1, file);
        }
    }
    let is_there = answers.is_some() || quarters.iter().any(Option::is_some);
    is_there.then(|| Box::new(Node { shown, answers, quarters }))
}

/// A file as somebody might write it.
fn file(r: &mut Random, levels: u8) -> File {
    let first: Vec<u8> = (0..PLACES).map(|_| r.below(256) as u8).collect();
    let most = if r.below(9) == 0 { 4096 } else { 400 };
    let steps = [1 + r.below(400) as u16, 1 + r.below(most) as u16];
    let mut faces = [0; 6].map(|_| None);
    for face in &mut faces {
        if r.below(2) == 0 {
            *face = node(r, None, 0, levels, (&first, steps));
        }
    }
    let texts = [["Zermatt", "Reine i Lofoten"][r.below(2) as usize], "summer 2023", "©somebody"].map(String::from);
    let [south, west] = [r.below(1_600_000_000) as i32 - 800_000_000, r.below(3_600_000_000) as i64 as i32];
    let west = west.clamp(-1_799_999_999, 1_799_999_999);
    File { levels, frame: [south, west, south + 1 + r.below(90_000_000) as i32, -west - 1], steps, texts, first, faces }
}

#[track_caller]
fn refused<T>(result: Result<T, Refused>) -> Refused {
    result.err().expect("it is let in")
}

/// Colours from the planes, in 16ths.
fn colour(shown: &Shown, x: usize, y: usize) -> [u8; 3] {
    let [light, warm, green] = [0, 1, 2].map(|plane| shown.planes[plane][y][x]);
    [light - green + warm, light + green, light - green - warm].map(|sum| part(sum, 16).clamp(0, 255) as u8)
}

/// How much of a photo counts in a cell: evenly between the four corners around it.
fn share(shown: &Shown, x: usize, y: usize) -> u8 {
    let [u, v] = [x, y].map(|at| (at as f64 + 0.5) / 8.0);
    let (i, j) = (u.floor(), v.floor());
    let of = |a: usize, b: usize| f64::from(u8::from(shown.corners[j as usize + b][i as usize + a]));
    let (u, v) = (u - i, v - j);
    let sum = (of(0, 0) * (1.0 - u) + of(1, 0) * u) * (1.0 - v) + (of(0, 1) * (1.0 - u) + of(1, 1) * u) * v;
    (255.0 * sum + 0.5).floor() as u8
}

#[test]
fn e2e_photos_come_out_as_they_went_in() {
    let mut r = Random(12);
    let (mut tiles, mut some, mut nothing) = (0, 0, 0);
    for round in 0..24 {
        let own = file(&mut r, 1 + round % 4);
        let bytes = own.written();
        // The beginning alone says what it is.
        let photos = Photos::new(&bytes[..bytes.len().min(Photos::FIRST)], bytes.len() as u64)
            .unwrap_or_else(|refused| panic!("{round}: {refused}"));
        assert_eq!((photos.levels(), photos.bytes()), (own.levels, bytes.len() as u64));
        assert_eq!([photos.name(), photos.when(), photos.notice()], [&own.texts[0], &own.texts[1], &own.texts[2]]);
        assert_eq!(photos.frame().map(|place| [place.lat(), place.lon()]).as_flattened(), own.frame);
        let mut way = PhotoWay::new(photos, &bytes);
        let mut all = own.tiles();
        // In any order.
        for i in (1..all.len()).rev() {
            all.swap(i, r.below(i as u64 + 1) as usize);
        }
        for (tile, node) in all {
            let found = way.to(tile).unwrap_or_else(|refused| panic!("{round} {tile:?}: {refused}"));
            let (Some(found), Some(node)) = (found, node) else {
                assert!(found.is_none() && node.is_none(), "{round} {tile:?}");
                nothing += 1;
                continue;
            };
            tiles += 1;
            assert_eq!((found.tile(), found.quarters()), (Some(tile), [0, 1, 2, 3].map(|i| node.quarters[i].is_some())));
            let cells = found.cells().unwrap();
            assert_eq!(cells.is_some(), node.answers.is_some());
            some += usize::from(cells.is_some());
            for (x, y) in (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (x, y))) {
                assert_eq!(cells.colour(x, y), colour(&node.shown, x, y), "{round} {tile:?} {x} {y}");
                assert_eq!(cells.share(x, y), share(&node.shown, x, y), "{round} {tile:?} {x} {y}");
            }
            assert!((0..34 * 34).all(|i| cells.corner(i % 34, i / 34) == node.shown.corners[i / 34][i % 34]));
            // The same for whoever wants all at once, with as many of the neighbours' cells as they like.
            for hem in [0, 1, 4] {
                let (first, wide) = (4 - hem, 256 + 2 * hem);
                let mut out = vec![7; 4 * wide * wide + 4];
                cells.write(hem, &mut out);
                for (i, own) in out.chunks_exact(4).take(wide * wide).enumerate() {
                    let (x, y) = (first + i % wide, first + i / wide);
                    let [r, g, b] = cells.colour(x, y);
                    assert_eq!(own, [r, g, b, cells.share(x, y)], "{hem} {x} {y}");
                }
                assert_eq!(out[4 * wide * wide..], [7; 4]);
            }
        }
        assert_eq!(way.to(Tile { level: own.levels, face: 0, x: 0, y: 0 }).err().map(|refused| refused.why), Some(Why::Missing));
    }
    assert!(tiles > 100 && some > 70 && nothing > 100, "{tiles} tiles, {some} with photos, {nothing} that are not there");
}

/// A small file whose first face has a photo and one quarter with one, and nothing else.
fn small(r: &mut Random) -> File {
    let mut own = file(r, 2);
    own.faces = [0; 6].map(|_| None);
    let steps = own.steps.map(i64::from);
    let mut tile = |coarse: Option<&Shown>, quarter: usize| {
        let mut all = vec![vec![false; 34]; 34];
        all[3][4..9].fill(true);
        let (questions, shown) = told(coarse, quarter, Some(&Meant { corners: all, waves: Box::new(waves(r.next())) }), steps);
        (packed(&questions, &own.first), shown)
    };
    let (answers, shown) = tile(None, 0);
    let (finer, quarter) = tile(Some(&shown), 2);
    let none = || [None, None, None, None];
    let quarter = Some(Box::new(Node { shown: quarter, answers: Some(finer), quarters: none() }));
    own.faces[0] = Some(Box::new(Node { shown, answers: Some(answers), quarters: [None, None, quarter, None] }));
    own
}

/// Reads all tiles that are in a file.
fn all(bytes: &[u8]) -> Result<usize, Refused> {
    let photos = Photos::new(bytes, bytes.len() as u64)?;
    let mut way = PhotoWay::new(&photos, bytes);
    let mut tiles: Vec<Tile> = (0..6).map(Tile::whole).collect();
    let mut next = 0;
    let mut read = 0;
    while let Some(tile) = tiles.get(next).copied() {
        next += 1;
        if let Some(found) = way.to(tile)? {
            read += 1;
            tiles.extend((0..4).filter(|i| found.quarters()[*i as usize]).map(|i| tile.quarter(i)));
        }
    }
    Ok(read)
}

#[test]
fn e2e_every_broken_rule_of_a_file_of_photos_is_named() {
    let mut r = Random(3);
    let own = small(&mut r);
    let good = own.written();
    assert_eq!(all(&good), Ok(2));
    let (bad, not) = (Why::Malformed, Why::Unsupported);

    // The beginning, with a sum that fits.
    let texts: usize = own.texts.iter().map(String::len).sum();
    let faces = 39 + texts + PLACES;
    let head = |at: usize, bytes: &[u8]| {
        all(&own.changed(&|tile, head| {
            if tile.is_none() {
                head[at..at + bytes.len()].copy_from_slice(bytes);
            }
        }))
    };
    let start = faces + 47 + 4;
    for (at, bytes, where_, why) in [
        (0, &b"PHOTO5"[..], 0, bad("something else than photos")),
        (6, &[2], 6, not("another version than 1")),
        (7, &[0, 0, 0, 0, 0], 7, bad("more bytes than it says")),
        (7, &[0, 0, 0, 0, 1], 7, Why::Truncated),
        (12, &[0], 12, bad("no such number of levels")),
        (12, &[21], 12, bad("no such number of levels")),
        (13, &900_000_001i32.to_le_bytes(), 13, bad("a place that is not on the globe")),
        (17, &(-1_800_000_001i32).to_le_bytes(), 13, bad("a place that is not on the globe")),
        (25, &1_800_000_001i32.to_le_bytes(), 13, bad("a place that is not on the globe")),
        (13, &own.frame[2].to_le_bytes(), 13, bad("a place without any ground")),
        (17, &own.frame[3].to_le_bytes(), 13, bad("a place without any ground")),
        (29, &[0, 0], 29, bad("steps that nothing can be told in")),
        (31, &4097u16.to_le_bytes(), 31, bad("steps that nothing can be told in")),
        (33, &101u16.to_le_bytes(), 33, Why::TooLarge),
        (35, &101u16.to_le_bytes(), 35, Why::TooLarge),
        (37, &1001u16.to_le_bytes(), 37, Why::TooLarge),
        (39, &[0xff], 39, bad("a text that is none")),
        (40, &[0x07], 39, bad("a text that is none")),
        (faces, &[0; 5], faces, bad("blocks that are not where they should be")),
        (faces, &(good.len() as u64).to_le_bytes()[..5], faces, bad("blocks that are not where they should be")),
        (faces, &(start as u64 - 1).to_le_bytes()[..5], faces, bad("blocks that are not where they should be")),
        (faces + 5, &(1u32 << 20 | 1).to_le_bytes()[..3], faces + 5, Why::TooLarge),
        (faces + 12 + 3, &[1], faces + 12, bad("a checksum of nothing")),
        (faces + 5, &[0; 7], faces, bad("blocks that are not where they should be")),
        (faces, &[0; 12], 39, bad("something behind the last block")),
        (faces, &(start as u64).to_le_bytes()[..5], 39, bad("something behind the last block")),
    ] {
        assert_eq!(head(at, bytes), Err(Refused { at: where_, why }), "{bytes:?} at {at}");
    }
    let empty = File { texts: ["".into(), "b".into(), "c".into()], ..small(&mut Random(3)) };
    assert_eq!(refused(all(&empty.written())), Refused { at: 39, why: bad("a text that is none") });
    // Each of the three has to be seen, and all that is in it.
    for text in [" ", "\u{2060}", "\u{2800}", "© \u{202e}ydobemos", "two\u{2028}lines"] {
        for i in 0..3 {
            let mut own = small(&mut Random(3));
            own.texts[i] = text.into();
            let at = 39 + own.texts[..i].iter().map(String::len).sum::<usize>();
            assert_eq!(refused(all(&own.written())), Refused { at, why: bad("a text that is none") }, "{text:?}");
        }
    }
    // With nothing in it at all.
    let nothing = File { faces: [0; 6].map(|_| None), ..small(&mut Random(3)) };
    assert_eq!(all(&nothing.written()), Ok(0));

    // The tiles.
    let (whole, quarter) = (Tile::whole(0), Tile::whole(0).quarter(2));
    let photos = Photos::new(&good, good.len() as u64).unwrap();
    let at = photos.place(whole, None).unwrap().unwrap().range().start as usize;
    let change = |of: Tile, change: &dyn Fn(&mut Vec<u8>)| {
        all(&own.changed(&|tile, block| {
            if tile == Some(of) {
                change(block);
            }
        }))
    };
    let set = |of: Tile, at: usize, bytes: &[u8]| change(of, &|block| block[at..at + bytes.len()].copy_from_slice(bytes));
    let long = good.len() - at;
    for (of, place, bytes, where_, why) in [
        (whole, 0, &[0u8][..], at, bad("a tile that is not known here")),
        (whole, 0, &[4], at, bad("a tile that is not known here")),
        (whole, 0, &[1], at + 34, bad("more answers than questions")),
        (quarter, 0, &[3], start, bad("quarters behind the last level")),
        (whole, 1, &(at as u64).to_le_bytes()[..5], at + 1, bad("blocks that are not where they should be")),
        (whole, 6 + 14, &[0; 7], at + 1, bad("blocks that are not where they should be")),
        (whole, 1, &[0; 33], at + 1, bad("quarters of which there is none")),
        (whole, 6 + 14, &[0xff; 3], at + 1 + 5 + 14, Why::TooLarge),
        (whole, 6 + 3, &[1], at + 1 + 5, bad("a checksum of nothing")),
    ] {
        assert_eq!(set(of, place, bytes), Err(Refused { at: where_, why }), "{bytes:?} at {place} of {of:?}");
    }
    assert_eq!(change(whole, &|block| block.push(0)), Err(Refused { at: good.len(), why: bad("a zero at the end that is not needed") }));
    let more = refused(change(whole, &|block| block.extend([1; 9])));
    assert!(more.why == bad("more answers than questions") && (long + at..=long + at + 9).contains(&more.at), "{more}");
    assert_eq!(change(whole, &|block| block.truncate(20)), Err(Refused { at: at + 20, why: Why::Truncated }));
    // One that says that there is a photo, and at no corner is one.
    let nowhere = Meant { corners: vec![vec![false; 34]; 34], waves: Box::new(|_, _, _| [0; 64]) };
    let coarse = &own.faces[0].as_ref().unwrap().shown;
    let answers = packed(&told(Some(coarse), 2, Some(&nowhere), own.steps.map(i64::from)).0, &own.first);
    assert_eq!(
        change(quarter, &|block| *block = [&[2], &answers[..]].concat()),
        Err(Refused { at: start + 1, why: bad("photos of nothing") })
    );

    // What is asked for has to be there, and out of this file.
    let (mut room, mut out, mut above) = (Room::default(), UnpackedPhoto::default(), UnpackedPhoto::default());
    let bytes = |tile: Tile, above: Option<&UnpackedPhoto>| {
        let range = photos.place(tile, above).unwrap().unwrap().range();
        &good[range.start as usize..range.end as usize]
    };
    let own_bytes = bytes(whole, None);
    photos.read(whole, own_bytes, None, &mut room, &mut out).unwrap();
    assert_eq!(
        refused(photos.read(whole, &own_bytes[1..], None, &mut room, &mut out)),
        Refused { at: good.len() - 1, why: Why::Truncated }
    );
    let longer = [own_bytes, &[1]].concat();
    assert_eq!(
        refused(photos.read(whole, &longer, None, &mut room, &mut out)),
        Refused { at: good.len(), why: bad("more bytes than the tile has") }
    );
    photos.read(whole, own_bytes, None, &mut room, &mut above).unwrap();
    let missing = Refused { at: 0, why: Why::Missing };
    assert_eq!(refused(photos.place(quarter, None)), missing);
    assert_eq!(refused(photos.place(quarter, Some(&out))), missing, "one that was refused");
    assert_eq!(refused(photos.place(Tile::whole(1).quarter(2), Some(&above))), missing);
    assert_eq!(refused(photos.place(whole, Some(&above))), missing);
    assert_eq!(refused(photos.place(Tile { x: 1, ..whole }, None)), missing);
    assert_eq!(refused(photos.place(Tile { face: 6, ..whole }, None)), missing);
    assert_eq!(refused(photos.place(quarter.quarter(0), Some(&above))), missing);
    assert_eq!(photos.place(Tile::whole(1), None), Ok(None));
    assert_eq!(refused(photos.read(Tile::whole(1), &[], None, &mut room, &mut out)), missing);
    let other = small(&mut Random(4)).written();
    let other = Photos::new(&other, other.len() as u64).unwrap();
    assert_eq!(refused(other.place(quarter, Some(&above))), missing, "a tile of another file");
    assert_eq!([Place::new(own.frame[0], own.frame[1]), Place::new(own.frame[2], own.frame[3])], photos.frame().map(Some));
}

#[test]
fn e2e_the_beginning_of_a_file_says_what_it_is() {
    let long = |of: char, long: usize| core::iter::repeat_n(of, long / of.len_utf8()).collect::<String>();
    let own = File { texts: [long('a', 100), long('ü', 100), long('©', 1000)], ..small(&mut Random(9)) };
    let bytes = own.written();
    assert!(bytes.len() > Photos::FIRST);
    let photos = Photos::new(&bytes[..Photos::FIRST], bytes.len() as u64).unwrap();
    assert_eq!([photos.name(), photos.when(), photos.notice()], [&own.texts[0], &own.texts[1], &own.texts[2]]);
    // It takes no byte more, and none less will do.
    assert_eq!(Photos::new(&bytes[..Photos::FIRST - 1], bytes.len() as u64).err().map(|refused| refused.why), Some(Why::Truncated));
}

#[test]
fn e2e_a_damaged_file_of_photos_is_noticed() {
    let good = small(&mut Random(5)).written();
    let mut file = good.clone();
    for bit in 0..8 * good.len() {
        file[bit / 8] ^= 1 << (bit % 8);
        assert!(all(&file).is_err(), "bit {bit}");
        file[bit / 8] ^= 1 << (bit % 8);
    }
    for end in 0..good.len() {
        let refused = refused(all(&good[..end]));
        // (The size stands before the texts, and is looked at behind them.)
        assert!(refused.why == Why::Truncated && refused.at <= end, "{end}: {refused}");
    }
}

/// Whoever writes a file with a right sum can write anything into it. Something comes out, or it is refused.
#[test]
fn e2e_any_bytes_are_photos_or_refused() {
    let mut r = Random(6);
    let own = small(&mut r);
    let (mut some, mut others) = (0, 0);
    for _ in 0..3_000 {
        let most = if r.below(20) == 0 { 60_000 } else { 400 };
        let (long, kind, seed) = (r.below(most) as usize, r.below(4), r.next());
        let bytes = own.changed(&|tile, block| {
            let mut r = Random(seed);
            if tile == Some(Tile::whole(0)) {
                block.truncate(34);
                block.extend((0..long).map(|_| match kind {
                    0 => r.next() as u8,
                    1 => 0xff,
                    2 => [0xff, 0xff, 0xfe, 0][r.below(4) as usize],
                    _ => (r.next() & r.next() & r.next()) as u8,
                }));
                block.push(1);
            }
        });
        match all(&bytes) {
            Ok(_) => some += 1,
            Err(refused) => {
                assert!(refused.at <= bytes.len(), "{refused}");
                others += 1;
            }
        }
    }
    assert!(some > 100 && others > 100, "{some} are photos, {others} are not");
}

#[test]
fn e2e_unpacking_photos_takes_no_memory() {
    let mut r = Random(8);
    let bytes = file(&mut r, 3).written();
    let held = HeldScope::begin();
    let photos = Photos::new(&bytes, bytes.len() as u64).unwrap();
    assert!(held.peak() < 2_000, "{} bytes for the beginning", held.peak());
    let (mut room, mut tiles) = (Room::default(), [UnpackedPhoto::default(), UnpackedPhoto::default(), UnpackedPhoto::default()]);
    let scope = AllocScope::begin();
    let mut read = 0;
    let mut go = |tiles: &mut [UnpackedPhoto; 3], tile: Tile| {
        let level = usize::from(tile.level);
        let (above, own) = tiles.split_at_mut(level);
        let Some(place) = photos.place(tile, above.last()).unwrap() else { return false };
        let range = place.range();
        photos.read(tile, &bytes[range.start as usize..range.end as usize], above.last(), &mut room, &mut own[0]).unwrap();
        read += 1;
        true
    };
    for face in 0..6 {
        let whole = Tile::whole(face);
        if go(&mut tiles, whole) {
            for quarter in (0..4).map(|i| whole.quarter(i)) {
                if go(&mut tiles, quarter) {
                    (0..4).for_each(|i| _ = go(&mut tiles, quarter.quarter(i)));
                }
            }
        }
    }
    assert_eq!(scope.allocs(), 0);
    assert!(read > 5, "{read}");
}
