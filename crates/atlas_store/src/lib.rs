//! What is in memory of a world that is far larger than that: which of its blocks are there, which to
//! read next, and which to give up for them. (`docs/parts/store.md` says what a block is.)
//!
//! A [`Store`] opens no file, knows no GPU and starts no thread. For every view it is told which tiles
//! are wanted ([`Store::want`]), and says of each what the finest is that is there. Then it has an
//! [`Order`] for every block that is missing, first for the one that matters most ([`Store::next`]). An
//! order goes to where files are read, and is unpacked there. When it comes back the block is there
//! ([`Store::arrived`]), and once nobody needs the order any more it is given back ([`Store::give_back`])
//! and used again.
//!
//! What is in the pieces does not stay here. Whoever draws them keeps it where it is drawn from, by the
//! number of the slot that a block has for as long as it is there.
//!
//! All memory is taken by [`Store::new`]. Every slot has its own part of it, so nothing in it ever moves.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod parts;

use alloc::{vec, vec::Vec};
use atlas_gate::{Block, Content, Extent, Layer, Place, Refused, Room, Why};
use atlas_geo::cube::{FACES, Tile};
use atlas_geo::mosaic::{Corner, MAX_LEVELS};
use core::cell::Cell;
use core::cmp::Reverse;
use core::iter::once;
use core::sync::atomic::{AtomicU64, Ordering};
use parts::Parts;

/// How much may be there, with what is on its way.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub blocks: u32,
    /// So many words may be kept of all of them together, for those below them ([`Extent::words`]). Each
    /// block has them in parts of 1,024, of which the last one is not full.
    pub words: u32,
    /// So many orders may be out.
    pub orders: u32,
    /// So many bytes of memory may all of this take ([`Store::memory`]).
    pub memory: usize,
}

/// The finest piece that is there of a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    /// The slot of the block that has it, and which of the pieces in that it is.
    pub slot: u32,
    pub piece: u32,
    /// The level of its tile: that of the one that was asked for, or of a coarser one that has it in it.
    pub level: u8,
    pub finer: Finer,
}

/// Whether a tile can be seen closer than it is there.
///
/// Whoever goes down from tile to tile for as long as a view asks for finer ones may stop where every layer
/// says [`Finer::Nothing`]. But nowhere else because of what is there or not, and the weight of a tile
/// ([`Store::want`]) has to be about that of its quarters together, as it is for parts of a picture. A tile in
/// which there is nothing is wanted like any other. Else what is there would matter less than what is not. It
/// might go for something else, matter more again and come back, over and over while somebody moves a little.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finer {
    /// There is no more in it than that.
    Nothing,
    /// There is, but it has to be read first.
    Missing,
    /// There is, but it cannot be had. It was refused, or nobody here can read its layer.
    Refused,
    /// All four quarters are there.
    Here,
}

/// How many blocks there are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub there: u32,
    pub on_their_way: u32,
    /// They are wanted, and there is room or can be made: they only have to be ordered. After
    /// [`Store::next`] has said `None` there are some only if all orders are out.
    pub waiting: u32,
    /// They are wanted, and there is no room. (What is below them is not known, and not counted.)
    pub without_room: u32,
    /// They were refused, whether somebody wants them or not.
    pub refused: u32,
}

/// In place of the number of a slot: nowhere.
const NONE: u32 = u32::MAX;
/// The same, and it cannot be had.
const LOST: u32 = NONE - 1;
/// In place of the number of an order: it has arrived.
const HERE: u32 = u32::MAX;
/// In [`Store::tree`]: the quarters are in a block below. The other bits say which of them that is.
const BELOW: u32 = 1 << 31;

/// Where a block has its place: in the one above it, or in the head of the file.
#[derive(Clone)]
struct Link {
    place: Place,
    /// Its slot, if it is there or on its way.
    slot: u32,
    /// The last view in which it was wanted, and how much it mattered then.
    wanted: Cell<(u64, u64)>,
    /// The last view in which it was ordered.
    ordered: u64,
}

impl Link {
    fn new(place: Place, slot: u32) -> Self {
        Self { place, slot, wanted: Cell::new((0, 0)), ordered: 0 }
    }
}

