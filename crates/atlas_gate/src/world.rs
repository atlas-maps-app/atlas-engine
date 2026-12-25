//! The Earth in one file, of which only those blocks are read that somebody needs.
//! `assembler/src/world.rs` writes it.
//!
//! ```text
//! file    "WORLD", 0, 0, 1 (the version)                      8 bytes
//!         what it is about: zeros, for the whole Earth        10 bytes
//!         how long it is                                      u64
//!         how many layers                                     1 byte
//!         every layer, in the order of their names
//!         CRC-32 of all bytes before                          u32
//!         blocks
//! layer   its name: 1 to 8 small letters, and then zeros      8 bytes
//!         what it consists of: 1 areas, 2 lines               1 byte
//!         the version of that: 1                              1 byte
//!         levels                                              1 byte
//!         extent: of each number the largest that a block has
//!         place of its first block
//! extent  bytes, pieces, chains, corners, blocks below, and
//!         words of the pieces above those                     6 u32
//! place   where a block begins                                u64
//!         its sum                                             u32
//!         its extent
//! block   place of every block below it
//!         how long the codes are                              122 bytes
//!         bits: every piece; zeros up to a whole byte
//!         zeros                                               8 bytes
//! ```
//!
//! All before the blocks is the head, and has 4096 bytes at most. A `u32` or `u64` has its lowest byte
//! first. Where behind that a block stands does not matter, so a file can be brought up to date by adding
//! to it. (None can lead back to itself: the blocks below it are of a later level, and there are 16 at
//! most.)
//!
//! **Everything is counted from the first byte of the head.** So the same bytes can stand inside of
//! another file, and whoever reads them there adds where they begin.
//!
//! A file may be about a part of the Earth one day. There is room to name a tile: one more than its level,
//! and its face, 1 byte each, then its x and its y, as `u32`. Nothing here can read or write that yet, and
//! whoever tries is told so.
//!
//! Whoever does not know what a layer consists of, or not in this version, passes over it. For that
//! this holds for all there will ever be: how a layer is written in the head, that its first block
//! lies between that and the end, and that no block has more of anything than the largest. How many
//! levels there may be, and what the numbers of an extent mean, holds for these two only. Areas or
//! lines in more than 16 levels are another version.
//!
//! The sum of a block is its CRC-32 xor a number that says where it belongs. It fits elsewhere only
//! by chance, in one of 2^32 places. The number is the upper half of an n of 64 bits, which begins
//! with 0 and becomes (n, rotated left by 23 bits, xor k) * 0x9e3779b97f4a7c15 for each of these k:
//! the name of the layer, as 2 `u32`; and, but for the first block of a layer, the level, face, x and
//! y of the block's tile, and the words of the piece above: of each of its chains the rank (0 for an
//! outline), how many corners it has, and every one of them as x + 65536 * y.
//!
//! # A block
//!
//! It is a [`Mosaic`] or [`Strokes`] of one tile, or of the whole Earth. In both a piece has chains
//! of corners: outlines, or lines, which have ranks as well. That of a dash is 64 more here than it is
//! there. The pieces stand in the order of these types: first the four quarters of the block's tile, or
//! the six faces, then the quarters of those that have them here. Others have theirs in a block below
//! this one, of which they are the piece above. The places of these blocks are in the order of the
//! pieces.
//!
//! Bits are read from the highest of a byte to its lowest. They are of three kinds:
//!
//! ```text
//! symbol(table)   one of a few, by a code of 1 to 9 bits
//! even(n)         one of n that are as likely as each other. With k the whole part of log2(n) and
//!                 s = 2 * 2^k - n: the first s have k bits, the others are s more, in k + 1 bits
//! number(table)   symbol(table) says how many bits it has, none if it is 0. The highest of them is
//!                 one and is left out, the others follow
//! ```
//!
//! The codes of a table follow from how long they are: they are given out from the shortest to the
//! longest, and in the order of their symbols where they are as long as each other. Each is the
//! lowest that does not begin with one that is given out already. A symbol of length 0 does not
//! occur. At the end no code is left. The lengths have 4 bits each, table by table, the first of
//! two in the lower half of a byte. These are the tables, how many of each kind, and how many
//! symbols they have:
//!
//! ```text
//! KIND 12   CHAIN 4   RANK 8   FREE 4   LAST 38   ON 2 x 38   SIZE 5 x 14   TURN 2 x 16
//! ```
//!
//! # A piece
//!
//! ```text
//! piece   symbol(KIND): 0 nothing is in it, 1 all, 2 or 3 a part of it, without its corner or with
//!         it (Cover::Part); of lines 0 none, 2 some. 4 more if its quarters are in this block, 8
//!         more if they are in one below it
//!         if it is a part, or has lines, its chains. symbol(CHAIN) before each says
//!         0  it follows the next way, and has the rank of that
//!         1  none follows the next way. (It is not a chain that comes now, but another of these)
//!         2  it follows none. If it is a line, number(RANK): how much higher its rank is than that
//!            of the chain before it, or than 0
//!         3  there are no more, and all ways have been spoken of
//! ```
//!
//! **Ways** are what the piece above, whose quarter this is, says already, in this block or in the
//! one above it. (Only the faces have none.) Its chains are looked at as this tile sees them: twice
//! as many steps from its lower left corner. A way begins with every corner that lies in this tile,
//! or on its border, if it is the first of its chain or the one before it does not, and goes on to
//! the end of the chain. (A closed chain has no first corner. If the one that is written first lies
//! in this tile, and another does not, it is looked at from the last that does not.) Ways come chain
//! by chain in the order of their beginnings. If a chain has followed one, the next begins behind
//! that beginning, and not before the first corner that has not been spoken of.
//!
//! # A corner
//!
//! What comes next in a chain is a symbol. `last` is the corner before, `next` the first of the way
//! that has not been spoken of:
//!
//! ```text
//! 0         a step from last
//! 1         the end. Not if last is the first corner once more
//! 2         the first corner once more, and the end
//! 3         next is gone. After that comes another 3, or one of 4 to 12, from the same table
//! 4 to 12   next, moved by (symbol - 4) / 3 - 1 to the right and by (symbol - 4) % 3 - 1 up
//! 13 to 37  a corner between last and next. Let next be `long` away along the axis along which it
//!           is farther (or both: to the right), and `d` along the other. The corner is
//!           u = even(long - 1) + 1 away in the same direction, and along the other axis symbol - 25
//!           more than d * u / long, rounded to the nearest, or to the larger of two as near
//! ```
//!
//! Before the first corner `last` is the one of its chain before the way, or `next` if there is
//! none. A chain that follows no way begins with a step, which no symbol announces: from the end of
//! the chain before, or from the middle of the tile. The table of a symbol is
//!
//! ```text
//! LAST   after a corner on the border of the tile, but for the first of a chain; along a way also if
//!        no next is left, or only the end of a closed chain, which is its beginning
//! FREE   elsewhere in a chain that follows no way
//! ON     elsewhere along a way: the second at the beginning and after 4 to 12, else the first
//!
//! step   size = number(SIZE): how far it goes along the axis along which it is longer. The table is
//!        the fifth for the first corner of a chain that follows no way, and the first where the
//!        chain has fewer than two corners; else the step before counts: the second is for one of a
//!        size of 1 to 7, the third for 8 to 31, the fourth for more
//!        if it is not 0: symbol(TURN), even(n): which of the steps of this size
//! ```
//!
//! No size is above 8191. That is enough in a tile, but the corner before a way can be 8192 away
//! from the first of a chain: one like that cannot follow it.
//!
//! The steps of one size end on a square. They are numbered from its lower right corner on, against
//! the clock, from 0 to 8 * size - 1, and cut into sixteen parts: part `i` begins with the first
//! that is not below i * size / 2, and has `n`. The first table TURN is for a step without one
//! before it and says into which part it goes; the second says how many parts farther round that is
//! than where the one before went, among those of its own size.
//!
//! # What the writer may choose
//!
//! Which quarters begin a block, where it stands, how long the codes are, which chains follow ways,
//! and with which symbol a corner is told if there are several that can. Everything else is written
//! in one way only.

