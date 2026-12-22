//! Decompression of DEFLATE streams (RFC 1951), bare or wrapped as zlib does it
//! (RFC 1950). It accepts what zlib accepts.
//!
//! Everything happens in the caller's buffer and on the stack: nothing is
//! allocated. The buffer is also the limit, so a small input that stands for
//! gigabytes stops where the buffer ends.

use crate::sums::adler32;
use crate::{Refused, Why};

/// The most bytes that one packed byte can stand for: two bits say 258.
pub const DENSEST: u64 = 1032;

/// The most bits a code has.
const LONGEST: usize = 15;
/// Codes of up to so many bits take one look into a table.
const QUICK: usize = 10;

// What a symbol means, in one number: `value << 16 | more << 8 | kind`. The
// tables of a code add the number of its bits, which fits below the kind.
const BYTE: u32 = 0 << 4;
/// `value`, and `more` bits to add to it.
const COUNT: u32 = 1 << 4;
const END: u32 = 2 << 4;
const NOTHING: u32 = 3 << 4;
const KIND: u32 = 3 << 4;

/// The shortest length that each symbol from 257 on stands for.
const LENGTHS: [u16; 29] =
    [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];

/// The shortest distance that each symbol stands for.
const DISTANCES: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385,
    24577,
];

const OF_SYMBOLS: [u32; 288] = {
    let mut all = [NOTHING; 288];
    let mut i = 0;
    while i < 256 {
        all[i] = (i as u32) << 16 | BYTE;
        i += 1;
    }
    all[256] = END;
    i = 0;
    while i < 29 {
        let more = if i < 8 || i == 28 { 0 } else { i as u32 / 4 - 1 };
        all[257 + i] = (LENGTHS[i] as u32) << 16 | more << 8 | COUNT;
        i += 1;
    }
    all
};

const OF_DISTANCES: [u32; 32] = {
    let mut all = [NOTHING; 32];
    let mut i = 0;
    while i < 30 {
        let more = if i < 4 { 0 } else { i as u32 / 2 - 1 };
        all[i] = (DISTANCES[i] as u32) << 16 | more << 8 | COUNT;
        i += 1;
    }
    all
};

/// The input as a row of bits, the lowest bit of each byte first.
struct Bits<'a> {
    input: &'a [u8],
    /// The next byte to fetch.
    next: usize,
    /// Fetched bits, the next one lowest. Above the first `count` there may be
    /// some of those that `next` will bring again.
    bits: u64,
    count: u32,
}

impl Bits<'_> {
    /// Fetches until there are at least 56 bits, or all there are.
    #[inline(always)]
    fn refill(&mut self) {
        if let Some(word) = self.input.get(self.next..).and_then(|rest| rest.first_chunk::<8>()) {
            self.bits |= u64::from_le_bytes(*word) << self.count;
            self.next += ((63 - self.count) / 8) as usize;
            self.count |= 56;
        } else {
            while self.count < 56 {
                let Some(&byte) = self.input.get(self.next) else { return };
                self.bits |= u64::from(byte) << self.count;
                self.next += 1;
                self.count += 8;
            }
        }
    }

    /// The byte with the next bit in it.
    fn at(&self) -> usize {
        self.next - self.count.div_ceil(8) as usize
    }

    /// The next `n` bits as a number, for `n` up to 16. Several calls may
    /// follow one `refill`, as long as they take no more than 56 together.
    #[inline(always)]
    fn take(&mut self, n: u32) -> Result<usize, Why> {
        if n > self.count {
            return Err(Why::Truncated);
        }
        let value = self.bits & ((1 << n) - 1);
        self.bits >>= n;
        self.count -= n;
        Ok(value as usize)
    }

    /// Goes on at the next whole byte, and says which that is.
    fn align(&mut self) -> usize {
        self.next -= (self.count / 8) as usize;
        (self.bits, self.count) = (0, 0);
        self.next
    }
}

/// A set of prefix codes, given by nothing but their lengths.
struct Code {
    /// By the next [`QUICK`] bits: the meaning of the symbol whose code they
    /// begin with, and the length of that code. 0 if it is longer, or none.
    quick: [u32; 1 << QUICK],
    /// How many codes there are of each length.
    count: [u16; LONGEST + 1],
    /// What the symbols mean, in the order of their codes.
    meanings: [u32; 288],
}

