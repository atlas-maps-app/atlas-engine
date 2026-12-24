//! Closed-loop quality control: picks a quality tier (0 = cheapest) from
//! measured frame times. Deterministic: same timings in, same tiers out.
//! O(1) per frame, no heap.
//!
//! # Rules
//!
//! T is the target, L the time after which a frame is late: the same as T,
//! unless the caller says otherwise (see "Two limits"). A frame is *slow* when
//! it takes more than 1.1 L. The *average* is a moving average (weight 1/4) of
//! the current tier's frames, each clamped to 3 L. The *ratio* of a boundary is
//! what a frame above it costs, divided by what one below it costs (see "The
//! ratio").
//!
//! - **Down** one tier, by overload: 3 slow frames since the last calm one, and
//!   the average above 1.1 L. A frame is calm when neither it nor the average
//!   exceeds 1.1 L. Slow frames alone may be noise around an affordable
//!   average; a high average alone may be the echo of one hiccup.
//! - **Down** one tier, by judder: a count reaches 120. A slow frame adds 3,
//!   any other takes 1 back. So it takes more than one slow frame in four:
//!   120 frames if every other one is slow.
//! - **Up** from tier t when one of two counts is full:
//!   - *Headroom*, `30 << backoff[t]`. A frame with the average below 0.6 T
//!     counts one, any other takes one back, a slow one 30. At full back-off
//!     and above 0.51 T it is not enough if the average times the ratio
//!     exceeds T: the tier above has failed often and would again.
//!   - *Fit*, `30 << backoff[t]` but at least 480, or 1920 if the ratio is
//!     below 1.2. A frame that would take at most T even times the ratio counts
//!     one, any other takes 30 back.
//! - **Back-off**, one exponent (0..=6) per boundary between two tiers. A tier
//!   left less than 1920 frames after it was entered from below was a failed
//!   step up: exponent + 1. A tier that held longer: exponent - 1 per whole
//!   1920 frames held. Nothing else changes it.
//!
//! # Two limits
//!
//! A still picture that is drawn 15 times a second should take a quarter of the
//! time or less: that is T. But the work on it says little about the time. A GPU
//! with so little to do slows down, and then the same picture takes several
//! times as long. Taken for overload, that costs a tier, which leaves the GPU
//! even less to do, and so on down to the worst. (Seen on a machine on which one
//! picture takes 2 ms after another, and 20 after a pause.) So a tier is given
//! up only for frames that are late, L, and a better one is taken only within T.
//! What the work takes tells the fastest of the last 16 to 31 frames then, not
//! their average: now and then one is drawn at full speed.
//!
//! # The ratio
//!
//! Learnt at a change of tier, from the *fastest* of the last frames before it
//! (16 to 31, if there were as many) and the fastest of the first 16 after it:
//! stalls, compiles and noise only ever make a frame slower. The change is a
//! step up, or a step down from a tier that held or juddered (then it cost at
//! least 1.1 T, however fast its fastest frames). A step up that failed leaves
//! the ratio it has just taught: what ended it may be a load that jumped, and
//! then the fastest frames before the jump say too little.
//!
//! A ratio lies between 1 and 3; 3 also stands for "never measured". While the
//! controller waits below a boundary it doubts the ratio: what exceeds 1
//! shrinks by 1/10 000 per frame. So a wrong ratio, or one that was right for
//! another scene, delays a try but never prevents it.
//!
//! # Guarantees
//!
//! - **Bounded changes.** In N frames, whatever the frame times, a boundary
//!   between two tiers is crossed at most 15 + N/480 times; at most
//!   15 + N/960 times if the upper tier never holds for 1920 frames, however
//!   late it fails. A tier that holds for longer than that and then fails is
//!   treated as a load that changed, and followed.
//! - **No tier is lost for good.** Below a boundary, with frames of at most
//!   0.9 T, the next try comes after at most 30 900 frames, whatever came
//!   before; at 0.8 T after 22 800, at 0.7 T after 17 400.
//! - **Hiccups are free.** At a load up to 0.9 L, bursts of up to 2 slow
//!   frames of any length, 9 or more frames apart, never cost a tier.
//! - **Overload steps down.** Frames of 2 L or more: after 3 frames, whatever
//!   came before. Frames of 1.2 L or more: after at most 9. Then one tier
//!   every 3 frames until the load fits or tier 0 is reached.
//! - **Recovery.** With frames of at most 0.5 T, one step up takes at most
//!   `(30 << backoff) + 11` frames: 41 without back-off, 1931 at worst.
//! - **Robust.** Counters saturate. Any `u64` is a valid frame time and a
//!   valid target (0 is taken as 1 ns, and L is never less than T). The average
//!   is always finite, a ratio always between 1 and 3.
//!
//! # Why the number of changes is bounded
//!
//! The proof uses two facts only. Before every step up from tier t at least
//! `30 << backoff[t]` frames have passed below that boundary since the last
//! change: both counts start at 0 there, grow by at most one per frame and need
//! that many. And every step down, by overload or by judder, applies the
//! back-off rule. What the ratio decides comes on top of that wait, so the
//! bound holds however wrong a ratio is.
//!
//! Take one boundary; let D be the number of times it is crossed downwards. At
//! most one of them leaves a tier that was never entered from below (the
//! initial one). C is the sum of the levels earned by tiers that held: they
//! number at most C and lasted at least 1920 C frames. A failure below full
//! back-off raises the exponent, which starts at 0, ends at 6 or less and is
//! lowered by at most C: at most 6 + C of them. A failure at full back-off
//! (F of them) had waited 1920 frames below the boundary. These spans do not
//! overlap, so 1920 (C + F) <= N, and D <= 1 + C + (6 + C) + F <= 7 + N/960.
//! Crossings alternate, so there are at most 2 D + 1.
//!
//! # Why no tier is lost
//!
//! At x T per frame, x < 1, a frame fits once the ratio is at most 1/x. It is
//! 3 or less when the last change has been understood, 16 frames after it, so
//! that takes at most 10 000 ln(2 / (1/x - 1)) frames more. From then on every
//! frame counts, and 1920 are always enough.

/// How long a frame may take, in ns. A plain number stands for both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    /// T: a better tier is tried only if its frames can be expected to take no
    /// longer.
    pub work_ns: u64,
    /// L: longer than this, and a frame is late. Only that costs a tier.
    pub late_ns: u64,
}

impl From<u64> for Target {
    fn from(target_ns: u64) -> Self {
        Self { work_ns: target_ns, late_ns: target_ns }
    }
}

/// Controller state. `tier` 0 is the cheapest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adaptive {
    tier: u8,
    max_tier: u8,
    /// Moving average of the current tier's frame times in ns, each sample
    /// clamped to `SAMPLE_CLAMP` × L. Always finite.
    avg_ns: f64,
    /// `avg_ns` holds no sample of the current tier yet. A flag, not a 0 ns
    /// sentinel: 0 ns is a valid sample and must not discard the history.
    fresh: bool,
    /// Slow frames since the last calm one (saturating).
    over: u32,
    /// Three times the slow frames less the others (saturating).
    judder: u32,
    /// Headroom frames, less what other frames took back (saturating).
    under: u32,
    /// Frames that would fit the tier above, less what other frames took back
    /// (saturating).
    fits: u32,
    /// Frames since the current tier was entered from below (saturating;
    /// `u32::MAX` for the initial tier, which was never entered).
    since_up: u32,
    /// The same for the tier below the current one. After two steps down in a
    /// row it is a lower bound, which can only judge more steps up as failed.
    since_up_below: u32,
    /// `backoff[t]`: back-off exponent of the step up from `t` to `t + 1`.
    backoff: [u8; 255],
    /// `extra[t]`: what a frame of tier `t + 1` costs more than one of tier
    /// `t`, in percent of the latter: the ratio less one.
    extra: [u8; 255],
    /// `extra` of the current tier, as a fraction, less the doubt since.
    extra_now: f64,
    /// The fastest frame of the present and of the previous `WATCH_FRAMES`
    /// frames of the current tier (infinite: none yet).
    fastest_ns: [f64; 2],
    /// Frames in the present lot, less than `WATCH_FRAMES`.
    watched: u32,
    /// The last tier change, as long as its ratio is still to be learnt.
    lesson: Lesson,
}

