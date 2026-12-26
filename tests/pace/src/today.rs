//! The loop of the program and its controller as they are today, on a computed phone: `interactive` in
//! crates/atlas_app/src/fly.rs, the waits in the engine's `render_surface`, and a display.
//!
//! What stands there is said again here. A test looks whether it still does.

use crate::flights::Flight;
use crate::phone::{Dice, Gpu, Phone};
use atlas_frame::adaptive::{Adaptive, Target};
use atlas_frame::queue::Queue;
use atlas_globe::MAX_TIER;

/// The share of the time until the next picture that the GPU may work on one, in flight.
pub const GPU_SHARE: f64 = 0.85;
/// Pictures that are on their way at most when another one is recorded.
pub const FRAMES_IN_FLIGHT: usize = 2;
/// So much earlier than it has to be a picture is with the GPU while something moves, in seconds.
pub const IN_TIME: f64 = 0.002;
/// An eighth of the longest that a phone waits for a picture: the longest that it waits before one.
pub const LONGEST_WAIT: f64 = 2.0 / 8.0;
/// So many pictures come after one until the display tells when it took it.
pub const TOLD_AFTER: usize = 4;
/// What the clock says when a flight begins, in nanoseconds. It has nothing to do with the display.
const CLOCK: u64 = 1_000_000_000_000;
/// Seconds without motion until the best picture is drawn.
pub const MOMENT: f64 = 0.3;
/// Seconds between two pictures of a view that rests. The sun has moved enough after 2.4 s, but the
/// loop sleeps for a second at a time.
pub const SUN_MOVED: f64 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picture {
    /// When the input was read that it shows.
    pub input: f64,
    pub tier: u8,
    /// Not at rest.
    pub moving: bool,
    /// It is the first after a rest: when the movement began.
    pub answers: Option<f64>,
    /// When the GPU was given it, the seconds in which it worked on it, and when it was done.
    pub given: f64,
    pub gpu: f64,
    pub done: f64,
    /// The number of the refresh at which the display took it. It is seen from the next one on.
    pub taken: u64,
}

/// A flight on a phone, picture by picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Flown {
    pub pictures: Vec<Picture>,
    /// Seconds: the flight, a refresh of the display, and how long the GPU was busy and how long
    /// slower than it could be because it was hot.
    pub seconds: f64,
    pub refresh: f64,
    pub busy: f64,
    pub throttled: f64,
}

/// What Android tells of a picture, beside when it was seen, if it was done and taken then: when it could have been seen, and how long
/// it would have waited then until it was taken. (`calculate` in its swapchain.cpp.)
pub fn as_android_tells(done: u64, taken: u64, seen: u64, refresh: u64) -> (u64, i64) {
    let (mut early, mut margin) = (seen, taken as i64 - done as i64);
    while margin > refresh as i64 && early - refresh > taken {
        (early, margin) = (early - refresh, margin - refresh as i64);
    }
    (early, margin)
}

