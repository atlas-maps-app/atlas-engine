//! Land and lines of a world that is far larger than memory (`docs/parts/store.md`): what is drawn of the
//! blocks of a file that are there, and which are read next.
//!
//! [`Blocks`] has a [`Store`], which knows where the blocks are, and for each block a list of what its pieces
//! have. The corners themselves are where the GPU reads them, in slots of the same size, one for each block
//! that is there ([`Corners::SLOT_WORDS`]).
//!
//! For every picture [`Blocks::emit`] chooses the tiles, adds to the frame what is there of them, and wants what
//! is missing. For that [`Blocks::to_read`] has a [`Job`]. It goes to where files are read, gets its bytes there,
//! and makes corners of them, for which it needs nothing of what is here: so that can be another thread. When it
//! comes back ([`Blocks::arrived`]) it waits until its corners can be copied to their slot ([`Blocks::put`]).
//! From then on they are drawn.
//!
//! What is drawn, and how, is the same as for land that is in memory as a whole ([`crate::Land`]).

use crate::choice::There;
use crate::fans::Fans;
use crate::lines::{self, Begin};
use crate::pieces::{KINDS, List, Lists, Made, OTHERS, Piece, feature_of, line_of, parts_of};
use crate::size::SLOT;
use crate::{Content, Corners, LAYERS, Unfit, bit, fixed, line_bit};
use alloc::{vec, vec::Vec};
use atlas_frame::{Features, Frame, Layer, Line, TileDraw, View};
use atlas_gate::{Refused, Room, Why};
use atlas_geo::cube::{FACES, Tile};
use atlas_geo::mosaic::MAX_LEVELS;
use atlas_math::DVec3;
use atlas_store::{Order, Store};
use core::ops::Range;

pub use atlas_store::{Counts, Limits};

/// The parts that are areas.
const AREAS: u8 = (1 << LAYERS) - 1;

/// The names of all that there can be in a file. (No file has roads yet, which come after these.)
const NAMES: [&str; KINDS - 1] = ["land", "lakes", "ice", "rivers", "borders"];

/// So many of everything there are in a [`List`] at most.
#[derive(Clone, Copy)]
struct Most {
    pieces: usize,
    contents: usize,
    begins: usize,
}

impl Most {
    /// For any block of these layers.
    fn of(layers: &[atlas_gate::Layer]) -> Self {
        let mut most = Self { pieces: 0, contents: 0, begins: 0 };
        for layer in layers {
            let (pieces, strokes) = (layer.largest.pieces as usize, layer.largest.chains as usize);
            // Lines of a piece have two contents, if some are dashes, and each has at least one stroke. It has as
            // many beginnings as ranks, which are not more than its strokes, and one for its end.
            let (contents, begins) = match layer.kind {
                atlas_gate::Layer::LINES => (pieces.saturating_mul(2).min(strokes), strokes.saturating_mul(2)),
                _ => (pieces, 0),
            };
            most = Self { pieces: most.pieces.max(pieces), contents: most.contents.max(contents), begins: most.begins.max(begins) };
        }
        most
    }

    fn list(&self) -> List {
        List {
            pieces: Vec::with_capacity(self.pieces),
            contents: Vec::with_capacity(self.contents),
            begins: Vec::with_capacity(self.begins),
        }
    }

    fn bytes(&self) -> u64 {
        let all = [(self.pieces, size_of::<Piece>()), (self.contents, size_of::<Content>()), (self.begins, size_of::<Begin>())];
        all.iter().fold(size_of::<List>() as u64, |all, (n, one)| all.saturating_add(*n as u64 * *one as u64))
    }
}

/// What a thread needs to make corners of blocks, one after the other. Once it has seen the largest it takes no
/// more memory.
pub struct Tools {
    room: Room,
    fans: Fans,
}

/// A block that has to be read, with memory for its bytes and for what is made of them.
pub struct Job {
    /// Whose it is.
    id: u64,
    order: Order,
    made: Made,
}

impl Job {
    /// Which bytes it is, counted from the first one of the head of the file.
    pub fn range(&self) -> Range<u64> {
        self.order.place().range()
    }

    /// Where to put them.
    pub fn bytes(&mut self) -> &mut [u8] {
        self.order.bytes()
    }

    /// Makes corners of what they say, once. What is refused here, for whatever reason, is not asked for again
    /// until somebody says so ([`Blocks::try_again`]).
    pub fn make(&mut self, tools: &mut Tools) -> Result<(), Refused> {
        let content = self.order.unpack(&mut tools.room)?;
        let Made { words, list } = &mut self.made;
        words.clear();
        list.pieces.clear();
        list.contents.clear();
        list.begins.clear();
        // (Nothing else is ever wanted.)
        let name = self.order.layer().name();
        let kind = NAMES.iter().position(|one| *one == name).unwrap_or(0);
        let made = self.made.of(kind, content, self.order.quarters(), SLOT, &mut tools.fans);
        made.map_err(|why| {
            self.order.refuse();
            Refused { at: 0, why: Why::Malformed(why) }
        })
    }