/// A tier change whose ratio is learnt once the new tier's cost is known, and
/// what the tier before it cost.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Lesson {
    Learnt,
    Up { below_ns: f64 },
    Down { above_ns: f64 },
}

/// Slow frames that step one tier down. A burst of `OVER_FRAMES - 1` is free.
pub const OVER_FRAMES: u32 = 3;
/// Headroom frames before a step up; doubles per back-off level.
pub const UNDER_FRAMES: u32 = 30;
/// "Too slow" means longer than L by this factor.
pub const OVER_RATIO: f64 = 1.10;
/// "Headroom" means the average is below this fraction of the target. The gap
/// between the two ratios is the dead band, where the tier holds unless the
/// one above it is expected to fit.
pub const UNDER_RATIO: f64 = 0.60;
/// A tier left less than this many frames after it was entered from below was
/// not affordable: that step up failed. Equal to the longest wait.
pub const PROBATION_FRAMES: u32 = UNDER_FRAMES << MAX_BACKOFF;
/// Cap on the back-off exponent: at most `UNDER_FRAMES << 6` = 1920 headroom
/// frames before a retry.
pub const MAX_BACKOFF: u8 = 6;
/// Frames that must fit the tier above before a step up without headroom.
/// Longer than `UNDER_FRAMES`: an expectation is not a measurement.
pub const FIT_FRAMES: u32 = UNDER_FRAMES << 4;
/// The judder count that steps one tier down, and what a slow frame adds to it.
pub const JUDDER_LIMIT: u32 = 120;
const JUDDER_PER_SLOW_FRAME: u32 = 3;
const EMA_ALPHA: f64 = 0.25;
/// Samples enter the average clamped to this multiple of L, so that
/// a frame of any length is forgotten after the same few frames.
const SAMPLE_CLAMP: f64 = 3.0;
/// Up to here the recovery guarantee holds at any back-off, whatever the ratio
/// says. A little above the 0.5 T it speaks of, which the average only nears.
const SURE_RATIO: f64 = 0.51;
/// The fastest of this many frames tells what a tier costs.
const WATCH_FRAMES: u32 = 16;
const _: () = assert!(WATCH_FRAMES <= UNDER_FRAMES, "a step up must not come before the last change has been understood");
/// The largest ratio believed, less one, and the one assumed before any has
/// been measured. The engine's tiers differ by 1.3 to 1.8, and did by up to 2.3.
const MAX_EXTRA: f64 = 2.0;
/// Tiers this close (ratio less one) are not worth telling apart. A load that
/// fell or rose at the moment of the change looks like that.
const DOUBTFUL_EXTRA: f64 = 0.2;
/// The part of the ratio less one that is forgotten per frame below a boundary.
const DOUBT: f64 = 1.0e-4;

impl Adaptive {
    pub const fn new(initial_tier: u8, max_tier: u8) -> Self {
        let tier = if initial_tier > max_tier { max_tier } else { initial_tier };
        Self {
            tier,
            max_tier,
            avg_ns: 0.0,
            fresh: true,
            over: 0,
            judder: 0,
            under: 0,
            fits: 0,
            since_up: u32::MAX,
            since_up_below: u32::MAX,
            backoff: [0; 255],
            extra: [percent(MAX_EXTRA); 255],
            extra_now: MAX_EXTRA,
            fastest_ns: [f64::INFINITY; 2],
            watched: 0,
            lesson: Lesson::Learnt,
        }
    }

    #[inline]
    pub fn tier(&self) -> u8 {
        self.tier
    }

    /// `update` for a caller whose measurements arrive late, as they do with
    /// frames in flight: says which tier the measured frame was drawn at. A
    /// frame of another tier than the present one tells nothing about it and is
    /// ignored; so are the frames on their way when the tier changes.
    pub fn update_drawn_at(&mut self, drawn_at: u8, frame_ns: u64, target: impl Into<Target>) -> u8 {
        if drawn_at == self.tier { self.update(frame_ns, target) } else { self.tier }
    }

    /// Feeds one measured frame time; returns the tier for the next frame. The
    /// frame must have been drawn at the present tier (`update_drawn_at`).
    pub fn update(&mut self, frame_ns: u64, target: impl Into<Target>) -> u8 {
        self.since_up = self.since_up.saturating_add(1);
        self.since_up_below = self.since_up_below.saturating_add(1);

        let Target { work_ns, late_ns } = target.into();
        let frame = frame_ns as f64;
        let target = work_ns.max(1) as f64;
        let late = late_ns.max(work_ns).max(1) as f64;
        let x = frame.min(late * SAMPLE_CLAMP);
        self.avg_ns = if self.fresh { x } else { self.avg_ns + EMA_ALPHA * (x - self.avg_ns) };
        self.fresh = false;
        self.watch(x);

        let limit = late * OVER_RATIO;
        let overloaded = self.avg_ns > limit;
        if frame > limit {
            // Slow. It costs a first try's worth of headroom, not all of it:
            // else one hiccup per long back-off wait would block recovery.
            self.over = self.over.saturating_add(1);
            self.judder = self.judder.saturating_add(JUDDER_PER_SLOW_FRAME);
            self.under = self.under.saturating_sub(UNDER_FRAMES);
        } else {
            if !overloaded {
                self.over = 0;
            }
            self.judder = self.judder.saturating_sub(1);
            let work = if late > target { self.cost_ns() } else { self.avg_ns };
            if work < target * UNDER_RATIO {
                self.under = self.under.saturating_add(1);
            } else {
                self.under = self.under.saturating_sub(1);
            }
        }
        if x * (1.0 + self.extra_now) <= target {
            self.fits = self.fits.saturating_add(1);
        } else {
            self.fits = self.fits.saturating_sub(UNDER_FRAMES);
        }

        // Slow frames alone may be a hiccup or noise around an affordable
        // average; a high average alone may be the echo of one hiccup.
        if overloaded && self.over >= OVER_FRAMES && self.tier > 0 {
            self.step_down(None);
        } else if self.judder >= JUDDER_LIMIT && self.tier > 0 {
            // A fine average of fast and slow frames is no fine picture.
            self.step_down(Some(limit));
        } else if self.tier < self.max_tier && self.upper_tier_deserves_a_try(target) {
            self.step_up();
        }
        self.tier
    }

    fn upper_tier_deserves_a_try(&self, target: f64) -> bool {
        let backoff = self.backoff[self.tier as usize];
        let wait = UNDER_FRAMES << backoff;
        // Headroom alone led to one failure after the other, and the ratio
        // says why.
        let hopeless = backoff == MAX_BACKOFF && self.avg_ns > target * SURE_RATIO && self.avg_ns * (1.0 + self.extra_now) > target;
        let patience = if self.extra_now < DOUBTFUL_EXTRA { PROBATION_FRAMES } else { FIT_FRAMES };
        self.under >= wait && !hopeless || self.fits >= wait.max(patience)
    }

    /// Follows what the current tier costs, and learns the ratio of the last
    /// change when enough of it has been seen.
    fn watch(&mut self, x: f64) {
        self.extra_now -= self.extra_now * DOUBT;
        self.fastest_ns[0] = self.fastest_ns[0].min(x);
        self.watched += 1;
        if self.watched == WATCH_FRAMES {
            self.learn();
            self.fastest_ns = [f64::INFINITY, self.fastest_ns[0]];
            self.watched = 0;
        }
    }

