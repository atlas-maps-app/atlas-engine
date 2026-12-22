//! What there is to see from here, found out with a few rays on the CPU:
//! how bright it is, so that the exposure can follow as an eye does, and
//! whether the aurora's oval is in view, so that a still picture is drawn again
//! only when something in it moves. Nothing is read back from the GPU.

use atlas_frame::View;
use atlas_geo::{WGS84_A, WGS84_B, ray_ellipsoid};
use atlas_math::DVec3;

/// Rays across and down.
const RAYS: (u32, u32) = (16, 10);
/// The exposure of a sunlit scene.
pub const DAY_EXPOSURE: f32 = 1.0;
/// Radiance from which on it is that of the day.
const DAYLIGHT: f64 = 0.1;
/// The most that eyes adapt to the dark. The middle of a curtain is then a
/// sixth as bright as a white surface by day on an ordinary night (Kp 3), and
/// as bright as that in a storm (Kp 6).
pub const NIGHT_EXPOSURE: f32 = 1.0e6;
/// Geomagnetic north (docs/parts/aurora.md), as in shaders/globe.frag.
const DIPOLE: DVec3 = DVec3::new(0.047278, -0.152731, 0.987136);

/// The view as rays: their common origin and their directions, a grid over the
/// picture, in "unit space", where the ellipsoid is the unit sphere.
fn rays(view: &View) -> (DVec3, impl Iterator<Item = DVec3>) {
    let to_unit = DVec3::new(1.0, 1.0, WGS84_A / WGS84_B);
    let cam = &view.camera;
    let tan_y = (cam.fov_y * 0.5).tan();
    let tan_x = tan_y * view.width as f64 / view.height.max(1) as f64;
    let (right, up, forward) = (cam.right() * tan_x, cam.up() * tan_y, cam.forward());
    let grid = (0..RAYS.1).flat_map(|y| (0..RAYS.0).map(move |x| (x, y)));
    let direction = move |(x, y): (u32, u32)| {
        let sx = (x as f64 + 0.5) / RAYS.0 as f64 * 2.0 - 1.0;
        let sy = 1.0 - (y as f64 + 0.5) / RAYS.1 as f64 * 2.0;
        (forward + right * sx + up * sy).mul_elem(to_unit).normalize()
    };
    (cam.pos.mul_elem(to_unit) * (1.0 / WGS84_A), grid.map(direction))
}

/// The air in green light, as in shaders/globe.frag: the height over which it
/// thins out by a factor of e, in units of a, and its optical depth straight up.
const THINS_OUT: f64 = 8000.0 / WGS84_A;
const STRAIGHT_UP: f64 = 13.558e-6 * 8000.0;

/// Optical depth of the way out of the air from a height, for a way that climbs
/// with this sine, up or down. The Earth is round, so also a level one ends: it
/// is worth 35 times the way straight up.
fn way_out(height: f64, climb: f64) -> f64 {
    const LEVEL: f64 = 8.0e-4; // 1 / 35 squared: 2 * 8 km / (pi a)
    STRAIGHT_UP * (-height / THINS_OUT).exp() / (climb * climb + LEVEL).sqrt()
}

/// What a white surface on the ground shows when the sun stands this high (as a
/// sine): daylight when it is well up; at sunset what the sky gives, some 400 of
/// 133 000 lx, and a hundredth of that when it is six degrees down.
fn on_the_ground(up: f64) -> f64 {
    const SUNSET: f64 = 3.0e-3;
    if up > 0.0 { SUNSET * (DAYLIGHT / SUNSET).powf((up / 0.1).min(1.0)) } else { SUNSET * (46.0 * up).exp() }
}

