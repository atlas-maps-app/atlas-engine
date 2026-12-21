//! Closed-loop quality control: picks a quality tier (0 = cheapest) from
//! measured frame times. Deterministic: same timings in, same tiers out.
//!
//! DRAFT: documentation follows once the numbers are measured.

/// Controller state. `tier` 0 is the cheapest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adaptive {
    tier: u8,
    max_tier: u8,
    /// Moving average of the current tier's frame times in ns, each sample
    /// clamped to `SAMPLE_CLAMP` × target. Always finite.
    avg_ns: f64,
    /// `avg_ns` holds no sample of the current tier yet. A flag, not a 0 ns
    /// sentinel: 0 ns is a valid sample and must not discard the history.
    fresh: bool,
    /// Slow frames since the last calm one (saturating).
    over: u32,
    /// Headroom frames, less what other frames took back (saturating).
    under: u32,
    /// Frames since the current tier was entered from below (saturating;
    /// `u32::MAX` for the initial tier, which was never entered).
    since_up: u32,
    /// The same for the tier below the current one. After two steps down in a
    /// row it is a lower bound, which can only judge more steps up as failed.
    since_up_below: u32,
    /// `backoff[t]`: back-off exponent of the step up from `t` to `t + 1`.
    backoff: [u8; 255],
}

/// Slow frames that step one tier down. A burst of `OVER_FRAMES - 1` is free.
pub const OVER_FRAMES: u32 = 3;
/// Headroom frames before a step up; doubles per back-off level.
pub const UNDER_FRAMES: u32 = 30;
/// "Too slow" means longer than the target by this factor.
pub const OVER_RATIO: f64 = 1.10;
/// "Headroom" means the average is below this fraction of the target. The gap
/// between the two ratios is the dead band, where the tier holds.
pub const UNDER_RATIO: f64 = 0.60;
/// A tier left less than this many frames after it was entered from below was
/// not affordable: that step up failed. Equal to the longest wait.
pub const PROBATION_FRAMES: u32 = UNDER_FRAMES << MAX_BACKOFF;
/// Cap on the back-off exponent: at most `UNDER_FRAMES << 6` = 1920 headroom
/// frames before a retry.
pub const MAX_BACKOFF: u8 = 6;
const EMA_ALPHA: f64 = 0.25;
/// Samples enter the average clamped to this multiple of the target, so that
/// a frame of any length is forgotten after the same few frames.
const SAMPLE_CLAMP: f64 = 3.0;

impl Adaptive {
    pub const fn new(initial_tier: u8, max_tier: u8) -> Self {
        let tier = if initial_tier > max_tier { max_tier } else { initial_tier };
        Self {
            tier,
            max_tier,
            avg_ns: 0.0,
            fresh: true,
            over: 0,
            under: 0,
            since_up: u32::MAX,
            since_up_below: u32::MAX,
            backoff: [0; 255],
        }
    }

    #[inline]
    pub fn tier(&self) -> u8 {
        self.tier
    }

    /// Feeds one measured frame time; returns the tier for the next frame.
    pub fn update(&mut self, frame_ns: u64, target_ns: u64) -> u8 {
        self.since_up = self.since_up.saturating_add(1);
        self.since_up_below = self.since_up_below.saturating_add(1);

        let frame = frame_ns as f64;
        let target = target_ns.max(1) as f64;
        let x = frame.min(target * SAMPLE_CLAMP);
        self.avg_ns = if self.fresh { x } else { self.avg_ns + EMA_ALPHA * (x - self.avg_ns) };
        self.fresh = false;

        let limit = target * OVER_RATIO;
        let overloaded = self.avg_ns > limit;
        if frame > limit {
            // Slow. It costs a first try's worth of headroom, not all of it:
            // else one hiccup per long back-off wait would block recovery.
            self.over = self.over.saturating_add(1);
            self.under = self.under.saturating_sub(UNDER_FRAMES);
        } else {
            if !overloaded {
                self.over = 0;
            }
            if self.avg_ns < target * UNDER_RATIO {
                self.under = self.under.saturating_add(1);
            } else {
                self.under = self.under.saturating_sub(1);
            }
        }

        // Slow frames alone may be a hiccup or noise around an affordable
        // average; a high average alone may be the echo of one hiccup.
        if overloaded && self.over >= OVER_FRAMES && self.tier > 0 {
            self.step_down();
        } else if self.tier < self.max_tier && self.under >= UNDER_FRAMES << self.backoff[self.tier as usize] {
            self.step_up();
        }
        self.tier
    }

    fn step_up(&mut self) {
        self.tier += 1;
        self.since_up_below = self.since_up;
        self.since_up = 0;
        self.settle();
    }

    fn step_down(&mut self) {
        self.tier -= 1;
        let backoff = &mut self.backoff[self.tier as usize];
        if self.since_up < PROBATION_FRAMES {
            *backoff = (*backoff + 1).min(MAX_BACKOFF);
        } else {
            // The tier held: one level of credit per whole probation.
            let credit = (self.since_up / PROBATION_FRAMES).min(MAX_BACKOFF as u32);
            *backoff = backoff.saturating_sub(credit as u8);
        }
        self.since_up = self.since_up_below;
        self.settle();
    }

    /// After a tier change the average and the counts describe the old tier:
    /// forget them.
    fn settle(&mut self) {
        self.fresh = true;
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
