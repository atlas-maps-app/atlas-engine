//! Closed-loop quality control: keeps the frame time on target by moving a
//! quality tier down quickly when frames run long and up cautiously when there
//! is headroom. Deterministic: same timings in, same tiers out.

/// Controller state. `tier` 0 is the cheapest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adaptive {
    tier: u8,
    max_tier: u8,
    /// Exponential moving average of the frame time, nanoseconds.
    ema_ns: f64,
    over: u32,
    under: u32,
    /// Frames since the last step up (saturating).
    since_up: u32,
    /// Each failed step up doubles the headroom time required for the next.
    up_backoff: u8,
}

/// Frames above target before stepping down.
pub const OVER_FRAMES: u32 = 3;
/// Frames with headroom before stepping up (doubles per failed attempt).
pub const UNDER_FRAMES: u32 = 30;
/// "Too slow" means the average exceeds the target by this factor.
pub const OVER_RATIO: f64 = 1.10;
/// "Headroom" means the average is below this fraction of the target. The gap
/// between the two ratios is the dead band that prevents oscillation.
pub const UNDER_RATIO: f64 = 0.60;
/// A step down this soon after a step up means the step up was a mistake.
pub const PROBATION_FRAMES: u32 = 16;
/// Cap on the backoff exponent: at most `UNDER_FRAMES << 6` frames between tries.
pub const MAX_BACKOFF: u8 = 6;
const EMA_ALPHA: f64 = 0.25;

impl Adaptive {
    pub const fn new(initial_tier: u8, max_tier: u8) -> Self {
        let tier = if initial_tier > max_tier { max_tier } else { initial_tier };
        Self { tier, max_tier, ema_ns: 0.0, over: 0, under: 0, since_up: u32::MAX, up_backoff: 0 }
    }

    #[inline]
    pub fn tier(&self) -> u8 {
        self.tier
    }

    /// Feeds one measured frame time; returns the tier for the next frame.
    pub fn update(&mut self, frame_ns: u64, target_ns: u64) -> u8 {
        let x = frame_ns as f64;
        self.ema_ns = if self.ema_ns == 0.0 { x } else { self.ema_ns + EMA_ALPHA * (x - self.ema_ns) };
        self.since_up = self.since_up.saturating_add(1);
        if self.since_up == PROBATION_FRAMES {
            // The last step up survived its probation: it was affordable.
            self.up_backoff = 0;
        }
        let target = target_ns as f64;
        if self.ema_ns > target * OVER_RATIO {
            self.under = 0;
            self.over += 1;
            if self.over >= OVER_FRAMES && self.tier > 0 {
                self.tier -= 1;
                if self.since_up < PROBATION_FRAMES && self.up_backoff < MAX_BACKOFF {
                    self.up_backoff += 1;
                }
                // Probation is over (failed or irrelevant): it must not be
                // counted as survived a few frames from now.
                self.since_up = u32::MAX;
                self.settle();
            }
        } else if self.ema_ns < target * UNDER_RATIO {
            self.over = 0;
            self.under += 1;
            if self.under >= UNDER_FRAMES << self.up_backoff && self.tier < self.max_tier {
                self.tier += 1;
                self.since_up = 0;
                self.settle();
            }
        } else {
            self.over = 0;
            self.under = 0;
        }
        self.tier
    }

    /// After a tier change the old average describes the old tier: forget it.
    fn settle(&mut self) {
        self.ema_ns = 0.0;
        self.over = 0;
        self.under = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: u64 = 16_666_667;

    #[test]
    fn steps_down_quickly_under_load_and_stops_at_zero() {
        let mut a = Adaptive::new(3, 3);
        let mut history = Vec::new();
        for _ in 0..12 {
            history.push(a.update(TARGET * 2, TARGET));
        }
        assert_eq!(history, [3, 3, 2, 2, 2, 1, 1, 1, 0, 0, 0, 0]);
    }

    #[test]
    fn steps_up_only_after_sustained_headroom() {
        let mut a = Adaptive::new(0, 2);
        for i in 0..UNDER_FRAMES - 1 {
            assert_eq!(a.update(TARGET / 4, TARGET), 0, "frame {i}");
        }
        assert_eq!(a.update(TARGET / 4, TARGET), 1);
        // One very slow frame in the middle of the next run restarts the count.
        for _ in 0..UNDER_FRAMES - 1 {
            assert_eq!(a.update(TARGET / 4, TARGET), 1);
        }
        assert_eq!(a.update(TARGET * 4, TARGET), 1); // average jumps above target
        for i in 0..UNDER_FRAMES {
            assert_eq!(a.update(TARGET / 4, TARGET), 1, "frame {i} after the hitch");
        }
    }

    #[test]
    fn dead_band_holds_steady() {
        let mut a = Adaptive::new(1, 3);
        for _ in 0..10_000 {
            assert_eq!(a.update(TARGET * 9 / 10, TARGET), 1);
        }
    }

    #[test]
    fn settles_when_one_tier_fits() {
        // Tier t costs (t+1) * 0.45 * target: tier 1 = 0.9 (in the dead band).
        let cost = |tier: u8| (TARGET as f64 * 0.45 * (tier as f64 + 1.0)) as u64;
        let mut a = Adaptive::new(3, 3);
        let (mut changes, mut last) = (0, a.tier());
        for _ in 0..5_000 {
            let t = a.update(cost(a.tier()), TARGET);
            if t != last {
                changes += 1;
                last = t;
            }
        }
        assert_eq!(a.tier(), 1);
        assert_eq!(changes, 2, "3 -> 2 -> 1 and then stable");
    }

    #[test]
    fn backs_off_when_no_tier_fits_the_dead_band() {
        // Worst case: tier 0 has headroom (0.5) but tier 1 is too slow (1.3).
        // A naive controller would bounce every 33 frames (~600 changes in
        // 10 000 frames). With backoff the retries become exponentially rare.
        let cost = |tier: u8| if tier == 0 { TARGET / 2 } else { TARGET * 13 / 10 };
        let mut a = Adaptive::new(0, 3);
        let (mut changes, mut last, mut frames_above) = (0, a.tier(), 0);
        for _ in 0..10_000 {
            let t = a.update(cost(a.tier()), TARGET);
            if t != last {
                changes += 1;
                last = t;
            }
            frames_above += (t > 0) as u32;
        }
        assert!(changes <= 20, "{changes} tier changes");
        assert!(frames_above <= 40, "{frames_above} frames spent above the sustainable tier");
    }

    #[test]
    fn backoff_resets_after_a_successful_step_up() {
        let mut a = Adaptive::new(0, 3);
        // Fail once: up after 30 frames of headroom, down 3 frames later.
        for _ in 0..UNDER_FRAMES {
            a.update(TARGET / 4, TARGET);
        }
        assert_eq!(a.tier(), 1);
        for _ in 0..OVER_FRAMES {
            a.update(TARGET * 2, TARGET);
        }
        assert_eq!(a.tier(), 0);
        // The next try needs twice as long...
        for _ in 0..UNDER_FRAMES * 2 - 1 {
            assert_eq!(a.update(TARGET / 4, TARGET), 0);
        }
        assert_eq!(a.update(TARGET / 4, TARGET), 1);
        // ...and once that one sticks, the penalty is gone: 30 frames again.
        for _ in 0..UNDER_FRAMES - 1 {
            assert_eq!(a.update(TARGET / 4, TARGET), 1);
        }
        assert_eq!(a.update(TARGET / 4, TARGET), 2);
    }

    #[test]
    fn initial_tier_is_clamped() {
        assert_eq!(Adaptive::new(9, 3).tier(), 3);
    }
}