/// A block that is there or on its way.
#[derive(Clone, Copy)]
struct Held {
    layer: u32,
    /// The number of the order that it comes with, or [`HERE`].
    order: u32,
    /// Where its list in [`Store::words`] begins, if it is there.
    words: u32,
    /// How many blocks below it are there or on their way.
    below: u32,
    /// Which of [`Store::links`] leads here.
    link: usize,
}

/// See the head of this file.
pub struct Store {
    /// No other store has the same.
    number: u64,
    layers: Vec<Layer>,
    /// No block has more pieces than this one, nor more blocks below it. Every slot has room for so many.
    largest: Extent,
    slots: Vec<Option<Held>>,
    /// How many of them are empty.
    free: u32,
    /// Of every piece which one of its block the first of its quarters is, or [`BELOW`]. 0 if it has none.
    tree: Vec<u32>,
    /// To the first blocks, layer by layer, then slot by slot to what is below it. (Which of them mean
    /// anything says [`Store::links`].)
    links: Vec<Link>,
    /// What the pieces above other blocks have.
    words: Parts,
    /// Those that are not out.
    orders: Vec<Order>,
    /// How many views there have been, and which of them was the first of those that are the same as the last.
    view: u64,
    since: u64,
}

impl Store {
    /// No block of these layers has more of anything.
    fn largest(layers: &[Layer]) -> Extent {
        let mut largest = [0; 6];
        for layer in layers.iter().filter(|layer| layer.is_known()) {
            for (most, n) in largest.iter_mut().zip(layer.largest.numbers()) {
                *most = n.max(*most);
            }
        }
        Extent::new(largest)
    }

    /// How much memory it takes. (To unpack takes a [`Room`] for each thread that does so.)
    pub fn memory(layers: &[Layer], limits: &Limits) -> u64 {
        let largest = Self::largest(layers);
        let tree = size_of::<u32>() as u64 * u64::from(largest.pieces);
        let slot = size_of::<Option<Held>>() as u64 + tree + size_of::<Link>() as u64 * u64::from(largest.below);
        let order = size_of::<Order>() as u64 + u64::from(largest.bytes) + tree + largest.kept();
        let all = (size_of::<Layer>() + size_of::<Link>()) as u64 * layers.len() as u64 + Parts::memory(limits.words);
        let more = |all: u64, one: u64, n: u32| all.saturating_add(one.saturating_mul(n.into()));
        more(more(all, slot, limits.blocks), order, limits.orders)
    }

    /// Nothing is there yet.
    pub fn new(layers: &[Layer], limits: &Limits) -> Result<Self, &'static str> {
        /// The number of the next one.
        static STORES: AtomicU64 = AtomicU64::new(1);

