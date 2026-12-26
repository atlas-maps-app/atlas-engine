//! Photos of the ground in tiles, in the engine's own file format. `assembler/src/photos.rs` writes it.
//!
//! ```text
//! file    "PHOTOS", 1 (the version)                            7 bytes
//!         bytes of the whole file                              u40
//!         levels                                               1 byte
//!         where they are: the south, the west, the north,
//!         the east, in steps of 1e-7 degrees                   4 x i32
//!         steps of brightness and of the differences           2 x u16
//!         how many bytes three texts have                      3 x u16
//!         the texts: the name of the place, when the photos
//!         are from, whose they are                             UTF-8 that is seen
//!         with what the chances begin                          u8 each
//!         the six faces: where the first of their blocks is    u40
//!                        what each is                          6 x 7 bytes
//!         CRC-32 of all of this                                u32
//!         the blocks of tiles, those of quarters before the one of the tile that they are quarters of
//! what a tile is
//!         0: there is no photo in its place, nor a finer one
//!         or how many bytes its block has                      u24
//!         CRC-32 of its block. If it has none: 0               u32
//! block   1: there are quarters, 2: there are photos,
//!         3: both                                              1 byte
//!         for 1 and 3: where the first of their blocks is      u40
//!                      what each of the four is                4 x 7 bytes
//!         for 2 and 3: the answers that tell the tile
//! ```
//!
//! All numbers have their lowest byte first. Places count from the beginning of the file. The blocks of the four quarters of a tile
//! follow each other, and so do those of the faces, which are the last ones.
//!
//! **Whoever wants to know what a file is reads [`Photos::FIRST`] bytes of it**, and no more: which place it shows, how finely, how large it is,
//! from when, and whose photos they are. That is enough for a question before somebody gets the rest of it.
//!
//! [`atlas_geo::photo`] has which questions a tile is told by, and how the chances learn. The answers are packed as those of `cover.rs` are, and a question
//! for which a yes is as likely as a no has a chance of 16384. Zeros at the end of a block are left out there as well.

use crate::answers::Answers;
use crate::reader::Reader;
use crate::{Refused, Why, is_seen, sums};
use alloc::{string::String, vec::Vec};
use atlas_geo::Place;
use atlas_geo::cube::{FACES, Tile};
use atlas_geo::photo::{self, Cells, Chances, MAX_LEVELS, MAX_STEP, PLACES, Room, WHOLE, finer};
use core::borrow::Borrow;
use core::ops::Range;

/// Bytes before the texts, those that say something about a tile, and those before a list of these.
const HEAD: usize = 39;
const ENTRY: usize = 7;
const PLACE: usize = 5;
/// Behind the texts.
const TAIL: usize = PLACES + PLACE + FACES as usize * ENTRY + 4;
/// So many bytes the texts may have: name, day, credit.
const TEXTS: [usize; 3] = [100, 100, 1000];

/// Where the block of a tile is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhotoPlace {
    at: u64,
    long: u32,
    sum: u32,
}

impl PhotoPlace {
    /// The part of the file that has it.
    pub fn range(&self) -> Range<u64> {
        self.at..self.at + u64::from(self.long)
    }
}

/// What the beginning of a file says about the photos in it.
///
/// Where the tiles are is said by those that they are quarters of, as in [`Cover`](crate::Cover). So whoever wants one reads those that it is in
/// first, the whole face before all others, and needs them anyway: a tile is told after the coarser one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Photos {
    bytes: u64,
    levels: u8,
    frame: [Place; 2],
    steps: [u16; 2],
    texts: [String; 3],
    first: [u8; PLACES],
    faces: [Option<PhotoPlace>; FACES as usize],
    /// The sum of the beginning, in which those of the faces are. It tells this file from others.
    sum: u32,
}

impl Photos {
    /// Longer than this no beginning of a file is. Whoever has read so many bytes of it has all.
    pub const FIRST: usize = HEAD + TEXTS[0] + TEXTS[1] + TEXTS[2] + TAIL;
    /// More bytes no block of a tile has. (The longest of a real photo had 40 KB.)
    pub const LONGEST: u32 = 1 << 20;

