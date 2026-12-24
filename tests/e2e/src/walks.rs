//! Light that has been scattered any number of times, by random walks, in `f64`: the judge of what
//! the engine says about light after its first turn.
//!
//! [`atmosphere_reference`](crate::atmosphere_reference) adds up the light that turns once on its way
//! from the sun to the eye. Here nothing is added up. A walk begins at the eye and goes backwards: it
//! flies until it meets air or ground, asks how much of the sun's light arrives there, turns as light
//! turns there, and goes on. What it has met is a guess of the light that comes to the eye. One guess is
//! bad, but they are right on average, and how much they differ says how far off their mean may be. So
//! every answer comes with its error ([`Mean`]).
//!
//! - No table, no integral and no formula stands for the way through the air. How far a flight goes, and
//!   what is left of the sun's light, is tried out step by step ([`Ball::steps`]).
//! - The air is the reference's ([`Model`]), and so are the two laws by which it scatters.
//! - The Earth is a ball, as large as at the equator. In the equator's plane the ellipsoid is no other,
//!   so there both references have to say the same of the first turn.
//! - A slab is a ball, too, much larger than its air is high. So what is published about slabs judges
//!   the very code that walks through the Earth's air.
//! - Light has no polarisation, as it has none in the engine.
//!
//! What this was held against, and how exact it is: `tests/walks.rs`.

use crate::Rng;
use crate::atmosphere_reference::{Model, henyey_greenstein, rayleigh_phase};
use atlas_math::DVec3;
use core::f64::consts::{PI, TAU};
use std::sync::Mutex;

/// A ball with air around it. Places are metres from its centre.
#[derive(Clone, Copy, Debug)]
pub struct Ball {
    pub air: Model,
    pub radius: f64,
}

/// The mean of many guesses, and one standard deviation of that mean.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mean {
    pub value: f64,
    pub error: f64,
}

/// Light by how often it has turned since it left the sun.
#[derive(Clone, Copy, Debug, Default)]
pub struct Light {
    /// Once: in the air, or on ground that the sun shines on. The other reference knows this part.
    pub once: Mean,
    pub twice: Mean,
    /// Twice or more often.
    pub more: Mean,
    pub all: Mean,
}

/// A line through the air, from where it comes into it to where it leaves it or meets the ground.
struct Way {
    from: DVec3,
    dir: DVec3,
    /// `s` metres along it the squared distance from the centre is `c + s (2 b + s)` more than the ground's.
    b: f64,
    c: f64,
    radius: f64,
    start: f64,
    end: f64,
    to_the_ground: bool,
}

impl Way {
    fn at(&self, s: f64) -> DVec3 {
        self.from + self.dir * s
    }
    fn height(&self, s: f64) -> f64 {
        let c = (self.c + s * (2.0 * self.b + s)).max(0.0);
        c / ((self.radius * self.radius + c).sqrt() + self.radius)
    }
}

/// What a flight comes to: with the place, and in the air its height.
enum End {
    Space,
    Ground(DVec3),
    Air(DVec3, f64),
}

/// A walk whose light is less than this goes on in one of three cases, and then for all three.
const FAINT: f64 = 0.3;
/// No walk turns more often, so that none can go on for ever.
const MOST_TURNS: usize = 10_000;

impl Ball {
    /// Per metre at a height, for a colour: what the air scatters, what the haze does, and what is lost
    /// on the way in all.
    fn at(&self, colour: usize, height: f64) -> [f64; 3] {
        let [air, haze, ozone] = self.air.density(height);
        let (by_air, by_haze) = (self.air.rayleigh_scattering[colour] * air, self.air.mie_scattering * haze);
        [by_air, by_haze, by_air + self.air.mie_extinction * haze + self.air.ozone_absorption[colour] * ozone]
    }

    /// No less than what is lost per metre anywhere above a height. Everything thins out upwards but ozone,
    /// which is densest in the middle of its layer.
    fn most_above(&self, colour: usize, height: f64) -> f64 {
        let denser = if height < self.air.ozone_peak { 1.0 - self.air.density(height)[2] } else { 0.0 };
        self.at(colour, height)[2] + self.air.ozone_absorption[colour] * denser
    }

    /// The way of light through the air from a place, or `None` if there is no air on it.
    fn way(&self, from: DVec3, dir: DVec3) -> Option<Way> {
        let (b, c) = (from.dot(dir), from.length_squared() - self.radius * self.radius);
        let ground = b * b - c;
        let top = ground + self.air.top * (2.0 * self.radius + self.air.top);
        let to_the_ground = b < 0.0 && ground > 0.0;
        let start = (-b - top.max(0.0).sqrt()).max(0.0);
        let end = if to_the_ground { c.max(0.0) / (ground.sqrt() - b) } else { top.max(0.0).sqrt() - b };
        (top > 0.0 && end > start).then_some(Way { from, dir, b, c, radius: self.radius, start, end, to_the_ground })
    }

