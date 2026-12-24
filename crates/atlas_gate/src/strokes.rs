//! Lines in tiles, in the engine's own file format. `assembler/src/file.rs` writes it.
//!
//! ```text
//! file    "STROKES", 2 (the version)        8 bytes
//!         levels                            1 byte
//!         pieces, strokes, corners          3 u32: how many there are in all
//!         every piece, in the order of Strokes
//!         CRC-32 of all bytes before        u32
//! piece   twice the number of its strokes, and one more if it has quarters; every stroke
//! stroke  how much higher its number is than that of the one before in its piece, or its number
//!         if it is the first; how many corners, and each of them as in a mosaic
//!         Its number is its rank, and 64 more if it is a dash.
//! ```
//!
//! Numbers that have no size here, corners and their differences are written as in a mosaic
//! (`mosaic.rs`).
//!
//! So all that is drawn as a whole comes before the first dash. In version 1 nothing said which
//! strokes are dashes.

use crate::mosaic::corner;
use crate::reader::Reader;
use crate::{Refused, Why, sums};
use atlas_geo::strokes::{Builder, Size, Strokes};

/// How much higher the number of a dash is than its rank.
pub const DASH: u8 = 64;

/// Reads lines in tiles. What [`Strokes`] promise has been checked, and there is one way only to
/// write each of them.
///
/// Whether a line goes on in the tile beside it is not looked at.
///
/// `limit` is the most memory that the strokes may take. Not more is reserved.
pub fn strokes(file: &[u8], limit: usize) -> Result<Strokes, Refused> {
    let refuse = |at: usize, why: Why| Err(Refused { at, why });
    let malformed = |at: usize| move |what: &'static str| Refused { at, why: Why::Malformed(what) };
    let mut r = Reader { input: file, at: 0, short: Why::Truncated };
    if r.bytes(7)? != b"STROKES" {
        return refuse(0, Why::Malformed("something else than strokes"));
    }
    match r.bytes(1)?[0] {
        1 => return refuse(7, Why::Unsupported("version 1, which has to be made again")),
        2 => {}
        _ => return refuse(7, Why::Unsupported("another version than 2")),
    }
    let levels = r.bytes(1)?[0];
    let [pieces, strokes, corners] = [r.u32()?, r.u32()?, r.u32()?];
    let size = Size { pieces: pieces as usize, strokes: strokes as usize, corners: corners as usize };
    if size.bytes().is_none_or(|bytes| bytes > limit) {
        return refuse(9, Why::TooLarge);
    }
    // A piece has a byte at least, a stroke two more, a corner two. And there is the sum.
    if u64::from(pieces) + 2 * (u64::from(strokes) + u64::from(corners)) + 4 > (file.len() - r.at) as u64 {
        return refuse(file.len(), Why::Truncated);
    }
    let mut all = Builder::new(levels, size).map_err(malformed(8))?;
    while all.tile().is_some() {
        let start = r.at;
        let (count, mut order) = (r.number()?, 0u32);
        for _ in 0..count >> 1 {
            let (start, mut place) = (r.at, [0i64; 2]);
            order = order.saturating_add(r.number()?);
            for _ in 0..r.number()? {
                let at = r.at;
                all.corner(corner(&mut r, &mut place)?).map_err(malformed(at))?;
            }
            // (None of them has a number as high as that.)
            let number = order.min(u32::from(u8::MAX)) as u8;
            let end = if number < DASH { all.end_stroke(number) } else { all.end_dash(number - DASH) };
            end.map_err(malformed(start))?;
        }
        all.end_piece(count & 1 != 0).map_err(malformed(start))?;
    }
    let end = r.at;
    let all = all.finish().map_err(malformed(end))?;
    if r.u32()? != sums::crc32(&file[..end]) {
        return refuse(end, Why::Damaged);
    }
    if r.at != file.len() {
        return refuse(r.at, Why::Malformed("more after the end"));
    }
    Ok(all)
}
