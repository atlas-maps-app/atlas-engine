//! Writes buildings in tiles. What is in the file: `crates/atlas_gate/src/buildings.rs`.
//!
//! What may be chosen is chosen like this. In a tile the large buildings come first, by powers of
//! two, so that the beginning of its mesh is the large part of the picture. Within each of these
//! classes they follow a curve that goes through every place without jumping (D. Hilbert, "Ueber die
//! stetige Abbildung einer Linie auf ein Flächenstück", 1891): so the next one is near. A way begins
//! with a wall that is there already, the longest of them, or else with its longest wall. The
//! direction of a step is the one that it is least beside.

use super::{Building, Id, Roof, Solid};
use atlas_gate::buildings::{File, NOTICE, Next, Room, Size};
use atlas_geo::cube::Tile;
use std::collections::BTreeMap;

/// How many symbols each table has.
const SYMBOLS: [usize; 10] = [21, 18, 10, 10, 16, 16, 16, 17, 11, 8];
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
/// Two symbols of SIZE: a tile ends, and there is something special about a solid.
const END: usize = 19;
const SPECIAL: usize = 20;
/// On level 14 a metre has two to the power of this many steps. (These are the steps of
/// `atlas_buildings::steps`, in which everything is here.)
const FINE: u8 = 5;
/// No code is longer.
const LONGEST: usize = 9;
/// So many walls can be named.
const WALLS: usize = 256;

type Steps = [i64; 2];

/// What a file consists of.
enum Item {
    /// One of the symbols of a table.
    Symbol(usize, usize),
    /// So many bits, and what is in them.
    Bits(u32, u32),
}

/// A file, and which building is where in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub file: Vec<u8>,
    /// The buildings of each tile, in the order in which they stand there. (In the file itself
    /// nothing says who they are.)
    pub ids: BTreeMap<Tile, Vec<Id>>,
}

/// The file with the buildings of some tiles. `notice`: where the map comes from, what licence it
/// has and where that can be read, and of which day it is. An error if there is no such text, or if
/// there would be more of anything than its places can say.
pub fn write(tiles: &BTreeMap<Tile, Vec<Building>>, notice: &str) -> Result<Written, String> {
    if notice.trim().is_empty() || notice.len() > NOTICE || notice.contains(char::is_control) {
        return Err(format!("no text of 1 to {NOTICE} bytes that says where the map comes from, its licence and its day"));
    }
    let tiles: Vec<(Tile, Vec<&Building>)> = tiles.iter().map(|(tile, here)| (*tile, in_order(here))).collect();
    let mut counts = SYMBOLS.map(|n| vec![0u64; n]);
    for (_, here) in &tiles {
        put(here, &mut |item| {
            if let Item::Symbol(table, symbol) = item {
                counts[table][symbol] += 1;
            }
        });
    }
    let lengths = counts.map(|counts| lengths(&counts));
    let codes: Vec<Vec<u32>> = lengths.iter().map(|lengths| codes(lengths)).collect();
    let (mut out, mut solids) = (b"HOUSES\0\x01".to_vec(), Vec::new());
    out.push(FINE);
    out.extend((notice.len() as u16).to_le_bytes());
    out.extend(notice.as_bytes());
    let halves: Vec<u8> = lengths.iter().flatten().copied().collect();
    out.extend(halves.chunks(2).map(|two| two[0] | two.get(1).copied().unwrap_or(0) << 4));
    for n in most(tiles.iter().flat_map(|(_, here)| here).flat_map(|building| &building.solids)) {
        out.extend(u16::try_from(n).map_err(|_| "more in one solid than a file can say")?.to_le_bytes());
    }
    number(&mut out, tiles.len())?;
    for (tile, here) in &tiles {
        // Bits that do not make a whole byte yet, the first one highest.
        let (mut waiting, mut have) = (0u64, 0);
        put(here, &mut |item| {
            let (n, bits) = match item {
                Item::Symbol(table, symbol) => (u32::from(lengths[table][symbol]), codes[table][symbol]),
                Item::Bits(n, bits) => (n, bits),
            };
            waiting = waiting << n | u64::from(bits);
            have += n;
            while have >= 8 {
                have -= 8;
                solids.push((waiting >> have) as u8);
            }
        });
        if have > 0 {
            solids.push((waiting << (8 - have)) as u8);
        }
        out.extend([tile.level, tile.face]);
        for n in [tile.x as usize, tile.y as usize, solids.len()] {
            number(&mut out, n)?;
        }
    }
    out.extend(solids);
    let ids = tiles.iter().map(|(tile, here)| (*tile, here.iter().map(|building| building.id).collect())).collect();
    Ok(Written { file: crate::file::sealed(out), ids })
}

