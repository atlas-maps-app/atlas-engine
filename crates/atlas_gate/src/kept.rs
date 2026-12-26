//! What the program keeps on the disk of somebody whom it asks: when it asked, and what came back
//! (`docs/parts/ask.md`). [`Kept::bytes`] writes it.
//!
//! ```text
//! "KEPT\0\0\0", 1 (the version)              8 bytes
//! who is asked                             8 bytes: the name, and zeros behind it
//! when that was                            i64: seconds since the beginning of 1970, in UTC
//! when it may be asked again               i64
//! when the answer below was asked for      i64, 0 if there is none
//! up to when what was asked is used up     i64
//! since when the clock contradicts this    i64, 0 if it does not
//! how often in a row nobody answered       u32
//! how often in a row an answer was no use  u32
//! the answer, as it came                   as many bytes as there are
//! CRC-32 of all of this                    u32
//! ```

use crate::reader::Reader;
use crate::sums::crc32;
use crate::{Refused, Why};
use alloc::vec::Vec;

/// What is known of the times when somebody was asked. All are seconds since the beginning of 1970, in UTC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kept<'a> {
    /// The last time.
    pub asked: i64,
    /// Not before this time will it be asked again.
    pub again: i64,
    /// When the answer below was asked for, 0 if there is none.
    pub answered: i64,
    /// Every question takes a part of a day. All that were asked are used up at this time.
    pub used: i64,
    /// Since when the clock has been at a time that is long before `asked`, 0 if it has not. If it is the time of `asked` nobody was asked
    /// then: somebody was once, and that is when it was found that nobody can say when.
    pub doubted: i64,
    /// How often in a row there was no answer, or one that was cut.
    pub failures: u32,
    /// How often in a row there was one that is of no use, and will not be another one soon.
    pub refusals: u32,
    /// The answer. It is what somebody else has sent, and has to go through the reader for it.
    pub answer: &'a [u8],
}

/// How many bytes there are besides the answer.
pub const KEPT: usize = 68;

const MARK: [u8; 8] = *b"KEPT\0\0\0\x01";
const DAY: i64 = 86_400;
/// The longest that a file can keep the program from asking: nobody waits for more than 30 days, chance adds
/// up to a fifth, and it counts from the end of an answer.
const LONGEST: i64 = 37 * DAY;
/// The last time of all, 34,000 years from now. So one can add to every time in here.
const LAST: i64 = 1 << 40;

/// A name in eight bytes.
fn padded(name: &str) -> [u8; 8] {
    let mut out = [0; 8];
    for (to, from) in out.iter_mut().zip(name.bytes()) {
        *to = from;
    }
    out
}

impl Kept<'_> {
    /// When somebody was asked last. `None` if nobody ever was, or if nobody can say when.
    pub fn last(&self) -> Option<i64> {
        (self.asked != 0 && self.doubted == 0).then_some(self.asked)
    }

    pub fn bytes(&self, of: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity(KEPT + self.answer.len());
        out.extend(MARK);
        out.extend(padded(of));
        for time in [self.asked, self.again, self.answered, self.used, self.doubted] {
            out.extend(time.to_le_bytes());
        }
        out.extend(self.failures.to_le_bytes());
        out.extend(self.refusals.to_le_bytes());
        out.extend(self.answer);
        out.extend(crc32(&out).to_le_bytes());
        out
    }
}

/// Reads what is kept of the one with this name.
pub fn kept<'a>(file: &'a [u8], of: &str) -> Result<Kept<'a>, Refused> {
    let refuse = |at: usize, why: Why| Err(Refused { at, why });
    let Some((all, sum)) = file.split_last_chunk() else { return refuse(file.len(), Why::Truncated) };
    let mut r = Reader { input: all, at: 0, short: Why::Truncated };
    if r.bytes(7)? != &MARK[..7] {
        return refuse(0, Why::Malformed("something else than what the program keeps"));
    }
    if r.bytes(1)? != &MARK[7..] {
        return refuse(7, Why::Unsupported("another version than 1"));
    }
    let name = r.bytes(8)?;
    let (asked, again, answered, used, doubted) = (r.i64()?, r.i64()?, r.i64()?, r.i64()?, r.i64()?);
    let (failures, refusals) = (r.u32()?, r.u32()?);
    // (Half a file is one, too, of which the rest was never written.)
    if crc32(all) != u32::from_le_bytes(*sum) {
        return refuse(all.len(), Why::Damaged);
    }
    if name != padded(of) {
        return refuse(8, Why::Malformed("kept of somebody else"));
    }
    if !(0..=LAST).contains(&asked) || !(0..=LONGEST).contains(&again.saturating_sub(asked)) {
        return refuse(24, Why::Malformed("a time to wait that nobody waits"));
    }
    let answer = &all[r.at..];
    if !(0..=asked).contains(&answered) || (answered == 0) != answer.is_empty() {
        return refuse(32, Why::Malformed("an answer that came at another time than it can have"));
    }
    if !(0..=DAY).contains(&used.saturating_sub(asked)) {
        return refuse(40, Why::Malformed("more questions than a day has"));
    }
    if !(0..=asked).contains(&doubted) {
        return refuse(48, Why::Malformed("a doubt from another time than it can be"));
    }
    Ok(Kept { asked, again, answered, used, doubted, failures, refusals, answer })
}
