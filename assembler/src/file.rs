//! Writes areas and lines in tiles, names, letters and stars. What is in the files: `mosaic.rs`,
//! `strokes.rs`, `names.rs`, `letters.rs` and `stars.rs` in `crates/atlas_gate/src`.

use atlas_geo::mosaic::{Corner, Cover, Mosaic};
use atlas_geo::names::{Kind, Names};
use atlas_geo::planets::{Light, light_of};
use atlas_geo::strokes::Strokes;
use atlas_text::Letters;
use core::f64::consts::PI;

/// The file that the engine reads: of the whole Earth, because it does not say which tile it is of.
pub fn write(mosaic: &Mosaic) -> Vec<u8> {
    assert!(mosaic.tile().is_none(), "areas of one tile have no file of their own");
    let size = mosaic.size();
    let mut out = head(b"MOSAIC\0\x01", mosaic.levels(), [size.pieces, size.chains, size.corners]);
    for (i, piece) in mosaic.pieces().iter().enumerate() {
        let cover = match piece.cover {
            Cover::None => 0,
            Cover::All => 1,
            Cover::Part { corner } => 2 + u8::from(corner),
        };
        out.push(cover + if piece.quarters().is_some() { 4 } else { 0 });
        if cover < 2 {
            continue;
        }
        number(&mut out, mosaic.chains(i).len() as u32);
        for chain in mosaic.chains(i) {
            corners(&mut out, chain);
        }
    }
    sealed(out)
}

/// The file of lines that the engine reads, of the whole Earth as well.
pub fn write_strokes(strokes: &Strokes) -> Vec<u8> {
    assert!(strokes.tile().is_none(), "lines of one tile have no file of their own");
    let size = strokes.size();
    let mut out = head(b"STROKES\x02", strokes.levels(), [size.pieces, size.strokes, size.corners]);
    for (i, piece) in strokes.pieces().iter().enumerate() {
        let count = strokes.of(i).len();
        number(&mut out, 2 * count as u32 + u32::from(piece.quarters().is_some()));
        // Dashes are the last ones, and have higher numbers than any other line.
        let (whole, mut before) = (count - strokes.dashes(i), 0);
        for (n, stroke) in strokes.of(i).enumerate() {
            let here = stroke.rank + if n < whole { 0 } else { 64 };
            number(&mut out, u32::from(here - before));
            before = here;
            corners(&mut out, stroke.corners);
        }
    }
    sealed(out)
}

/// The file of names that the engine reads.
pub fn write_names(names: &Names) -> Vec<u8> {
    let mut out = b"NAMES\0\0\x01".to_vec();
    counts(&mut out, [names.len(), names.texts()]);
    for name in names.iter() {
        out.extend([name.place.lat(), name.place.lon()].map(i32::to_le_bytes).concat());
        let kind = match name.kind {
            Kind::Country => 0,
            Kind::Town => 1,
            Kind::Sea => 0x80,
        };
        out.extend([kind + 2 * name.rank, name.fills, name.text.len() as u8]);
    }
    names.iter().for_each(|name| out.extend(name.text.as_bytes()));
    sealed(out)
}

/// The file of letters that the engine reads.
pub fn write_letters(letters: &Letters) -> Vec<u8> {
    let mut out = b"LETTERS\x01".to_vec();
    counts(&mut out, [letters.len(), letters.samples().len()]);
    for letter in letters.iter() {
        out.extend(u32::from(letter.character).to_le_bytes());
        out.extend(letter.advance.to_le_bytes());
        out.extend(letter.from.map(|at| at as u8));
        out.extend(letter.size);
    }
    out.extend(letters.samples());
    sealed(out)
}

/// The file of stars that the engine reads, if the brightest come first ([`stars`](crate::stars) has them so).
/// Their directions are by the Earth's equator of the year 2000. It is an error if one is brighter or fainter
/// than the file can say.
pub fn write_stars(stars: &[Light]) -> Result<Vec<u8>, String> {
    let mut packed = Vec::new();
    for (n, star) in stars.iter().enumerate() {
        let magnitude = -2.5 * (star.light / light_of(0.0)).log10();
        let steps = (100.0 * (magnitude + 2.0)).round();
        if !(0.0..1024.0).contains(&steps) {
            return Err(format!("star {n} has the magnitude {magnitude:.2}, and there is room for -2.00 to 8.23"));
        }
        let turn = star.direction.y.atan2(star.direction.x) / (2.0 * PI);
        let up = star.direction.z.clamp(-1.0, 1.0).asin() / PI + 0.5;
        let [red, _, blue] = star.color.map(f64::from);
        // Each has as many bits as this says, and room for the next one is above them.
        let parts = [
            ((turn * 4_194_304.0).round().rem_euclid(4_194_304.0), 22),
            ((up * 2_097_152.0).round().min(2_097_151.0), 21),
            (steps, 10),
            (((red - 52.0) / 6.0).round().clamp(0.0, 31.0), 5),
            ((blue / 4.0).round().min(63.0), 6),
        ];
        let bits = parts.iter().rev().fold(0, |bits: u64, (number, room)| bits << room | *number as u64);
        packed.push(bits);
    }
    let mut out = b"STARS\0\0\x01".to_vec();
    counts(&mut out, [packed.len()]);
    out.extend(packed.iter().flat_map(|bits| bits.to_le_bytes()));
    Ok(sealed(out))
}

fn head(name: &[u8; 8], levels: u8, sizes: [usize; 3]) -> Vec<u8> {
    let mut out = name.to_vec();
    out.push(levels);
    counts(&mut out, sizes);
    out
}

fn counts<const N: usize>(out: &mut Vec<u8>, counts: [usize; N]) {
    for n in counts {
        out.extend(u32::try_from(n).expect("everything is counted with 32 bits").to_le_bytes());
    }
}

/// How many corners, and how far each is from the one before.
fn corners(out: &mut Vec<u8>, corners: &[Corner]) {
    number(out, corners.len() as u32);
    let mut last = [0; 2];
    for corner in corners {
        let corner = corner.map(i32::from);
        for axis in 0..2 {
            let steps = corner[axis] - last[axis];
            number(out, (steps << 1 ^ steps >> 31) as u32);
        }
        last = corner;
    }
}

/// Puts the sum of all bytes behind them.
pub fn sealed(mut out: Vec<u8>) -> Vec<u8> {
    let sum = crc32(&out);
    out.extend(sum.to_le_bytes());
    out
}

fn number(out: &mut Vec<u8>, mut n: u32) {
    while n > 127 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
}

/// Bit by bit, after its definition: the reader has a fast one of its own.
pub fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |sum, byte| (0..8).fold(sum ^ u32::from(*byte), |sum, _| sum >> 1 ^ (0xedb8_8320 & (sum & 1).wrapping_neg())))
}
