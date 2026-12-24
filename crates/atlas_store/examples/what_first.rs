//! Which block to read first, how many at a time, how much room there has to be, and what should go for
//! what. Every way flies the same flights, so one sees which is better, and by how much that is chance.
//!
//!     cargo run --release -p xtask -- world earth.world
//!     cargo run --release -p atlas_store --example what_first -- earth.world
//!     cargo run --release -p atlas_store --example what_first
//!
//! Without a file it makes up a city. How long a block takes to come is reckoned from how much is in it,
//! so the numbers are the same on every machine. The ways are tried in a reckoning of their own, because a
//! store knows only the one that was taken. That this reckoning does what a store does is looked at, too:
//! a store flies along, and has to come out the same to the last digit.
#![forbid(unsafe_code)]

use atlas_assembler::{Content as Made, Kind, strokes, write_world_for};
use atlas_gate::{Below, Block, Content, Extent, Layer, Place, Room, world};
use atlas_geo::cube::{FACES, Tile};
use atlas_geo::strokes::{Builder, Size, Strokes};
use atlas_geo::{Lines, Place as OnEarth};
use atlas_land::size::{SLOT, Words};
use atlas_math::DVec3;
use atlas_store::{Limits, Order, Store};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

/// SplitMix64: the same numbers on every machine.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }
    fn part(&mut self) -> f64 {
        self.next() as f64 / u64::MAX as f64
    }
}

// --------------------------------------------------------------------------------- what there is --

/// A block, as far as it matters here.
struct One {
    place: Place,
    /// The level of the pieces that it begins with, and all blocks on the way to it, with itself.
    level: u8,
    way: Vec<usize>,
}

struct Earth {
    file: Vec<u8>,
    layers: Vec<Layer>,
    blocks: Vec<One>,
    /// The block of every piece, by layer and tile.
    pieces: HashMap<(usize, Tile), usize>,
    /// The tiles of the last level that have something, to fly there, and that level.
    places: Vec<Tile>,
    last: u8,
}

impl Earth {
    fn of(file: Vec<u8>) -> Self {
        let layers = world(&file[..file.len().min(4096)]).unwrap().layers;
        let mut room = Room::of(&layers, usize::MAX).unwrap();
        let (mut blocks, mut pieces, mut places) = (Vec::<One>::new(), HashMap::new(), Vec::<Tile>::new());
        let mut next: Vec<(usize, Place, Vec<usize>, Below)> = Vec::new();
        next.extend(layers.iter().enumerate().map(|(i, layer)| (i, *layer.first().place, Vec::new(), Below::default())));
        while let Some((layer, place, mut way, above)) = next.pop() {
            let block = Block { layer: &layers[layer], place: &place, above: (!way.is_empty()).then(|| &above.words[place.words()]) };
            let (content, below) = block.read(&file[place.range().start as usize..place.range().end as usize], &mut room).unwrap();
            let tiles: Vec<(Tile, bool)> = match content {
                Content::Areas(all) => all.pieces().iter().enumerate().map(|(i, piece)| (piece.tile, all.chains(i).len() > 0)).collect(),
                Content::Lines(all) => all.pieces().iter().enumerate().map(|(i, piece)| (piece.tile, all.of(i).len() > 0)).collect(),
            };
            way.push(blocks.len());
            pieces.extend(tiles.iter().map(|(tile, _)| ((layer, *tile), blocks.len())));
            places.extend(tiles.iter().filter(|(_, has_some)| *has_some).map(|(tile, _)| *tile));
            next.extend(below.places.iter().map(|place| (layer, *place, way.clone(), below.clone())));
            blocks.push(One { place, level: tiles[0].0.level, way });
        }
        let last = places.iter().map(|tile| tile.level).max().unwrap();
        places.retain(|tile| tile.level == last);
        places.sort_by_key(|tile| (tile.face, tile.y, tile.x));
        places.dedup();
        Self { file, layers, blocks, pieces, places, last }
    }
}

