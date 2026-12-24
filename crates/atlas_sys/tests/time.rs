//! The two clocks are the ones that std goes by.

use atlas_sys::{Instant, unix_time};
use std::fmt::Debug;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn the_clock_on_the_wall_is_stds() {
    let by_std = || SystemTime::now().duration_since(UNIX_EPOCH).expect("later than 1970").as_secs_f64();
    let asked: [_; 3] = std::array::from_fn(|_| [by_std(), unix_time(), by_std()]);
    // (Somebody may set it meanwhile, but not each time.)
    assert!(asked.iter().any(|[before, ours, after]| (before..=after).contains(&ours)), "{asked:?}");
}

/// The time between two moments is nearly the same by every clock. What tells them apart is when they began, and
/// that is only to be seen in what `{:?}` says.
#[test]
fn the_clock_for_measuring_is_stds() {
    fn seconds(moment: impl Debug) -> u64 {
        let said = format!("{moment:?}");
        let mut numbers = said.split(|c: char| !c.is_ascii_digit()).filter_map(|digits| digits.parse().ok());
        numbers.next().unwrap_or_else(|| panic!("{said}: no number"))
    }
    let [before, ours, after] = [seconds(std::time::Instant::now()), seconds(Instant::now()), seconds(std::time::Instant::now())];
    assert!((before..=after).contains(&ours), "std's says {before} s, ours {ours}, and std's {after}");
}
