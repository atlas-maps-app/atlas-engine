//! One file out of a ZIP archive.
//!
//! An archive describes each of its files twice: in front of the file, and in a
//! directory at the end. Programs that believe different ones see different
//! files. Here both have to say the same.

use crate::reader::Reader;
use crate::sums::crc32;
use crate::{Inflated, Refused, Why, inflate};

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

/// Unpacks the file `name` from a ZIP archive, unless it has more than `limit`
/// bytes.
///
/// Nothing may precede or follow the archive. It may not be encrypted, divided or
/// in the format for more than 4 GB (ZIP64). Names are compared byte by byte.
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
        return refuse(end, Why::Unsupported("an archive in several parts"));
    }
    if files == u16::MAX || size == u32::MAX || directory == u32::MAX {
        return refuse(end, Why::Unsupported("ZIP64"));
    }
    if u64::from(directory) + u64::from(size) != end as u64 {
        return refuse(end, Why::Malformed("a directory that is not where it should be"));
    }
    let directory = directory as usize;

    // The directory is read to its end, whatever is looked for.
    let another_size = Why::Malformed("a directory of another size than it says");
    let mut r = Reader { input: &archive[..end], at: directory, short: another_size };
    let mut found = None;
    for _ in 0..files {
        let at = r.at;
        if r.bytes(4)? != b"PK\x01\x02" {
            return refuse(at, Why::Malformed("something else than a file in the directory"));
        }
        // What made it.
        r.bytes(2)?;
        let (facts, extra) = facts(&mut r)?;
        let comment = usize::from(r.u16()?);
        // Which part of the archive it is in, and attributes.
        r.bytes(8)?;
        let start = r.u32()?;
        let this = r.bytes(facts.name.into())? == name.as_bytes();
        r.bytes(extra + comment)?;
        if this && found.replace((at, start, facts)).is_some() {
            return refuse(at, Why::Malformed("two files of the same name"));
        }
    }
    if r.at != end {
        return refuse(r.at, another_size);
    }
    let Some((at, start, there)) = found else { return refuse(end, Why::Missing) };
    if there.flags & !(EFFORT | SIZES_FOLLOW | UTF8) != 0 {
        return refuse(at, Why::Unsupported("encryption, or another rare feature"));
    }
    if [there.packed, there.size, start].contains(&u32::MAX) {
        return refuse(at, Why::Unsupported("ZIP64"));
    }
    let (packed, size) = (there.packed as usize, there.size as usize);
    let possible = match there.method {
        STORED => size == packed,
        // DEFLATE needs two bits to say 258 bytes.
        DEFLATED => u64::from(there.size) <= 1032 * u64::from(there.packed),
        _ => return refuse(at, Why::Unsupported("a compression other than DEFLATE")),
    };
    if !possible {
        return refuse(at, Why::Malformed("a size that contradicts itself"));
    }
    if size > limit {
        return refuse(at, Why::TooLarge);
    }

    // The file ends before the directory begins.
    let start = start as usize;
    let beyond = Why::Malformed("a file that reaches into the directory");
    let mut r = Reader { input: &archive[..directory], at: start, short: beyond };
    if r.bytes(4)? != b"PK\x03\x04" {
        return refuse(start, Why::Malformed("something else than a file"));
    }
    let (mut here, extra) = facts(&mut r)?;
    if there.flags & SIZES_FOLLOW != 0 {
        // What was not known yet is 0.
        for (here, there) in [(&mut here.sum, there.sum), (&mut here.packed, there.packed), (&mut here.size, there.size)] {
            if *here == 0 {
                *here = there;
            }
        }
    }
    if here != there || r.bytes(here.name.into())? != name.as_bytes() {
        return refuse(start, Why::Malformed("a file that contradicts the directory"));
    }
    r.bytes(extra)?;
    let data = r.at;
    let bytes = r.bytes(packed)?;
    let out = if there.method == STORED {
        bytes.to_vec()
    } else {
        let mut out = vec![0; size];
        match inflate(bytes, &mut out) {
            Ok(done) if done == (Inflated { read: packed, written: size }) => out,
            Ok(_) | Err(Refused { why: Why::TooLarge, .. }) => {
                return refuse(data, Why::Malformed("a size that contradicts itself"));
            }
            Err(refused) => return refuse(data + refused.at, refused.why),
        }
    };
    if crc32(&out) != there.sum {
        return refuse(data, Why::Damaged);
    }
    Ok(out)
}