use crate::strokes::DASH;
use crate::{Refused, Why, sums};
use alloc::{vec, vec::Vec};
use atlas_geo::cube::Tile;
use atlas_geo::mosaic::{self, Corner, Cover, MAX_LEVELS, Mosaic, STEPS};
use atlas_geo::strokes::{self, Strokes};
use core::ops::Range;

/// How much is in a block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extent {
    /// In the file.
    pub bytes: u32,
    pub pieces: u32,
    /// Outlines, or lines.
    pub chains: u32,
    pub corners: u32,
    /// Blocks that have their place in it.
    pub below: u32,
    /// Words of the pieces above these: two for each chain, and one for each corner.
    pub words: u32,
}

impl Extent {
    fn of(bytes: &[u8; 24]) -> Self {
        Self::new([0, 4, 8, 12, 16, 20].map(|at| u32_at(bytes, at)))
    }

    /// Of its numbers, in their order.
    pub fn new([bytes, pieces, chains, corners, below, words]: [u32; 6]) -> Self {
        Self { bytes, pieces, chains, corners, below, words }
    }

    pub fn numbers(&self) -> [u32; 6] {
        [self.bytes, self.pieces, self.chains, self.corners, self.below, self.words]
    }

    /// Whether there is no more of anything in it than in `other`.
    pub fn fits(&self, other: &Extent) -> bool {
        self.numbers().iter().zip(other.numbers()).all(|(n, most)| *n <= most)
    }

    /// How many words the pieces can have that are above others in the block, each with one before it
    /// that says how many it has.
    fn room(&self) -> u64 {
        u64::from(self.pieces / 4) + 2 * u64::from(self.chains) + u64::from(self.corners)
    }

    /// How much memory is taken by what has to be kept of such a block for those below it.
    pub fn kept(&self) -> u64 {
        size_of::<Place>() as u64 * u64::from(self.below) + size_of::<Corner>() as u64 * u64::from(self.words)
    }
}

/// Where a block is, and what to expect of it. Only the block above it has it, or the head.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    at: u64,
    sum: u32,
    extent: Extent,
    /// The tile whose quarters it begins with. (The first of a layer has none.)
    tile: Tile,
    words: (u32, u32),
}

impl Place {
    /// The bytes that have to be read for it, counted from the first of the head.
    pub fn range(&self) -> Range<u64> {
        self.at..self.at + u64::from(self.extent.bytes)
    }

    pub fn extent(&self) -> Extent {
        self.extent
    }

