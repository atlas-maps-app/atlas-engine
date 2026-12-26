//! Buildings in tiles, out of files that are written here after the description of the format
//! (`crates/atlas_gate/src/buildings.rs`), right and with one thing wrong.
#![forbid(unsafe_code)]

use atlas_buildings::{Link, Mesh, Vertex};
use atlas_gate::buildings::{self, Codes, File, Next, Room, Size, Solids};
use atlas_gate::{Refused, Why};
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
    /// From `-n` to `n`.
    fn around(&mut self, n: i64) -> i64 {
        self.below(2 * n as u64 + 1) as i64 - n
    }
}

type Steps = [i64; 2];

/// A solid, each way from the corner on with which it is written.
#[derive(Clone, Debug, Default, PartialEq)]
struct Told {
    joined: bool,
    ways: Vec<Vec<Steps>>,
    height: Steps,
    /// Whether nobody says how high it is.
    guessed: bool,
    roof: Option<Roof>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Roof {
    rises: Vec<i64>,
    nodes: Vec<[i64; 3]>,
    normals: Vec<Steps>,
    /// The ways round each face.
    faces: Vec<Vec<Vec<usize>>>,
}

/// What the reader says about a solid.
fn told(next: &Next) -> Told {
    let solid = &next.solid;
    fn cut<T: Copy, U>(all: &[T], ends: &[u16], into: impl Fn(T) -> U) -> Vec<Vec<U>> {
        let mut from = 0;
        ends.iter()
            .map(|end| {
                let part = all[from..usize::from(*end)].iter().map(|one| into(*one)).collect();
                from = usize::from(*end);
                part
            })
            .collect()
    }
    let ways = cut(solid.corners, solid.ends, |p| p.map(i64::from));
    let atlas_buildings::Roof { rises, nodes, normals, ways: around, ends, faces } = solid.roof;
    let roof = Roof {
        rises: rises.iter().map(|rise| i64::from(*rise)).collect(),
        nodes: nodes.iter().map(|node| node.map(i64::from)).collect(),
        normals: normals.iter().map(|normal| normal.map(i64::from)).collect(),
        faces: {
            let all = cut(around, ends, usize::from);
            let mut from = 0;
            let mut face = |end: &u16| all[std::mem::replace(&mut from, usize::from(*end))..usize::from(*end)].to_vec();
            faces.iter().map(&mut face).collect()
        },
    };
    let height = [solid.bottom, solid.top].map(i64::from);
    let roof = Some(roof).filter(|roof| *roof != Roof::default());
    Told { joined: next.joined, ways, height, guessed: next.guessed, roof }
}

/// The tables in their order, and how many symbols they have.
const TABLES: [usize; 10] = [21, 18, 10, 10, 16, 16, 16, 17, 11, 8];
const SIZE: usize = 0;
const PLACE: usize = 1;
const CLOSE_4: usize = 2;
const CLOSE: usize = 3;
const TURN_1: usize = 4;
const TURN: usize = 5;
const BESIDE: usize = 6;
const LONG: usize = 7;
const HEIGHT: usize = 8;
const HIGH: usize = 9;
/// Two symbols of SIZE, and one of PLACE.
const END: usize = 19;
const SPECIAL: usize = 20;
const KNOWN: usize = 17;
/// Where the map of all files comes from.
const NOTICE: &str = "\u{a9} nobody: these buildings were made up by a test, 24 December 2026";
/// Where the codes of a file begin, and the six numbers behind them.
const CODES: usize = 8 + 1 + 2 + NOTICE.len();
const SIZES: usize = CODES + 72;

/// Lengths of codes that leave none out, for all symbols of a table: any one is made two longer
/// ones until there are enough.
fn random_lengths(r: &mut Random, symbols: usize) -> Vec<u8> {
    let mut lengths = vec![1, 1];
    while lengths.len() < symbols {
        let i = r.below(lengths.len() as u64) as usize;
        if lengths[i] < 9 {
            lengths[i] += 1;
            lengths.push(lengths[i]);
        }
    }
    (1..symbols).for_each(|i| lengths.swap(i, r.below(i as u64 + 1) as usize));
    lengths
}

/// The codes of a table: from the shortest to the longest, each the lowest that does not begin with
/// one that is given out already.
fn codes(lengths: &[u8]) -> Vec<Vec<bool>> {
    let mut order: Vec<usize> = (0..lengths.len()).filter(|i| lengths[*i] > 0).collect();
    order.sort_by_key(|i| (lengths[*i], *i));
    let mut given: Vec<Vec<bool>> = vec![vec![]; lengths.len()];
    for i in order {
        let code = (0..1u32 << lengths[i]).map(|code| in_bits(code.into(), lengths[i].into()));
        let is_left = |code: &Vec<bool>| !given.iter().any(|other| !other.is_empty() && code.starts_with(other));
        given[i] = code.into_iter().find(is_left).expect("one that is left");
    }
    given
}

/// The highest first.
fn in_bits(n: i64, bits: u32) -> Vec<bool> {
    (0..bits).rev().map(|bit| n >> bit & 1 == 1).collect()
}

fn in_bytes(bits: &[bool]) -> Vec<u8> {
    bits.chunks(8).map(|eight| eight.iter().enumerate().map(|(i, bit)| u8::from(*bit) << (7 - i)).sum()).collect()
}

fn long([x, y]: Steps) -> i64 {
    x * x + y * y
}

fn less(a: Steps, b: Steps) -> Steps {
    [a[0] - b[0], a[1] - b[1]]
}

/// `a / b` to the nearest whole number, or up from just between two.
fn nearest(a: i64, b: i64) -> i64 {
    (a as f64 / b as f64 + 0.5).floor() as i64
}

/// Writes the solids of a tile. Where the format leaves a choice it is made by chance.
struct Writer {
    lengths: Vec<Vec<u8>>,
    codes: Vec<Vec<Vec<bool>>>,
    out: Vec<bool>,
    chance: Random,
    at: Steps,
    longest: Steps,
    walls: Vec<[Steps; 2]>,
    heights: Vec<(Steps, bool)>,
    /// How often each choice was made.
    known: usize,
    guessed: usize,
    /// So many bits it took at most to say how far something is beside a direction.
    beside: u32,
}

impl Writer {
    fn new(seed: u64) -> Self {
        let mut chance = Random(seed);
        let lengths: Vec<Vec<u8>> = TABLES.iter().map(|symbols| random_lengths(&mut chance, *symbols)).collect();
        let codes = lengths.iter().map(|lengths| codes(lengths)).collect();
        let (at, longest, walls, heights) = ([0, 0], [1, 0], vec![], vec![([0, 179], true)]);
        Self { lengths, codes, out: vec![], chance, at, longest, walls, heights, known: 0, guessed: 0, beside: 0 }
    }

    /// The codes as the reader gets them.
    fn table(&self) -> [u8; 72] {
        table(&self.lengths)
    }

    fn symbol(&mut self, table: usize, symbol: usize) -> &mut Self {
        self.out.extend(&self.codes[table][symbol]);
        self
    }

    fn bits(&mut self, n: u32, bits: i64) -> &mut Self {
        self.out.extend(in_bits(bits, n));
        self
    }

    fn number(&mut self, n: i64) -> &mut Self {
        let bits = (0..).find(|bits| n < 1 << bits).unwrap();
        if bits > 1 { self.bits(bits - 1, n) } else { self }
    }

    fn size(&mut self, n: usize) -> &mut Self {
        if n <= 8 {
            return self.symbol(SIZE, n - 3);
        }
        let more = (1..).find(|more| n < 7 + (2 << more)).unwrap();
        self.symbol(SIZE, 5 + more).bits(more as u32, n as i64 - 7 - (1 << more))
    }

