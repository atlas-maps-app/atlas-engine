//! Independent reference for the aurora, in `f64`, in ECEF metres.
//!
//! The shader works in "unit space" (ECEF scaled so the ellipsoid is the unit
//! sphere), in `f32`, takes a handful of samples along a ray and works out the
//! light between two of them from antiderivatives. This module shares none of
//! that:
//!
//! - rays are straight lines in ECEF metres from the pinhole camera, the ground
//!   is an exact ray/ellipsoid intersection, every height is a geodetic one;
//! - it adds up what the model says at points close together, with no thought
//!   for the cost;
//! - a pixel is the mean of several rays through it, not a widened profile;
//! - the model ([`Aurora`]) is written out from `docs/parts/aurora.md`, the
//!   colours come from the CIE's colour matching functions.
//!
//! How the curtains fold, drift and break up into rays is invented. The
//! document gives the formulas; here and in the shader they are written down
//! independently of each other.

use crate::atmosphere_reference::{EARTH, Quadrature, sun_transmittance};
use crate::reference::screen_ray;
use atlas_frame::{Sky, View};
use atlas_geo::{WGS84_A, WGS84_B, ecef_to_geodetic, ray_ellipsoid};
use atlas_math::DVec3;
use std::f64::consts::PI;

/// The layer that is looked at, metres above the ellipsoid.
pub const LAYER: (f64, f64) = (80.0e3, 330.0e3);
/// Where the curtains are brightest, metres.
const FOOT: f64 = 114.0e3;

/// The northern end of the Earth's magnetic dipole in 2025.
pub fn magnetic_pole() -> DVec3 {
    let (lat, lon) = (80.8f64.to_radians(), (-72.8f64).to_radians());
    DVec3::new(lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin())
}

/// CIE 1931 colour matching functions at a wavelength, from the 5 nm table.
fn cie(nm: f64) -> [f64; 3] {
    const TABLE: [(f64, [f64; 3]); 6] = [
        (425.0, [0.2148, 0.0073, 1.0391]),
        (430.0, [0.2839, 0.0116, 1.3856]),
        (555.0, [0.5121, 1.0000, 0.0057]),
        (560.0, [0.5945, 0.9950, 0.0039]),
        (630.0, [0.6424, 0.2650, 0.0000]),
        (635.0, [0.5419, 0.2170, 0.0000]),
    ];
    let hi = TABLE.iter().position(|(l, _)| *l >= nm).expect("in the table");
    let ((l0, a), (l1, b)) = (TABLE[hi.max(1) - 1], TABLE[hi]);
    let f = (nm - l0) / (l1 - l0);
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * f)
}

/// Linear BT.709 of one kilorayleigh at a wavelength; 1 = a white surface in
/// full sun (133 300 lx above the atmosphere).
pub fn kilorayleigh(nm: f64) -> [f64; 3] {
    // 1 kR: 1e9 photons per second from a column of 1 cm2, in all directions.
    let watts = 1.0e13 / (4.0 * PI) * 6.62607015e-34 * 299_792_458.0 / (nm * 1.0e-9);
    let [x, y, z] = cie(nm).map(|c| 683.0 * watts * c / (133_300.0 / PI));
    [
        3.2404542 * x - 1.5371385 * y - 0.4985314 * z,
        -0.9692660 * x + 1.8760108 * y + 0.0415560 * z,
        0.0556434 * x - 0.2040259 * y + 1.0572252 * z,
    ]
}

/// One kilorayleigh of the green line, and what comes with it in the curtains.
pub fn curtain() -> [f64; 3] {
    let (green, violet) = (kilorayleigh(557.7), kilorayleigh(427.8));
    [0, 1, 2].map(|c| green[c] + 0.2 * violet[c])
}

/// Where a place lies in relation to the ovals.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    /// Metres above the ellipsoid.
    pub height: f64,
    /// Degrees from the nearer magnetic pole to the point where the magnetic
    /// field line through the place is 114 km high.
    pub colat: f64,
    /// 0 at magnetic midnight, 1 at magnetic noon.
    pub noon: f64,
    /// The angle around the pole from magnetic midnight, in turns.
    pub turn: f64,
}