    /// Which of [`Below::words`] are those of the piece above it.
    pub fn words(&self) -> Range<usize> {
        self.words.0 as usize..self.words.1 as usize
    }
}

/// What has to be kept of a block for as long as somebody may ask for those below it: where they
/// are, and what the pieces above them have, because they themselves say only what is new.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Below {
    /// In the order of the pieces above them.
    pub places: Vec<Place>,
    /// What the pieces above them have, in halves, the lower one first.
    pub words: Vec<Corner>,
}

impl Below {
    /// The blocks below. The layer is that of the block above them.
    pub fn blocks<'a>(&'a self, layer: &'a Layer) -> impl ExactSizeIterator<Item = Block<'a>> {
        self.places.iter().map(move |place| Block { layer, place, above: Some(&self.words[place.words()]) })
    }
}

/// What is in the tiles of a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content<'a> {
    Areas(&'a Mosaic),
    Lines(&'a Strokes),
}

/// A part of a layer that is read by itself. One that is put together of what does not belong together
/// is refused as damaged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block<'a> {
    pub layer: &'a Layer,
    pub place: &'a Place,
    /// The words of the piece above. The first of a layer has none.
    pub above: Option<&'a [Corner]>,
}

/// Memory in which blocks are unpacked, one after the other. It is taken once.
pub struct Room {
    /// No block of areas may have more, and none of lines.
    largest: [Extent; 2],
    areas: mosaic::Builder,
    lines: strokes::Builder,
    /// Those of all pieces that are above others in the block.
    words: Vec<Corner>,
    below: Below,
}

impl Room {
    /// The largest of areas and of lines, how much that is of what comes out, and the largest of both.
    #[inline(never)]
    fn sizes(layers: &[Layer]) -> ([Extent; 2], mosaic::Size, strokes::Size, Extent) {
        let mut largest = [[0; 6]; 3];
        for layer in layers.iter().filter(|layer| layer.is_known()) {
            let of = if layer.kind == Layer::AREAS { 0 } else { 1 };
            for (i, n) in layer.largest.numbers().into_iter().enumerate() {
                largest[of][i] = n.max(largest[of][i]);
                largest[2][i] = n.max(largest[2][i]);
            }
        }
        let [areas, lines, both] = largest.map(Extent::new);
        let largest = [areas, lines];
        let areas = mosaic::Size { pieces: areas.pieces as usize, chains: areas.chains as usize, corners: areas.corners as usize };
        let lines = strokes::Size { pieces: lines.pieces as usize, strokes: lines.chains as usize, corners: lines.corners as usize };
        (largest, areas, lines, both)
    }

    /// How much memory it is for any block of these layers.
    #[inline(never)]
    pub fn memory(layers: &[Layer]) -> u64 {
        let (_, areas, lines, both) = Self::sizes(layers);
        // (Every number has 32 bits.)
        let out = areas.bytes().unwrap_or(usize::MAX) as u64 + lines.bytes().unwrap_or(usize::MAX) as u64;
        let borders = size_of::<u64>() * mosaic::ENDS.min(areas.chains.saturating_mul(2));
        out + borders as u64 + size_of::<Corner>() as u64 * both.room() + both.kept()
    }

    /// Room for any block of these layers, if that is not more than `limit`.
    pub fn of(layers: &[Layer], limit: usize) -> Result<Self, Refused> {
        if Self::memory(layers) > limit as u64 {
            return Err(Refused { at: 0, why: Why::TooLarge });
        }
        let (largest, areas, lines, both) = Self::sizes(layers);
        Ok(Self {
            largest,
            areas: mosaic::Builder::with_room(areas),
            lines: strokes::Builder::with_room(lines),
            words: vec![[0; 2]; both.room() as usize],
            below: Below { places: Vec::with_capacity(both.below as usize), words: Vec::with_capacity(both.words as usize) },
        })
    }
}

/// One kind of thing on the whole Earth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layer {
    name: [u8; 8],
    /// [`Layer::AREAS`], [`Layer::LINES`], or something that is not known here. One like that stays
    /// unread, as does one of another version, and keeps nobody from the others.
    pub kind: u8,
    pub version: u8,
    /// Of one that is known: from 1 to [`MAX_LEVELS`].
    pub levels: u8,
    /// No block of it has more of anything.
    pub largest: Extent,
    first: Place,
    /// Blocks are between the head and the end of the file.
    from: u64,
    end: u64,
}

/// What the head of a file says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct World {
    /// How long the file is, from the first byte of the head on.
    pub bytes: u64,
    pub layers: Vec<Layer>,
}

impl World {
    /// All before the first block has not more bytes than that.
    pub const HEAD: usize = 4096;

    pub fn layer(&self, name: &str) -> Option<&Layer> {
        self.layers.iter().find(|layer| layer.name() == name)
    }
}

fn malformed<T>(at: usize, what: &'static str) -> Result<T, Refused> {
    Err(Refused { at, why: Why::Malformed(what) })
}

/// Bytes before the first layer, for each of them, and for the place of a block.
const BEFORE: usize = 27;
const LAYER: usize = 71;
const PLACE: usize = 36;

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from(u32_at(bytes, at)) | u64::from(u32_at(bytes, at + 4)) << 32
}