/// Sixteen by sixteen kilometres of streets and houses, about as many as in a dense city, in 16 levels. The
/// houses are in tiles of about 1.2 km and smaller ones only: in larger ones there are so many of them that
/// the GPU has no slot for four such tiles.
fn city() -> Vec<u8> {
    let mut r = Random(16);
    // From metres to the right and up of a corner that is nowhere in particular.
    let place = |[x, y]: [f64; 2]| OnEarth::new(480_000_000 + (y / 0.01112) as i32, 110_000_000 + (x / 0.00745) as i32).unwrap();
    let (mut roads, mut houses) = (Vec::new(), Vec::new());
    for i in 0..400 {
        let (beside, is_turned) = (80.0 * f64::from(i / 2), i % 2 == 1);
        let turned = |[x, y]: [f64; 2]| place(if is_turned { [y, x] } else { [x, y] });
        let mut course = Vec::new();
        for along in 0..1000 {
            let x = 16.0 * f64::from(along);
            course.push(turned([x + 6.0 * r.part(), beside + 8.0 * r.part()]));
            let [y, wide, deep] = [beside + 20.0 + 5.0 * r.part(), 8.0 + 5.0 * r.part(), 10.0 + 8.0 * r.part()];
            houses.push((60, [[x, y], [x + wide, y], [x + wide, y + deep], [x, y + deep], [x, y]].map(turned).to_vec()));
        }
        // Every 25th is a main road, and every fifth is seen from farther away than the others.
        let rank = [32, 44, 52][usize::from(i / 2 % 25 != 0) + usize::from(i / 2 % 5 != 0)];
        roads.push((rank, course));
    }
    let cut = |ways: &[(u8, Vec<OnEarth>)]| {
        let ends = ways.iter().scan(0, |end, (_, way)| {
            *end += way.len() as u32;
            Some(*end)
        });
        let places = ways.iter().flat_map(|(_, way)| way).copied().collect();
        let lines = Lines::new(places, ends.collect(), (1..=ways.len() as u32).collect()).unwrap();
        let kinds: Vec<Option<Kind>> = ways.iter().map(|(rank, _)| Some(Kind { rank: *rank, dashed: false })).collect();
        strokes(&lines, &kinds, 16).unwrap()
    };
    let (roads, houses) = (cut(&roads), from_level(13, &cut(&houses)));
    let mut words = Words::default();
    let takes = |content: Made, i: usize| match content {
        Made::Areas(all) => words.of_area(all, i),
        Made::Lines(all) => words.of_lines(all, i),
    };
    write_world_for(&[("roads", Made::Lines(&roads)), ("houses", Made::Lines(&houses))], 16 << 10, SLOT, takes).unwrap()
}

/// The same tiles, with nothing in those of the levels before this one.
fn from_level(level: u8, all: &Strokes) -> Strokes {
    let kept = |i: usize| if all.pieces()[i].tile.level < level { 0..0 } else { all.numbers(i) };
    let numbers = || (0..all.pieces().len()).flat_map(kept);
    let corners = numbers().map(|n| all.stroke(n).corners.len()).sum();
    let mut out = Builder::new(all.levels(), Size { pieces: all.pieces().len(), strokes: numbers().count(), corners }).unwrap();
    for (i, piece) in all.pieces().iter().enumerate() {
        kept(i).map(|n| all.stroke(n)).for_each(|stroke| out.stroke_of(stroke.corners, stroke.rank).unwrap());
        out.end_piece(piece.quarters().is_some()).unwrap();
    }
    out.finish().unwrap()
}

// ----------------------------------------------------------------------------------- what is seen --

/// A tile that a picture wants of a layer. (That there is nothing so fine is not known before.)
struct Wanted {
    layer: usize,
    tile: Tile,
    pixels: u32,
    /// The finest there is of it: its level, and the block that has it.
    level: u8,
    block: usize,
}

/// The tiles in a picture, none drawn with more than 724 pixels, and how many pixels each has. All this is
/// only roughly so: a ball around a tile is looked at.
fn tiles(at: DVec3, ahead: DVec3, [width, height]: [f64; 2], last: u8) -> Vec<(Tile, u32)> {
    let (mut out, mut open) = (Vec::new(), (0..FACES).map(Tile::whole).collect::<Vec<_>>());
    let half_picture = 25f64.to_radians().tan();
    let (pixel, corner) = (2.0 * half_picture / height, (half_picture * (width / height).hypot(1.0)).atan());
    while let Some(tile) = open.pop() {
        let middle = tile.at(0.5, 0.5);
        let half = [(0.0, 0.0), (0.0, 1.0), (1.0, 0.0), (1.0, 1.0)].map(|(x, y)| (tile.at(x, y) - middle).length());
        let (half, to) = (half.into_iter().fold(0.0, f64::max), middle - at);
        let far = to.length();
        let hidden = at.dot(middle) + at.length() * half < 1.0;
        let beside = if far > half { (to.dot(ahead) / far).clamp(-1.0, 1.0).acos() - (half / far).asin() } else { 0.0 };
        if hidden || beside > corner {
            continue;
        }
        let (side, near) = (half * 2f64.sqrt(), (far - half).max(at.length() - 1.0));
        if tile.level < last && side / near / pixel > 724.0 {
            open.extend((0..4).map(|i| tile.quarter(i)));
        } else {
            let (seen, slant) = (side / far.max(near) / pixel, (to.dot(middle) / far).abs().max(0.02));
            out.push((tile, (seen * seen * slant).min(width * height).max(1.0) as u32));
        }
    }
    out
}

