//! Buildings in tiles, in the engine's own file format. `assembler/src/buildings/file.rs` writes it.
//!
//! ```no_run
//! # fn f(bytes: &[u8]) -> Result<(), atlas_gate::Refused> {
//! use atlas_gate::buildings::{File, Room};
//! let file = File::new(bytes, 1 << 20)?;
//! let mut room = Room::of(&file.size);
//! for (tile, mut solids) in file.tiles() {
//!     while let Some(next) = solids.next(&mut room)? {
//!         println!("{tile:?}: {} corners", next.solid.corners.len());
//!     }
//! }
//! # Ok(())
//! # }
//! ```
//!
//! ```text
//! file    "HOUSES", 0, 1 (the version)                            8 bytes
//!         n, 3 to 5: on level 14 a metre has 2^n steps             1 byte
//!         how many bytes the text has that follows, 1 to 1000     u16
//!         where the map comes from, what licence it has, and of
//!         which day it is: UTF-8 without control characters
//!         how long the codes are                                  72 bytes
//!         the most that any solid has of everything: corners,
//!         ways round it, nodes, corners of faces, ways round
//!         faces, faces                                            6 u16
//!         how many tiles                                          u32
//!         every tile, by level, then face, then x, then y
//!         the solids of every tile, in the same order
//!         CRC-32 of all bytes before                              u32
//! tile    level (0 to 31), face (0 to 5)                          2 bytes
//!         x, y                                                    2 u32
//!         how many bytes the solids up to those of this one have  u32
//! ```
//!
//! A `u16` or `u32` has its lowest byte first. No tile is there twice, or without anything in it.
//! What the most is of anything is no more than the longest tile has bits.
//!
//! What is not said here is refused, and there is no way to pass over what a reader does not know:
//! whatever is new gets another version, and the files are made again out of the map.
//!
//! # The solids of a tile
//!
//! They need no head, so they can live in any other file that says which tile they are in, how
//! long its steps and the codes are, the most that a solid has of everything, and where the map
//! comes from. They are bits, from the highest of a byte to its lowest:
//!
//! ```text
//! bits(n)         a number of n bits, the highest first
//! signed(n)       the same, but its highest bit counts below zero
//! number(n)       a number that has just n bits: the highest is one and left out, the others
//!                 follow. (With n = 0 it is 0.)
//! symbol(table)   one of a few, by a code of 1 to 9 bits
//! ```
//!
//! The codes of a table follow from how long they are: they are given out from the shortest to the
//! longest, and in the order of their symbols where they are as long as each other. Each is the
//! lowest that does not begin with one that is given out already. At the end none is left. Every
//! symbol has one, also if it does not occur: so any tile can be written with any codes. The
//! lengths have 4 bits each, table by table, the first of two in the lower half of a byte. They are
//! 143, so the upper half of the last byte is 0. These are the tables, and how many symbols they
//! have:
//!
//! ```text
//! SIZE 21  PLACE 18  CLOSE4 10  CLOSE 10  TURN1 16  TURN 16  BESIDE 16  LONG 17  HEIGHT 11  HIGH 8
//! ```
//!
//! ```text
//! tile    every solid; size = 19; zeros up to a whole byte. All lengths are whole steps, on each
//!         level half as long as on the one before
//! solid   size = 20 if there is anything special about it, and then 3 bits that say what: 4 it
//!         belongs to the same building as the one before, 2 it has holes, 1 it has a roof that is
//!         not flat
//!         way: the one round it. If it has holes: way for each, and after it a bit, 1 if there is
//!         another one
//!         height, roof
//! size    symbol(SIZE): 0 to 5 are 3 to 8 corners, and 5 + n are 7 + 2^n + bits(n)
//! way     size, the first corner, and what the others say
//! ```
//!
//! A solid has no more than 10,000 corners, those of its holes with them, and so has each face of
//! its roof. (That many are cut into triangles at once, which takes as long as their square.) The
//! squares of all these numbers, that of the outline and those of the faces, are no more than
//! 300,000,000 together. Its corners and nodes together are no more than 65,536, and nothing else
//! that it has is more than 65,535.
//!
//! **The first corner.** `symbol(PLACE)` is `n`: it is `signed(n + 1)` to the east and
//! `signed(n + 1)` to the north of the first one of the way before, or of the middle of the tile. No
//! smaller `n` would do. But 17 says that the way goes along a wall that is there already, the other
//! way round: `bits(8)` counts back from the last one. All ways before have walls, from each corner
//! to the next and from the last to the first. This one is told two corners by that.
//!
//! **Every other corner** is said by the step to it. A step goes along a direction, or beside it.
//! The direction is that of the longest wall of this way up to here (the first of several), turned
//! to the left by some quarters of a circle. If there is none yet it is the longest of the last way
//! round a solid: for a hole that round the same solid, and else that round the one before. (The
//! last wall of a way, back to its first corner, does not count.) The first of all goes to the east.
//!
//! ```text
//! step    symbol(TURN), or TURN1 for the second corner. The whole part of a quarter of it: how many
//!         quarters more than for the step before, or if a new wall is the longest, or none was,
//!         than for that. The rest: 0, 1 to the left or 2 to the right by one, 3 by more
//!         if it is more: number(symbol(BESIDE) + 2), and a bit, 1 if it is to the right
//!         number(symbol(LONG)): how far
//! ```
//!
//! That is how far it goes along the axis along which the direction is longer (the first of two that
//! are as long). Along the other axis it goes as much as the direction does on that way, rounded to
//! the nearest, or up from just between two, and so much more as it is beside. (There "left" is
//! what has more.)
//!
//! **The last corner** of four and more is first guessed. Of four it is where a parallelogram has
//! it. Else both walls that end there are at right angles to the walls before and after them. It is
//! rounded to the nearest, or up from just between two. If there is no such place, it is the corner
//! before. `symbol(CLOSE4)` or `symbol(CLOSE)` says how far it is from there: `1 + 3 * (x + 1) + y +
//! 1` if that is no more than one step each way. If it is 0, a step follows.
//!
//! ```text
//! height  symbol(HEIGHT): where the walls begin, where they end, and whether that is only what is
//!         usual, because nobody says how high it is. 0 to 8: as so many before the last one, each of
//!         them counted once. The first of all was 0 and 179, as is usual. 9: 0 and bits(12) + 1.
//!         10: bits(15) and bits(15), if 9 cannot say it. After both a bit, 1 if it is what is usual
//! roof    if there is one: 3 bits. 4 the corners of the outline have heights, 2 it is curved, 1
//!         some of its faces have holes
//!         if they have heights: high for each corner
//!         count: how many nodes. For each: symbol(PLACE), not 17, from the node before, or the
//!         first corner; high; if it is curved, signed(8) and signed(8): how it looks
//!         count: how many ways round faces. For each: size; if some have holes, a bit, 1 if it is a
//!         hole in the face before; for each corner: 1 if its number is that of the one before and
//!         one more (the first of all: 0), or else 0 and bits(n), as many as the largest number of
//!         a corner or a node has. (The corners of the outline have the first numbers, and the
//!         nodes those after them.) If it is curved there are faces, and they go through nodes only
//! count   number(bits(5))
//! high    symbol(HIGH): 0 to 6 as so many before the last one, each of them counted once. The first
//!         of all was 0. 7: bits(15)
//! ```
//!
//! What all of it means says `atlas_buildings::Solid`.
//!
//! **A building has a number** in its tile: how many others begin before it. Whatever else is known
//! of buildings, such as names and colours, can say by that which one it is about.
//!
//! # What the writer may choose
//!
//! In which order buildings stand, with which corner a way begins, along which direction a step
//! goes, whether it says that a wall is there already or that a corner is where it is guessed. The
//! first solid of a building is the first that is written.
//!
//! Not how a number is said. What takes more bits than it has to is refused: also a height that is
//! one of those before and is said anew, and the number of a corner that follows the one before.