        let largest = Self::largest(layers);
        if limits.blocks == 0 || !Parts::has_room(limits.words, largest.words) {
            return Err("less room than one block takes");
        }
        if limits.blocks >= LOST || largest.pieces.max(largest.below) >= BELOW {
            return Err("more than can be counted");
        }
        if Self::memory(layers, limits) > limits.memory.min(isize::MAX as usize) as u64 {
            return Err("more memory than it may take");
        }
        let blocks = limits.blocks as usize;
        let mut links = Vec::with_capacity(layers.len() + blocks * largest.below as usize);
        links.extend(layers.iter().map(|layer| {
            // (One that nobody here can read stays away, and the others do not.)
            Link::new(*layer.first().place, if layer.is_known() { NONE } else { LOST })
        }));
        let mut orders = Vec::with_capacity(limits.orders as usize);
        let store = STORES.fetch_add(1, Ordering::Relaxed);
        // (Where no layer is there is nothing below a slot, and nothing to order.)
        if let Some(layer) = layers.first() {
            let place = *layer.first().place;
            links.resize(layers.len() + blocks * largest.below as usize, Link::new(place, NONE));
            orders.extend((0..limits.orders).map(|number| Order {
                store,
                number,
                layer: *layer,
                place,
                is_first: true,
                bytes: vec![0; largest.bytes as usize],
                tree: Vec::with_capacity(largest.pieces as usize),
                places: Vec::with_capacity(largest.below as usize),
                words: Vec::with_capacity(largest.words as usize),
                state: State::Unread,
                slot: NONE,
            }));
        }
        Ok(Self {
            number: store,
            layers: layers.to_vec(),
            largest,
            slots: vec![None; blocks],
            free: limits.blocks,
            tree: vec![0; blocks * largest.pieces as usize],
            links,
            words: Parts::new(limits.words),
            orders,
            view: 1,
            since: 1,
        })
    }

    /// Which one it is: no other has the same number, and none has 0.
    pub fn number(&self) -> u64 {
        self.number
    }

    /// The block in a slot, if it is there.
    fn there(&self, slot: u32) -> Option<&Held> {
        self.slots.get(slot as usize)?.as_ref().filter(|held| held.order == HERE)
    }

    /// The first of the links to what is below a slot.
    fn below(&self, slot: u32) -> usize {
        self.layers.len() + slot as usize * self.largest.below as usize
    }

    /// All links that lead to a block: to the first of every layer, and to those below the ones that are
    /// there. (They are few. All that there could be are a hundred times as many over a city.)
    fn links(&self) -> impl Iterator<Item = (usize, &Link)> {
        let below = self.slots.iter().zip(0..).filter_map(|(held, slot)| {
            let link = held.as_ref().filter(|held| held.order == HERE)?.link;
            Some((self.below(slot), self.links[link].place.extent().below as usize))
        });
        let all = once((0, self.layers.len())).chain(below);
        all.flat_map(|(first, n)| (first..).zip(&self.links[first..first + n]))
    }

    /// The slot that a link is below. (The first ones are below none.)
    fn above(&self, link: usize) -> Option<usize> {
        link.checked_sub(self.layers.len()).map(|link| link / self.largest.below as usize)
    }

    /// How much a block matters. 0: nobody wants it.
    fn matters(&self, link: &Link) -> u64 {
        let (view, matters) = link.wanted.get();
        if view == self.view { matters } else { 0 }
    }

    /// Whether the block behind a link is there.
    fn finer(&self, link: usize) -> Finer {
        match self.links[link].slot {
            LOST => Finer::Refused,
            slot if self.there(slot).is_some() => Finer::Here,
            _ => Finer::Missing,
        }
    }

    /// What [`Store::tree`] says of a piece of a block that is there.
    fn quarters(&self, slot: u32, piece: u32) -> u32 {
        self.tree[slot as usize * self.largest.pieces as usize + piece as usize]
    }

    /// Which of the links leads from there to a block below ([`BELOW`]).
    fn link_below(&self, slot: u32, quarters: u32) -> usize {
        self.below(slot) + (quarters & !BELOW) as usize
    }

    /// A piece of a block that is there, and whether there are quarters of it.
    fn found(&self, slot: u32, piece: u32, level: u8) -> Found {
        let finer = match self.quarters(slot, piece) {
            0 => Finer::Nothing,
            quarters @ BELOW.. => self.finer(self.link_below(slot, quarters)),
            _ => Finer::Here,
        };
        Found { slot, piece, level, finer }
    }

    /// The finest that is there of a tile. If not even the first block of its layer is, it says why.
    ///
    /// What was found can be drawn even after [`Store::next`] has given it up: its slot has nothing else
    /// until another block has arrived there.
    pub fn find(&self, layer: usize, tile: Tile) -> Result<Found, Finer> {
        let is_one = tile.face < FACES && tile.level < MAX_LEVELS && (tile.x | tile.y) >> tile.level == 0;
        if layer >= self.layers.len() || !is_one {
            return Err(Finer::Nothing);
        }
        let slot = self.links[layer].slot;
        if self.there(slot).is_none() {
            return Err(self.finer(layer));
        }
        let quarters = (0..tile.level).rev().map(|to| (tile.y >> to & 1) << 1 | tile.x >> to & 1);
        Ok(quarters.fold(self.found(slot, tile.face.into(), 0), |found, i| self.quarter(found, i)))
    }

    /// What is there of a quarter of a tile (as in [`Tile::quarter`]), if this was found of the tile itself. It is
    /// the same as [`Store::find`] says, in one step. If nothing finer is there it is what was found.
    #[inline(never)]
    pub fn quarter(&self, found: Found, i: u32) -> Found {
        if found.finer != Finer::Here {
            return found;
        }
        let (slot, first) = match self.quarters(found.slot, found.piece) {
            quarters @ BELOW.. => (self.links[self.link_below(found.slot, quarters)].slot, 0),
            quarters => (found.slot, quarters),
        };
        self.found(slot, first + i, found.level + 1)
    }

    /// Another view: nobody wants anything yet.
    pub fn begin(&mut self) {
        self.again();
        self.since = self.view;
    }

    /// The same view once more, of which nobody wants anything yet either. What came for it and had to go
    /// again does not come back for as long as it stays the same. So whoever stands still comes to rest, whatever
    /// they say how much something matters.
    pub fn again(&mut self) {
        self.view += 1;
    }

    /// The same as [`Store::find`], and a view wants this tile. `weight` is how much of the picture it is,
    /// in whatever unit. (For a weight of 0 nothing is read, but what is there stays longer.)
    ///
    /// A block matters as much as all tiles together that are wanted from it, or from one below it: so
    /// much of the picture would not be as it should be if it were not there. No block matters more than
    /// the one above it.
    pub fn want(&self, layer: usize, tile: Tile, weight: u32) -> Result<Found, Finer> {
        let found = self.find(layer, tile);
        if found != Err(Finer::Nothing) {
            self.want_found(layer, found.ok(), tile.level, weight);
        }
        found
    }

    /// The same for one who knows what was found of a tile of this level since the view began. (`None`: not even
    /// the first block of the layer is there.)
    #[inline(never)]
    pub fn want_found(&self, layer: usize, found: Option<Found>, level: u8, weight: u32) {
        let link_to = |slot: u32| self.slots[slot as usize].as_ref().map(|held| held.link);
        // From the block that is missing, or that has what was found, up to the first of the layer.
        let mut next = match found {
            None => Some(layer),
            Some(Found { slot, piece, level: there, finer: Finer::Missing | Finer::Refused }) if there < level => {
                Some(self.link_below(slot, self.quarters(slot, piece)))
            }
            Some(found) => link_to(found.slot),
        };
        while let Some(link) = next {
            let wanted = &self.links[link];
            wanted.wanted.set((self.view, self.matters(wanted).saturating_add(weight.into())));
            next = self.above(link).and_then(|slot| link_to(slot as u32));
        }
    }

    /// Whether there is room for a block, or would be without those that matter less than `than`. None of
    /// them matters less than `least`.
    #[inline(never)]
    fn has_room(&self, block: &Extent, than: u64, least: u64) -> bool {
        let (mut slots, mut parts) = (self.free, self.words.free());
        // (Else none would go. Where many are wanted that have no room this saves most of the time.)
        if than > least {
            for held in self.slots.iter().flatten() {
                let link = &self.links[held.link];
                if self.matters(link) < than {
                    slots += 1;
                    parts += Parts::of(link.place.extent().words);
                }
            }
        }
        slots > 0 && parts >= Parts::of(block.words)
    }

    /// Whether one that is wanted could be ordered. Others go for it if they matter less than half as much. (If it
    /// was ordered before in this view it had to go for another one.)
    fn could_come(&self, link: &Link, least: u64) -> bool {
        let was_there = (self.since..self.view).contains(&link.ordered);
        !was_there && self.has_room(&link.place.extent(), self.matters(link).div_ceil(2), least)
    }

    /// An order for a block that is wanted and neither there nor on its way: for the one that matters most
    /// of those for which there is room, or can be made. For that blocks are given up that have none below
    /// them. First those that nobody wants, beginning with the one that has not been wanted for longest,
    /// then those that matter less than half as much. `dropped` gets their slots.
    ///
    /// It is to be asked until there is `None`: then nothing more is to be read, or as many orders as may
    /// be are out ([`Store::counts`] says which). What is below a block that has arrived is wanted from the
    /// next view on.
    pub fn next(&mut self, mut dropped: impl FnMut(u32)) -> Option<Order> {
        if self.orders.is_empty() {
            return None;
        }
        let least = self.least().map_or(0, |(matters, ..)| matters);
        let mut best = None;
        for (i, link) in self.links().filter(|(_, link)| link.slot == NONE) {
            // (Those that matter as much as each other in the order of the file.)
            let this = (self.matters(link), Reverse(link.place.range().start));
            let most = best.is_none_or(|(best, _)| this > best);
            if this.0 > 0 && most && self.could_come(link, least) {
                best = Some((this, i));
            }
        }
        let (_, link) = best?;
        let place = self.links[link].place;
        while !self.has_room(&place.extent(), 0, 0) {
            let (.., slot) = self.least()?;
            self.give_up(slot);
            dropped(slot);
        }
        let slot = self.slots.iter().position(Option::is_none)? as u32;
        let mut order = self.orders.pop()?;
        order.words.clear();
        let above = self.above(link).and_then(|slot| self.slots[slot].as_mut());
        order.is_first = above.is_none();
        let layer = match above {
            None => link as u32,
            Some(held) => {
                held.below += 1;
                self.words.read(held.words, place.words(), &mut order.words);
                held.layer
            }
        };
        (order.layer, order.place, order.slot) = (self.layers[layer as usize], place, slot);
        order.state = State::Unread;
        self.slots[slot as usize] = Some(Held { layer, order: order.number, words: 0, below: 0, link });
        (self.links[link].slot, self.links[link].ordered) = (slot, self.view);
        self.free -= 1;
        self.words.promise(place.extent().words);
        Some(order)
    }

    /// The first that is given up: how much it matters, when it was wanted last, and its slot.
    fn least(&self) -> Option<(u64, u64, u32)> {
        let ends = self.slots.iter().zip(0..).filter_map(|(held, slot)| {
            let link = &self.links[held.as_ref().filter(|held| held.below == 0)?.link];
            Some((self.matters(link), link.wanted.get().0, slot))
        });
        ends.min()
    }

    /// Takes a block that has none below it out of its slot.
    fn give_up(&mut self, slot: u32) {
        let Some(gone) = self.slots[slot as usize].take() else { return };
        self.free += 1;
        let link = &mut self.links[gone.link];
        link.slot = NONE;
        self.words.take_back((gone.order == HERE).then_some(gone.words), link.place.extent().words);
        if let Some(above) = self.above(gone.link).and_then(|slot| self.slots[slot].as_mut()) {
            above.below -= 1;
        }
    }

    /// Whether the block of an order that comes back unpacked still has its slot: [`Store::arrived`] would say so.
    pub fn expects(&self, order: &Order) -> bool {
        let held = || self.slots[order.slot as usize].is_some_and(|held| held.order == order.number);
        order.store == self.number && order.state == State::Unpacked && held()
    }

    /// An order comes back from where it was unpacked. If its block is there now, this says in which slot.
    /// It is not if the block was given up on its way, if nobody has unpacked it, or if it was refused.
    ///
    /// The store has what it needs then. But what was made of the pieces may be in a place that belongs to
    /// the order ([`Order::number`]), and may have to stay there until a GPU has copied it. After that, or
    /// at once if nothing has arrived, the order goes to [`Store::give_back`].
    pub fn arrived(&mut self, order: &mut Order) -> Option<u32> {
        if order.store != self.number || order.state != State::Unpacked {
            return None;
        }
        let slot = order.slot;
        let held = self.slots[slot as usize].as_mut().filter(|held| held.order == order.number)?;
        (held.order, held.words) = (HERE, self.words.put(&order.words));
        order.state = State::Arrived;
        let tree = slot as usize * self.largest.pieces as usize;
        self.tree[tree..][..order.tree.len()].copy_from_slice(&order.tree);
        let below = self.below(slot);
        for (link, place) in self.links[below..].iter_mut().zip(&order.places) {
            *link = Link::new(*place, NONE);
        }
        Some(slot)
    }

    /// Takes an order back, to use it again. If its block has not arrived it is as if it had never been
    /// ordered. But one that was refused is not ordered again: not while the one above it is there, and the
    /// first of a layer never, unless [`Store::try_again`] says so.
    ///
    /// (An order of another store goes nowhere. One that never comes back is missing from then on, and its
    /// block counts as on its way until it has to go.)
    pub fn give_back(&mut self, order: Order) {
        if order.store != self.number {
            return;
        }
        if let Some(held) = self.slots[order.slot as usize].filter(|held| held.order == order.number) {
            self.give_up(order.slot);
            let link = &mut self.links[held.link];
            (link.slot, link.ordered) = (if order.state == State::Refused { LOST } else { NONE }, 0);
        }
        self.orders.push(order);
    }

    /// What was refused may be ordered again: a while has passed, or there is a net again.
    pub fn try_again(&mut self) {
        for (i, link) in self.links.iter_mut().enumerate().filter(|(_, link)| link.slot == LOST) {
            // (Nobody has refused a layer that cannot be read here, and it will never be.)
            if self.layers.get(i).is_none_or(Layer::is_known) {
                link.slot = NONE;
            }
        }
    }

    /// Exact numbers, as things are now. Something is still to come while there are any on their way or
    /// waiting. If not, what is missing in the picture has no room or was refused.
    pub fn counts(&self) -> Counts {
        let on_their_way = self.slots.iter().flatten().filter(|held| held.order != HERE).count() as u32;
        let there = self.slots.len() as u32 - self.free - on_their_way;
        let mut counts = Counts { there, on_their_way, ..Counts::default() };
        let least = self.least().map_or(0, |(matters, ..)| matters);
        for (i, link) in self.links() {
            match link.slot {
                LOST if self.layers.get(i).is_none_or(Layer::is_known) => counts.refused += 1,
                NONE if self.matters(link) == 0 => {}
                NONE if self.could_come(link, least) => counts.waiting += 1,
                NONE => counts.without_room += 1,
                _ => {}
            }
        }
        counts
    }
}