impl Code {
    const NONE: Self = Self { quick: [0; 1 << QUICK], count: [0; LONGEST + 1], meanings: [0; 288] };

    /// Takes the length of every symbol's code, 0 for a symbol without one, and
    /// what the symbols mean.
    ///
    /// The codes must use up all bit patterns, with one exception that zlib
    /// makes too: `one` code alone may have one bit. No codes at all are a set
    /// as well, as long as none is looked for.
    fn set(&mut self, lengths: &[u8], meanings: &[u32], one: bool) -> Result<(), Why> {
        let mut count = [0u16; LONGEST + 1];
        for &length in lengths {
            count[usize::from(length)] += 1;
        }
        let codes = lengths.len() - usize::from(count[0]);
        count[0] = 0;
        // How many patterns of the present length are not taken.
        let mut free = 1i32;
        for &n in &count[1..] {
            free = 2 * free - i32::from(n);
            if free < 0 {
                return Err(Why::Malformed("more codes than bit patterns"));
            }
        }
        if free > 0 && codes > 0 && !(one && codes == 1 && count[1] == 1) {
            return Err(Why::Malformed("bit patterns without a meaning"));
        }

        // Codes are numbered by length, and by symbol within a length.
        let mut place = [0usize; LONGEST + 2];
        for length in 1..=LONGEST {
            place[length + 1] = place[length] + usize::from(count[length]);
        }
        for (&length, meaning) in lengths.iter().zip(meanings).filter(|(length, _)| **length != 0) {
            self.meanings[place[usize::from(length)]] = *meaning;
            place[usize::from(length)] += 1;
        }
        self.quick.fill(0);
        let (mut code, mut meanings) = (0u32, self.meanings.iter());
        for (length, &n) in count[..=QUICK].iter().enumerate() {
            for meaning in meanings.by_ref().take(usize::from(n)) {
                // The first bit of a code is its highest, and comes lowest.
                let first = (code.reverse_bits() >> (32 - length)) as usize;
                for entry in self.quick[first..].iter_mut().step_by(1 << length) {
                    *entry = meaning | length as u32;
                }
                code += 1;
            }
            code <<= 1;
        }
        self.count = count;
        Ok(())
    }

    /// What the next code means; its bits are taken. Needs 15 bits, unless the
    /// input has fewer left.
    #[inline(always)]
    fn next(&self, bits: &mut Bits) -> Result<u32, Why> {
        let mut entry = self.quick[bits.bits as usize % (1 << QUICK)];
        if entry == 0 {
            entry = self.long(bits)?;
        }
        bits.take(entry % 16)?;
        Ok(entry)
    }

    #[inline(never)]
    fn long(&self, bits: &Bits) -> Result<u32, Why> {
        // The number of the bits read so far, of the first code of so many
        // bits, and of its symbol.
        let (mut code, mut first, mut symbol) = (0usize, 0usize, 0usize);
        for length in 1..=LONGEST {
            code = code << 1 | (bits.bits >> (length - 1)) as usize & 1;
            let codes = usize::from(self.count[length]);
            if code < first + codes {
                return Ok(self.meanings[symbol + code - first] | length as u32);
            }
            symbol += codes;
            first = (first + codes) << 1;
        }
        // Only a set with one code of one bit, or without any, has patterns that mean
        // nothing. The first bit tells.
        Err(if bits.count == 0 { Why::Truncated } else { Why::Malformed("a bit pattern without a meaning") })
    }
}

/// The two sets of codes a block is written in.
struct Codes {
    /// Bytes, the end of the block, and lengths of repetitions.
    symbols: Code,
    distances: Code,
}

impl Codes {
    const NONE: Self = Self { symbols: Code::NONE, distances: Code::NONE };

    /// The ones every reader knows.
    fn fixed() -> Result<Self, Why> {
        let mut lengths = [8; 288];
        lengths[144..256].fill(9);
        lengths[256..280].fill(7);
        let mut codes = Self::NONE;
        codes.symbols.set(&lengths, &OF_SYMBOLS, false)?;
        codes.distances.set(&[5; 32], &OF_DISTANCES, false)?;
        Ok(codes)
    }

