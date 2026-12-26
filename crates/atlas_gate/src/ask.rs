//! What the program may ask of others: every request there can ever be, as a list.
//!
//! An [`Ask`] is a place in that list, and its text follows from the place alone. So it cannot say anything
//! else: no function here takes a text, a position on the Earth or a setting. One takes the time, and uses the
//! day of it. A test writes the whole list out, and compares it with one that somebody has read.
//!
//! This file needs nothing of any other, so whoever has read it knows all that can be asked. Nothing is sent
//! here: `atlas_live` does that, once somebody has turned it on. See `docs/parts/ask.md`.

use alloc::format;
use alloc::string::String;
use core::fmt;

/// One request: its place in the list. Whatever number is in it, it is one of the list's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ask(u16);

/// Somebody who is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// How active the Earth's magnetic field is, for the aurora.
    Kp,
}

/// What does not change from one request to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct About {
    /// What it is called on the command line and in what is printed.
    pub name: &'static str,
    /// The server. It is asked by HTTPS, at port 443, and in no other way.
    pub host: &'static str,
    /// What is asked for.
    pub what: &'static str,
    /// Seconds from one thing that there is to know to the next. It is asked for when it can be there.
    pub every: u32,
    /// Seconds after which it is asked again, at least, if it was not there yet.
    pub period: u32,
    /// Seconds after which it is asked again, at least, if nothing came.
    pub pause: u32,
    /// How often it is asked in 24 hours, at most, whatever happens.
    pub a_day: u32,
    /// The most bytes that are let in as an answer.
    pub most: usize,
    /// Who made it, and under which licence it may be shown. To be said where it is shown.
    pub credit: &'static str,
}

/// Where the licence of [`Source::Kp`]'s answers stands, for whoever sees a number of theirs on a phone. It is shown to people, and nobody is
/// asked there. (It is here because no other file may have the name of a server in it.)
pub const LICENCE: &str = "creativecommons.org/licenses/by/4.0";

impl Source {
    pub const ALL: [Self; 1] = [Self::Kp];

    pub const fn about(self) -> About {
        match self {
            Self::Kp => About {
                name: "kp",
                host: "kp.gfz.de",
                what: "the Kp index of a day and of the one before it",
                every: 10_800,
                period: 3600,
                pause: 900,
                a_day: 24,
                most: 4096,
                credit: "GFZ Helmholtz Centre for Geosciences, CC BY 4.0",
            },
        }
    }
}

/// 24 December 2026, counted from the first day of 1970. No copy of this program is older, so a clock that
/// shows an earlier day is wrong.
const FIRST: u16 = 20_811;
/// 31 December 2100. A list of all requests has to end somewhere.
const LAST: u16 = 47_846;
/// How long the list is.
const COUNT: u16 = LAST - FIRST + 1;

impl Ask {
    /// For the Kp index, by a clock that counts seconds since the beginning of 1970, in UTC. `None` if
    /// it cannot be right.
    pub fn kp(clock: i64) -> Option<Self> {
        let place = u16::try_from(clock.div_euclid(86_400)).ok()?.checked_sub(FIRST)?;
        (place < COUNT).then_some(Self(place))
    }

    /// The list.
    pub fn every() -> impl DoubleEndedIterator<Item = Self> + ExactSizeIterator {
        (0..COUNT).map(Self)
    }

    pub fn source(self) -> Source {
        Source::Kp
    }

    /// The day for which it asks. (A place behind the end of the list would be the last one.)
    fn day(self) -> Date {
        Date(FIRST + self.0.min(COUNT - 1))
    }

    /// The same, to be shown to people: as in `2026-12-24`.
    pub fn date(self) -> impl fmt::Display {
        self.day()
    }

    /// Two days, since just after midnight there is nothing yet of the new one.
    fn day_before(self) -> Date {
        Date(self.day().0 - 1)
    }

    /// When that begins for which it asks: seconds since the beginning of 1970, in UTC.
    pub fn begins(self) -> i64 {
        i64::from(self.day_before().0) * 86_400
    }

    /// Every byte of the question, the same for everybody who has this program, whatever it runs on.
    pub fn text(self) -> String {
        let (host, from, to) = (self.source().about().host, self.day_before(), self.day());
        format!(
            "GET /app/json/?start={from}T00:00:00Z&end={to}T23:59:59Z&index=Kp HTTP/1.1\r\n\
             Host: {host}\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n"
        )
    }
}

/// A day in UTC, counted from the first one of 1970, that is written as in `2026-12-24`.
struct Date(u16);

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Since 1 March 2000. In a year that begins in March the day that is not always there is the last
        // one. So every 1461 days are four years, and 153 days are five months. (2100 has no such day:
        // from its March on it is counted as if there had been one.)
        let days = u32::from(self.0) - 11_017 + u32::from(self.0 >= 47_541);
        let (year, day) = ((4 * days + 3) / 1461, (4 * days + 3) % 1461 / 4);
        let month = (5 * day + 2) / 153;
        let day = day - (153 * month + 2) / 5 + 1;
        let (year, month) = if month < 10 { (2000 + year, month + 3) } else { (2001 + year, month - 9) };
        write!(f, "{year:04}-{month:02}-{day:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::BTreeSet;

    /// An `Ask` has room for 65,536 different ones, and each of them says what the list has. There is no
    /// other: whatever else somebody lets it say, it is in here, or it needs more room.
    #[test]
    fn whatever_is_in_an_ask_it_says_what_the_list_has() {
        assert_eq!(size_of::<Ask>(), 2);
        let list: BTreeSet<String> = Ask::every().map(Ask::text).collect();
        assert_eq!(list.len(), usize::from(COUNT));
        for place in 0..=u16::MAX {
            assert!(list.contains(&Ask(place).text()), "{place}: {}", Ask(place).text());
        }
    }
}