use crate::reader::Reader;
use crate::{Refused, Why, sums};
use alloc::vec::Vec;
use atlas_buildings::{CORNERS, Link, Roof, Solid, WORK, steps, triangles};
use atlas_geo::cube::{FACES, Tile};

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

/// Symbols of SIZE.
const END: usize = 19;
const SPECIAL: usize = 20;
/// What is special about a solid.
const JOINED: u32 = 4;
const HOLES: u32 = 2;
const ROOF: u32 = 1;
/// The symbol of PLACE for a wall that is there already.
const KNOWN: usize = 17;
/// So many of them can be named.
const WALLS: usize = 256;

/// No code is longer.
const LONGEST: usize = 9;
/// For what the next bits are: which symbol, and how many of them it takes (the lowest four).
type Table = [u16; 1 << LONGEST];
/// Steps to the east and to the north.
type Steps = [i64; 2];
/// Where a solid begins and where it ends, and whether that is a guess.
type Height = ([i16; 2], bool);

/// What the bits of solids mean.
pub struct Codes([Table; SYMBOLS.len()]);

impl Codes {
    /// So many bytes say how long the codes are.
    pub const BYTES: usize = 72;

    /// Makes the codes out of their lengths.
    pub fn read(lengths: &[u8; Self::BYTES]) -> Result<Self, Refused> {
        let mut codes = Self([[0; 1 << LONGEST]; SYMBOLS.len()]);
        let refuse = |half: usize, what| Err(Refused { at: half / 2, why: Why::Malformed(what) });
        let length = |half: usize| usize::from(lengths[half / 2] >> (half % 2 * 4) & 15);
        let mut first = 0;
        for (table, symbols) in codes.0.iter_mut().zip(SYMBOLS) {
            let mut given = 0;
            for long in 1..=LONGEST {
                for symbol in (0..symbols).filter(|symbol| length(first + symbol) == long) {
                    let Some(own) = table.get_mut(given..given + (1 << (LONGEST - long))) else {
                        return refuse(first, "more codes than there are");
                    };
                    own.fill((symbol << 4 | long) as u16);
                    given += own.len();
                }
            }
            if given < table.len() || (0..symbols).any(|symbol| !(1..=LONGEST).contains(&length(first + symbol))) {
                return refuse(first, "codes that mean nothing, or a symbol without one");
            }
            first += symbols;
        }
        if (first..2 * Self::BYTES).any(|half| length(half) != 0) {
            return refuse(first, "a length of no code");
        }
        Ok(codes)
    }
}

