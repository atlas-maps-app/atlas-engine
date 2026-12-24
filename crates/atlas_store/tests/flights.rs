//! Flights over the Earth that ships and over small worlds, with a store between them and the file. All
//! that the store says and does is held against a reckoning that knows the whole file, and goes through
//! all of it every time.
#![forbid(unsafe_code)]

use atlas_assembler::write_world;
use atlas_gate::{Below, Block, Content, Extent, Layer, Place, Refused, Room, Why, world};
use atlas_geo::cube::{FACES, Tile};
use atlas_geo::mosaic::{self, Corner, Cover, MAX_LEVELS};
use atlas_geo::strokes;
use atlas_math::DVec3;
use atlas_measure::{AllocScope, CountingAlloc, HeldScope};
use atlas_store::{Counts, Finer, Found, Limits, Order, Store};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::sync::{LazyLock, Mutex, mpsc};
use std::time::{Duration, Instant};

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
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    /// Once in so many times. (0: never.)
    fn one_in(&mut self, n: usize) -> bool {
        n > 0 && self.below(n) == 0
    }
    /// From 0 to 1.
    fn part(&mut self) -> f64 {
        self.next() as f64 / u64::MAX as f64
    }
}

// ----------------------------------------------------------------------------------- the file --

/// A block, as it is found by somebody who reads all of them.
struct One {
    layer: usize,
    place: Place,
    /// The one that says where it is.
    above: Option<usize>,
    /// The tiles of its pieces.
    tiles: Vec<Tile>,
}

struct Earth {
    file: Vec<u8>,
    layers: Vec<Layer>,
    blocks: Vec<One>,
    /// Of the tile of every piece: the block that has it, and which one in that it is.
    pieces: HashMap<(usize, Tile), (usize, u32)>,
}

fn tiles_in(content: Content) -> Vec<Tile> {
    match content {
        Content::Areas(all) => all.pieces().iter().map(|piece| piece.tile).collect(),
        Content::Lines(all) => all.pieces().iter().map(|piece| piece.tile).collect(),
    }
}

impl Earth {
    fn of(file: Vec<u8>) -> Self {
        let layers = world(&file[..file.len().min(4096)]).unwrap().layers;
        let mut room = Room::of(&layers, usize::MAX).unwrap();
        let (mut blocks, mut pieces) = (Vec::new(), HashMap::new());
        // Of which layer it is, its place, which piece of which block is above it, and what that one has.
        type Next = (usize, Place, Option<(usize, Tile)>, Below);
        let mut next: Vec<Next> = Vec::new();
        for (i, layer) in layers.iter().enumerate().filter(|(_, layer)| layer.is_known()) {
            next.push((i, *layer.first().place, None, Below::default()));
        }
        while let Some((layer, place, above, words)) = next.pop() {
            let block = Block { layer: &layers[layer], place: &place, above: above.map(|_| &words.words[place.words()]) };
            let (content, below) = block.read(&file[place.range().start as usize..place.range().end as usize], &mut room).unwrap();
            let (which, tiles) = (blocks.len(), tiles_in(content));
            pieces.extend(tiles.iter().enumerate().map(|(i, tile)| ((layer, *tile), (which, i as u32))));
            for block in below.blocks(&layers[layer]) {
                next.push((layer, *block.place, block.tile().map(|tile| (which, tile)), below.clone()));
            }
            blocks.push(One { layer, place, above: above.map(|(which, _)| which), tiles });
        }
        Self { file, layers, blocks, pieces }
    }

    /// What ships, in blocks of about so many bytes.
    fn that_ships(bytes: usize) -> Self {
        let file = |name: &str| std::fs::read(format!("{}/../../assets/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let [ice, lakes, land] =
            ["ice", "lakes", "land"].map(|name| atlas_gate::mosaic(&file(&format!("{name}.mosaic")), usize::MAX).unwrap());
        let [borders, rivers] =
            ["borders", "rivers"].map(|name| atlas_gate::strokes(&file(&format!("{name}.strokes")), usize::MAX).unwrap());
        let (areas, lines) = (atlas_assembler::Content::Areas, atlas_assembler::Content::Lines);
        let layers = [
            ("borders", lines(&borders)),
            ("ice", areas(&ice)),
            ("lakes", areas(&lakes)),
            ("land", areas(&land)),
            ("rivers", lines(&rivers)),
        ];
        Self::of(write_world(&layers, bytes).unwrap())
    }

    /// A small one of a few layers, with a little everywhere, and on every level something at a few places.
    /// These come back, too.
    fn made_up(r: &mut Random) -> (Self, Vec<Tile>) {
        let places: Vec<Tile> = (0..1 + r.below(3))
            .map(|_| Tile { level: 15, face: r.below(6) as u8, x: r.below(1 << 15) as u32, y: r.below(1 << 15) as u32 })
            .collect();
        let (mut areas, mut lines) = (Vec::new(), Vec::new());
        for _ in 0..1 + r.below(5) {
            let levels = [1, 2, 3, 7, 12, 16, 16][r.below(7)];
            let (spread, most, much) = ([0, 10, 30, 60][r.below(4)], [40, 200, 800][r.below(3)], [1, 4, 30][r.below(3)]);
            let (mut tiles, mut finer) = ((0..FACES).map(Tile::whole).collect::<Vec<_>>(), Vec::new());
            let mut shapes: Vec<Vec<Vec<Corner>>> = Vec::new();
            let is_areas = r.one_in(3);
            while let Some(tile) = tiles.get(finer.len()).copied() {
                let is_place = places.iter().any(|place| coarser(*place, tile.level) == tile);
                let is_split = tile.level + 1 < levels && (is_place || tiles.len() < most && r.below(100) < spread);
                tiles.extend((0..4).filter(|_| is_split).map(|i| tile.quarter(i)));
                finer.push(is_split);
                let n = if is_place { 1 + r.below(much) } else { r.below(2) };
                shapes.push((0..n).map(|_| if is_areas { square(r) } else { course(r) }).collect());
            }
            let (pieces, all) = (tiles.len(), shapes.iter().map(Vec::len).sum());
            let corners = shapes.iter().flatten().map(Vec::len).sum();
            if is_areas {
                let mut one = mosaic::Builder::new(levels, mosaic::Size { pieces, chains: all, corners }).unwrap();
                for (shapes, finer) in shapes.iter().zip(finer) {
                    shapes.iter().for_each(|shape| one.chain_of(shape).unwrap());
                    let cover = if shapes.is_empty() { Cover::None } else { Cover::Part { corner: false } };
                    one.end_piece(cover, finer).unwrap();
                }
                areas.push(one.finish().unwrap());
            } else {
                let mut one = strokes::Builder::new(levels, strokes::Size { pieces, strokes: all, corners }).unwrap();
                for (shapes, finer) in shapes.iter().zip(finer) {
                    shapes.iter().for_each(|shape| one.stroke_of(shape, 0).unwrap());
                    one.end_piece(finer).unwrap();
                }
                lines.push(one.finish().unwrap());
            }
        }
        let layers: Vec<_> = (["a", "b", "c", "d", "e"].into_iter().zip(areas.iter().map(atlas_assembler::Content::Areas)))
            .chain(["f", "g", "h", "i", "j"].into_iter().zip(lines.iter().map(atlas_assembler::Content::Lines)))
            .collect();
        let bytes = [1, 140, 180, 300, 1000][r.below(5)];
        (Self::of(write_world(&layers, bytes).unwrap()), places)
    }

    /// How many blocks these are, and how many parts of 1,024 words they have, of which each has its own.
    fn sum(&self, blocks: impl Iterator<Item = usize>) -> [u32; 2] {
        blocks.fold([0; 2], |[n, parts], block| [n + 1, parts + self.blocks[block].place.extent().words.div_ceil(1024)])
    }

    /// Room for everything.
    fn plenty(&self) -> Limits {
        let [blocks, parts] = self.sum(0..self.blocks.len());
        Limits { blocks, words: 1024 * parts, orders: 4, memory: usize::MAX }
    }
}

/// An area in a tile, and a line.
fn square(r: &mut Random) -> Vec<Corner> {
    let [x, y, size] = [1 + r.below(3700), 1 + r.below(3700), 1 + r.below(300)].map(|n| n as u16);
    vec![[x, y], [x + size, y], [x + size, y + size], [x, y + size], [x, y]]
}

fn course(r: &mut Random) -> Vec<Corner> {
    let mut corners: Vec<Corner> = (0..2 + r.below(11)).map(|_| [r.below(4097) as u16, r.below(4097) as u16]).collect();
    corners.dedup();
    if corners.len() < 2 { vec![[0, 0], [1, 1]] } else { corners }
}

/// With blocks of 16 KB, and in many more of 3 KB.
static EARTH: LazyLock<Earth> = LazyLock::new(|| Earth::that_ships(16 << 10));
static CUT_SMALL: LazyLock<Earth> = LazyLock::new(|| Earth::that_ships(3 << 10));

// ------------------------------------------------------------------------------- the reckoning --

/// The tile of an earlier level that has this one in it.
fn coarser(tile: Tile, level: u8) -> Tile {
    let to = tile.level - level;
    Tile { level, x: tile.x >> to, y: tile.y >> to, ..tile }
}

/// Whether there can be such a tile.
fn can_be(tile: Tile) -> bool {
    tile.face < 6 && tile.level < 16 && tile.x < 1 << tile.level && tile.y < 1 << tile.level
}

/// What a store has to say and to do.
struct Reckoning<'a> {
    earth: &'a Earth,
    limits: Limits,
    /// Which block has a slot, and the number of the order that it is to come with, until it is there.
    slots: Vec<Option<(usize, Option<u32>)>>,
    /// Of each block: its slot, how much it matters in this view, and in which it was wanted last.
    slot: Vec<Option<usize>>,
    matters: Vec<u64>,
    wanted: Vec<usize>,
    /// It is not to be had while the one above it is there.
    refused: Vec<bool>,
    view: usize,
}

impl<'a> Reckoning<'a> {
    fn new(earth: &'a Earth, limits: &Limits) -> Self {
        let n = earth.blocks.len();
        let slots = vec![None; limits.blocks as usize];
        Self {
            earth,
            limits: *limits,
            slots,
            slot: vec![None; n],
            matters: vec![0; n],
            wanted: vec![0; n],
            refused: vec![false; n],
            view: 0,
        }
    }

