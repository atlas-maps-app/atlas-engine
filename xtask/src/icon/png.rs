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