/// How much there is of everything in one solid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub corners: u16,
    /// Ways round it and its holes.
    pub walks: u16,
    pub nodes: u16,
    /// Corners of the faces of its roof, ways round them and their holes, and faces.
    pub around: u16,
    pub ways: u16,
    pub faces: u16,
}

impl Size {
    /// How much memory it takes: a [`Room`] for it, and the [links](Self::links) for a mesh of it.
    pub fn bytes(&self) -> usize {
        // (A corner has a height, and a node a normal.)
        let parts = [(self.corners, 6), (self.walks, 2), (self.nodes, 8), (self.around, 2), (self.ways, 2), (self.faces, 2)];
        parts.iter().map(|(n, bytes)| usize::from(*n) * bytes).sum::<usize>() + self.links() * size_of::<Link>()
    }

    /// How many links are enough for `atlas_buildings::Mesh::add`, whichever solid it is.
    pub fn links(&self) -> usize {
        let room = |corners: u16, walks: u16| triangles::room(corners.into(), walks.into());
        room(self.corners, self.walks).max(room(self.around, self.ways))
    }

    fn largest(&self) -> u16 {
        let Self { corners, walks, nodes, around, ways, faces } = *self;
        [corners, walks, nodes, around, ways, faces].into_iter().fold(0, u16::max)
    }
}

/// Where a solid is put. It takes all of its memory when it is made.
#[derive(Debug, Default)]
pub struct Room {
    corners: Vec<[i16; 2]>,
    ends: Vec<u16>,
    rises: Vec<i16>,
    nodes: Vec<[i16; 3]>,
    normals: Vec<[i8; 2]>,
    around: Vec<u16>,
    ways: Vec<u16>,
    faces: Vec<u16>,
}

impl Room {
    /// Enough for every solid that has no more of anything. (Whoever got the size from a file knows
    /// how much that is: [`Size::bytes`].)
    pub fn of(size: &Size) -> Self {
        Self {
            corners: Vec::with_capacity(size.corners.into()),
            ends: Vec::with_capacity(size.walks.into()),
            rises: Vec::with_capacity(size.corners.into()),
            nodes: Vec::with_capacity(size.nodes.into()),
            normals: Vec::with_capacity(size.nodes.into()),
            around: Vec::with_capacity(size.around.into()),
            ways: Vec::with_capacity(size.ways.into()),
            faces: Vec::with_capacity(size.faces.into()),
        }
    }

    fn clear(&mut self) {
        let Self { corners, ends, rises, nodes, normals, around, ways, faces } = self;
        corners.clear();
        rises.clear();
        nodes.clear();
        normals.clear();
        [ends, around, ways, faces].into_iter().for_each(Vec::clear);
    }
}

