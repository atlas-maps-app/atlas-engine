//! Heights of the ground out of GeoTIFF files, the kind in which NOAA gives away ETOPO 2022 and the
//! European Union the Copernicus DEM; and what covers it, as ESA gives away WorldCover ([`Classes`]). Surveys in metres
//! ([`Survey`]) and the height of the sea without tides ([`Geoid`]) are of the same kind, too.
//!
//! Such a file is a picture with one number in each of its cells: a height in metres, a 32-bit
//! float. It is cut into square tiles that are packed one by one. A file may be far larger than
//! memory, so nobody needs to have all of it there. Its beginning says where the tiles are, and
//! then they are read one after the other:
//!
//! ```no_run
//! # fn f(part: impl Fn(core::ops::Range<u64>) -> Vec<u8>, size: u64) -> Result<(), atlas_gate::Refused> {
//! let picture = atlas_gate::tiff::Picture::new(&part(0..size.min(1 << 20)), size, 16 << 20)?;
//! let mut room = atlas_gate::tiff::Room::default();
//! for tile in 0..picture.tiles() {
//!     let cells = picture.read(tile, &part(picture.range(tile)), &mut room)?;
//!     println!("{} m at {:?} degrees", cells.heights[0], picture.centre(cells.column, cells.row));
//! }
//! # Ok(())
//! # }
//! ```
//!
//! What is let in of TIFF 6.0, its technical note 3 and OGC GeoTIFF 1.1 is what these two write:
//! the lowest byte of a number first, 32-bit places in the file, one 32-bit float for each cell,
//! DEFLATE, the predictor for floats, and cells of equal degrees on WGS84, a whole number of them
//! in each. The number in a cell is the height itself, in metres. Any tag and any key that neither
//! of them has is refused. Known and passed over are descriptions ([`PASSED_OVER`]), and pictures
//! behind the first one that say that they are smaller copies of it.
//!
//! WorldCover's files are the same but for what is in a cell: one byte, the number of a class, as it is, without a
//! predictor. They have a table of colours besides, which is passed over.
//!
//! A survey is as swisstopo writes swissALTI3D and the Polar Geospatial Center the mosaic of ArcticDEM: its cells are so many metres
//! wide in a plane ([`Plane`]), it is packed as LZW, and it says which number stands in a cell that has no height. The second is a file
//! for more than 4 GB, in which places have 64 bits.
//!
//! And a photo ([`Photo`]) is as swisstopo writes SWISSIMAGE: in the same plane, with three colours in a cell, packed as JPEG.

use crate::lzw;
use crate::reader::Reader;
use crate::{DENSEST, Refused, Why, zlib};
use alloc::vec::Vec;
use atlas_geo::{cover, heights};
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;
use core::ops::{Range, RangeInclusive};

mod photo;
mod survey;
pub use photo::{Photo, Shown};
pub use survey::{Plane, Survey, Surveyed};

/// No ground is lower or higher than that, in metres.
const POSSIBLE: RangeInclusive<f32> = *heights::POSSIBLE.start() as f32..=*heights::POSSIBLE.end() as f32;

/// Nor is the geoid. (It is [between 106 m below the ellipsoid and 85 m above it](https://en.wikipedia.org/wiki/Geoid).)
const GEOID_POSSIBLE: RangeInclusive<f32> = -110.0..=90.0;

/// What heights may be over, by its number in the list of the EPSG: the geoid EGM2008; and the ellipsoid of WGS84, over which the geoid is.
const EGM2008: u16 = 3855;
const WGS84: u16 = 4979;

// What has to be said about a picture.
const COLUMNS: u16 = 256;
const ROWS: u16 = 257;
const TILE_COLUMNS: u16 = 322;
const TILE_ROWS: u16 = 323;
const TILES_AT: u16 = 324;
const TILE_BYTES: u16 = 325;
/// What has to be done to its bytes to pack them well. 1 is nothing, 3 is for floats.
const PREDICTOR: u16 = 317;
/// How large a cell is, in degrees or metres.
const SCALE: u16 = 33_550;
/// Which place of the picture is where on the Earth.
const TIE: u16 = 33_922;
/// What these degrees are, or metres.
const KEYS: u16 = 34_735;
/// What stands in a cell without a height, if the picture may have such.
const NOTHING: u16 = 42_113;
/// Notes of the program that wrote it.
const NOTES: u16 = 42_112;
/// What is in these if they say how a number becomes a height in metres: by what it has to be
/// multiplied, what has to be added, or which unit it has.
const ROLE: &[u8] = b"role";
/// The one that says what is so anyway.
const METRES: &[u8] = b"role=\"unittype\">metre<";
const NOT_AS_THEY_ARE: Why = Why::Unsupported("numbers that are not the heights themselves");
/// What a further picture is. 1 is a smaller copy of the first.
const COPY: u16 = 254;

