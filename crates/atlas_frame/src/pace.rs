//! What gives way in flight where the GPU is not quick enough: first the quality of the sky, and then the number of
//! pixels that the world is drawn with (`docs/parts/pace.md`). Pure logic.
//!
//! It learns one number: how much the GPU does in a second. From that follows how large the next picture's world may
//! be, so that the GPU is as full as the rule that sets its clock wants it: any less, and that takes the clock down,
//! and nobody ever sees that there is room for more. The tiers are changed by [`Adaptive`], as it is. It hears no time, but
//! one of three verdicts, so what it promises about how seldom something changes holds here as well.
//!
//! It allocates nothing, and the same times give the same choices.

use crate::adaptive::Adaptive;
use crate::scale::SMALLEST;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;

/// How a picture is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Choice {
    /// [`Frame::scale`](crate::Frame::scale).
    pub scale: f32,
    pub tier: u8,
}

/// What became of a picture that was drawn while something moved.
#[derive(Clone, Copy, Debug)]
pub struct Drawn {
    pub choice: Choice,
    /// What the next picture of each tier costs, as [`Pace::next`] was told for this one.
    pub prices: [f32; TIERS],
    /// How long the GPU says that it worked on it. (Some say 0 of every picture. That is no time.)
    pub gpu_ns: Option<u64>,
    /// How long the program did.
    pub cpu_ns: u64,
    /// From when the one before was handed over to when this one was. None, if that was before a rest.
    pub interval_ns: Option<u64>,
    /// A program for the GPU was made on the way. That happens once, and its times say nothing.
    pub made_a_program: bool,
}

/// How many tiers there are.
pub const TIERS: usize = 4;

/// The part of its time that a picture may take the GPU, by what that has done over some time. Linux' rule keeps a GPU 85 to 90 % busy.
/// With less here the clock goes down and the pictures get coarse, with more they come late.
const GOAL: f64 = 0.88;
/// And by what it did last, which is less while its clock is on its way up.
const MOST: f64 = 0.95;
/// A better tier is left when it does not fit at this scale any more. It is tried when it has fitted in all pixels for so many seconds, and
/// without waiting if so many times its work would fit: what comes and goes in a flight does not change that.
const TIER_LEAVES: f64 = 0.78;
const TIER_AFTER: f64 = 2.0;
const TIER_AT_ONCE: f64 = 2.0;
/// Seconds without a picture after which the clock of the GPU is low.
const SLEEP: f64 = 0.15;
/// Seconds after a rest in which no tier changes: the clock is still on its way up, and what a picture takes says little.
const AWAKE: f64 = 0.4;
/// How fast pixels come back: the logarithm of the scale, in a second. It is 0.4 % a picture at 60 pictures a second.
const RISE: f64 = 0.25;
/// And where the GPU has just become quicker.
const QUICK_RISE: f64 = 0.6;
/// So much of the scale stays at least from one picture to the next. With less a GPU that is only waking up would have the picture
/// coarse at once, and sharp again two pictures later.
const FALL: f64 = 0.94;
/// So much too small a scale may be before it grows.
const SLACK: f64 = 1.03;
/// The same two parts of its time where it is tried whether the clock comes up, for so many seconds. (Linux' rule takes the highest one at 90 %.)
const PUSH: f64 = 0.94;
const PUSH_MOST: f64 = 1.0;
const TRIAL: f64 = 0.3;
/// So long all pixels are drawn after a rest, too, if so much of the width and height fits.
const NEAR: f64 = 0.75;
/// The most that comes back by a push. It is drawn as [`LARGEST`](crate::scale::LARGEST).
const ALMOST_ALL: f64 = 0.99;
/// It is tried if the GPU has done so much more in a second. That is forgotten bit by bit, so much in a second: after ten seconds it is tried again.
const MORE: f64 = 1.1;
const FORGETS: f64 = 0.01;

/// Pictures over which lost time is counted, and how much of their time that may be before it means something.
const WINDOW: u32 = 32;
const LOST: f64 = 0.08;

/// What [`Adaptive`] hears instead of a time.
const TARGET: u64 = 1_000_000;
const TOO_LONG: u64 = 2 * TARGET;
const NEXT_WOULD_FIT: u64 = TARGET / 2;
/// Not exactly the target: with that its patience ends after half a minute.
const STAY: u64 = TARGET / 20 * 21;