/// The aurora of one moment.
#[derive(Clone, Copy, Debug)]
pub struct Aurora {
    kp: f64,
    /// In turns: the pattern comes back after 1024 s.
    time: f64,
    /// Towards magnetic midnight, and a quarter turn further.
    night: DVec3,
    east: DVec3,
}

/// Rises from 0 at 0 to 1 at 1, level at both ends.
fn ease(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A hump over -1 to 1 with an area of one.
fn hump(x: f64) -> f64 {
    if x.abs() < 1.0 { 0.9375 * (1.0 - x * x).powi(2) } else { 0.0 }
}

/// Two parabolas in place of a sine, over a number of turns.
fn wave(turns: f64) -> f64 {
    let t = turns.rem_euclid(1.0);
    if t < 0.5 { 16.0 * t * (0.5 - t) } else { -16.0 * (t - 0.5) * (1.0 - t) }
}

impl Aurora {
    pub fn new(sky: Sky, sun_dir: DVec3) -> Self {
        let pole = magnetic_pole();
        let night = (pole * sun_dir.dot(pole) - sun_dir).normalize();
        Self { kp: sky.kp as f64, time: sky.seconds.rem_euclid(1024.0) / 1024.0, night, east: pole.cross(night) }
    }

    /// The oval's edges, degrees from the pole: towards the equator and
    /// towards the pole.
    pub fn edges(&self, noon: f64) -> (f64, f64) {
        let outer = 23.5 + 2.04 * self.kp - (8.0 + 0.7 * self.kp) * noon;
        let inner = 17.4 * (1.0 - noon) + (8.1 + 1.03 * self.kp) * noon;
        (outer, inner)
    }

    /// Where between the oval's edges a place lies: 0 at the one towards the
    /// equator, 1 at the one towards the pole.
    pub fn across(&self, place: &Place) -> f64 {
        let (outer, inner) = self.edges(place.noon);
        (outer - place.colat) / (outer - inner)
    }

    pub fn place(&self, p: DVec3) -> Place {
        let height = ecef_to_geodetic(p).height;
        let up = p.normalize();
        let (x, y) = (up.dot(self.night), up.dot(self.east));
        let off = x.hypot(y);
        // Along a line of a dipole's field the distance from the Earth's
        // centre goes as the square of the sine of that from the pole.
        let foot = off * ((WGS84_A + FOOT) / (WGS84_A + height)).sqrt();
        Place { height, colat: foot.min(1.0).asin().to_degrees(), noon: 0.5 - 0.5 * x / off.max(1.0e-12), turn: y.atan2(x) / (2.0 * PI) }
    }

    /// How strong the aurora is there: 1 on average along the middle of the
    /// oval at midnight. Without what makes some stretches livelier.
    pub fn band(&self, place: &Place) -> f64 {
        let u = self.across(place);
        ease(u / 0.3) * (1.0 - ease((u - 0.6) / 0.4)) * (1.0 - 0.75 * place.noon)
    }

    /// Light per kilometre of path, linear BT.709 on the engine's scale.
    pub fn light(&self, place: &Place) -> [f64; 3] {
        let band = self.band(place);
        if band <= 0.0 {
            return [0.0; 3];
        }
        let (f, t) = (place.turn, self.time);
        let folds = 0.60 * wave(7.0 * f + 3.0 * t)
            + 0.30 * wave(19.0 * f - 7.0 * t + 0.32 * wave(5.0 * f + t))
            + 0.10 * wave(67.0 * f + 19.0 * t + 0.32 * wave(23.0 * f - 5.0 * t))
            + 0.03 * wave(251.0 * f - 41.0 * t + 0.32 * wave(89.0 * f + 13.0 * t));
        let lively = 1.0 + 0.6 * wave(4.0 * f - 2.0 * t + 0.27 * wave(3.0 * f)) * wave(11.0 * f + 5.0 * t);
        // Curtains stand 2.2 degrees apart, each 0.18 of that thick.
        let count = (self.edges(place.noon).0 - place.colat) / 2.2 + folds;
        let sheet = hump((count - count.floor() - 0.5) / 0.09) / 0.09;
        let bunch = 0.5 * wave(173.0 * f + 31.0 * t);
        let rays = 1.0 + 0.35 * (wave(414.0 * f + bunch + 23.0 * t) - wave(1988.0 * f + bunch - 23.0 * t));
        // Over the height: a Chapman layer, and the red line's hump.
        let km = place.height / 1000.0;
        let depth = ((114.0 - km) / 14.0).exp();
        let glow = depth * (-depth).exp() / 14.0;
        let red = (0.02 + 0.015 * self.kp) * hump((km - 230.0) / 100.0) / 100.0;
        let strength = 0.5 * 10f64.powf(0.25 * self.kp) * band * lively;
        let (green_line, red_line) = (curtain(), kilorayleigh(630.0));
        [0, 1, 2].map(|c| strength * (sheet * rays * glow * green_line[c] + red * red_line[c]))
    }

    /// The light that reaches `from` out of the direction `dir`, up to the
    /// ground, in steps of `step` metres.
    pub fn ray(&self, from: DVec3, dir: DVec3, step: f64) -> [f64; 3] {
        let dir = dir.normalize();
        // A sphere around everything there is to find, and one inside it.
        let radius = WGS84_A + LAYER.1 + 1.0e3;
        let nearest = -from.dot(dir);
        let half = (radius * radius - (from + dir * nearest).length_squared()).max(0.0).sqrt();
        let end = match ray_ellipsoid(from, dir) {
            Some((near, _)) if near > 0.0 => near,
            _ => nearest + half,
        };
        let start = (nearest - half).max(0.0);
        let mut sum = [0.0; 3];
        for n in 0..((end - start) / step).ceil().max(0.0) as usize {
            let p = from + dir * (start + (n as f64 + 0.5) * step);
            // Certainly below the layer: the exact height would take longer.
            if p.length() < WGS84_B + LAYER.0 {
                continue;
            }
            let place = self.place(p);
            if (LAYER.0..=LAYER.1).contains(&place.height) {
                let light = self.light(&place);
                sum = [0, 1, 2].map(|c| sum[c] + light[c] * step / 1000.0);
            }
        }
        sum
    }

    /// The same through the air, where there is any to speak of: none before the lowest point of a
    /// ray, for the light begins 80 km up, and all that it goes through on what comes from behind
    /// that point.
    pub fn ray_through_air(&self, from: DVec3, dir: DVec3, step: f64) -> [f64; 3] {
        let dir = dir.normalize();
        let all = self.ray(from, dir, step);
        if all == [0.0; 3] || ray_ellipsoid(from, dir).is_some_and(|(near, _)| near > 0.0) {
            return all;
        }
        let to_lowest = -from.dot(dir);
        let lowest = from + dir * to_lowest.max(0.0);
        if ecef_to_geodetic(lowest).height > EARTH.top {
            return all;
        }
        let behind = if to_lowest > 0.0 { self.ray(lowest, dir, step) } else { all };
        let clear = sun_transmittance(&EARTH, from, dir, Quadrature::DEFAULT);
        [0, 1, 2].map(|c| all[c] - behind[c] * (1.0 - clear[c]))
    }

    /// What the linear output holds for a pixel: the mean of `side` x `side`
    /// rays through it.
    pub fn pixel(&self, view: &View, x: u32, y: u32, side: u32, step: f64) -> [f64; 3] {
        mean_of_rays(view, x, y, side, |from, dir| self.ray(from, dir, step))
    }

    /// [`Self::pixel`] for many pixels, spread over the machine's cores.
    pub fn pixels(&self, view: &View, at: &[(u32, u32)], side: u32, step: f64) -> Vec<[f64; 3]> {
        self.spread(view, at, side, |from, dir| self.ray(from, dir, step))
    }

    /// The same [through the air](Self::ray_through_air).
    pub fn pixels_through_air(&self, view: &View, at: &[(u32, u32)], side: u32, step: f64) -> Vec<[f64; 3]> {
        self.spread(view, at, side, |from, dir| self.ray_through_air(from, dir, step))
    }

    fn spread(&self, view: &View, at: &[(u32, u32)], side: u32, ray: impl Fn(DVec3, DVec3) -> [f64; 3] + Sync) -> Vec<[f64; 3]> {
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let mut out = vec![[0.0; 3]; at.len()];
        let chunk = at.len().div_ceil(threads * 4).max(1);
        let work = std::sync::Mutex::new(at.chunks(chunk).zip(out.chunks_mut(chunk)));
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    loop {
                        let next = work.lock().unwrap().next();
                        let Some((at, out)) = next else { break };
                        for (&(x, y), light) in at.iter().zip(out) {
                            *light = mean_of_rays(view, x, y, side, &ray);
                        }
                    }
                });
            }
        });
        out
    }
}

