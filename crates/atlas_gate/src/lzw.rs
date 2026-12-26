//! Decompression of LZW as TIFF files have it (TIFF 6.0, section 13): what surveys of the ground are packed in.
//!
//! A stream is numbers of 9 to 12 bits, the highest bit first. Those below 256 are bytes. Each of the others is a text that
//! was there before: the one of some number and the first byte of the next. So all texts are in what has been written already,
//! and nobody has to keep them but by where they are. Everything happens in the caller's buffer and on the stack.
//!
//! What is let in is what the book tells writers to do. The first number is [`CLEAR`]. A number has one bit more as soon as
//! the last one of so many bits but one is taken. There is another [`CLEAR`] before the list is full, and [`END`] is the last
//! number. Behind it are only the bits that are left of its byte, and these are 0.

use crate::{Refused, Why};

/// Forget all texts, and the end.
const CLEAR: usize = 256;
const END: usize = 257;
/// The first number that is a text, and the one behind the last.
const FIRST: usize = 258;
const FULL: usize = 4095;

/// The most bytes that one packed byte can stand for, rounded up. From one [`CLEAR`] to the next there are 3,838 numbers at most. Each stands
/// for no more than one byte more than the one before, so all of them for 7,367,041 bytes. With the [`CLEAR`] they have 43,258 bits.
pub const DENSEST: u64 = 1363;

/// Unpacks a stream, which has to be all of the input, and says how many bytes it is. `out` is the limit.
pub fn lzw(input: &[u8], out: &mut [u8]) -> Result<usize, Refused> {
    let refuse = |at: usize, why: Why| Err(Refused { at, why });
    if u32::try_from(out.len()).is_err() {
        return refuse(0, Why::TooLarge);
    }
    // Where in `out` a text is, and how long.
    let mut texts = [(0u32, 0u16); FULL - FIRST];
    let mut next = FIRST;
    // How long the text before was. After a CLEAR there is none.
    let mut before: Option<usize> = None;
    let mut begun = false;
    let (mut at, mut held, mut bits, mut written) = (0, 0u32, 0u32, 0);
    loop {
        let width = match next {
            ..511 => 9,
            511..1023 => 10,
            1023..2047 => 11,
            _ => 12,
        };
        while bits < width {
            let Some(byte) = input.get(at) else { return refuse(input.len(), Why::Truncated) };
            held = held << 8 | u32::from(*byte);
            bits += 8;
            at += 1;
        }
        bits -= width;
        let number = (held >> bits) as usize & ((1 << width) - 1);
        if number == CLEAR {
            if begun && before.is_none() {
                return refuse(at, Why::Malformed("a list of texts that is cleared twice"));
            }
            (begun, before, next) = (true, None, FIRST);
            continue;
        }
        if !begun {
            return refuse(at, Why::Malformed("numbers before a list of texts is cleared"));
        }
        if number == END {
            break;
        }
        // The text before and the first byte of this one is a text from now on. It may be this one.
        if let Some(long) = before {
            if next == FULL {
                return refuse(at, Why::Malformed("more texts than there are numbers"));
            }
            texts[next - FIRST] = ((written - long) as u32, long as u16 + 1);
            next += 1;
        }
        let long = if number < CLEAR {
            let Some(place) = out.get_mut(written) else { return refuse(at, Why::TooLarge) };
            *place = number as u8;
            1
        } else {
            if number >= next {
                return refuse(at, Why::Malformed("a number that is no text yet"));
            }
            let (from, long) = texts[number - FIRST];
            let (from, long) = (from as usize, usize::from(long));
            if long > out.len() - written {
                return refuse(at, Why::TooLarge);
            }
            // Its last byte may be the first one that is written here.
            out.copy_within(from..from + long - 1, written);
            out[written + long - 1] = out[from + long - 1];
            long
        };
        written += long;
        before = Some(long);
    }
    if held & ((1 << bits) - 1) != 0 || at != input.len() {
        return refuse(at, Why::Malformed("more after the end"));
    }
    Ok(written)
}