    fn is_there(&self, block: usize) -> bool {
        self.slot[block].is_some_and(|slot| self.slots[slot].is_some_and(|(_, order)| order.is_none()))
    }

    /// The pieces on the way down to a tile, as many as there are in the file: of each its block, and
    /// which one it is there.
    fn way(&self, layer: usize, tile: Tile) -> impl Iterator<Item = (u8, usize, u32)> {
        let levels = if can_be(tile) { 0..tile.level + 1 } else { 0..0 };
        levels.map_while(move |level| self.earth.pieces.get(&(layer, coarser(tile, level))).map(|(block, piece)| (level, *block, *piece)))
    }

    fn find(&self, layer: usize, tile: Tile) -> Result<Found, Finer> {
        let state = |block: usize| match (self.is_there(block), self.refused[block]) {
            (true, _) => Finer::Here,
            (_, true) => Finer::Refused,
            _ => Finer::Missing,
        };
        // (Of a layer that cannot be read nothing is known but that it is there.)
        let is_strange = can_be(tile) && self.earth.layers.get(layer).is_some_and(|layer| !layer.is_known());
        let mut found = Err(if is_strange { Finer::Refused } else { Finer::Nothing });
        for (level, block, piece) in self.way(layer, tile) {
            if !self.is_there(block) {
                return found.map_err(|_| state(block));
            }
            let below = self.earth.pieces.get(&(layer, coarser(tile, level).quarter(3)));
            let finer = below.map_or(Finer::Nothing, |(block, _)| state(*block));
            found = Ok(Found { slot: self.slot[block].unwrap() as u32, piece, level, finer });
        }
        found
    }

    fn begin(&mut self) {
        self.view += 1;
        self.matters.fill(0);
    }

    fn want(&mut self, layer: usize, tile: Tile, weight: u32) {
        let mut way: Vec<usize> = self.way(layer, tile).map(|(_, block, _)| block).collect();
        way.dedup();
        for block in way {
            self.matters[block] += u64::from(weight);
            self.wanted[block] = self.view;
            // What is below it is not known yet.
            if !self.is_there(block) {
                break;
            }
        }
    }

    fn is_too_much(&self, blocks: impl Iterator<Item = usize>) -> bool {
        let [blocks, parts] = self.earth.sum(blocks);
        blocks > self.limits.blocks || parts > self.limits.words / 1024
    }

    fn held(&self) -> impl Iterator<Item = usize> {
        self.slots.iter().flatten().map(|(block, _)| *block)
    }

    /// Whether there is room for a block, if all go that matter less than half as much.
    fn could_come(&self, block: usize) -> bool {
        let stay = self.held().filter(|other| 2 * self.matters[*other] >= self.matters[block]);
        !self.is_too_much(stay.chain([block]))
    }

    /// All that somebody wants, there or not, as far as it is known.
    fn wanted(&self) -> impl Iterator<Item = usize> {
        (0..self.matters.len()).filter(|block| self.matters[*block] > 0)
    }

    /// Whether it can be had, but nobody has ordered it.
    fn is_missing(&self, block: usize) -> bool {
        let above = self.earth.blocks[block].above;
        self.slot[block].is_none() && !self.refused[block] && above.is_none_or(|above| self.is_there(above))
    }

    /// The block that has to be ordered next.
    fn next(&self) -> Option<usize> {
        let blocks = self.wanted().filter(|block| self.is_missing(*block) && self.could_come(*block));
        blocks.max_by_key(|block| (self.matters[*block], Reverse(self.earth.blocks[*block].place.range().start)))
    }

    /// The block that has to go first, of those that have none below them: how much it matters, and when it
    /// was wanted last. There may be several of which that is true.
    fn least(&self) -> Option<(u64, usize)> {
        let above = |block: usize| self.earth.blocks[block].above;
        let ends = self.held().filter(|block| !self.held().any(|other| above(other) == Some(*block)));
        ends.map(|block| (self.matters[block], self.wanted[block])).min()
    }

    fn give_up(&mut self, slot: usize) -> usize {
        let (block, _) = self.slots[slot].take().expect("nothing is there");
        self.slot[block] = None;
        // Nobody knows any more what is below it, nor what has become of that.
        for (below, _) in self.earth.blocks.iter().enumerate().filter(|(_, one)| one.above == Some(block)) {
            (self.refused[below], self.matters[below]) = (false, 0);
        }
        block
    }

    fn counts(&self) -> Counts {
        let there = self.held().filter(|block| self.is_there(*block)).count();
        let missing: Vec<usize> = self.wanted().filter(|block| self.is_missing(*block)).collect();
        let waiting = missing.iter().filter(|block| self.could_come(**block)).count();
        let refused = self.refused.iter().filter(|refused| **refused).count();
        let numbers = [there, self.held().count() - there, waiting, missing.len() - waiting, refused].map(|n| n as u32);
        let [there, on_their_way, waiting, without_room, refused] = numbers;
        Counts { there, on_their_way, waiting, without_room, refused }
    }
}

// ----------------------------------------------------------------------------------- the views --

/// A place over the globe, whose radius is 1, and which way one looks there.
#[derive(Clone, Copy)]
struct View {
    at: DVec3,
    ahead: DVec3,
}

impl View {
    /// `height` over a place, looking so far down (1.57 is straight down) in some direction.
    fn new(place: DVec3, height: f64, down: f64, around: f64) -> Self {
        let east = if place.z.abs() > 0.999 { DVec3::X } else { DVec3::Z.cross(place).normalize() };
        let level = east * around.sin() + place.cross(east) * around.cos();
        Self { at: place * (1.0 + height), ahead: level * down.cos() - place * down.sin() }
    }

