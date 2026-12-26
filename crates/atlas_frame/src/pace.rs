//! What gives way in flight where the GPU is not quick enough: first the quality of the sky, and then the number of
//! pixels that the world is drawn with (`docs/parts/pace.md`). Pure logic.
//!
//! It learns one number: how much the GPU does in a second. From that follows how large the next picture's world may
//! be, so that the GPU is as full as the rule that sets its clock wants it: any less, and that takes the clock down,
//! and nobody ever sees that there is room for more. The tiers are changed by [`Adaptive`], as it is. It hears no time, but
//! one of three verdicts, so what it promises about how seldom something changes holds here as well.
//!
//! A GPU that says how long it took is believed. Pictures come late for other reasons as well: somebody else keeps the processor busy, or the
//! display is slower than it was said to be. So lost time says something about pixels only where the GPU says nothing, and there it is no
//! more than a guess that is tried and may fail.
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

/// When a picture was asked for: [`Pace::asked`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Asked {
    /// The number of the rest before it, and whether it is the first one after that.
    rest: u32,
    first: bool,
    /// Seconds until the one after it was due.
    time: f64,
}

/// What became of a picture that was drawn while something moved.
#[derive(Clone, Copy, Debug)]
pub struct Drawn {
    pub choice: Choice,
    pub asked: Asked,
    /// What the next picture of each tier costs, as [`Pace::next`] was told for this one.
    pub prices: [f32; TIERS],
    /// How many nanoseconds the GPU says that it worked on it. (Some say 0 of every picture. That is no time.)
    pub gpu_says: Option<u64>,
    /// How long the program did, with all that it does between two pictures but wait for the GPU and the display.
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
/// Where even the fewest pixels are too many that is tried in another way ([`Pace::fills_two`]). It is not done again for so many seconds, and for twice as many
/// each time that it was of no use, up to the most.
const TWO_AGAIN: f64 = 4.0;
const TWO_AGAIN_MOST: f64 = 64.0;

/// Pictures over which lost time is counted, and how much of their time that may be before it means something.
const WINDOW: u32 = 32;
const LOST: f64 = 0.08;
/// So many of them take the same whole number of refreshes, up to the most that is looked for, if the display is slower than it was said to
/// be. After so many seconds that is found out anew.
const STEADY: u32 = 26;
const SLOWEST: usize = 5;
const PAUSES: f64 = 0.95;
const MINUTE: f64 = 60.0;
/// If with the fewest pixels more than this part is lost of what was before, pixels are not the reason. Then nothing follows from lost time for
/// so many seconds, and the next time for twice as many, up to the most.
const STILL_LOST: f64 = 0.5;
const DEAF: f64 = 8.0;
const DEAF_MOST: f64 = 64.0;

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
    /// The one that it began with, and the best that there is.
    first: u8,
    best: u8,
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
    /// What the last picture was asked for with.
    asked: Asked,
    /// What it did last, and not over some time, said how large the last picture was.
    held_down: bool,
    /// How much it is believed to do in a second if it has to, and since when that is tried.
    most: f64,
    tried: Option<f64>,
    /// Since when it has as much to do as fills two refreshes, from when on that may be tried again, and how many seconds it waits if that is of no use.
    two: Option<f64>,
    two_after: f64,
    two_wait: f64,
    last: f64,
    woke: f64,
    fits_since: f64,
    lost: Lost,
}

/// The second signal: pictures that come late although the GPU says that it had enough time, or says none. It says no times then, or the display
/// is slower than it was said to be, or something else held the program up.
#[derive(Clone, Debug)]
struct Lost {
    /// There has been a time that is one. Then the GPU is believed, and only the display may be another one.
    timed: bool,
    /// So many refreshes, as they were said to be, this display takes for a picture, and until when that is believed.
    refreshes: f64,
    refreshes_until: f64,
    /// The time that the last picture had, in seconds.
    before: f64,
    /// Of the pictures of late: how many, how much of their time was lost and not by the program, for how many refreshes the GPU was busy, how
    /// many took 1, 2 and more of them and how long these took together, and how many went by with all of them.
    seen: u32,
    lost: f64,
    busy: f64,
    took: [(u32, f64); SLOWEST],
    passed: f64,
    /// Seconds that the last three took the GPU.
    lately: [f64; 3],
    /// Without times: since when none has been lost, and how much was before pixels were taken away.
    clean_since: f64,
    at_first: f64,
    /// Until when nothing follows from it, and for how long the next time.
    deaf_until: f64,
    deaf: f64,
}