/// Reads the head of a file: `bytes` are its first [`World::HEAD`], or all if it has fewer. Whoever
/// has the file has to see whether it is as long as this says. (It may be longer while somebody adds to
/// it.)
pub fn world(bytes: &[u8]) -> Result<World, Refused> {
    let bytes = &bytes[..bytes.len().min(World::HEAD)];
    let short = Refused { at: bytes.len(), why: Why::Truncated };
    let Some(before) = bytes.first_chunk::<BEFORE>() else { return Err(short) };
    if before[..7] != *b"WORLD\0\0" {
        return malformed(0, "something else than a world");
    }
    if before[7] != 1 {
        return Err(Refused { at: 7, why: Why::Unsupported("another version than 1") });
    }
    let (about, end) = (&before[8..18], u64_at(before, 18));
    let head = BEFORE + LAYER * usize::from(before[26]);
    if head + 4 > World::HEAD {
        return malformed(26, "more layers than there is room for");
    }
    let Some(sum) = bytes.get(head..head + 4) else { return Err(short) };
    if u32_at(sum, 0) != sums::crc32(&bytes[..head]) {
        return Err(Refused { at: head, why: Why::Damaged });
    }
    if about != [0; 10] {
        return Err(Refused { at: 8, why: Why::Unsupported("a part of the Earth, and not all of it") });
    }
    let mut layers: Vec<Layer> = Vec::with_capacity(usize::from(before[26]));
    let mut last = [0; 8];
    let mut rest = &bytes[BEFORE..head];
    while let Some((bytes, next)) = rest.split_first_chunk::<LAYER>() {
        let at = head - rest.len();
        rest = next;
        let name = [bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7]];
        let letters = name.iter().take_while(|c| c.is_ascii_lowercase()).count();
        if letters == 0 || name[letters..].iter().any(|c| *c != 0) {
            return malformed(at, "a name that is not one");
        }
        if name <= last {
            return malformed(at, "layers that are not in the order of their names");
        }
        last = name;
        let largest = Extent::of(bytes[11..].first_chunk().unwrap_or(&[0; 24]));
        let nowhere = Place { at: 0, sum: 0, extent: largest, tile: Tile::whole(0), words: (0, 0) };
        let from = head as u64 + 4;
        let mut layer = Layer { name, kind: bytes[8], version: bytes[9], levels: bytes[10], largest, first: nowhere, from, end };
        if layer.is_known() && !(1..=MAX_LEVELS).contains(&layer.levels) {
            return malformed(at + 10, "no such number of levels");
        }
        layer.first = layer.place(&bytes[35..]).ok_or(Refused { at: at + 35, why: Why::Malformed(NO_BLOCK) })?;
        layers.push(layer);
    }
    Ok(World { bytes: end, layers })
}

const NO_BLOCK: &str = "a block where none can be";

impl Layer {
    /// What a layer consists of.
    pub const AREAS: u8 = 1;
    pub const LINES: u8 = 2;

    #[inline(never)]
    pub fn name(&self) -> &str {
        let letters = self.name.iter().take_while(|c| **c != 0).count();
        core::str::from_utf8(&self.name[..letters]).unwrap_or_default()
    }

    /// Whether it is of a kind and version that can be read here.
    pub fn is_known(&self) -> bool {
        matches!((self.kind, self.version), (Self::AREAS | Self::LINES, 1))
    }

    /// The block with the coarsest pieces. It says where others are.
    pub fn first(&self) -> Block<'_> {
        Block { layer: self, place: &self.first, above: None }
    }

    /// Where one of its blocks is, if there can be one.
    #[inline(never)]
    fn place(&self, bytes: &[u8]) -> Option<Place> {
        let bytes: &[u8; PLACE] = bytes.first_chunk()?;
        let extent = Extent::of(bytes[12..].first_chunk()?);
        let at = u64_at(bytes, 0);
        let fits = at >= self.from
            && at.checked_add(u64::from(extent.bytes))? <= self.end
            && extent.fits(&self.largest)
            // (Nobody here knows what these numbers are in another kind of layer.)
            && (!self.is_known() || u64::from(extent.words) <= 2 * u64::from(extent.chains) + u64::from(extent.corners));
        fits.then_some(Place { at, sum: u32_at(bytes, 8), extent, tile: Tile::whole(0), words: (0, 0) })
    }
}

impl<'a> Block<'a> {
    /// The tile whose quarters it begins with. `None` if it begins with the six faces.
    pub fn tile(&self) -> Option<Tile> {
        self.above.map(|_| self.place.tile)
    }

    /// The bytes that have to be read for it: [`Place::range`].
    pub fn range(&self) -> Range<u64> {
        self.place.range()
    }

    pub fn extent(&self) -> Extent {
        self.place.extent
    }