/// In a second.
const PICTURES: usize = 60;
const SECONDS: usize = 12;
const FLIGHTS: [&str; 5] = ["jumps every second", "down to a place", "low along the ground", "from place to place", "turning round"];

/// A flight of one of these kinds.
struct Flight<'a> {
    earth: &'a Earth,
    kind: usize,
    stops: Vec<DVec3>,
    /// In radii of the Earth.
    low: f64,
    turn: f64,
}

impl<'a> Flight<'a> {
    fn new(earth: &'a Earth, r: &mut Random, kind: usize) -> Self {
        let stops = (0..SECONDS).map(|_| earth.places[(r.next() % earth.places.len() as u64) as usize].at(0.5, 0.5)).collect();
        // From 20 to 400 km over the Earth, or from 150 m to 3 km over a city.
        let low = if earth.last < 10 { 20e3 } else { 150.0 } / 6.371e6;
        Self { earth, kind, stops, low: low * 20f64.powf(r.part()), turn: 7.0 * r.part() }
    }

    fn picture(&self, i: usize, size: [f64; 2]) -> Vec<Wanted> {
        let (t, second, straight) = (i as f64 / (PICTURES * SECONDS) as f64, i / PICTURES, std::f64::consts::FRAC_PI_2);
        let (a, b, low, high) = (self.stops[0], self.stops[1], self.low, if self.earth.last < 10 { 2.0 } else { 0.02 });
        // Where, how high, how far down one looks, and in which direction.
        let (place, height, down, around) = match self.kind {
            0 => (self.stops[second], low, 1.0, self.turn + second as f64),
            1 => (a, low * (high / low).powf((1.0 - 1.5 * t).max(0.0)), straight, self.turn),
            2 => ((a + a.cross(b).normalize() * (40.0 * low * t)).normalize(), low, 0.5, self.turn),
            3 => ((a + (b - a) * t).normalize(), low + 0.6 * (b - a).length() * (std::f64::consts::PI * t).sin(), straight, self.turn),
            _ => (a, low, 0.4, self.turn + 7.0 * t),
        };
        let east = DVec3::Z.cross(place).normalize();
        let level = east * around.sin() + place.cross(east) * around.cos();
        let tiles = tiles(place * (1.0 + height), level * down.cos() - place * down.sin(), size, self.earth.last);
        let mut out = Vec::new();
        for (layer, (tile, pixels)) in (0..self.earth.layers.len()).flat_map(|layer| tiles.iter().map(move |tile| (layer, *tile))) {
            let coarser = |to: u8| Tile { level: tile.level - to, x: tile.x >> to, y: tile.y >> to, ..tile };
            let found = (0..=tile.level).find_map(|to| Some((tile.level - to, *self.earth.pieces.get(&(layer, coarser(to)))?)));
            out.extend(found.map(|(level, block)| Wanted { layer, tile, pixels, level, block }));
        }
        out
    }
}

// --------------------------------------------------------------------------- the ways to choose --

#[derive(Clone, Copy, Debug, PartialEq)]
enum First {
    /// What most of the picture needs.
    Pixels,
    /// The same, twice as much for every level that it would be drawn too large without it.
    PixelsAndLevels,
    /// What would be drawn much too large, however little of the picture it is.
    Levels,
    PixelsForEachByte,
    Coarsest,
    InTheFile,
}