    /// The ones a block brings with it.
    fn read(&mut self, bits: &mut Bits) -> Result<(), Why> {
        /// The lengths come as codes themselves, whose lengths come in this
        /// order, the rarest last.
        const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
        /// The number of times, less those in the `more` bits, and the length.
        const OF_LENGTHS: [u32; 19] = {
            let mut all = [0; 19];
            let mut i = 0;
            while i < 19 {
                all[i] = (i as u32) << 16;
                i += 1;
            }
            all
        };
        let symbols = bits.take(5)? + 257;
        let all = symbols + bits.take(5)? + 1;
        let given = bits.take(4)? + 4;
        if symbols > 286 || all - symbols > 30 {
            return Err(Why::Malformed("codes for symbols that do not exist"));
        }
        let mut of_lengths = [0; 19];
        for &symbol in &ORDER[..given] {
            bits.refill();
            of_lengths[symbol] = bits.take(3)? as u8;
        }
        self.symbols.set(&of_lengths, &OF_LENGTHS, false)?;

        let mut lengths = [0; 286 + 30];
        let lengths = &mut lengths[..all];
        let mut n = 0;
        while n < all {
            bits.refill();
            let (length, times) = match self.symbols.next(bits)? >> 16 {
                16 if n == 0 => return Err(Why::Malformed("a repetition of nothing")),
                16 => (lengths[n - 1], 3 + bits.take(2)?),
                17 => (0, 3 + bits.take(3)?),
                18 => (0, 11 + bits.take(7)?),
                length => (length as u8, 1),
            };
            let Some(those) = lengths.get_mut(n..n + times) else {
                return Err(Why::Malformed("more lengths than codes"));
            };
            those.fill(length);
            n += times;
        }
        if lengths[256] == 0 {
            return Err(Why::Malformed("a block that cannot end"));
        }
        self.symbols.set(&lengths[..symbols], &OF_SYMBOLS, true)?;
        self.distances.set(&lengths[symbols..], &OF_DISTANCES, true)
    }
}

/// What came out of a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inflated {
    /// So many bytes of the input belong to the stream.
    pub read: usize,
    /// So many bytes of the output are filled.
    pub written: usize,
}

/// Decompresses the DEFLATE stream at the beginning of `input` into `out`,
/// whose size is the limit. What `out` holds beyond the bytes written, or after
/// a refusal, is of no value.
pub fn inflate(input: &[u8], out: &mut [u8]) -> Result<Inflated, Refused> {
    let mut bits = Bits { input, next: 0, bits: 0, count: 0 };
    match blocks(&mut bits, out) {
        Ok(written) => Ok(Inflated { read: bits.align(), written }),
        Err(why) => Err(Refused { at: if why == Why::Truncated { input.len() } else { bits.at() }, why }),
    }
}

fn blocks(bits: &mut Bits, out: &mut [u8]) -> Result<usize, Why> {
    let mut codes = Codes::NONE;
    // Made once: a block that needs them can be as short as 10 bits, and making
    // them takes as long as decoding a thousand bytes.
    let mut fixed = None;
    let mut written = 0;
    loop {
        bits.refill();
        let last = bits.take(1)? == 1;
        match bits.take(2)? {
            0 => written = stored(bits, out, written)?,
            1 => {
                let fixed = match &fixed {
                    Some(codes) => codes,
                    None => fixed.insert(Codes::fixed()?),
                };
                written = coded(bits, fixed, out, written)?;
            }
            2 => {
                codes.read(bits)?;
                written = coded(bits, &codes, out, written)?;
            }
            _ => return Err(Why::Malformed("a block of no known kind")),
        }
        if last {
            return Ok(written);
        }
    }
}

/// A block of bytes as they are. Returns how much of `out` is filled then.
fn stored(bits: &mut Bits, out: &mut [u8], written: usize) -> Result<usize, Why> {
    let start = bits.align();
    let Some((&[a, b, c, d], rest)) = bits.input[start..].split_first_chunk::<4>() else {
        return Err(Why::Truncated);
    };
    let size = u16::from_le_bytes([a, b]);
    if size != !u16::from_le_bytes([c, d]) {
        return Err(Why::Malformed("a size that contradicts itself"));
    }
    let size = usize::from(size);
    let bytes = rest.get(..size).ok_or(Why::Truncated)?;
    out[written..].get_mut(..size).ok_or(Why::TooLarge)?.copy_from_slice(bytes);
    bits.next = start + 4 + size;
    Ok(written + size)
}

