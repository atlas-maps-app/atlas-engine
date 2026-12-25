//! Heights of the ground out of GeoTIFF files, the kind in which NOAA gives away ETOPO 2022 and the
//! European Union the Copernicus DEM; and what covers it, as ESA gives away WorldCover ([`Classes`]).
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

use crate::reader::Reader;
use crate::{DENSEST, Refused, Why, zlib};
use alloc::vec::Vec;
use atlas_geo::{cover, heights};
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;
use core::ops::Range;

/// No ground is lower or higher than that, in metres.
const POSSIBLE: core::ops::RangeInclusive<f32> = *heights::POSSIBLE.start() as f32..=*heights::POSSIBLE.end() as f32;

// What has to be said about a picture.
const COLUMNS: u16 = 256;
const ROWS: u16 = 257;
const TILE_COLUMNS: u16 = 322;
const TILE_ROWS: u16 = 323;
const TILES_AT: u16 = 324;
const TILE_BYTES: u16 = 325;
/// How large a cell is, in degrees.
const SCALE: u16 = 33_550;
/// Which place of the picture is where on the Earth.
const TIE: u16 = 33_922;
/// What these degrees are.
const KEYS: u16 = 34_735;
/// What stands in a cell without a height, if the picture may have such.
const NOTHING: u16 = 42_113;
/// Notes of the program that wrote it.
const NOTES: u16 = 42_112;
/// What is in these if they say how a number becomes a height in metres: by what it has to be
/// multiplied, what has to be added, or which unit it has.
const ROLE: &[u8] = b"role";
const NOT_AS_THEY_ARE: Why = Why::Unsupported("numbers that are not the heights themselves");
/// What a further picture is. 1 is a smaller copy of the first.
const COPY: u16 = 254;

const USED: [u16; 11] = [COLUMNS, ROWS, TILE_COLUMNS, TILE_ROWS, TILES_AT, TILE_BYTES, SCALE, TIE, KEYS, NOTES, NOTHING];

/// Tags that can have one value only, and what is wrong if they have another one.
type Fixed = [(u16, u32, Why); 6];
const HEIGHTS: Fixed = [
    (258, 32, NO_FLOATS),
    DEFLATE,
    (277, 1, MORE_THAN_ONE),
    (284, 1, MORE_THAN_ONE),
    (317, 3, Why::Unsupported("another predictor than the one for floats")),
    (339, 3, NO_FLOATS),
];
const CLASSES: Fixed = [
    (258, 8, NO_BYTES),
    DEFLATE,
    (277, 1, MORE_THAN_ONE),
    (284, 1, MORE_THAN_ONE),
    (317, 1, Why::Unsupported("classes that are told by the one before")),
    (339, 1, NO_BYTES),
];
const DEFLATE: (u16, u32, Why) = (259, 8, Why::Unsupported("another compression than DEFLATE"));
const MORE_THAN_ONE: Why = Why::Unsupported("more than one number in a cell");
const NO_FLOATS: Why = Why::Unsupported("heights that are not 32-bit floats");
const NO_BYTES: Why = Why::Unsupported("classes that are not one byte each");
/// The colours in which a program should show the classes.
const COLOURS: u16 = 320;

/// Tags that say nothing about the heights: which end of the numbers is white, a description, when it
/// was written, and whose it is, and the numbers and texts that keys point to.
const PASSED_OVER: [u16; 6] = [262, 270, 306, 33_432, 34_736, 34_737];

// Kinds of numbers.
const TEXT: u16 = 2;
const U16: u16 = 3;
const U32: u16 = 4;
const F64: u16 = 12;

/// What a file says about one thing: so many numbers of a kind.
#[derive(Clone, Copy)]
struct Entry {
    tag: u16,
    kind: u16,
    count: u32,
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
    entries: [Entry; MOST],
    count: usize,
    /// Behind the last of them.
    end: usize,
    /// Where the next one is, or 0.
    next: u32,
}

impl<'a> Directory<'a> {
    /// The first one in a file of `size` bytes, whose beginning is `head`.
    fn first(head: &'a [u8], size: u64) -> Result<Self, Refused> {
        let refuse = |at: usize, why: Why| Err(Refused { at, why });
        // The file may be whole all the same.
        let elsewhere = Why::Unsupported("a picture that is not described at the beginning of its file");
        let short = if (head.len() as u64) < size { elsewhere } else { Why::Truncated };
        let mut r = Reader { input: head, at: 0, short };
        match r.bytes(4)? {
            b"II*\0" => {}
            [b'M', b'M', ..] => return refuse(0, Why::Unsupported("numbers whose highest byte is first")),
            b"II+\0" => return refuse(0, Why::Unsupported("a file for more than 4 GB")),
            _ => return refuse(0, Why::Malformed("something else than a TIFF file")),
        }
        let at = r.u32()?;
        Self::read(head, short, at)
    }

