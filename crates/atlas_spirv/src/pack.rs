//! A program in a third of its bytes.
//!
//! The words of a program are small numbers for the most part, or ids: numbers for what an
//! instruction has made. If ids are numbered in the order in which they first appear, and
//! `xtask shaders` sees to that, most of them are new, or were a moment ago. So a word takes one
//! byte if it is a small number or an id like that, and else as many as it has groups of seven
//! bits. For the shaders of this repository that is as good as a general compression, and it is
//! undone without tables and without memory (`docs/parts/spirv.md`).
//!
//! - A byte below 96 is that number. (The types that nearly every instruction names are among
//!   these. Their ids come right behind all that the head of a program says something about, some
//!   60 of them in the globe's.)
//! - A byte from 96 to 127 is an id: as many before the next new one as it is more than 96. With 96
//!   itself that one is no longer new.
//! - From 128 on a byte is not alone. Its lower seven bits are the lowest of a number, and those of
//!   the next byte follow, up to one below 128, which is the last.
//! - The first word of an instruction has its kind in the lower half and its length in the upper
//!   one. That would never fit into two bytes. So it is turned: the lowest four bits of the length,
//!   then the kind, then what is left of the length.

use crate::Reason;

/// So many words come before the first instruction.
const HEADER: u32 = 5;
const NEW: u32 = 96;
const MORE: u32 = 128;

/// A program of `WORDS` words in `BYTES` bytes, which is [`packed_len`] of it.
pub struct Packed<const WORDS: usize, const BYTES: usize>([u8; BYTES]);

/// How many bytes a program takes when it is packed.
pub const fn packed_len(program: &[u32]) -> usize {
    pack::<0>(program).1
}

impl<const WORDS: usize, const BYTES: usize> Packed<WORDS, BYTES> {
    /// For a `static`: so it is done while the engine is compiled, and only this is in it.
    pub const fn of(program: &[u32; WORDS]) -> Self {
        let (bytes, len) = pack(program);
        assert!(len == BYTES, "it takes `packed_len` bytes");
        Self(bytes)
    }

    /// The program, word for word.
    pub fn unpack(&self) -> Result<[u32; WORDS], Reason> {
        let mut words = [0; WORDS];
        unpack(&self.0, &mut words)?;
        Ok(words)
    }
}

/// The bytes, up to `ROOM`, and how many there would be.
const fn pack<const ROOM: usize>(program: &[u32]) -> ([u8; ROOM], usize) {
    let (mut bytes, mut len) = ([0; ROOM], 0);
    let (mut newest, mut until_next) = (0, HEADER);
    let mut at = 0;
    while at < program.len() {
        let mut word = program[at];
        if until_next == 0 {
            until_next = word >> 16;
            word = (until_next >> 4) << 20 | (word & 0xffff) << 4 | until_next & 15;
        }
        let age = u32::wrapping_add(newest, 1).wrapping_sub(word);
        if age < MORE - NEW {
            len = put(&mut bytes, len, NEW + age);
            if age == 0 {
                newest = word;
            }
        } else {
            let mut alone = NEW;
            while word >= alone {
                len = put(&mut bytes, len, MORE | word);
                word >>= 7;
                alone = MORE;
            }
            len = put(&mut bytes, len, word);
        }
        until_next = until_next.saturating_sub(1);
        at += 1;
    }
    (bytes, len)
}

/// Writes the lower eight bits, if there is room, and returns how many bytes there are now.
const fn put(bytes: &mut [u8], len: usize, byte: u32) -> usize {
    if len < bytes.len() {
        bytes[len] = byte as u8;
    }
    len + 1
}