const USED: [u16; 11] = [COLUMNS, ROWS, TILE_COLUMNS, TILE_ROWS, TILES_AT, TILE_BYTES, SCALE, TIE, KEYS, NOTES, NOTHING];

/// Tags that can have one value only, and what is wrong if they have another one.
type Fixed = &'static [(u16, u32, Why)];
const DEFLATE: (u16, u32, Why) = (259, 8, Why::Unsupported("another compression than DEFLATE"));
const MORE_THAN_ONE: Why = Why::Unsupported("more than one number in a cell");
const NO_FLOATS: Why = Why::Unsupported("heights that are not 32-bit floats");
const NO_BYTES: Why = Why::Unsupported("classes that are not one byte each");
const FOR_FLOATS: (u16, u32, Why) = (PREDICTOR, 3, Why::Unsupported("another predictor than the one for floats"));

/// What has to be so in all pictures of a kind.
struct Kind {
    fixed: Fixed,
    /// Tags that may be there besides.
    others: &'static [u16],
    /// Bytes of a cell.
    cell: u64,
    /// What may be said in the notes about the numbers in the cells.
    roles: &'static [&'static [u8]],
    /// The most bytes that one in the file can stand for, and how many a tile of so many has there at most if whoever packed it was not
    /// careless.
    densest: u64,
    packed: fn(u64) -> u64,
    /// Whether it may be a file for more than 4 GB.
    large: bool,
}

const HEIGHTS: Kind = Kind {
    fixed: &[(258, 32, NO_FLOATS), DEFLATE, (277, 1, MORE_THAN_ONE), (284, 1, MORE_THAN_ONE), FOR_FLOATS, (339, 3, NO_FLOATS)],
    others: &[],
    cell: 4,
    roles: &[],
    densest: DENSEST,
    packed: |bytes| bytes.saturating_add(bytes / 100 + 100),
    large: false,
};
const CLASSES: Kind = Kind {
    fixed: &[
        (258, 8, NO_BYTES),
        DEFLATE,
        (277, 1, MORE_THAN_ONE),
        (284, 1, MORE_THAN_ONE),
        (PREDICTOR, 1, Why::Unsupported("classes that are told by the one before")),
        (339, 1, NO_BYTES),
    ],
    others: &[COLOURS],
    cell: 1,
    ..HEIGHTS
};
const GEOID: Kind = Kind {
    // (Its numbers stand plane by plane, of which there is one.)
    fixed: &[(258, 32, NO_FLOATS), DEFLATE, (277, 1, MORE_THAN_ONE), (284, 2, MORE_THAN_ONE), FOR_FLOATS, (339, 3, NO_FLOATS)],
    roles: &[METRES, b"role=\"description\">geoid_undulation<"],
    ..HEIGHTS
};
const SURVEY: Kind = Kind {
    fixed: &[
        (258, 32, NO_FLOATS),
        (259, 5, Why::Unsupported("another compression than LZW")),
        (277, 1, MORE_THAN_ONE),
        (284, 1, MORE_THAN_ONE),
        (339, 3, NO_FLOATS),
    ],
    others: &[PREDICTOR],
    roles: &[METRES],
    densest: lzw::DENSEST,
    // (No byte takes more than 12 bits.)
    packed: |bytes| bytes.saturating_add(bytes / 2 + 100),
    large: true,
    ..HEIGHTS
};
/// The colours in which a program should show the classes.
const COLOURS: u16 = 320;

/// Tags that say nothing about the heights: which end of the numbers is white, a description, when it
/// was written, and whose it is, and the numbers and texts that keys point to.
const PASSED_OVER: [u16; 6] = [262, 270, 306, 33_432, 34_736, 34_737];

// Kinds of numbers.
const TEXT: u16 = 2;
const U16: u16 = 3;
const U32: u16 = 4;
/// Two whole numbers, the first of which has to be divided by the second.
const PARTS: u16 = 5;
/// Bytes of which TIFF does not say what they are.
const BYTES: u16 = 7;
const F64: u16 = 12;
/// Only in a file for more than 4 GB.
const U64: u16 = 16;

/// How many bytes a number of a kind has.
const fn long(kind: u16) -> usize {
    match kind {
        TEXT | BYTES => 1,
        U16 => 2,
        U32 => 4,
        _ => 8,
    }
}

/// What a file says about one thing: so many numbers of a kind.
#[derive(Clone, Copy)]
struct Entry {
    tag: u16,
    kind: u16,
    count: u64,
    /// Where it is in the file, and where its numbers are.
    at: usize,
    numbers: usize,
}

/// More are not needed.
const MOST: usize = 40;