/// Seconds until something comes, bytes in a second, and seconds to unpack a corner.
#[derive(Clone, Copy)]
struct Disk(&'static str, f64, f64, f64);

const DISKS: [Disk; 3] = [Disk("PC", 0.1e-3, 1e9, 15e-9), Disk("phone", 2e-3, 30e6, 170e-9), Disk("net", 40e-3, 2e6, 15e-9)];

impl Disk {
    /// When a block will have come that is ordered now. `last` is when the one before it will have.
    fn done(&self, now: f64, last: Option<f64>, block: &Extent) -> f64 {
        last.unwrap_or(0.0).max(now + self.1) + f64::from(block.bytes) / self.2 + f64::from(block.corners) * self.3
    }
}

#[derive(Clone, Copy)]
struct Way {
    first: First,
    /// What is wanted goes for what matters more than so many times as much.
    more: f64,
    orders: usize,
    blocks: usize,
    /// It is asked again whenever a block has come, and not only once in a picture. (But its order is not
    /// free before the next picture: what was made of it waits there until it is copied.)
    at_once: bool,
}

/// The way of the store.
const TAKEN: Way = Way { first: First::Pixels, more: 2.0, orders: 4, blocks: usize::MAX, at_once: false };

/// What a flight was like, on average over all pictures after the first second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Flown {
    /// How much of the picture was drawn from something coarser than there is, and by how many levels.
    dull: f64,
    blurred: f64,
    read: f64,
    again: f64,
}

impl Flown {
    /// A picture: of every tile how many pixels it has, and how many levels finer it could be.
    fn look(&mut self, tiles: impl Iterator<Item = (u32, u8)>) {
        let [mut all, mut dull, mut blurred] = [0.0; 3];
        for (pixels, levels) in tiles.map(|(pixels, levels)| (f64::from(pixels), f64::from(levels))) {
            all += pixels;
            dull += pixels * levels.min(1.0);
            blurred += pixels * levels;
        }
        let pictures = (PICTURES * (SECONDS - 1)) as f64;
        self.dull += dull / all / pictures;
        self.blurred += blurred / all / pictures;
    }

    fn order(&mut self, is_new: bool) {
        self.read += 1.0;
        self.again += f64::from(u8::from(!is_new));
    }
}

/// What flies: the reckoning, or a store.
trait Flies {
    /// The next block that has come by now, and when that was. Its order is not free yet.
    fn comes(&mut self, now: f64) -> Option<f64>;
    /// What has come is copied, and the orders are free.
    fn copied(&mut self);
    /// Wants a picture, looks at it if it counts, and orders.
    fn ask(&mut self, now: f64, wanted: &[Wanted], counts: bool);
    fn flown(&self) -> Flown;
}

fn fly(mut with: impl Flies, pictures: &[Vec<Wanted>], at_once: bool) -> Flown {
    for (i, picture) in pictures.iter().enumerate() {
        let now = i as f64 / PICTURES as f64;
        while let Some(when) = with.comes(now) {
            if at_once {
                with.ask(when, &pictures[i.saturating_sub(1)], false);
            }
        }
        with.copied();
        with.ask(now, picture, i >= PICTURES);
    }
    with.flown()
}

struct Reckoning<'a> {
    earth: &'a Earth,
    way: Way,
    disk: Disk,
    /// Of every block: when it will have come, if it was ordered, and whether it has.
    due: Vec<Option<f64>>,
    there: Vec<bool>,
    /// How much it matters to read it, and how much to keep it. And when it was asked for last.
    matters: Vec<f64>,
    pixels: Vec<f64>,
    wanted: Vec<usize>,
    /// How many of those below it have a slot.
    below: Vec<usize>,
    was_read: Vec<bool>,
    slots: Vec<Option<usize>>,
    /// The orders that are out: when it will have come, and what. And how many have come and are not free.
    out: VecDeque<(f64, usize)>,
    waiting: usize,
    view: usize,
    flown: Flown,
}

impl<'a> Reckoning<'a> {
    fn new(earth: &'a Earth, disk: Disk, way: Way) -> Self {
        let n = earth.blocks.len();
        let (due, there, was_read, slots) = (vec![None; n], vec![false; n], vec![false; n], vec![None; way.blocks.min(n)]);
        let (matters, pixels, wanted, below) = (vec![0.0; n], vec![0.0; n], vec![0; n], vec![0; n]);
        let (out, waiting, view, flown) = (VecDeque::new(), 0, 0, Flown::default());
        Self { earth, way, disk, due, there, matters, pixels, wanted, below, was_read, slots, out, waiting, view, flown }
    }