/// See the module. Times are in seconds, by any clock that never goes back.
#[derive(Clone, Debug)]
pub struct Pace {
    chosen: Adaptive,
    tier: u8,
    /// The scale that fits, which may lie between the largest that is drawn and 1. 0: it is found anew.
    scale: f64,
    /// Seconds for a picture.
    time: f64,
    prices: [f64; TIERS],
    /// Pictures of tier 0 in all pixels that the GPU would do in a second: over a few pictures, over some more, and after a rest.
    speed: f64,
    steady: f64,
    cold: f64,
    /// Pictures in a row that were far slower than that.
    slower: u32,
    /// The next time is the first after a rest.
    first: bool,
    /// What it did last, and not over some time, said how large the last picture was.
    held_down: bool,
    /// How much it is believed to do in a second if it has to, and since when that is tried.
    most: f64,
    tried: Option<f64>,
    last: f64,
    woke: f64,
    fits_since: f64,
    lost: Lost,
}

/// The second signal: time that is lost although the GPU says that it had enough. Then its times are too short, or there are none.
#[derive(Clone, Debug)]
struct Lost {
    /// There has been a time that is one.
    timed: bool,
    /// By how much the GPU's times are too short: 1 is right.
    stretch: f64,
    /// Of the pictures of late: how many, how much of their time was lost for no reason, their intervals and the GPU's times.
    seen: u32,
    lost: f64,
    intervals: f64,
    busy: f64,
    /// The parts of their time that the last three took the GPU.
    lately: [f64; 3],
    /// Windows in a row that said so.
    wrong: u32,
    /// What it was when it was found last, and what it does not fall below any more.
    found: f64,
    floor: f64,
    /// It is not taken back before then, and how often it has been found.
    held: f64,
    doubts: u32,
    /// Without times: since when none has been lost.
    clean_since: f64,
}

impl Pace {
    /// It begins with this tier and in all pixels, for of this GPU nobody knows anything yet.
    pub fn new(first: u8, last: u8) -> Self {
        let last = last.min(TIERS as u8 - 1);
        Self {
            chosen: Adaptive::new(first.min(last), last),
            tier: first.min(last),
            scale: 0.0,
            time: 1.0 / 60.0,
            prices: [1.0; TIERS],
            speed: 0.0,
            steady: 0.0,
            cold: 0.0,
            slower: 0,
            first: true,
            held_down: true,
            most: f64::INFINITY,
            tried: None,
            last: f64::NEG_INFINITY,
            woke: 0.0,
            fits_since: 0.0,
            lost: Lost {
                timed: false,
                stretch: 1.0,
                seen: 0,
                lost: 0.0,
                intervals: 0.0,
                busy: 0.0,
                lately: [0.0; 3],
                wrong: 0,
                found: 1.0,
                floor: 1.0,
                held: 0.0,
                doubts: 0,
                clean_since: 0.0,
            },
        }
    }

