//! One file out of a ZIP archive.
//!
//! An archive describes each of its files twice: in front of the file, and in a
//! directory at the end. (A third time behind it, if the packer did not know its
//! size before.) Programs that believe different ones see different files. Here
//! all have to say the same, and there may be nothing that none of them names.

use crate::reader::Reader;
use crate::sums::crc32;
use crate::{DENSEST, Inflated, Refused, Why, inflate};
use alloc::{vec, vec::Vec};
use core::ops::Range;

const CONTRADICTION: Why = Why::Malformed("a file that contradicts the directory");
const WRONG_SIZE: Why = Why::Malformed("a size that contradicts itself");
const NOT_IN_A_ROW: Why = Why::Unsupported("files that do not follow each other as in the directory");
const SEVERAL_PARTS: Why = Why::Unsupported("an archive in several parts");
const ZIP64: Why = Why::Unsupported("ZIP64");

/// What an archive says about a file, in either place.
#[derive(Clone, Copy, PartialEq)]
struct Facts {
    flags: u16,
    method: u16,
    sum: u32,
    packed: u32,
    size: u32,
    name: u16,
}

/// Flags: how hard the packer tried, that the sizes were written after the file
/// instead of in front of it, and that names are in UTF-8.
const EFFORT: u16 = 0b110;
const SIZES_FOLLOW: u16 = 1 << 3;
const UTF8: u16 = 1 << 11;

/// Methods.
const STORED: u16 = 0;
const DEFLATED: u16 = 8;

/// The facts, and the size of a field with whatever else a packer had to say.
fn facts(r: &mut Reader) -> Result<(Facts, usize), Refused> {
    // The version of the format.
    r.bytes(2)?;
    let (flags, method) = (r.u16()?, r.u16()?);
    // The time.
    r.bytes(4)?;
    let facts = Facts { flags, method, sum: r.u32()?, packed: r.u32()?, size: r.u32()?, name: r.u16()? };
    Ok((facts, r.u16()?.into()))
}

/// Compares what stands in front of a file and behind it with what the directory
/// says about it. `files` ends where the directory begins. Returns where the
/// packed bytes are, and where the next file has to begin.
fn compare(files: &[u8], start: usize, there: Facts, name: &[u8]) -> Result<(Range<usize>, usize), Refused> {
    let refuse = |why: Why| Err(Refused { at: start, why });
    let mut r = Reader { input: files, at: start, short: Why::Malformed("a file that reaches into the directory") };
    if r.bytes(4)? != b"PK\x03\x04" {
        return refuse(Why::Malformed("something else than a file"));
    }
    let (mut here, extra) = facts(&mut r)?;
    let follow = there.flags & SIZES_FOLLOW != 0;
    if follow {
        // What was not known yet is 0.
        for (here, there) in [(&mut here.sum, there.sum), (&mut here.packed, there.packed), (&mut here.size, there.size)] {
            if *here == 0 {
                *here = there;
            }
        }
    }
    if here != there || r.bytes(here.name.into())? != name {
        return refuse(CONTRADICTION);
    }
    r.bytes(extra)?;
    let data = r.at;
    r.bytes(there.packed as usize)?;
    let packed = data..r.at;
    if follow && (r.bytes(4)? != b"PK\x07\x08" || [r.u32()?, r.u32()?, r.u32()?] != [there.sum, there.packed, there.size]) {
        return refuse(CONTRADICTION);
    }
    Ok((packed, r.at))
}