    /// Reads the beginning of a file that has `size` bytes. `first` may be more than that.
    ///
    /// It takes as much memory as its texts have bytes.
    pub fn new(first: &[u8], size: u64) -> Result<Self, Refused> {
        let refuse = |at: usize, why: Why| Err(Refused { at, why });
        let mut r = Reader { input: first, at: 0, short: Why::Truncated };
        if r.bytes(6)? != b"PHOTOS" {
            return refuse(0, Why::Malformed("something else than photos"));
        }
        if r.bytes(1)? != [1] {
            return refuse(6, Why::Unsupported("another version than 1"));
        }
        let bytes = number(r.bytes(PLACE)?);
        let levels = r.bytes(1)?[0];
        let mut frame = [0; 4];
        for degrees in &mut frame {
            *degrees = r.u32()? as i32;
        }
        let steps = [r.u16()?, r.u16()?];
        let long = [r.u16()?, r.u16()?, r.u16()?].map(usize::from);
        if let Some(i) = (0..3).find(|i| long[*i] > TEXTS[*i]) {
            return refuse(HEAD - 6 + 2 * i, Why::TooLarge);
        }
        let mut texts = [""; 3];
        for (text, long) in texts.iter_mut().zip(long) {
            let at = r.at;
            let own = core::str::from_utf8(r.bytes(long)?).ok();
            let Some(own) = own.filter(|own| is_seen(own)) else {
                return refuse(at, Why::Malformed("a text that is none"));
            };
            *text = own;
        }
        let first_chances = r.bytes(PLACES)?;
        let faces = r.at;
        let list = r.bytes(PLACE + FACES as usize * ENTRY)?;
        let end = r.at;
        let sum = r.u32()?;
        // (Whatever else is wrong with it: a file that was damaged on its way is no file of a stranger.)
        if sums::crc32(&first[..end]) != sum {
            return refuse(end, Why::Damaged);
        }
        if bytes != size {
            return refuse(7, if bytes > size { Why::Truncated } else { Why::Malformed("more bytes than it says") });
        }
        if levels == 0 || levels > MAX_LEVELS {
            return refuse(12, Why::Malformed("no such number of levels"));
        }
        let [Some(low), Some(high)] = [[frame[0], frame[1]], [frame[2], frame[3]]].map(|[lat, lon]| Place::new(lat, lon)) else {
            return refuse(13, Why::Malformed("a place that is not on the globe"));
        };
        // (From the west to the east it may go over the line where the date changes.)
        if low.lat() >= high.lat() || low.lon() == high.lon() {
            return refuse(13, Why::Malformed("a place without any ground"));
        }
        if let Some(i) = steps.iter().position(|step| *step == 0 || *step > MAX_STEP) {
            return refuse(29 + 2 * i, Why::Malformed("steps that nothing can be told in"));
        }
        let start = r.at as u64;
        let faces = entries::<{ FACES as usize }>(list, start..size).map_err(|(at, why)| Refused { at: faces + at, why })?;
        if faces.iter().flatten().next_back().map_or(start, |last| last.range().end) != size {
            return refuse(HEAD, Why::Malformed("something behind the last block"));
        }
        let first = first_chances.try_into().unwrap_or([0; PLACES]);
        Ok(Self { bytes, levels, frame: [low, high], steps, texts: texts.map(String::from), first, faces, sum })
    }

    /// How large the file is.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// There is no tile on a finer level. (Here and there may be none on the last ones either.)
    pub fn levels(&self) -> u8 {
        self.levels
    }

    /// Where the photos are: between the south-west and the north-east.
    pub fn frame(&self) -> [Place; 2] {
        self.frame
    }

    /// What that place is called.
    pub fn name(&self) -> &str {
        &self.texts[0]
    }

    /// When they were taken, as their maker says it.
    pub fn when(&self) -> &str {
        &self.texts[1]
    }

    /// Whose they are. Whoever shows them has to say so.
    pub fn notice(&self) -> &str {
        &self.texts[2]
    }

