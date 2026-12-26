//! What covers the ground, out of files that are written here after what the documents say (`crates/atlas_geo/src/cover.rs`,
//! `crates/atlas_gate/src/cover.rs`): question by question, slowly. The engine must have the same classes.
#![forbid(unsafe_code)]

use atlas_gate::{Cover, CoverWay, Covered, Ground, Refused, UnpackedCover, Why};
use atlas_geo::cover::{Cells, Room, WEIGHTS};
use atlas_geo::cube::Tile;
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

/// Cells along a side of a tile with its hem.
const SIDE: i64 = 258;
const CLASSES: u8 = 12;
const WATER: u8 = 8;

/// Rows from below, each from the left, with the hem.
type Rows = Vec<Vec<u8>>;

/// What is known of a cell: nothing beyond the hem, and nothing that was not told yet.
fn cell(rows: &Rows, x: i64, y: i64) -> Option<u8> {
    let inside = (0..SIDE).contains(&x) && (0..SIDE).contains(&y);
    inside.then(|| rows[y as usize][x as usize])
}

/// Which learned numbers speak for a yes, and whether it is one.
type Question = (Vec<usize>, bool);

/// All questions that tell a tile, in their order.
fn questions(coarse: &Rows, quarter: i64, tile: &Rows) -> Vec<Question> {
    let mut all = Vec::new();
    // A cell is in the coarser one with this number. The hem begins with the upper right quarter of one.
    let under = |at: i64, upper: i64| 128 * upper + (at + 1) / 2;
    let (right_half, upper_half) = (quarter % 2, quarter / 2);
    let parent = |i: i64, j: i64| cell(coarse, 128 * right_half + i, 128 * upper_half + j);
    let other = |class: Option<u8>, own: u8| class.is_some_and(|class| class != own);
    let bits = |all: &[bool]| all.iter().enumerate().map(|(i, bit)| usize::from(*bit) << i).sum::<usize>();
    // Where the tables begin.
    let sizes = [16_384, 4_096, 12 * 13 * 13, 12 * 13 * 13, 2_048, 144, 16, 144, 108];
    let table = |i: usize| -> usize { sizes[..i].iter().sum() };
    assert_eq!(table(9), WEIGHTS);

    // Blocks: a cell is in the one with this number.
    let block = |at: i64| (at + 1) / 16;
    let mut blocks = vec![vec![0usize; 17]; 17];
    for j in 0..17 {
        for i in 0..17 {
            let own = parent(8 * i, 8 * j).unwrap();
            // The coarser cells under it, of the 130 that are under the tile, and those around them.
            let alike = (8 * j..(8 * j + 8).min(130)).all(|y| {
                (8 * i..(8 * i + 8).min(130)).all(|x| {
                    let around = (-1..2).flat_map(|b| (-1..2).map(move |a| (a, b)));
                    around.into_iter().all(|(a, b)| !other(parent(x + a, y + b), own))
                })
            });
            if alike {
                let inside = |x: &i64, y: &i64| block(*x) == i && block(*y) == j;
                let cells = (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (x, y))).filter(|(x, y)| inside(x, y));
                let yes = cells.into_iter().all(|(x, y)| tile[y as usize][x as usize] == own);
                let before = if i > 0 { blocks[j as usize][i as usize - 1] } else { 0 };
                let below = if j > 0 { blocks[j as usize - 1][i as usize] } else { 0 };
                all.push((vec![table(8) + (before * 3 + below) * 12 + usize::from(own)], yes));
                blocks[j as usize][i as usize] = if yes { 2 } else { 1 };
            }
        }
    }
    for y in 0..SIDE {
        for x in 0..SIDE {
            if blocks[block(y) as usize][block(x) as usize] == 2 {
                continue;
            }
            let class = tile[y as usize][x as usize];
            let (i, j) = (under(x, 0), under(y, 0));
            let own = parent(i, j).unwrap();
            // The first cell of the hem is an upper right one.
            let (right, upper) = ((x + 1) % 2, (y + 1) % 2);
            let (across, up) = (2 * right - 1, 2 * upper - 1);
            // Of its coarser neighbours the one at (1, 0) is on its own side across, (0, 1) up or down.
            let coarser = |a: i64, b: i64| parent(i + a * across, j + b * up);
            let near = |a: i64, b: i64| if b == 0 || y + b >= 0 { cell(tile, x + a, y + b) } else { None };
            let around: Vec<bool> = [(1, 0), (0, 1), (1, 1), (-1, 0), (0, -1), (-1, 1), (1, -1), (-1, -1)]
                .iter()
                .map(|(a, b)| other(coarser(*a, *b), own))
                .collect();
            let of_its_own: Vec<Option<u8>> =
                [(-1, 0), (0, -1), (-1, -1), (1, -1), (-2, 0), (0, -2), (2, -1)].iter().map(|(a, b)| near(*a, *b)).collect();
            let theirs: Vec<bool> = of_its_own.iter().map(|class| other(*class, own)).collect();
            let quarter = (right + 2 * upper) as usize;
            let number = |class: Option<u8>| usize::from(class.unwrap_or(12));
            let two = |a: Option<u8>, b: Option<u8>| (usize::from(own) * 13 + number(a)) * 13 + number(b);
            all.push((
                vec![
                    table(0) + quarter + 4 * bits(&around) + 1024 * bits(&theirs[..4]),
                    table(1) + bits(&theirs) + 128 * bits(&around[..3]) + 1024 * quarter,
                    table(2) + two(of_its_own[0], of_its_own[1]),
                    table(3) + two(coarser(1, 0), coarser(0, 1)),
                ],
                class == own,
            ));
            if class == own {
                continue;
            }
            let mut asked = vec![own];
            let neighbours = [of_its_own[0], of_its_own[1], coarser(1, 0), coarser(0, 1), of_its_own[3], of_its_own[2], coarser(1, 1)];
            for neighbour in neighbours.into_iter().flatten() {
                if asked.contains(&neighbour) || asked.contains(&class) {
                    continue;
                }
                let before = asked.len() - 1;
                asked.push(neighbour);
                let mut after: Vec<u8> = neighbours.into_iter().flatten().filter(|class| !asked.contains(class)).collect();
                after.sort();
                // Each of the neighbours counts, whether it has the same class as another one or not.
                let like = [
                    near(-1, 0),
                    near(0, -1),
                    near(-1, -1),
                    near(1, -1),
                    coarser(1, 0),
                    coarser(0, 1),
                    coarser(1, 1),
                    near(-2, 0),
                    near(0, -2),
                ];
                let like: Vec<bool> = like.iter().map(|class| *class == Some(neighbour)).collect();
                all.push((
                    vec![
                        table(4) + bits(&like) + 512 * quarter,
                        table(5) + 12 * usize::from(neighbour) + usize::from(own),
                        table(6) + 4 * before.min(3) + after.len().min(3),
                    ],
                    class == neighbour,
                ));
            }
            let left: Vec<u8> = (0..CLASSES).filter(|class| !asked.contains(class)).collect();
            if !asked.contains(&class) {
                for guess in left[..left.len() - 1].iter().take_while(|guess| **guess <= class) {
                    all.push((vec![table(7) + 12 * usize::from(own) + usize::from(*guess)], class == *guess));
                }
            }
        }
    }
    all
}

