//! Stars: where they stand among each other, how bright they are, and of which colour
//! (`docs/parts/stars.md`).

use crate::planets::Light;
use crate::sun::{gmst, julian_date};
use alloc::vec::Vec;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;
use atlas_math::{DQuat, DVec3};

/// Turns directions among the stars, which are given by the Earth's equator of the year 2000, to ECEF.
///
/// The turning of the Earth's axis among the stars is in it, but not its nodding (up to 9 seconds of
/// arc). Between 1950 and 2050 it is within 0.12 seconds of what is known of that.
pub fn to_ecef(unix_seconds: f64) -> DQuat {
    let t = (julian_date(unix_seconds) - 2_451_545.0) / 36_525.0;
    let half = |seconds: f64| (seconds * t / 7200.0).to_radians();
    // Three turns: about the pole of the year 2000, then of the pole itself, then about where it is now, and
    // with the last one the Earth's own. This is what their quaternions multiplied are.
    let day = 0.5 * gmst(unix_seconds);
    let [(down, up), (sin, cos), (sin_day, cos_day)] = [-half(2004.3109), 2.0 * half(2306.2181) - day, day].map(f64::sin_cos);
    DQuat { x: down * sin_day, y: down * cos_day, z: up * sin, w: up * cos }
}

/// Where a right ascension and a declination are, in degrees.
pub fn toward(place: [f64; 2]) -> DVec3 {
    let [(sin_a, cos_a), (sin_d, cos_d)] = place.map(|degrees| degrees.to_radians().sin_cos());
    DVec3::new(cos_d * cos_a, cos_d * sin_a, sin_d)
}

/// What a list says about a star.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Star {
    /// Right ascension and declination in degrees, by the Earth's equator of the year 2000. The star
    /// was there when that year began.
    pub place: [f64; 2],
    /// It is there only roughly: it may be 5 minutes of arc from there.
    pub rough: bool,
    /// Its magnitude through the filter V, that is about as eyes see it.
    pub magnitude: f64,
    /// How much fainter it is through the filter B, which is its colour index B - V. `None`: the list
    /// does not say it.
    pub index: Option<f64>,
}

/// The most stars there may be, nearly twice those that can be seen without a telescope.
pub const MAX_STARS: usize = 1 << 14;

/// Stars as the GPU reads them, the brightest first. There is at least one.
///
/// Four words for each: three numbers of type `f32`, which are the direction to it by the Earth's
/// equator of the year 2000, as long as the star is bright (as a part of the sun's light). Then its
/// colour, as [`Light::color`] has it, and a byte that is 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stars(Vec<[u32; 4]>);

impl Stars {
    /// Takes the brightest first, and directions by the Earth's equator of the year 2000. If one of
    /// them is not a star, this says which, and why.
    ///
    /// This is the single place where stars are narrowed to `f32`: to 0.02 seconds of arc.
    pub fn new(lights: impl ExactSizeIterator<Item = Light>) -> Result<Self, (usize, &'static str)> {
        if lights.len() > MAX_STARS {
            return Err((MAX_STARS, "more stars than there may be"));
        }
        let mut words = Vec::with_capacity(lights.len());
        // The sun is the brightest that there is.
        let mut before = 1.0;
        for (n, Light { direction, light, color: [red, green, blue] }) in lights.enumerate() {
            // (What is no number is not among these either.)
            if !((FAINTEST..=before).contains(&light) && (direction.length() - 1.0).abs() < 1.0e-9) {
                return Err((n, "a star that is no light in the sky, or brighter than the one before"));
            }
            let [x, y, z] = (direction * light).to_f32().map(f32::to_bits);
            words.push([x, y, z, u32::from_le_bytes([red, green, blue, 0])]);
            before = light;
        }
        if words.is_empty() { Err((0, "no star at all")) } else { Ok(Self(words)) }
    }

    pub fn words(&self) -> &[[u32; 4]] {
        &self.0
    }

    pub fn count(&self) -> usize {
        self.0.len()
    }

    /// How many are brighter than that, as a part of the sun's light. They are the first ones.
    pub fn brighter_than(&self, light: f64) -> usize {
        self.0.partition_point(|star| light_in(star) > light)
    }

    /// One of them. Its direction is by the Earth's equator of the year 2000.
    pub fn light(&self, n: usize) -> Light {
        let star = &self.0[n];
        let light = light_in(star);
        let [red, green, blue, _] = star[3].to_le_bytes();
        Light { direction: place_of(star) * (1.0 / light), light, color: [red, green, blue] }
    }
}

/// Magnitude 15.8, seven thousand times fainter than what eyes can see. (The GPU squares these numbers,
/// and what is less than 1e-38 is nothing to it.)
const FAINTEST: f64 = 1.0e-17;

fn place_of(star: &[u32; 4]) -> DVec3 {
    let [x, y, z] = [star[0], star[1], star[2]].map(|word| f32::from_bits(word) as f64);
    DVec3::new(x, y, z)
}

fn light_in(star: &[u32; 4]) -> f64 {
    place_of(star).length()
}