/// The numbers that a file has about its picture, and where in the file they stand.
struct Directory<'a> {
    head: &'a [u8],
    /// What is wrong if something is behind that.
    short: Why,
    /// Whether places and counts have 64 bits.
    large: bool,
    entries: [Entry; MOST],
    count: usize,
    /// Behind the last of them.
    end: usize,
    /// Where the next one is, or 0.
    next: usize,
}

/// A place in a file, or how much there is of something. (What is too large is beyond the end of every file.)
fn place(r: &mut Reader<'_>, large: bool) -> Result<usize, Refused> {
    Ok(usize::try_from(if large { r.u64()? } else { r.u32()?.into() }).unwrap_or(usize::MAX))
}

impl<'a> Directory<'a> {
    /// The first one in a file of `size` bytes, whose beginning is `head`. It may be one for more than 4 GB if `large` says so.
    fn first(head: &'a [u8], size: u64, large: bool) -> Result<Self, Refused> {
        let refuse = |at: usize, why: Why| Err(Refused { at, why });
        // The file may be whole all the same.
        let elsewhere = Why::Unsupported("a picture that is not described at the beginning of its file");
        let short = if (head.len() as u64) < size { elsewhere } else { Why::Truncated };
        let mut r = Reader { input: head, at: 0, short };
        let large = match r.bytes(4)? {
            b"II*\0" => false,
            b"II+\0" if large => {
                if r.bytes(4)? != [8, 0, 0, 0] {
                    return refuse(4, Why::Malformed("places in the file of another size than 8 bytes"));
                }
                true
            }
            [b'M', b'M', ..] => return refuse(0, Why::Unsupported("numbers whose highest byte is first")),
            b"II+\0" => return refuse(0, Why::Unsupported("a file for more than 4 GB")),
            _ => return refuse(0, Why::Malformed("something else than a TIFF file")),
        };
        let at = place(&mut r, large)?;
        Self::read(head, short, large, at)
    }

    /// The one that stands at a place.
    fn read(head: &'a [u8], short: Why, large: bool, at: usize) -> Result<Self, Refused> {
        let refuse = |at: usize, why: Why| Err(Refused { at, why });
        let mut r = Reader { input: head, at, short };
        let count = if large { place(&mut r, true)? } else { usize::from(r.u16()?) };
        let nothing = Entry { tag: 0, kind: 0, count: 0, at: r.at, numbers: r.at };
        let mut all = Self { head, short, large, entries: [nothing; MOST], count, end: 0, next: 0 };
        if count > MOST {
            return refuse(at, Why::Unsupported("more tags than are known here"));
        }
        let mut before = 0;
        for entry in &mut all.entries[..count] {
            let at = r.at;
            let (tag, kind) = (r.u16()?, r.u16()?);
            let count = if large { r.u64()? } else { r.u32()?.into() };
            if tag <= before {
                return refuse(at, Why::Malformed("tags that are not in order"));
            }
            before = tag;
            if !(matches!(kind, TEXT | U16 | U32 | PARTS | BYTES | F64) || large && kind == U64) {
                return refuse(at + 2, Why::Unsupported("another kind of number"));
            }
            // Up to four bytes stand here, or eight; more of them somewhere else.
            let (here, room) = (r.at, if large { 8 } else { 4 });
            let elsewhere = (long(kind) as u64).saturating_mul(count) > room;
            let numbers = if elsewhere { place(&mut r, large)? } else { here };
            r.at = here + room as usize;
            *entry = Entry { tag, kind, count, at, numbers };
        }
        all.next = place(&mut r, large)?;
        all.end = r.at;
        Ok(all)
    }

    fn entry(&self, tag: u16) -> Option<Entry> {
        self.entries[..self.count].iter().copied().find(|entry| entry.tag == tag)
    }

    /// The bytes of the numbers that a tag has, which are `count` of a certain kind.
    fn numbers(&self, tag: u16, kind: u16, count: u64) -> Result<(Entry, &'a [u8]), Refused> {
        let entry = self.entry(tag).ok_or(Refused { at: self.end, why: Why::Missing })?;
        if entry.kind != kind {
            return Err(Refused { at: entry.at + 2, why: Why::Unsupported("another kind of number") });
        }
        if entry.count != count {
            return Err(Refused { at: entry.at + 4, why: Why::Malformed("another count of numbers than there should be") });
        }
        // It is no more than there are bytes, or there are not enough of them.
        let mut r = Reader { input: self.head, at: entry.numbers, short: self.short };
        Ok((entry, r.bytes(usize::try_from(count).unwrap_or(usize::MAX).saturating_mul(long(kind)))?))
    }

    /// Whole numbers of a tag, each in so many bytes: 4, or 8 in a file for more than 4 GB that has them so.
    fn places(&self, tag: u16, count: u64) -> Result<(Entry, &'a [u8], usize), Refused> {
        let kind = if self.large && self.entry(tag).is_some_and(|entry| entry.kind == U64) { U64 } else { U32 };
        let (entry, bytes) = self.numbers(tag, kind, count)?;
        Ok((entry, bytes, long(kind)))
    }
}

