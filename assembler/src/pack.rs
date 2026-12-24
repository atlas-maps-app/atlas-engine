//! Packs heights in tiles. What is in the file, and how a number comes out of it again:
//! `crates/atlas_gate/src/heights.rs`.

use atlas_geo::heights::{Bounds, DOUBTS};

/// Kinds of numbers.
const KINDS: usize = 63;
/// Chances are parts of this.
const WHOLE: u32 = 1024;
/// Where a state begins and ends.
const FULL: u32 = 1 << 16;

/// A number of steps, how much it was in doubt, and which of the four states it goes into.
#[derive(Clone, Copy)]
pub struct Number {
    pub steps: i16,
    pub doubt: u8,
    pub state: u8,
}

/// The kind of a number, the digits that follow it, and how many there are.
fn kind(steps: i16) -> (usize, u32, u32) {
    let size = u32::from(steps.unsigned_abs());
    if size <= 7 {
        return ((steps + 7) as usize, 0, 0);
    }
    let digits = size.ilog2() - 1;
    let kind = 4 * (digits - 2) + 2 * (size >> digits & 1) + u32::from(steps < 0);
    (15 + kind as usize, size & ((1 << digits) - 1), digits)
}

/// How often each kind occurs with each doubt.
pub struct Counts([[u64; KINDS]; DOUBTS]);

impl Counts {
    pub fn new() -> Self {
        Self([[0; KINDS]; DOUBTS])
    }

    pub fn count(&mut self, numbers: &[Number]) {
        for number in numbers {
            self.0[usize::from(number.doubt)][kind(number.steps).0] += 1;
        }
    }

    pub fn chances(&self) -> Chances {
        Chances(self.0.map(|counts| shares(&counts)))
    }
}

/// Shares of 1024 for so many of each, in proportion, but at least 1 for all that there are.
fn shares(counts: &[u64; KINDS]) -> [u32; KINDS] {
    let mut counts = *counts;
    if counts == [0; KINDS] {
        // Nobody will need them, but there have to be some.
        counts[7] = 1;
    }
    let mut shares = counts.map(|count| u32::from(count > 0));
    for _ in shares.iter().sum()..WHOLE {
        // One more for the one that has the least for what it is.
        let mut least = 0;
        for i in 1..KINDS {
            if counts[i] * u64::from(2 * shares[least] + 1) > counts[least] * u64::from(2 * shares[i] + 1) {
                least = i;
            }
        }
        shares[least] += 1;
    }
    shares
}

pub struct Chances([[u32; KINDS]; DOUBTS]);

impl Chances {
    /// Packs the numbers of a tile, which must have been counted: from the last to the first, because
    /// a state gives back first what it took last.
    pub fn packed(&self, numbers: &[Number]) -> Vec<u8> {
        let mut states = [FULL; 4];
        let mut words: Vec<u16> = Vec::new();
        for number in numbers.iter().rev() {
            // A state that would grow beyond 32 bits gives away its lower half.
            let mut below = |x: u32, end: u64| {
                if u64::from(x) < end {
                    return x;
                }
                words.push(x as u16);
                x >> 16
            };
            let (kind, more, digits) = kind(number.steps);
            let mut x = states[usize::from(number.state)];
            if digits > 0 {
                x = below(x, 1 << (32 - digits)) << digits | more;
            }
            let chances = &self.0[usize::from(number.doubt)];
            let (chance, begin) = (chances[kind], chances[..kind].iter().sum::<u32>());
            x = below(x, u64::from(chance) << 22);
            states[usize::from(number.state)] = x / chance * WHOLE + x % chance + begin;
        }
        // Not more than it takes: there will be many of them.
        let mut out = Vec::with_capacity(4 * states.len() + 2 * words.len());
        out.extend(states.iter().flat_map(|state| state.to_le_bytes()));
        out.extend(words.iter().rev().flat_map(|word| word.to_le_bytes()));
        out
    }
}

/// A tile as it is in the file.
pub struct Packed {
    pub bytes: Vec<u8>,
    pub bounds: Bounds,
    /// How far the ground is from it at most, in halves of a metre.
    pub off: u16,
}

/// The file that the engine reads: the steps of its levels, the chances, and every tile in order.
pub fn file(steps: &[u16], chances: &Chances, tiles: &[Packed]) -> Vec<u8> {
    let mut out = b"HEIGHTS\x01".to_vec();
    // The last one says that heights are over the geoid EGM2008.
    out.extend([steps.len() as u8, 1]);
    out.extend(steps.iter().flat_map(|step| step.to_le_bytes()));
    out.extend(chances.0.iter().flatten().flat_map(|chance| (*chance as u16).to_le_bytes()));
    for tile in tiles {
        // It has less than 50 KB: no number takes more than 10 bits for its kind and 14 for its digits.
        out.extend((tile.bytes.len() as u16).to_le_bytes());
        out.extend([tile.bounds.lowest, tile.bounds.highest].iter().flat_map(|metres| metres.to_le_bytes()));
        out.extend(tile.off.to_le_bytes());
        out.extend(crate::file::crc32(&tile.bytes).to_le_bytes());
    }
    let mut out = crate::file::sealed(out);
    out.reserve_exact(tiles.iter().map(|tile| tile.bytes.len()).sum());
    tiles.iter().for_each(|tile| out.extend_from_slice(&tile.bytes));
    out
}