    /// Goes along a way in random steps, as long as light flies through air that is all over as dense as at
    /// the densest place of the way. At each it asks what share of that density there is. Light that is
    /// stopped with that chance is stopped where light is stopped in the air itself, and nobody ever has
    /// to know how much air there is on the way (Woodcock's tracking).
    fn steps(&self, colour: usize, way: &Way, rng: &mut Rng, mut stop: impl FnMut(f64, &mut Rng) -> bool) -> Option<f64> {
        let most = self.most_above(colour, way.height((-way.b).clamp(way.start, way.end)));
        let mut s = way.start;
        loop {
            s -= (1.0 - rng.unit()).ln() / most;
            // (At the very top there may be nothing left.)
            if s >= way.end || most <= 0.0 {
                return None;
            }
            let share = self.at(colour, way.height(s))[2] / most;
            assert!(share <= 1.0 + 1e-9, "{} m up more is lost than at the densest place of the way", way.height(s));
            if stop(share, rng) {
                return Some(s);
            }
        }
    }

    fn fly(&self, colour: usize, from: DVec3, dir: DVec3, rng: &mut Rng) -> End {
        let Some(way) = self.way(from, dir) else { return End::Space };
        match self.steps(colour, &way, rng, |share, rng| rng.unit() < share) {
            Some(s) => End::Air(way.at(s), way.height(s)),
            None if way.to_the_ground => End::Ground(way.at(way.end).normalize() * self.radius),
            None => End::Space,
        }
    }

    /// What is left of the sun's light at a place, as one try says: at every step it loses the share that is
    /// lost there.
    fn sunlight(&self, colour: usize, at: DVec3, sun: DVec3, rng: &mut Rng) -> f64 {
        let Some(way) = self.way(at, sun) else { return 1.0 };
        if way.to_the_ground {
            return 0.0;
        }
        let mut light = 1.0;
        self.steps(colour, &way, rng, |share, _| {
            light *= 1.0 - share;
            false
        });
        light
    }

    /// One walk: a guess of the light that comes to `eye` out of the direction `dir`, turned once, twice and
    /// more often, for a sun whose light is 1 across its rays. The sun itself is not in it.
    pub fn walk(&self, colour: usize, eye: DVec3, dir: DVec3, sun: DVec3, rng: &mut Rng) -> [f64; 3] {
        let (mut at, mut dir) = (eye, dir);
        let mut light = [0.0; 3];
        let mut weight = 1.0;
        for turn in 0..MOST_TURNS {
            // How much of the sun's light is sent into the walk's way at this place, and where that goes on.
            let (sent, onward);
            match self.fly(colour, at, dir, rng) {
                End::Space => break,
                End::Ground(place) => {
                    let up = place * (1.0 / self.radius);
                    weight *= self.air.ground_albedo[colour];
                    sent = up.dot(sun).max(0.0) / PI;
                    onward = from_above(up, rng);
                    at = place;
                }
                End::Air(place, height) => {
                    let [by_air, by_haze, lost] = self.at(colour, height);
                    let scattered = by_air + by_haze;
                    weight *= scattered / lost;
                    let mu = dir.dot(sun);
                    sent = (by_air * rayleigh_phase(mu) + by_haze * henyey_greenstein(self.air.mie_g, mu)) / scattered;
                    let is_air = rng.unit() * scattered < by_air;
                    onward = turned(dir, if is_air { air_turns(rng.unit()) } else { haze_turns(self.air.mie_g, rng.unit()) }, rng);
                    at = place;
                }
            }
            if sent > 0.0 {
                light[turn.min(2)] += weight * sent * self.sunlight(colour, at, sun, rng);
            }
            dir = onward;
            if weight < FAINT {
                if rng.unit() * 3.0 > 1.0 {
                    break;
                }
                weight *= 3.0;
            }
        }
        light
    }

    /// The light that comes to an eye out of a direction.
    pub fn ray(&self, colour: usize, eye: DVec3, dir: DVec3, sun: DVec3, walks: usize, seed: u64) -> Light {
        gather(walks, seed, |rng| self.walk(colour, eye, dir, sun, rng))
    }

    /// The light that falls out of the air on a surface which faces `up`. The sun's own is not in it.
    pub fn on_surface(&self, colour: usize, at: DVec3, up: DVec3, sun: DVec3, walks: usize, seed: u64) -> Light {
        gather(walks, seed, |rng| {
            let dir = from_above(up, rng);
            self.walk(colour, at, dir, sun, rng).map(|light| PI * light)
        })
    }
}

/// The cosine of the angle by which air turns light, out of a number between 0 and 1: `rayleigh_phase`.
fn air_turns(chance: f64) -> f64 {
    let z = 4.0 * chance - 2.0;
    let root = (z + (z * z + 1.0).sqrt()).cbrt();
    root - 1.0 / root
}

/// The same for haze: `henyey_greenstein`.
fn haze_turns(g: f64, chance: f64) -> f64 {
    if g == 0.0 {
        return 2.0 * chance - 1.0;
    }
    let x = (1.0 - g * g) / (1.0 - g + 2.0 * g * chance);
    (1.0 + g * g - x * x) / (2.0 * g)
}