    /// The one that stands at a place.
    fn read(head: &'a [u8], short: Why, at: u32) -> Result<Self, Refused> {
        let refuse = |at: usize, why: Why| Err(Refused { at, why });
        let mut r = Reader { input: head, at: at as usize, short };
        let count = usize::from(r.u16()?);
        let nothing = Entry { tag: 0, kind: 0, count: 0, at: r.at, numbers: r.at };
        let mut all = Self { head, short, entries: [nothing; MOST], count, end: 0, next: 0 };
        if count > MOST {
            return refuse(r.at - 2, Why::Unsupported("more tags than are known here"));
        }
        let mut before = 0;
        for entry in &mut all.entries[..count] {
            let at = r.at;
            let (tag, kind, count) = (r.u16()?, r.u16()?, r.u32()?);
            if tag <= before {
                return refuse(at, Why::Malformed("tags that are not in order"));
            }
            before = tag;
            let long: u64 = match kind {
                TEXT => 1,
                U16 => 2,
                U32 => 4,
                F64 => 8,
                _ => return refuse(at + 2, Why::Unsupported("another kind of number")),
            };
            // Up to four bytes stand here, more of them somewhere else.
            let numbers = if long * u64::from(count) <= 4 { r.at } else { r.u32()? as usize };
            r.at = at + 12;
            *entry = Entry { tag, kind, count, at, numbers };
        }
        all.next = r.u32()?;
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
        if u64::from(entry.count) != count {
            return Err(Refused { at: entry.at + 4, why: Why::Malformed("another count of numbers than there should be") });
        }
        // It is no more than there are bytes, or there are not enough of them.
        let long = match kind {
            TEXT => 1,
            U16 => 2,
            U32 => 4,
            _ => 8,
        };
        let mut r = Reader { input: self.head, at: entry.numbers, short: self.short };
        Ok((entry, r.bytes((count as usize).saturating_mul(long))?))
    }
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
        Self::of(head, size, limit, &HEIGHTS, 4, &[])
    }

    /// The same for a picture with so many bytes in a cell, in which these tags have these values, and the `others` may be.
    fn of(head: &[u8], size: u64, limit: usize, fixed: &Fixed, cell: u64, others: &[u16]) -> Result<Self, Refused> {
        let refuse = |at: usize, why: Why| Err(Refused { at, why });
        let all = Directory::first(head, size)?;
        for entry in &all.entries[..all.count] {
            let known = [&USED[..], &PASSED_OVER, others].iter().any(|tags| tags.contains(&entry.tag));
            let known = known || fixed.iter().any(|fixed| fixed.0 == entry.tag);
            if !known {
                return refuse(entry.at, Why::Unsupported("a tag that is not known here"));
            }
        }
        for (tag, value, why) in *fixed {
            let (at, number) = all.whole(tag)?;
            if number != value {
                return refuse(at, why);
            }
        }
        let [(at, columns), (_, rows), (tile_at, side), (_, tile_rows)] =
            [all.whole(COLUMNS)?, all.whole(ROWS)?, all.whole(TILE_COLUMNS)?, all.whole(TILE_ROWS)?];
        if columns == 0 || rows == 0 {
            return refuse(at, Why::Malformed("a picture without cells"));
        }
        if side == 0 || side % 16 != 0 || side != tile_rows {
            return refuse(tile_at, Why::Unsupported("tiles that are not square"));
        }
        // What one tile takes, unpacked, and at most in the file if whoever packed it was not
        // careless.
        let unpacked = (cell * u64::from(side)).saturating_mul(u64::from(side));
        let packed = unpacked.saturating_add(unpacked / 100 + 100);
        let tiles = u64::from(columns.div_ceil(side)) * u64::from(rows.div_ceil(side));
        let memory = (8 * tiles).saturating_add(unpacked.saturating_mul(2)).saturating_add(packed);
        if memory > limit as u64 {
            return refuse(tile_at, Why::TooLarge);
        }
        // They are in the file, so no number asks for more memory than there is of that.
        let (_, places) = all.numbers(TILES_AT, U32, tiles)?;
        let (listed, sizes) = all.numbers(TILE_BYTES, U32, tiles)?;
        let mut parts = Vec::with_capacity(tiles as usize);
        let number = |bytes: &[u8]| u32::from_le_bytes(bytes.try_into().unwrap_or_default());
        for (i, (place, long)) in places.chunks_exact(4).zip(sizes.chunks_exact(4)).enumerate() {
            let (place, long) = (number(place), number(long));
            // Nor does one ask for memory to unpack what cannot be in so few bytes.
            if u64::from(long) * DENSEST < unpacked || u64::from(long) > packed {
                return refuse(listed.numbers + 4 * i, Why::Unsupported("a tile of a size that it should not have"));
            }
            if u64::from(place) + u64::from(long) > size {
                return refuse(usize::try_from(size).unwrap_or(usize::MAX), Why::Truncated);
            }
            parts.push((place, long));
        }
        if let Some(entry) = all.entry(NOTES) {
            let (_, notes) = all.numbers(NOTES, TEXT, entry.count.into())?;
            if notes.windows(ROLE.len()).any(|part| part == ROLE) {
                return refuse(entry.numbers, NOT_AS_THEY_ARE);
            }
        }
        all.only_copies_follow()?;
        let nothing = match all.entry(NOTHING) {
            Some(entry) => Some(all.decimal(entry)?),
            None => None,
        };
        let (per_degree, first) = all.on_the_earth(columns, rows)?;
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

    /// Where the first cell of a tile is in the picture, and how many columns and rows of it are. The last tile of a row
    /// and those of the last row reach beyond.
    fn place(&self, tile: usize) -> ([u32; 2], [u32; 2]) {
        let across = self.columns.div_ceil(self.side) as usize;
        let at = [(tile % across) as u32 * self.side, (tile / across) as u32 * self.side];
        (at, [(self.columns - at[0]).min(self.side), (self.rows - at[1]).min(self.side)])
    }

    /// All bytes of a tile that has so many in a cell.
    fn unpacked(&self, tile: usize, bytes: &[u8], cell: usize, room: &mut Vec<u8>) -> Result<(), Refused> {
        let at = self.parts[tile].0 as usize;
        let long = cell * self.side as usize * self.side as usize;
        // Exactly: on its own a list becomes twice as long if it was a little too short.
        room.reserve_exact(long.saturating_sub(room.len()));
        room.resize(long, 0);
        let written = zlib(bytes, room).map_err(|refused| Refused { at: at.saturating_add(refused.at), ..refused })?;
        if written != long { Err(Refused { at, why: Why::Malformed("a tile of another size than it says") }) } else { Ok(()) }
    }

    /// Unpacks a tile, of which `bytes` are those that [`Picture::range`] says. Every height is
    /// one that ground can have. Panics if there is no such tile.
    ///
    /// Memory is reserved in `room`, if it has not as much already.
    pub fn read<'r>(&self, tile: usize, bytes: &[u8], room: &'r mut Room) -> Result<Cells<'r>, Refused> {
        let at = self.parts[tile].0 as usize;
        let refuse = |why: Why| Err(Refused { at, why });
        let side = self.side as usize;
        room.heights.reserve_exact((side * side).saturating_sub(room.heights.len()));
        room.heights.resize(side * side, 0.0);
        self.unpacked(tile, bytes, 4, &mut room.bytes)?;
        // What is beyond the picture is nobody's height.
        let ([column, row], [columns, rows]) = self.place(tile);
        let heights = &mut room.heights[..columns as usize * rows as usize];
        for (bytes, heights) in room.bytes.chunks_exact_mut(4 * side).zip(heights.chunks_exact_mut(columns as usize)) {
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
        let nothing = |height: &f32| Some(*height) == self.nothing;
        let wrong = |height: &&f32| !POSSIBLE.contains(*height) || nothing(height);
        if let Some(height) = heights.iter().find(wrong) {
            return refuse(match height {
                height if nothing(height) => Why::Unsupported("a cell without a height"),
                height if height.is_finite() => Why::Malformed("a height that no ground has"),
                _ => Why::Malformed("a height that is no number"),
            });
        }
        Ok(Cells { column, row, columns, heights })
    }
}