/// Bits, the highest of a byte first.
#[derive(Clone, Copy)]
struct Bits<'a> {
    input: &'a [u8],
    /// How many have been taken.
    at: usize,
}

impl Bits<'_> {
    /// The next ones, 57 of them at least, from the highest on. After the end there are zeros.
    #[inline(always)]
    fn next(&self) -> u64 {
        let rest = self.input.get(self.at / 8..).unwrap_or_default();
        let eight = rest.first_chunk().copied().unwrap_or_else(|| {
            let mut last = [0; 8];
            last.iter_mut().zip(rest).for_each(|(to, from)| *to = *from);
            last
        });
        u64::from_be_bytes(eight) << (self.at % 8)
    }

    /// (Never more than 16.)
    #[inline(always)]
    fn bits(&mut self, n: u32) -> u32 {
        let bits = self.next() >> 1 >> (63 - n);
        self.at += n as usize;
        bits as u32
    }

    fn signed(&mut self, n: u32) -> i64 {
        let bits = self.next() as i64 >> (64 - n);
        self.at += n as usize;
        bits
    }

    fn number(&mut self, n: u32) -> i64 {
        if n == 0 { 0 } else { 1 << (n - 1) | i64::from(self.bits(n - 1)) }
    }
}

/// The solids of a tile, one after the other.
pub struct Solids<'a> {
    codes: &'a Codes,
    bits: Bits<'a>,
    /// The first corner of the way before.
    at: Steps,
    /// The longest wall of the way round the solid before.
    longest: Steps,
    /// The last walls, and how many there were in all.
    walls: [[[i16; 2]; 2]; WALLS],
    walled: usize,
    /// The last heights, the newest first, and how many of these are known.
    heights: [Height; 9],
    known: usize,
    is_first: bool,
    /// Whether there may be another solid, or why there is none.
    goes_on: Result<bool, Refused>,
}

/// What comes next in a tile.
#[derive(Clone, Copy, Debug)]
pub struct Next<'a> {
    pub solid: Solid<'a>,
    /// Whether it belongs to the same building as the one before: then it stands on the same ground.
    pub joined: bool,
    /// Whether nobody says how high it is. Then it is as high as others of its kind, and whoever knows
    /// more about it may say it better.
    pub guessed: bool,
}

fn less(a: Steps, b: Steps) -> Steps {
    [a[0] - b[0], a[1] - b[1]]
}

/// Above 0 if `b` is to the left of `a`.
fn turn(a: Steps, b: Steps) -> i64 {
    a[0] * b[1] - a[1] * b[0]
}

/// To the left, by so many quarters of a circle.
fn turned([x, y]: Steps, quarters: usize) -> Steps {
    match quarters % 4 {
        0 => [x, y],
        1 => [-y, x],
        2 => [-x, -y],
        _ => [y, -x],
    }
}

fn long([x, y]: Steps) -> i64 {
    x * x + y * y
}

/// `a / b`, rounded to the nearest, or up if it is just between two.
fn part(a: i64, b: i64) -> i64 {
    let (a, b) = if b < 0 { (-a, -b) } else { (a, b) };
    (2 * a + b).div_euclid(2 * b)
}

/// Where the last corner of a way is guessed: after `c` and `d`, and before `a` and `b`.
fn guess(n: usize, [a, b, c, d]: [Steps; 4]) -> Steps {
    if n == 4 {
        return [0, 1].map(|i| d[i] + a[i] - b[i]);
    }
    let (from, to) = (turned(less(d, c), 1), turned(less(b, a), 1));
    match turn(from, to) {
        0 => d,
        all => [0, 1].map(|i| d[i] + part(turn(less(a, d), to) * from[i], all)),
    }
}

impl<'a> Solids<'a> {
    /// `solids`: what a file has of one tile.
    pub fn new(codes: &'a Codes, solids: &'a [u8]) -> Self {
        Self {
            codes,
            bits: Bits { input: solids, at: 0 },
            at: [0; 2],
            longest: [1, 0],
            walls: [[[0; 2]; 2]; WALLS],
            walled: 0,
            heights: [([0, 179], true); 9],
            known: 1,
            is_first: true,
            goes_on: Ok(true),
        }
    }

    fn refuse<T>(&self, why: Why) -> Result<T, Refused> {
        // Whatever is wrong with what is not there: it is not there.
        let is_short = self.bits.at > 8 * self.bits.input.len();
        Err(Refused { at: (self.bits.at / 8).min(self.bits.input.len()), why: if is_short { Why::Truncated } else { why } })
    }