    /// Where the block of a tile is. `above` is the tile that it is a quarter of. A whole face has none.
    /// `None`: there is no photo in its place, nor a finer one.
    pub fn place(&self, tile: Tile, above: Option<&UnpackedPhoto>) -> Result<Option<PhotoPlace>, Refused> {
        if tile.level >= self.levels || tile.face >= FACES || tile.x >> tile.level != 0 || tile.y >> tile.level != 0 {
            return Err(MISSING);
        }
        let (coarser, quarter) = tile.within().unzip();
        // With another tile, or with one of another file, nothing right would come out.
        if above.map(|above| above.is) != coarser.map(|coarser| Some((coarser, self.sum))) {
            return Err(MISSING);
        }
        Ok(match above.zip(quarter) {
            None => self.faces[usize::from(tile.face)],
            Some((above, quarter)) => above.quarters[quarter as usize & 3],
        })
    }

    /// Unpacks a tile. `bytes` are those at its [`PhotoPlace::range`], and `above` is the tile that it is a quarter of. What comes out
    /// is in `out`, which is nothing if the tile is refused.
    ///
    /// No memory is taken.
    pub fn read<'o>(
        &self,
        tile: Tile,
        bytes: &[u8],
        above: Option<&UnpackedPhoto>,
        room: &mut Room,
        out: &'o mut UnpackedPhoto,
    ) -> Result<&'o Cells, Refused> {
        out.is = None;
        let Some(place) = self.place(tile, above)? else { return Err(MISSING) };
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
        let what = bytes.first().copied().unwrap_or(0);
        if !(1..=3).contains(&what) {
            return refuse(0, Why::Malformed("a tile that is not known here"));
        }
        let mut at = 1;
        out.quarters = [None; 4];
        if what & 1 != 0 {
            if tile.level + 1 == self.levels {
                return refuse(0, Why::Malformed("quarters behind the last level"));
            }
            at += PLACE + 4 * ENTRY;
            let Some(list) = bytes.get(1..at) else { return refuse(long, Why::Truncated) };
            // They stand before it, so from tile to tile there is an end.
            match entries::<4>(list, 0..place.at) {
                Ok(quarters) if quarters == [None; 4] => return refuse(1, Why::Malformed("quarters of which there is none")),
                Ok(quarters) => out.quarters = quarters,
                Err((at, why)) => return refuse(1 + at, why),
            }
        }
        let is_some = what & 2 != 0;
        let answers = bytes.get(at..).unwrap_or_default();
        if answers.last() == Some(&0) {
            return refuse(long - 1, Why::Malformed("a zero at the end that is not needed"));
        }
        if !is_some && !answers.is_empty() {
            return refuse(at, Why::Malformed("more answers than questions"));
        }
        let mut told = Told { chances: Chances::new(&self.first), answers: Answers::new(answers) };
        let quarter = tile.within().map_or(0, |(_, quarter)| quarter);
        finer(above.map(|above| &above.cells), quarter, is_some, self.steps, &mut told, room, &mut out.cells);
        if let (true, Some(left)) = (is_some, told.answers.left()) {
            return refuse(at + left, Why::Malformed("more answers than questions"));
        }
        if is_some && !out.cells.is_some() {
            return refuse(at, Why::Malformed("photos of nothing"));
        }
        out.is = Some((tile, self.sum));
        Ok(&out.cells)
    }
}

/// The lowest byte first.
fn number(bytes: &[u8]) -> u64 {
    bytes.iter().rev().fold(0, |number, byte| number << 8 | u64::from(*byte))
}

