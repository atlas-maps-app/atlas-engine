//! Whole files read back by a decoder of their own: chunk layout and CRC-32
//! (PNG specification, W3C, section 5), zlib and Adler-32 (RFC 1950), stored
//! deflate blocks (RFC 1951, 3.2.4). Nothing here comes from the encoder, and
//! both checksums are computed another way than it does: the CRC from a table
//! of whole bytes, Adler-32 from its definition as two plain sums, reduced
//! once at the end.
#![forbid(unsafe_code)]

use atlas_png::{encode_rgb8, encode_rgb16, encode_rgb16_pq};

/// CRC-32 by table, one byte at a time (PNG specification, annex D).
fn crc32(bytes: &[u8]) -> u32 {
    let table: Vec<u32> = (0..256u32).map(|n| (0..8).fold(n, |c, _| if c % 2 == 1 { 0xedb8_8320 ^ (c / 2) } else { c / 2 })).collect();
    bytes.iter().fold(u32::MAX, |c, &b| table[((c ^ u32::from(b)) % 256) as usize] ^ (c >> 8)) ^ u32::MAX
}

/// Adler-32 as RFC 1950 defines it: `s1` is 1 plus the sum of all bytes, `s2`
/// the sum of all values `s1` took, both modulo 65521, the largest prime
/// below 65536.
fn adler32(bytes: &[u8]) -> u32 {
    let (mut s1, mut s2) = (1u128, 0u128);
    for &b in bytes {
        s1 += u128::from(b);
        s2 += s1;
    }
    (((s2 % 65_521) << 16) | (s1 % 65_521)) as u32
}

struct Png {
    width: usize,
    height: usize,
    bit_depth: u8,
    color_type: u8,
    kinds: Vec<String>,
    cicp: Option<Vec<u8>>,
    /// The Adler-32 the file itself carries.
    adler: u32,
    /// The inflated stream: a filter byte and the pixels of each row.
    raw: Vec<u8>,
}

/// Decodes a file or says what a real decoder would reject it for.
fn decode(file: &[u8]) -> Result<Png, String> {
    let be32 = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let mut rest = file.strip_prefix(b"\x89PNG\r\n\x1a\n").ok_or("not a PNG file")?;
    let (mut kinds, mut header, mut cicp, mut idat) = (Vec::new(), None, None, Vec::new());
    while !rest.is_empty() {
        let length = be32(rest.get(..4).ok_or("truncated chunk")?) as usize;
        let chunk = rest.get(4..length + 12).ok_or("truncated chunk")?;
        let (body, crc) = chunk.split_at(length + 4);
        let kind = String::from_utf8_lossy(&body[..4]).into_owned();
        let (stored, computed) = (be32(crc), crc32(body));
        if stored != computed {
            return Err(format!("{kind}: CRC-32 is {stored:08x}, the data give {computed:08x}"));
        }
        match kind.as_str() {
            "IHDR" => header = Some(body[4..].to_vec()),
            "cICP" => cicp = Some(body[4..].to_vec()),
            "IDAT" => idat.extend_from_slice(&body[4..]),
            _ => {}
        }
        kinds.push(kind);
        rest = &rest[length + 12..];
    }
    let header = header.filter(|h| h.len() == 13).ok_or("no valid IHDR")?;
    if header[10..] != [0, 0, 0] {
        return Err("unknown compression, filter or interlace method".into());
    }

    // zlib: deflate with a window of up to 32 KiB, no dictionary, and a header
    // that is a multiple of 31.
    if idat.len() < 6 || idat[0] != 0x78 || idat[1] & 0x20 != 0 || (u32::from(idat[0]) * 256 + u32::from(idat[1])) % 31 != 0 {
        return Err("not a zlib stream".into());
    }
    let (deflate, trailer) = idat[2..].split_at(idat.len() - 6);
    let (mut raw, mut at) = (Vec::new(), 0);
    loop {
        let head = deflate.get(at..at + 5).ok_or("deflate: truncated block header")?;
        if head[0] > 1 {
            return Err(format!("deflate: block type {} is not `stored`", head[0] >> 1));
        }
        let (len, nlen) = (u16::from_le_bytes([head[1], head[2]]), u16::from_le_bytes([head[3], head[4]]));
        if len ^ nlen != u16::MAX {
            return Err("deflate: a block's length and its complement disagree".into());
        }
        raw.extend_from_slice(deflate.get(at + 5..at + 5 + usize::from(len)).ok_or("deflate: truncated block")?);
        at += 5 + usize::from(len);
        if head[0] == 1 {
            break;
        }
    }
    if at != deflate.len() {
        return Err("deflate: data after the last block".into());
    }
    let (stored, computed) = (be32(trailer), adler32(&raw));
    if stored != computed {
        return Err(format!("zlib: Adler-32 is {stored:08x}, the {} bytes of data give {computed:08x}", raw.len()));
    }
    Ok(Png {
        width: be32(&header) as usize,
        height: be32(&header[4..]) as usize,
        bit_depth: header[8],
        color_type: header[9],
        kinds,
        cicp,
        adler: stored,
        raw,
    })
}

