//! A picture that one can see through, as PNG. (`atlas_png` writes what the engine has drawn, which is nowhere empty, and does not
//! pack it.)
//!
//! Its packing knows one thing only: that a byte is the same as the one before it. A drawing is of one colour nearly
//! everywhere, and there 159 bytes become 1.

use super::fill::Picture;

pub fn png(picture: &Picture) -> Vec<u8> {
    let size = (picture.size as u32).to_be_bytes();
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    // 8 bits of each of red, green, blue, and how much there is.
    part(&mut out, b"IHDR", &[&size[..], &size, &[8, 6, 0, 0, 0]].concat());
    // The colours are those of sRGB.
    part(&mut out, b"sRGB", &[0]);
    part(&mut out, b"IDAT", &packed(&filtered(picture)));
    part(&mut out, b"IEND", &[]);
    out
}

fn part(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    let named = [kind, data].concat();
    let bit = |sum: u32, _| (sum >> 1) ^ (0xedb8_8320 * (sum & 1));
    let sum = !named.iter().fold(!0u32, |sum, &byte| (0..8).fold(sum ^ u32::from(byte), bit));
    out.extend([&(data.len() as u32).to_be_bytes()[..], &named, &sum.to_be_bytes()].concat());
}

/// Of each row what is new in it: against the pixel to the left (1) or the one above (2), whichever leaves more of nothing.
fn filtered(picture: &Picture) -> Vec<u8> {
    let long = 4 * picture.size;
    let mut above = vec![0; long];
    let mut out = Vec::new();
    for row in picture.rgba.chunks_exact(long) {
        let against = |kind: u8, before: &dyn Fn(usize) -> u8| -> Vec<u8> {
            [kind].into_iter().chain((0..long).map(|i| row[i].wrapping_sub(before(i)))).collect()
        };
        let ways = [against(1, &|i| if i < 4 { 0 } else { row[i - 4] }), against(2, &|i| above[i])];
        out.extend(ways.into_iter().max_by_key(|way| way.iter().filter(|&&byte| byte == 0).count()).unwrap_or_default());
        above = row.to_vec();
    }
    out
}

/// Packed as RFC 1950 and 1951 say, all in one block with the codes that need not be written down.
fn packed(bytes: &[u8]) -> Vec<u8> {
    let (mut out, mut waiting, mut count) = (vec![0x78, 0x01], 0u64, 0);
    let mut put = |(bits, many): (u32, u32)| {
        waiting |= u64::from(bits) << count;
        count += many;
        while count >= 8 {
            out.push(waiting as u8);
            (waiting, count) = (waiting >> 8, count - 8);
        }
    };
    // (A code begins with its highest bit, and every other number with its lowest.)
    let code = |symbol: u32| {
        let (code, many) = match symbol {
            0..=143 => (0x30 + symbol, 8),
            144..=255 => (0x190 + symbol - 144, 9),
            256..=279 => (symbol - 256, 7),
            _ => (0xc0 + symbol - 280, 8),
        };
        (code.reverse_bits() >> (32 - many), many)
    };
    // The last block, and which kind of one it is.
    put((0b011, 3));
    for run in bytes.chunk_by(|a, b| a == b) {
        put(code(run[0].into()));
        for more in run[1..].chunks(258) {
            if more.len() < 3 {
                more.iter().for_each(|&byte| put(code(byte.into())));
                continue;
            }
            // So many bytes once more, from one byte back: a class of lengths, and which one of that class.
            let length = more.len() as u32 - 3;
            let bits = (32 - length.leading_zeros()).saturating_sub(3);
            let (symbol, bits) = if length == 255 { (285, 0) } else { (257 + 4 * bits + (length >> bits), bits) };
            put(code(symbol));
            put((length & ((1 << bits) - 1), bits));
            put((0, 5));
        }
    }
    put(code(256));
    put((0, 7));
    let [one, all] = bytes.iter().fold([1u32, 0], |[one, all], &byte| {
        let one = (one + u32::from(byte)) % 65_521;
        [one, (all + one) % 65_521]
    });
    out.extend((all << 16 | one).to_be_bytes());
    out
}

/// The kind of a part of a PNG file, and what is in it.
type Part<'a> = (&'a [u8], &'a [u8]);

pub fn parts(png: &[u8]) -> Result<Vec<Part<'_>>, String> {
    let mut rest = png.strip_prefix(b"\x89PNG\r\n\x1a\n").ok_or("no PNG file")?;
    let mut parts = Vec::new();
    while let Some((long, more)) = rest.split_first_chunk() {
        let long = u32::from_be_bytes(*long) as usize;
        // (Its kind, what is in it, and a sum, which nobody asks here.)
        let end = long.checked_add(8).filter(|end| *end <= more.len()).ok_or("a PNG file that ends too soon")?;
        parts.push((&more[..4], &more[4..4 + long]));
        rest = &more[end..];
    }
    Ok(parts)
}

/// A picture out of its file, by the reader that the engine reads the stars' and the letters' files with, and by the rules of the
/// format (PNG, third edition, 9.2), whoever has written it: a square of up to 2048, with red, green, blue and how much there is.
pub fn read(png: &[u8]) -> Result<Picture, String> {
    let parts = parts(png)?;
    let head = parts.first().filter(|part| part.0 == b"IHDR" && part.1.len() == 13).ok_or("a PNG file without a head")?.1;
    let size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
    if head[..4] != head[4..8] || head[8..] != [8, 6, 0, 0, 0] || !(1..=2048).contains(&size) {
        return Err("a picture of another kind than an icon".into());
    }
    let long = 4 * size;
    let packed: Vec<u8> = parts.iter().filter(|part| part.0 == b"IDAT").flat_map(|part| part.1).copied().collect();
    let mut rows = vec![0; size * (long + 1)];
    match atlas_gate::zlib(&packed, &mut rows) {
        Ok(found) if found == rows.len() => {}
        found => return Err(format!("a PNG file with {found:?} of {} bytes in it", rows.len())),
    }
    // (With an empty row before the first one.)
    let mut rgba = vec![0u8; long];
    for row in rows.chunks_exact(long + 1) {
        for (i, new) in row[1..].iter().enumerate() {
            let there = |back: usize| i32::from(rgba[rgba.len() - back]);
            let (up, [left, corner]) = (there(long), if i < 4 { [0; 2] } else { [there(4), there(long + 4)] });
            let to = left + up - corner;
            let before = match row[0] {
                0 => 0,
                1 => left,
                2 => up,
                3 => (left + up) / 2,
                4 => [left, up, corner].into_iter().min_by_key(|of| (of - to).abs()).unwrap_or(0),
                other => return Err(format!("a row of the kind {other}, which there is not")),
            };
            rgba.push(new.wrapping_add(before as u8));
        }
    }
    Ok(Picture { size, rgba: rgba.split_off(long) })
}
