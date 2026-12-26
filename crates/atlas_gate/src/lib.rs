//! The gate: the only way in for bytes that come from outside.
//!
//! Map data is written by strangers, and by programs that strangers feed. What
//! a reader of this crate returns has been checked and converted. What it
//! cannot vouch for it refuses, and says where and why: nothing is repaired or
//! guessed, and what is not looked at is named in the document. For every reader:
//!
//! * **It returns**, whatever the input: it does not panic, and its time is
//!   bounded by the size of the input and of the output.
//! * **The caller sets the limits**, before the input is looked at, or what
//!   comes out cannot be larger than what went in. No memory is reserved because
//!   a number in the input asks for it.
//! * **It knows one grammar**: what is written in practice and the engine
//!   needs. A valid file that uses more is refused as [`Why::Unsupported`].
//!
//! See `docs/parts/gate.md`.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod answers;
pub mod ask;
pub mod buildings;
mod cover;
mod flight;
mod heights;
mod http;
mod inflate;
mod jpeg;
mod kept;
mod kp;
mod letters;
mod lzw;
mod mosaic;
mod names;
pub mod osm;
mod photos;
mod plain;
mod reader;
mod seen;
mod shapefile;
mod star_list;
mod stars;
mod strokes;
mod sums;
mod table;
pub mod tiff;
mod typeface;
mod world;
mod zip;

pub use cover::{Cover, CoverWay, Covered, Ground, Place as CoverPlace, UnpackedCover};
pub use flight::{FLIGHT, Flight, flight};
pub use heights::{Heights, Unpacked, Way};
pub use http::{Answer, HTTP_HEAD, http};
use inflate::DENSEST;
pub use inflate::{Inflated, inflate, zlib};
pub use kept::{KEPT, Kept, kept};
pub use kp::{Kp, KpIndex, kp_index};
pub use letters::letters;
pub use mosaic::mosaic;
pub use names::names;
pub use photos::{PhotoPlace, PhotoWay, Photos, UnpackedPhoto};
pub use plain::plain;
pub use seen::is_seen;
pub use shapefile::{shapefile_areas, shapefile_areas_without_narrow, shapefile_lines, shapefile_points};
pub use star_list::star_list;
pub use stars::stars;
pub use strokes::strokes;
pub use table::{Row, table, table_without_breaks};
pub use typeface::typeface;
pub use world::{Below, Block, Content, Extent, Layer, Place, Room, World, world};
pub use zip::unzip;

/// Input that is not let in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused {
    /// Where that turned out, in bytes from the beginning of the input.
    pub at: usize,
    pub why: Why,
}

/// Why input is not let in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// It ends before it is complete.
    Truncated,
    /// More would come out than the caller has room for.
    TooLarge,
    /// It breaks the rules of its format.
    Malformed(&'static str),
    /// Its format allows this, the engine does not take it.
    Unsupported(&'static str),
    /// It is well formed, and a checksum says that it is not what was written.
    Damaged,
    /// What was asked for is not in it.
    Missing,
}

impl core::fmt::Display for Refused {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.why {
            Why::Truncated => write!(f, "incomplete: it ends")?,
            Why::TooLarge => write!(f, "larger than allowed: noticed")?,
            Why::Malformed(what) => write!(f, "malformed: {what}")?,
            Why::Unsupported(what) => write!(f, "not supported: {what}")?,
            Why::Damaged => write!(f, "damaged: a checksum does not fit")?,
            Why::Missing => write!(f, "what was asked for is missing: noticed")?,
        }
        write!(f, " at byte {}", self.at)
    }
}

impl core::error::Error for Refused {}