    fn place(&mut self, to: Steps) -> &mut Self {
        let n = (0..).find(|n| to.iter().all(|at| (-(1 << n)..1 << n).contains(at))).unwrap();
        self.symbol(PLACE, n).bits(n as u32 + 1, to[0]).bits(n as u32 + 1, to[1])
    }

    fn way(&mut self, way: &[Steps], is_first: bool) {
        let n = way.len();
        self.size(n);
        let mut longest = [0, 0];
        let back = self.walls.iter().rev().take(256).position(|wall| *wall == [way[1], way[0]]);
        let begin = match back.filter(|_| self.chance.below(5) > 0) {
            Some(back) => {
                self.symbol(PLACE, KNOWN).bits(8, back as i64);
                self.known += 1;
                longest = less(way[1], way[0]);
                2
            }
            None => {
                self.place(less(way[0], self.at));
                1
            }
        };
        let mut quarters = 0;
        for k in begin..n {
            let step = less(way[k], way[k - 1]);
            let mut is_guessed = false;
            if k == n - 1 && n > 3 {
                let [x, y] = less(way[k], guess(way));
                is_guessed = x.abs() < 2 && y.abs() < 2 && self.chance.below(9) > 0;
                self.guessed += usize::from(is_guessed);
                let off = if is_guessed { 1 + 3 * (x + 1) + y + 1 } else { 0 };
                self.symbol(if n == 4 { CLOSE_4 } else { CLOSE }, off as usize);
            }
            if !is_guessed {
                let along = if longest == [0, 0] { self.longest } else { longest };
                self.step(if k == 1 { TURN_1 } else { TURN }, along, step, &mut quarters);
            }
            if long(step) > long(longest) {
                (longest, quarters) = (step, 0);
            }
        }
        if is_first {
            self.longest = longest;
        }
        self.at = way[0];
        self.walls.extend((0..n).map(|i| [way[i], way[(i + 1) % n]]));
    }

    fn step(&mut self, table: usize, along: Steps, step: Steps, quarters: &mut i64) {
        let [x, y] = along;
        // How far along each direction and how far beside it.
        let ways = [[x, y], [-y, x], [-x, -y], [y, -x]].map(|[x, y]| {
            let axis = usize::from(y.abs() > x.abs());
            let far = step[axis] * [x, y][axis].signum();
            (far, step[1 - axis] - nearest(far * [x, y][1 - axis], [x, y][axis].abs()))
        });
        let forwards: Vec<usize> = (0..4).filter(|i| ways[*i].0 >= 0).collect();
        let least = forwards.iter().copied().min_by_key(|i| ways[*i].1.abs()).unwrap();
        let any = forwards[self.chance.below(forwards.len() as u64) as usize];
        let chosen = if self.chance.below(4) > 0 { least } else { any };
        let (far, beside) = ways[chosen];
        let more = (chosen as i64 - *quarters).rem_euclid(4) as usize;
        *quarters = chosen as i64;
        self.turn(table, more, beside).far(far);
    }

    fn turn(&mut self, table: usize, more: usize, beside: i64) -> &mut Self {
        match beside {
            0 => self.symbol(table, 4 * more),
            1 => self.symbol(table, 4 * more + 1),
            -1 => self.symbol(table, 4 * more + 2),
            _ => {
                let bits = (2..).find(|bits| beside.abs() < 1 << bits).unwrap();
                self.beside = self.beside.max(bits as u32);
                self.symbol(table, 4 * more + 3).symbol(BESIDE, bits - 2);
                self.number(beside.abs()).bits(1, i64::from(beside < 0))
            }
        }
    }

    fn far(&mut self, far: i64) -> &mut Self {
        let bits = (0..).find(|bits| far < 1 << bits).unwrap();
        self.symbol(LONG, bits).number(far)
    }

    /// A height that somebody says.
    fn height(&mut self, height: Steps) -> &mut Self {
        self.high_as(height, false)
    }

    fn high_as(&mut self, height: Steps, guessed: bool) -> &mut Self {
        let before = self.heights.iter().position(|other| *other == (height, guessed));
        if let Some(i) = before {
            self.heights.remove(i);
        }
        self.heights.insert(0, (height, guessed));
        self.heights.truncate(9);
        match (before, height) {
            (Some(i), _) => return self.symbol(HEIGHT, i),
            (None, [0, top @ 1..=4096]) => self.symbol(HEIGHT, 9).bits(12, top - 1),
            (None, [bottom, top]) => self.symbol(HEIGHT, 10).bits(15, bottom).bits(15, top),
        };
        self.bits(1, i64::from(guessed))
    }

    fn high(&mut self, high: i64, before: &mut Vec<i64>) {
        match before.iter().position(|other| *other == high) {
            Some(i) => {
                before.remove(i);
                self.symbol(HIGH, i);
            }
            None => {
                self.symbol(HIGH, 7).bits(15, high);
            }
        }
        before.insert(0, high);
        before.truncate(7);
    }

    fn count(&mut self, n: usize) -> &mut Self {
        let bits = (0..).find(|bits| n < 1 << bits).unwrap();
        self.bits(5, bits.into()).number(n as i64)
    }

    fn roof(&mut self, roof: &Roof, first: Steps, corners: usize) {
        let holes = roof.faces.iter().any(|ways| ways.len() > 1);
        let is = [!roof.rises.is_empty(), !roof.normals.is_empty(), holes];
        is.iter().for_each(|is| self.out.push(*is));
        let mut before = vec![0];
        roof.rises.iter().for_each(|high| self.high(*high, &mut before));
        self.count(roof.nodes.len());
        let mut last = first;
        for (i, [x, y, high]) in roof.nodes.iter().enumerate() {
            self.place(less([*x, *y], last));
            last = [*x, *y];
            self.high(*high, &mut before);
            roof.normals.get(i).into_iter().flatten().for_each(|looks| self.out.extend(in_bits(*looks, 8)));
        }
        self.count(roof.faces.iter().map(Vec::len).sum());
        let largest = (corners + roof.nodes.len() - 1) as i64;
        let bits = (0..).find(|bits| largest < 1 << bits).unwrap();
        let mut next = 0;
        for (i, way) in roof.faces.iter().flat_map(|ways| ways.iter().enumerate()) {
            self.size(way.len());
            if holes {
                self.bits(1, i64::from(i > 0));
            }
            for number in way {
                let is_next = *number == next;
                self.bits(1, i64::from(is_next));
                if !is_next {
                    self.bits(bits, *number as i64);
                }
                next = number + 1;
            }
        }
    }

    fn solid(&mut self, solid: &Told) {
        let is = [solid.joined, solid.ways.len() > 1, solid.roof.is_some()];
        if is.contains(&true) {
            self.symbol(SIZE, SPECIAL);
            self.out.extend(is);
        }
        for (i, way) in solid.ways.iter().enumerate() {
            self.way(way, i == 0);
            if i > 0 {
                self.bits(1, i64::from(i + 1 < solid.ways.len()));
            }
        }
        self.high_as(solid.height, solid.guessed);
        if let Some(roof) = &solid.roof {
            self.roof(roof, solid.ways[0][0], solid.ways.iter().map(Vec::len).sum());
        }
    }