/// The mean of what `side` x `side` rays through a pixel find, as bright as the linear output has
/// it.
fn mean_of_rays(view: &View, x: u32, y: u32, side: u32, ray: impl Fn(DVec3, DVec3) -> [f64; 3]) -> [f64; 3] {
    let mut sum = [0.0; 3];
    for n in 0..side * side {
        let at = |i: u32| (i as f64 + 0.5) / side as f64;
        let light = ray(view.camera.pos, screen_ray(view, x as f64 + at(n % side), y as f64 + at(n / side)));
        sum = [0, 1, 2].map(|c| sum[c] + light[c]);
    }
    let scale = view.exposure as f64 * view.sun_illuminance as f64 / PI / (side * side) as f64;
    sum.map(|c| c * scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Over a whole turn a wave means nothing and a hump of light is one: the
    /// brightness that the document states is the mean.
    #[test]
    fn waves_and_humps_mean_what_they_should() {
        let mean = |f: &dyn Fn(f64) -> f64| (0..10_000).map(|n| f((n as f64 + 0.5) / 10_000.0)).sum::<f64>() / 10_000.0;
        assert!(mean(&|x| wave(x)).abs() < 1.0e-9 && (mean(&|x| wave(x + 0.25) * wave(x + 0.25)) - 8.0 / 15.0).abs() < 1.0e-6);
        assert!((wave(0.25) - 1.0).abs() < 1.0e-12 && (wave(-0.25) + 1.0).abs() < 1.0e-12 && wave(7.0) == 0.0);
        assert!((mean(&|x| 2.0 * hump(2.0 * x - 1.0)) - 1.0).abs() < 1.0e-6);
        // A layer's light over its whole height.
        let glow = |km: f64| {
            let depth = ((114.0 - km) / 14.0).exp();
            depth * (-depth).exp() / 14.0
        };
        assert!((mean(&|x| 1000.0 * glow(1000.0 * x)) - 1.0).abs() < 1.0e-6);
    }

    /// A field line that is 114 km high 20 degrees from the pole leans away
    /// from it: it is 0.35 degrees further at 330 km.
    #[test]
    fn field_lines_lean_away_from_the_pole() {
        let sky = Aurora::new(Sky { kp: 3.0, seconds: 0.0 }, DVec3::new(0.0, 1.0, 0.0));
        let at = |colat: f64, height: f64| {
            let up = magnetic_pole() * colat.to_radians().cos() + sky.night * colat.to_radians().sin();
            // Heights here are measured along the direction from the centre.
            let ground = 1.0 / ((up.x * up.x + up.y * up.y) / (WGS84_A * WGS84_A) + up.z * up.z / (WGS84_B * WGS84_B)).sqrt();
            sky.place(up * (ground + height)).colat
        };
        assert!((at(20.0, 114.0e3) - 20.0).abs() < 1.0e-3, "{}", at(20.0, 114.0e3));
        assert!((at(20.0, 330.0e3) - 19.66).abs() < 0.01, "{}", at(20.0, 330.0e3));
        assert!((at(20.0, 80.0e3) - 20.05).abs() < 0.01, "{}", at(20.0, 80.0e3));
    }
}