    /// Which tiles are in the picture, each as small as it has to be there, and how much of it they are. Of
    /// what is a little beside it that is nothing: it is not to be read, but may stay. All this is only
    /// roughly so: a ball around a tile is looked at.
    fn tiles(&self) -> Wanted {
        self.tiles_until(|_| false)
    }

    /// The same, but the quarters of a tile are not looked at where that `is_enough`.
    fn tiles_until(&self, is_enough: impl Fn(Tile) -> bool) -> Wanted {
        let (mut out, mut open) = (Vec::new(), (0..FACES).map(Tile::whole).collect::<Vec<_>>());
        while let Some(tile) = open.pop() {
            let middle = tile.at(0.5, 0.5);
            let half = [(0.0, 0.0), (0.0, 1.0), (1.0, 0.0), (1.0, 1.0)].map(|(x, y)| (tile.at(x, y) - middle).length());
            let (half, to) = (half.into_iter().fold(0.0, f64::max), middle - self.at);
            let far = to.length();
            let hidden = self.at.dot(middle) + self.at.length() * half < 1.0;
            let beside = if far > half { (to.dot(self.ahead) / far).acos() - (half / far).asin() } else { 0.0 };
            // (Two levels more than there are in the file.)
            if hidden || beside > 0.8 {
            } else if tile.level < 8 && half > 0.4 * (far - half) && !is_enough(tile) {
                open.extend((0..4).map(|i| tile.quarter(i)));
            } else {
                out.push((tile, if beside > 0.6 { 0 } else { (1e6 * (half / far.max(half)).powi(2)) as u32 }));
            }
        }
        out
    }
}

/// The tiles that somebody wants in a picture, and how much of it each is.
type Wanted = Vec<(Tile, u32)>;

fn flight(earth: &Earth, r: &mut Random, kind: usize, pictures: usize) -> Vec<Wanted> {
    views(earth, r, kind, pictures).iter().map(View::tiles).collect()
}

/// So many pictures of a flight, over places where there is something: 0 comes down on one and stays, 1
/// goes along low, 2 jumps, 3 turns round, 4 goes far away and comes back.
fn views(earth: &Earth, r: &mut Random, kind: usize, pictures: usize) -> Vec<View> {
    let mut place = || {
        let tiles = &earth.blocks[r.below(earth.blocks.len())].tiles;
        tiles[r.below(tiles.len())].at(0.5, 0.5)
    };
    let (a, b) = (place(), place());
    let (low, around) = (0.004 * 20f64.powf(r.part()), 7.0 * r.part());
    let view = |i: usize| {
        let (t, half) = (i as f64 / pictures as f64, std::f64::consts::FRAC_PI_2);
        let along = (a + (b - a) * t).normalize();
        match kind {
            0 => View::new(a, low * (2.0 / low).powf((1.0 - 1.5 * t).max(0.0)), half, around),
            1 => View::new((a + a.cross(b).normalize() * (60.0 * low * t)).normalize(), low, 0.5, around),
            2 => View::new([a, b][i / (pictures / 6).max(1) % 2], low, 1.0, around + (i / (pictures / 6).max(1)) as f64),
            3 => View::new(a, low, 0.4, around + 7.0 * t),
            _ => View::new(along, low + 0.5 * (std::f64::consts::PI * t).sin(), half, around),
        }
    };
    (0..pictures).map(view).collect()
}

/// The tiles around a place in a small world: of level `depth` there, larger ones further away, and so
/// many in a row about as large as each other. How much each is wanted is the same, or has nothing to do
/// with where it is, or often nothing, or as much as can be, or less further away, or nothing at all.
fn around(r: &mut Random, place: Tile, depth: u8, row: f64, weights: usize) -> Wanted {
    let (mut out, mut open) = (Wanted::new(), (0..FACES).map(Tile::whole).collect::<Vec<_>>());
    while let Some(tile) = open.pop() {
        let size = f64::from(tile.level).exp2().recip();
        let beside = |at: u32, to: u32| ((f64::from(at) + 0.5) * size - (f64::from(to) + 0.5) / 32768.0).abs() - size / 2.0;
        let far = beside(tile.x, place.x).max(beside(tile.y, place.y)).max(0.0);
        if tile.level < depth && tile.face == place.face && far <= size * row && out.len() + open.len() < 400 {
            open.extend((0..4).map(|i| tile.quarter(i)));
            continue;
        }
        let weight = match weights {
            0 => 1,
            1 => r.below(1_000_000) as u32,
            2 => [0, 0, 1, 2, 3, 1000][r.below(6)],
            3 => u32::MAX,
            4 => (1e6 * (size / (far + size)).powi(2)) as u32,
            _ => 0,
        };
        out.push((tile, weight));
    }
    out
}

/// So many pictures of a small world. Somebody jumps from place to place in each of them, or now and then,
/// or goes along, or comes down and begins above again.
fn small_flight(r: &mut Random, places: &[Tile], pictures: usize) -> Vec<Wanted> {
    let (kind, weights) = (r.below(4), r.below(6));
    let mut wanted = Wanted::new();
    let (mut place, mut depth, mut row) = (Tile::whole(0), 0, 0.0);
    (0..pictures)
        .map(|i| {
            if i == 0 || kind == 0 || kind == 1 && r.one_in(15) {
                let other = Tile { level: 15, face: r.below(6) as u8, x: r.below(1 << 15) as u32, y: r.below(1 << 15) as u32 };
                place = if r.one_in(4) { other } else { places[r.below(places.len())] };
                (depth, row) = (r.below(16) as u8, [0.0, 0.3, 0.8][r.below(3)]);
            } else if kind == 2 {
                place.x = (place.x + (1 << (15 - depth)) / 3) % (1 << 15);
            } else if kind == 3 {
                depth = (depth + 1) % 16;
            }
            if i == 0 || kind != 1 || r.one_in(4) {
                wanted = around(r, place, depth, row, weights);
            }
            wanted.clone()
        })
        .collect()
}

// ---------------------------------------------------------------------------------- the flights --

/// What becomes of the orders that are out. Of so many one ... (0: none.)
#[derive(Clone, Copy, Debug, Default)]
struct Mishaps {
    /// comes back unread
    unread: usize,
    /// cannot be read, has a bit wrong, or does not fit where it should go
    refused: usize,
    /// never comes back
    lost: usize,
}

#[derive(Clone, Copy, Debug, Default)]
struct Flown {
    orders: usize,
    unread: usize,
    refused: usize,
    lost: usize,
    given_up: usize,
    /// So many of those were wanted, and so many had not arrived yet. So many of these came when their slot
    /// had another block.
    wanted: usize,
    underway: usize,
    late: usize,
    /// So many orders were for one that had been refused before.
    again: usize,
    /// The most orders that were out, and the most that there was: blocks, and parts for their words.
    most_orders: usize,
    most: [u32; 2],
    /// So many tiles in a picture had nothing of a layer after there had been something.
    holes: usize,
    /// How many tiles in the last picture could be finer, if that were not still to be read.
    missing: usize,
    /// So many pictures after the last one something still happened.
    after: usize,
    /// How many blocks there were in the end, in every sense.
    counts: Counts,
}

/// Does what must not take memory.
fn quiet<T>(what: impl FnOnce() -> T) -> T {
    let all = AllocScope::begin();
    let out = what();
    assert_eq!(all.allocs(), 0, "a store takes its memory at the beginning");
    out
}

/// An order that is out.
struct Out {
    /// In this picture it comes back from where it is read, or goes back where it is from.
    due: usize,
    block: usize,
    order: Order,
}

struct Flight<'a> {
    earth: &'a Earth,
    store: Store,
    room: Room,
    should: Reckoning<'a>,
    reading: Vec<Out>,
    /// Those whose block is there, but some GPU still copies from the place of the order.
    copying: Vec<Out>,
    mishaps: Mishaps,
    /// Which layers have had something, and which blocks have been refused.
    seen: Vec<bool>,
    refused: Vec<bool>,
    dropped: Vec<u32>,
    now: usize,
    flown: Flown,
}

