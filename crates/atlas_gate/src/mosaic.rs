//! Areas in tiles, in the engine's own file format. `assembler/src/file.rs` writes it.
//!
//! ```text
//! file    "MOSAIC", 0, 1 (the version)      8 bytes
//!         levels                            1 byte
//!         pieces, chains, corners           3 u32: how many there are in all
//!         every piece, in the order of a Mosaic
//!         CRC-32 of all bytes before        u32
//! piece   what is in it: 0 nothing, 1 all, 2 or 3 a part of it, without its corner or
//!         with it (Cover::Part); 4 more if it has quarters        1 byte
//!         if it is a part: how many chains, and every chain
//! chain   how many corners, and for each how far right and how far up it is from the
//!         one before, the first from the lower left corner of the tile
//! ```
//!
//! A `u32` has its lowest byte first. Whatever has no size here is a number of 32 bits at
//! most, in groups of seven, one in a byte, the lowest first; 128 is added to all but the
//! last. It is written in as few bytes as possible. The sign of a difference is in its
//! lowest bit: 0, -1, 1, -2, 2 are written as 0, 1, 2, 3, 4.

use crate::reader::Reader;
use crate::{Refused, Why, sums};
use atlas_geo::mosaic::{Builder, Corner, Cover, Mosaic, Size};

/// Reads areas in tiles. What a [`Mosaic`] promises has been checked, and there is one way
/// only to write each of them.
///
/// Whether neighbours agree about the outline that crosses their border is not looked at,
/// nor whether outlines cross each other inside of a tile.
///
/// `limit` is the most memory that the mosaic may take. Not more is reserved, but for up
/// to 256 KB to check the borders of a piece.
pub fn mosaic(file: &[u8], limit: usize) -> Result<Mosaic, Refused> {
    let refuse = |at: usize, why: Why| Err(Refused { at, why });
    let malformed = |at: usize| move |what: &'static str| Refused { at, why: Why::Malformed(what) };
    let mut r = Reader { input: file, at: 0, short: Why::Truncated };
    if r.bytes(7)? != b"MOSAIC\0" {
        return refuse(0, Why::Malformed("something else than a mosaic"));
    }
    if r.bytes(1)? != [1] {
        return refuse(7, Why::Unsupported("another version than 1"));
    }
    let levels = r.bytes(1)?[0];
    let [pieces, chains, corners] = [r.u32()?, r.u32()?, r.u32()?];
    let size = Size { pieces: pieces as usize, chains: chains as usize, corners: corners as usize };
    if size.bytes().is_none_or(|bytes| bytes > limit) {
        return refuse(9, Why::TooLarge);
    }
    // A piece has a byte at least, a chain one more, a corner two. And there is the sum.
    if u64::from(pieces) + u64::from(chains) + 2 * u64::from(corners) + 4 > (file.len() - r.at) as u64 {
        return refuse(file.len(), Why::Truncated);
    }
    let mut mosaic = Builder::new(levels, size).map_err(malformed(8))?;
    while mosaic.tile().is_some() {
        let start = r.at;
        let mark = r.bytes(1)?[0];
        let cover = match mark & 3 {
            0 => Cover::None,
            1 => Cover::All,
            corner => Cover::Part { corner: corner == 3 },
        };
        if mark > 7 {
            return refuse(start, Why::Malformed("a mark that means nothing"));
        }
        if matches!(cover, Cover::Part { .. }) {
            for _ in 0..r.number()? {
                let (start, mut place) = (r.at, [0i64; 2]);
                for _ in 0..r.number()? {
                    let at = r.at;
                    mosaic.corner(corner(&mut r, &mut place)?).map_err(malformed(at))?;
                }
                mosaic.end_chain().map_err(malformed(start))?;
            }
        }
        mosaic.end_piece(cover, mark & 4 != 0).map_err(malformed(start))?;
    }
    let end = r.at;
    let mosaic = mosaic.finish().map_err(malformed(end))?;
    if r.u32()? != sums::crc32(&file[..end]) {
        return refuse(end, Why::Damaged);
    }
    if r.at != file.len() {
        return refuse(r.at, Why::Malformed("more after the end"));
    }
    Ok(mosaic)
}

/// A corner, given as how far it is from `place`, which is moved there.
#[inline(always)]
pub fn corner(r: &mut Reader<'_>, place: &mut [i64; 2]) -> Result<Corner, Refused> {
    for steps in &mut *place {
        let n = r.number()?;
        *steps += i64::from(n >> 1) ^ -i64::from(n & 1);
    }
    // What does not fit is outside of every tile.
    Ok(place.map(|steps| u16::try_from(steps).unwrap_or(u16::MAX)))
}
