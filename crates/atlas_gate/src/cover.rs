//! What covers the ground in tiles, in the engine's own file format. `assembler/src/cover.rs` writes it.
//!
//! ```text
//! file    "COVER", 1 (the version)                             6 bytes
//!         levels                                               1 byte
//!         whose data it is: how many bytes, and the text       u16, UTF-8
//!         the learned numbers                                  i8 each
//!         the blocks of tiles, those of quarters before the one of the tile that they are quarters of
//!         the six faces: where the first of their blocks is    u40
//!                        what each is                          6 x 7 bytes
//!         CRC-32 of all that is not in a block                 u32
//! what a tile is
//!         a class: the tile and all that is finer in its place are of it,
//!         or 16 more than its block has bytes                  u24
//!         CRC-32 of its block. If it has none: 0               u32
//! block   0: nothing finer is known. 1: there are quarters     1 byte
//!         for 1: where the first of their blocks is            u40
//!                what each of the four is                      4 x 7 bytes
//!         the answers that tell the tile
//! ```
//!
//! All numbers have their lowest byte first. Places count from the beginning of the file. The blocks of the four quarters of a tile
//! follow each other, and so do those of the faces, which end where the faces' own list begins. The end of a file is read first: from there every
//! tile is found by way of those that it is in, and nothing has to be in memory about the others.
//!
//! **Which blocks stand together** is for the maker to say, as long as they stand before the one that names them. `atlas_assembler`
//! puts two levels together: those of the faces' quarters right before those of the faces, and likewise from there on. So
//! somebody who has to wait for every read takes 32 KB more before each block, and has the next one with it more often than not.
//!
//! **What a hem has.** The cells of the neighbours on the same level. Where that one is not known so finely it has what the coarser
//! tile says there, for that is what is shown on the other side. Beyond a corner of the cube, where there is neither a
//! neighbour nor any ground, stands the tile's own cell at that corner once more, so that there is some class. It is not known ground.
//!
//! [`atlas_geo::cover`] has which questions a tile is told by, and how likely a yes is for each. The answers are packed by that, as
//! one number (an arithmetic code). It has two parts, both of 32 bits: how much is left (`range`, all bits set in the beginning), and
//! how far in it the number is (`code`, the first four bytes, the highest first). For a chance of `c` parts in 32768:
//!
//! 1. `bound` is `range / 32768 * c`. If `code` is less it is a yes, and `range` becomes `bound`. Else it is a no, and `bound` is
//!    taken off both.
//! 2. While `range` is below 2^24, both are multiplied by 256, and the next byte is added to `code`.
//!
//! Zeros at the end of a block are left out: behind its last byte there are as many as are asked for. (Many numbers say
//! the same answers, and any of them will do. So a tile can be written in more ways than one.)

use crate::reader::Reader;
use crate::{Refused, Why, sums};
use alloc::{string::String, vec::Vec};
use atlas_geo::cover::{Answers, CLASSES, Cells, MAX_LEVELS, Room, WEIGHTS, WHOLE, chance, finer};
use atlas_geo::cube::{FACES, Tile};
use core::borrow::Borrow;
use core::ops::Range;

/// Bytes before the text, and those that say something about a tile.
const HEAD: usize = 9;
const ENTRY: usize = 7;
/// What stands before the entries.
const PLACE: usize = 5;
/// The end of a file.
const END: usize = PLACE + FACES as usize * ENTRY + 4;
/// Before the bytes of a block that has any.
const MORE: u32 = 16;

/// What is known of a tile before it is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    /// All of it is of one class, its hem and all that is finer in its place too. (If nothing is known of it, something may be of
    /// its hem.)
    All(u8),
    /// It has to be read.
    Block(Place),
}

/// Where the block of a tile is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    at: u64,
    long: u32,
    sum: u32,
}

impl Place {
    /// The part of the file that has it.
    pub fn range(&self) -> Range<u64> {
        self.at..self.at + u64::from(self.long)
    }
}