/// Where the blocks of `N` tiles are, which follow each other in this part of the file.
fn entries<const N: usize>(list: &[u8], within: Range<u64>) -> Result<[Option<PhotoPlace>; N], (usize, Why)> {
    let first = number(&list[..PLACE]);
    let mut at = first;
    let mut places = [None; N];
    for (i, (entry, place)) in list[PLACE..].chunks_exact(ENTRY).zip(&mut places).enumerate() {
        let (long, sum) = (number(&entry[..3]) as u32, number(&entry[3..]) as u32);
        if long > Photos::LONGEST {
            return Err((PLACE + i * ENTRY, Why::TooLarge));
        }
        if long == 0 && sum != 0 {
            return Err((PLACE + i * ENTRY, Why::Malformed("a checksum of nothing")));
        }
        if long > 0 {
            *place = Some(PhotoPlace { at, long, sum });
            at += u64::from(long);
        }
    }
    // The first number says nothing if there is no block, and has to be 0 then.
    let is_right = if at == first { first == 0 } else { first >= within.start && at <= within.end };
    if is_right { Ok(places) } else { Err((0, Why::Malformed("blocks that are not where they should be"))) }
}

/// The cells of a tile that was unpacked, which one it is, and where its quarters are.
#[derive(Clone, Debug, Default)]
pub struct UnpackedPhoto {
    /// The tile, and the sum of the file that it is out of.
    is: Option<(Tile, u32)>,
    cells: Cells,
    quarters: [Option<PhotoPlace>; 4],
}

impl UnpackedPhoto {
    /// Which tile it is. `None`: nothing has been unpacked yet, or the last one was refused.
    pub fn tile(&self) -> Option<Tile> {
        self.is.map(|(tile, _)| tile)
    }

    pub fn cells(&self) -> Option<&Cells> {
        self.is.map(|_| &self.cells)
    }

    /// Which of its quarters have a block, as [`Tile::quarter`] counts them.
    pub fn quarters(&self) -> [bool; 4] {
        self.quarters.map(|place| self.is.and(place).is_some())
    }
}

/// Goes from tile to tile of a file that is in memory. The last one of each level stays, so to one that is near it is not far.
/// Both what is known of the file and the file can be borrowed, or belong to it.
pub struct PhotoWay<P, F> {
    photos: P,
    file: F,
    tiles: Vec<UnpackedPhoto>,
    room: Room,
}

impl<P: Borrow<Photos>, F: AsRef<[u8]>> PhotoWay<P, F> {
    /// `file` is the one that these are the photos of.
    pub fn new(photos: P, file: F) -> Self {
        let tiles = (0..photos.borrow().levels).map(|_| UnpackedPhoto::default()).collect();
        Self { photos, file, tiles, room: Room::default() }
    }

    /// What there is for a tile. `None`: neither photos nor finer ones.
    pub fn to(&mut self, tile: Tile) -> Result<Option<&UnpackedPhoto>, Refused> {
        let (photos, file): (&Photos, &[u8]) = (self.photos.borrow(), self.file.as_ref());
        if tile.level >= photos.levels {
            return Err(MISSING);
        }
        // From the finest on that is there.
        let there = (0..=tile.level).rev().find(|level| self.tiles[usize::from(*level)].tile() == Some(tile.above(*level)));
        for level in there.map_or(0, |level| level + 1)..=tile.level {
            let part = tile.above(level);
            let (above, own) = self.tiles.split_at_mut(usize::from(level));
            let above = above.last();
            let Some(place) = photos.place(part, above)? else { return Ok(None) };
            let Range { start, end } = place.range();
            let place = usize::try_from(start).ok().zip(usize::try_from(end).ok());
            let bytes = place.and_then(|(start, end)| file.get(start..end));
            let bytes = bytes.ok_or(Refused { at: file.len(), why: Why::Truncated })?;
            photos.read(part, bytes, above, &mut self.room, &mut own[0])?;
        }
        Ok(Some(&self.tiles[usize::from(tile.level)]))
    }
}

const MISSING: Refused = Refused { at: 0, why: Why::Missing };

/// Tells a tile out of its bytes.
struct Told<'a> {
    chances: Chances,
    answers: Answers<'a>,
}

impl photo::Answers for Told<'_> {
    #[inline(always)]
    fn is(&mut self, place: usize, _: bool) -> bool {
        let yes = self.answers.next(self.chances.of(place));
        self.chances.learn(place, yes);
        yes
    }

    #[inline(always)]
    fn either(&mut self, _: bool) -> bool {
        self.answers.next(WHOLE / 2)
    }
}
