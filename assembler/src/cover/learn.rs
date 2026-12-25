//! Learns how likely a yes is for each question that a tile is told by.
//!
//! The logarithm of how much more likely a yes is than a no is a sum of numbers, one out of each table
//! ([`atlas_geo::cover`]). For question after question each of these goes a little to where the answer would have been less of a
//! surprise (logistic regression by stochastic gradient descent). All of it is done in whole numbers, so that it comes out the same everywhere.

use super::{Level, hemmed};
use atlas_geo::cover::{Answers, Cells, Room, WEIGHTS, WHOLE, Weights, chance, finer};
use atlas_geo::cube::Tile;
use core::ops::Range;

/// So many tiles it learns from at the most, and so many times.
const TILES: usize = 3000;
const ROUNDS: usize = 2;
/// A 16th has so many parts here.
const PARTS: i64 = 1 << 20;

/// Knows the tile, and answers accordingly.
pub struct Told<'a, F> {
    pub cells: &'a Cells,
    /// Hears every question and its answer.
    pub each: F,
}

impl<F: FnMut(&[usize], bool)> Answers for Told<'_, F> {
    fn are<const N: usize>(&mut self, class: u8, columns: Range<usize>, rows: Range<usize>, by: [usize; N]) -> bool {
        let yes = self.cells.rows()[rows].iter().all(|row| row[columns.clone()].iter().all(|cell| *cell == class));
        (self.each)(&by, yes);
        yes
    }
}

/// Asks all questions about a tile.
pub fn told(levels: &[Level], tile: Tile, cells: &Cells, room: &mut Room, each: impl FnMut(&[usize], bool)) -> Result<(), String> {
    let coarse = tile.within().map(|(coarser, quarter)| (hemmed(&levels[usize::from(coarser.level)], coarser), quarter));
    let (coarse, quarter) = (coarse.as_ref().map(|(cells, _)| cells), coarse.as_ref().map_or(0, |(_, quarter)| *quarter));
    let mut out = Cells::all(0);
    finer(coarse, quarter, &mut Told { cells, each }, room, &mut out);
    // What the engine will make of the same answers.
    if out == *cells { Ok(()) } else { Err(format!("{tile:?} is not told by its answers")) }
}

/// The numbers for tiles like these.
pub fn learned(levels: &[Level]) -> Result<Box<Weights>, String> {
    // Tiles without borders teach nothing. The others come in an order that has nothing to do with where they are.
    let mut tiles: Vec<Tile> =
        levels.iter().flat_map(|level| level.tiles.iter().filter(|(_, kept)| !kept.is_plain()).map(|(tile, _)| *tile)).collect();
    let mixed = |tile: &Tile| {
        let z = (tile.number() << 5 | u64::from(tile.level)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z ^ z >> 27
    };
    tiles.sort_by_key(|tile| (mixed(tile), tile.level, tile.number()));
    tiles.truncate(TILES);

    let mut numbers = vec![0i64; WEIGHTS];
    let mut heard = vec![0i64; WEIGHTS];
    let mut room = Room::default();
    for round in 0..ROUNDS {
        for tile in &tiles {
            let cells = hemmed(&levels[usize::from(tile.level)], *tile);
            told(levels, *tile, &cells, &mut room, |by, yes| {
                let sum: i64 = by.iter().map(|place| numbers[*place]).sum();
                let sum = (sum + PARTS / 2).div_euclid(PARTS).clamp(-1000, 1000) as i32;
                // How much of a surprise it was, from -WHOLE to WHOLE.
                let wrong = i64::from(if yes { WHOLE } else { 0 }) - i64::from(chance(sum));
                for place in by {
                    heard[*place] += 1;
                    // Large steps for what was rarely heard, and later small ones: 6 / (4 + n) of the surprise, 0.0045 of it at least, and half of that in
                    // the second round. One is e times as likely, 16 of these numbers.
                    let step = (6 * 16 * PARTS / (4 + heard[*place])).max(9 * 16 * PARTS / (2000 << round));
                    numbers[*place] += wrong * step / i64::from(WHOLE);
                }
            })?;
        }
    }
    let rounded = |number: &i64| (number + PARTS / 2).div_euclid(PARTS).clamp(-127, 127) as i8;
    let numbers: Box<[i8]> = numbers.iter().map(rounded).collect();
    numbers.try_into().map_err(|_| "not as many numbers as there are".into())
}