    /// How the next picture is drawn, while something moves. `now` is in seconds. `time` is how many there are until the one after it
    /// is due, and `prices` what a pixel costs at each tier: only how much more one costs than another matters. If somebody has said
    /// which tier it is to be, it is `only` that.
    pub fn next(&mut self, now: f64, time: f64, prices: [f32; TIERS], only: Option<u8>) -> Choice {
        (self.time, self.prices) = (time, prices.map(f64::from));
        if now - self.last > SLEEP {
            self.speed = self.cold;
            (self.scale, self.first, self.woke) = (0.0, true, now);
            (self.most, self.tried) = (f64::INFINITY, None);
        }
        let passed = (now - self.last).clamp(0.0, 0.1);
        self.last = now;
        self.most *= 1.0 + FORGETS * passed;
        if !self.lost.timed && self.lost.clean_since != 0.0 {
            let choice = self.without_times(now);
            return Choice { tier: only.unwrap_or(choice.tier), ..choice };
        }
        if self.speed == 0.0 {
            return Choice { scale: 1.0, tier: only.unwrap_or(self.tier) };
        }
        if only.is_none() {
            self.choose_tier(now);
        }
        let tier = only.map_or(self.tier, |tier| tier.min(TIERS as u8 - 1));
        let pushes = self.pushes(now, tier);
        let (goal, most) = if pushes { (PUSH, PUSH_MOST) } else { (GOAL, MOST) };
        let by_steady = self.fits(tier, goal * self.steady);
        let by_speed = self.fits(tier, most * self.speed);
        let fit = by_steady.min(by_speed).clamp(f64::from(SMALLEST), 1.0);
        // (A picture at rest has all pixels. A clock that is on its way up may well do them, too, and then nothing changes.)
        let to = if now - self.woke < TRIAL && fit > NEAR {
            1.0
        } else if pushes && self.scale > 0.0 && self.scale < 1.0 {
            // (A push is a little more to do. From nine tenths, which is the next that is drawn, to all pixels it is a quarter more, and a moment
            // later that would have to be taken back: again and again, where just about all of them fit.)
            fit.min(ALMOST_ALL)
        } else {
            fit
        };
        if self.scale == 0.0 {
            self.scale = to;
        } else if to < 0.98 * self.scale {
            self.scale = to.max(FALL * self.scale);
        } else if self.held_down && by_speed > SLACK * self.scale {
            // (Quicker if the clock has gone up: before its rule takes it back.)
            self.scale = (self.scale * (QUICK_RISE * passed).exp()).min(to);
        } else if to > SLACK * self.scale || to == 1.0 {
            self.scale = (self.scale * (RISE * passed).exp()).min(to);
        }
        self.held_down = by_speed < by_steady;
        Choice { scale: self.scale as f32, tier }
    }

    /// The scale at which a picture of this tier is done in time by a GPU that does so much.
    fn fits(&self, tier: u8, speed: f64) -> f64 {
        (speed * self.time / self.prices[usize::from(tier)]).sqrt()
    }

    /// A GPU that has just enough to do keeps its clock, whichever that is: the rule that sets it is content, and nobody would ever see that
    /// there is a higher one. So where not all pixels fit it gets a little more to do for a moment. If it does no more in a second then, this
    /// is all there is, for a while.
    fn pushes(&mut self, now: f64, tier: u8) -> bool {
        if self.fits(tier, GOAL * self.steady) >= 1.0 || self.most < MORE * self.steady {
            self.tried = None;
        } else if now - *self.tried.get_or_insert(now) > TRIAL {
            (self.most, self.tried) = (self.steady, None);
        }
        self.tried.is_some()
    }

    fn choose_tier(&mut self, now: f64) {
        if now - self.woke < AWAKE {
            return;
        }
        let next = (self.tier + 1).min(TIERS as u8 - 1);
        let better = next > self.tier && self.fits(next, GOAL * self.steady) >= 1.0;
        if !better {
            self.fits_since = now;
        }
        let easy = self.fits(next, GOAL * self.steady / TIER_AT_ONCE) >= 1.0;
        let verdict = if self.tier > 0 && self.fits(self.tier, GOAL * self.steady) < TIER_LEAVES {
            TOO_LONG
        } else if better && (easy || now - self.fits_since >= TIER_AFTER) {
            NEXT_WOULD_FIT
        } else {
            STAY
        };
        self.change_to(now, verdict);
    }

    fn change_to(&mut self, now: f64, verdict: u64) -> bool {
        let to = self.chosen.update(verdict, TARGET);
        let changed = to != self.tier;
        if changed {
            // (A better one is there because it fits in all pixels. If not all are back yet, they go on coming back as they do.)
            self.scale = if to > self.tier { self.scale } else { 0.0 };
            (self.tier, self.fits_since) = (to, now);
        }
        changed
    }

    /// A GPU that says no times is judged by lost time alone. It keeps the lowest tier, and what would be a better one is a larger scale.
    fn without_times(&mut self, now: f64) -> Choice {
        let clean = now - self.lost.clean_since;
        let verdict = if clean <= 0.0 {
            TOO_LONG
        } else if clean > 4.0 {
            NEXT_WOULD_FIT
        } else {
            STAY
        };
        if self.change_to(now, verdict) {
            self.lost.clean_since = now + 1.0e-3;
            self.lost.begin_anew();
        }
        Choice { scale: [SMALLEST, 0.7, 0.85, 1.0][usize::from(self.tier)], tier: 0 }
    }