impl Pace {
    /// It begins with this tier and in all pixels, for of this GPU nobody knows anything yet.
    pub fn new(first: u8, last: u8) -> Self {
        let last = last.min(TIERS as u8 - 1);
        Self {
            chosen: Adaptive::new(first.min(last), last),
            tier: first.min(last),
            first: first.min(last),
            best: last,
            scale: 0.0,
            time: 1.0 / 60.0,
            prices: [1.0; TIERS],
            speed: 0.0,
            steady: 0.0,
            cold: 0.0,
            slower: 0,
            asked: Asked::default(),
            held_down: true,
            most: f64::INFINITY,
            tried: None,
            two: None,
            two_after: 0.0,
            two_wait: TWO_AGAIN,
            last: f64::NEG_INFINITY,
            woke: 0.0,
            fits_since: 0.0,
            lost: Lost {
                timed: false,
                refreshes: 1.0,
                refreshes_until: 0.0,
                before: 0.0,
                seen: 0,
                lost: 0.0,
                busy: 0.0,
                took: [(0, 0.0); SLOWEST],
                passed: 0.0,
                lately: [0.0; 3],
                clean_since: 0.0,
                at_first: 0.0,
                deaf_until: 0.0,
                deaf: DEAF,
            },
        }
    }

    /// How the next picture is drawn, while something moves. `now` is in seconds. `time` is how many there are until the one after it
    /// is due, and `prices` what a pixel costs at each tier: only how much more one costs than another matters. If somebody has said
    /// which tier it is to be, it is `only` that.
    pub fn next(&mut self, now: f64, time: f64, prices: [f32; TIERS], only: Option<u8>) -> Choice {
        // (The rate that is said goes with the picture. How many refreshes this display needs is known a moment later than it changes.)
        (self.time, self.prices) = (time * self.lost.refreshes, prices.map(f64::from));
        let wakes = now - self.last > SLEEP;
        self.asked = Asked { rest: self.asked.rest.wrapping_add(u32::from(wakes)), first: wakes, time };
        if wakes {
            // (What it does right after a rest it does later as well. What that is nobody knows before the first one.)
            self.speed = if self.cold > 0.0 { self.cold } else { self.speed };
            (self.steady, self.slower) = (self.steady.max(self.speed), 0);
            (self.scale, self.woke) = (0.0, now);
            (self.most, self.tried, self.two) = (f64::INFINITY, None, None);
        }
        let passed = (now - self.last).clamp(0.0, 0.1);
        self.last = now;
        self.most *= 1.0 + FORGETS * passed;
        if self.goes_by_steps() {
            self.without_times(now);
            let step = self.step();
            return Choice { tier: only.unwrap_or(step.tier), ..step };
        }
        if self.speed == 0.0 {
            return Choice { scale: 1.0, tier: only.unwrap_or(self.tier) };
        }
        if only.is_none() {
            self.choose_tier(now);
        }
        let tier = only.map_or(self.tier, |tier| tier.min(TIERS as u8 - 1));
        if self.fills_two(now, tier) {
            // (It glides there as well. What is tried begins when it has that much to do.)
            let two = self.fits(tier, 2.0 * PUSH * self.steady.min(self.speed)).clamp(f64::from(SMALLEST), ALMOST_ALL);
            self.scale = if two < 0.98 * self.scale { two.max(FALL * self.scale) } else { ((2.0 - FALL) * self.scale).min(two) };
            if self.scale < 0.98 * two {
                self.two = Some(now);
            }
            return Choice { scale: self.scale as f32, tier };
        }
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

    /// When the picture was asked for that [`next`](Self::next) has just chosen. It goes back with [`Drawn`].
    pub fn asked(&self) -> Asked {
        self.asked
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

    /// If even the fewest pixels take a little more than a refresh, every other picture takes two. So the GPU has pauses, and the rule that sets its clock
    /// leaves that where it is: with a higher one it might do far more, and nobody would ever see it. A push as above is not enough, for
    /// the fewest pixels are more to do than that already. So for a moment it gets as many as fill two refreshes. If the fewest do not fit after that
    /// either, it is done again later, and less and less often.
    fn fills_two(&mut self, now: f64, tier: u8) -> bool {
        let smallest = f64::from(SMALLEST);
        let too_slow = |part: f64| self.fits(tier, part * self.steady) < smallest;
        match self.two {
            Some(_) if !too_slow(GOAL) => (self.two, self.two_after, self.two_wait) = (None, now + TWO_AGAIN, TWO_AGAIN),
            Some(began) if now - began > TRIAL => {
                (self.two, self.two_after) = (None, now + self.two_wait);
                self.two_wait = (2.0 * self.two_wait).min(TWO_AGAIN_MOST);
            }
            // (Only once the world is as small as it gets. Before that it helps to make it smaller.)
            None if too_slow(PUSH) && self.scale > 0.0 && self.scale < SLACK * smallest && now >= self.two_after => self.two = Some(now),
            _ => {}
        }
        self.two.is_some()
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
            // (The scale stays, whichever way it goes: it glides to what fits now.)
            (self.tier, self.fits_since) = (to, now);
        }
        changed
    }

    /// A GPU that says no times is judged by lost time alone. What would be a better tier is a larger scale then ([`step`](Self::step)). That
    /// fewer pixels help is a guess, which may turn out to be wrong ([`Lost::look`]).
    fn without_times(&mut self, now: f64) {
        let clean = now - self.lost.clean_since;
        let verdict = if clean <= 0.0 {
            TOO_LONG
        } else if clean > 4.0 {
            NEXT_WOULD_FIT
        } else {
            STAY
        };
        let before = self.tier;
        if self.change_to(now, verdict) {
            self.lost.clean_since = now + 1.0e-3;
            self.lost.begin_anew();
            if self.tier > before {
                // (Fewer pixels have helped. So the next time that is believed as soon as the first.)
                self.lost.deaf = DEAF;
            }
            if self.tier == TIERS as u8 - 1 {
                self.lost.at_first = 0.0;
            }
        }
    }

    /// What it draws then: as at the beginning, until that is late.
    fn step(&self) -> Choice {
        let scale = [SMALLEST, 0.7, 0.85, 1.0][usize::from(self.tier)];
        Choice { scale, tier: if scale < 1.0 { 0 } else { self.first } }
    }

    /// What became of a picture that [`next`](Self::next) chose, as soon as that is known. `now` is by the same clock. True if it was late
    /// though the GPU says that it was quick enough, and the program was: something here is not as it is said to be, or somebody else was busy.
    pub fn drawn(&mut self, now: f64, drawn: &Drawn) -> bool {
        // (The very first picture may wait for much that no other waits for, of which nobody hears.)
        if drawn.made_a_program || drawn.asked == (Asked { rest: 1, first: true, ..drawn.asked }) {
            return false;
        }
        let seconds = |ns: u64| ns as f64 * 1.0e-9;
        let gpu = drawn.gpu_says.filter(|ns| *ns > 0).map(seconds);
        if gpu.is_some() && self.goes_by_steps() {
            (self.tier, self.chosen) = (self.first, Adaptive::new(self.first, self.best)); // it says times after all
        }
        self.lost.timed |= gpu.is_some();
        let mut late = false;
        if let Some(interval) = drawn.interval_ns.map(seconds).filter(|interval| *interval < 0.5) {
            late = self.lost.look(drawn.asked.time, gpu, interval, seconds(drawn.cpu_ns));
            // (Or just about. Without times there are steps, and the scale stays 0.)
            let fewest = self.tier == 0 && self.scale <= 1.1 * f64::from(SMALLEST);
            if self.lost.seen >= WINDOW && self.lost.judge(now, fewest) {
                self.tier = TIERS as u8 - 1;
                self.chosen = Adaptive::new(self.tier, self.tier);
            }
        }
        let Some(gpu) = gpu else { return false };
        let scale = f64::from(drawn.choice.scale);
        let work = scale * scale * f64::from(drawn.prices[usize::from(drawn.choice.tier).min(TIERS - 1)]);
        let speed = work / gpu;
        // What the first picture after a rest took says what the next first one will, whenever that is known: after a short movement the
        // next rest may be over by then. (Slower is believed at once, for else the next ones are late again.)
        if drawn.asked.first {
            self.cold = if self.cold == 0.0 || speed < self.cold { speed } else { 0.5 * (self.cold + speed) };
        }
        // And what one from before the last rest took says nothing of the GPU as it is now: its clock was another one.
        if drawn.asked.rest != self.asked.rest {
            return late;
        }
        if self.speed == 0.0 {
            (self.speed, self.steady) = (speed, speed);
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
        late
    }

    /// The tier that it chose last.
    pub fn tier(&self) -> u8 {
        if self.goes_by_steps() { self.step().tier } else { self.tier }
    }

    /// The GPU has said no times for a while. Then `tier` is not one, but the step of [`without_times`](Self::without_times).
    fn goes_by_steps(&self) -> bool {
        !self.lost.timed && self.lost.clean_since != 0.0
    }
}

impl Lost {
    fn begin_anew(&mut self) {
        (self.seen, self.lost, self.busy, self.took, self.passed) = (0, 0.0, 0.0, [(0, 0.0); SLOWEST], 0.0);
    }

    /// `time` is how long the display was said to show the picture, `interval` how long it was from the one before, and `cpu` how long the
    /// program took. True if it was late, and neither the GPU nor the program is why.
    fn look(&mut self, time: f64, gpu: Option<f64>, interval: f64, cpu: f64) -> bool {
        // (Where a display has just become quicker, this one still waited for it as it was.)
        let said = time.max(core::mem::replace(&mut self.before, time));
        let due = self.refreshes * said;
        self.seen += 1;
        self.passed += interval / said;
        // Each waits for those before it.
        self.lately = [self.lately[1], self.lately[2], gpu.unwrap_or(0.0)];
        let gpu = self.lately.iter().fold(0.0, |most: f64, gpu| most.max(*gpu));
        if cpu > 0.5 * due {
            return false;
        }
        self.lost += interval / due - 1.0;
        self.busy += self.lately[2] / said;
        if let Some((pictures, took)) = self.took.get_mut((interval / said - 0.5) as usize) {
            (*pictures, *took) = (*pictures + 1, *took + interval / said);
        }
        interval > 1.5 * said && gpu < 0.97 * said
    }

    /// The number of refreshes, more than one, that nearly all of the pictures took. (One is handed over a little sooner or later than the display
    /// takes it, so it is their mean that has to be a whole number.)
    fn steady(&self) -> Option<f64> {
        let took = (2..).zip(&self.took[1..]).find(|(_, (pictures, _))| *pictures >= STEADY);
        let (refreshes, whole) = took.map(|(whole, (pictures, sum))| (sum / f64::from(*pictures), f64::from(whole)))?;
        ((refreshes / whole - 1.0).abs() < 0.04).then_some(whole)
    }

    /// What follows from so many pictures. `fewest` says that no fewer pixels can be drawn. True if a GPU without times is to get all of them:
    /// it has said none yet, and nobody knows anything of it, or fewer have not helped.
    fn judge(&mut self, now: f64, fewest: bool) -> bool {
        let begins = self.clean_since == 0.0;
        let late = !self.timed && self.lost > f64::from(WINDOW) * LOST && now >= self.deaf_until;
        let not_for_pixels = late && fewest && !begins && self.lost > STILL_LOST * self.at_first;
        let has_pauses = |refreshes: f64| self.busy < PAUSES * f64::from(self.seen) * refreshes;
        if self.refreshes > 1.0 {
            // (With so much time the GPU has as much to do. So it may be that nobody sees that the display has become quicker, or always was.
            // On this one that many go by for each picture at the least.)
            if self.passed < (self.refreshes - 0.25) * f64::from(self.seen) || now >= self.refreshes_until {
                self.refreshes = 1.0;
            }
        } else if let Some(refreshes) = self.steady() {
            // A display that takes so many refreshes for each picture, whatever is in it. Or a GPU that takes as long. It is not the GPU if that would
            // have been done after the first. And if it takes as many for the fewest pixels, and has a pause in each, it may as well have more to do:
            // on a slower display its clock goes down until it is nearly always busy.
            if if self.timed { has_pauses(1.0) || (fewest && has_pauses(refreshes)) } else { not_for_pixels } {
                (self.refreshes, self.refreshes_until) = (refreshes, now + MINUTE);
            }
        }
        if not_for_pixels {
            (self.deaf_until, self.deaf) = (now + self.deaf, (2.0 * self.deaf).min(DEAF_MOST));
            (self.at_first, self.clean_since) = (0.0, now);
        } else if late {
            // Not clean before the next window is. Until then the tiers hear of it.
            self.at_first = self.at_first.max(self.lost);
            self.clean_since = f64::INFINITY;
        } else if begins || self.clean_since.is_infinite() {
            self.clean_since = now;
        }
        self.begin_anew();
        !self.timed && (begins || not_for_pixels)
    }
}

/// How many there were in the last minute, of whatever comes now and then. Times are in whole seconds, by any clock that never goes back.
#[derive(Clone, Debug)]
pub struct Minute([(u64, u32); 60]);

impl Default for Minute {
    fn default() -> Self {
        Self([(0, 0); 60])
    }
}

impl Minute {
    pub fn one_more(&mut self, now: u64) {
        let (second, times) = &mut self.0[(now % 60) as usize];
        (*second, *times) = (now, if *second == now { *times + 1 } else { 1 });
    }

    pub fn how_many(&self, now: u64) -> u32 {
        self.0.iter().filter(|(second, _)| now < second + 60).map(|(_, times)| times).sum()
    }
}