impl<'a> Flight<'a> {
    fn new(earth: &'a Earth, limits: &Limits, mishaps: Mishaps) -> Self {
        Self {
            earth,
            store: Store::new(&earth.layers, limits).unwrap(),
            room: Room::of(&earth.layers, usize::MAX).unwrap(),
            should: Reckoning::new(earth, limits),
            reading: Vec::new(),
            copying: Vec::new(),
            mishaps,
            seen: vec![false; earth.layers.len()],
            refused: vec![false; earth.blocks.len()],
            dropped: Vec::with_capacity(limits.blocks as usize),
            now: 0,
            flown: Flown::default(),
        }
    }

    fn begin(&mut self) {
        quiet(|| self.store.begin());
        self.should.begin();
    }

    fn want(&mut self, layer: usize, tile: Tile, weight: u32) -> Result<Found, Finer> {
        let found = self.should.find(layer, tile);
        self.should.want(layer, tile, weight);
        assert_eq!(quiet(|| self.store.find(layer, tile)), found, "picture {}, layer {layer}, {tile:?}", self.now);
        assert_eq!(quiet(|| self.store.want(layer, tile, weight)), found);
        found
    }

    fn counts(&self) -> Counts {
        let counts = quiet(|| self.store.counts());
        assert_eq!(counts, self.should.counts(), "picture {}", self.now);
        counts
    }

    /// Asks for one order. Whether there is one.
    fn next(&mut self, r: &mut Random) -> bool {
        self.dropped.clear();
        let order = quiet(|| self.store.next(|slot| self.dropped.push(slot)));
        let (earth, limits, should) = (self.earth, self.should.limits, &mut self.should);
        let out = self.reading.len() + self.copying.len() + self.flown.lost;
        let next = should.next().filter(|_| out < limits.orders as usize);
        let Some(order) = order else {
            assert_eq!((next, self.dropped.len()), (None, 0), "picture {}", self.now);
            return false;
        };
        let block = next.expect("something is ordered that nobody needs, or that has no room");
        assert_eq!((order.place(), order.layer()), (&earth.blocks[block].place, &earth.layers[earth.blocks[block].layer]));
        let mut others = self.reading.iter().chain(&self.copying).map(|out| out.order.number());
        assert!(order.number() < limits.orders && others.all(|other| other != order.number()), "two in one place");
        for slot in &self.dropped {
            assert!(should.is_too_much(should.held().chain([block])), "there was room already");
            let (gone, number) = should.slots[*slot as usize].expect("nothing is there");
            assert!(!should.held().any(|other| earth.blocks[other].above == Some(gone)), "there is something below it");
            assert_eq!(Some((should.matters[gone], should.wanted[gone])), should.least(), "another should go first");
            let is_wanted = should.matters[gone] > 0;
            assert!(2 * should.matters[gone] < should.matters[block], "it matters half as much, or more");
            assert!(!is_wanted || should.is_too_much(should.wanted()), "there is room for all that is wanted");
            should.give_up(*slot as usize);
            self.flown.given_up += 1;
            self.flown.wanted += usize::from(is_wanted);
            self.flown.underway += usize::from(number.is_some());
        }
        let held: Vec<usize> = should.held().chain([block]).collect();
        assert!(!should.is_too_much(held.iter().copied()), "picture {}: more than there is room for", self.now);
        let slot = order.slot() as usize;
        assert_eq!(should.slots[slot], None, "two in one slot");
        (should.slots[slot], should.slot[block]) = (Some((block, Some(order.number()))), Some(slot));
        self.reading.push(Out { due: self.now + 1 + r.below(8), block, order });
        self.flown.orders += 1;
        self.flown.again += usize::from(self.refused[block]);
        self.flown.most_orders = self.flown.most_orders.max(out + 1);
        self.flown.most.iter_mut().zip(earth.sum(held.into_iter())).for_each(|(most, n)| *most = n.max(*most));
        true
    }

    /// One order comes back from where files are read.
    fn comes_back(&mut self, i: usize, r: &mut Random) {
        let Out { block, mut order, .. } = self.reading.swap_remove(i);
        if r.one_in(self.mishaps.lost) {
            self.flown.lost += 1;
            return;
        }
        let One { layer, place, tiles, .. } = &self.earth.blocks[block];
        let unread = r.one_in(self.mishaps.unread);
        // It cannot be read, a bit is wrong, or it does not fit where it should go.
        let refused = (!unread && r.one_in(self.mishaps.refused)).then(|| r.below(3));
        if !unread && refused != Some(0) {
            order.bytes().copy_from_slice(&self.earth.file[place.range().start as usize..place.range().end as usize]);
            if refused == Some(1) {
                let bit = r.below(8 * order.bytes().len());
                order.bytes()[bit / 8] ^= 1 << (bit % 8);
            }
            let what = quiet(|| order.unpack(&mut self.room));
            assert_eq!(what.is_err(), refused == Some(1));
            if let Ok(content) = what {
                let is_areas = matches!(content, Content::Areas(_));
                assert_eq!((is_areas, tiles_in(content)), (self.earth.layers[*layer].kind == Layer::AREAS, tiles.clone()));
                let has_finer = |tile: &Tile| self.earth.pieces.contains_key(&(*layer, tile.quarter(0)));
                assert!(tiles.iter().map(has_finer).eq(order.quarters().iter().map(|quarters| *quarters != 0)));
            }
        }
        if refused.is_some_and(|why| why != 1) {
            order.refuse();
        }

        let (slot, is_good) = (order.slot() as usize, !unread && refused.is_none());
        let has_slot = self.should.slots[slot] == Some((block, Some(order.number())));
        let there = has_slot && is_good;
        assert_eq!(quiet(|| self.store.expects(&order)), there);
        // (Whoever knows that nothing has arrived need not ask.)
        if is_good || r.one_in(2) {
            assert_eq!(quiet(|| self.store.arrived(&mut order)), there.then_some(slot as u32));
            assert!(!self.store.expects(&order));
            assert_eq!(quiet(|| self.store.arrived(&mut order)), None, "only once");
        }
        self.flown.late += usize::from(!has_slot && self.should.slots[slot].is_some());
        self.flown.unread += usize::from(unread);
        self.flown.refused += usize::from(refused.is_some());
        self.refused[block] |= refused.is_some();
        if there {
            self.should.slots[slot] = Some((block, None));
            self.copying.push(Out { due: self.now + r.below(4), block, order });
        } else {
            if has_slot {
                self.should.give_up(slot);
                self.should.refused[block] = refused.is_some();
            }
            quiet(|| self.store.give_back(order));
        }
    }

    /// What was made of a block has been copied.
    fn goes_back(&mut self, i: usize) {
        let Out { order, .. } = self.copying.swap_remove(i);
        quiet(|| self.store.give_back(order));
    }

    fn try_again(&mut self) {
        quiet(|| self.store.try_again());
        self.should.refused.fill(false);
    }

    /// A whole picture. Whether anything is still going on.
    fn picture(&mut self, wanted: &Wanted, r: &mut Random) -> bool {
        while let Some(i) = self.reading.iter().position(|out| out.due <= self.now) {
            self.comes_back(i, r);
        }
        while let Some(i) = self.copying.iter().position(|out| out.due <= self.now) {
            self.goes_back(i);
        }
        self.begin();
        self.flown.missing = 0;
        for (tile, weight) in wanted {
            for layer in 0..self.seen.len() {
                let found = self.want(layer, *tile, *weight);
                self.seen[layer] |= found.is_ok();
                self.flown.holes += usize::from(self.seen[layer] && found.is_err());
                let finer = match found {
                    Ok(found) if found.level == tile.level => Finer::Nothing,
                    Ok(Found { finer, .. }) | Err(finer) => finer,
                };
                self.flown.missing += usize::from(finer == Finer::Missing && *weight > 0);
            }
        }
        self.counts();
        while self.next(r) {}
        self.flown.counts = self.counts();
        self.now += 1;
        !self.reading.is_empty() || !self.copying.is_empty()
    }
}