/// What the beginning and the end of a file say about what covers the ground.
///
/// The tiles themselves are not here, nor where they are. Every tile says that of its quarters. So whoever wants one reads those that
/// it is in first, the whole face before all others, and keeps what comes out for as long as one of its quarters may be
/// wanted. Nothing changes here by that: several threads can ask at the same time.
///
/// ```no_run
/// use atlas_gate::{Cover, Ground, Refused, UnpackedCover};
/// use atlas_geo::cube::Tile;
/// # fn f(size: u64, tile: Tile, part: impl Fn(core::ops::Range<u64>) -> Vec<u8>) -> Result<(), Refused> {
/// let first = part(0..size.min(Cover::FIRST as u64));
/// let cover = Cover::new(&first, &part(Cover::end(size)), size)?;
/// let (mut room, mut above) = (Default::default(), None);
/// for level in 0..=tile.level {
///     let part_of = tile.above(level);
///     match cover.ground(part_of, above.as_ref())? {
///         Some(Ground::Block(place)) => {
///             let mut own = UnpackedCover::default();
///             cover.read(part_of, &part(place.range()), above.as_ref(), &mut room, &mut own)?;
///             above = Some(own);
///         }
///         // All of one class, or as fine as it is known here.
///         Some(Ground::All(_)) | None => break,
///     }
/// }
/// # Ok(())
/// # }
/// ```
pub struct Cover {
    levels: u8,
    notice: String,
    weights: Vec<i8>,
    faces: [Ground; FACES as usize],
    /// The sum of the beginning and the end, in which those of the faces are. It tells this file from others.
    sum: u32,
}

impl Cover {
    /// Longer than this no beginning of a file is. Whoever has read so many bytes of it has all.
    pub const FIRST: usize = HEAD + Self::NOTICE + WEIGHTS;
    /// So many bytes the text about whose data it is may have.
    pub const NOTICE: usize = 1000;
    /// More bytes no block of a tile has. For each of its cells there are eleven questions at the most, and none of their answers takes more
    /// than 13 bits: that is 1.19 MB. (The longest of a real map had 4 KB.)
    pub const LONGEST: u32 = 1_200_000;

    /// Where the end of a file is that has to be read, if the file has so many bytes.
    pub fn end(size: u64) -> Range<u64> {
        size.saturating_sub(END as u64)..size
    }

    /// Reads the beginning and the end of a file that has `size` bytes. `first` may be more than its beginning, `last` is what
    /// is at [`Cover::end`].
    ///
    /// It takes twice as much memory as the beginning of a file has bytes, and that has [`Cover::FIRST`] at the most.
    pub fn new(first: &[u8], last: &[u8], size: u64) -> Result<Self, Refused> {
        let refuse = |at: usize, why: Why| Err(Refused { at, why });
        let mut r = Reader { input: first, at: 0, short: Why::Truncated };
        if r.bytes(5)? != b"COVER" {
            return refuse(0, Why::Malformed("something else than what covers the ground"));
        }
        if r.bytes(1)? != [1] {
            return refuse(5, Why::Unsupported("another version than 1"));
        }
        let levels = r.bytes(1)?[0];
        if levels == 0 || levels > MAX_LEVELS {
            return refuse(6, Why::Malformed("no such number of levels"));
        }
        let count = usize::from(r.u16()?);
        if count > Self::NOTICE {
            return refuse(7, Why::TooLarge);
        }
        let text = core::str::from_utf8(r.bytes(count)?).ok();
        let Some(notice) = text.filter(|text| !text.is_empty() && !text.contains(char::is_control)) else {
            return refuse(HEAD, Why::Malformed("a text about whose data it is that is none"));
        };
        let numbers = r.bytes(WEIGHTS)?;
        let head = &first[..r.at];

        let place = |i: usize| usize::try_from(size).unwrap_or(usize::MAX).saturating_sub(END - i);
        if size < (head.len() + END) as u64 || last.len() != END {
            return refuse(last.len().min(first.len()), Why::Truncated);
        }
        let (faces, sum) = last.split_at(END - 4);
        if sums::crc32(&[head, faces].concat()).to_le_bytes() != sum {
            return refuse(place(END - 4), Why::Damaged);
        }
        let faces = entries::<{ FACES as usize }>(faces, size - END as u64).map_err(|(at, why)| Refused { at: place(at), why })?;
        let behind =
            faces.iter().filter_map(|ground| if let Ground::Block(place) = ground { Some(place.range().end) } else { None }).next_back();
        if behind.is_some_and(|end| end != size - END as u64) {
            return refuse(place(0), Why::Malformed("something between the last block and the end"));
        }
        let sum = u32::from_le_bytes(sum.try_into().unwrap_or_default());
        let weights = numbers.iter().map(|number| *number as i8).collect();
        Ok(Self { levels, notice: notice.into(), weights, faces, sum })
    }

    /// There is no tile on a finer level. (Here and there may be none on the last ones either.)
    pub fn levels(&self) -> u8 {
        self.levels
    }

    /// Whose data it is. Whoever shows it has to say so.
    pub fn notice(&self) -> &str {
        &self.notice
    }