    /// Reads it: `bytes` are those of the file in its [`Block::range`]. What the types promise has been
    /// checked. With it comes what is needed for the blocks below, each of which has the quarters of
    /// one of these pieces.
    ///
    /// Both are in `room`, whose memory is all that it takes, but for 16 KB on the stack.
    /// [`Refused::at`] counts from the first byte of the block.
    pub fn read<'r>(&self, bytes: &[u8], room: &'r mut Room) -> Result<(Content<'r>, &'r Below), Refused> {
        self.check(bytes, &room.largest[usize::from(self.layer.kind != Layer::AREAS)])?;
        let Room { areas, lines, words, below, .. } = room;
        let Extent { pieces, chains, corners, .. } = self.place.extent;
        let [pieces, chains, corners] = [pieces, chains, corners].map(|n| n as usize);
        let (tile, levels) = (self.tile(), self.layer.levels);
        let out = if self.layer.kind == Layer::AREAS {
            areas.begin(tile, levels, mosaic::Size { pieces, chains, corners }).map(|()| Out::Areas(areas))
        } else {
            lines.begin(tile, levels, strokes::Size { pieces, strokes: chains, corners }).map(|()| Out::Lines(lines))
        };
        below.places.clear();
        below.words.clear();
        let mut unpacker = Unpacker {
            b: Bits { input: bytes, at: 0, bits: 0, have: 0 },
            tables: [[0; 1 << LONGEST]; SYMBOLS.len()],
            out: out.or_else(|what| malformed(0, what))?,
            below,
        };
        // (As much of the room as this block may need, so that it does not matter how large that is.)
        let words = &mut words[..self.place.extent.room() as usize];
        if let Err(what) = unpacker.pieces(self, words) {
            return malformed(bytes.len().min(unpacker.b.used() / 8), what);
        }
        let content = match unpacker.out {
            Out::Areas(out) => out.finished().map(Content::Areas),
            Out::Lines(out) => out.finished().map(Content::Lines),
        };
        Ok((content.or_else(|what| malformed(bytes.len(), what))?, unpacker.below))
    }

    /// What its sum has besides that of its bytes: where it belongs.
    fn number(&self) -> u32 {
        let Tile { level, face, x, y } = self.place.tile;
        let all = [u32_at(&self.layer.name, 0), u32_at(&self.layer.name, 4), level.into(), face.into(), x, y];
        let begin = &all[..if self.above.is_some() { 6 } else { 2 }];
        let words = self.above.unwrap_or_default().iter().map(|word| whole(*word));
        let mix = |n: u64, k: u32| (n.rotate_left(23) ^ u64::from(k)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        (begin.iter().copied().chain(words).fold(0, mix) >> 32) as u32
    }

    /// Looks at a block from outside.
    fn check(&self, bytes: &[u8], largest: &Extent) -> Result<(), Refused> {
        let e = &self.place.extent;
        // Everything has a bit at least, but for a place, which has more.
        let bits = u64::from(e.pieces) + u64::from(e.chains) + u64::from(e.corners) + 8 * PLACE as u64 * u64::from(e.below);
        let why = if !self.layer.is_known() {
            Why::Unsupported("a layer of another kind or version")
        } else if !e.fits(largest) {
            Why::TooLarge
        } else if bytes.len() != e.bytes as usize || bits > 8 * u64::from(e.bytes) {
            Why::Truncated
        } else if sums::crc32(bytes) ^ self.number() != self.place.sum {
            Why::Damaged
        } else {
            return Ok(());
        };
        Err(Refused { at: bytes.len(), why })
    }
}

// ---------------------------------------------------------------------------------------- bits --

/// Bits from the highest of a byte to the lowest. The next one is the highest of `bits`, of which
/// `have` are good.
#[derive(Clone, Copy)]
struct Bits<'a> {
    input: &'a [u8],
    at: usize,
    bits: u64,
    have: u32,
}

/// No code is longer.
const LONGEST: u32 = 9;
/// For what the next bits are: which symbol, and how many of them it takes (the lowest four).
type Table = [u16; 1 << LONGEST];

impl Bits<'_> {
    /// Sees to it that there are 56 at least. (That is enough for all that is read without another
    /// look: three symbols, and numbers of 12 and 12 bits.)
    #[inline(always)]
    fn fill(&mut self) {
        // Eight bytes are read where one is missing: behind the last bits there are as many zeros.
        let next = self.input.get(self.at..self.at + 8).map_or(0, |eight| u64::from_be_bytes(eight.try_into().unwrap_or_default()));
        self.bits |= next >> self.have;
        self.at += (63 - self.have as usize) >> 3;
        self.have |= 56;
    }

    /// How many have been taken.
    fn used(&self) -> usize {
        8 * self.at - self.have as usize
    }

    #[inline(always)]
    fn skip(&mut self, n: u32) {
        self.bits <<= n;
        self.have -= n;
    }

    #[inline(always)]
    fn symbol(&mut self, table: &Table) -> usize {
        let entry = table[(self.bits >> (u64::BITS - LONGEST)) as usize];
        self.skip(u32::from(entry & 15));
        usize::from(entry >> 4)
    }

    #[inline(always)]
    fn even(&mut self, n: u32) -> u32 {
        let k = n.ilog2();
        let short = (2 << k) - n;
        let one = (self.bits >> 1 >> (63 - k)) as u32;
        let more = one >= short;
        let long = (self.bits >> (63 - k)) as u32;
        self.skip(k + u32::from(more));
        if more { long - short } else { one }
    }

    #[inline(always)]
    fn number(&mut self, table: &Table) -> u32 {
        let bits = self.symbol(table) as u32;
        let more = bits.saturating_sub(1);
        let number = ((1 << 63 | self.bits >> 1) >> (63 - more)) as u32;
        self.skip(more);
        if bits == 0 { 0 } else { number }
    }
}

// -------------------------------------------------------------------------------------- pieces --