/// Goes from picture to picture, and then stays with the last one until nothing happens any more. An order
/// comes back up to 8 pictures later.
fn fly(earth: &Earth, limits: &Limits, r: &mut Random, pictures: &[Wanted], mishaps: Mishaps) -> Flown {
    let mut flight = Flight::new(earth, limits, mishaps);
    land(&mut flight, r, pictures);
    flight.flown
}

fn land(flight: &mut Flight, r: &mut Random, pictures: &[Wanted]) {
    for wanted in pictures {
        if flight.mishaps.refused > 0 && r.one_in(50) {
            flight.try_again();
        }
        flight.picture(wanted, r);
    }
    // Whoever stands still comes to rest, and stays there.
    let last = &pictures[pictures.len() - 1];
    while flight.picture(last, r) {
        flight.flown.after += 1;
        assert!(flight.flown.after < 100 + 20 * flight.earth.blocks.len(), "it never ends");
    }
    assert!((0..5).all(|_| !flight.picture(last, r)), "it begins again");
    // Everything has arrived that has room and can be had.
    let (Flown { counts, missing, lost, .. }, should) = (flight.flown, &flight.should);
    if lost == 0 {
        assert_eq!((counts.on_their_way, counts.waiting), (0, 0));
        assert_eq!(missing > 0, counts.without_room > 0, "{:?}", flight.flown);
        assert!(missing == 0 || should.is_too_much(should.wanted()), "there is room for all of it");
    }
}

/// On every flight the finest that is there comes back, and what matters most is read next. With room for
/// everything nothing is ever given up, so nothing is read twice, and whoever stands still has all of it.
#[test]
fn e2e_with_room_for_everything_nothing_is_read_twice() {
    let mut r = Random(1);
    for earth in [&*EARTH, &*CUT_SMALL] {
        for kind in 0..5 {
            let pictures = flight(earth, &mut r, kind, 200);
            let flown = fly(earth, &earth.plenty(), &mut r, &pictures, Mishaps::default());
            println!("{kind}: {flown:?}");
            assert!(flown.orders > 20 && flown.after < 100);
            assert_eq!((flown.given_up, flown.holes, flown.missing), (0, 0, 0));
            assert_eq!(flown.counts, Counts { there: flown.orders as u32, ..Counts::default() });
        }
    }
}

/// In less room than a flight would take, for blocks, their words or both, that is there which matters most,
/// and there is never nothing. Nothing goes that is wanted, unless there is no room for all that is.
/// Orders may come back late, damaged or not at all. And whoever stands still is not kept busy.
#[test]
fn e2e_with_little_room_what_matters_least_goes() {
    let mut r = Random(2);
    let earth = &*CUT_SMALL;
    let mut all = Flown::default();
    for (blocks_short, words_short) in [(true, false), (false, true), (true, true)] {
        for kind in 0..5 {
            let pictures = flight(earth, &mut r, kind, 200);
            let plenty = earth.plenty();
            let [blocks, parts] = fly(earth, &plenty, &mut r, &pictures, Mishaps::default()).most;
            let limits = Limits {
                blocks: if blocks_short { blocks / 2 } else { plenty.blocks },
                words: if words_short { 1024 * (parts / 2) } else { plenty.words },
                orders: 2 + kind as u32,
                memory: usize::MAX,
            };
            let flown = fly(earth, &limits, &mut r, &pictures, Mishaps { unread: 20, refused: 20, lost: 0 });
            println!("{blocks_short} {words_short}, {kind}: {flown:?}");
            assert!(flown.most[0] <= limits.blocks && 1024 * flown.most[1] <= limits.words);
            assert_eq!((flown.holes, flown.most_orders), (0, limits.orders as usize));
            all.given_up += flown.given_up;
            all.wanted += flown.wanted;
            all.underway += flown.underway;
            all.late += flown.late;
            all.again += flown.again;
        }
    }
    // All of this has happened.
    println!("{all:?}");
    assert!(all.given_up > 300 && all.wanted > 100 && all.underway > 10 && all.late > 10 && all.again > 0, "{all:?}");
}

/// Whoever goes down from tile to tile may stop where the store says of every layer that nothing is finer.
/// So the tiles are others when something has come or gone. But together they are as much of the picture,
/// and nothing matters more or less for that: whoever stands still comes to rest, in however little room.
#[test]
fn e2e_it_comes_to_rest_if_one_stops_where_nothing_is_finer() {
    let mut r = Random(4);
    let earth = &*CUT_SMALL;
    let (mut stopped, mut short) = (0, 0);
    for i in 0..25 {
        let views = views(earth, &mut r, i % 5, 200);
        let view = views[r.below(views.len())];
        let [blocks, parts] = fly(earth, &earth.plenty(), &mut r, &[view.tiles()], Mishaps::default()).most;
        for part in [1, 2, 4] {
            let limits = Limits { blocks: blocks.div_ceil(part), words: 1024 * parts.div_ceil(part).max(24), ..earth.plenty() };
            let mut flight = Flight::new(earth, &limits, Mishaps::default());
            let (mut pictures, mut at_rest) = (0, 0);
            while at_rest < 10 {
                let is_nothing = |found| matches!(found, Ok(Found { finer: Finer::Nothing, .. }));
                let wanted = view.tiles_until(|tile| (0..earth.layers.len()).all(|layer| is_nothing(flight.store.find(layer, tile))));
                at_rest = if flight.picture(&wanted, &mut r) { 0 } else { at_rest + 1 };
                pictures += 1;
                assert!(pictures < 1000, "{i}, {limits:?}: it never ends");
                stopped += usize::from(wanted.len() < view.tiles().len());
            }
            let Flown { counts, missing, .. } = flight.flown;
            assert_eq!((counts.on_their_way, counts.waiting, missing > 0), (0, 0, counts.without_room > 0));
            assert!(part > 1 || missing == 0, "there is room for all of it");
            short += usize::from(missing > 0);
        }
    }
    println!("{stopped} pictures with fewer tiles, {short} views without room for all");
    assert!(stopped > 300 && short > 30, "{stopped}, {short}");
}

/// Somebody says that a tile matters more while something of it is missing than when it is there. So a block that has come
/// matters less than the one that had to go for it, and that one is wanted back. If each picture is another view that goes on
/// for ever in little room. But for as long as the view is the same each block comes once at most, and that comes to an end.
#[test]
fn e2e_whoever_stands_still_comes_to_rest_whatever_they_say_matters() {
    let (mut endless, mut gone, mut back) = (0, 0, 0);
    for seed in 0..80 {
        let r = &mut Random(9000 + seed);
        let (earth, places) = Earth::made_up(r);
        let (depth, weights) = (4 + r.below(10) as u8, [0, 1, 4][r.below(3)]);
        let wanted = around(r, places[0], depth, 0.3, weights);
        let mut room = Room::of(&earth.layers, usize::MAX).unwrap();
        let limits = Limits { blocks: 1 + r.below(earth.blocks.len().min(12)) as u32, ..earth.plenty() };
        let missing_matters = 3 + r.below(20) as u32;
        for stands_still in [true, false] {
            let mut store = Store::new(&earth.layers, &limits).unwrap();
            let mut came = vec![0; earth.blocks.len()];
            let which = |place: &Place| earth.blocks.iter().position(|block| block.place.range() == place.range()).unwrap();
            let mut pictures = 0;
            store.begin();
            let is_at_rest = loop {
                if stands_still {
                    store.again()
                } else {
                    store.begin()
                }
                for (layer, (tile, weight)) in (0..earth.layers.len()).flat_map(|layer| wanted.iter().map(move |one| (layer, one))) {
                    let finer = store.find(layer, *tile).map_or_else(|finer| finer, |found| found.finer);
                    let weight = weight / 100 + 1;
                    let _ = store.want(layer, *tile, if finer == Finer::Missing { weight * missing_matters } else { weight });
                }
                let before = came.iter().sum::<usize>();
                while let Some(mut order) = quiet(|| store.next(|_| gone += 1)) {
                    let range = order.place().range();
                    came[which(order.place())] += 1;
                    order.bytes().copy_from_slice(&earth.file[range.start as usize..range.end as usize]);
                    order.unpack(&mut room).unwrap();
                    store.arrived(&mut order).unwrap();
                    store.give_back(order);
                }
                pictures += 1;
                if came.iter().sum::<usize>() == before {
                    break true;
                }
                if pictures > 2 * earth.blocks.len() + 10 {
                    break false;
                }
            };
            endless += usize::from(!is_at_rest);
            let most = came.iter().max().unwrap();
            assert!(!stands_still || is_at_rest && *most == 1, "world {seed}: {came:?} in {pictures} pictures");
            // Something else is seen: what had to go may come again.
            if stands_still {
                store.begin();
                for (layer, (tile, _)) in (0..earth.layers.len()).flat_map(|layer| wanted.iter().map(move |one| (layer, one))) {
                    let finer = store.find(layer, *tile).map_or_else(|finer| finer, |found| found.finer);
                    let _ = store.want(layer, *tile, if finer == Finer::Missing { 1000 } else { 0 });
                }
                back += store.next(|_| ()).map_or(0, |order| came[which(order.place())]);
            }
        }
    }
    println!("{endless} would have gone on for ever, {gone} blocks had to go, {back} came back for another view");
    assert!(endless > 10 && gone > 100 && back > 10, "{endless} {gone} {back}");
}