    /// What is known about a tile before it is read. `above` is the tile that it is a quarter of. A whole face has none.
    /// `None`: nothing finer than that is known there.
    pub fn ground(&self, tile: Tile, above: Option<&UnpackedCover>) -> Result<Option<Ground>, Refused> {
        if tile.level >= self.levels || tile.face >= FACES || tile.x >> tile.level != 0 || tile.y >> tile.level != 0 {
            return Err(MISSING);
        }
        let (coarser, quarter) = tile.within().unzip();
        // With another tile, or with one of another file, nothing right would come out. Nor with an empty one for a face, which is a
        // quarter of nothing.
        if above.map(|above| above.is) != coarser.map(|coarser| Some((coarser, self.sum))) {
            return Err(MISSING);
        }
        Ok(match above.zip(quarter) {
            None => Some(self.faces[usize::from(tile.face)]),
            Some((above, quarter)) => above.quarters.map(|quarters| quarters[quarter as usize & 3]),
        })
    }

    /// Unpacks a tile. `bytes` are those at its [`Place::range`], and `above` is the tile that it is a quarter of. What comes out
    /// is in `out`, which is nothing if the tile is refused.
    ///
    /// No memory is taken.
    pub fn read<'o>(
        &self,
        tile: Tile,
        bytes: &[u8],
        above: Option<&UnpackedCover>,
        room: &mut Room,
        out: &'o mut UnpackedCover,
    ) -> Result<&'o Cells, Refused> {
        out.is = None;
        let Some(Ground::Block(place)) = self.ground(tile, above)? else { return Err(MISSING) };
        let start = usize::try_from(place.at).unwrap_or(usize::MAX);
        let refuse = |at: usize, why: Why| Err(Refused { at: start.saturating_add(at), why });
        let long = place.long as usize;
        if bytes.len() < long {
            return refuse(bytes.len(), Why::Truncated);
        }
        if bytes.len() > long {
            return refuse(long, Why::Malformed("more bytes than the tile has"));
        }
        if sums::crc32(bytes) != place.sum {
            return refuse(0, Why::Damaged);
        }
        let mut at = 1;
        out.quarters = match bytes.first() {
            Some(0) => None,
            Some(1) if tile.level + 1 == self.levels => return refuse(0, Why::Malformed("quarters behind the last level")),
            Some(1) => {
                at += PLACE + 4 * ENTRY;
                let Some(list) = bytes.get(1..at) else { return refuse(long, Why::Truncated) };
                // They stand before it, so from tile to tile there is an end.
                match entries::<4>(list, place.at) {
                    Ok(quarters) => Some(quarters),
                    Err((at, why)) => return refuse(1 + at, why),
                }
            }
            _ => return refuse(0, Why::Malformed("quarters that are neither there nor not")),
        };
        let answers = bytes.get(at..).unwrap_or_default();
        if answers.last() == Some(&0) {
            return refuse(long - 1, Why::Malformed("a zero at the end that is not needed"));
        }
        let Some(weights) = self.weights.first_chunk() else { return Err(MISSING) };
        let mut packed = Packed { weights, input: answers, at: 4, range: u32::MAX, code: 0 };
        packed.code = (0..4).fold(0, |code, i| code << 8 | u32::from(answers.get(i).copied().unwrap_or(0)));
        finer(above.map(|above| &above.cells), tile.within().map_or(0, |(_, quarter)| quarter), &mut packed, room, &mut out.cells);
        if packed.at < answers.len() {
            return refuse(at + packed.at, Why::Malformed("more answers than questions"));
        }
        out.is = Some((tile, self.sum));
        Ok(&out.cells)
    }

    /// For somebody who has the whole file in memory.
    pub fn whole(file: &[u8]) -> Result<Self, Refused> {
        let end = Self::end(file.len() as u64);
        Self::new(file, &file[end.start as usize..], file.len() as u64)
    }
}

/// What `N` tiles are whose blocks follow each other, and end before a place in the file.
fn entries<const N: usize>(list: &[u8], before: u64) -> Result<[Ground; N], (usize, Why)> {
    let number = |bytes: &[u8]| bytes.iter().rev().fold(0, |number, byte| number << 8 | u64::from(*byte));
    let mut at = number(&list[..PLACE]);
    let mut grounds = [Ground::All(0); N];
    for (i, (entry, ground)) in list[PLACE..].chunks_exact(ENTRY).zip(&mut grounds).enumerate() {
        let (what, sum) = (number(&entry[..3]) as u32, number(&entry[3..]) as u32);
        let refuse = |why: &'static str| Err((PLACE + i * ENTRY, Why::Malformed(why)));
        *ground = if what > MORE + Cover::LONGEST {
            return Err((PLACE + i * ENTRY, Why::TooLarge));
        } else if what > MORE {
            let place = Place { at, long: what - MORE, sum };
            at += u64::from(place.long);
            Ground::Block(place)
        } else if what >= u32::from(CLASSES) {
            return refuse("a class that there is not");
        } else if sum != 0 {
            return refuse("a checksum of nothing");
        } else {
            Ground::All(what as u8)
        };
    }
    // The first number says nothing if there is no block, and has to be 0 then.
    let none = grounds.iter().all(|ground| matches!(ground, Ground::All(_)));
    if at > before || none && at != 0 { Err((0, Why::Malformed("blocks that are not where they should be"))) } else { Ok(grounds) }
}