/// A picture of what covers the ground, as in ESA's WorldCover.
#[derive(Clone, Debug, PartialEq)]
pub struct Classes(Picture);

impl Classes {
    /// As [`Picture::new`].
    pub fn new(head: &[u8], size: u64, limit: usize) -> Result<Self, Refused> {
        Picture::of(head, size, limit, &CLASSES, 1, &[COLOURS]).map(Self)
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
        self.0.unpacked(tile, bytes, 1, room)?;
        let side = self.0.side as usize;
        let (_, [columns, rows]) = self.0.place(tile);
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
    /// Sees to it that every further picture says that it is a smaller copy of this one. What else is in
    /// them is not looked at. (Another one could be a mask, which says which cells have no height.)
    fn only_copies_follow(&self) -> Result<(), Refused> {
        let (mut end, mut next) = (self.end, self.next);
        while next != 0 {
            // Each stands behind the one before, so there is a last one.
            if (next as usize) < end {
                return Err(Refused { at: end - 4, why: Why::Unsupported("pictures that are not described one after the other") });
            }
            let further = Directory::read(self.head, self.short, next)?;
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
        let (_, text) = self.numbers(entry.tag, TEXT, u64::from(entry.count))?;
        let text = text.strip_suffix(b"\0").and_then(|text| core::str::from_utf8(text).ok());
        let number = text.filter(|text| text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'.' | b'-')));
        let number = number.and_then(|text| text.parse().ok());
        number.ok_or(Refused { at: entry.numbers, why: Why::Unsupported("a mark for nothing that is no number") })
    }

