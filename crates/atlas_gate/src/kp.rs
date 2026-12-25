//! The Kp index, as GFZ answers with it: how much the Earth's magnetic field is disturbed, one number
//! for every three hours ([what is in it](https://kp.gfz.de/app/format/json.txt)).
//!
//! ```text
//! {"meta":{"source":"...","license":"..."},
//!  "datetime":["2026-12-24T00:00:00Z","2026-12-24T03:00:00Z"],"Kp":[2.333,-1],"status":["pre","pre"]}
//! ```
//!
//! This is JSON, but not all of JSON is this: what is not in the example is refused.

use crate::{Refused, Why};

/// Seconds that one number stands for.
const INTERVAL: i64 = 3 * 3600;
/// Seconds after its beginning for which a number is worth showing.
const KEEPS: i64 = 3 * INTERVAL;
/// The most numbers in an answer: those of two days.
const MOST: usize = 16;

/// The numbers of an answer, for intervals that follow each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KpIndex {
    /// When the first interval begins: seconds since the beginning of 1970, in UTC.
    begins: i64,
    /// In thirds, or `None` where there is no number yet.
    thirds: [Option<u8>; MOST],
}

/// One of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kp {
    /// When its interval begins: seconds since the beginning of 1970, in UTC.
    pub begins: i64,
    /// From 0 to 27, for 0 to 9.
    pub thirds: u8,
}

impl Kp {
    pub fn value(self) -> f32 {
        f32::from(self.thirds) / 3.0
    }
}

impl KpIndex {
    /// When the first interval begins, of which there may be no number.
    pub fn begins(&self) -> i64 {
        self.begins
    }

    /// When there can be a newer number at the earliest, or one that says more: once an interval is over. If the number of the
    /// one that is running is there already, as it was in the first real answer, that is this one: what is said of three
    /// hours before they are over is not all that there is to say of them. Or else it is the one that follows the last
    /// one with a number. `None` if there is none.
    pub fn next(&self, moment: i64) -> Option<i64> {
        let end = self.last()?.begins + INTERVAL;
        // (Also if there are numbers for what has not even begun.)
        let running = moment.div_euclid(INTERVAL) * INTERVAL + INTERVAL;
        Some(if end > moment { running } else { end + INTERVAL })
    }

    /// The newest number at a moment, if it is not too old for that: it began less than nine hours
    /// before. What begins later than the moment does not count, whatever the answer says of it.
    pub fn at(&self, moment: i64) -> Option<Kp> {
        let all = self.thirds.iter().zip(0..).filter_map(|(thirds, n)| Some(Kp { begins: self.begins + n * INTERVAL, thirds: (*thirds)? }));
        all.filter(|kp| (0..KEEPS).contains(&moment.saturating_sub(kp.begins))).last()
    }

    /// The newest number of all, however old it is.
    pub fn last(&self) -> Option<Kp> {
        let n = self.thirds.iter().rposition(Option::is_some)?;
        Some(Kp { begins: self.begins + n as i64 * INTERVAL, thirds: self.thirds[n]? })
    }
}

/// Reads an answer. It allocates nothing.
pub fn kp_index(answer: &[u8]) -> Result<KpIndex, Refused> {
    let mut r = Json { input: answer, at: 0, refused: Refused { at: 0, why: Why::Missing } };
    r.index().ok_or(r.refused)
}

/// The day on which a month begins, counted from the first one of 1970. The 13th is the next January.
#[inline(never)]
fn first_day(year: u32, month: u32) -> i64 {
    // In a year that begins in March the day that is not always there is the last one, and 153 days are
    // five months. (400 years more, which are 146,097 days, or the year 0 would have one before it.)
    let (year, month) = if month > 2 { (year + 400, month - 3) } else { (year + 399, month + 9) };
    i64::from(365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5) - 719_468 - 146_097
}