/// Whether each of these buildings is in a file once, where it is said to be, and nothing else.
/// (In which order they should stand is not asked: whoever loses one while he brings them in order
/// would lose it here as well.)
pub fn check(written: &Written, tiles: &BTreeMap<Tile, Vec<Building>>) -> Result<(), String> {
    let file = File::new(&written.file, usize::MAX).map_err(|why| why.to_string())?;
    let Size { corners, walks, nodes, around, ways, faces } = file.size;
    let largest = most(tiles.values().flatten().flat_map(|building| &building.solids));
    if [corners, walks, nodes, around, ways, faces].map(usize::from) != largest {
        return Err(format!("{:?} is not the most that a solid has: {largest:?}", file.size));
    }
    if !file.tiles().map(|(tile, _)| tile).eq(tiles.keys().copied()) {
        return Err("other tiles than there should be".into());
    }
    let mut room = Room::of(&file.size);
    for (tile, mut solids) in file.tiles() {
        let refused = |why| format!("{tile:?}: {why}");
        let mut left: BTreeMap<Id, &Building> = tiles[&tile].iter().map(|building| (building.id, building)).collect();
        if left.len() != tiles[&tile].len() {
            return Err(format!("{tile:?}: two have the same id"));
        }
        for id in written.ids.get(&tile).into_iter().flatten() {
            let building = left.remove(id).ok_or_else(|| format!("{tile:?}: {id:?} should not be there, or is there twice"))?;
            for (i, solid) in building.solids.iter().enumerate() {
                let next = solids.next(&mut room).map_err(refused)?;
                let is_same = |next: &Next| next.joined == (i > 0) && Solid::from(next).settled() == solid.settled();
                if !next.as_ref().is_some_and(is_same) {
                    return Err(format!("{tile:?}: {next:?} instead of {solid:?} of {id:?}"));
                }
            }
        }
        if solids.next(&mut room).map_err(refused)?.is_some() {
            return Err(format!("{tile:?} has more than there should be"));
        }
        if let Some(id) = left.keys().next() {
            return Err(format!("{tile:?}: {id:?} is missing"));
        }
    }
    Ok(())
}

impl From<&Next<'_>> for Solid {
    fn from(next: &Next) -> Self {
        let atlas_buildings::Solid { corners, ends: walks, bottom, top, roof } = next.solid;
        let atlas_buildings::Roof { rises, nodes, normals, ways, ends, faces } = roof;
        let roof = Roof {
            rises: rises.to_vec(),
            nodes: nodes.to_vec(),
            normals: normals.to_vec(),
            ways: ways.to_vec(),
            ends: ends.to_vec(),
            faces: faces.to_vec(),
        };
        Self { corners: corners.to_vec(), ends: walks.to_vec(), bottom, top, guessed: next.guessed, roof }
    }
}

