//! Packs answers with yes or no, each by how likely it was. How they are read: `crates/atlas_gate/src/cover.rs`.

/// A number that says one answer after the other (an arithmetic code).
pub struct Code {
    /// The lowest number that says what was said so far, and how many there are from it on.
    low: u64,
    range: u32,
    bytes: Vec<u8>,
}

impl Code {
    pub fn new() -> Self {
        Self { low: 0, range: u32::MAX, bytes: Vec::new() }
    }

    /// Says a yes or a no, if a yes had this chance in parts of 32768. It has the lower part.
    pub fn say(&mut self, chance: u32, yes: bool) {
        let bound = self.range / 32_768 * chance;
        if yes {
            self.range = bound;
        } else {
            self.low += u64::from(bound);
            self.range -= bound;
        }
        while self.range < 1 << 24 {
            self.shift();
            self.range <<= 8;
        }
    }

    /// Gives away the highest of the four bytes that are still open.
    fn shift(&mut self) {
        if self.low >> 32 != 0 {
            // One more in the bytes before.
            for byte in self.bytes.iter_mut().rev() {
                *byte = byte.wrapping_add(1);
                if *byte != 0 {
                    break;
                }
            }
        }
        self.bytes.push((self.low >> 24) as u8);
        self.low = (self.low & 0x00ff_ffff) << 8;
    }

    pub fn end(mut self) -> Vec<u8> {
        // Of all numbers that say the same the one with the most zeros at its end: they are left out.
        let last = self.low + u64::from(self.range) - 1;
        let zeros = (0..32).rev().find(|digits| (last >> digits << digits) >= self.low).unwrap_or(0);
        self.low = last >> zeros << zeros;
        (0..4).for_each(|_| self.shift());
        let long = self.bytes.iter().rposition(|byte| *byte != 0).map_or(0, |last| last + 1);
        self.bytes.truncate(long);
        self.bytes
    }
}