/// How a picture is cut into tiles, and where these are in the file.
struct Cut<P> {
    columns: u32,
    rows: u32,
    side: u32,
    nothing: Option<f32>,
    parts: Vec<P>,
}

/// Where the tiles of a picture of heights are in its file, and where its cells are on the Earth.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    /// Cells from west to east, and from north to south.
    pub columns: u32,
    pub rows: u32,
    /// Cells along a side of a tile.
    pub side: u32,
    /// Cells in a degree of longitude, and in one of latitude.
    pub per_degree: [u32; 2],
    /// Where the centre of the first cell is, in halves of a cell: how far east of Greenwich, and
    /// how far north of the equator. (The first cell is the one farthest to the north and west.)
    pub first: [i32; 2],
    /// What stands in a cell without a height.
    nothing: Option<f32>,
    /// Where each tile is, and how many bytes it has.
    parts: Vec<(u32, u32)>,
}

/// Room to unpack tiles in. It is used again for the next one.
#[derive(Debug, Default)]
pub struct Room {
    bytes: Vec<u8>,
    heights: Vec<f32>,
    colours: Vec<[u8; 3]>,
}

/// The cells of one tile, as far as the picture reaches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cells<'a> {
    /// Cells of the picture to the west of them, and to the north.
    pub column: u32,
    pub row: u32,
    /// So many from west to east. Then the next row begins, south of it.
    pub columns: u32,
    /// In metres, as the file has them.
    pub heights: &'a [f32],
}

impl Picture {
    /// Reads what a file says about its picture. `head` is the beginning of the file, in which all
    /// of that has to stand, and `size` is how many bytes there are in all.
    ///
    /// `limit` is the most memory that it may take to know where the tiles are, to hold one of them
    /// as it is in the file, and to unpack it.
    pub fn new(head: &[u8], size: u64, limit: usize) -> Result<Self, Refused> {
        Self::of(head, size, limit, &HEIGHTS, EGM2008)
    }

    /// The same for another kind of picture. What is said about heights has to be `over`.
    fn of(head: &[u8], size: u64, limit: usize, kind: &Kind, over: u16) -> Result<Self, Refused> {
        let all = Directory::first(head, size, kind.large)?;
        // (Places in such a file have 32 bits.)
        let Cut { columns, rows, side, nothing, parts } = all.cut(size, limit, kind, |at, long| (at as u32, long as u32))?;
        let (per_degree, first) = all.on_the_earth(columns, rows, over)?;
        Ok(Self { columns, rows, side, per_degree, first, nothing, parts })
    }

    /// How many tiles there are. They stand in rows from west to east, the northernmost row first.
    pub fn tiles(&self) -> usize {
        self.parts.len()
    }

    /// Cells in a degree, if they are the same both ways and the picture is of the whole Earth, from
    /// 180 degrees west to 180 degrees east and from the north pole to the south pole.
    pub fn whole_earth(&self) -> Option<u32> {
        let [cells, upwards] = self.per_degree.map(i64::from);
        let size = [self.columns, self.rows].map(i64::from) == [360 * cells, 180 * cells];
        // The first centre is half a cell from the corner of the map.
        let corner = self.first.map(i64::from) == [1 - 360 * cells, 180 * cells - 1];
        (cells == upwards && size && corner).then_some(self.per_degree[0])
    }

    /// The bytes of the file that a tile is in. Panics if there is no such tile.
    pub fn range(&self, tile: usize) -> Range<u64> {
        let (at, long) = self.parts[tile];
        u64::from(at)..u64::from(at) + u64::from(long)
    }

    /// Where the centre of a cell is, in degrees: longitude and latitude.
    pub fn centre(&self, column: u32, row: u32) -> [f64; 2] {
        let half = |first: i32, per_degree: u32| f64::from(first) / (2.0 * f64::from(per_degree));
        let [lon, lat] = [0, 1].map(|axis| half(self.first[axis], self.per_degree[axis]));
        [lon + f64::from(column) / f64::from(self.per_degree[0]), lat - f64::from(row) / f64::from(self.per_degree[1])]
    }