/// The number that gives these answers, without the zeros at its end: `low` is as long as it has to be, and always whole.
fn packed(questions: &[Question], weights: &[i8]) -> Vec<u8> {
    let mut low = vec![0u8; 4];
    let mut range = f64::from(u32::MAX);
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
    for (by, yes) in questions {
        let sum: f64 = by.iter().map(|place| f64::from(weights[*place])).sum();
        let chance = (32_768.0 / (1.0 + (-sum.clamp(-143.0, 143.0) / 16.0).exp())).round();
        let bound = (range / 32_768.0).floor() * chance;
        if *yes {
            range = bound;
        } else {
            add(&mut low, bound as u64);
            range -= bound;
        }
        while range < 16_777_216.0 {
            range *= 256.0;
            low.push(0);
        }
    }
    // The next number with as many zeros as possible that is still in the range.
    for zeros in [3, 2, 1, 0] {
        let step = 1u64 << (8 * zeros);
        let end = low[low.len() - 4..].iter().fold(0u64, |number, byte| number << 8 | u64::from(*byte));
        let up = end.div_ceil(step) * step - end;
        if (up as f64) < range {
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
#[derive(Clone)]
enum Node {
    All(u8),
    /// With the answers that tell it, packed.
    Tile(Rows, Option<Vec<Node>>, Vec<u8>),
}

impl Node {
    fn tile(coarse: &Rows, quarter: usize, rows: Rows, quarters: Option<Vec<Node>>, weights: &[i8]) -> Self {
        let answers = packed(&questions(coarse, quarter as i64, &rows), weights);
        Self::Tile(rows, quarters, answers)
    }
}

fn water() -> Rows {
    vec![vec![WATER; 258]; 258]
}

struct File {
    levels: u8,
    notice: Vec<u8>,
    weights: Vec<i8>,
    faces: Vec<Node>,
}

/// Does something to the block of a tile before its sum is taken, or to the list of the faces.
type Change<'a> = &'a dyn Fn(Option<Tile>, &mut Vec<u8>);

impl File {
    /// The blocks of these tiles, one after the other, and what a list says of them.
    fn together(&self, tiles: &[(Tile, &Node)], out: &mut Vec<u8>, change: Change<'_>) -> Vec<u8> {
        let mut entries = Vec::new();
        let mut blocks = Vec::new();
        for (tile, node) in tiles {
            match node {
                Node::All(class) => entries.push((u32::from(*class), 0)),
                Node::Tile(_, quarters, answers) => {
                    let mut block = vec![u8::from(quarters.is_some())];
                    if let Some(quarters) = quarters {
                        let quarters: Vec<(Tile, &Node)> = (0..4).map(|i| (tile.quarter(i), &quarters[i as usize])).collect();
                        block.extend(self.together(&quarters, out, change));
                    }
                    block.extend(answers);
                    change(Some(*tile), &mut block);
                    entries.push((block.len() as u32 + 16, crc32(&block)));
                    blocks.push(block);
                }
            }
        }
        let first = if blocks.is_empty() { 0 } else { out.len() as u64 };
        out.extend(blocks.concat());
        let mut list = first.to_le_bytes()[..5].to_vec();
        for (what, sum) in entries {
            list.extend(&what.to_le_bytes()[..3]);
            list.extend(sum.to_le_bytes());
        }
        list
    }

    fn head(&self) -> Vec<u8> {
        let numbers: Vec<u8> = self.weights.iter().map(|number| *number as u8).collect();
        [&b"COVER\x01"[..], &[self.levels], &(self.notice.len() as u16).to_le_bytes(), &self.notice, &numbers].concat()
    }

    fn changed(&self, change: Change<'_>) -> Vec<u8> {
        let head = self.head();
        let mut out = head.clone();
        let faces: Vec<(Tile, &Node)> = (0..6).map(|face| (Tile::whole(face), &self.faces[usize::from(face)])).collect();
        let mut list = self.together(&faces, &mut out, change);
        change(None, &mut list);
        out.extend(&list);
        out.extend(crc32(&[head, list].concat()).to_le_bytes());
        out
    }

    fn written(&self) -> Vec<u8> {
        self.changed(&|_, _| {})
    }

    /// All tiles that say something, with those that they are quarters of before them.
    fn tiles(&self) -> Vec<(Tile, &Node)> {
        let mut all: Vec<(Tile, &Node)> = (0..6).map(|face| (Tile::whole(face), &self.faces[usize::from(face)])).collect();
        let mut next = 0;
        while let Some((tile, node)) = all.get(next).copied() {
            next += 1;
            if let Node::Tile(_, Some(quarters), _) = node {
                all.extend((0..4).map(|i| (tile.quarter(i), &quarters[i as usize])));
            }
        }
        all
    }
}

/// Learned from nothing: any numbers can be in a file.
fn weights(r: &mut Random) -> Vec<i8> {
    let most = 1 + r.below(127) as i64;
    (0..WEIGHTS).map(|_| (r.below(2 * most as u64 + 1) as i64 - most) as i8).collect()
}

/// Ground after the coarser one, more or less of which is something else: from a few straight fields to no order at all.
fn ground(r: &mut Random, coarse: &Rows, quarter: usize) -> Rows {
    let mut rows: Rows = (0..258)
        .map(|y: usize| (0..258).map(|x: usize| coarse[128 * (quarter / 2) + y.div_ceil(2)][128 * (quarter % 2) + x.div_ceil(2)]).collect())
        .collect();
    for _ in 0..r.below(12) {
        let (x, y, class) = (r.below(258) as usize, r.below(258) as usize, r.below(12) as u8);
        let [wide, high] = [(); 2].map(|()| 1 + r.below(60) as usize);
        rows[y..(y + high).min(258)].iter_mut().for_each(|row| row[x..(x + wide).min(258)].fill(class));
    }
    let (some, kinds) = ([0, 40, 700, 200_000][r.below(4) as usize], 1 + r.below(12));
    for _ in 0..some {
        rows[r.below(258) as usize][r.below(258) as usize] = r.below(kinds) as u8;
    }
    rows
}

/// A file as somebody might write it. What is finer in a place ends anywhere.
fn example(r: &mut Random, levels: u8) -> File {
    fn node(r: &mut Random, coarse: &Rows, quarter: usize, more: u8, weights: &[i8]) -> Node {
        if r.below(4) == 0 {
            return Node::All(r.below(12) as u8);
        }
        let rows = ground(r, coarse, quarter);
        let quarters = (more > 0 && r.below(4) > 0).then(|| (0..4).map(|i| node(r, &rows, i, more - 1, weights)).collect());
        Node::tile(coarse, quarter, rows, quarters, weights)
    }
    let weights = weights(r);
    let faces = (0..6).map(|_| node(r, &water(), 0, levels - 1, &weights)).collect();
    File { levels, notice: "© somebody, 2021".into(), weights, faces }
}

fn same(cells: &Cells, rows: &Rows) -> bool {
    cells.rows().iter().map(|row| &row[..]).eq(rows.iter().map(|row| &row[..]))
}

/// What is wrong with a file, for somebody who reads all of it.
fn wrong(file: &[u8]) -> Option<Refused> {
    let cover = match Cover::whole(file) {
        Ok(cover) => cover,
        Err(refused) => return Some(refused),
    };
    let mut way = CoverWay::new(&cover, file);
    let mut waiting: Vec<Tile> = (0..6).rev().map(Tile::whole).collect();
    while let Some(tile) = waiting.pop() {
        match way.to(tile) {
            Err(refused) => return Some(refused),
            Ok(Covered::Cells(_)) if tile.level + 1 < cover.levels() => waiting.extend([3, 2, 1, 0].map(|i| tile.quarter(i))),
            Ok(_) => {}
        }
    }
    None
}

#[test]
fn e2e_what_covers_the_ground_comes_out_as_it_went_in() {
    let mut r = Random(1);
    let mut seen = [0; 4];
    for levels in [1, 2, 3, 4, 2] {
        let file = example(&mut r, levels);
        let written = file.written();
        let cover = Cover::whole(&written).unwrap();
        assert_eq!((cover.levels(), cover.notice()), (levels, "© somebody, 2021"));
        let (all, mut way) = (file.tiles(), CoverWay::new(&cover, &written));
        // One after the other, then as they come.
        let order: Vec<usize> = (0..all.len()).chain((0..2 * all.len()).map(|_| r.below(all.len() as u64) as usize)).collect();
        for i in order {
            let (tile, node) = all[i];
            // And one that is finer in its place, if there can be one.
            let finer = (tile.level + 1 < levels).then(|| tile.quarter(r.below(4) as u32));
            match node {
                Node::All(class) => {
                    for tile in [Some(tile), finer].into_iter().flatten() {
                        assert_eq!(way.to(tile), Ok(Covered::All(*class)), "{tile:?}");
                    }
                    seen[0] += 1;
                }
                Node::Tile(rows, quarters, _) => {
                    assert!(matches!(way.to(tile), Ok(Covered::Cells(cells)) if same(cells, rows)), "{tile:?} of {levels} levels");
                    if let (None, Some(finer)) = (quarters, finer) {
                        assert_eq!(way.to(finer), Ok(Covered::Coarser(tile.level)));
                        seen[1] += 1;
                    }
                    seen[2 + usize::from(quarters.is_some())] += 1;
                }
            }
        }
        // No tile is finer, and none is beyond a face.
        let nothing = Err(Refused { at: 0, why: Why::Missing });
        assert_eq!(way.to(Tile { level: levels, face: 0, x: 0, y: 0 }), nothing);
        assert_eq!(way.to(Tile { level: 0, face: 6, x: 0, y: 0 }), nothing);
        assert_eq!(way.to(Tile { level: 0, face: 0, x: 1, y: 0 }), nothing);
    }
    assert!(seen.iter().all(|seen| *seen > 10), "{seen:?}");
}

/// Whoever wants a tile knows after each block where the next one is, and nothing else has to be read.
#[test]
fn e2e_only_the_blocks_on_the_way_are_read() {
    let mut r = Random(2);
    let file = example(&mut r, 4);
    let written = file.written();
    let size = written.len() as u64;
    let end = Cover::end(size);
    assert!(end.end == size && (end.end - end.start) as usize == 5 + 6 * 7 + 4);
    let head = file.head().len();
    assert!(head <= Cover::FIRST);
    // The beginning alone will do, or more of it.
    for first in [head, head + 1, written.len()] {
        assert!(Cover::new(&written[..first], &written[end.start as usize..], size).is_ok());
    }
    let cover = Cover::new(&written[..head], &written[end.start as usize..], size).unwrap();

    // Every tile by itself, from its face on. The blocks lie one behind the other: those of quarters before the tile, and in the
    // order in which the list has them.
    let mut blocks = Vec::new();
    for (tile, node) in file.tiles() {
        let (mut room, mut above) = (Room::default(), None::<UnpackedCover>);
        let mut found = None;
        for level in 0..=tile.level {
            let part = tile.above(level);
            let ground = cover.ground(part, above.as_ref()).unwrap();
            found = ground;
            let Some(Ground::Block(place)) = ground else { break };
            let range = place.range().start as usize..place.range().end as usize;
            let mut own = UnpackedCover::default();
            assert_eq!((own.tile(), own.cells(), own.quarters()), (None, None, None));
            cover.read(part, &written[range.clone()], above.as_ref(), &mut room, &mut own).unwrap();
            if part == tile {
                blocks.push(range);
            }
            above = Some(own);
        }
        match (node, found, above) {
            (Node::All(class), Some(Ground::All(found)), _) => assert_eq!(*class, found),
            (Node::Tile(rows, quarters, _), Some(Ground::Block(_)), Some(own)) => {
                assert!(own.tile() == Some(tile) && same(own.cells().unwrap(), rows));
                assert_eq!(own.quarters().is_some(), quarters.is_some());
            }
            _ => panic!("{tile:?} is something else"),
        }
    }
    blocks.sort_by_key(|block| block.start);
    assert!(blocks.len() > 8);
    assert!(blocks[0].start == head && blocks[blocks.len() - 1].end == end.start as usize);
    assert!(blocks.windows(2).all(|two| two[0].end == two[1].start), "there is nothing between them");

    // Several may ask at once.
    std::thread::scope(|scope| {
        for turn in [1, 3] {
            let (cover, written, all) = (&cover, &written, file.tiles());
            scope.spawn(move || {
                let mut way = CoverWay::new(cover, written);
                for i in 0..all.len() {
                    let (tile, node) = all[turn * i % all.len()];
                    let right = match (way.to(tile).unwrap(), node) {
                        (Covered::All(class), Node::All(own)) => class == *own,
                        (Covered::Cells(cells), Node::Tile(rows, ..)) => same(cells, rows),
                        _ => false,
                    };
                    assert!(right, "{tile:?}");
                }
            });
        }
    });
}

/// A small file with something in every place: the first face of a class, the second a tile without quarters, the third one with
/// a class, a tile, a tile, and nothing known.
fn small(r: &mut Random) -> File {
    let weights = weights(r);
    let leaf = |r: &mut Random, coarse: &Rows, quarter: usize| loop {
        let rows = ground(r, coarse, quarter);
        if rows != *coarse {
            return Node::tile(coarse, quarter, rows, None, &weights);
        }
    };
    let own = ground(r, &water(), 0);
    let quarters = vec![Node::All(3), leaf(r, &own, 1), leaf(r, &own, 2), Node::All(0)];
    let own = Node::tile(&water(), 0, own, Some(quarters), &weights);
    let faces = vec![Node::All(8), leaf(r, &water(), 0), own, Node::All(0), Node::All(11), Node::All(8)];
    File { levels: 2, notice: "whose it is".into(), weights, faces }
}

#[test]
fn e2e_every_broken_rule_of_what_covers_the_ground_is_named() {
    let mut r = Random(3);
    let good = small(&mut r);
    let written = good.written();
    assert_eq!(wrong(&written), None);
    let (bad, not) = (Why::Malformed, Why::Unsupported);
    let refuse = |at: usize, why: Why| Some(Refused { at, why });
    let end = written.len() - 51;

    // Its beginning.
    for (at, byte, why) in [
        (0, b'c', bad("something else than what covers the ground")),
        (4, b'S', bad("something else than what covers the ground")),
        (5, 0, not("another version than 1")),
        (5, 2, not("another version than 1")),
        (6, 0, bad("no such number of levels")),
        (6, 17, bad("no such number of levels")),
        // The sum stands at the end.
        (6, 3, Why::Damaged),
        (8, 4, Why::TooLarge),
        (30, 1, Why::Damaged),
    ] {
        let mut file = written.clone();
        file[at] = byte;
        let place = match why {
            Why::Damaged => end + 47,
            Why::TooLarge => 7,
            _ if at < 5 => 0,
            _ => at,
        };
        assert_eq!(wrong(&file), refuse(place, why), "{byte} at {at}");
    }
    let text = bad("a text about whose data it is that is none");
    for notice in [&b""[..], b"two\nlines", b"\xff\xfe", b"a bell\x07"] {
        let file = File { notice: notice.to_vec(), ..small(&mut Random(3)) };
        assert_eq!(wrong(&file.written()), refuse(9, text), "{notice:?}");
    }
    // Nor one that nobody sees, or in which something is that nobody sees.
    for notice in [" ", "\u{2060}", "\u{2800}", "© \u{202e}ydobemos", "two\u{2028}lines"] {
        let file = File { notice: notice.into(), ..small(&mut Random(3)) };
        assert_eq!(wrong(&file.written()), refuse(9, text), "{notice:?}");
    }
    assert_eq!(wrong(&File { notice: vec![b'a'; 1000], ..small(&mut Random(3)) }.written()), None);
    assert_eq!(wrong(&File { notice: vec![b'a'; 1001], ..small(&mut Random(3)) }.written()), refuse(7, Why::TooLarge));
    for long in 0..written.len() {
        assert!(Cover::whole(&written[..long]).is_err(), "{long} bytes of it");
    }
    let mut longer = written.clone();
    longer.push(0);
    assert!(wrong(&longer).is_some());

    // What is said about the faces, and about the quarters of a tile. (Every sum is right.)
    let there = bad("blocks that are not where they should be");
    let face = Tile::whole(2);
    let with = |of: Option<Tile>, change: &dyn Fn(&mut Vec<u8>)| {
        wrong(&good.changed(&|tile, bytes| {
            if tile == of {
                change(bytes);
            }
        }))
    };
    let mut starts = Vec::new();
    {
        let cover = Cover::whole(&written).unwrap();
        for face in [1, 2] {
            let Ok(Some(Ground::Block(place))) = cover.ground(Tile::whole(face), None) else { panic!("no block") };
            starts.push(place.range());
        }
    }
    let own = starts[1].start as usize;
    for (of, start, list, first) in [(None, end, 0, 0), (Some(face), own, 1, 0)] {
        let entry = |i: usize| list + 5 + 7 * i;
        // One without a block: a class that there is, one that there is not, and a sum of nothing.
        assert_eq!(with(of, &|bytes| bytes[entry(first)] = 11), None);
        for class in 12..=16 {
            assert_eq!(with(of, &|bytes| bytes[entry(first)] = class), refuse(start + entry(first), bad("a class that there is not")));
        }
        assert_eq!(with(of, &|bytes| bytes[entry(first) + 3] = 1), refuse(start + entry(first), bad("a checksum of nothing")));
        // Blocks that end behind the place where they are told of.
        assert_eq!(with(of, &|bytes| bytes[list + 4] = 1), refuse(start + list, there));
        assert_eq!(with(of, &|bytes| bytes[entry(first + 1) + 2] = 0x10), refuse(start + list, there));
        // Blocks that nobody could fill with answers. Whoever reads the file would fetch them before anybody can see that.
        let long = |bytes: u32| (bytes + 16).to_le_bytes();
        assert_eq!(with(of, &|bytes| bytes[entry(first + 1)..][..3].copy_from_slice(&long(1_200_000)[..3])), refuse(start + list, there));
        let too_large = refuse(start + entry(first + 1), Why::TooLarge);
        for many in [1_200_001, 0xff_ffff - 16] {
            assert_eq!(with(of, &|bytes| bytes[entry(first + 1)..][..3].copy_from_slice(&long(many)[..3])), too_large);
        }
        // Not the block that is there.
        assert_eq!(with(of, &|bytes| bytes[entry(1) + 4] ^= 1).map(|refused| refused.why), Some(Why::Damaged));
    }
    // The last block of a face ends where the end of the file begins.
    assert_eq!(with(None, &|bytes| bytes[0] = bytes[0].wrapping_sub(1)), refuse(end, bad("something between the last block and the end")));
    // Without a block there is no place for one.
    let nothing = File { levels: 1, notice: "whose it is".into(), weights: good.weights.clone(), faces: vec![Node::All(8); 6] };
    assert_eq!(wrong(&nothing.written()), None);
    let end_of_nothing = nothing.head().len();
    let elsewhere = nothing.changed(&|_, list| list[0] = 1);
    assert_eq!(wrong(&elsewhere), refuse(end_of_nothing, there));

    // Blocks.
    let more = bad("more answers than questions");
    assert_eq!(with(Some(face), &|bytes| bytes[0] = 2), refuse(own, bad("quarters that are neither there nor not")));
    assert_eq!(with(Some(face), &|bytes| bytes.truncate(20)), refuse(own + 20, Why::Truncated));
    assert_eq!(with(Some(face), &|bytes| bytes.truncate(33)), refuse(own + 33, Why::Truncated));
    let quarter = Some(face.quarter(1));
    let start = {
        let mut way = CoverWay::new(Cover::whole(&written).unwrap(), &written);
        way.to(face).unwrap();
        let cover = Cover::whole(&written).unwrap();
        let mut own = UnpackedCover::default();
        let bytes = &written[starts[1].start as usize..starts[1].end as usize];
        cover.read(face, bytes, None, &mut Room::default(), &mut own).unwrap();
        let Some([_, Ground::Block(place), ..]) = own.quarters() else { panic!("no quarter") };
        place.range().start as usize
    };
    assert_eq!(with(quarter, &|bytes| bytes[0] = 1), refuse(start, bad("quarters behind the last level")));
    let long = std::cell::Cell::new(0);
    let zero = with(quarter, &|bytes| {
        long.set(bytes.len());
        bytes.push(0);
    });
    assert_eq!(zero, refuse(start + long.get(), bad("a zero at the end that is not needed")));
    let last = with(quarter, &|bytes| bytes.extend([1; 9]));
    assert!(
        matches!(last, Some(Refused { at, why }) if why == more && at >= start + long.get() && at <= start + long.get() + 4),
        "{last:?}"
    );

    // Bytes of a tile that are too few or too many, and a tile that is not the one that they are of.
    let cover = Cover::whole(&written).unwrap();
    let mut room = Room::default();
    let mut own = UnpackedCover::default();
    let bytes = &written[starts[0].start as usize..starts[0].end as usize];
    let at = starts[0].start as usize;
    let mut read = |tile, bytes: &[u8]| cover.read(tile, bytes, None, &mut room, &mut own).err();
    assert_eq!(read(Tile::whole(1), bytes), None);
    assert_eq!(read(Tile::whole(1), &bytes[1..]), refuse(at + bytes.len() - 1, Why::Truncated));
    assert_eq!(read(Tile::whole(1), &[bytes, &[0]].concat()), refuse(at + bytes.len(), bad("more bytes than the tile has")));
    // There is none of that face to read, and no quarter without the face.
    assert_eq!(read(Tile::whole(0), bytes), refuse(0, Why::Missing));
    assert_eq!(read(face.quarter(1), bytes), refuse(0, Why::Missing));
    // After that there is nothing in it.
    assert_eq!((own.tile(), own.cells()), (None, None));
    // And such an empty one is not what a face is a quarter of, for that is nothing at all: a face told after the cells that are left
    // in it would come out wrong.
    let empty = UnpackedCover::default();
    for above in [&own, &empty] {
        assert_eq!(cover.ground(Tile::whole(1), Some(above)), Err(Refused { at: 0, why: Why::Missing }));
        assert_eq!(cover.ground(face.quarter(1), Some(above)), Err(Refused { at: 0, why: Why::Missing }));
        let mut out = UnpackedCover::default();
        assert_eq!(cover.read(Tile::whole(1), bytes, Some(above), &mut Room::default(), &mut out).err(), refuse(0, Why::Missing));
    }

    // Two files that are alike but for one block: the tiles of one are not those of the other.
    let mut above = UnpackedCover::default();
    let bytes = &written[starts[1].start as usize..starts[1].end as usize];
    cover.read(face, bytes, None, &mut room, &mut above).unwrap();
    assert!(cover.ground(face.quarter(1), Some(&above)).is_ok());
    assert_eq!(cover.ground(Tile::whole(4).quarter(1), Some(&above)), Err(Refused { at: 0, why: Why::Missing }));
    let other = File { notice: "somebody else's".into(), ..small(&mut Random(3)) }.written();
    assert_eq!(Cover::whole(&other).unwrap().ground(face.quarter(1), Some(&above)), Err(Refused { at: 0, why: Why::Missing }));
}

/// Whatever the bytes of a tile are, a tile comes out or it is refused, in as much time as a tile takes.
#[test]
fn e2e_any_bytes_are_a_tile_or_refused() {
    let mut r = Random(4);
    let good = small(&mut r);
    let written = good.written();
    // One bit is always noticed.
    for _ in 0..300 {
        let mut file = written.clone();
        let at = r.below(file.len() as u64) as usize;
        file[at] ^= 1 << r.below(8);
        assert!(wrong(&file).is_some(), "a bit of byte {at}");
    }
    // With the right sum there are other answers, or something is wrong.
    let (mut tiles, mut refused) = (0, 0);
    for turn in 0..60 {
        let bytes: Vec<u8> =
            (0..[600, 60_000][turn % 2] + r.below(3000)).map(|_| if turn % 3 == 0 { 0xff } else { r.next() as u8 }).collect();
        let file = good.changed(&|tile, block| {
            if tile == Some(Tile::whole(1)) {
                block.truncate(1);
                block.extend(&bytes);
            }
        });
        let cover = Cover::whole(&file).unwrap();
        match CoverWay::new(&cover, &file).to(Tile::whole(1)) {
            Ok(Covered::Cells(cells)) => {
                assert!(cells.as_bytes().iter().all(|class| *class < 12));
                tiles += 1;
            }
            Ok(_) => panic!("no tile"),
            Err(why) => {
                assert!(matches!(why.why, Why::Malformed(_)), "{why}");
                refused += 1;
            }
        }
    }
    assert!(tiles > 10 && refused > 10, "{tiles} tiles, {refused} refused");
    // Any bytes at all.
    for _ in 0..2000 {
        let bytes: Vec<u8> = (0..r.below(200)).map(|_| r.next() as u8).collect();
        assert!(Cover::whole(&bytes).is_err());
        assert!(Cover::whole(&[&b"COVER\x01\x02"[..], &bytes].concat()).is_err());
    }
}

/// What is known of a file takes no more memory than twice its beginning has bytes, and to unpack a tile takes none.
#[test]
fn what_covers_the_ground_takes_as_much_memory_as_was_promised() {
    let mut r = Random(5);
    let file = small(&mut r);
    let written = file.written();
    let held = HeldScope::begin();
    let cover = Cover::whole(&written).unwrap();
    assert!(held.peak() <= 2 * (file.head().len() as i64 + 51), "{} bytes", held.peak());
    let mut way = CoverWay::new(&cover, &written);
    let tiles: Vec<Tile> = file.tiles().iter().map(|(tile, _)| *tile).collect();
    let scope = AllocScope::begin();
    let read = tiles.iter().filter(|tile| matches!(way.to(**tile), Ok(Covered::Cells(_)))).count();
    assert_eq!((read, scope.allocs()), (4, 0));
}