impl Solid {
    /// The same, but every way round it begins with the corner that is chosen for it.
    fn begun(&self, mut choose: impl FnMut(usize, &[[i16; 2]]) -> usize) -> Self {
        let (mut solid, mut numbers, mut from) = (self.clone(), Vec::new(), 0);
        for (i, end) in self.ends.iter().map(|end| usize::from(*end)).enumerate() {
            let (n, first) = (end - from, choose(i, &self.corners[from..end]));
            solid.corners[from..end].rotate_left(first);
            if !solid.roof.rises.is_empty() {
                solid.roof.rises[from..end].rotate_left(first);
            }
            numbers.extend((0..n).map(|k| (from + (k + n - first) % n) as u16));
            from = end;
        }
        // (Behind the corners are the nodes. They stay where they are.)
        solid.roof.ways.iter_mut().for_each(|i| *i = numbers.get(usize::from(*i)).copied().unwrap_or(*i));
        solid
    }

    /// The same, however it was begun. (A way may come to a corner twice, but each time it goes on
    /// to another one.)
    fn settled(&self) -> Self {
        self.begun(|_, walk| (0..walk.len()).min_by_key(|i| [walk[*i], walk[(i + 1) % walk.len()]]).unwrap_or(0))
    }
}

fn number(out: &mut Vec<u8>, n: usize) -> Result<(), String> {
    out.extend(u32::try_from(n).map_err(|_| "more than one file can hold")?.to_le_bytes());
    Ok(())
}

/// The most that any of them has: corners, ways round it, nodes, corners of faces, ways round these,
/// and faces.
fn most<'a>(solids: impl Iterator<Item = &'a Solid>) -> [usize; 6] {
    solids.fold([0; 6], |most, solid| {
        let Roof { nodes, ways, ends, faces, .. } = &solid.roof;
        let own = [solid.corners.len(), solid.ends.len(), nodes.len(), ways.len(), ends.len(), faces.len()];
        [0, 1, 2, 3, 4, 5].map(|i| most[i].max(own[i]))
    })
}

/// How long the codes of a table are, so that all symbols together take as few bits as they can if
/// none is longer than [`LONGEST`] (L. L. Larmore and D. S. Hirschberg, "A fast algorithm for
/// optimal length-limited Huffman codes", 1990). What does not occur has one as well.
fn lengths(counts: &[u64]) -> Vec<u8> {
    let mut all: Vec<(u64, Vec<usize>)> = counts.iter().enumerate().map(|(i, n)| (*n, vec![i])).collect();
    all.sort();
    let mut list: Vec<(u64, Vec<usize>)> = vec![];
    for _ in 0..LONGEST {
        let pairs = list.chunks_exact(2).map(|two| (two[0].0 + two[1].0, [&two[0].1[..], &two[1].1].concat()));
        list = all.iter().cloned().chain(pairs).collect();
        list.sort_by_key(|(n, _)| *n);
    }
    let mut lengths = vec![0; counts.len()];
    list[..2 * all.len() - 2].iter().flat_map(|(_, symbols)| symbols).for_each(|symbol| lengths[*symbol] += 1);
    lengths
}

/// The codes that follow from how long they are.
fn codes(lengths: &[u8]) -> Vec<u32> {
    let mut codes = vec![0; lengths.len()];
    let mut order: Vec<usize> = (0..lengths.len()).collect();
    order.sort_by_key(|symbol| (lengths[*symbol], *symbol));
    for two in order.windows(2) {
        let [before, symbol] = [two[0], two[1]];
        codes[symbol] = (codes[before] + 1) << (lengths[symbol] - lengths[before]);
    }
    codes
}

/// The large ones first, and each near the one before.
fn in_order(buildings: &[Building]) -> Vec<&Building> {
    let mut all: Vec<&Building> = buildings.iter().collect();
    all.sort_by_cached_key(|building| {
        let corners = || building.solids.iter().flat_map(|solid| &solid.corners);
        let n = corners().count().max(1) as i64;
        let middle = [0, 1].map(|i| corners().map(|p| i64::from(p[i])).sum::<i64>().div_euclid(n));
        (std::cmp::Reverse(size(building)), along(middle.map(|at| (at + (1 << 15)) as u32)))
    });
    all
}