/// `2026-12-24T03:00:00Z`, if an interval begins there: seconds since the beginning of 1970.
fn time(text: &[u8]) -> Option<i64> {
    let form = b"dddd-dd-ddTdd:00:00Z";
    if text.len() != form.len() {
        return None;
    }
    // Year, month, day and hour, each up to a sign that is no digit.
    let (mut numbers, mut n) = ([0; 6], 0);
    for (byte, form) in text.iter().zip(form) {
        match (form, byte) {
            (b'd', b'0'..=b'9') => numbers[n] = 10 * numbers[n] + u32::from(byte - b'0'),
            (b'0', b'0') => {}
            (b'-' | b'T' | b':' | b'Z', _) if byte == form => n = (n + 1).min(5),
            _ => return None,
        }
    }
    let [year, month, day, hour, ..] = numbers;
    if !(1..=12).contains(&month) || hour > 21 || hour % 3 != 0 {
        return None;
    }
    let day = first_day(year, month) + i64::from(day) - 1;
    (first_day(year, month)..first_day(year, month + 1)).contains(&day).then_some(day * 86_400 + i64::from(hour) * 3600)
}

/// Takes one thing after the other from a text in JSON. Only what is asked for may come next. `None` is
/// that something else did, and `refused` says what.
struct Json<'a> {
    input: &'a [u8],
    at: usize,
    refused: Refused,
}

impl<'a> Json<'a> {
    fn index(&mut self) -> Option<KpIndex> {
        let mut found = KpIndex { begins: 0, thirds: [None; MOST] };
        // How many there are in each list: times, numbers, states. (What is said about the whole is none.)
        let mut counts = [None; 4];
        self.expect(b'{')?;
        loop {
            let at = self.next();
            let which = match self.text()? {
                b"datetime" => 0,
                b"Kp" => 1,
                b"status" => 2,
                // The description says `metadata`, and the first real answer said `meta`.
                b"metadata" | b"meta" => 3,
                _ => return self.no(at, Why::Unsupported("a key that is not known")),
            };
            if counts[which].is_some() {
                return self.no(at, Why::Malformed("a key that is there twice"));
            }
            self.expect(b':')?;
            let mut n = 0;
            if which == 3 {
                self.texts()?;
            } else {
                while self.another(n)? {
                    match which {
                        0 => self.time(&mut found, n)?,
                        1 => found.thirds[n] = self.thirds()?,
                        _ => self.state()?,
                    }
                    n += 1;
                }
            }
            counts[which] = Some(n);
            if !self.take(b',') {
                break;
            }
        }
        self.expect(b'}')?;
        let end = self.next();
        if end != self.input.len() {
            return self.no(end, Why::Malformed("more after the end"));
        }
        let [times, numbers, states, _] = counts;
        if times.is_none() || numbers.is_none() {
            return self.no(end, Why::Missing);
        }
        if times != numbers || states.is_some() && states != times {
            return self.no(end, Why::Malformed("lists of different lengths"));
        }
        Some(found)
    }

    /// Reads when interval `n` begins, which follows from the first one.
    fn time(&mut self, found: &mut KpIndex, n: usize) -> Option<()> {
        let at = self.next();
        let Some(time) = time(self.text()?) else { return self.no(at, Why::Malformed("a time that is none")) };
        if n == 0 {
            found.begins = time;
        }
        if time != found.begins + n as i64 * INTERVAL {
            return self.no(at, Why::Malformed("a time that does not follow the one before it"));
        }
        Some(())
    }

    /// A number is final, or it is not yet. That makes no difference here.
    fn state(&mut self) -> Option<()> {
        let at = self.next();
        if matches!(self.text()?, b"def" | b"pre") { Some(()) } else { self.no(at, Why::Unsupported("a state that is not known")) }
    }

    /// Something is not as it should be, and this is what. (Written down here and not handed on by all
    /// who are above: that was 2 KB of code more.)
    #[cold]
    #[inline(never)]
    fn no<T>(&mut self, at: usize, why: Why) -> Option<T> {
        self.refused = Refused { at, why };
        None
    }