/// An order that comes back unread has brought nothing. Its block is ordered again, also if somebody still looks at the same.
#[test]
fn e2e_what_comes_back_unread_is_ordered_again_for_the_same_view() {
    let mut all = 0;
    for seed in 0..20 {
        let r = &mut Random(9500 + seed);
        let (earth, places) = Earth::made_up(r);
        let wanted = around(r, places[0], 10, 0.3, 1);
        let mut store = Store::new(&earth.layers, &earth.plenty()).unwrap();
        let mut room = Room::of(&earth.layers, usize::MAX).unwrap();
        let mut ordered: HashMap<u64, u32> = HashMap::new();
        store.begin();
        loop {
            for (layer, (tile, weight)) in (0..earth.layers.len()).flat_map(|layer| wanted.iter().map(move |one| (layer, one))) {
                let _ = store.want(layer, *tile, *weight + 1);
            }
            let orders: Vec<Order> = std::iter::from_fn(|| store.next(|_| panic!("there is room for all"))).collect();
            if orders.is_empty() {
                break;
            }
            for mut order in orders {
                let range = order.place().range();
                let times = ordered.entry(range.start).or_default();
                *times += 1;
                if *times == 2 {
                    order.bytes().copy_from_slice(&earth.file[range.start as usize..range.end as usize]);
                    order.unpack(&mut room).unwrap();
                    store.arrived(&mut order).unwrap();
                }
                store.give_back(order);
            }
            store.again();
        }
        assert!(ordered.values().all(|times| *times == 2), "world {seed}: {ordered:?}");
        assert_eq!(store.counts().there as usize, ordered.len());
        all += ordered.len();
    }
    assert!(all > 100, "{all}");
}

/// So many small worlds, one after the other as the numbers come. (It takes some seconds.)
const SMALL_WORLDS: u64 = 200;

/// The same in many small worlds with up to 16 levels, in room for one block or for more, and for tiles that
/// matter nothing, or as much as a number can say. In every third any call comes at any time, and for tiles
/// and layers that do not exist. Orders may get lost.
#[test]
fn e2e_in_small_worlds_it_does_what_it_says_whatever_happens() {
    let mut all = Flown::default();
    let (mut deepest, mut complete, mut short) = (0, 0, 0);
    for seed in 0..SMALL_WORLDS {
        let r = &mut Random(seed);
        let (earth, places) = Earth::made_up(r);
        let [blocks, parts] = earth.sum(0..earth.blocks.len());
        let one = (0..earth.blocks.len()).map(|block| earth.sum([block].into_iter())[1]).max().unwrap();
        let some = |least: u32, most: u32, r: &mut Random| match r.below(4) {
            0 => least,
            1 => most,
            _ => least + (r.part() * r.part() * f64::from(most - least)) as u32,
        };
        let limits = Limits {
            blocks: some(1, blocks, r),
            words: 1024 * some(one, parts, r) + r.below(1024) as u32,
            orders: 1 + r.below(8) as u32,
            memory: usize::MAX,
        };
        let pictures = 20 + r.below(60);
        let pictures = small_flight(r, &places, pictures);
        let mishaps = Mishaps { unread: [0, 5, 30][r.below(3)], refused: [0, 5, 30][r.below(3)], lost: if r.one_in(6) { 40 } else { 0 } };
        let mut flight = Flight::new(&earth, &limits, mishaps);
        if r.one_in(3) {
            for _ in 0..1000 {
                match r.below(12) {
                    0 => flight.begin(),
                    1..5 => {
                        let wanted = &pictures[r.below(pictures.len())];
                        let (tile, weight) = wanted[r.below(wanted.len())];
                        let tile = if r.one_in(10) { cannot_be(tile)[r.below(7)] } else { tile };
                        let _ = flight.want(r.below(earth.layers.len() + 1), tile, weight);
                    }
                    5..8 => _ = flight.next(r),
                    8 if !flight.copying.is_empty() => flight.goes_back(r.below(flight.copying.len())),
                    9 if r.one_in(20) => flight.try_again(),
                    _ if !flight.reading.is_empty() => flight.comes_back(r.below(flight.reading.len()), r),
                    _ => _ = flight.counts(),
                }
            }
        }
        land(&mut flight, r, &pictures);
        let flown = flight.flown;
        println!("{seed}: {} blocks, {limits:?}, {mishaps:?}: {flown:?}", earth.blocks.len());
        for (sum, n) in [
            (&mut all.orders, flown.orders),
            (&mut all.unread, flown.unread),
            (&mut all.refused, flown.refused),
            (&mut all.lost, flown.lost),
            (&mut all.given_up, flown.given_up),
            (&mut all.wanted, flown.wanted),
            (&mut all.underway, flown.underway),
            (&mut all.late, flown.late),
            (&mut all.again, flown.again),
            (&mut complete, usize::from(flown.missing == 0)),
            (&mut short, usize::from(flown.counts.without_room > 0)),
        ] {
            *sum += n;
        }
        let level = |block: usize| std::iter::successors(earth.blocks[block].above, |above| earth.blocks[*above].above).count() + 1;
        deepest = deepest.max((0..earth.blocks.len()).map(level).max().unwrap());
    }
    println!("{deepest} blocks on the way, {complete} complete, {short} without room: {all:?}");
    assert!(deepest > 14 && complete > 10 && short > 10, "{deepest}, {complete}, {short}");
    assert!(all.lost > 0 && all.given_up > 100 && all.wanted > 10 && all.underway > 10 && all.late > 0 && all.again > 0, "{all:?}");
}

/// Whoever goes down from the faces, from what was found of a tile to what there is of its quarters, finds the same
/// as one who looks for each tile from the beginning. That is so wherever blocks are missing, on their way or refused.
#[test]
fn e2e_a_quarter_is_found_from_the_tile() {
    let (mut here, mut others) = (0, [0; 3]);
    for seed in 0..60 {
        let r = &mut Random(7000 + seed);
        let (earth, places) = Earth::made_up(r);
        let Limits { blocks, words, .. } = earth.plenty();
        let limits = Limits { blocks: blocks.div_ceil(2) + 1, words, orders: 2, memory: usize::MAX };
        let mut flight = Flight::new(&earth, &limits, Mishaps { unread: 0, refused: 6, lost: 0 });
        for wanted in small_flight(r, &places, 12) {
            flight.picture(&wanted, r);
            let faces = (0..FACES).flat_map(|face| (0..earth.layers.len()).map(move |layer| (layer, Tile::whole(face))));
            let mut open: Vec<_> = faces.filter_map(|(layer, tile)| Some((layer, tile, flight.store.find(layer, tile).ok()?))).collect();
            while let Some((layer, tile, found)) = open.pop() {
                let which = match found.finer {
                    Finer::Here => None,
                    Finer::Nothing => Some(0),
                    Finer::Missing => Some(1),
                    Finer::Refused => Some(2),
                };
                // (Down to two levels below what is there.)
                if tile.level > (found.level + 1).min(14) {
                    which.iter().for_each(|which| others[*which] += 1);
                    continue;
                }
                here += usize::from(which.is_none());
                for (i, quarter) in (0..4).map(|i| (i, tile.quarter(i))) {
                    let found = quiet(|| flight.store.quarter(found, i));
                    assert_eq!(Ok(found), flight.store.find(layer, quarter), "world {seed}, layer {layer}, {quarter:?}");
                    open.push((layer, quarter, found));
                }
            }
        }
    }
    assert!(here > 500 && others.iter().all(|n| *n > 200), "{here}, {others:?}");
}

