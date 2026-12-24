//! Images of letters, in the engine's own file format. `assembler/src/file.rs` writes it.
//!
//! ```text
//! file    "LETTERS", 1 (the version)        8 bytes
//!         letters, samples                  2 u32: how many there are in all
//!         every letter, in the order of characters
//!         the samples of every letter, one byte each
//!         CRC-32 of all bytes before        u32
//! letter  character, advance                u32, u16
//!         where it begins, across and up    2 i8
//!         how wide and how high it is       2 u8
//! ```

use crate::reader::Reader;
use crate::{Refused, Why, sums};
use atlas_text::{Image, Letters};

/// How many bytes a letter has beside its samples.
const LETTER: u64 = 10;

/// Reads images of letters. What [`Letters`] promise has been checked, and there is one way only to
/// write each of them.
///
/// `limit` is the most memory that the letters may take. Not more is reserved.
pub fn letters(file: &[u8], limit: usize) -> Result<Letters, Refused> {
    let refuse = |at: usize, why: Why| Err(Refused { at, why });
    let malformed = |at: usize| move |what: &'static str| Refused { at, why: Why::Malformed(what) };
    let mut r = Reader { input: file, at: 0, short: Why::Truncated };
    if r.bytes(7)? != b"LETTERS" {
        return refuse(0, Why::Malformed("something else than letters"));
    }
    if r.bytes(1)? != [1] {
        return refuse(7, Why::Unsupported("another version than 1"));
    }
    let [count, samples] = [r.u32()?, r.u32()?];
    if Letters::bytes(count as usize, samples as usize).is_none_or(|bytes| bytes > limit) {
        return refuse(8, Why::TooLarge);
    }
    let size = LETTER * u64::from(count) + u64::from(samples);
    if size + 4 > (file.len() - r.at) as u64 {
        return refuse(file.len(), Why::Truncated);
    }
    let end = r.at + size as usize;
    if end + 4 != file.len() {
        return refuse(end + 4, Why::Malformed("more after the end"));
    }
    let mut all = Letters::with_room(count as usize, samples as usize);
    let mut rest = &file[end - samples as usize..end];
    for _ in 0..count {
        let at = r.at;
        let (character, advance) = (r.u32()?, r.u16()?);
        let character = char::from_u32(character).ok_or("a letter that is no character").map_err(malformed(at))?;
        let four = r.bytes(4)?;
        let size = [four[2], four[3]];
        let Some((own, others)) = rest.split_at_checked(usize::from(size[0]) * usize::from(size[1])) else {
            return refuse(at, Why::Malformed("samples of a letter that are not there"));
        };
        rest = others;
        let letter = Image { character, advance, from: [four[0] as i8, four[1] as i8], size, samples: own };
        all.push(letter).map_err(malformed(at))?;
    }
    if !rest.is_empty() {
        return refuse(end - rest.len(), Why::Malformed("samples of no letter"));
    }
    r.at = end;
    if r.u32()? != sums::crc32(&file[..end]) {
        return refuse(end, Why::Damaged);
    }
    Ok(all)
}
