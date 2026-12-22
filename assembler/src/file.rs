//! Writes areas in tiles. What is in the file: `crates/atlas_gate/src/mosaic.rs`.

use atlas_geo::mosaic::{Cover, Mosaic};

/// The file that the engine reads.
pub fn write(mosaic: &Mosaic) -> Vec<u8> {
    let size = mosaic.size();
    let mut out = b"MOSAIC\0\x01".to_vec();
    out.push(mosaic.levels());
    for n in [size.pieces, size.chains, size.corners] {
        out.extend(u32::try_from(n).expect("a mosaic counts with 32 bits").to_le_bytes());
    }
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
            number(&mut out, chain.len() as u32);
            let mut last = [0; 2];
            for corner in chain {
                let corner = corner.map(i32::from);
                for axis in 0..2 {
                    let steps = corner[axis] - last[axis];
                    number(&mut out, (steps << 1 ^ steps >> 31) as u32);
                }
                last = corner;
            }
        }
    }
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