/// What has been done with an order.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Unread,
    Unpacked,
    Refused,
    Arrived,
}

/// A block that has to be read, with memory for its bytes. Nothing of the [`Store`] is needed for that.
pub struct Order {
    /// The number of its store, and which one it is of those that this one has.
    store: u64,
    number: u32,
    layer: Layer,
    place: Place,
    is_first: bool,
    bytes: Vec<u8>,
    /// What comes of it into the lists of the store.
    tree: Vec<u32>,
    places: Vec<Place>,
    /// Until it is unpacked those of the piece above it.
    words: Vec<Corner>,
    state: State,
    slot: u32,
}

impl Order {
    /// No two that are out have the same number, and all are less than [`Limits::orders`]. So there can be
    /// a place for each of them where what is made of its pieces waits until it is copied.
    pub fn number(&self) -> u32 {
        self.number
    }

    /// The slot that the block will have.
    pub fn slot(&self) -> u32 {
        self.slot
    }

    pub fn layer(&self) -> &Layer {
        &self.layer
    }

    /// Which bytes of the file it is, and how much is in it.
    pub fn place(&self) -> &Place {
        &self.place
    }

    /// Where to put them.
    pub fn bytes(&mut self) -> &mut [u8] {
        &mut self.bytes[..self.place.extent().bytes as usize]
    }