/// Unpacks the file `name` from a ZIP archive, unless it has more than `limit`
/// bytes.
///
/// The archive has to consist of its files, one after the other, and their
/// directory in the same order; nothing may be in front of them, between them or
/// behind. It may not be encrypted, divided or in the format for more than 4 GB
/// (ZIP64). Names are compared byte by byte.
pub fn unzip(archive: &[u8], name: &str, limit: usize) -> Result<Vec<u8>, Refused> {
    let refuse = |at: usize, why: Why| Err(Refused { at, why });
    // The end says where the directory is.
    let end = archive.len().saturating_sub(22);
    let mut r = Reader { input: archive, at: end, short: Why::Truncated };
    let head = r.bytes(4)?;
    let [disk, first, here, files] = [r.u16()?, r.u16()?, r.u16()?, r.u16()?];
    let (size, directory, comment) = (r.u32()?, r.u32()?, r.u16()?);
    if head != b"PK\x05\x06" || comment != 0 {
        return refuse(end, Why::Malformed("something else than the end of an archive"));
    }
    if [disk, first, here] != [0, 0, files] {
        return refuse(end, SEVERAL_PARTS);
    }
    if files == u16::MAX || size == u32::MAX || directory == u32::MAX {
        return refuse(end, ZIP64);
    }
    if u64::from(directory) + u64::from(size) != end as u64 {
        // ZIP64 has an end of its own in front of this one, 20 bytes of which are
        // the last. Some packers write it although nothing is large.
        let last = archive[..end].last_chunk::<20>();
        let zip64 = last.is_some_and(|last| last.starts_with(b"PK\x06\x07"));
        return refuse(end, if zip64 { ZIP64 } else { Why::Malformed("a directory that is not where it should be") });
    }
    let directory = directory as usize;

    // The directory is read to its end, whatever is looked for, and all files are
    // compared with it.
    let another_size = Why::Malformed("a directory of another size than it says");
    let mut r = Reader { input: &archive[..end], at: directory, short: another_size };
    let (mut found, mut next) = (None, 0);
    for _ in 0..files {
        let at = r.at;
        if r.bytes(4)? != b"PK\x01\x02" {
            return refuse(at, Why::Malformed("something else than a file in the directory"));
        }
        // What made it.
        r.bytes(2)?;
        let (facts, extra) = facts(&mut r)?;
        let comment = usize::from(r.u16()?);
        let part = r.u16()?;
        // Attributes.
        r.bytes(6)?;
        let start = r.u32()?;
        let this = r.bytes(facts.name.into())?;
        r.bytes(extra + comment)?;
        if part != 0 {
            return refuse(at, SEVERAL_PARTS);
        }
        if [facts.packed, facts.size, start].contains(&u32::MAX) {
            return refuse(at, ZIP64);
        }
        let start = start as usize;
        let (packed, after) = compare(&archive[..directory], start, facts, this)?;
        if start != next {
            return refuse(start.min(next), NOT_IN_A_ROW);
        }
        next = after;
        if this == name.as_bytes() && found.replace((at, facts, packed)).is_some() {
            return refuse(at, Why::Malformed("two files of the same name"));
        }
    }
    if r.at != end {
        return refuse(r.at, another_size);
    }
    if next != directory {
        return refuse(next, NOT_IN_A_ROW);
    }

    let Some((at, facts, packed)) = found else { return refuse(end, Why::Missing) };
    if facts.flags & !(EFFORT | SIZES_FOLLOW | UTF8) != 0 {
        return refuse(at, Why::Unsupported("encryption, or another rare feature"));
    }
    let possible = match facts.method {
        STORED => facts.size == facts.packed,
        DEFLATED => u64::from(facts.size) <= DENSEST * u64::from(facts.packed),
        _ => return refuse(at, Why::Unsupported("a compression other than DEFLATE")),
    };
    if !possible {
        return refuse(at, WRONG_SIZE);
    }
    let size = facts.size as usize;
    if size > limit {
        return refuse(at, Why::TooLarge);
    }
    let (data, bytes) = (packed.start, &archive[packed]);
    let out = if facts.method == STORED {
        bytes.to_vec()
    } else {
        let mut out = vec![0; size];
        match inflate(bytes, &mut out) {
            Ok(done) if done == (Inflated { read: bytes.len(), written: size }) => out,
            // The archive is complete: a stream that goes on has another size.
            Ok(_) | Err(Refused { why: Why::TooLarge | Why::Truncated, .. }) => return refuse(data, WRONG_SIZE),
            Err(refused) => return refuse(data + refused.at, refused.why),
        }
    };
    if crc32(&out) != facts.sum {
        return refuse(data, Why::Damaged);
    }
    Ok(out)
}