    /// All that is written, with the end behind it.
    fn done(&mut self) -> Vec<u8> {
        self.symbol(SIZE, END);
        in_bytes(&self.out)
    }
}

fn table(lengths: &[Vec<u8>]) -> [u8; 72] {
    let mut all: Vec<u8> = lengths.concat();
    all.push(0);
    let bytes: Vec<u8> = all.chunks(2).map(|two| two[0] + 16 * two[1]).collect();
    bytes.try_into().unwrap()
}

/// Where the last corner of a way is guessed.
fn guess(way: &[Steps]) -> Steps {
    let [a, b, c, d] = [way[0], way[1], way[way.len() - 3], way[way.len() - 2]];
    if way.len() == 4 {
        return [d[0] + a[0] - b[0], d[1] + a[1] - b[1]];
    }
    // d + s * p = a + t * q, where p and q are at right angles to the walls.
    let ([px, py], [qx, qy]) = ([c[1] - d[1], d[0] - c[0]], [a[1] - b[1], b[0] - a[0]]);
    let all = px * qy - py * qx;
    let s = (a[0] - d[0]) * qy - (a[1] - d[1]) * qx;
    if all == 0 { d } else { [d[0] + nearest(s * px, all), d[1] + nearest(s * py, all)] }
}

/// Twice the area on the left of a way.
fn area(way: &[Steps]) -> i64 {
    (0..way.len()).map(|i| [way[i], way[(i + 1) % way.len()]]).map(|[a, b]| a[0] * b[1] - a[1] * b[0]).sum()
}

/// A way round something: a turned rectangle, or one with right angles, or any, somewhere.
fn random_way(r: &mut Random, larger: i64) -> Vec<Steps> {
    let middle = [r.around(8000), r.around(8000)];
    let turn = r.below(1 << 20) as f64;
    let mut way: Vec<Steps> = match r.below(3) {
        0 | 1 => {
            // A stair from corner to corner of a rectangle, and round behind it.
            let n = 1 + r.below(5);
            let mut stair = vec![[0.0, 0.0]];
            for _ in 0..n {
                let [x, y] = stair[stair.len() - 1];
                let [right, up] = [0; 2].map(|_: u32| (1 + r.below(larger as u64)) as f64);
                stair.extend([[x + right, y], [x + right, y + up]]);
            }
            let last = stair[stair.len() - 1];
            stair.push([0.0, last[1]]);
            let (sin, cos) = turn.sin_cos();
            stair.iter().map(|[x, y]| [cos * x - sin * y, sin * x + cos * y].map(|at| at.round() as i64)).collect()
        }
        _ => {
            let most = if r.below(20) == 0 { 300 } else { 9 };
            let n = 3 + r.below(most);
            let far = |r: &mut Random| (larger as u64 / 4 + r.below(larger as u64)) as f64;
            let corner = |i: u64| {
                let (sin, cos) = (std::f64::consts::TAU * i as f64 / n as f64 + turn).sin_cos();
                let far = far(r);
                [far * cos, far * sin].map(|at| at.round() as i64)
            };
            (0..n).map(corner).collect()
        }
    };
    way.iter_mut().for_each(|at| *at = [at[0] + middle[0], at[1] + middle[1]]);
    way.dedup();
    while way.first() == way.last() {
        way.pop();
    }
    let first = r.below(way.len() as u64) as usize;
    way.rotate_left(first);
    way
}

/// Solids of which only that is right what the format asks for: their faces go anywhere.
fn random_solid(r: &mut Random, before: &[Told]) -> Told {
    let (mut ways, holes) = (Vec::new(), if r.below(6) == 0 { 1 + r.below(3) } else { 0 });
    while ways.len() as u64 <= holes {
        let size = if r.below(30) == 0 { 7000 } else { 400 };
        let mut way = random_way(r, size);
        // Now and then along a wall that is there.
        if let Some(other) = before.last().filter(|_| ways.is_empty() && r.below(3) == 0) {
            let other = &other.ways[0];
            let i = r.below(other.len() as u64) as usize;
            let [a, b] = [other[(i + 1) % other.len()], other[i]];
            way = vec![a, b, [b[0] + a[1] - b[1] + r.around(2), b[1] + b[0] - a[0]], [a[0] + a[1] - b[1], a[1] + b[0] - a[0]]];
        }
        let is_one = way.len() > 2 && area(&way) > 0 && (0..way.len()).all(|i| way[i] != way[(i + 1) % way.len()]);
        if is_one && way.iter().flatten().all(|at| i16::try_from(*at).is_ok()) {
            if !ways.is_empty() {
                way.reverse();
            }
            ways.push(way);
        }
    }
    let bottom = if r.below(4) == 0 { r.below(5000) as i64 } else { 0 };
    let high = [179, 224, 1 + r.below(300) as i64, 1 + r.below(12_000) as i64][r.below(4) as usize];
    let corners: usize = ways.iter().map(Vec::len).sum();
    let roof = (r.below(4) == 0).then(|| {
        let high = |r: &mut Random| if r.below(3) == 0 { r.below(9) as i64 * 32 } else { r.below(15_000) as i64 };
        let rises: Vec<i64> = if r.below(2) == 0 { (0..corners).map(|_| high(r)).collect() } else { vec![] };
        let near = |r: &mut Random| ways[0][0].map(|at: i64| (at + r.around(500)).clamp(-32_768, 32_767));
        let nodes: Vec<[i64; 3]> = (0..r.below(12)).map(|_| (near(r), high(r))).map(|([x, y], high)| [x, y, high]).collect();
        // The faces of a curved one go through its nodes only.
        let is_curved = r.below(3) == 0 && !nodes.is_empty();
        let normals = if is_curved { nodes.iter().map(|_| [r.around(127), r.around(127)]).collect() } else { vec![] };
        let first = if is_curved { corners } else { 0 };
        let all = (corners + nodes.len() - first) as u64;
        let way = |r: &mut Random| {
            let from = r.below(all);
            // One after the other, or anywhere.
            let next = |i: u64, r: &mut Random| if r.below(3) == 0 { r.below(all) } else { (from + i) % all };
            (0..3 + r.below(8)).map(|i| first + next(i, r) as usize).collect::<Vec<usize>>()
        };
        let few = u64::from(rises.is_empty() || is_curved);
        let faces: Vec<Vec<Vec<usize>>> = (0..few + r.below(6)).map(|_| (0..1 + r.below(9) / 7).map(|_| way(r)).collect()).collect();
        Roof { rises, nodes, normals, faces }
    });
    Told { joined: !before.is_empty() && r.below(5) == 0, ways, height: [bottom, bottom + high], guessed: r.below(3) == 0, roof }
}

fn random_solids(r: &mut Random, n: usize) -> Vec<Told> {
    let mut all: Vec<Told> = Vec::new();
    for _ in 0..n {
        let next = random_solid(r, &all);
        all.push(next);
    }
    all
}

/// The most that any of them has of everything.
fn most(solids: &[Told]) -> Size {
    let most = |count: &dyn Fn(&Told) -> usize| solids.iter().map(count).max().unwrap_or(0).try_into().unwrap();
    let of_roofs = |count: fn(&Roof) -> usize| most(&|solid| solid.roof.as_ref().map_or(0, count));
    Size {
        corners: most(&|solid| solid.ways.iter().map(Vec::len).sum()),
        walks: most(&|solid| solid.ways.len()),
        nodes: of_roofs(|roof| roof.nodes.len()),
        around: of_roofs(|roof| roof.faces.iter().flatten().map(Vec::len).sum()),
        ways: of_roofs(|roof| roof.faces.iter().map(Vec::len).sum()),
        faces: of_roofs(|roof| roof.faces.len()),
    }
}

/// All solids of a tile, or why they are refused.
fn read(table: &[u8; 72], solids: &[u8], room: &mut Room) -> Result<Vec<Told>, Refused> {
    let codes = Codes::read(table)?;
    let (mut solids, mut all) = (Solids::new(&codes, solids), Vec::new());
    let end = loop {
        match solids.next(room) {
            Ok(Some(next)) => all.push(told(&next)),
            Ok(None) => break Ok(all),
            Err(refused) => break Err(refused),
        }
    };
    // After the end there is nothing, and a refusal is final.
    let again = solids.next(room).map(|next| assert!(next.is_none()));
    assert_eq!(again.err(), end.as_ref().err().copied());
    end
}

#[test]
fn e2e_solids_come_out_as_they_went_in() {
    let mut r = Random(2028);
    let (mut known, mut guessed, mut count) = (0, 0, 0);
    for n in 0..400 {
        let many = r.below(60) as usize;
        let solids = random_solids(&mut r, many);
        let mut writer = Writer::new(n);
        solids.iter().for_each(|solid| writer.solid(solid));
        let mut room = Room::of(&most(&solids));
        let read = read(&writer.table(), &writer.done(), &mut room).unwrap_or_else(|why| panic!("{n}: {why}"));
        for (read, solid) in read.iter().zip(&solids) {
            assert_eq!(read, solid, "tile {n}");
        }
        assert_eq!(read.len(), solids.len(), "tile {n}");
        (known, guessed, count) = (known + writer.known, guessed + writer.guessed, count + solids.len());
    }
    assert!(count > 10_000 && known > 1000 && guessed > 4000, "{count} solids, {known} walls and {guessed} corners not said");
}

/// What chance does not come by: as many corners as may be, the wall that was said 256 walls before,
/// and the longest steps beside a direction. (A reader that gets one of these wrong got through all
/// other tests.)
#[test]
fn e2e_the_largest_of_everything_comes_out_as_it_went_in() {
    /// Round a circle from a place on, by the angles of some of `n` corners.
    fn circle(n: usize, radius: f64) -> Vec<Steps> {
        let corner = |i: usize| (std::f64::consts::TAU * i as f64 / n as f64).sin_cos();
        (0..n).map(corner).map(|(sin, cos)| [radius * cos, radius * sin].map(|at| at.round() as i64)).collect()
    }
    fn flat(ways: Vec<Vec<Steps>>) -> Told {
        Told { ways, height: [0, 100], ..Told::default() }
    }
    fn turned(mut way: Vec<Steps>) -> Vec<Steps> {
        way.reverse();
        way
    }
    let far = 32_767;
    let square = |x: i64| vec![[x, 0], [x + 9, 0], [x + 9, 9], [x, 9]];
    let nodes = |n: i64| (0..n).map(|i| [i % 100, i / 100, i % 7]).collect::<Vec<[i64; 3]>>();
    let mut others = vec![
        // Every number of corners from 9 on takes a symbol and some bits.
        flat(vec![circle(1031, 9000.0)]),
        flat(vec![circle(1032, 9000.0)]),
        flat(vec![circle(2000, 30_000.0)]),
        // As many as anything may have, in one way and in two.
        flat(vec![circle(10_000, 32_000.0)]),
        flat(vec![circle(6000, 32_000.0), turned(circle(4000, 16_000.0))]),
        // From one end of what can be said to the other, along a direction and beside another one.
        flat(vec![vec![[-far - 1, far], [-far - 1, -far - 1], [far, -far - 1], [far, far]]]),
        flat(vec![vec![[-far - 1, -far - 1], [far, far], [-far - 1, far]]]),
        flat(vec![vec![[-far - 1, -far - 1], [0, -1], [far, -far - 1], [far, far]]]),
        // From the third corner to the fourth is at a right angle to the longest before it. Whoever
        // tells it along that one all the same is twice as far beside it as anything can be wide.
        flat(vec![vec![[-far - 1, -far - 1], [far, far], [-far - 1, far], [far - 99, -far + 98], [0, -far - 1]]]),
        // All of the numbers that 16 bits can say for corners and nodes.
        Told { roof: Some(Roof { rises: vec![0, 0, 9, 9], nodes: nodes(65_532), ..Roof::default() }), ..flat(vec![square(0)]) },
        // Where both walls are parallel the last corner is guessed where the one before is.
        flat(vec![vec![[0, 0], [10, 0], [10, 10], [0, 10], [-1, 9]]]),
        flat(vec![vec![[0, 0], [10, 0], [10, 10], [5, 10], [4, 11]]]),
    ];
    // A face as large as an outline may be, and one with a hole.
    let mut roof = Roof { rises: vec![0, 0, 9, 9], nodes: nodes(9996), ..Roof::default() };
    roof.faces = vec![vec![(0..10_000).collect()], vec![(0..9000).collect(), (9000..10_000).collect()]];
    others.push(Told { roof: Some(roof), ..flat(vec![square(0)]) });
    // The first wall of 65 squares, as the one before and as the 256th before.
    let row = |n: i64| (0..n).map(|i| flat(vec![square(20 * i)])).collect::<Vec<Told>>();
    let along = |x: i64| flat(vec![vec![[x + 9, 0], [x, 0], [x, -9], [x + 9, -9]]]);
    let (mut known, mut beside) = (0, 0);
    for solids in others.into_iter().map(|one| vec![one]).chain([[row(64), vec![along(0)]].concat(), [row(65), vec![along(0)]].concat()]) {
        for seed in 0..20 {
            let mut writer = Writer::new(seed);
            solids.iter().for_each(|solid| writer.solid(solid));
            let (table, bytes) = (writer.table(), writer.done());
            assert!(read(&table, &bytes, &mut Room::of(&most(&solids))).unwrap() == solids, "{} solids, {seed}", solids.len());
            known += writer.known;
            beside = beside.max(writer.beside);
        }
    }
    assert_eq!(beside, 17, "as many bits as there are symbols for");
    assert!((8..=20).contains(&known), "{known} times the 256th wall was named, and never the 257th");
}

/// What the format says about a solid, whoever wrote it. And whoever makes a mesh of it may refuse
/// it, no more.
fn check(next: &Next) {
    let is = told(next);
    for (i, way) in is.ways.iter().enumerate() {
        assert!(way.len() > 2 && (area(way) > 0) == (i == 0) && area(way) != 0, "{is:?}");
        assert!((0..way.len()).all(|k| way[k] != way[(k + 1) % way.len()]), "{is:?}");
    }
    let [bottom, top] = is.height;
    assert!(0 <= bottom && (bottom < top || bottom == top && is.roof.is_some()), "{is:?}");
    if let Some(roof) = is.roof {
        let all = next.solid.corners.len() + roof.nodes.len();
        assert!(roof.faces.iter().all(|ways| !ways.is_empty() && ways.iter().all(|way| way.len() > 2)), "{roof:?}");
        assert!(roof.faces.iter().flatten().flatten().all(|i| *i < all), "{roof:?}");
        assert!(roof.rises.is_empty() || roof.rises.len() == next.solid.corners.len(), "{roof:?}");
        assert!(roof.normals.is_empty() || roof.normals.len() == roof.nodes.len(), "{roof:?}");
        let mut all_round = roof.faces.iter().flatten().flatten();
        assert!(roof.normals.is_empty() || !roof.faces.is_empty() && all_round.all(|i| *i >= next.solid.corners.len()), "{roof:?}");
        let highs = roof.rises.iter().chain(roof.nodes.iter().map(|[_, _, high]| high));
        assert!(highs.into_iter().all(|high| (0..=32_767).contains(&(top + high))), "{roof:?}");
    }
    let [vertices, indices] = next.solid.most();
    let (mut vertices, mut indices) = (vec![Vertex::default(); vertices], vec![0; indices]);
    let mut links = vec![Link::default(); next.solid.room()];
    let _ = Mesh::new(&mut vertices, &mut indices).add(&next.solid, 0, true, &mut links);
}

/// Everything about a tile that can be wrong, and how it is written.
type Broken = (&'static str, fn(&mut Writer));

#[test]
fn e2e_every_broken_rule_of_solids_is_named() {
    const SQUARE: [Steps; 4] = [[0, 0], [10, 0], [10, 10], [0, 10]];
    fn square(w: &mut Writer, is: i64) -> &mut Writer {
        w.symbol(SIZE, SPECIAL).bits(3, is).way(&SQUARE, true);
        w
    }
    /// A roof on that: whether its corners have heights, whether it is curved, whether faces have holes.
    fn roof(w: &mut Writer, is: i64) -> &mut Writer {
        square(w, 1).height([0, 100]).bits(3, is)
    }
    /// So many corners on a parabola.
    fn curve(n: usize) -> Vec<Steps> {
        (0..n as i64).map(|i| [i, i * i / 5000]).collect()
    }
    /// An outline with as many corners as there may be, and a roof with so many faces that go round all of it.
    fn all_round(w: &mut Writer, faces: usize) {
        w.symbol(SIZE, SPECIAL).bits(3, 1).way(&curve(10_000), true);
        w.height([0, 100]).bits(3, 0).count(0).count(faces);
        for i in 0..faces {
            // (Its first number is 0. That needs saying where 10,000 would be the next.)
            _ = if i == 0 { w.size(10_000).bits(1, 1) } else { w.size(10_000).bits(1, 0).bits(14, 0) };
            (1..10_000).for_each(|_| _ = w.bits(1, 1));
        }
    }
    let broken: [Broken; 46] = [
        ("a way without a size", |w| _ = w.symbol(SIZE, SPECIAL).bits(3, 2).symbol(SIZE, SPECIAL)),
        ("a way without a size", |w| _ = w.symbol(SIZE, SPECIAL).bits(3, 2).symbol(SIZE, END)),
        ("a way without a size", |w| _ = roof(w, 0).count(1).symbol(PLACE, 0).bits(2, 0).symbol(HIGH, 0).count(1).symbol(SIZE, END)),
        ("something special that is not", |w| _ = square(w, 0).height([0, 100])),
        ("something special that is not", |w| _ = square(w, 4).height([0, 100])),
        ("a place in more bits than it takes", |w| _ = w.size(4).symbol(PLACE, 3).bits(4, 3).bits(4, -4)),
        ("a place in more bits than it takes", |w| _ = w.size(4).symbol(PLACE, 1).bits(2, 0).bits(2, -1)),
        ("a wall that is not there", |w| _ = w.size(4).symbol(PLACE, KNOWN).bits(8, 0)),
        ("a wall that is not there", |w| {
            w.way(&SQUARE, true);
            w.height([0, 100]).size(4).symbol(PLACE, KNOWN).bits(8, 4);
        }),
        // One more than may be cut at once: in one way, with a hole, and in faces of roofs.
        ("more corners than anything has", |w| w.way(&curve(10_001), true)),
        ("more corners than anything has", |w| {
            w.symbol(SIZE, SPECIAL).bits(3, 2).way(&curve(9000), true);
            w.size(1001);
        }),
        ("more corners than anything has", |w| {
            w.symbol(SIZE, SPECIAL).bits(3, 3).way(&curve(3000), true);
            let hole: Vec<Steps> = curve(3000).iter().rev().map(|[x, y]| [x + 700, y + 700]).collect();
            w.way(&hole, false);
            w.bits(1, 0).height([0, 100]).bits(3, 4);
            (0..6000).for_each(|_| _ = w.symbol(HIGH, 0));
            w.count(0).count(1).size(10_001);
        }),
        ("more corners than anything has", |w| {
            roof(w, 5);
            (0..4).for_each(|_| _ = w.symbol(HIGH, 0));
            w.count(0).count(3);
            // (Those of the face before do not count.)
            for (size, is_hole) in [(9999, 0), (9999, 0), (3, 1)] {
                w.size(size).bits(1, is_hole);
                (0..if is_hole == 0 { size } else { 0 }).for_each(|i| match i {
                    0 => _ = w.bits(1, 0).bits(2, 1),
                    _ if i % 2 == 0 => _ = w.bits(1, 0).bits(2, 1),
                    _ => _ = w.bits(1, 1),
                });
            }
        }),
        // Four times the square of 10,000. (Three times are let in, as is seen below.)
        ("more to cut into triangles than anything has", |w| all_round(w, 3)),
        ("a corner that is out of reach", |w| _ = w.size(4).place([32_767, 0]).turn(TURN_1, 0, 0).far(1)),
        ("a corner that is out of reach", |w| _ = w.size(4).place([0, -32_768]).turn(TURN_1, 3, 0).far(1)),
        ("a corner that is there twice", |w| _ = w.size(4).place([0, 0]).turn(TURN_1, 0, 0).far(0)),
        // The guess is 1 to the left of the third corner, and the fourth 1 to the right of that.
        ("a corner that is there twice", |w| {
            w.size(4).place([0, 0]).turn(TURN_1, 0, 0).far(1).turn(TURN, 1, 0).far(5).symbol(CLOSE_4, 8);
        }),
        ("a way that ends at its beginning, or goes the wrong way round", |w| w.way(&[[0, 0], [10, 0], [0, 0]], true)),
        ("a way that ends at its beginning, or goes the wrong way round", |w| w.way(&[[0, 0], [10, 0], [20, 0]], true)),
        ("a way that ends at its beginning, or goes the wrong way round", |w| w.way(&[[0, 0], [0, 10], [10, 0]], true)),
        ("a way that ends at its beginning, or goes the wrong way round", |w| square(w, 2).way(&[[2, 2], [4, 2], [2, 4]], false)),
        ("a height that was not there", |w| {
            w.way(&SQUARE, true);
            w.symbol(HEIGHT, 1);
        }),
        ("a height that was not there", |w| _ = roof(w, 4).symbol(HIGH, 1)),
        ("heights in more bits than they take", |w| {
            w.way(&SQUARE, true);
            w.symbol(HEIGHT, 10).bits(15, 0).bits(15, 4096).bits(1, 0);
        }),
        // It is the one before, or the first of all. (If one is a guess and the other is not, both are
        // said, and that is right.)
        ("heights in more bits than they take", |w| {
            w.way(&SQUARE, true);
            w.height([7, 9]).way(&[[20, 0], [30, 0], [30, 10]], true);
            w.symbol(HEIGHT, 10).bits(15, 7).bits(15, 9).bits(1, 0);
        }),
        ("heights in more bits than they take", |w| {
            w.way(&SQUARE, true);
            w.symbol(HEIGHT, 9).bits(12, 178).bits(1, 1);
        }),
        ("a height in more bits than it takes", |w| _ = roof(w, 4).symbol(HIGH, 7).bits(15, 3).symbol(HIGH, 7).bits(15, 0)),
        ("something that ends where it begins, or below", |w| {
            w.way(&SQUARE, true);
            w.height([5, 5]);
        }),
        ("something that ends where it begins, or below", |w| {
            square(w, 1).height([5, 4]).bits(3, 4);
            (0..4).for_each(|_| _ = w.symbol(HIGH, 0));
            w.count(0).count(0);
        }),
        ("a roof that is out of reach", |w| _ = square(w, 1).height([0, 32_767]).bits(3, 4).symbol(HIGH, 7).bits(15, 1)),
        ("more than can be counted", |w| _ = roof(w, 0).bits(5, 17)),
        ("more than can be counted", |w| {
            roof(w, 0).count(65_533);
            (0..65_533).for_each(|_| _ = w.symbol(PLACE, 0).bits(2, 0).symbol(HIGH, 0));
        }),
        ("a wall where there is none", |w| _ = roof(w, 0).count(1).symbol(PLACE, KNOWN)),
        ("a node that is out of reach", |w| _ = roof(w, 0).count(1).place([40_000, 0]).symbol(HIGH, 0)),
        ("a hole in nothing", |w| _ = roof(w, 1).count(0).count(1).size(3).bits(1, 1)),
        // Of 5 the last is number 4. Three bits can say 5.
        ("a face round something that is not there", |w| {
            roof(w, 0).count(1).place([1, 1]).symbol(HIGH, 0).count(1).size(3).bits(1, 0).bits(3, 5);
        }),
        ("a face round something that is not there", |w| {
            roof(w, 0).count(1).place([1, 1]).symbol(HIGH, 0).count(1).size(3).bits(1, 0).bits(3, 4).bits(1, 1);
        }),
        ("a number in more bits than it takes", |w| {
            roof(w, 0).count(1).place([1, 1]).symbol(HIGH, 0).count(1).size(3).bits(1, 0).bits(3, 3).bits(1, 0).bits(3, 4);
        }),
        ("a roof that is not what it says", |w| _ = roof(w, 0).count(1).place([1, 1]).symbol(HIGH, 0).count(0)),
        // A curved one whose faces go through corners of the outline, or that has none: there
        // nobody says how it looks. (One without nodes was refused before there was a rule for all
        // of them, as a roof that is not what it says.)
        ("a curved roof at a corner that does not say how it looks", |w| _ = roof(w, 2).count(0).count(1).size(3).bits(3, 7)),
        ("a curved roof at a corner that does not say how it looks", |w| {
            roof(w, 2).count(1).place([1, 1]).symbol(HIGH, 0).bits(8, 0).bits(8, 0);
            w.count(1).size(3).bits(1, 0).bits(3, 3);
        }),
        ("a roof that is not what it says", |w| {
            roof(w, 6);
            (0..4).for_each(|_| _ = w.symbol(HIGH, 0));
            w.count(1).place([1, 1]).symbol(HIGH, 0).bits(8, 0).bits(8, 0).count(0);
        }),
        ("a roof that is not what it says", |w| _ = roof(w, 1).count(0).count(1).size(3).bits(1, 0).bits(3, 7)),
        ("more after the end", |w| _ = w.symbol(SIZE, END).bits(1, 1)),
        ("more after the end", |w| _ = w.symbol(SIZE, END).bits(8, 0)),
    ];
    let mut room = Room::of(&Size { corners: 10_001, walks: 10, nodes: 65_535, around: 30_000, ways: 10, faces: 10 });
    for (i, (what, write)) in broken.iter().enumerate() {
        for seed in 0..20 {
            let mut writer = Writer::new(seed);
            write(&mut writer);
            let bytes = writer.done();
            let refused = read(&writer.table(), &bytes, &mut room).expect_err(what);
            assert_eq!(refused.why, Why::Malformed(what), "{i}");
            assert!(refused.at <= bytes.len(), "{i}: {refused}");
        }
    }

    let mut writer = Writer::new(5);
    all_round(&mut writer, 2);
    let bytes = writer.done();
    assert_eq!(read(&writer.table(), &bytes, &mut room).map(|solids| solids.len()), Ok(1));

    // What is right, cut off anywhere, and in a room that is too small by one of anything.
    let mut r = Random(77);
    let solids = random_solids(&mut r, 60);
    let mut writer = Writer::new(1);
    let mut write = |solid| {
        writer.solid(solid);
        writer.out.len()
    };
    // So many bits there are up to the end of each.
    let ends: Vec<usize> = solids.iter().map(&mut write).collect();
    let (table, bytes, most) = (writer.table(), writer.done(), most(&solids));
    let mut room = Room::of(&most);
    assert_eq!(read(&table, &bytes, &mut room).unwrap(), solids);
    let codes = Codes::read(&table).unwrap();
    for end in 0..bytes.len() {
        assert_eq!(read(&table, &bytes[..end], &mut room), Err(Refused { at: end, why: Why::Truncated }), "{end} bytes of it");
        // And none of them comes out that is not there to its last bit. (Somewhere behind it the reader
        // finds out that there is nothing. Whether it had let one in by then nobody asked here.)
        let mut cut = Solids::new(&codes, &bytes[..end]);
        let let_in = (0..).take_while(|_| matches!(cut.next(&mut room), Ok(Some(_)))).count();
        assert_eq!(let_in, ends.iter().filter(|bits| **bits <= 8 * end).count(), "{end} bytes of it");
    }
    let sizes = [
        Size { corners: most.corners - 1, ..most },
        Size { walks: most.walks - 1, ..most },
        Size { nodes: most.nodes - 1, ..most },
        Size { around: most.around - 1, ..most },
        Size { ways: most.ways - 1, ..most },
        Size { faces: most.faces - 1, ..most },
    ];
    for size in sizes {
        assert_eq!(read(&table, &bytes, &mut Room::of(&size)).unwrap_err().why, Why::TooLarge, "{size:?}");
    }
}

#[test]
fn e2e_codes_are_complete_or_refused() {
    let good = Writer::new(3);
    let refused = |table: [u8; 72]| Codes::read(&table).err();
    let bad = |at, what| Some(Refused { at, why: Why::Malformed(what) });
    let nothing = "codes that mean nothing, or a symbol without one";
    assert_eq!(refused(good.table()), None);
    let mut first = 0;
    for (i, symbols) in TABLES.into_iter().enumerate() {
        let with = |change: &dyn Fn(&mut Vec<u8>)| {
            let mut lengths = good.lengths.clone();
            change(&mut lengths[i]);
            refused(table(&lengths))
        };
        // One that is shorter leaves nothing for the last, and without one there are codes left.
        let shorter = |lengths: &mut Vec<u8>| *lengths.iter_mut().max().unwrap() -= 1;
        let longer = |lengths: &mut Vec<u8>| *lengths.iter_mut().min().unwrap() += 1;
        assert_eq!(with(&shorter), bad(first / 2, "more codes than there are"), "table {i}");
        assert_eq!(with(&longer), bad(first / 2, nothing), "table {i}");
        // All of them are given out to the others, and one symbol has none, or one that is too long.
        // (Until somebody asked what becomes of a file that has to be brought up to date, a symbol
        // that did not occur had none, and a table could be empty. Then a tile in which it does
        // occur could not be written with the codes that all others have.)
        for long in [0, 10, 15] {
            let others = random_lengths(&mut Random(i as u64), symbols - 1);
            for at in [0, symbols / 2, symbols - 1] {
                let put = |lengths: &mut Vec<u8>| *lengths = [&others[..at], &[long], &others[at..]].concat();
                assert_eq!(with(&put), bad(first / 2, nothing), "table {i}, symbol {at} with {long} bits");
            }
        }
        assert_eq!(with(&|lengths| lengths.fill(0)), bad(first / 2, nothing), "table {i}");
        first += symbols;
    }
    let mut last = good.table();
    last[71] |= 0x10;
    assert_eq!(refused(last), bad(71, "a length of no code"));
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |sum, byte| (0..8).fold(sum ^ u32::from(*byte), |s, _| if s & 1 == 1 { s >> 1 ^ 0xedb8_8320 } else { s >> 1 }))
}

fn sealed(mut out: Vec<u8>) -> Vec<u8> {
    let sum = crc32(&out);
    out.extend(sum.to_le_bytes());
    out
}

/// Some tiles, what is in them, and the file.
fn random_file(r: &mut Random, tiles: usize, each: usize) -> (Vec<(Tile, Vec<Told>)>, Vec<u8>) {
    // The first there can be is among them.
    let mut all = vec![Tile { level: 0, face: 0, x: 0, y: 0 }];
    while all.len() < tiles {
        let level = r.below(32) as u8;
        let [x, y] = [0; 2].map(|_: u32| (r.next() as u32).checked_shr(32 - u32::from(level)).unwrap_or(0));
        all.push(Tile { level, face: r.below(6) as u8, x, y });
        all.sort_unstable();
        all.dedup();
    }
    let all: Vec<(Tile, Vec<Told>)> = all.into_iter().map(|tile| (tile, random_solids(r, each))).collect();
    let mut table = [0; 72];
    let mut parts = Vec::new();
    for (_, solids) in &all {
        let mut writer = Writer::new(5);
        solids.iter().for_each(|solid| writer.solid(solid));
        table = writer.table();
        parts.push(writer.done());
    }
    let mut out = [&b"HOUSES\0\x01\x05"[..], &(NOTICE.len() as u16).to_le_bytes(), NOTICE.as_bytes(), &table].concat();
    let sizes: Vec<Size> = all.iter().map(|(_, solids)| most(solids)).collect();
    let most = |count: fn(&Size) -> u16| sizes.iter().map(count).max().unwrap_or(0);
    let size = [most(|s| s.corners), most(|s| s.walks), most(|s| s.nodes), most(|s| s.around), most(|s| s.ways), most(|s| s.faces)];
    size.iter().for_each(|n| out.extend(n.to_le_bytes()));
    out.extend((all.len() as u32).to_le_bytes());
    let mut end = 0;
    for ((tile, _), part) in all.iter().zip(&parts) {
        end += part.len();
        out.extend([tile.level, tile.face]);
        [tile.x, tile.y, end as u32].iter().for_each(|n| out.extend(n.to_le_bytes()));
    }
    out.extend(parts.concat());
    (all, sealed(out))
}

fn read_file(file: &[u8], limit: usize) -> Result<Vec<(Tile, Vec<Told>)>, Refused> {
    let file = File::new(file, limit)?;
    let (mut room, mut all) = (Room::of(&file.size), Vec::new());
    for (tile, mut solids) in file.tiles() {
        let mut here = Vec::new();
        while let Some(next) = solids.next(&mut room)? {
            here.push(told(&next));
        }
        all.push((tile, here));
    }
    Ok(all)
}

#[test]
fn e2e_every_broken_rule_of_a_file_of_buildings_is_named() {
    let mut r = Random(12);
    let (tiles, good) = random_file(&mut r, 5, 4);
    assert_eq!(read_file(&good, 1 << 20).unwrap(), tiles);
    const HEAD: usize = SIZES + 6 * 2 + 4;
    let bad = Why::Malformed;
    let (tile, end) = (|i: usize| HEAD + 14 * i, good.len() - 4);
    let of_a_tile = bad("a tile that is none, out of order, or without anything in it");
    let own = |i: usize, from: usize, n: usize| good[tile(i) + from..][..n].to_vec();
    // By the bytes: where they are, and what is there instead.
    let mut x_too_large = own(1, 2, 4);
    let level = good[tile(1)];
    x_too_large.copy_from_slice(&(1u32 << level).to_le_bytes());
    let changes: Vec<(&str, usize, usize, Vec<u8>, Why)> = vec![
        ("another name", 0, 0, b"h".to_vec(), bad("something else than buildings")),
        ("another name's end", 0, 6, vec![1], bad("something else than buildings")),
        ("another version", 7, 7, vec![2], Why::Unsupported("another version than 1")),
        ("steps of a quarter of a metre", 8, 8, vec![2], bad("steps that are too long, or too short")),
        ("steps of the 64th part of a metre", 8, 8, vec![6], bad("steps that are too long, or too short")),
        ("no text", 9, 9, vec![0, 0], bad("nothing that says where the map comes from")),
        ("a text of 1001 bytes", 9, 9, 1001u16.to_le_bytes().to_vec(), bad("nothing that says where the map comes from")),
        ("a text that is none", 9, 11, vec![0xff], bad("nothing that says where the map comes from")),
        ("a text with a line break", 9, 13, vec![b'\n'], bad("nothing that says where the map comes from")),
        ("a code that is too long", CODES, CODES, vec![good[CODES] | 0x0f], bad("codes that mean nothing, or a symbol without one")),
        ("corners that no tile has bits for", SIZES, SIZES, vec![0xff, 0xff], bad("more in a solid than in its tile")),
        ("ways round it that no tile has bits for", SIZES, SIZES + 2, vec![0xff, 0xff], bad("more in a solid than in its tile")),
        ("nodes that no tile has bits for", SIZES, SIZES + 4, vec![0xff, 0xff], bad("more in a solid than in its tile")),
        ("corners of faces that no tile has bits for", SIZES, SIZES + 6, vec![0xff, 0xff], bad("more in a solid than in its tile")),
        ("ways round faces that no tile has bits for", SIZES, SIZES + 8, vec![0xff, 0xff], bad("more in a solid than in its tile")),
        ("faces that no tile has bits for", SIZES, SIZES + 10, vec![0xff, 0xff], bad("more in a solid than in its tile")),
        ("a level that no tile has", tile(4), tile(4), vec![32], of_a_tile),
        ("a face that the cube has not", tile(1), tile(1) + 1, vec![6], of_a_tile),
        ("a place that the face has not", tile(1), tile(1) + 2, x_too_large.clone(), of_a_tile),
        ("a place that the face has not", tile(1), tile(1) + 6, x_too_large, of_a_tile),
        ("a tile twice", tile(2), tile(2), own(1, 0, 10), of_a_tile),
        ("a tile that belongs before", tile(3), tile(3), own(1, 0, 10), of_a_tile),
        ("a tile that ends where it begins", tile(3), tile(3) + 10, own(2, 10, 4), of_a_tile),
        ("a tile that ends before it begins", tile(3), tile(3) + 10, own(0, 10, 4), of_a_tile),
        ("a first tile without anything", tile(0), tile(0) + 10, vec![0; 4], of_a_tile),
        ("another byte after the end", good.len(), good.len(), vec![0], bad("more after the end")),
    ];
    for (name, at, from, bytes, why) in changes {
        let mut file = good.clone();
        file.splice(from..(from + bytes.len()).min(good.len()), bytes);
        assert!(file != good, "{name}: no change");
        // With a sum that fits, but where something is behind it.
        if at < good.len() {
            file.truncate(end);
            file = sealed(file);
        }
        assert_eq!(File::new(&file, 1 << 24).err(), Some(Refused { at, why }), "{name}");
    }
    // How long a step is and what the text says comes out, the longest that there may be as well.
    for (fine, metre) in [(3, 8.0), (4, 16.0), (5, 32.0)] {
        let mut file = good[..end].to_vec();
        file[8] = fine;
        let file = sealed(file);
        let file = File::new(&file, 1 << 20).unwrap();
        assert_eq!([0, 13, 14, 31].map(|level| file.steps(level)), [metre / 16_384.0, metre / 2.0, metre, metre * 131_072.0]);
        assert_eq!(file.notice, NOTICE);
    }
    assert_eq!(buildings::NOTICE, 1000);
    // (One that is longer is refused for that, and not for what is in it.)
    let much = "\u{e4}".repeat(500);
    for (text, is_one) in [("x", true), (&much, true), (&(much.clone() + "x"), false), (&much.repeat(2), false)] {
        let file = [&good[..9], &(text.len() as u16).to_le_bytes(), text.as_bytes(), &good[CODES..end]].concat();
        let expected = if is_one { Ok(text) } else { Err(Refused { at: 9, why: bad("nothing that says where the map comes from") }) };
        assert_eq!(File::new(&sealed(file), 1 << 20).map(|file| file.notice.to_string()), expected.map(str::to_string));
    }
    // Nor will one do that nobody sees, or in which something is that nobody sees.
    for text in [" ", "\u{2060}", "\u{2800}", "© \u{202e}ydobemos", "two\u{2028}lines"] {
        let file = [&good[..9], &(text.len() as u16).to_le_bytes(), text.as_bytes(), &good[CODES..end]].concat();
        let why = bad("nothing that says where the map comes from");
        assert_eq!(File::new(&sealed(file), 1 << 20).err(), Some(Refused { at: 9, why }), "{text:?}");
    }
    // As many as the longest tile has bits are let in, and not one more.
    let ends: Vec<u32> = (0..5).map(|i| u32::from_le_bytes(own(i, 10, 4).try_into().unwrap())).collect();
    let longest = ends.iter().zip([&[0][..], &ends].concat()).map(|(end, begin)| end - begin).max().unwrap();
    for (more, is_one) in [(0, true), (1, false)] {
        let mut file = good[..end].to_vec();
        file[SIZES + 6..SIZES + 8].copy_from_slice(&(8 * longest as u16 + more).to_le_bytes());
        assert_eq!(File::new(&sealed(file), 1 << 24).is_ok(), is_one, "{more} more than {longest} bytes");
    }
    // Whatever is cut off, it is missed, and so is what is not there but said to be.
    for end in 0..good.len() {
        assert_eq!(File::new(&good[..end], 1 << 20).err(), Some(Refused { at: end, why: Why::Truncated }), "{end} bytes of it");
    }
    for (name, at) in [("tiles", SIZES + 12), ("bytes in the last one", tile(4) + 10)] {
        let mut file = good.clone();
        file[at..at + 4].fill(0xff);
        assert_eq!(File::new(&file, 1 << 20).err(), Some(Refused { at: good.len(), why: Why::Truncated }), "{name}");
    }
    // A wrong bit is noticed.
    let mut file = good.clone();
    for bit in 8 * HEAD..8 * good.len() {
        file[bit / 8] ^= 1 << (bit % 8);
        assert!(File::new(&file, 1 << 20).is_err(), "bit {bit}");
        file[bit / 8] ^= 1 << (bit % 8);
    }
}

/// If somebody makes the sum fit again, what is let in are still solids, and there is an end.
#[test]
fn e2e_whatever_is_in_a_tile_there_is_no_harm() {
    let mut r = Random(9);
    let (mut other, mut solids_let_in) = (0, 0);
    let mut look = |table: &[u8; 72], bytes: &[u8], room: &mut Room| {
        let codes = Codes::read(table).unwrap();
        let mut solids = Solids::new(&codes, bytes);
        let refused = loop {
            match solids.next(room) {
                Ok(Some(next)) => check(&next),
                Ok(None) => break None,
                Err(refused) => break Some(refused),
            }
            solids_let_in += 1;
        };
        assert!(refused.is_none_or(|refused| refused.at <= bytes.len()));
        // Whoever goes on all the same gets nothing, and hears the same again.
        (0..3).for_each(|_| assert_eq!(solids.next(room).map(|next| next.is_some()), refused.map_or(Ok(false), Err)));
        other += usize::from(refused.is_none());
    };
    for n in 0..12 {
        let solids = random_solids(&mut r, 12);
        let mut writer = Writer::new(n);
        solids.iter().for_each(|solid| writer.solid(solid));
        let (table, good, mut room) = (writer.table(), writer.done(), Room::of(&most(&solids)));
        let mut bytes = good.clone();
        for bit in 0..8 * good.len() {
            bytes[bit / 8] ^= 1 << (bit % 8);
            look(&table, &bytes, &mut room);
            bytes[bit / 8] ^= 1 << (bit % 8);
        }
    }
    // Everything at random.
    let mut room = Room::of(&Size { corners: 300, walks: 20, nodes: 100, around: 500, ways: 100, faces: 100 });
    let tables: Vec<[u8; 72]> = (0..50).map(|seed| Writer::new(seed).table()).collect();
    for n in 0..30_000 {
        let bytes: Vec<u8> = (0..r.below(200)).map(|_| r.next() as u8).collect();
        look(&tables[n % 50], &bytes, &mut room);
    }
    println!("{other} tiles, {solids_let_in} solids");
    // (`gate.md` says how many it were. Half as many would be another test.)
    assert!(other > 19_000 && solids_let_in > 300_000, "{other} tiles and {solids_let_in} solids are let in");
}

/// The memory that solids take is reserved once, to the byte, by whoever wants to read them.
#[test]
fn e2e_memory_for_buildings_is_bounded_by_the_caller() {
    let measure = |what: &mut dyn FnMut()| {
        let (all, held) = (AllocScope::begin(), HeldScope::begin());
        what();
        (all.allocs(), held.peak() as usize)
    };
    let (tiles, good) = random_file(&mut Random(40), 8, 30);
    let size = File::new(&good, usize::MAX).unwrap().size;
    let bytes = size.bytes();
    assert!(bytes > 1000 && size.nodes > 0 && size.walks > 1, "{size:?}");
    let mut refused = None;
    assert_eq!(measure(&mut || refused = File::new(&good, bytes - 1).err()), (0, 0));
    assert_eq!(refused, Some(Refused { at: SIZES, why: Why::TooLarge }));
    let mut file = None;
    assert_eq!(measure(&mut || file = File::new(&good, bytes).ok()), (0, 0), "nothing until somebody asks");
    let (file, mut room) = (file.unwrap(), None);
    // What a mesh of them needs beside its corners and triangles counts as well.
    let all_of = |size: &Size| (Room::of(size), vec![Link::default(); size.links()]);
    assert_eq!(measure(&mut || room = Some(all_of(&file.size))), (9, bytes), "nine lists");
    let ((mut room, _), mut count) = (room.unwrap(), 0);
    let all = &mut || {
        for (_, mut solids) in file.tiles() {
            while solids.next(&mut room).unwrap().is_some() {
                count += 1;
            }
        }
    };
    assert_eq!(measure(all), (0, 0), "nothing while they are read");
    assert_eq!(count, tiles.iter().map(|(_, solids)| solids.len()).sum::<usize>());

    // Whatever numbers a head has, with a sum that fits: nobody is asked for more than he allows.
    // (Links for a mesh once did not count: 113 bytes could ask for eleven times the limit.)
    let mut r = Random(41);
    let (mut let_in, mut most) = (0, 0);
    for _ in 0..20_000 {
        let mut hostile = good[..good.len() - 4].to_vec();
        for at in 0..6 {
            let number = (r.next() as u16) >> r.below(17).min(15);
            hostile[SIZES + 2 * at..][..2].copy_from_slice(&number.to_le_bytes());
        }
        let (hostile, limit) = (sealed(hostile), 1usize << (8 + r.below(16)));
        if let Ok(file) = File::new(&hostile, limit) {
            let mut taken = None;
            let (_, held) = measure(&mut || taken = Some(all_of(&file.size)));
            assert!(held <= limit, "{held} bytes of {limit} for {:?}", file.size);
            (let_in, most) = (let_in + 1, most.max(held));
        }
    }
    assert!((1000..19_000).contains(&let_in) && most > 100_000, "{let_in} heads are let in, {most} bytes for one");
}