/// How large a building is: the power of two below its height, or below the side of a square of its
/// area, whichever is more. In steps.
fn size(building: &Building) -> u32 {
    let twice = |solid: &Solid| -> i64 {
        let mut from = 0;
        let ring = |end: &u16| {
            let walk = &solid.corners[std::mem::replace(&mut from, usize::from(*end))..usize::from(*end)];
            let next = walk.iter().cycle().skip(1);
            let turn = |(a, b): (&[i16; 2], &[i16; 2])| i64::from(a[0]) * i64::from(b[1]) - i64::from(a[1]) * i64::from(b[0]);
            walk.iter().zip(next).map(turn).sum::<i64>()
        };
        solid.ends.iter().map(ring).sum()
    };
    let area = building.solids.iter().map(twice).sum::<i64>().max(0) / 2;
    let high = building.solids.iter().map(|solid| i64::from(solid.highest())).max().unwrap_or(0);
    area.isqrt().max(high).max(1).ilog2()
}

/// How far along Hilbert's curve through a square of 65,536 by 65,536 places one of them is.
fn along([mut x, mut y]: [u32; 2]) -> u64 {
    let mut far = 0;
    for bit in (0..16).rev() {
        let [right, up] = [x, y].map(|at| at >> bit & 1);
        far = far << 2 | u64::from((3 * right) ^ up);
        // In each quarter the curve is the same, but turned.
        if up == 0 {
            if right == 1 {
                [x, y] = [x, y].map(|at| 0xffff - at);
            }
            (x, y) = (y, x);
        }
    }
    far
}

/// Whoever writes a tile, and what is known of it already.
struct Pen<'a> {
    put: &'a mut dyn FnMut(Item),
    /// The first corner of the way before.
    at: Steps,
    /// The longest wall of the way round the solid before.
    longest: Steps,
    walls: Vec<[Steps; 2]>,
    /// Where a solid began and ended, and whether that was a guess.
    heights: Vec<([i16; 2], bool)>,
}

/// Everything that a tile consists of.
fn put(buildings: &[&Building], put: &mut dyn FnMut(Item)) {
    let mut pen = Pen { put, at: [0; 2], longest: [1, 0], walls: vec![], heights: vec![([0, 179], true)] };
    for building in buildings {
        for (i, solid) in building.solids.iter().enumerate() {
            pen.solid(solid, i > 0);
        }
    }
    pen.symbol(SIZE, END);
}

fn less(a: Steps, b: Steps) -> Steps {
    [a[0] - b[0], a[1] - b[1]]
}

fn length([x, y]: Steps) -> i64 {
    x * x + y * y
}

/// To the left, by a quarter of a circle.
fn left([x, y]: Steps) -> Steps {
    [-y, x]
}

/// The longest of some walls of a ring, the first of several.
fn longest(ring: &[Steps], walls: impl Iterator<Item = usize>) -> Option<usize> {
    walls.min_by_key(|i| -length(less(ring[(i + 1) % ring.len()], ring[*i])))
}

/// How many bits a number has.
fn bits(n: i64) -> u32 {
    i64::BITS - n.leading_zeros()
}

/// `a / b`, rounded to the nearest, or up if it is just between two.
fn part(a: i64, b: i64) -> i64 {
    let (a, b) = (a * b.signum(), b.abs());
    (2 * a + b).div_euclid(2 * b)
}

/// How far a step goes along a direction, and how far beside it.
fn along_and_beside(way: Steps, step: Steps) -> [i64; 2] {
    let axis = usize::from(way[1].abs() > way[0].abs());
    let far = step[axis] * way[axis].signum();
    [far, step[1 - axis] - part(far * way[1 - axis], way[axis].abs())]
}

