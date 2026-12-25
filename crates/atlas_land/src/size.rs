//! How much of the GPU's memory what is in a tile takes. The engine is to have places of the same size for
//! the blocks of a file (`docs/parts/store.md`), so whoever makes one has to know what fits into them.

use crate::fans::Fans;
use crate::{LONGEST, MAX_CORNERS, lines, longest_line, squares};
use alloc::vec::Vec;
use atlas_geo::mosaic::{Mosaic, STEPS};
use atlas_geo::strokes::Strokes;

/// So many words may what is in the tiles of a block take. With one more, which ends the last of its lines
/// (`shaders/line.vert`), they are 128 KB. (Why so many: `docs/parts/store.md`.)
pub const SLOT: usize = (128 << 10) / 4 - 1;

/// Counts the words that [`crate::Land::with`] makes, tile by tile.
#[derive(Default)]
pub struct Words {
    fans: Fans,
    words: Vec<u32>,
}

impl Words {
    /// Those of piece `i` of areas. (If there are more than [`MAX_CORNERS`] it is as if there were no end.)
    pub fn of_area(&mut self, mosaic: &Mosaic, i: usize) -> usize {
        self.words.clear();
        let level = mosaic.pieces()[i].tile.level;
        let longest = if level + 1 == mosaic.levels() { LONGEST } else { f64::INFINITY };
        let shift = STEPS.ilog2() - squares(level);
        self.fans.outline(mosaic, i, shift, longest, MAX_CORNERS, &mut self.words).map_or(usize::MAX, |()| self.words.len())
    }

    /// Those of piece `i` of lines.
    pub fn of_lines(&mut self, strokes: &Strokes, i: usize) -> usize {
        self.words.clear();
        let longest = longest_line(strokes.pieces()[i].tile.level, strokes.levels());
        lines::tile(strokes.of(i), longest, MAX_CORNERS, &mut self.words, &mut Vec::new()).map_or(usize::MAX, |_| self.words.len())
    }
}