    fn malformed<T>(&self, what: &'static str) -> Result<T, Refused> {
        self.refuse(Why::Malformed(what))
    }

    #[inline(always)]
    fn symbol(&mut self, table: usize) -> usize {
        let entry = usize::from(self.codes.0[table][(self.bits.next() >> (64 - LONGEST)) as usize]);
        self.bits.at += entry & 15;
        entry >> 4
    }

    /// Puts something where there is room for it. (All that belongs to a solid is counted with 16
    /// bits. No room is asked for that has more, but it may be more than was asked for.)
    fn put<T>(&self, to: &mut Vec<T>, what: T) -> Result<(), Refused> {
        if to.len() == to.capacity().min(u16::MAX.into()) {
            return self.refuse(Why::TooLarge);
        }
        to.push(what);
        Ok(())
    }

    /// The next solid, or nothing if there are no more. What was in the room is gone. A refusal is
    /// final: the next call says the same.
    pub fn next<'r>(&mut self, room: &'r mut Room) -> Result<Option<Next<'r>>, Refused> {
        room.clear();
        if !self.goes_on? {
            return Ok(None);
        }
        let read = self.solid(room);
        self.goes_on = read.map(|solid| solid.is_some());
        let Some((joined, ([bottom, top], guessed))) = read? else { return Ok(None) };
        let Room { corners, ends, rises, nodes, normals, around, ways, faces } = room;
        let roof = Roof { rises, nodes, normals, ways: around, ends: ways, faces };
        Ok(Some(Next { solid: Solid { corners, ends, bottom, top, roof }, joined, guessed }))
    }

    /// Reads a solid into the room. Says whether it belongs to the one before, and its height.
    fn solid(&mut self, room: &mut Room) -> Result<Option<(bool, Height)>, Refused> {
        let mut size = self.symbol(SIZE);
        if size == END {
            let end = 8 * self.bits.input.len();
            if self.bits.at > end || end - self.bits.at > 7 || self.bits.next() != 0 {
                return self.malformed("more after the end");
            }
            return Ok(None);
        }
        let mut is = 0;
        if size == SPECIAL {
            is = self.bits.bits(3);
            size = self.symbol(SIZE);
            if is == 0 || is & JOINED != 0 && self.is_first {
                return self.malformed("something special that is not");
            }
        }
        self.is_first = false;
        self.way(size, room)?;
        if is & HOLES != 0 {
            loop {
                let size = self.symbol(SIZE);
                self.way(size, room)?;
                if self.bits.bits(1) == 0 {
                    break;
                }
            }
        }
        let height = self.height()?;
        let ([bottom, top], _) = height;
        if is & ROOF != 0 {
            self.roof(top, room)?;
        }
        if top < bottom || top == bottom && is & ROOF == 0 {
            return self.malformed("something that ends where it begins, or below");
        }
        if self.bits.at > 8 * self.bits.input.len() {
            return self.refuse(Why::Truncated);
        }
        let roof = Roof { ends: &room.ways, faces: &room.faces, ..Roof::default() };
        if (Solid { corners: &room.corners, ends: &room.ends, bottom, top, roof }).work() > WORK {
            return self.malformed("more to cut into triangles than anything has");
        }
        Ok(Some((is & JOINED != 0, height)))
    }

    /// So many corners are cut into triangles at once.
    fn at_once(&self, corners: usize) -> Result<(), Refused> {
        if corners > CORNERS { self.malformed("more corners than anything has") } else { Ok(()) }
    }

    /// How many corners a way has.
    fn size(&mut self, symbol: usize) -> Result<usize, Refused> {
        match symbol {
            0..=5 => Ok(symbol + 3),
            6..END => Ok(7 + (1 << (symbol - 5)) + self.bits.bits(symbol as u32 - 5) as usize),
            _ => self.malformed("a way without a size"),
        }
    }

    /// How far a place is from another one.
    fn place(&mut self, bits: usize) -> Result<Steps, Refused> {
        if bits >= KNOWN {
            return self.malformed("a wall where there is none");
        }
        let to = [0; 2].map(|_| self.bits.signed(bits as u32 + 1));
        // (A number of n + 1 bits is the same in fewer if its first two are.)
        if bits > 0 && to.iter().all(|at| (-(1i64 << (bits - 1))..1 << (bits - 1)).contains(at)) {
            return self.malformed("a place in more bits than it takes");
        }
        Ok(to)
    }

    /// A way round the solid, or a hole in it.
    fn way(&mut self, size: usize, room: &mut Room) -> Result<(), Refused> {
        let (n, from) = (self.size(size)?, room.corners.len());
        self.at_once(from + n)?;
        let corner = |bits: &Self, room: &mut Room, p: Steps| match p.map(i16::try_from) {
            [Ok(x), Ok(y)] => bits.put(&mut room.corners, [x, y]),
            _ => bits.malformed("a corner that is out of reach"),
        };
        let mut longest = [0; 2];
        match self.symbol(PLACE) {
            KNOWN => {
                let back = self.bits.bits(8) as usize;
                if back >= self.walled {
                    return self.malformed("a wall that is not there");
                }
                let [b, a] = self.walls[(self.walled - 1 - back) % WALLS];
                self.put(&mut room.corners, a)?;
                self.put(&mut room.corners, b)?;
                longest = less(b.map(i64::from), a.map(i64::from));
            }
            bits => {
                let [x, y] = self.place(bits)?;
                corner(self, room, [self.at[0] + x, self.at[1] + y])?;
            }
        }
        let mut quarters = 0;
        for k in room.corners.len() - from..n {
            let at = |i: usize| room.corners[from + i].map(i64::from);
            let last = at(k - 1);
            let guessed = match n {
                4.. if k == n - 1 => match self.symbol(if n == 4 { CLOSE_4 } else { CLOSE }) {
                    0 => None,
                    off => {
                        let [x, y] = guess(n, [at(0), at(1), at(k - 2), last]);
                        Some([x + (off as i64 - 1) / 3 - 1, y + (off as i64 - 1) % 3 - 1])
                    }
                },
                _ => None,
            };
            let to = match guessed {
                Some(to) => to,
                None => {
                    let way = if longest == [0; 2] { self.longest } else { longest };
                    let [x, y] = self.step(if k == 1 { TURN_1 } else { TURN }, way, &mut quarters);
                    [last[0] + x, last[1] + y]
                }
            };
            if to == last {
                return self.malformed("a corner that is there twice");
            }
            corner(self, room, to)?;
            if long(less(to, last)) > long(longest) {
                (longest, quarters) = (less(to, last), 0);
            }
        }
        if from == 0 {
            self.longest = longest;
        }
        let walk = &room.corners[from..];
        self.at = walk[0].map(i64::from);
        // Twice what is on its left.
        let mut area = 0;
        for (i, a) in walk.iter().enumerate() {
            let b = walk[if i + 1 == n { 0 } else { i + 1 }];
            area += turn(less(a.map(i64::from), self.at), less(b.map(i64::from), self.at));
            self.walls[self.walled % WALLS] = [*a, b];
            self.walled += 1;
        }
        if walk[0] == walk[n - 1] || area == 0 || (area > 0) != (from == 0) {
            return self.malformed("a way that ends at its beginning, or goes the wrong way round");
        }
        self.put(&mut room.ends, (from + n) as u16)
    }

    /// The way from one corner to the next. `quarters`: by how much the direction was turned for the
    /// step before.
    fn step(&mut self, table: usize, way: Steps, quarters: &mut usize) -> Steps {
        let symbol = self.symbol(table);
        *quarters += symbol / 4;
        let beside = match symbol % 4 {
            0 => 0,
            1 => 1,
            2 => -1,
            _ => {
                let bits = self.symbol(BESIDE) as u32 + 2;
                let beside = self.bits.number(bits);
                if self.bits.bits(1) == 0 { beside } else { -beside }
            }
        };
        let bits = self.symbol(LONG) as u32;
        let far = self.bits.number(bits);
        let way = turned(way, *quarters);
        // The axis along which it is longer.
        let axis = usize::from(way[1].abs() > way[0].abs());
        let mut step = [part(far * way[1 - axis], way[axis].abs()) + beside; 2];
        step[axis] = far * way[axis].signum();
        step
    }

    fn height(&mut self) -> Result<Height, Refused> {
        let symbol = self.symbol(HEIGHT);
        let height = match symbol {
            0..=8 if symbol < self.known => self.heights[symbol],
            0..=8 => return self.malformed("a height that was not there"),
            _ => {
                let from_to = if symbol == 9 { [0, self.bits.bits(12) as i16 + 1] } else { [0; 2].map(|_| self.bits.bits(15) as i16) };
                (from_to, self.bits.bits(1) == 1)
            }
        };
        let is_known = symbol > 8 && self.heights[..self.known].contains(&height);
        let ([bottom, top], _) = height;
        if is_known || symbol > 9 && bottom == 0 && (1..=1 << 12).contains(&top) {
            return self.malformed("heights in more bits than they take");
        }
        self.known = (self.known + usize::from(symbol > 8)).min(9);
        self.heights[..=symbol.min(8)].rotate_right(1);
        self.heights[0] = height;
        Ok(height)
    }

    /// How high the roof is somewhere. `before`: how high it was where that was said, and how many of
    /// these are known.
    fn high(&mut self, top: i16, before: &mut ([i16; 7], usize)) -> Result<i16, Refused> {
        let symbol = self.symbol(HIGH);
        let high = match before.0.get(symbol) {
            Some(high) if symbol < before.1 => *high,
            Some(_) => return self.malformed("a height that was not there"),
            None => self.bits.bits(15) as i16,
        };
        if symbol > 6 && before.0[..before.1].contains(&high) {
            return self.malformed("a height in more bits than it takes");
        }
        if top.checked_add(high).is_none() {
            return self.malformed("a roof that is out of reach");
        }
        before.1 = (before.1 + usize::from(symbol > 6)).min(7);
        before.0[..=symbol.min(6)].rotate_right(1);
        before.0[0] = high;
        Ok(high)
    }

    fn count(&mut self) -> Result<usize, Refused> {
        match self.bits.bits(5) {
            bits @ 0..=16 => Ok(self.bits.number(bits) as usize),
            _ => self.malformed("more than can be counted"),
        }
    }

    fn roof(&mut self, top: i16, room: &mut Room) -> Result<(), Refused> {
        let [has_heights, is_curved, has_holes] = [0; 3].map(|_| self.bits.bits(1) == 1);
        let mut before = ([0; 7], 1);
        let corners = room.corners.len();
        for _ in 0..if has_heights { corners } else { 0 } {
            let high = self.high(top, &mut before)?;
            self.put(&mut room.rises, high)?;
        }
        let nodes = self.count()?;
        let mut at = room.corners[0].map(i64::from);
        for _ in 0..nodes {
            let bits = self.symbol(PLACE);
            let [x, y] = self.place(bits)?;
            at = [at[0] + x, at[1] + y];
            let high = self.high(top, &mut before)?;
            let [Ok(x), Ok(y)] = at.map(i16::try_from) else { return self.malformed("a node that is out of reach") };
            self.put(&mut room.nodes, [x, y, high])?;
            if is_curved {
                let looks = [0; 2].map(|_| self.bits.signed(8) as i8);
                self.put(&mut room.normals, looks)?;
            }
        }
        let all = corners + nodes;
        if all > 1 << 16 {
            return self.malformed("more than can be counted");
        }
        let (bits, mut next) = (usize::BITS - (all - 1).leading_zeros(), 0);
        let (ways, mut face) = (self.count()?, 0);
        for way in 0..ways {
            let size = self.symbol(SIZE);
            let size = self.size(size)?;
            let is_hole = has_holes && self.bits.bits(1) == 1;
            if is_hole && way == 0 {
                return self.malformed("a hole in nothing");
            }
            face = if is_hole { face + size } else { size };
            self.at_once(face)?;
            for _ in 0..size {
                let is_next = self.bits.bits(1) == 1;
                let i = if is_next { next } else { self.bits.bits(bits) as usize };
                if i == next && !is_next {
                    return self.malformed("a number in more bits than it takes");
                }
                if i >= all {
                    return self.malformed("a face round something that is not there");
                }
                if is_curved && i < corners {
                    return self.malformed("a curved roof at a corner that does not say how it looks");
                }
                self.put(&mut room.around, i as u16)?;
                next = i + 1;
            }
            if is_hole {
                room.faces.pop();
            }
            self.put(&mut room.ways, room.around.len() as u16)?;
            self.put(&mut room.faces, room.ways.len() as u16)?;
        }
        // (Without faces the whole outline is one, and that has corners only.)
        let has_none = has_holes && room.faces.len() == room.ways.len();
        if ways == 0 && (is_curved || !has_heights) || has_none {
            return self.malformed("a roof that is not what it says");
        }
        Ok(())
    }
}