    /// Unpacks a tile, of which `bytes` are those that [`Picture::range`] says. Every height is
    /// one that ground can have. Panics if there is no such tile.
    ///
    /// Memory is reserved in `room`, if it has not as much already.
    pub fn read<'r>(&self, tile: usize, bytes: &[u8], room: &'r mut Room) -> Result<Cells<'r>, Refused> {
        self.read_within(&POSSIBLE, tile, bytes, room)
    }

    /// The same if other heights are possible.
    fn read_within<'r>(&self, possible: &RangeInclusive<f32>, tile: usize, bytes: &[u8], room: &'r mut Room) -> Result<Cells<'r>, Refused> {
        let at = self.parts[tile].0 as usize;
        let refuse = |why: Why| Err(Refused { at, why });
        let ([column, row], size) = in_the_picture(tile, [self.columns, self.rows], self.side);
        let heights = room.floats(self.side as usize, size, true, |room| unpacked(at, bytes, zlib, room))?;
        let nothing = |height: &f32| Some(*height) == self.nothing;
        let wrong = |height: &&f32| !possible.contains(*height) || nothing(height);
        if let Some(height) = heights.iter().find(wrong) {
            return refuse(match height {
                height if nothing(height) => Why::Unsupported("a cell without a height"),
                height if height.is_finite() => Why::Malformed("a height that no ground has"),
                _ => Why::Malformed("a height that is no number"),
            });
        }
        Ok(Cells { column, row, columns: size[0], heights })
    }
}

/// Where the first cell of a tile is in a picture of so many columns and rows, and how many columns and rows of it are. The last tile of
/// a row and those of the last row reach beyond.
fn in_the_picture(tile: usize, [columns, rows]: [u32; 2], side: u32) -> ([u32; 2], [u32; 2]) {
    let across = columns.div_ceil(side) as usize;
    let at = [(tile % across) as u32 * side, (tile / across) as u32 * side];
    (at, [(columns - at[0]).min(side), (rows - at[1]).min(side)])
}

/// Makes room for so many numbers.
fn enough<T: Copy>(room: &mut Vec<T>, long: usize, nothing: T) {
    // Exactly: on its own a list becomes twice as long if it was a little too short.
    room.reserve_exact(long.saturating_sub(room.len()));
    room.resize(long, nothing);
}

/// All bytes of a tile that stands at a place in the file. It has to have as many as there is room for.
fn unpacked(at: usize, bytes: &[u8], unpack: fn(&[u8], &mut [u8]) -> Result<usize, Refused>, room: &mut [u8]) -> Result<(), Refused> {
    let long = room.len();
    let written = unpack(bytes, room).map_err(|refused| Refused { at: at.saturating_add(refused.at), ..refused })?;
    if written != long { Err(Refused { at, why: Why::Malformed("a tile of another size than it says") }) } else { Ok(()) }
}

impl Room {
    /// The numbers of a tile that has so many along a side, as far as the picture reaches: `size` is how many columns and rows of it are.
    /// Its bytes may be `predicted`, as TIFF's third technical note has it.
    fn floats(
        &mut self,
        side: usize,
        [columns, rows]: [u32; 2],
        predicted: bool,
        unpack: impl FnOnce(&mut [u8]) -> Result<(), Refused>,
    ) -> Result<&[f32], Refused> {
        enough(&mut self.heights, side * side, 0.0);
        enough(&mut self.bytes, 4 * side * side, 0);
        unpack(&mut self.bytes)?;
        // What is beyond the picture is nobody's height.
        let heights = &mut self.heights[..columns as usize * rows as usize];
        for (bytes, heights) in self.bytes.chunks_exact_mut(4 * side).zip(heights.chunks_exact_mut(columns as usize)) {
            if !predicted {
                for (bytes, height) in bytes.chunks_exact(4).zip(heights) {
                    *height = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                }
                continue;
            }
            // Each byte is what has to be added to the one before it in its row.
            let mut byte = 0u8;
            for next in &mut *bytes {
                byte = byte.wrapping_add(*next);
                *next = byte;
            }
            // The highest byte of every height of the row comes first, then the next one of all.
            let (high, low) = bytes.split_at(2 * side);
            let ((a, b), (c, d)) = (high.split_at(side), low.split_at(side));
            for (i, height) in heights.iter_mut().enumerate() {
                *height = f32::from_bits(u32::from_be_bytes([a[i], b[i], c[i], d[i]]));
            }
        }
        Ok(heights)
    }
}

/// How high the geoid EGM2008 is over the ellipsoid of WGS84, all over the Earth. That is what a height over the ellipsoid has to be made
/// less by, to be one over the geoid. PROJ gives away such a file, made of what the American NGA has published.
#[derive(Clone, Debug, PartialEq)]
pub struct Geoid(Picture);

impl Geoid {
    /// As [`Picture::new`].
    pub fn new(head: &[u8], size: u64, limit: usize) -> Result<Self, Refused> {
        Picture::of(head, size, limit, &GEOID, WGS84).map(Self)
    }

    /// Where its tiles are, and its cells on the Earth.
    pub fn picture(&self) -> &Picture {
        &self.0
    }

    /// As [`Picture::read`]. No height is one that the geoid does not have anywhere.
    pub fn read<'r>(&self, tile: usize, bytes: &[u8], room: &'r mut Room) -> Result<Cells<'r>, Refused> {
        self.0.read_within(&GEOID_POSSIBLE, tile, bytes, room)
    }
}