/// Tiles that there cannot be, near one that there is.
fn cannot_be(tile: Tile) -> [Tile; 7] {
    [
        Tile { face: FACES, ..tile },
        Tile { x: 1, ..Tile::whole(tile.face) },
        Tile { y: 1, ..Tile::whole(tile.face) },
        Tile { x: tile.x | 1 << tile.level, ..tile },
        Tile { y: tile.y | 1 << tile.level, ..tile },
        Tile { level: MAX_LEVELS, ..tile },
        Tile { level: u8::MAX, face: u8::MAX, x: u32::MAX, y: u32::MAX },
    ]
}

/// A layer of a kind or version that nobody here knows stays away, however large its blocks are, and
/// keeps nobody from the others.
#[test]
fn e2e_a_layer_that_nobody_knows_stays_away() {
    let mut r = Random(3);
    let mut earth = Earth::that_ships(16 << 10);
    let layer = 1 + r.below(3);
    earth.pieces.retain(|(of, _), _| *of != layer);
    let limits = earth.plenty();
    (earth.layers[layer].version, earth.layers[layer].largest) = (2, Extent::new([u32::MAX; 6]));
    let pictures = flight(&earth, &mut r, 0, 100);
    // (Also when what was refused is to be tried again.)
    let flown = fly(&earth, &limits, &mut r, &pictures, Mishaps { refused: 20, ..Mishaps::default() });
    assert!(flown.orders > 20, "{flown:?}");
}

/// All memory is taken at the beginning. How much that is can be known before, and nothing is taken if it
/// is too much, whoever asks for it.
#[test]
fn e2e_a_store_takes_what_it_says_or_nothing() {
    let layers = &EARTH.layers;
    let new = |layers: &[Layer], limits: Limits| {
        let (all, held) = (AllocScope::begin(), HeldScope::begin());
        let store = Store::new(layers, &limits);
        (all.allocs(), held.peak() as u64, store.err())
    };
    let words = layers.iter().map(|layer| layer.largest.words).max().unwrap().div_ceil(1024) * 1024;
    for (blocks, orders) in [(1, 0), (16, 1), (48, 4)] {
        let limits = Limits { blocks, words: blocks * words + 1023, orders, memory: 0 };
        let size = Store::memory(layers, &limits);
        assert_eq!(new(layers, Limits { memory: size as usize - 1, ..limits }), (0, 0, Some("more memory than it may take")));
        // Six lists, one of orders, and four for each of these.
        let lists = 6 + u64::from(orders > 0) + 4 * u64::from(orders);
        assert_eq!(new(layers, Limits { memory: size as usize, ..limits }), (lists, size, None));
    }

    // There has to be room for the largest.
    let limits = Limits { blocks: 1, words, orders: 1, memory: usize::MAX };
    let none = (0, 0, Some("less room than one block takes"));
    assert_eq!(new(layers, Limits { blocks: 0, ..limits }), none);
    assert_eq!(new(layers, Limits { words: words - 1, ..limits }), none);
    // No number is too large to be refused: neither one of the caller ...
    let (many, much) = (Some("more than can be counted"), Some("more memory than it may take"));
    let most = Limits { blocks: u32::MAX, words: u32::MAX, orders: u32::MAX, memory: usize::MAX };
    assert_eq!(new(layers, Limits { blocks: u32::MAX, ..limits }), (0, 0, many));
    assert_eq!(new(layers, most), (0, 0, many));
    assert_eq!(new(layers, Limits { orders: u32::MAX, memory: 1 << 40, ..limits }), (0, 0, much));
    // ... nor one in the head of a file.
    let mut layer = layers[0];
    let largest = |pieces: u32, below: u32| Extent::new([u32::MAX, pieces, u32::MAX, u32::MAX, below, 0]);
    for (pieces, below, limits, why) in [
        (1 << 31, 0, limits, many),
        (0, 1 << 31, limits, many),
        (1 << 20, 1 << 20, Limits { memory: 1 << 26, ..limits }, much),
        ((1 << 31) - 1, (1 << 31) - 1, Limits { blocks: u32::MAX - 2, ..most }, much),
    ] {
        layer.largest = largest(pieces, below);
        assert_eq!(new(&[layer], limits), (0, 0, why), "{pieces} pieces, {below} blocks below");
    }
    // Without layers there is nothing to do.
    let mut store = Store::new(&[], &Limits { blocks: 1, words: 0, orders: 1, memory: 1000 }).unwrap();
    assert_eq!((store.want(0, Tile::whole(0), 1), store.next(|_| ()).is_none()), (Err(Finer::Nothing), true));
    assert_eq!(store.counts(), Counts::default());
}

/// Puts the bytes of its block into an order, one of them a little wrong if so.
fn read(earth: &Earth, order: &mut Order, wrong: u8) {
    let range = order.place().range();
    order.bytes().copy_from_slice(&earth.file[range.start as usize..range.end as usize]);
    order.bytes()[200] ^= wrong;
}

/// One order after the other: what comes back is there, what does not is ordered again, and what is
/// damaged is not, until somebody says so.
#[test]
fn e2e_an_order_is_for_one_block_and_read_once() {
    let earth = &*EARTH;
    let (land, layers) = (3, &earth.layers[3..4]);
    assert_eq!(layers[0].name(), "land");
    // A tile with three blocks on the way to it.
    let above = |block: &usize| earth.blocks[*block].above;
    let last = (0..earth.blocks.len()).find(|i| earth.blocks[*i].layer == land && above(i).as_ref().and_then(above).is_some()).unwrap();
    let way = [above(&above(&last).unwrap()).unwrap(), above(&last).unwrap(), last];
    let tile = earth.blocks[last].tiles[2];
    let mut store = Store::new(layers, &earth.plenty()).unwrap();
    let mut room = Room::of(layers, usize::MAX).unwrap();

    // Nobody wants anything, or nothing that has to be read.
    assert!(store.next(|_| ()).is_none());
    assert_eq!(store.want(0, tile, 0), Err(Finer::Missing));
    assert!(store.next(|_| ()).is_none());

    assert_eq!(store.want(0, tile, 1), Err(Finer::Missing));
    let mut first = store.next(|_| ()).unwrap();
    assert_eq!((first.place(), first.layer()), (&earth.blocks[way[0]].place, &layers[0]));
    assert!(store.next(|_| ()).is_none(), "it is underway, and it is not known what is below it");
    assert_eq!(store.arrived(&mut first), None, "nobody has read it");
    store.give_back(first);
    let mut first = store.next(|_| ()).unwrap();
    assert_eq!(first.place(), &earth.blocks[way[0]].place);
    read(earth, &mut first, 0);
    assert!(first.unpack(&mut room).is_ok());
    assert_eq!(first.unpack(&mut room), Err(Refused { at: 0, why: Why::Missing }), "only once");
    assert_eq!(store.find(0, tile), Err(Finer::Missing));
    let slot = first.slot();
    assert_eq!(store.arrived(&mut first), Some(slot));
    let found = store.find(0, tile).unwrap();
    assert_eq!((found.slot, found.finer), (slot, Finer::Missing));
    assert_eq!(earth.blocks[way[0]].tiles[found.piece as usize], coarser(tile, found.level));

    // What is below it is wanted from the next view on, but not by somebody who wants what cannot be.
    assert!(store.next(|_| ()).is_none());
    store.begin();
    for tile in cannot_be(tile) {
        assert_eq!((store.find(0, tile), store.want(0, tile, 1)), (Err(Finer::Nothing), Err(Finer::Nothing)), "{tile:?}");
    }
    assert_eq!((store.find(1, tile), store.want(1, tile, 1)), (Err(Finer::Nothing), Err(Finer::Nothing)), "another layer");
    assert!(store.next(|_| ()).is_none());
    assert_eq!(store.want(0, tile, 1), Ok(found));
    let mut second = store.next(|_| ()).unwrap();
    assert_eq!(second.place(), &earth.blocks[way[1]].place);
    assert_ne!(second.number(), first.number(), "the first one is still out");
    read(earth, &mut second, 1);
    assert_eq!(second.unpack(&mut room), Err(Refused { at: second.place().extent().bytes as usize, why: Why::Damaged }));
    assert_eq!(second.unpack(&mut room).unwrap_err().why, Why::Missing);
    assert_eq!(store.arrived(&mut second), None);
    store.give_back(second);
    store.begin();
    let refused = Found { finer: Finer::Refused, ..found };
    assert_eq!(store.want(0, tile, 1), Ok(refused), "the coarser one is still there");
    assert!(store.next(|_| ()).is_none(), "it would be damaged again");
    assert_eq!(store.counts(), Counts { there: 1, refused: 1, ..Counts::default() });
    store.try_again();
    let mut second = store.next(|_| ()).unwrap();
    assert_eq!(second.place(), &earth.blocks[way[1]].place);
    // Now it can be read, but there is no room for what was made of it.
    read(earth, &mut second, 0);
    assert!(second.unpack(&mut room).is_ok());
    second.refuse();
    assert_eq!(store.arrived(&mut second), None);
    store.give_back(second);
    assert_eq!(store.find(0, tile), Ok(refused));
}