    /// What became of a picture that [`next`](Self::next) chose, as soon as that is known. `now` is by the same clock.
    pub fn drawn(&mut self, now: f64, drawn: &Drawn) {
        if drawn.made_a_program {
            return;
        }
        let seconds = |ns: u64| ns as f64 * 1.0e-9;
        let gpu = drawn.gpu_ns.filter(|ns| *ns > 0).map(seconds);
        self.lost.timed |= gpu.is_some();
        if let Some(interval) = drawn.interval_ns.map(seconds).filter(|interval| *interval < 0.5) {
            self.lost.look(now, self.time, gpu, interval, seconds(drawn.cpu_ns));
        }
        let Some(gpu) = gpu else { return };
        let scale = f64::from(drawn.choice.scale);
        let work = scale * scale * f64::from(drawn.prices[usize::from(drawn.choice.tier).min(TIERS - 1)]);
        let speed = work / (gpu * self.lost.stretch);
        if self.speed == 0.0 {
            (self.speed, self.steady, self.cold) = (speed, speed, speed);
        }
        if core::mem::take(&mut self.first) {
            self.cold += 0.5 * (speed - self.cold);
        }
        // Far quicker is another clock. Far slower may be that something came in between, but not twice in a row.
        self.slower = if speed < 0.8 * self.speed { self.slower + 1 } else { 0 };
        if speed > 1.25 * self.speed || self.slower >= 2 {
            (self.speed, self.steady, self.slower) = (speed, speed, 0);
        } else {
            let sample = speed.max(0.75 * self.speed);
            self.speed += 0.25 * (sample - self.speed);
            self.steady += 0.08 * (sample - self.steady);
        }
        self.most = self.most.max(self.steady);
    }

    /// The tier that it chose last.
    pub fn tier(&self) -> u8 {
        self.tier
    }
}

impl Lost {
    fn begin_anew(&mut self) {
        (self.seen, self.lost, self.intervals, self.busy) = (0, 0.0, 0.0, 0.0);
    }

    fn look(&mut self, now: f64, time: f64, gpu: Option<f64>, interval: f64, cpu: f64) {
        self.seen += 1;
        // It was lost for a reason if this picture or one of the two before took the GPU as long as it had.
        self.lately = [self.lately[1], self.lately[2], self.stretch * gpu.unwrap_or(0.0) / time];
        if self.lately.iter().all(|part| *part <= 0.97) {
            self.lost += interval / time - 1.0;
        }
        self.intervals += interval;
        self.busy += gpu.unwrap_or(0.0);
        if self.seen < WINDOW {
            return;
        }
        // (A program that was slow itself is a reason, too.)
        let late = self.lost > f64::from(WINDOW) * LOST && cpu < 0.5 * time;
        if late && !self.timed {
            // Not clean before the next window is. Until then the tiers hear of it.
            self.clean_since = f64::INFINITY;
        } else if self.clean_since.is_infinite() || self.clean_since == 0.0 {
            self.clean_since = now;
        }
        self.wrong = if late && self.stretch * self.busy < 0.95 * self.intervals { self.wrong + 1 } else { 0 };
        if self.timed && self.wrong >= 2 {
            let stretch = (0.97 * self.intervals / self.busy).clamp(self.stretch, 20.0);
            // The same error for the second time is no chance: a driver errs by the same factor all the time.
            if stretch < 1.25 * self.found && self.found < 1.25 * stretch {
                self.floor = 0.97 * stretch.min(self.found);
            }
            (self.stretch, self.found, self.wrong) = (stretch, stretch, 0);
            self.doubts = (self.doubts + 1).min(5);
            self.held = now + 4.0 * f64::from(1u32 << self.doubts);
        } else if self.lost < 0.03 * f64::from(WINDOW) && now > self.held {
            self.stretch = (0.96 * self.stretch).max(self.floor);
            if now > self.held + 20.0 {
                self.doubts = self.doubts.saturating_sub(1);
                self.held = now;
            }
        }
        self.begin_anew();
    }
}