    /// Its bytes cannot be had.
    pub fn refuse(&mut self) {
        self.order.refuse();
    }
}

/// Those of the layers that can be drawn, and which of them each kind is.
fn named(layers: &[atlas_gate::Layer]) -> (Vec<atlas_gate::Layer>, [Option<usize>; KINDS]) {
    let (mut own, mut kinds) = (Vec::with_capacity(KINDS), [None; KINDS]);
    for (kind, name) in kinds.iter_mut().zip(NAMES) {
        if let Some(layer) = layers.iter().find(|layer| layer.name() == name && layer.is_known()) {
            *kind = Some(own.len());
            own.push(*layer);
        }
    }
    (own, kinds)
}

fn memory(layers: &[atlas_gate::Layer], limits: &Limits) -> u64 {
    let (layer, list) = (size_of::<atlas_gate::Layer>() as u64, Most::of(layers).bytes());
    let made = (size_of::<Job>() + size_of::<Option<Made>>() + 4 * SLOT) as u64;
    let slots = list.saturating_add(size_of::<u64>() as u64).saturating_mul(limits.blocks.into());
    let orders = list.saturating_add(made).saturating_mul(limits.orders.into());
    let own = KINDS as u64 * layer + MAX_LEVELS as u64 * size_of::<(u32, u32)>() as u64;
    Store::memory(layers, limits).saturating_add(own).saturating_add(slots).saturating_add(orders)
}

/// See the head of this file.
pub struct Blocks {
    /// It knows only the layers that can be drawn.
    store: Store,
    layers: Vec<atlas_gate::Layer>,
    lists: Lists,
    /// The last picture that drew from each slot, and how many there have been.
    drawn: Vec<u64>,
    pictures: u64,
    /// The view of the last, without the Sun, and what was on.
    last: Option<(View, Features)>,
    /// By the number of an order: of those that are not out.
    made: Vec<Option<Made>>,
    /// Jobs that have come back, and are not in their slot yet.
    done: Vec<Job>,
}

impl Blocks {
    /// Of all layers in a file those that can be drawn, by what they are called. (Nobody has to know the others.)
    /// Nothing of them is there yet.
    ///
    /// The [`Corners`] are what is there before any block, and room for as many as there may be.
    pub fn new(layers: &[atlas_gate::Layer], limits: &Limits) -> Result<(Self, Corners), Unfit> {
        let unfit = |kind: usize, why| Err(Unfit { part: feature_of(kind), why });
        const LAND: usize = Layer::Land as usize;
        let (layers, kinds) = named(layers);
        let Some(levels) = kinds[LAND].map(|land| layers[land].levels) else { return unfit(LAND, "a file without land") };
        // A face that is turned away is never drawn as a whole.
        if levels < 2 {
            return unfit(LAND, "land of one level only");
        }
        let mut parts = 0;
        for (kind, layer) in kinds.iter().enumerate() {
            let Some(layer) = layer.map(|layer| &layers[layer]) else { continue };
            if (layer.kind == atlas_gate::Layer::LINES) != line_of(kind).is_some() {
                return unfit(kind, OTHERS);
            }
            if layer.levels != levels {
                return unfit(kind, "layers that do not have the same levels");
            }
            parts |= parts_of(kind);
        }
        let ((mut words, full), slots) = (fixed(levels), limits.blocks as usize);
        // (The number of a vertex has 32 bits, and there are three for each word.)
        if (u64::from(limits.blocks) + 1) * Corners::SLOT_WORDS as u64 > u64::from(u32::MAX / 3) {
            return unfit(LAND, "more than can be counted");
        }
        if memory(&layers, limits) > limits.memory as u64 {
            return unfit(LAND, "more memory than it may take");
        }
        let store = match Store::new(&layers, limits) {
            Ok(store) => store,
            Err(why) => return unfit(LAND, why),
        };
        let (most, id) = (Most::of(&layers), store.number());
        let has_line = Line::ALL.map(|line| parts & line_bit(line) != 0);
        if has_line.contains(&true) {
            // As in all of the land behind its last line: where none is in sight yet the engine draws from there.
            words.push(lines::word(lines::BEGINS, [0, 0]));
        }
        let (from, apart) = (words.len() as u32, Corners::SLOT_WORDS as u32);
        let lists = (0..slots).map(|_| most.list()).collect();
        let blocks = Self {
            layers,
            lists: Lists { levels, parts, id, full, kinds, lists, quarters: Vec::new(), from, apart },
            drawn: vec![0; slots],
            pictures: 0,
            last: None,
            made: (0..limits.orders).map(|_| Some(Made { words: Vec::with_capacity(SLOT), list: most.list() })).collect(),
            done: Vec::with_capacity(limits.orders as usize),
            store,
        };
        Ok((blocks, Corners { words, id, has_ice: parts & bit(Layer::Ice) != 0, has_line, slots }))
    }

