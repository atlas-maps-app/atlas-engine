//! A grid of characters over a picture, for a panel that helps to find faults (docs/parts/panel.md). Only the program for that
//! has it: the feature `panel`, which nothing for everybody switches on.
//!
//! A character is one word: which one, in which colour, on which ground, and how much that hides of the picture. The word 0 is
//! nothing at all, and shows the picture as it is.

/// Hard cap on the characters of a frame.
pub const MAX_CELLS: usize = 2048;
/// How many dots of a letter there are across and down.
pub const CELL: [u32; 2] = [8, 16];
/// So many different ones there are, and so many colours.
pub const GLYPHS: usize = 128;
pub const COLORS: usize = 16;
/// Push constants of the panel, in words.
pub const PANEL_WORDS: usize = 8;

/// Those that are no letters. From a space to `~` they have the numbers of ASCII.
pub mod glyph {
    /// A bar of `eighths` of the height, 1 to 8, from below. Two beside each other do not touch.
    pub const fn bar(eighths: u32) -> u32 {
        eighths
    }
    /// The border of a button, in the colour of the letter, a dot smaller than its characters: its upper left corner, what is
    /// between that and the upper right one, and so on, row by row.
    pub const EDGES: [[u32; 3]; 3] = [[9, 10, 11], [12, b' ' as u32, 13], [14, 15, 16]];
    /// What is off, on, or not there.
    pub const OFF: u32 = 17;
    pub const ON: u32 = 18;
    pub const ABSENT: u32 = 19;
    pub const DEGREE: u32 = 20;
    pub const TIMES: u32 = 21;
    /// More of a page is above, or below.
    pub const ABOVE: u32 = 22;
    pub const BELOW: u32 = 23;
    /// A line across, in the middle.
    pub const RULE: u32 = 24;
}

/// Colours, by what they are for. (`atlas_engine` says what they look like in each output.)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Color {
    None = 0,
    /// Behind everything.
    Ground = 1,
    /// A button, one that is on, one under a finger, and one that does harm.
    Button = 2,
    ButtonOn = 3,
    Pressed = 4,
    Danger = 5,
    /// What is read first, and what is not.
    Ink = 6,
    Dim = 7,
    Good = 8,
    Late = 9,
    Bad = 10,
    Line = 11,
    Title = 12,
}

/// How a character looks, but for which one it is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Look {
    pub ink: Color,
    pub ground: Color,
    /// How much of the picture the ground hides, of 255.
    pub hides: u8,
}

/// The upper left quarter of one that is twice as wide and high. The others: with one of the next two bits, or both.
const LARGE: u32 = 1 << 24;
const RIGHT: u32 = 1 << 25;
const LOWER: u32 = 1 << 26;
const ALL_BITS: u32 = 0x07ff_ffff;

impl Look {
    /// This character. What there is none of is a question mark.
    pub const fn of(self, glyph: u32) -> u32 {
        let glyph = if glyph < GLYPHS as u32 { glyph } else { b'?' as u32 };
        glyph | (self.ink as u32) << 8 | (self.ground as u32) << 12 | (self.hides as u32) << 16
    }

    /// The quarters of one that is twice as wide and high: the two above, and the two below.
    pub const fn large(self, glyph: u32) -> [[u32; 2]; 2] {
        let word = self.of(glyph) | LARGE;
        [[word, word | RIGHT], [word | LOWER, word | RIGHT | LOWER]]
    }
}

/// The grid, and where in the picture it is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Panel {
    /// Its upper left corner, in pixels to the right and down from that of the picture that people see.
    pub at: [u32; 2],
    /// Without any there is no panel.
    pub columns: u32,
    pub rows: u32,
    /// How many pixels a dot of a letter is wide and high.
    pub scale: u32,
    /// Row by row. Behind the last row they are of no meaning.
    pub cells: [u32; MAX_CELLS],
}

impl Panel {
    pub const NONE: Self = Self { at: [0; 2], columns: 0, rows: 0, scale: 1, cells: [0; MAX_CELLS] };

    /// The characters that are drawn.
    #[inline]
    pub fn drawn(&self) -> &[u32] {
        let count = self.columns.saturating_mul(self.rows) as usize;
        &self.cells[..count.min(MAX_CELLS)]
    }

    /// Whether it can be drawn: whoever makes one by hand can say anything.
    pub fn check(&self) -> Result<(), &'static str> {
        /// No picture has as many pixels, by far.
        const FAR: u32 = 1 << 20;
        if self.columns.checked_mul(self.rows).is_none_or(|count| count as usize > MAX_CELLS) {
            return Err("a panel with more characters than there is room for");
        }
        if self.scale == 0 || self.scale > 64 || self.at.iter().any(|at| *at > FAR) {
            return Err("a panel that is not where a picture is");
        }
        if self.drawn().iter().any(|word| word & 0xff >= GLYPHS as u32 || word & !ALL_BITS != 0) {
            return Err("a panel with characters that do not exist");
        }
        Ok(())
    }
}
