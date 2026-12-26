//! Photos of the ground from the air, in cells of so many centimetres in a plane.

use super::{Cut, Directory, Kind, MORE_THAN_ONE, PARTS, Plane, Room, TILE_BYTES, U16, in_the_picture};
use crate::jpeg::{self, Tables};
use crate::{Refused, Why};
use alloc::vec::Vec;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;
use core::ops::Range;

const PHOTO: Kind = Kind {
    fixed: &[
        (259, 7, Why::Unsupported("another compression than JPEG")),
        (262, 6, NOT_BRIGHTNESS),
        (277, 3, NOT_BRIGHTNESS),
        // (The three of a cell stand side by side.)
        (284, 1, MORE_THAN_ONE),
    ],
    // How many dots an inch has on paper, in both directions, and that it is an inch, besides what is looked at below.
    others: &[BITS, 282, 283, 296, NUMBERS, TABLES, SHARED, RANGE],
    cell: 3,
    roles: &[],
    densest: jpeg::DENSEST,
    // (And codes, of which a tile may have its own.)
    packed: |bytes| bytes.saturating_add(1500),
    large: false,
};
const NOT_BRIGHTNESS: Why = Why::Unsupported("colours that are not brightness and two differences");

/// How many bits each of the three colours has, and that they are whole numbers.
const BITS: u16 = 258;
const NUMBERS: u16 = 339;
/// What all streams have in common.
const TABLES: u16 = 347;
/// How many cells to the right and down have one difference of colour together.
const SHARED: u16 = 530;
/// Which numbers mean black and white, and no difference and the most.
const RANGE: u16 = 532;

/// Where the tiles of a photo are in its file, and where its cells are in the plane.
#[derive(Clone, Debug, PartialEq)]
pub struct Photo {
    /// Cells to the right, and down.
    pub columns: u32,
    pub rows: u32,
    /// Cells along a side of a tile.
    pub side: u32,
    pub plane: Plane,
    /// How long a side of a cell is, in metres.
    pub cell: f64,
    /// The outer corner of the first cell, in metres to the right and up. (That is the one farthest to the left and up.)
    pub corner: [f64; 2],
    /// Whether four cells have one difference of colour together.
    shared: bool,
    tables: Tables,
    /// Where each tile is, and how many bytes it has.
    parts: Vec<(u32, u32)>,
}

/// The cells of one tile of a photo, as far as that reaches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown<'a> {
    /// Cells of the photo to the left of them, and above.
    pub column: u32,
    pub row: u32,
    /// So many from left to right. Then the next row begins, below it.
    pub columns: u32,
    /// Red, green and blue, as sRGB.
    pub colours: &'a [[u8; 3]],
}

impl Photo {
    /// As [`Picture::new`](super::Picture::new).
    pub fn new(head: &[u8], size: u64, limit: usize) -> Result<Self, Refused> {
        let refuse = |at: usize, why: Why| Err(Refused { at, why });
        let all = Directory::first(head, size, false)?;
        let Cut { columns, rows, side, nothing, parts } = all.cut(size, limit, &PHOTO, |at, long| (at as u32, long as u32))?;
        if nothing.is_some() {
            return refuse(all.end, Why::Unsupported("a photo with a mark for nothing"));
        }
        // In an honest file no byte is in two of them. If a tile that stands there once could be told a thousand times, a small file would have
        // more cells than anybody can hold.
        if parts.iter().map(|(_, long)| u64::from(*long)).sum::<u64>() > size {
            let at = all.entry(TILE_BYTES).map_or(all.end, |entry| entry.numbers);
            return refuse(at, Why::Malformed("tiles that have more bytes together than the file"));
        }
        for (tag, number, why) in [(BITS, 8, "colours that have not 8 bits"), (NUMBERS, 1, "colours that are not whole numbers")] {
            let (entry, bytes) = all.numbers(tag, U16, 3)?;
            if bytes.chunks_exact(2).any(|two| two != [number, 0]) {
                return refuse(entry.numbers, Why::Unsupported(why));
            }
        }
        let (entry, bytes) = all.numbers(SHARED, U16, 2)?;
        let shared = match bytes {
            [2, 0, 2, 0] => true,
            [1, 0, 1, 0] => false,
            _ => return refuse(entry.numbers, Why::Unsupported("differences for other cells than one or four")),
        };
        let (entry, bytes) = all.numbers(RANGE, PARTS, 6)?;
        for (part, whole) in bytes.chunks_exact(8).zip([0, 255, 128, 255, 128, 255]) {
            if part != [whole, 0, 0, 0, 1, 0, 0, 0] {
                return refuse(entry.numbers, Why::Unsupported("colours that do not reach from 0 to 255"));
            }
        }
        let count = all.entry(TABLES).map_or(0, |entry| entry.count);
        let (entry, bytes) = all.numbers(TABLES, super::BYTES, count)?;
        let tables = Tables::new(bytes).map_err(|refused| Refused { at: entry.numbers + refused.at, ..refused })?;

        let plane = all.keys(None)?.1.ok_or(Refused { at: all.end, why: Why::Missing })?;
        let (at, [cell, down]) = all.scale()?;
        // A centimetre to ten metres. (No hundredth but a quarter, a half and three quarters is one in a computer.)
        let whole = |metres: f64| (100.0 * metres - (100.0 * metres).round()).abs() < 1e-6;
        if cell != down || !(0.01..=10.0).contains(&cell) || !whole(cell) {
            return refuse(at, Why::Unsupported("cells that are not square, or not so many centimetres wide"));
        }
        let (at, corner) = all.tie()?;
        if !plane.has(corner, [columns, rows].map(|cells| f64::from(cells) * cell)) {
            return refuse(at, Why::Malformed("a photo that is not where its plane is"));
        }
        if !corner.into_iter().all(whole) {
            return refuse(at, Why::Unsupported("a photo that does not begin with a whole centimetre"));
        }
        Ok(Self { columns, rows, side, plane, cell, corner, shared, tables, parts })
    }

    /// How many tiles there are. They stand in rows from left to right, the uppermost row first.
    pub fn tiles(&self) -> usize {
        self.parts.len()
    }

    /// The bytes of the file that a tile is in. Panics if there is no such tile.
    pub fn range(&self, tile: usize) -> Range<u64> {
        let (at, long) = self.parts[tile];
        u64::from(at)..u64::from(at) + u64::from(long)
    }

    /// Unpacks a tile, of which `bytes` are those that [`Photo::range`] says. Panics if there is no such tile.
    ///
    /// Memory is reserved in `room`, if it has not as much already.
    pub fn read<'r>(&self, tile: usize, bytes: &[u8], room: &'r mut Room) -> Result<Shown<'r>, Refused> {
        let at = self.parts[tile].0 as usize;
        let side = self.side as usize;
        let Room { bytes: planes, colours, .. } = room;
        let read = self.tables.read(bytes, [side; 2], self.shared, planes, colours);
        read.map_err(|refused| Refused { at: at.saturating_add(refused.at), ..refused })?;
        let ([column, row], [columns, rows]) = in_the_picture(tile, [self.columns, self.rows], self.side);
        // What is beyond the photo is nobody's colour.
        let wide = columns as usize;
        for line in 1..rows as usize {
            colours.copy_within(line * side..line * side + wide, line * wide);
        }
        Ok(Shown { column, row, columns, colours: &colours[..wide * rows as usize] })
    }
}