/// Some direction whose angle to this one has that cosine.
fn turned(dir: DVec3, cosine: f64, rng: &mut Rng) -> DVec3 {
    let cosine = cosine.clamp(-1.0, 1.0);
    let side = dir.cross(if dir.z.abs() < 0.9 { DVec3::Z } else { DVec3::X }).normalize();
    let (sin, cos) = (TAU * rng.unit()).sin_cos();
    let aside = side * cos + dir.cross(side) * sin;
    (dir * cosine + aside * (1.0 - cosine * cosine).sqrt()).normalize()
}

/// Some direction above a surface, each as often as light from there counts on the surface, by Lambert's law.
fn from_above(up: DVec3, rng: &mut Rng) -> DVec3 {
    let cosine = rng.unit().sqrt();
    turned(up, cosine, rng)
}

/// What many walks say on average. They are the same ones whatever the machine: each block of them has
/// random numbers of its own, and not each thread.
pub fn gather(walks: usize, seed: u64, walk: impl Fn(&mut Rng) -> [f64; 3] + Sync) -> Light {
    const BLOCKS: usize = 64;
    let each = walks.div_ceil(BLOCKS);
    // Of the light that has turned once, twice, more than once, and of all: the sum of the guesses, and of their squares.
    let mut sums = [[[0.0; 2]; 4]; BLOCKS];
    let work = Mutex::new(sums.iter_mut().zip(1u64..));
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            s.spawn(|| {
                loop {
                    let next = work.lock().unwrap().next();
                    let Some((sums, block)) = next else { break };
                    let mut rng = Rng((seed << 32 | block).wrapping_mul(0x9e37_79b9_7f4a_7c15));
                    for _ in 0..each {
                        let [once, twice, later] = walk(&mut rng);
                        for (sum, light) in sums.iter_mut().zip([once, twice, twice + later, once + twice + later]) {
                            sum[0] += light;
                            sum[1] += light * light;
                        }
                    }
                }
            });
        }
    });
    let n = (each * BLOCKS) as f64;
    let mean = |part: usize| {
        let [sum, squares] = sums.iter().fold([0.0; 2], |all, block| [all[0] + block[part][0], all[1] + block[part][1]]);
        let value = sum / n;
        Mean { value, error: ((squares / n - value * value).max(0.0) / (n - 1.0)).sqrt() }
    };
    Light { once: mean(0), twice: mean(1), more: mean(2), all: mean(3) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A walk turns by one function and weighs the sun's light by another. They have to be the same law, or
    /// every turn after the first goes where light does not go.
    #[test]
    fn walks_turn_by_the_law_that_they_weigh_by() {
        const N: usize = 1_000_000;
        // What the powers of the cosine are on average: over the law, and over the turns.
        let powers = |mu: f64| [mu, mu * mu, mu.powi(3), mu.powi(4)];
        type Law = fn(f64) -> f64;
        type Turn = fn(f64) -> f64;
        let laws: [(&str, Law, Turn); 4] = [
            ("air", rayleigh_phase, air_turns),
            ("haze", |mu| henyey_greenstein(0.8, mu), |chance| haze_turns(0.8, chance)),
            ("haze that sends light back", |mu| henyey_greenstein(-0.3, mu), |chance| haze_turns(-0.3, chance)),
            ("no law", |mu| henyey_greenstein(0.0, mu), |chance| haze_turns(0.0, chance)),
        ];
        for (name, law, turn) in laws {
            let (mut wanted, mut found) = ([0.0; 4], [0.0; 4]);
            for i in 0..N {
                let part = (i as f64 + 0.5) / N as f64;
                let mu = 2.0 * part - 1.0;
                for (sum, power) in wanted.iter_mut().zip(powers(mu)) {
                    *sum += TAU * law(mu) * power * 2.0 / N as f64;
                }
                for (sum, power) in found.iter_mut().zip(powers(turn(part))) {
                    *sum += power / N as f64;
                }
            }
            for ((wanted, found), power) in wanted.into_iter().zip(found).zip(1..) {
                assert!((found - wanted).abs() < 1e-6, "{name}: the cosine to the {power} is {found} on average, {wanted} by the law");
            }
        }
    }

    /// Around the direction that light came in nothing is preferred, and the angle is the one asked for.
    #[test]
    fn walks_turn_by_the_angle_and_to_all_sides() {
        const N: usize = 200_000;
        let mut rng = Rng(5);
        for dir in [DVec3::Z, DVec3::X, DVec3::new(0.3, -0.5, 0.8).normalize(), DVec3::new(-0.1, 0.05, -0.99).normalize()] {
            let mut sum = DVec3::ZERO;
            for _ in 0..N {
                let to = turned(dir, 0.6, &mut rng);
                assert!((to.dot(dir) - 0.6).abs() < 1e-12 && (to.length() - 1.0).abs() < 1e-12, "{dir:?} became {to:?}");
                sum += to;
            }
            // The mean of N random unit steps to the sides is about 1 / sqrt(N) long.
            let off = (sum * (1.0 / N as f64) - dir * 0.6).length();
            assert!(off < 4.0 * 0.8 / (N as f64).sqrt(), "{dir:?}: turns lean to one side by {off}");
        }
    }
}