/// What the pieces are put into.
enum Out<'a> {
    Areas(&'a mut mosaic::Builder),
    Lines(&'a mut strokes::Builder),
}

impl Out<'_> {
    fn tile(&self) -> Option<Tile> {
        match self {
            Out::Areas(out) => out.tile(),
            Out::Lines(out) => out.tile(),
        }
    }

    fn put(&mut self, corners: &[Corner], rank: u8) -> Result<(), &'static str> {
        match self {
            Out::Areas(out) => out.chain_of(corners),
            Out::Lines(out) if rank < DASH => out.stroke_of(corners, rank),
            Out::Lines(out) => out.dash_of(corners, rank - DASH),
        }
    }

    fn end(&mut self, kind: usize) -> Result<(), &'static str> {
        let finer = kind / 4 == 1;
        match self {
            Out::Areas(out) => {
                let cover = match kind % 4 {
                    0 => Cover::None,
                    1 => Cover::All,
                    corner => Cover::Part { corner: corner == 3 },
                };
                out.end_piece(cover, finer)
            }
            Out::Lines(out) if kind % 2 == 0 => out.end_piece(finer),
            Out::Lines(_) => Err(NOTHING),
        }
    }
}

/// What is refused if a symbol cannot be where it is.
const NOTHING: &str = "bits that mean nothing";

// Where the tables of a kind begin, and how many symbols each of all has.
const KIND: usize = 0;
const CHAIN: usize = 1;
const RANK: usize = 2;
const FREE: usize = 3;
const LAST: usize = 4;
const ON: usize = 5;
const SIZE: usize = 7;
const TURN: usize = 12;
const SYMBOLS: [u8; 14] = [12, 4, 8, 4, 38, 38, 38, 14, 14, 14, 14, 14, 16, 16];
/// Bytes for the lengths of all codes.
const LENGTHS: usize = 122;

// What comes next in a chain.
const STEP: usize = 0;
const END: usize = 1;
const CLOSE: usize = 2;
const GONE: usize = 3;
const KNOWN: usize = 4;
const NEW: usize = 13;
/// So far aside of the straight way a new corner is at most.
const WIDE: i32 = 12;

const HALF: u16 = STEPS / 2;

/// A place in a tile, or a step from one to another: how far to the right, and 2^32 times how far
/// up. Sums, differences and multiples are right for both at once.
const fn far(x: i32, y: i32) -> i64 {
    x as i64 + ((y as i64) << 32)
}

fn parts(far: i64) -> [i32; 2] {
    [far as i32, ((far - i64::from(far as i32)) >> 32) as i32]
}

fn far_to(corner: &Corner) -> i64 {
    i64::from(corner[0]) | i64::from(corner[1]) << 32
}

struct Unpacker<'a, 'r> {
    b: Bits<'a>,
    tables: [Table; SYMBOLS.len()],
    out: Out<'r>,
    below: &'r mut Below,
}

impl Unpacker<'_, '_> {
    /// A symbol, if there may be too few bits.
    #[inline(never)]
    fn next(&mut self, table: usize) -> usize {
        self.b.fill();
        self.b.symbol(&self.tables[table])
    }

    /// From how long the codes are to what they are.
    fn read_tables(&mut self, lengths: &[u8]) -> Option<()> {
        let mut first = 0;
        for (table, symbols) in self.tables.iter_mut().zip(SYMBOLS) {
            let mut at = 0;
            for length in 1..16 {
                for symbol in 0..u16::from(symbols) {
                    let i = first + usize::from(symbol);
                    if lengths.get(i / 2)? >> (4 * (i % 2)) & 15 == length {
                        // (Longer codes than there may be have no entry at all.)
                        let entries = table.get_mut(at..at + (1 << LONGEST >> length))?;
                        *entries.first_mut()? = 0;
                        for entry in &mut *entries {
                            *entry = symbol << 4 | u16::from(length);
                        }
                        at += entries.len();
                    }
                }
            }
            if at != 1 << LONGEST {
                return None;
            }
            first += usize::from(symbols);
        }
        Some(())
    }