    /// What the current tier costs: its fastest frame of late. Stalls, compiles
    /// and noise only ever make frames slower.
    fn cost_ns(&self) -> f64 {
        self.fastest_ns[0].min(self.fastest_ns[1])
    }

    fn learn(&mut self) {
        let extra = |above_ns: f64, below_ns: f64| (above_ns / below_ns.max(1.0) - 1.0).clamp(0.0, MAX_EXTRA);
        match core::mem::replace(&mut self.lesson, Lesson::Learnt) {
            Lesson::Learnt => {}
            Lesson::Up { below_ns } => self.extra[self.tier as usize - 1] = percent(extra(self.cost_ns(), below_ns)),
            Lesson::Down { above_ns } => self.extra_now = extra(above_ns, self.cost_ns()),
        }
    }

    fn step_up(&mut self) {
        // Every lesson has been learnt by now: see `WATCH_FRAMES`.
        self.lesson = Lesson::Up { below_ns: self.cost_ns() };
        self.tier += 1;
        self.since_up_below = self.since_up;
        self.since_up = 0;
        self.settle();
        self.start_watching();
    }

    /// `judder_ns`: the tier juddered, so it costs at least that, however fast
    /// its fastest frames are.
    fn step_down(&mut self, judder_ns: Option<f64>) {
        self.learn();
        let above_ns = self.cost_ns().max(judder_ns.unwrap_or(0.0));
        if self.tier < self.max_tier {
            self.extra[self.tier as usize] = percent(self.extra_now);
        }
        self.tier -= 1;
        let held = self.since_up >= PROBATION_FRAMES;
        let backoff = &mut self.backoff[self.tier as usize];
        if held {
            // One level of credit per whole probation.
            let credit = (self.since_up / PROBATION_FRAMES).min(MAX_BACKOFF as u32);
            *backoff = backoff.saturating_sub(credit as u8);
        } else {
            *backoff = (*backoff + 1).min(MAX_BACKOFF);
        }
        // A step up that failed has just taught the ratio. If the load has
        // jumped since, the fastest frames before the jump would spoil it.
        if held || judder_ns.is_some() {
            self.lesson = Lesson::Down { above_ns };
        }
        self.since_up = self.since_up_below;
        self.settle();
        self.start_watching();
    }

    /// After a tier change the average and the counts describe the old tier:
    /// forget them.
    fn settle(&mut self) {
        self.fresh = true;
        self.over = 0;
        self.judder = 0;
        self.under = 0;
        self.fits = 0;
    }

    fn start_watching(&mut self) {
        self.fastest_ns = [f64::INFINITY; 2];
        self.watched = 0;
        if self.tier < self.max_tier {
            self.extra_now = self.extra[self.tier as usize] as f64 / 100.0;
        }
    }
}