/// Somebody has two stores, or made one anew while orders of the other were still out. Each takes only its
/// own back.
#[test]
fn e2e_an_order_of_another_store_goes_nowhere() {
    let tile = Tile { level: 5, face: 0, x: 9, y: 17 };
    let limits = Limits { orders: 2, ..EARTH.plenty() };
    let [mut one, mut other] = [&EARTH.layers, &CUT_SMALL.layers].map(|layers| Store::new(layers, &limits).unwrap());
    let mut room = Room::of(&EARTH.layers, usize::MAX).unwrap();
    // In both the first order is for the first slot: of land here, of borders there.
    let _ = (one.want(3, tile, 1), other.want(0, tile, 1));
    let [mut land, mut borders] = [&mut one, &mut other].map(|store| store.next(|_| ()).unwrap());
    assert_eq!((land.slot(), land.number()), (borders.slot(), borders.number()));
    read(&EARTH, &mut land, 0);
    assert!(land.unpack(&mut room).is_ok());
    assert!(one.number() != other.number() && one.expects(&land) && !other.expects(&land));
    assert_eq!(quiet(|| other.arrived(&mut land)), None);
    assert_eq!(other.find(0, tile), Err(Finer::Missing));
    other.give_back(land);
    let on_its_way = Counts { on_their_way: 1, ..Counts::default() };
    assert_eq!((one.counts(), other.counts()), (on_its_way, on_its_way));

    // The other one has no more orders than before, and its own is taken.
    read(&CUT_SMALL, &mut borders, 0);
    let mut room = Room::of(&CUT_SMALL.layers, usize::MAX).unwrap();
    assert!(borders.unpack(&mut room).is_ok());
    assert_eq!(other.arrived(&mut borders), Some(borders.slot()));
    other.give_back(borders);
    (1..5).for_each(|layer| _ = other.want(layer, tile, 1));
    assert_eq!(std::iter::from_fn(|| other.next(|_| ())).count(), 2);
}

/// As it is meant to be used: a thread has the file and does what takes time, and whoever draws keeps what
/// is in the blocks by the numbers of their slots. What the thread makes of a block goes where the number
/// of its order says, and stays there for two pictures, until it is copied. The file cannot always be read.
#[test]
fn e2e_a_thread_reads_while_somebody_flies() {
    let (earth, mut r) = (&*EARTH, Random(4));
    let path = std::env::temp_dir().join(format!("atlas-store-{}.world", std::process::id()));
    std::fs::write(&path, &earth.file).unwrap();
    let file = std::fs::File::open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();

    /// What there is of a block: its layer and its tiles.
    type Made = Option<(String, Vec<Tile>)>;
    const ORDERS: u32 = 6;
    static PLACES: [Mutex<Made>; ORDERS as usize] = [const { Mutex::new(None) }; ORDERS as usize];
    let (to_read, orders) = mpsc::channel::<Order>();
    let (read, come_back) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut room = Room::of(&EARTH.layers, 1 << 20).unwrap();
        // Every fifth time there is no net.
        let mut times = 0;
        let mut fill = |order: &mut Order| {
            times += 1;
            let (mut file, from) = (&file, if times % 5 == 0 { u64::MAX } else { order.place().range().start });
            file.seek(SeekFrom::Start(from))?;
            file.read_exact(order.bytes())
        };
        for mut order in orders {
            let place = &PLACES[order.number() as usize];
            let name = order.layer().name().to_string();
            match fill(&mut order).ok().and_then(|()| order.unpack(&mut room).ok()) {
                Some(content) => *place.try_lock().expect("somebody else is there") = Some((name, tiles_in(content))),
                None => order.refuse(),
            }
            if read.send(order).is_err() {
                break;
            }
        }
    });

    let words = 20 * earth.layers.iter().map(|layer| layer.largest.words).max().unwrap();
    let limits = Limits { blocks: 60, words, orders: ORDERS, memory: 5 << 20 };
    let mut store = Store::new(&earth.layers, &limits).unwrap();
    let mut kept: Vec<Made> = vec![None; limits.blocks as usize];
    // In which picture they were copied.
    let mut copied: Vec<(usize, Order)> = Vec::new();
    let views = flight(earth, &mut r, 4, 600);
    let begin = Instant::now();
    let (mut picture, mut refused, mut counts) = (0, 0, Counts { waiting: 1, ..Counts::default() });
    // The last view stands still until everything is there.
    while picture < views.len() || counts.waiting + counts.on_their_way + counts.refused > 0 {
        assert!(begin.elapsed() < Duration::from_secs(60), "something is still not there: {counts:?}");
        while copied.first().is_some_and(|(when, _)| when + 2 <= picture) {
            store.give_back(copied.remove(0).1);
        }
        for mut order in come_back.try_iter() {
            let Some(slot) = store.arrived(&mut order) else {
                refused += 1;
                store.give_back(order);
                continue;
            };
            kept[slot as usize] = PLACES[order.number() as usize].try_lock().expect("somebody else is there").take();
            copied.push((picture, order));
        }
        if picture % 20 == 0 {
            store.try_again();
        }
        store.begin();
        let mut drawn = Vec::new();
        for (tile, weight) in &views[picture.min(views.len() - 1)] {
            for (layer, head) in earth.layers.iter().enumerate() {
                drawn.extend(store.want(layer, *tile, *weight).map(|found| (head.name(), coarser(*tile, found.level), found)));
            }
        }
        while let Some(order) = store.next(|_| ()) {
            to_read.send(order).unwrap();
        }
        // (Also what has just been given up is still where it was.)
        for (name, tile, Found { slot, piece, .. }) in drawn {
            let (layer, tiles) = kept[slot as usize].as_ref().expect("nothing was put there");
            assert_eq!((layer.as_str(), tiles[piece as usize]), (name, tile));
        }
        counts = store.counts();
        picture += 1;
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(refused > 5 && counts.without_room == 0, "{refused}, {counts:?}");
    drop(to_read);
    reader.join().unwrap();
}