    /// How much every block matters that can be known.
    fn want(&mut self, wanted: &[Wanted]) {
        self.view += 1;
        self.matters.fill(0.0);
        self.pixels.fill(0.0);
        for one in wanted {
            for i in self.earth.blocks[one.block].way.iter().copied() {
                let block = &self.earth.blocks[i];
                let levels = || f64::from(one.tile.level + 1 - block.level).exp2();
                self.pixels[i] += f64::from(one.pixels);
                self.matters[i] = match self.way.first {
                    First::Pixels => self.pixels[i],
                    First::PixelsForEachByte => self.pixels[i] / f64::from(block.place.extent().bytes),
                    First::PixelsAndLevels => self.matters[i] + f64::from(one.pixels) * levels(),
                    First::Levels => self.matters[i].max(levels()),
                    // (Of the same level what most of the picture needs.)
                    First::Coarsest => f64::from(20 - block.level) + self.pixels[i] / 1e12,
                    First::InTheFile => 1.0 / (1.0 + block.place.range().start as f64),
                };
                self.wanted[i] = self.view;
                if !self.there[i] {
                    break;
                }
            }
        }
    }

    fn above(&self, block: usize) -> Option<usize> {
        self.earth.blocks[block].way.iter().rev().nth(1).copied()
    }

    /// Orders what is missing, for as long as there are orders and room.
    fn order(&mut self, now: f64) {
        while self.out.len() + self.waiting < self.way.orders {
            let start = |block: usize| self.earth.blocks[block].place.range().start;
            let missing = (0..self.due.len()).filter(|block| self.matters[*block] > 0.0 && self.due[*block].is_none());
            let first = missing.max_by(|a, b| self.matters[*a].total_cmp(&self.matters[*b]).then(start(*b).cmp(&start(*a))));
            let Some(block) = first else { return };
            let slot = self.slots.iter().position(Option::is_none).or_else(|| self.give_up_for(self.pixels[block]));
            let Some(slot) = slot else { return };
            let last = self.out.back().map(|(when, _)| *when);
            let when = self.disk.done(now, last, &self.earth.blocks[block].place.extent());
            (self.slots[slot], self.due[block]) = (Some(block), Some(when));
            self.out.push_back((when, block));
            if let Some(above) = self.above(block) {
                self.below[above] += 1;
            }
            self.flown.order(!std::mem::replace(&mut self.was_read[block], true));
        }
    }

    /// The slot of the block that a picture loses least with, if it is so much less than `pixels`.
    fn give_up_for(&mut self, pixels: f64) -> Option<usize> {
        let ends = self.slots.iter().zip(0..).filter_map(|(block, slot)| Some(((*block)?, slot)));
        let ends = ends.filter(|(block, _)| self.below[*block] == 0);
        let least = |(a, _): &(usize, usize), (b, _): &(usize, usize)| {
            self.pixels[*a].total_cmp(&self.pixels[*b]).then(self.wanted[*a].cmp(&self.wanted[*b]))
        };
        let (gone, slot) = ends.min_by(least)?;
        if self.pixels[gone] > 0.0 && self.pixels[gone] * self.way.more >= pixels {
            return None;
        }
        (self.slots[slot], self.due[gone], self.there[gone]) = (None, None, false);
        if let Some(above) = self.above(gone) {
            self.below[above] -= 1;
        }
        // Nobody knows any more what is below it.
        for (one, matters) in self.earth.blocks.iter().zip(&mut self.matters) {
            if one.way.iter().rev().skip(1).any(|above| *above == gone) {
                *matters = 0.0;
            }
        }
        Some(slot)
    }
}

impl Flies for Reckoning<'_> {
    fn comes(&mut self, now: f64) -> Option<f64> {
        let (when, block) = *self.out.front().filter(|(when, _)| *when <= now)?;
        self.out.pop_front();
        self.waiting += 1;
        // (Nobody waits for it any more if it was given up on its way.)
        self.there[block] |= self.due[block] == Some(when);
        Some(when)
    }

    fn copied(&mut self) {
        self.waiting = 0;
    }

    fn ask(&mut self, now: f64, wanted: &[Wanted], counts: bool) {
        self.want(wanted);
        if counts {
            let missing = |one: &Wanted| self.earth.blocks[one.block].way.iter().find(|block| !self.there[**block]);
            let levels = |one: &Wanted| missing(one).map_or(0, |block| one.level + 1 - self.earth.blocks[*block].level);
            self.flown.look(wanted.iter().map(|one| (one.pixels, levels(one))));
        }
        self.order(now);
    }

    fn flown(&self) -> Flown {
        self.flown
    }
}

/// This is how an engine uses a store, but for the time that passes.
struct WithAStore<'a> {
    earth: &'a Earth,
    disk: Disk,
    store: Store,
    room: Room,
    out: VecDeque<(f64, Order)>,
    waiting: Vec<Order>,
    were_read: HashSet<u64>,
    flown: Flown,
}

