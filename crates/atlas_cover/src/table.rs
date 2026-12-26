//! By what the globe's program finds a tile, and which colour is which (`Cover` in `shaders/ground_cover.glsl`).

use atlas_geo::cover::CLASSES;
use atlas_geo::cube::Tile;

/// Rows of the table, with four tiles each. (`COVER_ROWS` in the shader.)
const ROWS: usize = 128;
const KINDS: usize = CLASSES as usize;

/// How much of the light the ground gives back that is covered by each class, in linear sRGB. `docs/parts/cover.md` says where they are
/// from.
pub const COLOURS: [[f32; 3]; KINDS] = [
    [0.130, 0.170, 0.070], // nobody knows what is there: land as it is without this
    [0.040, 0.073, 0.022], // trees
    [0.135, 0.135, 0.040], // shrubs
    [0.140, 0.235, 0.055], // grass
    [0.390, 0.325, 0.130], // fields
    [0.228, 0.172, 0.160], // built
    [0.390, 0.385, 0.330], // rock and sand
    [0.700, 0.750, 0.800], // ice
    [0.020, 0.060, 0.140], // water, as the sea
    [0.035, 0.130, 0.115], // wet ground
    [0.018, 0.047, 0.045], // mangroves
    [0.235, 0.270, 0.155], // moss
];

/// What the globe's program is told about the tiles that are there, word by word as it reads it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Table([u32; Table::WORDS]);

impl Table {
    /// So many words it has: the tiles, the colours, and four numbers.
    pub const WORDS: usize = 4 * ROWS + 4 * KINDS + 4;
    const COLOURS: usize = 4 * ROWS;
    const SCATTER: usize = Self::COLOURS + 4 * KINDS;

    /// One without a tile, for ground of which there are so many levels.
    pub(crate) fn new(levels: u8) -> Self {
        let mut words = [0; Self::WORDS];
        for (class, (words, [r, g, b])) in words[Self::COLOURS..].chunks_exact_mut(4).zip(COLOURS).enumerate() {
            let is_known = if class > 0 { 1.0 } else { 0.0 };
            words.copy_from_slice(&[r, g, b, is_known].map(f32::to_bits));
        }
        words[Self::SCATTER] = 1;
        words[Self::SCATTER + 1] = u32::from(levels - 1);
        Self(words)
    }

    pub fn words(&self) -> &[u32; Self::WORDS] {
        &self.0
    }

    /// Puts these tiles into it, each with what is told of it (7 bits, and not 0), in place of all others.
    ///
    /// The number of every tile is multiplied with one that is the same for all. Its upper bits say in which row it is. If there are
    /// more than four in a row another number is tried, and with as many tiles as there can be every other one or so is right.
    pub(crate) fn fill(&mut self, tiles: &[(Tile, u32)], coarser: f32) {
        self.0[Self::SCATTER + 2] = coarser.to_bits();
        // (The coarsest comes first.)
        self.0[Self::SCATTER + 3] = tiles.first().map_or(0, |(tile, _)| tile.level.into());
        let mut scatter = self.0[Self::SCATTER];
        while !self.try_with(tiles, scatter) {
            // (Any that is odd will do. These are far from each other.)
            scatter = scatter.wrapping_mul(0x9e37_79b1).wrapping_add(0x3c6e_f362) | 1;
        }
        self.0[Self::SCATTER] = scatter;
    }

    fn try_with(&mut self, tiles: &[(Tile, u32)], scatter: u32) -> bool {
        let rows = &mut self.0[..4 * ROWS];
        rows.fill(0);
        tiles.iter().all(|(tile, told)| {
            let number = number(*tile).wrapping_mul(scatter);
            let row = 4 * (number >> 25) as usize;
            let free = rows[row..row + 4].iter_mut().find(|entry| **entry == 0);
            free.map(|entry| *entry = number << 7 | told).is_some()
        })
    }

    /// What was given for `coarser` last.
    pub(crate) fn coarser(&self) -> f32 {
        f32::from_bits(self.0[Self::SCATTER + 2])
    }

    /// What is told of a tile, as the shader finds it. 0: nothing.
    #[cfg(test)]
    pub(crate) fn told(&self, tile: Tile) -> u32 {
        let number = number(tile).wrapping_mul(self.0[Self::SCATTER]);
        let row = 4 * (number >> 25) as usize;
        self.0[row..row + 4].iter().filter(|entry| **entry >> 7 == number & 0x1ff_ffff).fold(0, |told, entry| told | entry & 127)
    }
}

/// A number that no other tile has, up to [`FINEST`](crate::FINEST).
fn number(tile: Tile) -> u32 {
    ((((1 << tile.level) + tile.y) << tile.level) + tile.x) << 3 | u32::from(tile.face)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FINEST, MOST_PLACES};
    use atlas_geo::cube::FACES;

    /// Every tile is found that is in it, and no other, however they lie: side by side as in a picture, or anywhere.
    #[test]
    fn every_tile_is_found_and_no_other() {
        let mut random = 1u32;
        let mut next = |below: u32| {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((u64::from(random) * u64::from(below)) >> 32) as u32
        };
        let mut table = Table::new(FINEST + 1);
        for round in 0..300 {
            let level = next(u32::from(FINEST) + 1) as u8;
            let first = Tile { level, face: next(FACES.into()) as u8, x: next(1 << level), y: next(1 << level) };
            let mut tiles: Vec<(Tile, u32)> = vec![];
            while tiles.len() < MOST_PLACES {
                let level = if round % 2 == 0 { level } else { next(u32::from(FINEST) + 1) as u8 };
                let last = (1 << level) - 1;
                let tile = match round % 3 {
                    0 => Tile { level, face: next(FACES.into()) as u8, x: next(1 << level), y: next(1 << level) },
                    _ => {
                        let near = first.above(level.min(first.level));
                        Tile { x: (near.x + next(12)).min((1 << near.level) - 1), y: (near.y + next(12)).min(last), ..near }
                    }
                };
                if tiles.iter().any(|(there, _)| *there == tile) {
                    // (There may be no more of them where it began.)
                    if next(200) == 0 { break } else { continue }
                }
                tiles.push((tile, 1 + next(127)));
            }
            table.fill(&tiles, 0.25);
            assert!(tiles.iter().all(|(tile, told)| table.told(*tile) == *told), "round {round}");
            for (tile, _) in &tiles {
                for other in [Tile { x: tile.x ^ 1, ..*tile }, Tile { face: (tile.face + 1) % FACES, ..*tile }] {
                    let there = tiles.iter().any(|(tile, _)| *tile == other);
                    assert!(other.x >> other.level != 0 || there == (table.told(other) != 0), "round {round}: {other:?}");
                }
            }
        }
    }

    /// The words are where the shader has them, by the rules for a block of this kind (std140).
    #[test]
    fn the_words_are_where_the_shader_reads_them() {
        let mut table = Table::new(12);
        table.fill(&[(Tile::whole(3), 5)], 0.75);
        let words = table.words();
        assert_eq!(size_of_val(words), 128 * 16 + 12 * 16 + 16);
        assert_eq!(words[512..516], [0.130f32.to_bits(), 0.170f32.to_bits(), 0.070f32.to_bits(), 0]);
        assert_eq!(words[512 + 4 * 11 + 2..560], [0.155f32, 1.0].map(f32::to_bits));
        assert_eq!(words[560..], [1, 11, 0.75f32.to_bits(), 0]);
        // Number 1 << 3 | 3, times 1: row 0, and the number before what is told.
        assert_eq!(words[..5], [11 << 7 | 5, 0, 0, 0, 0]);
    }
}