/// The same seed gives the same flight, to the last bit, on every machine.
pub fn fly(flight: &Flight, phone: &Phone, seed: u64) -> Flown {
    let refresh = 1.0 / phone.hertz;
    let target = Target::from((GPU_SHARE * refresh * 1.0e9) as u64);
    let mut quality = Adaptive::new(phone.first_tier, MAX_TIER);
    let (mut gpu, mut dice, mut queue) = (Gpu::new(phone), Dice::new(seed), Queue::default());
    // Programs that have been made: for every tier one without the aurora and one with it. There are no
    // others on a phone, whatever comes into sight, neither in motion nor at rest.
    let mut made = [[false; 2]; MAX_TIER as usize + 1];
    let mut pictures: Vec<Picture> = Vec::new();
    let mut now = 0.0;
    // When the last picture was handed over: from then on it counts how long nothing has moved.
    let mut handed_over = 0.0;
    // While nothing moves: when the next picture is due, and when something moves again.
    let mut rest: Option<(f64, f64)> = None;
    while now < flight.seconds() {
        let seen = flight.at(now);
        let mut answers = None;
        if seen.moving {
            answers = rest.take().map(|(_, moves)| moves);
        } else if !pictures.is_empty() {
            let moves = flight.next_move(now);
            // Now the last picture in motion has been drawn, or the first one of all.
            let (due, _) = rest.unwrap_or((handed_over + MOMENT, moves));
            if now < due {
                rest = Some((due, moves));
                now = due.min(moves);
                continue;
            }
            rest = Some((now + SUN_MOVED, moves));
        }
        let input = now;
        let tier = if rest.is_none() { quality.tier() } else { MAX_TIER };
        let earlier = |n: usize| pictures.len().checked_sub(n).map(|i| pictures[i]);

        // The picture is built. Then the engine waits until its command buffer is free again,
        now = (now + phone.build).max(earlier(FRAMES_IN_FLIGHT).map_or(0.0, |p| p.done));
        let new_program = !std::mem::replace(&mut made[usize::from(tier)][usize::from(seen.aurora > 0)], true);
        if new_program {
            now += phone.program;
        }
        // and then for an image. The display gives one back when it takes the picture after it, and shows
        // it until the next refresh. So long the GPU has to wait as well.
        let gone = earlier(phone.images - 1).map_or(0, |p| p.taken + 1);
        now = now.max(gone.saturating_sub(1) as f64 * refresh) + phone.record;
        let given = now;
        let (began, done) = gpu.draw(now.max(gone as f64 * refresh), phone.work(&seen, tier, &mut dice));
        // Android accepts a picture only when the one before it is done.
        now = now.max(earlier(1).map_or(0.0, |p| p.done));
        handed_over = now;
        // Before the program looks at the input again it waits until the GPU is nearly done with this one: as long as the
        // one before took, less what it needs itself for the next, and a little. After the best picture it waits until
        // that is done, but never longer than a quarter of a second.
        let itself = phone.build + phone.record + if new_program { phone.program } else { 0.0 } + IN_TIME;
        let known = earlier(1).map_or(0.0, |p| p.gpu * phone.says);
        let enough = if rest.is_none() { known - itself } else { f64::INFINITY };
        // Nor does it look before the display has taken the one before: then no more than one finished picture waits. When
        // that is it reckons, in whole nanoseconds, by a clock that began long before the flight. If the display tells of an
        // earlier one it reckons on from there.
        let ns = |seconds: f64| (seconds * 1.0e9) as u64;
        let clock = |time: f64| ns(time) + CLOCK;
        let (number, a_refresh) = (queue.given(clock(given)), ns(refresh * phone.says_refresh));
        queue.shows(clock(input));
        if let (true, Some(p)) = (phone.tells, earlier(TOLD_AFTER)) {
            let (taken, seen) = (p.taken as f64 * refresh, (p.taken + 1) as f64 * refresh);
            if seen <= now {
                let (early, margin) = as_android_tells(clock(p.done), clock(taken), clock(seen), ns(refresh));
                queue.told(number - TOLD_AFTER as u32, clock(seen), early, margin, a_refresh);
            }
        }
        let before = earlier(1).map(|p| queue.done(number - 1, clock(now), ns(p.gpu * phone.says), a_refresh));
        now = now.max(done.min(now + f64::min(enough, LONGEST_WAIT)));
        now = now.max(before.map_or(0.0, |taken| (taken - CLOCK) as f64 / 1.0e9).min(now + LONGEST_WAIT));
        // The display takes one at a refresh, in order. (The billionth is for what is rounded off.)
        let taken = ((done / refresh - 1.0e-9).ceil() as u64).max(earlier(1).map_or(0, |p| p.taken + 1));

        // By now the time of the picture before last is known, whose command buffer this one used. (That it
        // took no time is not handed on by the engine: some GPUs say so of every picture.)
        if let (true, false, Some(timed)) = (seen.moving, new_program, earlier(FRAMES_IN_FLIGHT)) {
            let says = timed.gpu * phone.says;
            if says > 0.0 {
                let work = says.max(phone.build + phone.record);
                quality.update_drawn_at(timed.tier, (work * 1.0e9) as u64, target);
            }
        }
        pictures.push(Picture { input, tier, moving: seen.moving, answers, given, gpu: done - began, done, taken });
    }
    Flown { pictures, seconds: flight.seconds(), refresh, busy: gpu.busy, throttled: gpu.throttled }
}