/// Where the last corner is guessed when all others are known.
fn guess(ring: &[Steps]) -> Steps {
    let n = ring.len();
    let [a, b, c, d] = [ring[0], ring[1], ring[n - 3], ring[n - 2]];
    if n == 4 {
        return [0, 1].map(|i| d[i] + a[i] - b[i]);
    }
    let turn = |a: Steps, b: Steps| a[0] * b[1] - a[1] * b[0];
    let (from, to) = (left(less(d, c)), left(less(b, a)));
    if turn(from, to) == 0 { d } else { [0, 1].map(|i| d[i] + part(turn(less(a, d), to) * from[i], turn(from, to))) }
}

impl Pen<'_> {
    fn symbol(&mut self, table: usize, symbol: usize) {
        (self.put)(Item::Symbol(table, symbol));
    }

    fn bits(&mut self, n: u32, bits: i64) {
        (self.put)(Item::Bits(n, (bits & ((1 << n) - 1)) as u32));
    }

    /// All of its bits but the highest, which whoever knows how many it has knows too.
    fn number(&mut self, n: i64) {
        self.bits(bits(n).saturating_sub(1), n);
    }

    fn solid(&mut self, solid: &Solid, joined: bool) {
        let mut known = None;
        let solid = solid.begun(|i, walk| {
            let ring: Vec<Steps> = walk.iter().map(|p| p.map(i64::from)).collect();
            let there = if i == 0 { self.known(&ring) } else { None };
            known = known.or(there);
            there.map(|(first, _)| first).or_else(|| longest(&ring, 0..ring.len())).unwrap_or(0)
        });
        let is = [joined, solid.ends.len() > 1, solid.roof != Roof::default()];
        if is.contains(&true) {
            self.symbol(SIZE, SPECIAL);
            is.iter().for_each(|is| self.bits(1, i64::from(*is)));
        }
        let mut from = 0;
        for (i, end) in solid.ends.iter().map(|end| usize::from(*end)).enumerate() {
            let ring: Vec<Steps> = solid.corners[from..end].iter().map(|p| p.map(i64::from)).collect();
            self.way(&ring, known.filter(|_| i == 0).map(|(_, back)| back), i == 0);
            if i > 0 {
                self.bits(1, i64::from(i + 1 < solid.ends.len()));
            }
            from = end;
        }
        self.height([solid.bottom, solid.top], solid.guessed);
        if is[2] {
            self.roof(&solid);
        }
    }

    /// The longest wall of a ring that is there already, and how many come after it.
    fn known(&self, ring: &[Steps]) -> Option<(usize, usize)> {
        let last = &self.walls[self.walls.len().saturating_sub(WALLS)..];
        let back = |i: usize| last.iter().rev().position(|wall| *wall == [ring[(i + 1) % ring.len()], ring[i]]);
        let first = longest(ring, (0..ring.len()).filter(|i| back(*i).is_some()))?;
        Some((first, back(first)?))
    }

    fn size(&mut self, n: usize) {
        match n {
            ..=8 => self.symbol(SIZE, n - 3),
            _ => {
                let more = (n - 7).ilog2();
                self.symbol(SIZE, 5 + more as usize);
                self.bits(more, n as i64 - 7);
            }
        }
    }

    /// How far a place is from another one.
    fn place(&mut self, to: Steps) {
        let n = to.map(|at| bits(if at < 0 { !at } else { at }));
        let n = n[0].max(n[1]);
        self.symbol(PLACE, n as usize);
        to.iter().for_each(|at| self.bits(n + 1, *at));
    }

    /// A way that begins with its first corner, or with its first wall if that is `known`.
    fn way(&mut self, ring: &[Steps], known: Option<usize>, is_first: bool) {
        let n = ring.len();
        self.size(n);
        let mut longest = [0; 2];
        if let Some(back) = known {
            self.symbol(PLACE, 17);
            self.bits(8, back as i64);
            longest = less(ring[1], ring[0]);
        } else {
            self.place(less(ring[0], self.at));
        }
        let mut quarters = 0;
        for k in if known.is_some() { 2 } else { 1 }..n {
            let step = less(ring[k], ring[k - 1]);
            if k < n - 1 || n == 3 || !self.closed(ring) {
                let way = if longest == [0; 2] { self.longest } else { longest };
                self.step(if k == 1 { TURN_1 } else { TURN }, way, step, &mut quarters);
            }
            if length(step) > length(longest) {
                (longest, quarters) = (step, 0);
            }
        }
        if is_first {
            self.longest = longest;
        }
        self.at = ring[0];
        self.walls.extend((0..n).map(|i| [ring[i], ring[(i + 1) % n]]));
    }

    /// Whether the last corner is where it is guessed.
    fn closed(&mut self, ring: &[Steps]) -> bool {
        let [x, y] = less(ring[ring.len() - 1], guess(ring));
        let is_near = x.abs().max(y.abs()) <= 1;
        let off = if is_near { 3 * (x + 1) + y + 2 } else { 0 };
        self.symbol(if ring.len() == 4 { CLOSE_4 } else { CLOSE }, off as usize);
        is_near
    }

    fn step(&mut self, table: usize, way: Steps, step: Steps, quarters: &mut usize) {
        // Forwards along one of four directions, the one that it is least beside.
        let turned = |quarters: usize| (0..quarters).fold(way, |way, _| left(way));
        let ways = (0..4).map(|quarters| (quarters, along_and_beside(turned(quarters), step)));
        let nearest = ways.filter(|(_, [far, _])| *far >= 0).min_by_key(|(_, [far, beside])| (beside.abs(), -far));
        let (to, [far, beside]) = nearest.expect("of two opposite directions one is forwards");
        let more = (to + 4 - *quarters) % 4;
        *quarters = to;
        let small = match beside {
            0 => 0,
            1 => 1,
            -1 => 2,
            _ => 3,
        };
        self.symbol(table, 4 * more + small);
        if small == 3 {
            self.symbol(BESIDE, bits(beside.abs()) as usize - 2);
            self.number(beside.abs());
            self.bits(1, i64::from(beside < 0));
        }
        self.symbol(LONG, bits(far) as usize);
        self.number(far);
    }

    fn height(&mut self, height: [i16; 2], guessed: bool) {
        match self.heights.iter().position(|other| *other == (height, guessed)) {
            Some(i) => {
                self.symbol(HEIGHT, i);
                self.heights.remove(i);
            }
            None => {
                if height[0] == 0 && (1..=1 << 12).contains(&height[1]) {
                    self.symbol(HEIGHT, 9);
                    self.bits(12, i64::from(height[1]) - 1);
                } else {
                    self.symbol(HEIGHT, 10);
                    height.iter().for_each(|at| self.bits(15, i64::from(*at)));
                }
                self.bits(1, i64::from(guessed));
            }
        }
        self.heights.insert(0, (height, guessed));
        self.heights.truncate(9);
    }

    fn high(&mut self, high: i16, before: &mut Vec<i16>) {
        match before.iter().position(|other| *other == high) {
            Some(i) => {
                self.symbol(HIGH, i);
                before.remove(i);
            }
            None => {
                self.symbol(HIGH, 7);
                self.bits(15, i64::from(high));
            }
        }
        before.insert(0, high);
        before.truncate(7);
    }

    fn count(&mut self, n: usize) {
        self.bits(5, i64::from(bits(n as i64)));
        self.number(n as i64);
    }

    fn roof(&mut self, solid: &Solid) {
        let Roof { rises, nodes, normals, ways, ends, faces } = &solid.roof;
        // Which ways are the first ones of a face.
        let mut begins = vec![false; ends.len()];
        let firsts = std::iter::once(0).chain(faces.iter().map(|face| usize::from(*face)));
        firsts.filter(|way| *way < ends.len()).for_each(|way| begins[way] = true);
        let has_holes = begins.contains(&false);
        for is in [!rises.is_empty(), !normals.is_empty(), has_holes] {
            self.bits(1, i64::from(is));
        }
        let mut before = vec![0];
        rises.iter().for_each(|rise| self.high(*rise, &mut before));
        self.count(nodes.len());
        let mut at = solid.corners[0].map(i64::from);
        for (i, [x, y, high]) in nodes.iter().enumerate() {
            let place = [x, y].map(|at| i64::from(*at));
            self.place(less(place, at));
            at = place;
            self.high(*high, &mut before);
            normals.get(i).into_iter().flatten().for_each(|looks| self.bits(8, i64::from(*looks)));
        }
        self.count(ends.len());
        let largest = solid.corners.len() + nodes.len() - 1;
        let (mut from, mut next) = (0, 0);
        for (end, begins) in ends.iter().map(|end| usize::from(*end)).zip(begins) {
            self.size(end - from);
            if has_holes {
                self.bits(1, i64::from(!begins));
            }
            for i in ways[from..end].iter().map(|i| usize::from(*i)) {
                self.bits(1, i64::from(i == next));
                if i != next {
                    self.bits(bits(largest as i64), i as i64);
                }
                next = i + 1;
            }
            from = end;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_as_short_as_any_that_are_not_too_long() {
        // Against all ways to give lengths to a few symbols that leave no code out.
        fn best(counts: &[u64], left: u64) -> Option<u64> {
            let Some((n, rest)) = counts.split_first() else { return (left == 0).then_some(0) };
            let with = |long: usize| {
                let part = 1 << (LONGEST - long);
                let bits = (part <= left).then(|| best(rest, left - part)).flatten()?;
                Some(bits + n * long as u64)
            };
            (1..=LONGEST).filter_map(with).min()
        }
        let mut seed = 5u64;
        let mut next = |n: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) % n
        };
        for i in 0..200 {
            // (Some are so different that the shortest codes would be too long, and some do not
            // occur at all.)
            let counts: Vec<u64> = (0..2 + i % 5).map(|k| next(if i % 2 == 0 { 20 } else { 7u64.pow(k as u32) + 2 })).collect();
            let lengths = lengths(&counts);
            let bits: u64 = counts.iter().zip(&lengths).map(|(n, long)| n * u64::from(*long)).sum();
            assert_eq!(Some(bits), best(&counts, 1 << LONGEST), "{counts:?}: {lengths:?}");
        }
        // Fibonacci's numbers need the longest codes.
        let mut counts = vec![1, 1];
        (0..20).for_each(|i| counts.push(counts[i] + counts[i + 1]));
        let long = lengths(&counts);
        assert_eq!(long.iter().max(), Some(&(LONGEST as u8)));
        assert_eq!(long.iter().map(|long| 1 << (LONGEST - usize::from(*long))).sum::<usize>(), 1 << LONGEST);
        // Whatever does not occur has one as well, and none is left. (Until files had to last longer
        // than one map it had none, and this asked for that.)
        for (counts, first) in [(&[0, 0, 7, 0][..], Some(2)), (&[7, 0], Some(0)), (&[0; 4], None), (&[0; 23], None)] {
            let lengths = lengths(counts);
            assert!(first.is_none_or(|first| lengths[first] == 1), "{counts:?}: {lengths:?}");
            assert_eq!(lengths.iter().map(|long| 1 << (LONGEST - usize::from(*long))).sum::<usize>(), 1 << LONGEST, "{counts:?}");
        }
        assert_eq!(codes(&[2, 1, 3, 3]), [0b10, 0, 0b110, 0b111]);
    }

    #[test]
    fn a_curve_goes_through_every_place_without_jumping() {
        // The lower left 64 by 64 places of the square, in their order.
        let mut all: Vec<(u64, [i64; 2])> = (0..64 * 64).map(|i| [i % 64, i / 64]).map(|p| (along(p), p.map(i64::from))).collect();
        all.sort_unstable();
        for (i, two) in all.windows(2).enumerate() {
            assert_eq!(two[0].0 + 1, two[1].0, "{i}: none is left out");
            assert_eq!(length(less(two[1].1, two[0].1)), 1, "{i}: {two:?}");
        }
    }
}
