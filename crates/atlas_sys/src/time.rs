//! The two clocks.

use crate::c;
use core::time::Duration;

fn read(clock: c::Clock) -> c::Moment {
    let mut now = c::Moment { seconds: 0, nanoseconds: 0 };
    // SAFETY: writes to the local. Both clocks are there on every system.
    unsafe { c::clock_gettime(clock, &mut now) };
    now
}

/// How long the steady clock has been going. It says nothing else: on each system it began somewhere.
pub(crate) fn since_start() -> Duration {
    let now = read(c::CLOCK_STEADY);
    Duration::new(now.seconds as u64, now.nanoseconds as u32)
}

/// A moment, for measuring how long something takes. As std's: it goes on when somebody sets the
/// clock, and stands still while the machine sleeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Instant(Duration);

impl Instant {
    pub fn now() -> Self {
        Self(since_start())
    }

    /// Nanoseconds since that clock began, wherever that was. They say something next to each other only.
    pub fn nanoseconds(&self) -> u64 {
        self.0.as_nanos() as u64
    }

    /// How long ago it was.
    pub fn elapsed(&self) -> Duration {
        Self::now().saturating_duration_since(*self)
    }

    /// How much later it was than another one, or 0 if it was not.
    pub fn saturating_duration_since(&self, earlier: Self) -> Duration {
        self.0.saturating_sub(earlier.0)
    }

    /// The moment that is so much later.
    pub fn checked_add(&self, by: Duration) -> Option<Self> {
        self.0.checked_add(by).map(Self)
    }

    /// The moment that was so much earlier.
    pub fn checked_sub(&self, by: Duration) -> Option<Self> {
        self.0.checked_sub(by).map(Self)
    }
}

/// Seconds since the beginning of 1970, by the clock that people set.
pub fn unix_time() -> f64 {
    let now = read(c::CLOCK_REALTIME);
    now.seconds as f64 + now.nanoseconds as f64 / 1.0e9
}
