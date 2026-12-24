//! The loop of the program and its controller as they are today, on a computed phone: `interactive` in
//! crates/atlas_app/src/fly.rs, the waits in the engine's `render_surface`, and a display.
//!
//! What stands there is said again here. A test looks whether it still does.

use crate::flights::Flight;
use crate::phone::{Dice, Gpu, Phone};
use atlas_frame::adaptive::{Adaptive, Target};
use atlas_globe::MAX_TIER;

/// The share of the time until the next picture that the GPU may work on one, in flight.
pub const GPU_SHARE: f64 = 0.85;
/// Pictures that are on their way at most when another one is recorded.
pub const FRAMES_IN_FLIGHT: usize = 2;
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
    /// Seconds in which the GPU worked on it, and when it was done.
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

/// The same seed gives the same flight, to the last bit, on every machine.
pub fn fly(flight: &Flight, phone: &Phone, seed: u64) -> Flown {
    let refresh = 1.0 / phone.hertz;
    let target = Target::from((GPU_SHARE * refresh * 1.0e9) as u64);
    let mut quality = Adaptive::new(phone.first_tier, MAX_TIER);
    let (mut gpu, mut dice) = (Gpu::new(phone), Dice::new(seed));
    // Programs that have been made: for every tier one without the aurora and one with it. There are no
    // others on a phone, whatever comes into sight, neither in motion nor at rest.
    let mut made = [[false; 2]; MAX_TIER as usize + 1];
    let mut pictures: Vec<Picture> = Vec::new();
    let mut now = 0.0;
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
            let (due, _) = rest.unwrap_or((now + MOMENT, moves));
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
        let (began, done) = gpu.draw(now.max(gone as f64 * refresh), phone.work(&seen, tier, &mut dice));
        // Android accepts a picture only when the one before it is done.
        now = now.max(earlier(1).map_or(0.0, |p| p.done));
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
        pictures.push(Picture { input, tier, moving: seen.moving, answers, gpu: done - began, done, taken });
    }
    Flown { pictures, seconds: flight.seconds(), refresh, busy: gpu.busy, throttled: gpu.throttled }
}