/// The text of a file that says where the map comes from has no more bytes than this.
pub const NOTICE: usize = 1000;

/// A file of buildings. What is in its tiles is looked at when it is asked for.
pub struct File<'a> {
    /// Where the map comes from, what licence it has, and of which day it is. Whoever shows the
    /// buildings or passes them on says so.
    pub notice: &'a str,
    /// On level 14 a metre has two to the power of this many steps.
    fine: u8,
    codes: Codes,
    /// The most that any solid has of everything.
    pub size: Size,
    tiles: &'a [u8],
    solids: &'a [u8],
}

/// So many bytes say where a tile is, and where its solids end.
const TILE: usize = 14;

fn tile(bytes: &[u8]) -> (Tile, usize) {
    let number = |from: usize| bytes.get(from..from + 4).map_or(0, |four| u32::from_le_bytes(four.try_into().unwrap_or_default()));
    (Tile { level: bytes[0], face: bytes[1], x: number(2), y: number(6) }, number(10) as usize)
}

impl<'a> File<'a> {
    /// `limit`: the most memory that [its size](Size::bytes) may take. Nothing is reserved.
    pub fn new(input: &'a [u8], limit: usize) -> Result<Self, Refused> {
        let refuse = |at: usize, why: Why| Err(Refused { at, why });
        let mut r = Reader { input, at: 0, short: Why::Truncated };
        if r.bytes(7)? != b"HOUSES\0" {
            return refuse(0, Why::Malformed("something else than buildings"));
        }
        if r.bytes(1)? != [1] {
            return refuse(7, Why::Unsupported("another version than 1"));
        }
        let fine = r.bytes(1)?[0];
        if !(3..=5).contains(&fine) {
            return refuse(8, Why::Malformed("steps that are too long, or too short"));
        }
        let (from, count) = (r.at, usize::from(r.u16()?));
        let text = if count <= NOTICE { r.bytes(count)? } else { &[] };
        let Some(notice) = core::str::from_utf8(text).ok().filter(|text| !text.is_empty() && !text.contains(char::is_control)) else {
            return refuse(from, Why::Malformed("nothing that says where the map comes from"));
        };
        let from = r.at;
        let lengths = r.bytes(Codes::BYTES)?.first_chunk().unwrap_or(&[0; Codes::BYTES]);
        let codes = Codes::read(lengths).map_err(|refused| Refused { at: from + refused.at, ..refused })?;
        let sizes = r.at;
        let mut number = || r.u16();
        let [corners, walks, nodes, around, ways, faces] = [number()?, number()?, number()?, number()?, number()?, number()?];
        let size = Size { corners, walks, nodes, around, ways, faces };
        if size.bytes() > limit {
            return refuse(sizes, Why::TooLarge);
        }
        let count = r.u32()? as usize;
        let start = r.at;
        let tiles = r.bytes(count.saturating_mul(TILE))?;
        let (mut before, mut from, mut longest) = (None, 0, 0);
        for (i, (tile, end)) in tiles.chunks_exact(TILE).map(tile).enumerate() {
            let is_one = tile.level < 32 && tile.face < FACES && (tile.x | tile.y) >> tile.level == 0;
            if !is_one || before.is_some_and(|before| before >= tile) || end <= from {
                return refuse(start + i * TILE, Why::Malformed("a tile that is none, out of order, or without anything in it"));
            }
            (before, from, longest) = (Some(tile), end, longest.max(end - from));
        }
        // Everything that a solid has takes a bit at least.
        if usize::from(size.largest()).div_ceil(8) > longest {
            return refuse(sizes, Why::Malformed("more in a solid than in its tile"));
        }
        let solids = r.bytes(from)?;
        let end = r.at;
        if r.u32()? != sums::crc32(&input[..end]) {
            return refuse(end, Why::Damaged);
        }
        if r.at != input.len() {
            return refuse(r.at, Why::Malformed("more after the end"));
        }
        Ok(Self { notice, fine, codes, size, tiles, solids })
    }

    /// How many steps a metre has in its tiles of a level.
    pub fn steps(&self, level: u8) -> f64 {
        // (These are for 32 of them on level 14.)
        steps(level) / f64::from(32 >> self.fine)
    }

    /// Every tile in which there are any, and its solids.
    pub fn tiles(&self) -> impl Iterator<Item = (Tile, Solids<'_>)> + '_ {
        let mut from = 0;
        self.tiles.chunks_exact(TILE).map(move |bytes| {
            let (tile, end) = tile(bytes);
            let own = self.solids.get(from..end).unwrap_or_default();
            from = end;
            (tile, Solids::new(&self.codes, own))
        })
    }
}