/// The cells of a tile that was unpacked, which one it is, and what its quarters are.
#[derive(Clone, Debug)]
pub struct UnpackedCover {
    /// The tile, and the sum of the file that it is out of.
    is: Option<(Tile, u32)>,
    cells: Cells,
    quarters: Option<[Ground; 4]>,
}

impl Default for UnpackedCover {
    /// No tile, but all the memory for one.
    fn default() -> Self {
        Self { is: None, cells: Cells::all(0), quarters: None }
    }
}

impl UnpackedCover {
    /// Which tile it is. `None`: nothing has been unpacked yet, or the last one was refused.
    pub fn tile(&self) -> Option<Tile> {
        self.is.map(|(tile, _)| tile)
    }

    pub fn cells(&self) -> Option<&Cells> {
        self.is.map(|_| &self.cells)
    }

    /// What its quarters are, as [`Tile::quarter`] counts them. `None`: nothing finer is known.
    pub fn quarters(&self) -> Option<[Ground; 4]> {
        self.is.and(self.quarters)
    }
}

/// What a file has for a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Covered<'a> {
    /// The tile is of one class, with its hem and all that is finer in its place.
    All(u8),
    Cells(&'a Cells),
    /// It is known only as fine as a tile of this level, which it is in.
    Coarser(u8),
}

/// Goes from tile to tile of a file that is in memory. The last one of each level stays, so to one that is near it is not far.
/// Both what is known of the file and the file can be borrowed, or belong to it.
pub struct CoverWay<C, F> {
    cover: C,
    file: F,
    tiles: Vec<UnpackedCover>,
    room: Room,
}

impl<C: Borrow<Cover>, F: AsRef<[u8]>> CoverWay<C, F> {
    /// `file` is the one that this is the cover of.
    pub fn new(cover: C, file: F) -> Self {
        let tiles = (0..cover.borrow().levels).map(|_| UnpackedCover::default()).collect();
        Self { cover, file, tiles, room: Room::default() }
    }

    /// What there is for a tile.
    pub fn to(&mut self, tile: Tile) -> Result<Covered<'_>, Refused> {
        let (cover, file): (&Cover, &[u8]) = (self.cover.borrow(), self.file.as_ref());
        if tile.level >= cover.levels {
            return Err(MISSING);
        }
        // From the finest on that is there.
        let there = (0..=tile.level).rev().find(|level| self.tiles[usize::from(*level)].tile() == Some(tile.above(*level)));
        for level in there.map_or(0, |level| level + 1)..=tile.level {
            let part = tile.above(level);
            let (above, own) = self.tiles.split_at_mut(usize::from(level));
            let above = above.last();
            let place = match cover.ground(part, above)? {
                None => return Ok(Covered::Coarser(level - 1)),
                Some(Ground::All(class)) => return Ok(Covered::All(class)),
                Some(Ground::Block(place)) => place.range(),
            };
            let place = usize::try_from(place.start).ok().zip(usize::try_from(place.end).ok());
            let bytes = place.and_then(|(start, end)| file.get(start..end));
            let bytes = bytes.ok_or(Refused { at: file.len(), why: Why::Truncated })?;
            cover.read(part, bytes, above, &mut self.room, &mut own[0])?;
        }
        self.tiles[usize::from(tile.level)].cells().map(Covered::Cells).ok_or(MISSING)
    }
}

const MISSING: Refused = Refused { at: 0, why: Why::Missing };

/// Takes the answers out of the bytes of a tile.
struct Packed<'a> {
    weights: &'a [i8; WEIGHTS],
    input: &'a [u8],
    /// Where the next byte is. Beyond the end there are zeros.
    at: usize,
    range: u32,
    code: u32,
}

impl Answers for Packed<'_> {
    #[inline(always)]
    fn are<const N: usize>(&mut self, _: u8, _: Range<usize>, _: Range<usize>, by: [usize; N]) -> bool {
        let sum = by.iter().map(|place| i32::from(self.weights[*place])).sum();
        let bound = self.range / WHOLE * chance(sum);
        let yes = self.code < bound;
        if yes {
            self.range = bound;
        } else {
            self.range -= bound;
            self.code -= bound;
        }
        while self.range < 1 << 24 {
            self.range <<= 8;
            self.code = self.code << 8 | u32::from(self.input.get(self.at).copied().unwrap_or(0));
            self.at += 1;
        }
        yes
    }
}
