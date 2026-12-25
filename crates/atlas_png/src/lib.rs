//! Minimal PNG writer for screenshots and test artefacts.
//!
//! Pixels are stored uncompressed (deflate "stored" blocks): the files are
//! large but the encoder is ~100 lines with nothing to get wrong. Frames of 10
//! bits are written as 16-bit RGB, those of HDR10 with a `cICP` chunk (BT.2020
//! primaries, PQ transfer), which HDR-aware viewers display as HDR.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;

fn crc32(bytes: &[u8]) -> u32 {
    // Bitwise CRC-32 (IEEE). Slow and tiny; screenshots are not a hot path.
    let mut crc = 0xffff_ffffu32;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in bytes.chunks(5552) {
        for &x in chunk {
            a += x as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn zlib_stored(raw: &[u8]) -> Vec<u8> {
    let mut z = Vec::with_capacity(raw.len() + raw.len() / 65535 * 5 + 16);
    z.extend_from_slice(&[0x78, 0x01]);
    let mut blocks = raw.chunks(65535).peekable();
    if blocks.peek().is_none() {
        z.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    }
    while let Some(block) = blocks.next() {
        z.push(blocks.peek().is_none() as u8);
        z.extend_from_slice(&(block.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        z.extend_from_slice(block);
    }
    z.extend_from_slice(&adler32(raw).to_be_bytes());
    z
}

fn encode(width: u32, height: u32, bit_depth: u8, row_bytes: usize, rows: &[u8], cicp: Option<[u8; 4]>) -> Vec<u8> {
    assert_eq!(rows.len(), row_bytes * height as usize, "pixel buffer size");
    let mut raw = Vec::with_capacity((row_bytes + 1) * height as usize);
    for row in rows.chunks_exact(row_bytes) {
        raw.push(0); // filter: none
        raw.extend_from_slice(row);
    }
    let mut out = Vec::with_capacity(raw.len() + 128);
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = bit_depth;
    ihdr[9] = 2; // truecolour RGB
    chunk(&mut out, b"IHDR", &ihdr);
    if let Some(c) = cicp {
        chunk(&mut out, b"cICP", &c);
    }
    chunk(&mut out, b"IDAT", &zlib_stored(&raw));
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Adds to a picture whose work is in it, as programs that show pictures know to look for it: a text called "Copyright", in UTF-8.
/// (PNG, third edition, 11.3.3.4.)
pub fn with_copyright(mut png: Vec<u8>, whose: &str) -> Vec<u8> {
    // The end is twelve bytes that are the same in every picture.
    png.truncate(png.len().saturating_sub(12));
    // (Its name; not compressed, twice; in no language, and so not translated.)
    let text = [&b"Copyright\0\0\0\0\0"[..], whose.as_bytes()].concat();
    chunk(&mut png, b"iTXt", &text);
    chunk(&mut png, b"IEND", &[]);
    png
}

/// 8-bit sRGB image from tightly packed RGB bytes.
pub fn encode_rgb8(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    encode(width, height, 8, width as usize * 3, rgb, None)
}

/// 16-bit sRGB image from RGB code values in 0..=65535.
pub fn encode_rgb16(width: u32, height: u32, rgb: &[u16]) -> Vec<u8> {
    encode_16(width, height, rgb, None)
}

/// 16-bit HDR10 image (BT.2020 primaries, PQ transfer, full range) from RGB
/// code values in 0..=65535.
pub fn encode_rgb16_pq(width: u32, height: u32, rgb: &[u16]) -> Vec<u8> {
    // cICP: colour primaries 9 (BT.2020), transfer 16 (PQ), matrix 0 (RGB), full range.
    encode_16(width, height, rgb, Some([9, 16, 0, 1]))
}

fn encode_16(width: u32, height: u32, rgb: &[u16], cicp: Option<[u8; 4]>) -> Vec<u8> {
    let bytes: Vec<u8> = rgb.iter().flat_map(|v| v.to_be_bytes()).collect();
    encode(width, height, 16, width as usize * 6, &bytes, cicp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_match_published_vectors() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(b""), 0);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
        assert_eq!(adler32(b""), 1);
    }

    /// Walks the chunk list, checking lengths and CRCs; returns (kind, data).
    fn chunks(png: &[u8]) -> Vec<(String, Vec<u8>)> {
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
        let mut out = Vec::new();
        let mut i = 8;
        while i < png.len() {
            let len = u32::from_be_bytes(png[i..i + 4].try_into().unwrap()) as usize;
            let body = &png[i + 4..i + 8 + len];
            let crc = u32::from_be_bytes(png[i + 8 + len..i + 12 + len].try_into().unwrap());
            assert_eq!(crc32(body), crc);
            out.push((String::from_utf8(body[..4].to_vec()).unwrap(), body[4..].to_vec()));
            i += 12 + len;
        }
        out
    }

    fn inflate_stored(z: &[u8]) -> Vec<u8> {
        assert_eq!(&z[..2], &[0x78, 0x01]);
        let mut out = Vec::new();
        let mut i = 2;
        loop {
            let last = z[i];
            let len = u16::from_le_bytes([z[i + 1], z[i + 2]]) as usize;
            let nlen = u16::from_le_bytes([z[i + 3], z[i + 4]]);
            assert_eq!(!(len as u16), nlen);
            out.extend_from_slice(&z[i + 5..i + 5 + len]);
            i += 5 + len;
            if last == 1 {
                break;
            }
        }
        assert_eq!(u32::from_be_bytes(z[i..i + 4].try_into().unwrap()), adler32(&out));
        assert_eq!(i + 4, z.len());
        out
    }

    #[test]
    fn rgb8_round_trips_across_block_boundaries() {
        // 200x150 RGB = 90 150 raw bytes: needs two stored blocks.
        let (w, h) = (200u32, 150u32);
        let rgb: Vec<u8> = (0..w * h * 3).map(|i| (i * 7 % 251) as u8).collect();
        let png = encode_rgb8(w, h, &rgb);
        let cs = chunks(&png);
        assert_eq!(cs.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["IHDR", "IDAT", "IEND"]);
        assert_eq!(&cs[0].1[..], &[0, 0, 0, 200, 0, 0, 0, 150, 8, 2, 0, 0, 0]);
        let raw = inflate_stored(&cs[1].1);
        assert_eq!(raw.len(), ((w * 3 + 1) * h) as usize);
        for (y, row) in raw.chunks_exact((w * 3 + 1) as usize).enumerate() {
            assert_eq!(row[0], 0);
            assert_eq!(&row[1..], &rgb[y * (w * 3) as usize..(y + 1) * (w * 3) as usize]);
        }
    }

    #[test]
    fn hdr10_png_is_16_bit_with_cicp() {
        let png = encode_rgb16_pq(2, 1, &[0, 0x1234, 0xffff, 1, 2, 3]);
        let cs = chunks(&png);
        assert_eq!(cs.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["IHDR", "cICP", "IDAT", "IEND"]);
        assert_eq!(cs[0].1[8], 16);
        assert_eq!(&cs[1].1[..], &[9, 16, 0, 1]);
        assert_eq!(inflate_stored(&cs[2].1), [0, 0, 0, 0x12, 0x34, 0xff, 0xff, 0, 1, 0, 2, 0, 3]);
    }

    /// The rest of the picture stays as it was, and the text is in front of the end.
    #[test]
    fn a_picture_says_whose_work_is_in_it() {
        let plain = encode_rgb8(1, 1, &[1, 2, 3]);
        let (is, was) = (chunks(&with_copyright(plain.clone(), "© somebody")), chunks(&plain));
        assert_eq!((is.len(), &is[..2], &is[3]), (4, &was[..2], &was[2]));
        assert_eq!(is[2], ("iTXt".to_string(), "Copyright\0\0\0\0\0© somebody".as_bytes().to_vec()));
    }
}