    /// All pieces of a block. In `words` are those of the pieces that have their quarters in it, too:
    /// each has before it how many they are.
    fn pieces(&mut self, block: &Block, words: &mut [Corner]) -> Result<(), &'static str> {
        let (input, extent) = (self.b.input, &block.place.extent);
        let (places, rest) = input.split_at_checked(PLACE * extent.below as usize).ok_or(NO_BLOCK)?;
        self.b.at = places.len() + LENGTHS;
        self.read_tables(rest).ok_or("codes that do not fit together")?;
        let first = if block.above.is_some() { 4 } else { 6 };
        // Which words are those of the piece above, and where those of the piece in work begin.
        let (mut i, mut above, mut at) = (0, 0..0, 0);
        while let Some(tile) = self.out.tile() {
            let (before, own) = words.split_at_mut_checked(at).ok_or(MORE)?;
            let q = (i + 8 - first) % 4;
            if i >= first && q == 0 {
                let from = above.end + 1;
                above = from..from + before.get(above.end).map_or(0, |n| whole(*n)) as usize;
            }
            let guide = if i < first { block.above } else { before.get(above.clone()) };
            let quarter = [q as u16 % 2 * HALF, q as u16 / 2 * HALF];
            let ways = Ways { words: guide.unwrap_or_default(), quarter, new: true, turn: 0, at: 0 };
            let (number, own) = own.split_first_mut().ok_or(MORE)?;
            let kind = self.next(KIND);
            let n = if kind & 2 != 0 { self.chains(ways, own)? } else { 0 };
            self.out.end(kind)?;
            if kind >= 8 {
                let bytes = &places[PLACE * self.below.places.len()..];
                let mut place = block.layer.place(bytes).ok_or(NO_BLOCK)?;
                if tile.level + 1 >= block.layer.levels {
                    return Err("a finer piece than there are levels");
                }
                place.tile = tile;
                self.keep(place, &own[..n], extent.words as usize)?;
            } else if kind >= 4 {
                *number = halves(n as u32);
                at += 1 + n;
            }
            i += 1;
        }
        // Zeros up to a whole byte, and eight more, are all that is left.
        let whole = PLACE * self.below.places.len() == places.len() && self.b.used().div_ceil(8) + 8 == input.len();
        if !whole || self.b.bits != 0 || !input.ends_with(&[0; 8]) {
            return Err("more after the end");
        }
        if self.below.words.len() != extent.words as usize {
            return Err(OTHERS);
        }
        Ok(())
    }

    /// Keeps the place of the block below a piece, and the words of that.
    fn keep(&mut self, mut place: Place, own: &[Corner], most: usize) -> Result<(), &'static str> {
        let Below { places, words } = &mut *self.below;
        let first = words.len();
        if first + own.len() > most {
            return Err(OTHERS);
        }
        words.extend_from_slice(own);
        place.words = (first as u32, words.len() as u32);
        places.push(place);
        Ok(())
    }
}

/// A word as [`Below`] has it, and back.
fn halves(word: u32) -> Corner {
    [word as u16, (word >> 16) as u16]
}

fn whole([lower, upper]: Corner) -> u32 {
    u32::from(lower) | u32::from(upper) << 16
}

const OTHERS: &str = "other words above the blocks below than announced";

/// The words of the piece above, from the chain on of which there may be more ways.
struct Ways<'a> {
    words: &'a [Corner],
    /// The lower left corner of this piece in that one.
    quarter: Corner,
    /// Whether the first chain has not been looked at. If it has: this corner is taken for its
    /// first, and the next way is looked for from that one on.
    new: bool,
    turn: usize,
    at: usize,
}

impl<'a> Ways<'a> {
    fn within(&self, c: &Corner) -> bool {
        (c[0].wrapping_sub(self.quarter[0]) <= HALF) & (c[1].wrapping_sub(self.quarter[1]) <= HALF)
    }

    /// Goes to the corner where the next way begins. Its chain, and the rank of that.
    fn next(&mut self) -> Option<(&'a [Corner], u8)> {
        while let [rank, corners, rest @ ..] = self.words {
            let (chain, rest) = rest.split_at_checked(whole(*corners) as usize)?;
            if self.new && chain[0] == chain[chain.len() - 1] && self.within(&chain[0]) {
                self.turn = chain.iter().rposition(|c| !self.within(c)).unwrap_or(0);
            }
            self.new = false;
            let mut before = self.at > 0 && self.within(turned(chain, self.turn, self.at - 1)?);
            while let Some(corner) = turned(chain, self.turn, self.at) {
                let now = self.within(corner);
                if now && !before {
                    return Some((chain, rank[0] as u8));
                }
                before = now;
                self.at += 1;
            }
            self.words = rest;
            (self.new, self.turn, self.at) = (true, 0, 0);
        }
        None
    }
}

/// Corner `i` of a chain, if corner `turn` of it is taken for the first. (Then its end is its
/// beginning.)
#[inline(always)]
fn turned(chain: &[Corner], turn: usize, i: usize) -> Option<&Corner> {
    // (Of an empty one none is there, whichever is asked for.)
    let last = chain.len().wrapping_sub(1);
    if i > last {
        return None;
    }
    chain.get(if i + turn > last { i + turn - last } else { i + turn })
}