/// A picture of what covers the ground, as in ESA's WorldCover.
#[derive(Clone, Debug, PartialEq)]
pub struct Classes(Picture);

impl Classes {
    /// As [`Picture::new`].
    pub fn new(head: &[u8], size: u64, limit: usize) -> Result<Self, Refused> {
        Picture::of(head, size, limit, &CLASSES, EGM2008).map(Self)
    }

    /// Where its tiles are, and its cells on the Earth.
    pub fn picture(&self) -> &Picture {
        &self.0
    }

    /// Unpacks a tile, of which `bytes` are those that [`Picture::range`] says: row by row, as far as the picture reaches, and
    /// each class by the number that it has in [`cover`]. [`cover::UNKNOWN`] is where WorldCover has none. That is on the open
    /// sea. Panics if there is no such tile.
    ///
    /// Memory is reserved for it in `room`, and none if that has as much already.
    pub fn read<'r>(&self, tile: usize, bytes: &[u8], room: &'r mut Vec<u8>) -> Result<&'r [u8], Refused> {
        let at = self.0.parts[tile].0 as usize;
        let side = self.0.side as usize;
        enough(room, side * side, 0);
        unpacked(at, bytes, zlib, room)?;
        let (_, [columns, rows]) = in_the_picture(tile, [self.0.columns, self.0.rows], self.0.side);
        let [columns, rows] = [columns, rows].map(|cells| cells as usize);
        for row in 0..rows {
            for column in 0..columns {
                let Some(class) = meant_by(room[row * side + column]) else {
                    return Err(Refused { at, why: Why::Unsupported("a class that is not known here") });
                };
                // That is where it stands or before it.
                room[row * columns + column] = class;
            }
        }
        Ok(&room[..columns * rows])
    }
}

/// Which class WorldCover means by a number.
fn meant_by(number: u8) -> Option<u8> {
    Some(match number {
        0 => cover::UNKNOWN,
        10 => cover::TREES,
        20 => cover::SHRUBS,
        30 => cover::GRASS,
        40 => cover::CROPS,
        50 => cover::BUILT,
        60 => cover::BARE,
        70 => cover::ICE,
        80 => cover::WATER,
        90 => cover::WETLAND,
        95 => cover::MANGROVES,
        100 => cover::MOSS,
        _ => return None,
    })
}