    /// How much memory that takes, without the corners, and without [`Tools`].
    pub fn memory(layers: &[atlas_gate::Layer], limits: &Limits) -> u64 {
        memory(&named(layers).0, limits)
    }

    /// What a thread needs for these blocks. To unpack one it may take so many bytes of memory at most
    /// ([`Room::of`]).
    pub fn tools(&self, limit: usize) -> Result<Tools, Refused> {
        Ok(Tools { room: Room::of(&self.layers, limit)?, fans: Fans::default() })
    }

    /// Adds what is there of those layers and lines that are on, and in the picture. Whether there is any. Wants
    /// what is missing in it. Never allocates.
    ///
    /// The tiles are those that the view asks for, whatever is there. Where something finer of a layer is
    /// missing the finest is drawn that is there of it, and the others are not coarser for that.
    /// Once the first blocks have been read there is no place where nothing is drawn of a layer that has something there.
    #[inline(never)]
    pub fn emit(&mut self, frame: &mut Frame, view: &View, features: Features) -> bool {
        self.pictures += 1;
        // (The Sun moves on, and nobody has to read anything for that.)
        let last = (View { sun_dir: DVec3::ZERO, sun_illuminance: 0.0, exposure: 0.0, ..*view }, features);
        if self.last.replace(last) == Some(last) {
            self.store.again()
        } else {
            self.store.begin()
        }
        let there = There { lists: &self.lists, store: Some(&self.store) };
        let Some(eye) = there.eye(view, frame.share(), features) else { return false };
        // The faces of every layer that is on matter more than anything else, and of areas their quarters: some faces cannot
        // be drawn as a whole. They are read first, and stay. So wherever somebody looks next there is something of everything.
        for face in (0..FACES).map(Tile::whole) {
            for (tile, parts) in [(face, !AREAS), (face.quarter(0), AREAS)] {
                there.want_of(eye.parts & parts, tile, there.here(tile), u32::MAX);
            }
        }
        let is_any = there.draw(frame, &eye);
        let mut is_drawn = |tiles: &[TileDraw]| {
            for word in tiles.iter().filter_map(|tile| tile.first.checked_sub(self.lists.from)) {
                self.drawn[word as usize / Corners::SLOT_WORDS] = self.pictures;
            }
        };
        Layer::ALL.into_iter().for_each(|layer| is_drawn(frame.tiles_of(layer)));
        Line::ALL.into_iter().for_each(|line| is_drawn(frame.lines_of(line)));
        is_any
    }

    /// The next block to read: of those that the last picture wanted, and for which there is room or can be made,
    /// the one that most of it is waiting for. To be asked until there is `None`.
    pub fn to_read(&mut self) -> Option<Job> {
        let order = self.store.next(|_| {})?;
        // (There is one for every order.)
        let made = self.made[order.number() as usize].take()?;
        Some(Job { id: self.lists.id, order, made })
    }

    /// A job comes back, whatever has become of it.
    pub fn arrived(&mut self, job: Job) {
        // (Not one of a land that is gone.)
        if job.id == self.lists.id {
            self.done.push(job);
        }
    }

    /// Has the corners of all blocks that have arrived copied to where the GPU reads them. `copy` gets the number of
    /// a slot and its words, and says whether they are there now. If not they wait. So do those of whose slot the
    /// last picture still shows what was there before.
    pub fn put<E>(&mut self, mut copy: impl FnMut(u32, &[u32]) -> Result<bool, E>) -> Result<(), E> {
        let mut i = 0;
        while let Some(job) = self.done.get_mut(i) {
            if self.store.expects(&job.order) {
                let slot = job.order.slot();
                if self.drawn[slot as usize] == self.pictures || !copy(slot, &job.made.words)? {
                    i += 1;
                    continue;
                }
                core::mem::swap(&mut self.lists.lists[slot as usize], &mut job.made.list);
                self.store.arrived(&mut job.order);
            }
            let Job { order, made, .. } = self.done.swap_remove(i);
            self.made[order.number() as usize] = Some(made);
            self.store.give_back(order);
        }
        Ok(())
    }

    /// What was refused may be asked for again: a while has passed, or the file is there again.
    pub fn try_again(&mut self) {
        self.store.try_again();
    }

    /// Whether there is anything of a layer in the file.
    pub fn has(&self, layer: Layer) -> bool {
        self.lists.parts & bit(layer) != 0
    }

    /// The same for lines.
    pub fn has_line(&self, line: Line) -> bool {
        self.lists.parts & line_bit(line) != 0
    }

    /// These parts, less those on the ground that there are no data for.
    pub fn less_what_is_missing(&self, features: Features) -> Features {
        self.lists.less_what_is_missing(features)
    }

    /// How many blocks there are, and how many are still to come. If none is on its way, and none is waiting, the
    /// last picture is as good as it gets.
    pub fn counts(&self) -> Counts {
        self.store.counts()
    }
}