    /// Reads what they say, once: after that there is nothing any more. `room` is for any block of the
    /// layers that the store has.
    pub fn unpack<'r>(&mut self, room: &'r mut Room) -> Result<Content<'r>, Refused> {
        if self.state != State::Unread {
            return Err(Refused { at: 0, why: Why::Missing });
        }
        self.state = State::Refused;
        let block = Block { layer: &self.layer, place: &self.place, above: (!self.is_first).then_some(&self.words) };
        let (content, below) = block.read(&self.bytes[..block.extent().bytes as usize], room)?;
        // The blocks below are in the order of the pieces above them.
        let mut blocks = below.blocks(&self.layer).map(|block| block.tile()).zip(BELOW..).peekable();
        self.tree.clear();
        for i in 0..self.place.extent().pieces as usize {
            let (tile, first) = match content {
                Content::Areas(all) => (all.pieces()[i].tile, all.pieces()[i].quarters()),
                Content::Lines(all) => (all.pieces()[i].tile, all.pieces()[i].quarters()),
            };
            let below = blocks.next_if(|(above, _)| *above == Some(tile)).map_or(0, |(_, below)| below);
            self.tree.push(first.map_or(below, |first| first as u32));
        }
        self.places.clone_from(&below.places);
        self.words.clone_from(&below.words);
        self.state = State::Unpacked;
        Ok(content)
    }

    /// Of every piece of what was unpacked: 0 if it has no quarters, neither in this block nor in one below it.
    pub fn quarters(&self) -> &[u32] {
        &self.tree
    }

    /// It cannot be had: its bytes could not be read, or what is in it does not fit where it should go.
    /// (Nobody has to say so after [`Order::unpack`] has refused it.)
    pub fn refuse(&mut self) {
        self.state = State::Refused;
    }
}