impl<'a> WithAStore<'a> {
    fn new(earth: &'a Earth, disk: Disk, way: Way) -> Self {
        // (There is room for all that blocks keep for those below them.)
        let words = earth.blocks.iter().map(|one| one.place.extent().words.next_multiple_of(1024)).sum();
        let limits = Limits { blocks: way.blocks.min(earth.blocks.len()) as u32, words, orders: way.orders as u32, memory: usize::MAX };
        let store = Store::new(&earth.layers, &limits).unwrap();
        let room = Room::of(&earth.layers, usize::MAX).unwrap();
        let (out, waiting, were_read, flown) = (VecDeque::new(), Vec::new(), HashSet::new(), Flown::default());
        Self { earth, disk, store, room, out, waiting, were_read, flown }
    }
}

impl Flies for WithAStore<'_> {
    fn comes(&mut self, now: f64) -> Option<f64> {
        self.out.front().filter(|(when, _)| *when <= now)?;
        let (when, mut order) = self.out.pop_front()?;
        let range = order.place().range();
        order.bytes().copy_from_slice(&self.earth.file[range.start as usize..range.end as usize]);
        order.unpack(&mut self.room).unwrap();
        self.store.arrived(&mut order);
        self.waiting.push(order);
        Some(when)
    }

    fn copied(&mut self) {
        self.waiting.drain(..).for_each(|order| self.store.give_back(order));
    }

    fn ask(&mut self, now: f64, wanted: &[Wanted], counts: bool) {
        self.store.begin();
        let found = wanted
            .iter()
            .map(|one| self.store.want(one.layer, one.tile, one.pixels).map_or(one.level + 1, |found| one.level - found.level));
        let levels: Vec<u8> = found.collect();
        if counts {
            self.flown.look(wanted.iter().map(|one| one.pixels).zip(levels));
        }
        while let Some(order) = self.store.next(|_| ()) {
            let when = self.disk.done(now, self.out.back().map(|(when, _)| *when), &order.place().extent());
            self.flown.order(self.were_read.insert(order.place().range().start));
            self.out.push_back((when, order));
        }
    }

    fn flown(&self) -> Flown {
        self.flown
    }
}

// ------------------------------------------------------------------------------------ the numbers --

/// What a way did on the flights of a kind with a disk.
type All = Vec<Flown>;
type Measure = fn(&Flown) -> f64;

fn mean(all: &[Flown], of: Measure) -> f64 {
    all.iter().map(of).sum::<f64>() / all.len() as f64
}

/// The mean over all flights, by how many percent it is more than another way has on the same flights, and
/// how much of that may be chance: the standard error of the difference.
fn beside(all: &[Flown], other: &[Flown], of: Measure) -> String {
    let (base, n) = (mean(other, of), all.len() as f64);
    let by = mean(all, of) - base;
    let error = all.iter().zip(other).map(|(a, b)| (of(a) - of(b) - by).powi(2)).sum::<f64>().sqrt() / (n * (n - 1.0)).sqrt();
    format!("{:.3} ({:+.1} ± {:.1}%)", mean(all, of), 100.0 * by / base, 100.0 * error / base)
}

struct Table {
    title: String,
    size: [f64; 2],
    rows: Vec<(String, Way)>,
    /// The one that the others are compared with.
    base: usize,
    disks: Vec<Disk>,
    /// By row, by disk, and by jumps or not.
    all: Vec<Vec<[All; 2]>>,
}

impl Table {
    fn new(title: &str, size: [f64; 2], base: usize, disks: &[Disk], rows: Vec<(String, Way)>) -> Self {
        let all = rows.iter().map(|_| disks.iter().map(|_| Default::default()).collect()).collect();
        Self { title: title.into(), size, rows, base, disks: disks.to_vec(), all }
    }