/// Undoes [`pack`]. An error if these are not the bytes of so many words.
fn unpack(bytes: &[u8], words: &mut [u32]) -> Result<(), Reason> {
    const BROKEN: Reason = "bytes that are not a packed program";
    let mut bytes = bytes.iter().map(|byte| u32::from(*byte));
    let mut next = || bytes.next().ok_or(BROKEN);
    let (mut newest, mut until_next) = (0u32, HEADER);
    for word in words {
        let mut byte = next()?;
        *word = byte;
        if (NEW..MORE).contains(&byte) {
            *word = newest.wrapping_add(1).wrapping_sub(byte - NEW);
            if byte == NEW {
                newest = *word;
            }
        } else if byte >= MORE {
            *word -= MORE;
            for shift in [7, 14, 21, 28] {
                byte = next()?;
                *word |= (byte & (MORE - 1)) << shift;
                if byte < MORE {
                    break;
                }
            }
            if byte >= MORE {
                return Err(BROKEN);
            }
        }
        if until_next == 0 {
            until_next = (*word >> 20) << 4 | *word & 15;
            *word = until_next << 16 | *word >> 4 & 0xffff;
        }
        until_next = until_next.saturating_sub(1);
    }
    if next().is_ok() { Err(BROKEN) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Random(u64);

    impl Random {
        fn below(&mut self, end: u32) -> u32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (((self.0 >> 32) * u64::from(end)) >> 32) as u32
        }

        /// Words like those of a program, and some that no program has.
        fn program(&mut self, len: usize) -> Vec<u32> {
            let (mut newest, mut left) = (0, HEADER);
            let mut word = || {
                if left == 0 {
                    // An instruction, now and then one that is longer than the program.
                    let most = [8, 8, 8, 40, 0xffff][self.below(5) as usize];
                    let len = self.below(most + 1);
                    left = len.saturating_sub(1);
                    return (len << 16) | self.below(400);
                }
                left -= 1;
                match self.below(8) {
                    0..=2 => {
                        newest += 1;
                        newest
                    }
                    3 | 4 => newest.saturating_sub(self.below(70)),
                    5 => self.below(200),
                    6 => (1 << self.below(32)) - self.below(2),
                    _ => self.below(u32::MAX),
                }
            };
            (0..len).map(|_| word()).collect()
        }
    }

    fn there_and_back(program: &[u32]) -> Vec<u8> {
        let (bytes, len) = pack::<10_000>(program);
        assert_eq!(len, packed_len(program));
        let mut words = vec![0; program.len()];
        assert_eq!(unpack(&bytes[..len], &mut words), Ok(()));
        assert!(words == program, "{program:x?}\nis {words:x?}");
        bytes[..len].to_vec()
    }

    /// Bytes written by hand after the description above.
    #[test]
    fn a_packed_program_is_as_described() {
        let program = [
            0x0723_0203,   // the header: 7 bits at a time from below 03 04 0c 39 (0111001), 0
            0x0001_0300,   // 0 6 4
            13 << 16 | 11, // 0b11 0100000 0001011
            200,           // 72 1
            0,
            2 << 16 | 17, // 17 << 4 | 2 = 274: 18 2
            1,            // the first id. It is a small number as well: the next new one it is, all the same.
            3 << 16 | 14, // 14 << 4 | 3 = 227: 99 1
            0,
            1,            // the newest
            5 << 16 | 71, // 71 << 4 | 5 = 1141: 117 8
            2,            // new
            95,           // small
            96,           // no longer small
            2,
            18 << 16 | 5, // 1 << 20 | 5 << 4 | 2 = 1048658: 82 0 64
            1,
        ];
        let bytes = [
            &[0x83, 0x84, 0x8c, 0x39][..],
            &[0x80, 0x86, 0x04],
            &[0x8b, 0x80, 0x34],
            &[0xc8, 0x01],
            &[0x61], // no id yet, so the next is 1, and 0 is one before it
            &[0x92, 0x02, 0x60],
            &[0xe3, 0x01, 0x62, 0x61],
            &[0xf5, 0x08, 0x60, 0x5f, 0xe0, 0x00, 0x61],
            &[0xd2, 0x80, 0x40, 0x62],
        ];
        assert_eq!(there_and_back(&program), bytes.concat());
    }

    #[test]
    fn whatever_the_words_are_they_come_back() {
        let mut random = Random(7);
        let mut long = 0;
        for _ in 0..3000 {
            let len = random.below(400) as usize;
            let program = random.program(len);
            long += usize::from(there_and_back(&program).len() > 2 * len);
        }
        assert!(long < 300, "{long}");
        there_and_back(&[]);
        there_and_back(&[u32::MAX; 40]);
        there_and_back(&[0; 40]);
        // One id after the other, up to the last there could be, and past it.
        there_and_back(&(1..500).collect::<Vec<_>>());
    }

    /// Nothing but what `pack` has made is taken for a program, however it is broken, and nothing
    /// panics.
    #[test]
    fn broken_bytes_are_an_error() {
        let mut random = Random(11);
        for _ in 0..200 {
            let program = random.program(60);
            let bytes = there_and_back(&program);
            let mut words = vec![0; program.len()];
            for len in 0..bytes.len() {
                assert!(unpack(&bytes[..len], &mut words).is_err(), "{len} of {}", bytes.len());
            }
            assert!(unpack(&[&bytes[..], &[0]].concat(), &mut words).is_err());
            for _ in 0..100 {
                let mut bytes = bytes.clone();
                let at = random.below(bytes.len() as u32) as usize;
                bytes[at] = random.below(256) as u8;
                let _ = unpack(&bytes, &mut words);
            }
        }
        // A number of more than five groups, and one that would go on after its fifth.
        assert!(unpack(&[255; 6], &mut [0]).is_err());
        assert!(unpack(&[255; 5], &mut [0]).is_err());
        assert!(unpack(&[255, 255, 255, 255, 15], &mut [0]).is_ok());
    }

    #[test]
    fn a_static_holds_the_packed_program_alone() {
        static PROGRAM: [u32; 8] = [0x0723_0203, 0x0001_0300, 0, 9, 0, 2 << 16 | 17, 1, 1 << 16 | 56];
        static PACKED: Packed<{ PROGRAM.len() }, { packed_len(&PROGRAM) }> = Packed::of(&PROGRAM);
        assert_eq!(PACKED.unpack(), Ok(PROGRAM));
        assert_eq!(size_of_val(&PACKED), packed_len(&PROGRAM));
    }
}