/// The rows of a decoded image without their filter bytes, which must be 0.
fn pixels(png: &Png, bytes_per_pixel: usize) -> Vec<u8> {
    let row = 1 + png.width * bytes_per_pixel;
    assert_eq!(png.raw.len(), row * png.height, "size of the inflated stream");
    let rows = png.raw.chunks_exact(row);
    rows.flat_map(|r| {
        assert_eq!(r[0], 0, "filter type");
        r[1..].iter().copied()
    })
    .collect()
}

#[test]
fn the_decoders_checksums_match_published_values() {
    // The check value of CRC-32 in every catalogue, and the CRC of an empty
    // IEND chunk, the last four bytes of any PNG file.
    assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    assert_eq!(crc32(b"IEND"), 0xae42_6082);
    // From the tests of Go's standard library, hash/adler32: long enough for
    // both sums to pass the modulus.
    assert_eq!(adler32(&[b'a'; 100_000]), 0x7966_0b4d);
    assert_eq!(adler32(&b"ABCDEFGHIJKLMNOPQRSTUVWXYZ".repeat(10_000)), 0x1105_88ee);
    assert_eq!(adler32(&[0; 100_000]), 0x86af_0001);
}

#[test]
fn a_black_image_carries_a_published_adler32() {
    // 33 x 1000 black pixels are 1000 rows of 1 + 99 zero bytes: the 100 000
    // zeros whose Adler-32 Go's tests publish, 100000 mod 65521 = 0x86af.
    let png = decode(&encode_rgb8(33, 1000, &[0; 99_000])).unwrap_or_else(|e| panic!("a decoder rejects the file: {e}"));
    assert_eq!(png.raw, [0; 100_000]);
    assert_eq!(png.adler, 0x86af_0001);
}

#[test]
fn large_8_bit_images_decode_to_their_pixels() {
    // White is the hardest case for the checksum's running sums, noise for
    // everything else; both span several deflate blocks.
    let (w, h) = (2100, 40);
    let mut state = 1u32;
    let noise = |_| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 24) as u8
    };
    for (name, rgb) in [("white", vec![255; w * h * 3]), ("noise", (0..w * h * 3).map(noise).collect::<Vec<u8>>())] {
        let png = decode(&encode_rgb8(w as u32, h as u32, &rgb)).unwrap_or_else(|e| panic!("{name}: a decoder rejects the file: {e}"));
        assert_eq!((png.width, png.height, png.bit_depth, png.color_type), (w, h, 8, 2), "{name}");
        assert_eq!(png.kinds, ["IHDR", "IDAT", "IEND"], "{name}");
        assert_eq!(png.cicp, None, "{name}");
        assert!(pixels(&png, 3) == rgb, "{name}: other pixels came back");
    }
}

#[test]
fn a_large_hdr10_image_decodes_to_its_code_values() {
    let (w, h) = (300, 50);
    let codes: Vec<u16> = (0..w * h * 3).map(|i| (i * 40_503 % 65_536) as u16).collect();
    let png = decode(&encode_rgb16_pq(w as u32, h as u32, &codes)).unwrap_or_else(|e| panic!("a decoder rejects the file: {e}"));
    assert_eq!((png.width, png.height, png.bit_depth, png.color_type), (w, h, 16, 2));
    // cICP stands before the image data. ITU-T H.273: primaries 9 (BT.2020),
    // transfer 16 (PQ), matrix 0 (RGB), full range.
    assert_eq!(png.kinds, ["IHDR", "cICP", "IDAT", "IEND"]);
    assert_eq!(png.cicp.as_deref(), Some(&[9, 16, 0, 1][..]));
    let back: Vec<u16> = pixels(&png, 6).chunks_exact(2).map(|b| u16::from_be_bytes([b[0], b[1]])).collect();
    assert!(back == codes, "other code values came back");
}

/// The same numbers without the chunk that makes them HDR: a file that says
/// nothing about its colours is sRGB.
#[test]
fn a_16_bit_srgb_image_differs_from_an_hdr10_one_by_its_label_only() {
    let (w, h) = (30, 20);
    let codes: Vec<u16> = (0..w * h * 3).map(|i| (i * 40_503 % 65_536) as u16).collect();
    let png = decode(&encode_rgb16(w as u32, h as u32, &codes)).unwrap_or_else(|e| panic!("a decoder rejects the file: {e}"));
    assert_eq!((png.width, png.height, png.bit_depth, png.color_type), (w, h, 16, 2));
    assert_eq!(png.kinds, ["IHDR", "IDAT", "IEND"]);
    let hdr = decode(&encode_rgb16_pq(w as u32, h as u32, &codes)).unwrap_or_else(|e| panic!("a decoder rejects the file: {e}"));
    assert!(png.raw == hdr.raw, "other code values than in the HDR10 file");
}