    /// Cells in a degree, and where the first of so many is ([`Picture::first`]).
    fn on_the_earth(&self, columns: u32, rows: u32) -> Result<([u32; 2], [i32; 2]), Refused> {
        let refuse = |at: usize, why: Why| Err(Refused { at, why });
        let area = self.keys()?;
        let (at, scale) = self.floats::<3>(SCALE)?;
        // By the third one the numbers in the cells have to be multiplied. Without a height it is 0.
        if ![0.0, 1.0].contains(&scale[2]) {
            return refuse(at + 16, NOT_AS_THEY_ARE);
        }
        let mut per_degree = [0; 2];
        for (per_degree, scale) in per_degree.iter_mut().zip(scale) {
            let whole = (1.0 / scale).round();
            // (Off by less than a thousandth of a cell all round the Earth.)
            if !(1.0..=36_000.0).contains(&whole) || (scale * whole - 1.0).abs() > 1e-11 {
                return refuse(at, Why::Unsupported("cells of which a degree has no whole number"));
            }
            *per_degree = whole as u32;
        }
        let (at, [column, row, layer, lon, lat, height]) = self.floats::<6>(TIE)?;
        if [column, row, layer, height] != [0.0; 4] {
            return refuse(at, Why::Unsupported("a picture that is not tied to the Earth at its first corner"));
        }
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

    /// Sees to it that places are longitude and latitude on WGS84, and heights metres over the
    /// geoid of 2008, if anything is said about them. Returns whether what is tied to a place is a
    /// corner of a cell, whose height is that of its area. Else it is the centre.
    fn keys(&self) -> Result<bool, Refused> {
        let count = self.entry(KEYS).map_or(0, |entry| entry.count);
        let (entry, bytes) = self.numbers(KEYS, U16, u64::from(count))?;
        let mut keys = bytes.chunks_exact(8).map(|key| {
            let mut numbers = [0; 4];
            for (number, bytes) in numbers.iter_mut().zip(key.chunks_exact(2)) {
                *number = u16::from_le_bytes([bytes[0], bytes[1]]);
            }
            numbers
        });
        let head = keys.next();
        if !head.is_some_and(|[version, revision, _, keys]| [version, revision] == [1, 1] && u32::from(keys) * 4 + 4 == count) {
            return Err(Refused { at: entry.numbers, why: Why::Malformed("keys that are none") });
        }
        let (mut before, mut area, mut seen) = (0, false, 0);
        for (i, [key, elsewhere, _, value]) in keys.enumerate() {
            let refuse = |why: Why| Err(Refused { at: entry.numbers + 8 * (i + 1), why });
            if key <= before {
                return refuse(Why::Malformed("keys that are not in order"));
            }
            before = key;
            let right = match key {
                // Degrees.
                1024 => value == 2,
                1025 => {
                    area = value == 1;
                    value == 1 || value == 2
                }
                // WGS84.
                2048 => value == 4326,
                2054 => value == 9102,
                // EGM2008, and with that metres.
                4096 => value == 3855,
                // What the first two are called, and the axes of the ellipsoid, which follow from it.
                1026 | 2049 | 2057 | 2059 => continue,
                _ => return refuse(Why::Unsupported("a key that is not known here")),
            };
            if !right || elsewhere != 0 {
                return refuse(Why::Unsupported("places that are not degrees on WGS84, or heights that are not metres over EGM2008"));
            }
            seen += u32::from(matches!(key, 1024 | 1025 | 2048));
        }
        if seen != 3 {
            return Err(Refused { at: entry.numbers, why: Why::Missing });
        }
        Ok(area)
    }
}
