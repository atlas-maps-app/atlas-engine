//! Writes areas and lines in tiles. What is in the files: `crates/atlas_gate/src/mosaic.rs` and
//! `strokes.rs` beside it.

use atlas_geo::mosaic::{Corner, Cover, Mosaic};
use atlas_geo::strokes::Strokes;

/// The file that the engine reads.
pub fn write(mosaic: &Mosaic) -> Vec<u8> {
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

/// The file of lines that the engine reads.
pub fn write_strokes(strokes: &Strokes) -> Vec<u8> {
    let size = strokes.size();
    let mut out = head(b"STROKES\x01", strokes.levels(), [size.pieces, size.strokes, size.corners]);
    for (i, piece) in strokes.pieces().iter().enumerate() {
        number(&mut out, 2 * strokes.of(i).len() as u32 + u32::from(piece.quarters().is_some()));
        let mut before = 0;
        for stroke in strokes.of(i) {
            number(&mut out, u32::from(stroke.rank - before));
            before = stroke.rank;
            corners(&mut out, stroke.corners);
        }
    }
    sealed(out)
}

fn head(name: &[u8; 8], levels: u8, counts: [usize; 3]) -> Vec<u8> {
    let mut out = name.to_vec();
    out.push(levels);
    for n in counts {
        out.extend(u32::try_from(n).expect("what is in tiles is counted with 32 bits").to_le_bytes());
    }
    out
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

fn sealed(mut out: Vec<u8>) -> Vec<u8> {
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
fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |sum, byte| (0..8).fold(sum ^ u32::from(*byte), |sum, _| sum >> 1 ^ (0xedb8_8320 & (sum & 1).wrapping_neg())))
}