const fn percent(fraction: f64) -> u8 {
    (fraction * 100.0 + 0.5) as u8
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

    /// A still picture, 15 times a second. After a pause the machine is slow:
    /// what takes 1.2 to 4.4 ms one after the other takes 18 to 24 ms then (as
    /// measured, docs/parts/window.md). That must not cost any quality, and is no
    /// reason for more either.
    #[test]
    fn a_machine_that_slows_down_with_little_to_do_keeps_its_quality() {
        const TIMES: [u64; 4] = [18_000_000, 19_000_000, 20_200_000, 23_600_000];
        const QUARTER: u64 = 66_666_667 / 4;
        let after = |target: Target, initial: u8| {
            let mut a = Adaptive::new(initial, 3);
            (0..2_000).map(|_| a.update(TIMES[a.tier() as usize], target)).last().unwrap()
        };
        // With one limit it ends at the worst, however good the machine is.
        assert_eq!(after(QUARTER.into(), 2), 0);
        for initial in 0..=3 {
            assert_eq!(after(Target { work_ns: QUARTER, late_ns: 56_666_667 }, initial), initial);
        }
    }

    /// Now and then one of these pictures is drawn at full speed, and shows how
    /// little work there is in it: then the best quality is no more than it should
    /// take. In flight, where frames follow each other, a fast one says nothing.
    #[test]
    fn a_fast_picture_now_and_then_tells_that_there_is_room() {
        let took = |tier: u8, n: usize| {
            let (fast, slow) =
                [(1_200_000, 18_000_000), (1_600_000, 19_000_000), (2_200_000, 20_200_000), (4_400_000, 23_600_000)][tier as usize];
            if n % 12 == 3 { fast } else { slow }
        };
        let tiers = |target: Target| {
            let mut a = Adaptive::new(2, 3);
            (0..2_000).map(|n| a.update(took(a.tier(), n), target)).collect::<Vec<u8>>()
        };
        let at_rest = tiers(Target { work_ns: 16_666_667, late_ns: 56_666_667 });
        let first = at_rest.iter().position(|t| *t == 3).expect("the best quality");
        assert!((30..64).contains(&first) && at_rest[first..].iter().all(|t| *t == 3), "after {first} pictures");
        assert!(tiers(25_000_000.into()).iter().all(|t| *t == 2), "in flight, with three quarters of the time taken");
    }

    /// A GPU that is as fast as it takes to be busy for a certain share of the
    /// time, and no slower than an eighth of its full speed. Whatever the share,
    /// a tier that it can draw in time stays.
    #[test]
    fn a_governor_costs_no_tier_that_can_be_drawn_in_time() {
        const INTERVAL: f64 = 66_666_667.0;
        let target = Target { work_ns: (0.25 * INTERVAL) as u64, late_ns: (0.85 * INTERVAL) as u64 };
        for busy in [0.2, 0.4, 0.6, 0.8, 0.9] {
            for full_speed in [0.01, 0.05, 0.2, 0.5, 0.8] {
                let mut a = Adaptive::new(2, 3);
                let mut speed = 1.0f64;
                for picture in 0..3_000 {
                    // Of the interval, at full speed. The tiers cost what they do.
                    let work = full_speed * [0.5, 0.7, 1.0, 1.8][a.tier() as usize];
                    let took = work / speed;
                    a.update((took * INTERVAL) as u64, target);
                    assert!(a.tier() >= 2, "busy {busy}, work {full_speed}: tier {} at picture {picture}", a.tier());
                    speed = (work / busy).clamp(0.125, 1.0);
                }
            }
        }
    }

    #[test]
    fn frames_that_are_late_cost_a_tier_however_long_they_may_take() {
        let target = Target { work_ns: TARGET, late_ns: 3 * TARGET };
        let mut a = Adaptive::new(3, 3);
        let tiers: Vec<u8> = (0..12).map(|_| a.update(6 * TARGET, target)).collect();
        assert_eq!(tiers, [3, 3, 2, 2, 2, 1, 1, 1, 0, 0, 0, 0]);
        // Up again it goes by the target: from half of it, not half of the other.
        for _ in 0..10_000 {
            assert_eq!(a.update(TARGET * 3 / 2, target), 0);
        }
        // And a limit below the target is none.
        let (mut b, mut c) = (Adaptive::new(3, 3), Adaptive::new(3, 3));
        for n in 0..5_000u64 {
            let frame = TARGET * (n * n % 23) / 14;
            assert_eq!(b.update(frame, Target { work_ns: TARGET, late_ns: 0 }), c.update(frame, TARGET));
        }
        assert_eq!(b, c);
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

    // The name of this test is from the first controller, whose one back-off
    // was cleared by any step up that held for 16 frames: the defect the
    // first review found (F9). Its assertions still hold, for another reason,
    // and it is kept as it was (tests are never deleted or renamed): the last
    // step crosses the next boundary (1 -> 2), whose back-off was never
    // raised. The penalty on the boundary 0 -> 1 remains and decays one level
    // per PROBATION_FRAMES held (`back_off_decays_one_level_per_probation_held`).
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
        // ...and the step from 1 to 2 was never penalised: 30 frames.
        for _ in 0..UNDER_FRAMES - 1 {
            assert_eq!(a.update(TARGET / 4, TARGET), 1);
        }
        assert_eq!(a.update(TARGET / 4, TARGET), 2);
    }

    #[test]
    fn initial_tier_is_clamped() {
        assert_eq!(Adaptive::new(9, 3).tier(), 3);
    }

    // --- Simulations: a load model answers with the time of a frame rendered
    // at the given tier; the controller answers with the next tier.

    /// Multiples of the target, in ns.
    fn t(x: f64) -> u64 {
        (TARGET as f64 * x) as u64
    }

    /// Small deterministic generator (LCG); uniform in [0, 1).
    struct Rng(u64);

    impl Rng {
        fn unit(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    #[derive(Debug, Default)]
    struct Log {
        /// Frame index of every step up and of every step down.
        ups: Vec<u32>,
        downs: Vec<u32>,
        /// Frames rendered at each tier.
        frames_at: [u32; 4],
    }

    impl Log {
        fn changes(&self) -> usize {
            self.ups.len() + self.downs.len()
        }
    }

    /// `cost(tier, frame)` is the time of that frame.
    fn simulate(a: &mut Adaptive, frames: u32, mut cost: impl FnMut(u8, u32) -> u64) -> Log {
        let mut log = Log::default();
        for f in 0..frames {
            let tier = a.tier();
            log.frames_at[tier as usize] += 1;
            let next = a.update(cost(tier, f), TARGET);
            assert!(next.abs_diff(tier) <= 1, "one tier at a time");
            if next > tier {
                log.ups.push(f);
            } else if next < tier {
                log.downs.push(f);
            }
        }
        log
    }

    /// Tier 0 costs `low`; higher tiers cost `cost(frames since the last tier
    /// change)`: an upper tier that is affordable at first and fails later.
    fn delayed(low: f64, cost: impl Fn(u32) -> f64) -> impl FnMut(u8, u32) -> u64 {
        let (mut since, mut last) = (0, 0);
        move |tier, _| {
            since = if tier == last { since + 1 } else { 0 };
            last = tier;
            t(if tier == 0 { low } else { cost(since) })
        }
    }

    /// A controller at tier 0 of `max_tier` whose first step up has failed
    /// until its back-off reached the cap.
    fn fully_backed_off(max_tier: u8) -> Adaptive {
        let mut a = Adaptive::new(0, max_tier);
        simulate(&mut a, 6_000, |tier, _| if tier == 0 { t(0.25) } else { t(2.0) });
        assert_eq!((a.tier(), a.backoff[0]), (0, MAX_BACKOFF));
        a.settle();
        a
    }

    #[test]
    fn gradual_rise_after_a_step_up_backs_off() {
        // Review finding F9: tier 1 creeps from 1.0 to 1.2 T within 40 frames
        // of every step up. The first controller changed tier 357 times.
        let mut a = Adaptive::new(0, 3);
        let log = simulate(&mut a, 10_000, delayed(0.5, |since| 1.0 + 0.2 * since.min(40) as f64 / 40.0));
        assert_eq!(log.ups, [29, 113, 257, 521, 1025, 2009, 3953, 5897, 7841, 9785]);
        assert_eq!(log.changes(), 20);
    }

    #[test]
    fn delayed_failures_back_off_whatever_the_delay() {
        // The upper tier holds for `delay` frames, then takes 2 T. As long as
        // it fails within 1920 frames, every wait doubles, up to 1920.
        for delay in (0..=1_916).step_by(4) {
            let mut a = Adaptive::new(0, 1);
            let log = simulate(&mut a, 10_000, delayed(0.5, |since| if since < delay { 0.9 } else { 2.0 }));
            assert!(log.changes() <= 15 + 10_000 / 960, "delay {delay}: {} changes", log.changes());
            for (i, (down, up)) in log.downs.iter().zip(&log.ups[1..]).enumerate() {
                assert_eq!(up - down, 30 << (i + 1).min(6), "delay {delay}, retry {i}");
            }
        }
    }

    #[test]
    fn a_failure_two_tiers_up_counts_for_both_steps() {
        // The load turns heavy when the controller has climbed 1, 2, 1, 3, 1,
        // 2, 1, 3, ... tiers, and stays so until tier 0. Tier 1 never holds,
        // but every other time a higher tier is left first. If that hid the
        // failure of tier 1, there would be 35 falls instead of 9.
        let (mut heavy, mut falls) = (false, 0u32);
        let mut a = Adaptive::new(0, 3);
        simulate(&mut a, 10_000, |tier, _| {
            let height = 1 + (falls + 1).trailing_zeros().min(2) as u8;
            if tier == 0 {
                falls += heavy as u32;
                heavy = false;
            } else if tier >= height {
                heavy = true;
            }
            t(if heavy { 2.0 } else { 0.25 })
        });
        assert_eq!((falls, a.backoff[0]), (9, MAX_BACKOFF));
    }

    #[test]
    fn tier_changes_are_bounded_for_any_load() {
        // Adversaries that hold a tier for d1, then d2 frames, then stall.
        let mut worst = 0;
        let holds = [0, 1, 27, 200, 1_000, 1_916, 1_917, 1_920, 2_500, 3_837, 11_520];
        for i in 0..2 * holds.len() * holds.len() {
            let (start, d1, d2) = ((i % 2) as u8, holds[i / 2 % holds.len()], holds[i / 2 / holds.len()]);
            let mut a = Adaptive::new(start, 1);
            let (mut since, mut changes, mut downs) = (0, 0, 0);
            for n in 1..=50_000u32 {
                let tier = a.tier();
                let hold = if downs % 2 == 0 { d1 } else { d2 };
                let next = a.update(if tier == 0 || since < hold { 0 } else { u64::MAX }, TARGET);
                since += 1;
                if next != tier {
                    since = 0;
                    changes += 1;
                    downs += (next == 0) as u32;
                }
                assert!(changes <= 15 + n / 480, "start {start}, holds {d1}/{d2}: {changes} changes in {n} frames");
            }
            worst = worst.max(changes);
        }
        assert!(worst >= 95, "the bound (119) is not far from what an adversary reaches: {worst}");

        // Random regimes of random length over four tiers, each boundary alone.
        let mut rng = Rng(1);
        for _ in 0..50 {
            let mut a = Adaptive::new((rng.unit() * 4.0) as u8, 3);
            let (mut crossings, mut left, mut load) = ([0u32; 3], 0, 0);
            for n in 1..=20_000u32 {
                if left == 0 {
                    left = (4.0 * 1_000f64.powf(rng.unit())) as u32;
                    load = [0, t(0.5), t(0.9), t(1.2), t(3.0), u64::MAX][(rng.unit() * 6.0) as usize];
                }
                left -= 1;
                let tier = a.tier();
                let next = a.update(load, TARGET);
                if next != tier {
                    crossings[next.min(tier) as usize] += 1;
                }
                assert!(crossings.iter().all(|c| *c <= 15 + n / 480), "{crossings:?} in {n} frames");
            }
        }
    }

    #[test]
    fn one_slow_frame_never_costs_a_tier() {
        // Review finding F10: at a steady 0.9 T, one frame above 2.3 T cost
        // the first controller a tier.
        for spike in [t(2.3), t(2.4), t(4.0), t(600.0), u64::MAX] {
            let mut a = Adaptive::new(2, 3);
            let log = simulate(&mut a, 1_000, |_, f| if f == 2 { spike } else { t(0.9) });
            assert_eq!(log.frames_at, [0, 0, 1_000, 0], "spike of {spike} ns");
        }
    }

    #[test]
    fn bursts_of_two_slow_frames_never_cost_a_tier() {
        // Endless bursts, 9 frames apart, from the first frame of a tier on.
        for slow in [t(1.2), t(2.0), t(4.0), u64::MAX] {
            let mut a = Adaptive::new(2, 3);
            let log = simulate(&mut a, 11_000, |_, f| if f % 11 < 2 { slow } else { t(0.9) });
            assert_eq!(log.frames_at, [0, 0, 11_000, 0], "bursts of {slow} ns");
        }
        // Three slow frames in a row are overload: exactly one tier.
        let mut a = Adaptive::new(2, 3);
        let log = simulate(&mut a, 1_000, |_, f| if (10..13).contains(&f) { t(2.0) } else { t(0.9) });
        assert_eq!((log.ups.len(), log.downs), (0, vec![12]));
    }

    #[test]
    fn a_pipeline_compile_on_first_use_of_a_tier_is_free() {
        // The first frame ever rendered at a tier takes 120 ms.
        let mut seen = [true, false, false, false];
        let mut a = Adaptive::new(0, 3);
        let log = simulate(&mut a, 2_000, |tier, _| {
            let compiled = std::mem::replace(&mut seen[tier as usize], true);
            if compiled { t([0.5, 0.9, 1.3, 2.0][tier as usize]) } else { 120_000_000 }
        });
        assert_eq!((log.ups, log.downs), (vec![29], vec![]));
    }

    #[test]
    fn samples_that_lag_two_frames_cost_no_extra_tier() {
        // With two frames in flight, the first two samples after a change
        // still show the old tier. Only tier 3 is too slow.
        let mut in_flight = [3u8; 2];
        let mut a = Adaptive::new(3, 3);
        let log = simulate(&mut a, 5_000, |tier, _| {
            let measured = in_flight[0];
            in_flight = [in_flight[1], tier];
            t([0.3, 0.5, 0.9, 1.6][measured as usize])
        });
        assert_eq!((log.ups, log.downs), (vec![], vec![2]));
    }

    #[test]
    fn sustained_overload_steps_down_in_time() {
        for before in 0..=110 {
            for (load, limit) in [(1.2, 9), (1.5, 5), (2.0, 3), (100.0, 3)] {
                let mut a = Adaptive::new(3, 3);
                for _ in 0..200 {
                    a.update(t(before as f64 / 100.0), TARGET);
                }
                let log = simulate(&mut a, 30, |_, _| t(load));
                let first = log.downs[0];
                assert!(first < limit, "0.{before} -> {load} T: first step after {} frames", first + 1);
                assert_eq!(log.downs, [first, first + 3, first + 6], "then one tier per 3 frames");
                assert!(log.ups.is_empty());
            }
        }
        // It stops at the first tier that fits.
        let mut a = Adaptive::new(3, 3);
        let log = simulate(&mut a, 5_000, |tier, _| t([0.5, 0.9, 1.4, 2.0][tier as usize]));
        assert_eq!((log.ups, log.downs), (vec![], vec![2, 5]));
    }

    #[test]
    fn overload_with_good_frames_in_between_steps_down() {
        // Averages of 1.5 T and 2.3 T, but never three slow frames in a row.
        for (period, slow) in [(2, 2.0), (3, 3.0)] {
            let mut a = Adaptive::new(3, 3);
            let log = simulate(&mut a, 1_000, |_, f| if f % period == 0 { t(1.0) } else { t(slow) });
            assert_eq!((log.ups.len(), log.downs.len()), (0, 3), "period {period}");
            assert!(log.downs[2] < 18, "period {period}: {:?}", log.downs);
        }
    }

    #[test]
    fn noise_around_an_affordable_average_holds() {
        // Tier 1 takes 0.9 T +- 30 %: one frame in six is slow, the average is
        // not. Judging raw frames alone spends 86 % of the time at tier 0.
        let mut rng = Rng(12345);
        let mut a = Adaptive::new(0, 1);
        let log = simulate(&mut a, 10_000, |tier, _| if tier == 0 { t(0.45) } else { t(0.9 + 0.6 * (rng.unit() - 0.5)) });
        assert!(log.changes() <= 7, "{} changes", log.changes());
        assert!(log.frames_at[1] >= 9_700, "{:?}", log.frames_at);
    }

    #[test]
    fn quality_comes_back_in_time() {
        // Worst case: full back-off, and the average starts at its maximum.
        let mut a = fully_backed_off(3);
        a.avg_ns = SAMPLE_CLAMP * TARGET as f64;
        a.fresh = false;
        let log = simulate(&mut a, 3_000, |_, _| t(0.5));
        assert_eq!(log.ups, [1_930, 1_960, 1_990], "only the boundary that failed waits");
        // Without back-off.
        let mut a = Adaptive { avg_ns: SAMPLE_CLAMP * TARGET as f64, fresh: false, ..Adaptive::new(0, 3) };
        assert_eq!(simulate(&mut a, 3_000, |_, _| t(0.5)).ups, [40, 70, 100]);
    }

    #[test]
    fn hiccups_do_not_block_recovery() {
        // A wait of 1920 frames is longer than the time between hiccups.
        for (period, limit) in [(500, 2_100), (200, 2_400), (60, 5_500)] {
            let mut a = fully_backed_off(1);
            let log = simulate(&mut a, 20_000, |_, f| if f % period == period - 1 { t(4.0) } else { t(0.4) });
            assert_eq!(log.changes(), 1, "every {period} frames");
            assert!(log.ups[0] < limit, "every {period} frames: back after {} frames", log.ups[0] + 1);
        }
    }

    #[test]
    fn back_off_decays_one_level_per_probation_held() {
        for (held, expected) in [(1_000, 6), (1_919, 6), (1_920, 5), (3_839, 5), (3_840, 4), (11_520, 0), (100_000, 0)] {
            let mut a = fully_backed_off(1);
            simulate(&mut a, 1_920, |_, _| t(0.4));
            assert_eq!(a.tier(), 1);
            simulate(&mut a, held - 3, |_, _| t(0.9));
            simulate(&mut a, 3, |_, _| t(2.0));
            assert_eq!(a.tier(), 0, "held {held}");
            let log = simulate(&mut a, 2_000, |_, _| t(0.4));
            assert_eq!(log.ups[0] + 1, UNDER_FRAMES << expected, "held {held}");
        }
    }

    #[test]
    fn a_top_tier_that_fails_does_not_slow_the_way_back_to_the_others() {
        // Tier 3 never fits. A heavy scene of 200 frames forces tier 0; after
        // it, tier 2 must be back at once although tier 3 is fully backed off.
        let mut a = Adaptive::new(2, 3);
        let log = simulate(&mut a, 12_000, |tier, f| {
            let heavy = if (2_000..2_200).contains(&(f % 3_000)) { 3.0 } else { 1.0 };
            t([0.3, 0.4, 0.5, 1.3][tier as usize] * heavy)
        });
        assert!(log.frames_at[2] >= 10_900, "{:?}", log.frames_at);
        assert_eq!(log.changes(), 34);
    }

    #[test]
    fn thermal_sawtooth_backs_off() {
        // Closed loop: heat follows power with a time constant of 600 frames,
        // the clock drops to 70 % above 0.75 and returns below 0.60.
        // The first controller: 26 changes.
        let (mut heat, mut clock) = (0.3, 1.0);
        let mut a = Adaptive::new(0, 3);
        let log = simulate(&mut a, 10_000, |tier, _| {
            heat += ([0.5, 0.9, 1.0, 1.0][tier as usize] * clock - heat) / 600.0;
            if heat > 0.75 {
                clock = 0.7;
            } else if heat < 0.60 {
                clock = 1.0;
            }
            t([0.45, 0.85, 1.3, 1.6][tier as usize] / clock)
        });
        assert_eq!(log.changes(), 14);
        let waits: Vec<u32> = log.downs.iter().zip(&log.ups[1..]).map(|(down, up)| up - down).collect();
        assert!(waits.is_sorted(), "every wait is at least as long as the one before: {waits:?}");

        // Open loop: the whole GPU slows by 30 % over 1000 frames, then
        // recovers at once, for ever. The first controller: 80 changes.
        let mut a = Adaptive::new(0, 3);
        let log = simulate(&mut a, 10_000, |tier, f| t([0.45, 0.9, 1.3, 1.6][tier as usize] * (1.0 + 0.3 * (f % 1_000) as f64 / 1_000.0)));
        assert_eq!(log.changes(), 18);
    }

    #[test]
    fn random_walk_load_changes_tier_rarely() {
        // The scene cost wanders in [0.5, 1.8] with +-10 % jitter on top. The
        // first controller: 71 changes on average, 94 at worst.
        let (mut total, mut worst) = (0, 0);
        for seed in 1..=200 {
            let (mut rng, mut scene) = (Rng(seed * 7919), 1.0);
            let mut a = Adaptive::new(0, 3);
            let log = simulate(&mut a, 10_000, |tier, _| {
                scene += 0.3 * (rng.unit() - 0.5);
                if scene < 0.5 {
                    scene = 1.0 - scene;
                }
                if scene > 1.8 {
                    scene = 3.6 - scene;
                }
                t([0.4, 0.6, 0.85, 1.2][tier as usize] * scene * (1.0 + 0.2 * (rng.unit() - 0.5)))
            });
            total += log.changes();
            worst = worst.max(log.changes());
        }
        assert!(worst <= 19, "{worst} changes in the worst walk");
        assert!(total <= 200 * 12, "{} changes on average", total as f64 / 200.0);
    }

    #[test]
    fn loads_exactly_on_a_threshold_hold() {
        // 10 ms: both thresholds are whole nanoseconds.
        const TARGET: u64 = 10_000_000;
        let run = |load: u64, frames: u32| {
            let mut a = Adaptive::new(1, 2);
            (0..frames).map(|_| a.update(load, TARGET)).collect::<Vec<u8>>()
        };
        assert!(run(11_000_000, 10_000).iter().all(|tier| *tier == 1), "1.1 T is not slow");
        assert_eq!(run(11_000_001, 4), [1, 1, 0, 0]);
        assert!(run(6_000_000, 10_000).iter().all(|tier| *tier == 1), "0.6 T is not headroom");
        assert_eq!(run(5_999_999, 30)[28..], [1, 2]);
    }

    #[test]
    fn counters_saturate() {
        // Review finding F11: 2^32 frames pinned at tier 0 overflowed `over`.
        // Start a few frames before the counters would wrap.
        let old = u32::MAX - 2;
        let mut a = Adaptive { over: old, since_up: old, since_up_below: old, ..Adaptive::new(0, 3) };
        assert_eq!(simulate(&mut a, 10, |_, _| t(2.0)).frames_at, [10, 0, 0, 0]);
        assert_eq!((a.over, a.since_up, a.since_up_below), (u32::MAX, u32::MAX, u32::MAX));
        // Once the load drops, the way up is as short as ever.
        assert_eq!(simulate(&mut a, 100, |_, _| t(0.25)).ups, [34, 64, 94]);

        let mut a = Adaptive { under: old, since_up: old, since_up_below: old, ..Adaptive::new(3, 3) };
        assert_eq!(simulate(&mut a, 10, |_, _| t(0.25)).frames_at, [0, 0, 0, 10]);
        assert_eq!((a.under, a.since_up, a.since_up_below), (u32::MAX, u32::MAX, u32::MAX));
        // And overload still steps down at once.
        assert_eq!(simulate(&mut a, 9, |_, _| t(3.0)).downs, [2, 5, 8]);
    }

    #[test]
    fn a_zero_sample_is_a_sample() {
        // The first controller used an average of 0 to mean "no history".
        let mut a = Adaptive::new(1, 1);
        for _ in 0..10 {
            a.update(0, TARGET);
        }
        a.update(TARGET, TARGET);
        assert_eq!(a.avg_ns, TARGET as f64 / 4.0);
    }

    #[test]
    fn absurd_inputs_are_harmless() {
        let extremes = [0, 1, 2, 3, TARGET, u64::MAX / 2, u64::MAX - 1, u64::MAX];
        let mut rng = Rng(7);
        let mut pick = || extremes[(rng.unit() * extremes.len() as f64) as usize];
        for max in [0, 1, 3, 255] {
            let mut a = Adaptive::new(max, max);
            for _ in 0..100_000 {
                let target = pick();
                assert!(a.update(pick(), target) <= max);
                assert!(a.avg_ns >= 0.0 && a.avg_ns <= SAMPLE_CLAMP * u64::MAX as f64);
            }
        }
        // A target of 0 ns cannot be met: down to tier 0.
        let mut a = Adaptive::new(3, 3);
        assert_eq!([TARGET; 9].map(|f| a.update(f, 0)), [3, 3, 2, 2, 2, 1, 1, 1, 0]);
        // A target that is always met: up to the last tier there is.
        let mut a = Adaptive::new(0, 255);
        for _ in 0..255 * UNDER_FRAMES {
            a.update(TARGET, u64::MAX);
        }
        assert_eq!(a.tier(), 255);
        for _ in 0..255 * OVER_FRAMES {
            a.update(u64::MAX, TARGET);
        }
        assert_eq!(a.tier(), 0);
    }

    // --- The ratio between neighbouring tiers (second review, findings 2, 3,
    // 5 and 7).

    /// What the engine's tiers cost on a GPU where tier 2 takes `tier_2` T. First as they were measured when they
    /// went to the sun in steps (14.4, 20.0, 29.4 and 68.1 ms). They were further apart then, and that is harder.
    /// Then as they are now (101, 135, 181 and 316 ms of processor time, docs/parts/atmosphere.md).
    fn engine_costs(tier_2: f64) -> [[f64; 4]; 2] {
        [[14.4, 20.0, 29.4, 68.1], [101.0, 135.0, 181.0, 316.0]].map(|costs| costs.map(|ms| ms / costs[2] * tier_2))
    }

    #[test]
    fn a_stall_never_costs_a_tier_for_good() {
        // Second review, finding 2: with tier 2 at 0.9 T, tier 1 takes 0.61 T.
        // That is no headroom, and one stall cost tier 2 for ever.
        for (tier_2, costs) in
            [0.85, 0.88, 0.90, 0.95, 1.0].into_iter().flat_map(|tier_2| engine_costs(tier_2).map(|costs| (tier_2, costs)))
        {
            for (begin, length, stall) in (1_000..1_016).flat_map(|b| (3..=8).flat_map(move |l| [(b, l, 3.0), (b, l, 600.0)])) {
                let mut a = Adaptive::new(2, 3);
                let log =
                    simulate(&mut a, 10_000, |tier, f| t(if (begin..begin + length).contains(&f) { stall } else { costs[tier as usize] }));
                let what = format!("tier 2 at {tier_2} T, {length} frames of {stall} T from {begin}: {log:?}");
                assert_eq!((log.ups.len(), log.downs.len()), (length as usize / 3, length as usize / 3), "{what}");
                assert_eq!(a.tier(), 2, "{what}");
                let away = log.ups.last().unwrap() - log.downs[0];
                // One tier: 16 frames to learn the ratio, 480 that fit. Two
                // tiers: tier 1 was seen during the stall only, so its ratio
                // to tier 2 is doubtful.
                assert!(away <= if length < 6 { WATCH_FRAMES + FIT_FRAMES } else { 2_000 }, "away for {away} frames, {what}");
            }
        }
    }

    #[test]
    fn stalls_in_a_noisy_load_cost_seconds() {
        // The same with every frame time off by up to 10 %, and three frames
        // of stall about every 5000. The controller before was away from the
        // first one on: 1 to 19 % of the frames at tier 2, now 88 to 96 %.
        for (seed, costs) in (1..=8).flat_map(|seed| engine_costs(0.9).map(|costs| (seed, costs))) {
            let (mut rng, mut stall) = (Rng(seed), 0u32);
            let log = simulate(&mut Adaptive::new(2, 3), 100_000, |tier, _| {
                if stall == 0 && rng.unit() < 1.0 / 5_000.0 {
                    stall = 3;
                }
                let more = if stall > 0 { 3.0 } else { 0.0 };
                stall = stall.saturating_sub(1);
                t(costs[tier as usize] * (0.9 + 0.2 * rng.unit()) + more)
            });
            assert!(log.frames_at[2] >= 80_000, "seed {seed}: {:?}", log.frames_at);
        }
    }

    #[test]
    fn every_boundary_waits_on_its_own() {
        // The climb teaches both ratios, 1.27 and 1.24. Then the load grows
        // until no tier has headroom, and a stall costs both upper tiers. They
        // fit, and come back one after the other: 480 frames each.
        let mut a = Adaptive::new(0, 2);
        let log = simulate(&mut a, 3_000, |tier, f| match f {
            0..300 => t([0.44, 0.56, 0.70][tier as usize]),
            300..306 => t(5.0),
            _ => t([0.605, 0.77, 0.957][tier as usize]),
        });
        assert_eq!((&log.ups[..2], &log.downs[..]), (&[29, 59][..], &[302, 305][..]));
        assert_eq!(log.ups[2..], [305 + FIT_FRAMES, 305 + 2 * FIT_FRAMES]);
    }

    #[test]
    fn a_load_that_jumps_is_not_taken_for_a_stall() {
        // Tier 2 takes 1.55 times what tier 1 takes, which the step up to it
        // has taught. Then the scene becomes 1.45 times heavier. The fastest
        // frames of tier 2 are still from the light scene; compared with the
        // heavy frames of tier 1 they would say that tier 2 costs no more.
        let mut a = Adaptive::new(1, 2);
        let log = simulate(&mut a, 10_000, |tier, f| t([0.4, 0.58, 0.9][tier as usize] * if f < 1_000 { 1.0 } else { 1.45 }));
        assert_eq!((log.ups, log.downs), (vec![29], vec![1_002]), "tier 2 takes 1.3 T now: no further try");
    }

    #[test]
    fn a_ratio_that_was_right_for_another_scene_heals() {
        // From orbit tier 3 costs 2.3 times as much as tier 2, on the ground
        // 1.24 times. Tier 2 costs the same in both: nothing but a try can
        // tell. The doubt grows until there is one.
        let mut a = Adaptive::new(2, 3);
        let log = simulate(&mut a, 60_000, |tier, f| {
            t(if f < 30_000 { [0.35, 0.50, 0.75, 1.70] } else { [0.55, 0.62, 0.75, 0.93] }[tier as usize])
        });
        assert_eq!(a.tier(), 3);
        assert_eq!((log.ups.len(), log.downs.len()), (2, 1), "one try fails in orbit, one succeeds on the ground");
        assert!(log.ups[1] - log.downs[0] < 17_000, "{log:?}");
    }

    #[test]
    fn no_tier_is_lost_for_good_whatever_was_learnt() {
        // The worst there is to know: full back-off, and the largest ratio.
        for (load, limit) in [(0.5, 1_931), (0.7, 17_400), (0.8, 22_800), (0.9, 30_900)] {
            let mut a = fully_backed_off(1);
            assert_eq!(a.extra[0], percent(MAX_EXTRA));
            let log = simulate(&mut a, 40_000, |_, _| t(load));
            assert_eq!((log.ups.len(), log.downs.len()), (1, 0));
            assert!(log.ups[0] < limit && log.ups[0] > limit * 9 / 10, "{load} T: next try after {} frames", log.ups[0] + 1);
        }
        // And whatever came before: random loads, then 0.9 T.
        let mut rng = Rng(3);
        for _ in 0..100 {
            let mut a = Adaptive::new((rng.unit() * 4.0) as u8, 3);
            let (mut left, mut load) = (0, 0.0);
            simulate(&mut a, 20_000, |_, _| {
                if left == 0 {
                    left = (4.0 * 1_000f64.powf(rng.unit())) as u32;
                    load = [0.0, 0.3, 0.55, 0.7, 0.95, 1.05, 1.3, 9.0][(rng.unit() * 8.0) as usize];
                }
                left -= 1;
                t(load)
            });
            let log = simulate(&mut a, 3 * 30_900, |_, _| t(0.9));
            assert_eq!((a.tier(), log.downs.len()), (3, 0), "{log:?}");
        }
    }

    #[test]
    fn a_governor_that_keeps_every_tier_busy_delays_but_does_not_stop() {
        // Second review, finding 7: every other frame the GPU picks the lowest
        // clock (in eighths, from a quarter up) that keeps it at most 80 %
        // busy. So all tiers take about 0.8 T and there is never headroom. At
        // full clock even tier 3 takes 0.55 T. The controller before: tier 1.
        let (mut clock, mut work) = (1.0f64, 0.0f64);
        let mut a = Adaptive::new(0, 3);
        let log = simulate(&mut a, 60_000, |tier, f| {
            let full_clock = [0.10, 0.18, 0.30, 0.55][tier as usize];
            let time = full_clock / clock;
            work += full_clock;
            if f % 2 == 1 {
                clock = ((work / 2.0 / 0.8 * 8.0).ceil() / 8.0).clamp(0.25, 1.0);
                work = 0.0;
            }
            t(time)
        });
        assert_eq!((a.tier(), log.ups.len(), log.downs.len()), (3, 3, 0), "{log:?}");
    }

    #[test]
    fn a_tier_that_never_fits_is_tried_less_and_less() {
        // Tier 3 takes 1.27 T where tier 2 takes 0.55 T. (It did. Now it is 0.96 T, and fits.) Six tries, then one
        // every 4786 frames; the controller before made one every 1923.
        let mut a = Adaptive::new(2, 3);
        let log = simulate(&mut a, 100_000, |tier, _| t(engine_costs(0.55)[0][tier as usize]));
        assert_eq!(log.ups[..6], [29, 92, 215, 458, 941, 1_904]);
        assert!(log.ups[5..].windows(2).all(|w| w[1] - w[0] > 4_500), "{:?}", log.ups);
        assert_eq!(log.ups.len(), 26);
    }

    #[test]
    fn a_tier_above_a_load_in_the_dead_band_is_tried_only_when_it_may_fit() {
        // Tier 1 at 0.7 T, tier 2 at 1.03 T or 1.62 T: a ratio of 1.47 needs
        // little doubt to be tried, one of 2.32 a lot. The first try, before
        // anything is known, comes after three minutes at 60 fps.
        for (ratio, tries, apart) in [(1.47, 1, 0), (2.32, 7, 11_000)] {
            let mut a = Adaptive::new(1, 2);
            let log = simulate(&mut a, 100_000, |tier, _| t([0.5, 0.7, 0.7 * ratio][tier as usize]));
            assert!((10_000..17_400).contains(&log.ups[0]), "{log:?}");
            assert_eq!(log.ups.len(), tries, "{log:?}");
            assert!(log.ups.windows(2).all(|w| w[1] - w[0] > apart), "{log:?}");
        }
    }

    #[test]
    fn a_tier_that_misses_every_other_frame_is_left() {
        // Second review, finding 5: the average is fine, half the frames are
        // late, and the first controllers never moved.
        for (fast, slow) in [(0.2, 1.75), (0.4, 1.7), (0.6, 1.5), (0.7, 1.45)] {
            let mut a = Adaptive::new(3, 3);
            let log = simulate(&mut a, 10_000, |_, f| t(if f % 2 == 0 { fast } else { slow }));
            assert_eq!((log.ups, log.downs), (vec![], vec![119, 239, 359]), "{fast} T and {slow} T");
        }
        // One frame in three, too. One in four is where it ends.
        let judder = |period: u32| {
            let mut a = Adaptive::new(3, 3);
            let log = simulate(&mut a, 10_000, |_, f| t(if f % period == 0 { 1.6 } else { 0.5 }));
            log.downs.first().copied()
        };
        assert_eq!([3, 4].map(judder), [Some(351), None]);
    }

    #[test]
    fn a_tier_that_judders_is_known_not_to_fit() {
        // Every other frame of tier 2 is late, the rest are faster than those
        // of tier 1. Its fastest frames say that it fits. It does not.
        let mut a = Adaptive::new(2, 2);
        let log = simulate(&mut a, 100_000, |tier, f| t(if tier < 2 { 0.7 } else { [0.4, 1.7][f as usize % 2] }));
        assert!(log.ups[0] - log.downs[0] > 3_000, "{log:?}");
        assert!(log.ups.len() <= 22 && log.frames_at[2] < 2_700, "{log:?}");
    }

    #[test]
    fn late_samples_of_another_tier_are_ignored() {
        // Second review, finding 3: two frames of lag and a slow first frame
        // of the new tier are free alone, but together cost an extra tier.
        // (`drawn_at` says what each sample measured.)
        for costs in [[0.3, 0.5, 0.9, 1.6], [0.44, 0.65, 0.95, 2.2]] {
            for lag in 0..=8 {
                let mut in_flight = vec![(3, costs[3]); lag];
                let mut compiled = [false, false, false, true];
                let mut a = Adaptive::new(3, 3);
                let mut tiers = vec![3];
                for _ in 0..5_000 {
                    let tier = a.tier();
                    let compile = if std::mem::replace(&mut compiled[tier as usize], true) { 0.0 } else { 7.2 };
                    in_flight.push((tier, costs[tier as usize] + compile));
                    let (drawn_at, time) = in_flight.remove(0);
                    let next = a.update_drawn_at(drawn_at, t(time), TARGET);
                    if next != tier {
                        tiers.push(next);
                    }
                }
                assert_eq!(tiers, [3, 2], "{costs:?}, {lag} frames late");
            }
        }
        // An ignored sample leaves no trace at all.
        let mut a = Adaptive::new(1, 3);
        a.update(t(0.9), TARGET);
        let before = a;
        assert_eq!([0, 2, 3, 255].map(|other| a.update_drawn_at(other, u64::MAX, TARGET)), [1; 4]);
        assert_eq!(a, before);
    }

    #[test]
    fn the_first_tier_is_no_failed_step_up() {
        // The initial tier was never entered from below, so leaving it at once
        // raises no back-off: not on the boundary below it, nor on the next.
        for tiers in 1..=2u8 {
            let mut a = Adaptive::new(tiers, tiers);
            let log = simulate(&mut a, 3 * tiers as u32, |_, _| t(2.0));
            assert_eq!((a.tier(), log.downs.len()), (0, tiers as usize));
            assert_eq!(a.backoff[..2], [0, 0]);
            let log = simulate(&mut a, 200, |_, _| t(0.4));
            assert_eq!(log.ups, [29, 59][..tiers as usize], "started at tier {tiers}");
        }
    }

    #[test]
    fn the_best_adversary_stays_within_the_bound() {
        // Dynamic programming over every schedule of "wait below, hold above":
        // `best[b][n]` is the most crossings in n frames from tier 0 with
        // back-off b. A tier can be left after 3 frames at the earliest, which
        // costs a level, or after 1920 k, which earns k. Anything in between is
        // a waste of frames.
        const N: usize = 100_000;
        let holds = |b: usize| std::iter::once((3, (b + 1).min(6))).chain((1..=b).map(move |k| (1_920 * k, b - k)));
        let mut best = vec![[0u32; 7]; N + 1];
        for n in 0..=N {
            for b in 0..7 {
                let Some(left) = n.checked_sub(30 << b) else { continue };
                let then = |(hold, next): (usize, usize)| left.checked_sub(hold).map_or(1, |n| 2 + best[n][next]);
                best[n][b] = holds(b).map(then).max().unwrap_or(0);
            }
        }
        // From the initial tier, which costs nothing to leave.
        let predicted = 1 + best[N - 3][0];

        // Play the best schedule against the controller.
        let mut a = Adaptive::new(1, 1);
        let (mut b, mut n, mut hold, mut since, mut crossings) = (0, N - 3, 3, 0, 0);
        for f in 1..=N {
            let tier = a.tier();
            since += 1;
            let next = a.update(if tier == 1 && since + 3 > hold { u64::MAX } else { 0 }, TARGET);
            if next == tier {
                continue;
            }
            crossings += 1;
            assert!(crossings <= 15 + f as u32 / 480, "{crossings} crossings in {f} frames");
            if next == 1 {
                n -= 30 << b;
                let value = |(h, to): (usize, usize)| n.checked_sub(h).map_or(1, |n| 2 + best[n][to]);
                (hold, b) = holds(b).max_by_key(|h| value(*h)).unwrap_or((3, b));
                n = n.saturating_sub(hold);
            }
            since = 0;
        }
        assert_eq!((crossings, predicted), (207, 207), "the bound is 223");
    }

    #[test]
    fn tier_changes_are_bounded_whatever_the_ratios_say() {
        // Loads that differ from tier to tier and change at random, so that
        // the ratios learnt are wrong most of the time; every other load
        // judders. Each boundary alone must stay within its bound.
        let mut rng = Rng(11);
        let mut by_fit = 0;
        for _ in 0..200 {
            let mut a = Adaptive::new((rng.unit() * 4.0) as u8, 3);
            let (mut crossings, mut left, mut costs, mut slow) = ([0u32; 3], 0, [0.0f64; 4], 0.0);
            for n in 1..=30_000u32 {
                if left == 0 {
                    left = (4.0 * 1_000f64.powf(rng.unit())) as u32;
                    costs = [0.0; 4].map(|_| [0.0, 0.3, 0.55, 0.7, 0.8, 0.9, 1.2, 9.0][(rng.unit() * 8.0) as usize]);
                    slow = [0.0, 1.5][(rng.unit() * 2.0) as usize];
                }
                left -= 1;
                let (tier, headroom) = (a.tier(), a.under);
                let next = a.update(t(costs[tier as usize].max(if n % 2 == 0 { slow } else { 0.0 })), TARGET);
                if next != tier {
                    crossings[next.min(tier) as usize] += 1;
                    by_fit += (next > tier && headroom < UNDER_FRAMES - 1) as u32;
                }
                assert!(crossings.iter().all(|c| *c <= 15 + n / 480), "{crossings:?} in {n} frames");
            }
        }
        assert!(by_fit > 50, "only {by_fit} steps up without headroom: the test tests nothing");
    }

    #[test]
    fn a_ratio_stays_within_its_bounds_for_any_input() {
        let extremes = [0, 1, 2, 3, TARGET, u64::MAX / 2, u64::MAX - 1, u64::MAX];
        let mut rng = Rng(13);
        let mut pick = || extremes[(rng.unit() * extremes.len() as f64) as usize];
        let mut a = Adaptive::new(1, 3);
        let mut learnt = 0;
        for _ in 0..200_000 {
            // Long enough at one load for every rule to act now and then.
            let (frame, target) = (pick(), pick());
            for _ in 0..40 {
                a.update(frame, target);
                assert!((0.0..=MAX_EXTRA).contains(&a.extra_now) && a.extra.iter().all(|e| *e <= percent(MAX_EXTRA)));
                learnt += (a.lesson == Lesson::Learnt) as u32;
            }
        }
        assert!(learnt > 1_000_000);
        // Doubt never ends, and never passes 1.
        let mut a = Adaptive::new(0, 1);
        simulate(&mut a, 10_000_000, |_, _| t(1.05));
        assert_eq!((a.tier(), a.fits), (0, 0));
        assert!(a.extra_now >= 0.0 && a.extra_now < 1.0e-9);
    }
}