/// How bright the ground and the air are along a ray, for a sun of illuminance
/// pi in the direction `sun`: an estimate in closed form, good to a factor of
/// about three, from broad daylight until the last glow has gone.
///
/// Most of the light of a ray comes from around the lowest point of it that the
/// sun reaches. Where that is follows from the Earth's shadow, a cylinder. How
/// much air there is follows from its height, and how much of the sun gets
/// there from the way the sunlight has come.
fn radiance(o: DVec3, d: DVec3, sun: DVec3) -> f64 {
    const TOP: f64 = 1.0 + 100_000.0 / WGS84_A;
    // Along the ray, squared distances from the centre are 1 + c + 2bt + t^2.
    let (b, c) = (o.dot(d), o.dot(o) - 1.0);
    let radius = |t: f64| (1.0 + c + 2.0 * b * t + t * t).sqrt();
    let (towards, turn) = (o.dot(sun), d.dot(sun));
    let sun_over = |t: f64| (towards + turn * t) / radius(t); // the sine of its height
    let to_space = |t: f64| way_out(radius(t) - 1.0, (b + t) / radius(t));
    // Optical depth between two points, on both sides of the lowest or on one.
    let between = |from: f64, to: f64| match b + from < 0.0 && b + to > 0.0 {
        true => 2.0 * to_space(-b) - to_space(from) - to_space(to),
        false => (to_space(from) - to_space(to)).abs(),
    };

    let below = b * b - c;
    let ground = below > 0.0 && b < 0.0;
    let within = (below + (TOP * TOP - 1.0)).max(0.0); // 0: through empty space
    let begin = (-b - within.sqrt()).max(0.0);
    let end = if ground { -b - below.sqrt() } else { (-b + within.sqrt()).max(begin) };

    // What the eyes are used to from around the lowest point of the ray. Nobody's
    // open wide because they look at their feet at dusk (the picture shows no
    // ground that only the sky lights), nor at once when they look past the
    // Earth: there it takes ten degrees for every factor of ten.
    let lowest = (-b).clamp(begin, end);
    let past = if ground { 0.0 } else { (-b / radius(0.0)).clamp(-1.0, 1.0).acos() - (1.0 / radius(0.0)).min(1.0).asin() };
    let air = if end > begin { to_space(lowest) / 0.05 } else { 0.0 };
    let mut light = on_the_ground(sun_over(lowest)) * (-13.0 * past).exp().max(air.min(1.0));

    // The stretch in the shadow, if any. Outside the Earth a ray is inside the
    // cylinder either on the day side or on the night side, not on both.
    let mut shadow = (end, end);
    let aside = (1.0 - turn * turn).max(1.0e-12);
    let half = b - towards * turn;
    let crossing = half * half - aside * (c - towards * towards);
    if crossing > 0.0 {
        let [enter, leave] = [-crossing.sqrt(), crossing.sqrt()].map(|root| ((root - half) / aside).clamp(begin, end));
        if towards + turn * 0.5 * (enter + leave) < 0.0 {
            shadow = (enter, leave);
        }
    }
    for (from, to) in [(begin, shadow.0), (shadow.1, end)] {
        if to <= from {
            continue;
        }
        let at = (-b).clamp(from, to);
        let (r, up) = (radius(at), sun_over(at));
        // The sunlight's way through the air. Where the sun is below the
        // horizon it has passed its lowest point, and gone up again.
        let passed = (r * (1.0 - up * up).max(0.0).sqrt() - 1.0).max(0.0);
        let came = if up >= 0.0 { way_out(r - 1.0, up) } else { 2.0 * way_out(passed, 0.0) - way_out(r - 1.0, up) };
        // Higher up there is less air to scatter it, and less in its way. The
        // mean over both is (1 - exp(-x)) / x.
        let came = came.max(1.0e-9);
        let arrives = -(-came).exp_m1() / came;
        // The air of this stretch, and the air before it, which dims it.
        let (depth, before) = (between(from, to), between(begin, from));
        // Rayleigh's phase function, and a sun of pi.
        let scattered = 0.1875 * (1.0 + turn * turn) * -(-depth).exp_m1() * arrives * (-before).exp();
        let reflected = if ground && to == end { 0.057 * up.max(0.0) * (-came - before - depth).exp() } else { 0.0 };
        light = light.max(scattered + reflected);
    }
    light
}

/// Estimate of the brightest radiance in view, in scene units: sunlit ground
/// and air, day or dusk, and what is left of it when the view goes past the
/// Earth. What is brighter than daylight counts as daylight.
pub fn brightest(view: &View) -> f64 {
    let (o, rays) = rays(view);
    let sun = view.sun_dir.mul_elem(DVec3::new(1.0, 1.0, WGS84_A / WGS84_B)).normalize();
    let strength = view.sun_illuminance as f64 / core::f64::consts::PI;
    let mut most = 0.0f64;
    for d in rays {
        most = most.max(radiance(o, d, sun) * strength);
        if most >= DAYLIGHT {
            return DAYLIGHT;
        }
    }
    most
}