    fn print(&self) {
        println!("\n## {}, {} x {}", self.title, self.size[0], self.size[1]);
        let measures: [(&str, Measure); 3] = [
            ("part of the picture that is not sharp, in percent", |flown| 100.0 * flown.dull),
            ("levels that are missing, on average over the picture", |flown| flown.blurred),
            ("blocks read, and of these again", |flown| flown.read),
        ];
        for (i, (measure, of)) in measures.into_iter().enumerate() {
            let column = |kind: &str, disk: &Disk| format!(" {kind}, {} |", disk.0);
            let columns = ["jumps", "the others"].iter().flat_map(|kind| self.disks.iter().map(move |disk| column(kind, disk)));
            println!("\n| {measure} |{}\n|---|{}", columns.collect::<String>(), "---:|".repeat(2 * self.disks.len()));
            for ((name, _), row) in self.rows.iter().zip(&self.all) {
                let cells = (0..2).flat_map(|kind| row.iter().zip(&self.all[self.base]).map(move |(all, base)| (&all[kind], &base[kind])));
                let cell = |(all, base): (&All, &All)| match i {
                    2 => format!(" {:.1} ({:.1}) |", mean(all, of), mean(all, |flown| flown.again)),
                    _ => format!(" {} |", beside(all, base, of)),
                };
                println!("| {name} |{}", cells.map(cell).collect::<String>());
            }
        }
    }
}

/// Flies all flights in every way.
fn fly_all(earth: &Earth, flights: &[Flight], tables: &mut [Table]) {
    let is_taken = |way: &Way| (way.first, way.more) == (TAKEN.first, TAKEN.more);
    let ways = |table: &Table| table.rows.iter().filter(|(_, way)| is_taken(way)).count() * table.disks.len();
    let ways: usize = tables.iter().map(ways).sum();
    for (i, flight) in flights.iter().enumerate() {
        // In one of the ways that it knows a store flies along, in another one each time.
        let mut until_store = i % ways;
        for size in SIZES {
            let mut of_size = tables.iter_mut().filter(|table| table.size == size).peekable();
            if of_size.peek().is_none() {
                continue;
            }
            let pictures: Vec<_> = (0..PICTURES * SECONDS).map(|i| flight.picture(i, size)).collect();
            for table in of_size {
                for ((_, way), all) in table.rows.iter().zip(&mut table.all) {
                    for (disk, all) in table.disks.iter().zip(all) {
                        let flown = fly(Reckoning::new(earth, *disk, *way), &pictures, way.at_once);
                        all[usize::from(flight.kind > 0)].push(flown);
                        if is_taken(way) {
                            if until_store == 0 {
                                assert_eq!(fly(WithAStore::new(earth, *disk, *way), &pictures, way.at_once), flown);
                            }
                            until_store = until_store.wrapping_sub(1);
                        }
                    }
                }
            }
        }
    }
}

/// What the pictures of all flights need at once: how many tiles they want of each layer, blocks, corners in
/// them, and parts of 1,024 words that a store keeps of them. Every sixth is looked at. And how much memory a
/// store takes that has room for the most, with four orders.
fn needs(earth: &Earth, flights: &[Flight], size: [f64; 2]) {
    let mut all: [Vec<u32>; 4] = Default::default();
    for (flight, i) in flights.iter().flat_map(|flight| (0..PICTURES * SECONDS).step_by(6).map(move |i| (flight, i))) {
        let wanted = flight.picture(i, size);
        let mut blocks: Vec<usize> = wanted.iter().flat_map(|one| &earth.blocks[one.block].way).copied().collect();
        blocks.sort_unstable();
        blocks.dedup();
        let extents = || blocks.iter().map(|block| earth.blocks[*block].place.extent());
        let [corners, parts] = [extents().map(|e| e.corners).sum(), extents().map(|e| e.words.div_ceil(1024)).sum()];
        let numbers = [(wanted.len() / earth.layers.len()) as u32, blocks.len() as u32, corners, parts];
        all.iter_mut().zip(numbers).for_each(|(all, n)| all.push(n));
    }
    print!("| {} x {} |", size[0], size[1]);
    for all in &mut all {
        all.sort_unstable();
        [50, 95, 100].iter().for_each(|part| print!(" {} |", all[(all.len() - 1) * part / 100]));
    }
    let [blocks, parts] = [&all[1], &all[3]].map(|all| all[all.len() - 1]);
    let limits = Limits { blocks, words: 1024 * parts, orders: TAKEN.orders as u32, memory: usize::MAX };
    println!(" {} |", Store::memory(&earth.layers, &limits));
}

