//! Names of places, in the engine's own file format. `assembler/src/file.rs` writes it.
//!
//! ```text
//! file    "NAMES\0\0", 1 (the version)      8 bytes
//!         names, bytes of all texts         2 u32
//!         every name, in the order in which they matter
//!         the texts of all, one after the other, in UTF-8
//!         CRC-32 of all bytes before        u32
//! name    north, east                       2 i32: in the steps of a place
//!         kind and rank                     1 byte: twice the rank, and 1 more for a town, 128 for a sea
//!         rank on which it fills a picture  1 byte
//!         bytes of its text                 1 byte
//! ```

use crate::reader::Reader;
use crate::{Refused, Why, sums};
use atlas_geo::Place;
use atlas_geo::names::{Kind, Name, Names};

/// How many bytes a name has beside its text.
const NAME: u64 = 11;

/// Reads names of places. What [`Names`] promise has been checked, and there is one way only to write
/// each of them.
///
/// `limit` is the most memory that the names may take. Not more is reserved.
pub fn names(file: &[u8], limit: usize) -> Result<Names, Refused> {
    let refuse = |at: usize, why: Why| Err(Refused { at, why });
    let malformed = |at: usize| move |what: &'static str| Refused { at, why: Why::Malformed(what) };
    let mut r = Reader { input: file, at: 0, short: Why::Truncated };
    if r.bytes(7)? != b"NAMES\0\0" {
        return refuse(0, Why::Malformed("something else than names"));
    }
    if r.bytes(1)? != [1] {
        return refuse(7, Why::Unsupported("another version than 1"));
    }
    let [count, texts] = [r.u32()?, r.u32()?];
    if Names::bytes(count as usize, texts as usize).is_none_or(|bytes| bytes > limit) {
        return refuse(8, Why::TooLarge);
    }
    let size = NAME * u64::from(count) + u64::from(texts);
    if size + 4 > (file.len() - r.at) as u64 {
        return refuse(file.len(), Why::Truncated);
    }
    let end = r.at + size as usize;
    if end + 4 != file.len() {
        return refuse(end + 4, Why::Malformed("more after the end"));
    }
    let begin = end - texts as usize;
    let text = core::str::from_utf8(&file[begin..end]);
    let mut rest = text.map_err(|e| Refused { at: begin + e.valid_up_to(), why: Why::Malformed("a text that is none") })?;
    let mut all = Names::with_room(count as usize, texts as usize);
    for _ in 0..count {
        let at = r.at;
        let [lat, lon] = [r.u32()? as i32, r.u32()? as i32];
        let place = Place::new(lat, lon).ok_or("a name that is not on the globe").map_err(malformed(at))?;
        let three = r.bytes(3)?;
        let Some((text, others)) = rest.split_at_checked(usize::from(three[2])) else {
            return refuse(at, Why::Malformed("the text of a name that is not there"));
        };
        rest = others;
        let kind = match three[0] & 0x81 {
            0 => Kind::Country,
            1 => Kind::Town,
            0x80 => Kind::Sea,
            _ => return refuse(at, Why::Malformed("a name of a kind that there is not")),
        };
        all.push(Name { kind, rank: three[0] >> 1 & 63, fills: three[1], place, text }).map_err(malformed(at))?;
    }
    if !rest.is_empty() {
        return refuse(end - rest.len(), Why::Malformed("a text of no name"));
    }
    r.at = end;
    if r.u32()? != sums::crc32(&file[..end]) {
        return refuse(end, Why::Damaged);
    }
    Ok(all)
}