/// Whether the aurora's oval may be in view. `kp` is its activity.
pub fn oval_in_view(view: &View, kp: f32) -> bool {
    let cam = &view.camera;
    let tan_y = (cam.fov_y * 0.5).tan();
    let tan_x = tan_y * view.width as f64 / view.height.max(1) as f64;
    let (right, up, forward) = (cam.right() * tan_x, cam.up() * tan_y, cam.forward());
    // How far apart the rays are where they meet the Earth, at most, degrees.
    let apart = (2.0 * tan_y.max(tan_x) / RAYS.1 as f64 * cam.pos.length() / WGS84_A).min(0.5).to_degrees();
    let reach = 23.5 + 2.04 * kp.clamp(0.0, 9.0) as f64;
    for y in 0..RAYS.1 {
        for x in 0..RAYS.0 {
            let sx = (x as f64 + 0.5) / RAYS.0 as f64 * 2.0 - 1.0;
            let sy = 1.0 - (y as f64 + 0.5) / RAYS.1 as f64 * 2.0;
            let dir = (forward + right * sx + up * sy).normalize();
            // Where the ray meets the ground, or where it comes closest to it.
            let along = match ray_ellipsoid(cam.pos, dir) {
                Some((near, _)) if near > 0.0 => near,
                _ => (-cam.pos.dot(dir)).max(0.0),
            };
            let p = cam.pos + dir * along;
            let height = p.length() - WGS84_A;
            let place = p.normalize();
            // From below, the oval is seen up to 20 degrees away.
            let slack = apart + if cam.pos.length() < WGS84_A + 400.0e3 { 20.0 } else { 3.0 };
            let colat = place.dot(DIPOLE).abs().min(1.0).acos().to_degrees();
            if height < 330.0e3 && colat < reach + slack && colat > 14.0 - slack {
                return true;
            }
        }
    }
    false
}

/// Whether an aurora of this activity can be seen at this exposure at all:
/// whether the brightest one gets to half of the first step that an 8-bit
/// display shows above black. By day it does not, and need not be drawn.
pub fn aurora_shows(kp: f32, exposure: f32) -> bool {
    /// Radiance of a kilorayleigh of a curtain in green, the brightest channel.
    const GREEN: f64 = 5.866e-9;
    /// How much brighter than straight up under an average stretch it gets,
    /// seen along a curtain (docs/parts/aurora.md).
    const ALONG_A_CURTAIN: f64 = 80.0;
    const HALF_A_STEP: f64 = 0.5 / 255.0 / 12.92;
    let straight_up = 0.5 * 10f64.powf(0.25 * kp.clamp(0.0, 9.0) as f64) * GREEN;
    straight_up * ALONG_A_CURTAIN * exposure as f64 >= HALF_A_STEP
}

/// The exposure eyes settle at for this brightness: by day that of the day,
/// at dusk more, in the dark the most there is.
pub fn exposure_for(brightest: f64) -> f32 {
    (DAYLIGHT * DAY_EXPOSURE as f64 / brightest.max(1.0e-12)).clamp(DAY_EXPOSURE as f64, NIGHT_EXPOSURE as f64) as f32
}

/// Eyes that need a moment: exposure follows the light, quickly into bright
/// light and slowly into the dark. Once they have settled they stay as they are
/// until the light has changed enough to matter: at dusk it changes all the
/// time, and a picture that need not be drawn again is not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eyes {
    /// Natural logarithm of the exposure.
    log: f64,
    settled: bool,
}

impl Eyes {
    /// Seconds to cover about two thirds of the way, into light and into dark.
    const ADAPTATION: (f64, f64) = (0.15, 0.5);
    /// Smaller differences are none: 2%, one or two steps of a display.
    const SETTLED: f64 = 0.02;

    /// The logarithm of an exposure that makes sense. Anything else becomes the
    /// nearest one that does, and what is no number the least.
    fn log(exposure: f32) -> f64 {
        let sane = if exposure > 1.0e-6 { exposure.min(1.0e9) } else { 1.0e-6 };
        (sane as f64).ln()
    }

    /// Eyes used to `exposure`.
    pub fn used_to(exposure: f32) -> Self {
        Self { log: Self::log(exposure), settled: true }
    }

    /// Lets `dt` seconds pass in light that calls for `exposure`. Returns
    /// whether the eyes are still adapting.
    pub fn adapt(&mut self, exposure: f32, dt: f64) -> bool {
        let goal = Self::log(exposure);
        if self.settled && (self.log - goal).abs() < Self::SETTLED {
            return false;
        }
        let time = if goal < self.log { Self::ADAPTATION.0 } else { Self::ADAPTATION.1 };
        self.log = goal + (self.log - goal) * (-dt / time).exp();
        self.settled = (self.log - goal).abs() < Self::SETTLED;
        if self.settled {
            self.log = goal;
        }
        !self.settled
    }

