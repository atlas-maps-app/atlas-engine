//! Heights that were surveyed, in cells of so many metres in a plane.

use super::{Cut, Directory, Kind, POSSIBLE, PREDICTOR, Room, SURVEY, in_the_picture, unpacked};
use crate::lzw::lzw;
use crate::{Refused, Why};
use alloc::vec::Vec;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;
use core::ops::{Range, RangeInclusive};

/// The flat map in whose metres a survey counts. What is over what follows from that for the two that are read here, because no file
/// says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plane {
    /// Switzerland's LV95 (EPSG 2056): how far east and north, with 2,600,000 and 1,200,000 in Bern. swisstopo's heights are those of
    /// the old levelling, LN02.
    Swiss,
    /// The Arctic seen from above the pole (EPSG 3413): to the right and up, from the pole on, and Greenland is below it. The heights of
    /// ArcticDEM are over the ellipsoid of WGS84.
    Arctic,
}

impl Plane {
    pub(super) fn of(epsg: u16) -> Option<Self> {
        match epsg {
            2056 => Some(Self::Swiss),
            3413 => Some(Self::Arctic),
            _ => None,
        }
    }

    /// Whether a survey can be there: its corner on the left and above, and how wide and high it is.
    pub(super) fn has(self, [left, up]: [f64; 2], [wide, high]: [f64; 2]) -> bool {
        let there: [RangeInclusive<f64>; 2] = match self {
            Self::Swiss => [2_480_000.0..=2_840_000.0, 1_070_000.0..=1_300_000.0],
            // (To 54 degrees north in the middle of a side.)
            Self::Arctic => [-4_000_000.0..=4_000_000.0, -4_000_000.0..=4_000_000.0],
        };
        there[0].contains(&left) && there[0].contains(&(left + wide)) && there[1].contains(&up) && there[1].contains(&(up - high))
    }
}

/// Where the tiles of a survey are in its file, and where its cells are in the plane.
#[derive(Clone, Debug, PartialEq)]
pub struct Survey {
    /// Cells to the right, and down.
    pub columns: u32,
    pub rows: u32,
    /// Cells along a side of a tile.
    pub side: u32,
    pub plane: Plane,
    /// How long a side of a cell is, in metres. A height is that of all of its cell.
    pub cell: f64,
    /// The outer corner of the first cell, in metres to the right and up. (That is the one farthest to the left and up.)
    pub corner: [f64; 2],
    /// What stands in a cell without a height.
    nothing: f32,
    predicted: bool,
    /// Where each tile is, and how many bytes it has.
    parts: Vec<(u64, u64)>,
}

/// The cells of one tile of a survey, as far as that reaches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surveyed<'a> {
    /// Cells of the survey to the left of them, and above.
    pub column: u32,
    pub row: u32,
    /// So many from left to right. Then the next row begins, below it.
    pub columns: u32,
    cells: &'a [f32],
    nothing: f32,
}

impl Surveyed<'_> {
    /// All of them, row by row: heights in metres, or `None` where the survey has nothing.
    pub fn heights(&self) -> impl Iterator<Item = Option<f32>> + '_ {
        self.cells.iter().map(|height| (*height != self.nothing).then_some(*height))
    }
}

impl Survey {
    /// As [`Picture::new`](super::Picture::new).
    pub fn new(head: &[u8], size: u64, limit: usize) -> Result<Self, Refused> {
        const KIND: &Kind = &SURVEY;
        let refuse = |at: usize, why: Why| Err(Refused { at, why });
        let all = Directory::first(head, size, KIND.large)?;
        let Cut { columns, rows, side, nothing, parts } = all.cut(size, limit, KIND, |at, long| (at, long))?;
        let (at, predictor) = all.whole(PREDICTOR)?;
        if predictor != 1 && predictor != 3 {
            return refuse(at, Why::Unsupported("another predictor than none and the one for floats"));
        }
        // (No survey is without holes. So whoever does not say what stands there has forgotten it.)
        let Some(nothing) = nothing else { return refuse(all.end, Why::Missing) };
        // (One without a plane is refused there.)
        let plane = all.keys(None)?.1.ok_or(Refused { at: all.end, why: Why::Missing })?;
        let (at, [cell, down]) = all.scale()?;
        // Half a metre to a hundred.
        let halves = 2.0 * cell;
        if cell != down || !(1.0..=200.0).contains(&halves) || halves != halves.round() {
            return refuse(at, Why::Unsupported("cells that are not square, or not so many halves of a metre wide"));
        }
        let (at, corner) = all.tie()?;
        if !plane.has(corner, [columns, rows].map(|cells| f64::from(cells) * cell)) {
            return refuse(at, Why::Malformed("a survey that is not where its plane is"));
        }
        if corner.iter().any(|tied| tied / cell != (tied / cell).round()) {
            return refuse(at, Why::Unsupported("cells that do not begin with a whole one"));
        }
        Ok(Self { columns, rows, side, plane, cell, corner, nothing, predicted: predictor == 3, parts })
    }

    /// How many tiles there are. They stand in rows from left to right, the uppermost row first.
    pub fn tiles(&self) -> usize {
        self.parts.len()
    }

    /// The bytes of the file that a tile is in. Panics if there is no such tile.
    pub fn range(&self, tile: usize) -> Range<u64> {
        let (at, long) = self.parts[tile];
        at..at + long
    }

    /// Unpacks a tile, of which `bytes` are those that [`Survey::range`] says. Every height is one that ground can have. Panics if there
    /// is no such tile.
    ///
    /// Memory is reserved in `room`, if it has not as much already.
    pub fn read<'r>(&self, tile: usize, bytes: &[u8], room: &'r mut Room) -> Result<Surveyed<'r>, Refused> {
        let at = usize::try_from(self.parts[tile].0).unwrap_or(usize::MAX);
        let ([column, row], size) = in_the_picture(tile, [self.columns, self.rows], self.side);
        let cells = room.floats(self.side as usize, size, self.predicted, |room| unpacked(at, bytes, lzw, room))?;
        if let Some(height) = cells.iter().find(|height| **height != self.nothing && !POSSIBLE.contains(*height)) {
            let what = if height.is_finite() { "a height that no ground has" } else { "a height that is no number" };
            return Err(Refused { at, why: Why::Malformed(what) });
        }
        Ok(Surveyed { column, row, columns: size[0], cells, nothing: self.nothing })
    }
}
