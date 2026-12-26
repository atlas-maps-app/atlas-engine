//! Answers with yes or no that are packed as one number (an arithmetic code), each by how likely it was. What it does: `cover.rs`.

/// Takes them out of the bytes, one after the other.
pub struct Answers<'a> {
    input: &'a [u8],
    /// Where the next byte is. Beyond the end there are zeros.
    at: usize,
    range: u32,
    code: u32,
}

/// All chances are parts of this.
const WHOLE: u32 = 1 << 15;

impl<'a> Answers<'a> {
    pub fn new(input: &'a [u8]) -> Self {
        let code = (0..4).fold(0, |code, i| code << 8 | u32::from(input.get(i).copied().unwrap_or(0)));
        Self { input, at: 4, range: u32::MAX, code }
    }

    /// The next one, if a yes had this chance, in parts of 32768.
    #[inline(always)]
    pub fn next(&mut self, chance: u32) -> bool {
        let bound = self.range / WHOLE * chance;
        let yes = self.code < bound;
        if yes {
            self.range = bound;
        } else {
            self.range -= bound;
            self.code -= bound;
        }
        while self.range < 1 << 24 {
            self.range <<= 8;
            self.code = self.code << 8 | u32::from(self.input.get(self.at).copied().unwrap_or(0));
            self.at += 1;
        }
        yes
    }

    /// Where the first byte is that nobody asked for, if there is one.
    pub fn left(&self) -> Option<usize> {
        (self.at < self.input.len()).then_some(self.at)
    }
}