    pub fn exposure(&self) -> f32 {
        self.log.exp() as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eyes_go_from_day_to_night_and_back_and_come_to_rest() {
        let mut eyes = Eyes::used_to(DAY_EXPOSURE);
        let mut last = eyes.exposure();
        let mut frames = 0;
        while eyes.adapt(NIGHT_EXPOSURE, 1.0 / 60.0) {
            assert!(eyes.exposure() > last, "darkness only opens the eyes further");
            (last, frames) = (eyes.exposure(), frames + 1);
            assert!(frames < 60 * 5, "still adapting after 5 s");
        }
        assert!((eyes.exposure() / NIGHT_EXPOSURE - 1.0).abs() < 1.0e-3 && frames > 60 * 2, "{frames} frames");
        // Into the light it takes less than two seconds, at any frame rate.
        for fps in [10, 144] {
            let mut e = eyes;
            let mut n = 0;
            while e.adapt(DAY_EXPOSURE, 1.0 / fps as f64) {
                n += 1;
            }
            assert!(n < 2 * fps, "{n} frames at {fps} per second");
            assert_eq!(e.exposure(), DAY_EXPOSURE);
        }
    }

    #[test]
    fn eyes_never_leap_and_rest_until_the_light_has_changed() {
        // On the way the exposure changes by less and less, down to nothing.
        let (mut eyes, mut last, mut smallest) = (Eyes::used_to(DAY_EXPOSURE), DAY_EXPOSURE, f32::MAX);
        while eyes.adapt(NIGHT_EXPOSURE, 1.0 / 60.0) {
            let step = eyes.exposure() / last;
            assert!(step < smallest && step > 1.0, "a step of {step} after one of {smallest}");
            (last, smallest) = (eyes.exposure(), step);
        }
        assert!(NIGHT_EXPOSURE / last < 1.021, "the last step leaps from {last}");

        // An evening: the light goes down to a hundredth in ten minutes. The
        // eyes follow within 2%, in steps of 2%, and rest in between.
        let (mut eyes, mut changes) = (Eyes::used_to(DAY_EXPOSURE), 0);
        for frame in 0..36_000 {
            let light = DAY_EXPOSURE * 100f32.powf(frame as f32 / 36_000.0);
            let before = eyes.exposure();
            eyes.adapt(light, 1.0 / 60.0);
            changes += (eyes.exposure() != before) as u32;
            assert!((eyes.exposure() / light).ln().abs() < 0.0201, "frame {frame}: {} in light for {light}", eyes.exposure());
        }
        assert!((200..=240).contains(&changes), "{changes} different pictures in ten minutes");
    }

    #[test]
    fn eyes_survive_any_number() {
        for odd in [f32::NAN, f32::INFINITY, -f32::INFINITY, -1.0, 0.0, 1.0e-30, 1.0e30] {
            let mut eyes = Eyes::used_to(odd);
            assert!(eyes.exposure().is_finite() && eyes.exposure() > 0.0, "used to {odd}: {}", eyes.exposure());
            let rounds = (0..2000).take_while(|_| eyes.adapt(odd, 1.0 / 60.0)).count();
            assert!(rounds == 0 && eyes.exposure().is_finite(), "{odd}: still adapting after {rounds} rounds");
            let rounds = (0..2000).take_while(|_| eyes.adapt(DAY_EXPOSURE, 1.0 / 60.0)).count();
            assert!(rounds < 600 && eyes.exposure() == DAY_EXPOSURE, "{odd}: back at {} after {rounds} rounds", eyes.exposure());
        }
    }

    #[test]
    fn exposure_never_leaves_its_range() {
        for b in [0.0, 1.0e-300, 1.0e-6, 0.05, 0.1, 0.3, 1.0e9, f64::INFINITY] {
            let e = exposure_for(b);
            assert!((DAY_EXPOSURE..=NIGHT_EXPOSURE).contains(&e), "{b}: {e}");
        }
        assert_eq!(exposure_for(0.0), NIGHT_EXPOSURE);
        assert_eq!(exposure_for(0.1), DAY_EXPOSURE);
        // The estimate of the light on the ground is continuous where its
        // pieces meet, reaches daylight, and fades all the way.
        //
        // (Until 2026-12 this asked for less than 2e-5 at ten degrees below the
        // horizon, where the estimate then fell to nothing in one step: the
        // expectation described the mistake that made the picture white.)
        let sine = |degrees: f64| degrees.to_radians().sin();
        assert!((on_the_ground(0.0) - on_the_ground(1.0e-12)).abs() < 1.0e-9 && on_the_ground(0.1) == DAYLIGHT);
        for tenth in -200..60 {
            let (lower, higher) = (on_the_ground(sine(tenth as f64 * 0.1)), on_the_ground(sine(tenth as f64 * 0.1 + 0.1)));
            assert!(lower > 0.0 && (1.0..1.1).contains(&(higher / lower)), "{tenth}: from {lower} to {higher}");
        }
        assert!(on_the_ground(sine(-10.0)) < 2.0e-5);
    }
}