/// How long this machine takes for a picture, to want all its tiles and to order. (No other number here is
/// different elsewhere. It is the least of five times, because other programs run as well.)
fn time(earth: &Earth, flights: &[Flight], size: [f64; 2]) {
    let mut all = Vec::new();
    for flight in flights {
        let pictures: Vec<_> = (0..PICTURES * SECONDS).map(|i| flight.picture(i, size)).collect();
        let mut least = vec![f64::INFINITY; pictures.len()];
        for _ in 0..5 {
            let mut with = WithAStore::new(earth, DISKS[0], TAKEN);
            for (i, picture) in pictures.iter().enumerate() {
                let now = i as f64 / PICTURES as f64;
                while with.comes(now).is_some() {}
                with.copied();
                let start = Instant::now();
                with.ask(now, picture, false);
                least[i] = least[i].min(1e6 * start.elapsed().as_secs_f64());
            }
        }
        all.extend(least.into_iter().zip(pictures.iter().map(Vec::len)));
    }
    let each = all.iter().map(|(time, _)| time).sum::<f64>() / all.iter().map(|(_, tiles)| tiles).sum::<usize>() as f64;
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let [half, most, last] = [50, 95, 100].map(|part| all[(all.len() - 1) * part / 100].0);
    println!("| {} x {} | {half:.1} | {most:.1} | {last:.1} | {:.0} |", size[0], size[1], 1000.0 * each);
}

const SIZES: [[f64; 2]; 3] = [[1440.0, 900.0], [2880.0, 1800.0], [3840.0, 2400.0]];

fn main() {
    let mut args = std::env::args().skip(1);
    let file = args.next().filter(|path| !path.is_empty()).map_or_else(city, |path| std::fs::read(path).expect("no such file"));
    let each: usize = args.next().map_or(40, |n| n.parse().expect("how many flights of each kind"));
    let earth = Earth::of(file);
    let (blocks, layers) = (earth.blocks.len(), earth.layers.len());
    println!("{} bytes in {blocks} blocks, {layers} layers, {} levels", earth.file.len(), earth.last + 1);
    println!("{each} flights of {SECONDS} s of each kind: {}", FLIGHTS.join(", "));
    let mut flights = Vec::new();
    for kind in 0..FLIGHTS.len() {
        let mut r = Random(kind as u64);
        flights.extend((0..each).map(|_| Flight::new(&earth, &mut r, kind)));
    }

    println!("\n## What a picture needs at once\n");
    let columns = ["tiles", "blocks", "corners", "parts"].map(|of| format!(" {of}: half | 95% | most |"));
    println!("| |{} bytes of memory |\n|---|{}", columns.concat(), "---:|".repeat(13));
    SIZES.iter().for_each(|size| needs(&earth, &flights, *size));

    let firsts = [First::Pixels, First::PixelsAndLevels, First::Levels, First::PixelsForEachByte, First::Coarsest, First::InTheFile];
    let rows = firsts.iter().map(|first| (format!("{first:?}"), Way { first: *first, ..TAKEN })).collect();
    let mut tables = vec![Table::new("What to read first", SIZES[0], 0, &DISKS, rows)];

    let numbers = [1, 2, 3, 4, 6, 8, 12, 16];
    let rows = |at_once| numbers.iter().map(|orders| (format!("{orders}"), Way { orders: *orders, at_once, ..TAKEN })).collect();
    tables.push(Table::new("How many at a time, asked once in a picture", SIZES[0], 3, &DISKS, rows(false)));
    tables.push(Table::new("How many at a time, asked again whenever one has come", SIZES[0], 3, &DISKS, rows(true)));

    let numbers = [16, 24, 32, 48, 64, 96, 128, usize::MAX];
    let name = |blocks: usize| if blocks == usize::MAX { "all".into() } else { format!("{blocks}") };
    let rows: Vec<_> = numbers.iter().map(|blocks| (name(*blocks), Way { blocks: *blocks, ..TAKEN })).collect();
    tables.extend(SIZES[..2].iter().map(|size| Table::new("Room for how many blocks", *size, 7, &DISKS[..1], rows.clone())));

    let blocks = if earth.last < 10 { 24 } else { 32 };
    let rows = [f64::INFINITY, 8.0, 4.0, 2.0, 1.0].map(|more| (format!("{more} times"), Way { blocks, more, ..TAKEN })).to_vec();
    let title = format!("Room for {blocks} blocks, and what is wanted goes for what matters more than so many times as much");
    tables.push(Table::new(&title, SIZES[0], 3, &DISKS, rows));

    fly_all(&earth, &flights, &mut tables);
    tables.iter().for_each(Table::print);

    println!("\n## What a store takes for a picture here, in microseconds\n");
    println!("| | half | 95% | most | nanoseconds for each tile |\n|---|{}", "---:|".repeat(4));
    let some: Vec<Flight> = flights.into_iter().step_by(4).collect();
    SIZES.iter().for_each(|size| time(&earth, &some, *size));
}
