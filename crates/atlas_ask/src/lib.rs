//! What the program may ask of others: every request there can ever be, as a type.
//!
//! An [`Ask`] cannot say anything else. There is no function here that takes a text, a place or a
//! number, but for the time, and of that only the day is used. So [`Ask::every`] can name all of
//! them, and a test writes them all out.
//!
//! Nothing is sent here, nor anywhere else in the program so far. See `docs/parts/ask.md`.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use core::fmt;

/// One request. Whoever has one got it from the functions below: what is in it is private.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ask(Kind);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// The Kp index of a day and of the one before it.
    Kp(Day),
}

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
    /// Seconds from one request to the next, at least.
    pub period: u32,
    /// Seconds after which it may be asked again if nothing came, at least.
    pub pause: u32,
    /// The most bytes that are let in as an answer.
    pub most: usize,
    /// Who made it, and under which licence it may be shown. To be said where it is shown.
    pub credit: &'static str,
}

impl Source {
    pub const ALL: [Self; 1] = [Self::Kp];

    pub const fn about(self) -> About {
        match self {
            Self::Kp => About {
                name: "kp",
                host: "kp.gfz.de",
                what: "the Kp index of a day and of the one before it",
                period: 3600,
                pause: 900,
                most: 4096,
                credit: "GFZ Helmholtz Centre for Geosciences, CC BY 4.0",
            },
        }
    }
}

/// A day in UTC, counted from the first one of 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Day(u16);

/// 24 December 2026. No copy of this program is older, so a clock that shows an earlier day is wrong.
const FIRST: u16 = 20_811;
/// 31 December 2100. A list of all requests has to end somewhere.
const LAST: u16 = 47_846;

impl Day {
    /// The day of a clock that counts seconds since the beginning of 1970, in UTC.
    fn of(clock: i64) -> Option<Self> {
        let day = u16::try_from(clock.div_euclid(86_400)).ok()?;
        (FIRST..=LAST).contains(&day).then_some(Self(day))
    }

    fn before(self) -> Self {
        Self(self.0 - 1)
    }
}

/// As in `2026-12-24`.
impl fmt::Display for Day {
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

impl Ask {
    /// For the Kp index, by a clock that counts seconds since the beginning of 1970, in UTC. `None` if
    /// it cannot be right.
    ///
    /// Two days, since just after midnight there is nothing yet of the new one.
    pub fn kp(clock: i64) -> Option<Self> {
        Day::of(clock).map(Kind::Kp).map(Self)
    }

    /// Every request that there can be, in order.
    pub fn every() -> impl DoubleEndedIterator<Item = Self> + ExactSizeIterator {
        // (A range that says how long it is.)
        (0..LAST - FIRST + 1).map(|n| Self(Kind::Kp(Day(FIRST + n))))
    }

    pub fn source(self) -> Source {
        match self.0 {
            Kind::Kp(_) => Source::Kp,
        }
    }

    /// Every byte that is sent, but for what makes it secret on its way.
    pub fn text(self) -> String {
        let host = self.source().about().host;
        let path = match self.0 {
            Kind::Kp(day) => format!("/app/json/?start={}T00:00:00Z&end={day}T23:59:59Z&index=Kp", day.before()),
        };
        // The same for everybody who has this program, whatever it runs on.
        format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: {USER_AGENT}\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n")
    }
}

/// How the program calls itself. Neither its version is in it nor what it runs on.
const USER_AGENT: &str = "atlas-maps-app";