    fn byte(&self) -> Option<u8> {
        self.input.get(self.at).copied()
    }

    /// Where the next thing is.
    #[inline(never)]
    fn next(&mut self) -> usize {
        while matches!(self.byte(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.at += 1;
        }
        self.at
    }

    /// Something else is there than should be, or nothing.
    fn wrong<T>(&mut self, what: &'static str) -> Option<T> {
        self.no(self.at, if self.at < self.input.len() { Why::Malformed(what) } else { Why::Truncated })
    }

    /// Takes this byte, if it is there without anything before it.
    fn take_here(&mut self, byte: u8) -> bool {
        let there = self.byte() == Some(byte);
        self.at += usize::from(there);
        there
    }

    fn take(&mut self, byte: u8) -> bool {
        self.next();
        self.take_here(byte)
    }

    #[inline(never)]
    fn expect(&mut self, byte: u8) -> Option<()> {
        if self.take(byte) { Some(()) } else { self.wrong("something else than what comes next") }
    }

    /// A text of ordinary signs.
    #[inline(never)]
    fn text(&mut self) -> Option<&'a [u8]> {
        self.expect(b'"')?;
        let begin = self.at;
        while matches!(self.byte(), Some(b' '..=b'~')) && !matches!(self.byte(), Some(b'"' | b'\\')) {
            self.at += 1;
        }
        let text = &self.input[begin..self.at];
        if self.take_here(b'"') { Some(text) } else { self.wrong("a text with other signs") }
    }

    /// Whether there is another thing in a list, of which `n` came before. It is read by whoever asks.
    fn another(&mut self, n: usize) -> Option<bool> {
        if n == 0 {
            self.expect(b'[')?;
            return Some(!self.take(b']'));
        }
        if !self.take(b',') {
            return self.expect(b']').map(|()| false);
        }
        if n == MOST { self.no(self.at, Why::TooLarge) } else { Some(true) }
    }

    /// Texts with names, which nobody needs.
    fn texts(&mut self) -> Option<()> {
        self.expect(b'{')?;
        loop {
            self.text()?;
            self.expect(b':')?;
            self.text()?;
            if !self.take(b',') {
                return self.expect(b'}');
            }
        }
    }

    fn digit(&mut self) -> Option<u32> {
        let digit = self.byte().filter(u8::is_ascii_digit)?;
        self.at += 1;
        Some(u32::from(digit - b'0'))
    }

    /// A number of the index, in thirds. It is written with up to three decimals: `2`, `2.0`, `2.333`,
    /// `2.667`. For one that is not there yet stands `-1`, or `null`.
    #[allow(clippy::option_option)]
    fn thirds(&mut self) -> Option<Option<u8>> {
        let at = self.next();
        if self.byte() == Some(b'n') {
            let all = b"null".iter().all(|byte| self.take_here(*byte));
            return if all { Some(None) } else { self.wrong("a number that is none") };
        }
        let negative = self.take_here(b'-');
        let Some(mut thousandths) = self.digit() else { return self.wrong("a number that is none") };
        let mut behind = self.take_here(b'.');
        if behind && !matches!(self.byte(), Some(b'0'..=b'9')) {
            return self.wrong("a number that is none");
        }
        for _ in 0..3 {
            let digit = if behind { self.digit() } else { None };
            behind = digit.is_some();
            thousandths = 10 * thousandths + digit.unwrap_or(0);
        }
        if self.byte().is_none() {
            return self.wrong("more digits may have followed");
        }
        let thirds = (3 * thousandths + 500) / 1000;
        match (negative, thousandths) {
            (true, 1000) => Some(None),
            (false, 0..=9000) if (3 * thousandths).abs_diff(1000 * thirds) < 3 => Some(Some(thirds as u8)),
            _ => self.no(at, Why::Malformed("a number that the index does not have")),
        }
    }
}