impl Unpacker<'_, '_> {
    /// The chains of a piece, which are put into `words` as well. How many these are.
    fn chains(&mut self, mut ways: Ways<'_>, words: &mut [Corner]) -> Result<usize, &'static str> {
        let (mut last, mut rank, mut all) = (far(i32::from(HALF), i32::from(HALF)), 0, 0);
        loop {
            let way = ways.next();
            self.b.fill();
            let follows = self.b.symbol(&self.tables[CHAIN]);
            let guide = match (follows, way) {
                (0, Some((way, its))) => {
                    rank = its;
                    way
                }
                (1, Some(_)) => {
                    ways.at += 1;
                    continue;
                }
                (2, _) => {
                    if matches!(self.out, Out::Lines(_)) {
                        // (126 is the highest that is let in, and no number of this table is above 127.)
                        rank += self.b.number(&self.tables[RANK]) as u8;
                    }
                    &[]
                }
                (3, None) if all > 0 => return Ok(all),
                _ => return Err(NOTHING),
            };
            let [its, number, room @ ..] = words.get_mut(all..).unwrap_or_default() else { return Err(MORE) };
            let (n, t) = corners(&mut self.b, &self.tables, room, guide, &ways, last)?;
            (*its, *number) = (halves(rank.into()), halves(n as u32));
            let chain = room.get(..n).ok_or(MORE)?;
            if let Some(corner) = chain.last() {
                last = far_to(corner);
            }
            if follows == 0 {
                ways.at = t.max(ways.at + 1);
            }
            self.out.put(chain, rank)?;
            all += 2 + n;
        }
    }
}

/// The corners of a chain, along a way or by themselves (then `guide` has none). `last` is the end of
/// the chain before. How many there are, and how far the guide was followed.
#[inline(never)]
fn corners(
    bits: &mut Bits<'_>,
    tables: &[Table; SYMBOLS.len()],
    chain: &mut [Corner],
    guide: &[Corner],
    ways: &Ways<'_>,
    mut last: i64,
) -> Result<(usize, usize), &'static str> {
    // (The compiler keeps them in registers only if they are nobody else's.)
    let mut b = *bits;
    let see = |t: usize| turned(guide, ways.turn, t).map(|c| 2 * (far_to(c) - far_to(&ways.quarter)));
    let (mut n, mut t) = (0, ways.at);
    if let Some(before) = see(t.saturating_sub(1)) {
        last = before;
    }
    // The end of a closed chain is its beginning.
    let end = guide.len() - usize::from(guide.len() > 1 && guide[0] == guide[guide.len() - 1]);
    let (mut table, mut gone) = (ON + 1, false);
    loop {
        b.fill();
        let begins = n == 0 && guide.is_empty();
        let what = if begins { STEP } else { b.symbol(&tables[table]) };
        let next = see(t);
        let known = (KNOWN..NEW).contains(&what);
        if gone && !known && what != GONE {
            return Err(NOTHING);
        }
        gone = what == GONE;
        match (what, next) {
            (STEP, _) => {
                let before = if let [.., a, b] = &chain[..n] { far_to(b) - far_to(a) } else { 0 };
                last += step(&mut b, tables, before, begins)?;
            }
            (END, _) if n < 2 || chain[0] != chain[n - 1] => break,
            (CLOSE, _) if n > 0 => {
                *chain.get_mut(n).ok_or(MORE)? = chain[0];
                n += 1;
                break;
            }
            (GONE, Some(_)) => {
                t += 1;
                continue;
            }
            (KNOWN..NEW, Some(next)) => {
                t += 1;
                last = next + OFFSETS[what - KNOWN];
            }
            (NEW.., Some(next)) => last += between(&mut b, next - last, (what - NEW) as i32 - WIDE)?,
            _ => return Err(NOTHING),
        }
        table = if t < end {
            ON + usize::from(known)
        } else if guide.is_empty() {
            FREE
        } else {
            LAST
        };
        // On the border, or beyond it?
        if (last | (last - far(1, 1))) as u64 & 0xffff_f000_ffff_f000 != 0 {
            let [x, y] = parts(last);
            if x.min(y) < 0 || x.max(y) > STEPS as i32 {
                return Err("a corner outside of its tile");
            }
            if n > 0 {
                table = LAST;
            }
        }
        *chain.get_mut(n).ok_or(MORE)? = [last as u16, (last >> 32) as u16];
        n += 1;
    }
    *bits = b;
    Ok((n, t))
}

const MORE: &str = "more chains or corners than announced";

const OFFSETS: [i64; 9] = [far(-1, -1), far(-1, 0), far(-1, 1), far(0, -1), far(0, 0), far(0, 1), far(1, -1), far(1, 0), far(1, 1)];
/// One step to the right, up, to the left, down.
const AXES: [i64; 4] = [far(1, 0), far(0, 1), far(-1, 0), far(0, -1)];

/// `v` to the left or right of the straight way.
#[inline(always)]
fn between(b: &mut Bits<'_>, way: i64, v: i32) -> Result<i64, &'static str> {
    let [x, y] = parts(way);
    let steep = y.abs() > x.abs();
    let (main, other) = if steep { (y, x) } else { (x, y) };
    let long = main.unsigned_abs();
    if long < 2 {
        return Err(NOTHING);
    }
    let u = b.even(long - 1) + 1;
    let aside = (((other + long as i32) as u32 * u + long / 2) / long) as i32 - u as i32 + v;
    let u = if main < 0 { -(u as i32) } else { u as i32 };
    Ok(if steep { far(aside, u) } else { far(u, aside) })
}

/// A step that nothing but the one before says something about.
#[inline(always)]
fn step(b: &mut Bits<'_>, tables: &[Table; SYMBOLS.len()], before: i64, begins: bool) -> Result<i64, &'static str> {
    // Turned by right angles until it goes to the right.
    let ([mut x, mut y], mut sector) = (parts(before), 0);
    while sector < 16 && !(-x <= y && y < x) {
        (x, y) = (y, -x);
        sector += 4;
    }
    let size = if begins { 4 } else { usize::from(x > 0) + usize::from(x >= 8) + usize::from(x >= 32) };
    let l = b.number(&tables[SIZE + size]);
    if l == 0 {
        return Ok(0);
    }
    sector += b.symbol(&tables[TURN + usize::from(x > 0)]) as u32 + 2 * (x + y) as u32 / x.max(1) as u32;
    let from = (sector % 4 * l).div_ceil(2);
    let n = ((sector % 4 + 1) * l).div_ceil(2) - from;
    if n == 0 {
        return Err(NOTHING);
    }
    let aside = i64::from(from + b.even(n)) - i64::from(l);
    let side = sector as usize / 4;
    Ok(i64::from(l) * AXES[side % 4] + aside * AXES[(side + 1) % 4])
}