/// A block of bytes and repetitions in codes.
fn coded(bits: &mut Bits, codes: &Codes, out: &mut [u8], mut written: usize) -> Result<usize, Why> {
    loop {
        bits.refill();
        let mut symbol = codes.symbols.next(bits)?;
        // Bytes come in groups. The bits fetched last for three codes.
        for _ in 0..2 {
            if symbol & KIND != BYTE {
                break;
            }
            *out.get_mut(written).ok_or(Why::TooLarge)? = (symbol >> 16) as u8;
            written += 1;
            symbol = codes.symbols.next(bits)?;
        }
        match symbol & KIND {
            BYTE => {
                *out.get_mut(written).ok_or(Why::TooLarge)? = (symbol >> 16) as u8;
                written += 1;
            }
            COUNT => {
                // 5 + 15 + 13 bits more, at most.
                bits.refill();
                let length = (symbol >> 16) as usize + bits.take(symbol >> 8 & 15)?;
                let symbol = codes.distances.next(bits)?;
                if symbol & KIND != COUNT {
                    return Err(Why::Malformed("a distance that does not exist"));
                }
                let distance = (symbol >> 16) as usize + bits.take(symbol >> 8 & 15)?;
                repeat(out, written, distance, length)?;
                written += length;
            }
            END => return Ok(written),
            _ => return Err(Why::Malformed("a length that does not exist")),
        }
    }
}

/// Appends `length` of the bytes that begin `distance` before the end.
#[inline(always)]
fn repeat(out: &mut [u8], written: usize, distance: usize, length: usize) -> Result<(), Why> {
    /// Copied at once, however few are wanted.
    const PIECE: usize = 16;
    let Some(from) = written.checked_sub(distance) else {
        return Err(Why::Malformed("a repetition of what was before the beginning"));
    };
    if distance >= PIECE {
        // Room for whole pieces; what they write too much is written over.
        if let Some(both) = out.get_mut(from..written + length.next_multiple_of(PIECE)) {
            for at in (0..length).step_by(PIECE) {
                let piece: [u8; PIECE] = both[at..at + PIECE].try_into().unwrap_or_default();
                both[at + distance..at + distance + PIECE].copy_from_slice(&piece);
            }
            return Ok(());
        }
    }
    // What is repeated reaches into the repetition: what is there already is
    // twice as much each time.
    let both = out.get_mut(from..written + length).ok_or(Why::TooLarge)?;
    let mut there = distance;
    while there < both.len() {
        let n = there.min(both.len() - there);
        both.copy_within(..n, there);
        there += n;
    }
    Ok(())
}

/// Decompresses the zlib stream (RFC 1950) that `input` consists of into `out`,
/// whose size is the limit. Returns how many bytes that are; what `out` holds
/// beyond them, or after a refusal, is of no value.
pub fn zlib(input: &[u8], out: &mut [u8]) -> Result<usize, Refused> {
    let truncated = Refused { at: input.len(), why: Why::Truncated };
    let Some((&[method, flags], body)) = input.split_first_chunk::<2>() else { return Err(truncated) };
    if u16::from_be_bytes([method, flags]) % 31 != 0 || method % 16 != 8 || method / 16 > 7 {
        return Err(Refused { at: 0, why: Why::Malformed("not a zlib stream") });
    }
    if flags & 0x20 != 0 {
        return Err(Refused { at: 1, why: Why::Unsupported("a dictionary that is not in the stream") });
    }
    let Inflated { read, written } = inflate(body, out).map_err(|refused| Refused { at: refused.at + 2, ..refused })?;
    let Some((sum, after)) = body[read..].split_first_chunk::<4>() else { return Err(truncated) };
    if !after.is_empty() {
        return Err(Refused { at: 2 + read + 4, why: Why::Malformed("more after the end") });
    }
    if u32::from_be_bytes(*sum) != adler32(&out[..written]) {
        return Err(Refused { at: 2 + read, why: Why::Damaged });
    }
    Ok(written)
}