impl Directory<'_> {
    /// Where the tiles are, of which `part` makes what is kept: where it begins, and how many bytes it has. All that is said of the
    /// picture has been looked at then, but for where it is on the Earth.
    fn cut<P>(&self, size: u64, limit: usize, kind: &Kind, part: fn(u64, u64) -> P) -> Result<Cut<P>, Refused> {
        let refuse = |at: usize, why: Why| Err(Refused { at, why });
        for entry in &self.entries[..self.count] {
            let known = [&USED[..], &PASSED_OVER, kind.others].iter().any(|tags| tags.contains(&entry.tag));
            let known = known || kind.fixed.iter().any(|fixed| fixed.0 == entry.tag);
            if !known {
                return refuse(entry.at, Why::Unsupported("a tag that is not known here"));
            }
        }
        for (tag, value, why) in kind.fixed {
            let (at, number) = self.whole(*tag)?;
            if number != *value {
                return refuse(at, *why);
            }
        }
        let [(at, columns), (_, rows), (tile_at, side), (_, tile_rows)] =
            [self.whole(COLUMNS)?, self.whole(ROWS)?, self.whole(TILE_COLUMNS)?, self.whole(TILE_ROWS)?];
        if columns == 0 || rows == 0 {
            return refuse(at, Why::Malformed("a picture without cells"));
        }
        if side == 0 || side % 16 != 0 || side != tile_rows {
            return refuse(tile_at, Why::Unsupported("tiles that are not square"));
        }
        // What one tile takes, unpacked, and at most in the file if whoever packed it was not
        // careless.
        let unpacked = (kind.cell * u64::from(side)).saturating_mul(u64::from(side));
        let packed = (kind.packed)(unpacked);
        let tiles = u64::from(columns.div_ceil(side)) * u64::from(rows.div_ceil(side));
        let memory = (size_of::<P>() as u64 * tiles).saturating_add(unpacked.saturating_mul(2)).saturating_add(packed);
        if memory > limit as u64 {
            return refuse(tile_at, Why::TooLarge);
        }
        // They are in the file, so no number asks for more memory than there is of that.
        let (_, places, of_place) = self.places(TILES_AT, tiles)?;
        let (listed, sizes, of_size) = self.places(TILE_BYTES, tiles)?;
        let mut parts = Vec::with_capacity(tiles as usize);
        let number = |bytes: &[u8]| bytes.iter().rev().fold(0, |number, byte| number << 8 | u64::from(*byte));
        for (i, (place, long)) in places.chunks_exact(of_place).zip(sizes.chunks_exact(of_size)).enumerate() {
            let (place, long) = (number(place), number(long));
            // Nor does one ask for memory to unpack what cannot be in so few bytes.
            if long.saturating_mul(kind.densest) < unpacked || long > packed {
                return refuse(listed.numbers + of_size * i, Why::Unsupported("a tile of a size that it should not have"));
            }
            if place.saturating_add(long) > size {
                return refuse(usize::try_from(size).unwrap_or(usize::MAX), Why::Truncated);
            }
            parts.push(part(place, long));
        }
        if let Some(entry) = self.entry(NOTES) {
            let (_, notes) = self.numbers(NOTES, TEXT, entry.count)?;
            let known = kind.roles.iter().filter(|role| notes.windows(role.len()).any(|part| part == **role)).count();
            if notes.windows(ROLE.len()).filter(|part| *part == ROLE).count() != known {
                return refuse(entry.numbers, NOT_AS_THEY_ARE);
            }
        }
        self.only_copies_follow()?;
        let nothing = match self.entry(NOTHING) {
            Some(entry) => Some(self.decimal(entry)?),
            None => None,
        };
        Ok(Cut { columns, rows, side, nothing, parts })
    }

    /// Sees to it that every further picture says that it is a smaller copy of this one. What else is in
    /// them is not looked at. (Another one could be a mask, which says which cells have no height.)
    fn only_copies_follow(&self) -> Result<(), Refused> {
        let (mut end, mut next) = (self.end, self.next);
        while next != 0 {
            // Each stands behind the one before, so there is a last one.
            if next < end {
                return Err(Refused {
                    at: end - if self.large { 8 } else { 4 },
                    why: Why::Unsupported("pictures that are not described one after the other"),
                });
            }
            let further = Directory::read(self.head, self.short, self.large, next)?;
            let (at, what) = further.whole(COPY)?;
            if what != 1 {
                return Err(Refused { at, why: Why::Unsupported("a further picture that is no smaller copy") });
            }
            (end, next) = (further.end, further.next);
        }
        Ok(())
    }

    /// The only number that a tag has, and where it stands.
    fn whole(&self, tag: u16) -> Result<(usize, u32), Refused> {
        let short = self.entry(tag).is_some_and(|entry| entry.kind == U16);
        let (entry, bytes) = self.numbers(tag, if short { U16 } else { U32 }, 1)?;
        let mut number = [0; 4];
        number[..bytes.len()].copy_from_slice(bytes);
        Ok((entry.numbers, u32::from_le_bytes(number)))
    }

    fn floats<const N: usize>(&self, tag: u16) -> Result<(usize, [f64; N]), Refused> {
        let (entry, bytes) = self.numbers(tag, F64, N as u64)?;
        let mut floats = [0.0; N];
        for (float, bytes) in floats.iter_mut().zip(bytes.chunks_exact(8)) {
            *float = f64::from_le_bytes(bytes.try_into().unwrap_or_default());
        }
        Ok((entry.numbers, floats))
    }

    /// A number that is written as a text.
    fn decimal(&self, entry: Entry) -> Result<f32, Refused> {
        let (_, text) = self.numbers(entry.tag, TEXT, entry.count)?;
        let text = text.strip_suffix(b"\0").and_then(|text| core::str::from_utf8(text).ok());
        let number = text.filter(|text| text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'.' | b'-')));
        let number = number.and_then(|text| text.parse().ok());
        number.ok_or(Refused { at: entry.numbers, why: Why::Unsupported("a mark for nothing that is no number") })
    }

    /// How large a cell is, and where that stands.
    fn scale(&self) -> Result<(usize, [f64; 2]), Refused> {
        let (at, scale) = self.floats::<3>(SCALE)?;
        // By the third one the numbers in the cells have to be multiplied. Without a height it is 0.
        if ![0.0, 1.0].contains(&scale[2]) {
            return Err(Refused { at: at + 16, why: NOT_AS_THEY_ARE });
        }
        Ok((at, [scale[0], scale[1]]))
    }

    /// Where the first cell is, and where in the file it is tied to that.
    fn tie(&self) -> Result<(usize, [f64; 2]), Refused> {
        let (at, [column, row, layer, east, north, height]) = self.floats::<6>(TIE)?;
        if [column, row, layer, height] != [0.0; 4] {
            return Err(Refused { at, why: Why::Unsupported("a picture that is not tied to the Earth at its first corner") });
        }
        Ok((at, [east, north]))
    }

    /// Cells in a degree, and where the first of so many is ([`Picture::first`]). What is said about heights has to be `over`.
    fn on_the_earth(&self, columns: u32, rows: u32, over: u16) -> Result<([u32; 2], [i32; 2]), Refused> {
        let refuse = |at: usize, why: Why| Err(Refused { at, why });
        let (area, _) = self.keys(Some(over))?;
        let (at, scale) = self.scale()?;
        let mut per_degree = [0; 2];
        for (per_degree, scale) in per_degree.iter_mut().zip(scale) {
            let whole = (1.0 / scale).round();
            // (Off by less than a thousandth of a cell all round the Earth.)
            if !(1.0..=36_000.0).contains(&whole) || (scale * whole - 1.0).abs() > 1e-11 {
                return refuse(at, Why::Unsupported("cells of which a degree has no whole number"));
            }
            *per_degree = whole as u32;
        }
        let (at, [lon, lat]) = self.tie()?;
        // Where the picture's first corner is, or the centre of the first cell, in halves of one.
        let mut first = [0; 2];
        for (axis, degrees) in [lon, lat].into_iter().enumerate() {
            let halves = degrees * 2.0 * f64::from(per_degree[axis]);
            let off = (halves - halves.round()).abs();
            if off.is_nan() || off > 1e-3 {
                return refuse(at + 24 + 8 * axis, Why::Unsupported("cells that do not begin with a degree"));
            }
            first[axis] = halves.round() as i32;
        }
        if area {
            first = [first[0].saturating_add(1), first[1].saturating_sub(1)];
        }
        // All centres are on the Earth.
        let [west, north] = first.map(i64::from);
        let (east, south) = (west + 2 * (i64::from(columns) - 1), north - 2 * (i64::from(rows) - 1));
        let half_round = per_degree.map(|per_degree| 360 * i64::from(per_degree));
        if west < -half_round[0] || east > half_round[0] || 2 * north > half_round[1] || 2 * south < -half_round[1] {
            return refuse(at, Why::Malformed("a picture that is larger than the Earth"));
        }
        Ok((per_degree, first))
    }

    /// Sees to it that places are longitude and latitude on WGS84, and heights metres over what they should be `over`, if anything is
    /// said about them. If nothing may be said about heights places have to be metres in a plane that is known. Returns whether what is
    /// tied to a place is a corner of a cell, whose height is that of its area. Else it is the centre. And which plane it is.
    fn keys(&self, over: Option<u16>) -> Result<(bool, Option<Plane>), Refused> {
        let count = self.entry(KEYS).map_or(0, |entry| entry.count);
        let (entry, bytes) = self.numbers(KEYS, U16, count)?;
        let mut keys = bytes.chunks_exact(8).map(|key| {
            let mut numbers = [0; 4];
            for (number, bytes) in numbers.iter_mut().zip(key.chunks_exact(2)) {
                *number = u16::from_le_bytes([bytes[0], bytes[1]]);
            }
            numbers
        });
        let head = keys.next();
        if !head.is_some_and(|[version, revision, _, keys]| [version, revision] == [1, 1] && u64::from(keys) * 4 + 4 == count) {
            return Err(Refused { at: entry.numbers, why: Why::Malformed("keys that are none") });
        }
        let in_degrees = over.is_some();
        let other = Why::Unsupported(if in_degrees {
            "places that are not degrees on WGS84, or heights that are not metres over EGM2008"
        } else {
            "places that are not metres in a plane that is known here, or heights that are not those of whole cells"
        });
        let needed: &[u16] = if in_degrees { &[1024, 1025, 2048] } else { &[1024, 1025, 3072, 3076] };
        let (mut before, mut area, mut plane, mut seen) = (0, false, None, 0);
        for (i, [key, elsewhere, _, value]) in keys.enumerate() {
            let refuse = |why: Why| Err(Refused { at: entry.numbers + 8 * (i + 1), why });
            if key <= before {
                return refuse(Why::Malformed("keys that are not in order"));
            }
            before = key;
            let right = match key {
                // Metres, or degrees.
                1024 if !in_degrees => value == 1,
                1024 => value == 2,
                1025 => {
                    area = value == 1;
                    value == 1 || value == 2 && in_degrees
                }
                // WGS84.
                2048 if in_degrees => value == 4326,
                2054 => value == 9102,
                3072 if !in_degrees => {
                    plane = Plane::of(value);
                    plane.is_some()
                }
                3076 if !in_degrees => value == 9001,
                // EGM2008, and with that metres.
                4096 if in_degrees => Some(value) == over,
                // What the first two are called, and the axes of the ellipsoid, which follow from it.
                1026 | 2049 | 2057 | 2059 => continue,
                _ => return refuse(Why::Unsupported("a key that is not known here")),
            };
            if !right || elsewhere != 0 {
                return refuse(other);
            }
            seen += usize::from(needed.contains(&key));
        }
        if seen != needed.len() {
            return Err(Refused { at: entry.numbers, why: Why::Missing });
        }
        Ok((area, plane))
    }
}
