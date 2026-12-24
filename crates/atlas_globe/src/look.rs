//! What there is to see from here, found out on the CPU before anything is
//! drawn: how bright it is, so that the exposure can follow as an eye does, and
//! whether an aurora would show, so that it is computed only then and a still
//! picture is drawn again only when something in it moves. Nothing is read back
//! from the GPU.

use crate::AURORA_LAYER;
use crate::moon::moonlight;
use atlas_frame::{Features, OutputMode, View};
use atlas_geo::{WGS84_A, WGS84_B, ray_ellipsoid};
use atlas_math::DVec3;
#[cfg(not(test))] // std has its own
use atlas_math::Float as _;

/// Rays across and down: each stands for a fiftieth of the picture.
const RAYS: (u32, u32) = (8, 6);
/// The exposure of a sunlit scene.
pub const DAY_EXPOSURE: f32 = 1.0;
/// Radiance from which on it is that of the day.
const DAYLIGHT: f64 = 0.1;
/// The most that eyes adapt to the dark. The middle of a curtain is then a
/// sixth as bright as a white surface by day on an ordinary night (Kp 3), and
/// as bright as that in a storm (Kp 6).
pub const NIGHT_EXPOSURE: f32 = 1.0e6;
/// The darkest light that eyes adapt to. What is fainter makes no difference.
const DARKEST: f64 = DAYLIGHT * (DAY_EXPOSURE / NIGHT_EXPOSURE) as f64;
/// Light beside the picture counts too: a tenth of it for every ten degrees that
/// it is outside. As a power of e, per radian.
const BESIDE: f64 = 13.0;
/// Angular radius of the sun (docs/parts/sun.md), as in shaders/globe.frag.
const SUN_RADIUS: f64 = 4.65047e-3;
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

/// Optical depth of the way that sunlight has come to a point this far from the
/// centre, where the sun stands this high, as a sine. Where it is below the
/// horizon the light has passed its lowest point and gone up again.
fn way_from_the_sun(r: f64, up: f64) -> f64 {
    let passed = (r * (1.0 - up * up).max(0.0).sqrt() - 1.0).max(0.0);
    if up >= 0.0 { way_out(r - 1.0, up) } else { 2.0 * way_out(passed, 0.0) - way_out(r - 1.0, up) }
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
///
/// Seen from space the glow is thin, and most of the picture is black. A thing
/// that fills a hundredth of a picture `tall` radians high counts a tenth: what
/// matters is the root mean square of the picture.
fn radiance(o: DVec3, d: DVec3, sun: DVec3, tall: f64) -> f64 {
    const TOP: f64 = 1.0 + 100_000.0 / WGS84_A;
    const THICK: f64 = 10_000.0 / WGS84_A;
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

    // What the eyes are used to from around the lowest point of the ray, if there
    // is air to speak of. Nobody's open wide because they look at their feet at
    // dusk: the picture shows no ground that only the sky lights.
    let lowest = (-b).clamp(begin, end);
    let air = if end > begin { (to_space(lowest) / 0.05).min(1.0) } else { 0.0 };
    let used_to = on_the_ground(sun_over(lowest)) * air;
    // How tall the glow is around here, as a part of the picture: at the Earth's
    // edge a layer of air at the edge's distance, more the further from it.
    let from_edge = (-b / radius(0.0)).clamp(-1.0, 1.0).acos() - (1.0 / radius(0.0)).min(1.0).asin();
    let part = ((THICK / c.max(1.0e-12).sqrt() + from_edge.abs()) / tall).min(1.0);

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
    let mut scattered = 0.0;
    for (from, to) in [(begin, shadow.0), (shadow.1, end)] {
        if to <= from {
            continue;
        }
        let at = (-b).clamp(from, to);
        let (r, up) = (radius(at), sun_over(at));
        // Higher up there is less air to scatter it, and less in its way. The
        // mean over both is (1 - exp(-x)) / x.
        let came = way_from_the_sun(r, up).max(1.0e-9);
        let arrives = -(-came).exp_m1() / came;
        // The air of this stretch, and the air before it, which dims it.
        let (depth, before) = (between(from, to), between(begin, from));
        // Rayleigh's phase function, and a sun of pi. The ground adds nothing: no
        // land is as bright as the white surface that is counted already.
        scattered += 0.1875 * (1.0 + turn * turn) * -(-depth).exp_m1() * arrives * (-before).exp();
    }
    used_to.max(scattered * part.sqrt())
}

/// Rays to the Earth's edge, in the picture or not, each with how much it counts.
///
/// From space the last glow of the day is a line along the edge, thinner than the
/// rays through the picture are apart. By those alone the exposure leaps up to a
/// thousandfold with every turn of the camera, as they meet the glow or miss it.
/// These always meet it. They go all around the Earth, from the direction in which
/// the camera looks, so that nothing comes into the picture that has not counted
/// before.
fn rays_to_the_edge(view: &View, o: DVec3) -> impl Iterator<Item = (DVec3, f64)> {
    const PLACES: u32 = 24;
    /// The glow is brightest there: the lower one while the sun is about to set or
    /// behind the viewer, the higher one later.
    const HEIGHTS: [f64; 2] = [10_000.0 / WGS84_A, 25_000.0 / WGS84_A];
    let cam = &view.camera;
    // The axes of the picture, for directions in unit space.
    let to_real = DVec3::new(1.0, 1.0, WGS84_B / WGS84_A);
    let [right, up, forward] = [cam.right(), cam.up(), cam.forward()].map(|v| v.mul_elem(to_real));
    let half_y = cam.fov_y * 0.5;
    let half_x = (half_y.tan() * view.width as f64 / view.height.max(1) as f64).atan();
    let outside = move |d: DVec3| {
        let (x, y, z) = (d.dot(right).abs(), d.dot(up).abs(), d.dot(forward));
        (x.atan2(z) - half_x).max(y.atan2(z) - half_y).max(0.0)
    };

    let r = o.length();
    let above = o * (1.0 / r);
    let level = |v: DVec3| v - above * v.dot(above);
    let ahead = level(forward);
    // Straight down or up every direction is ahead.
    let ahead = if ahead.length() > 1.0e-6 { ahead } else { level(up) }.normalize();
    let aside = above.cross(ahead);
    (0..PLACES).flat_map(move |place| {
        let (sin, cos) = (core::f64::consts::TAU * place as f64 / PLACES as f64).sin_cos();
        let way = ahead * cos + aside * sin;
        HEIGHTS.into_iter().map(move |height| {
            // From inside the air the way there is a level one.
            let sin = ((1.0 + height) / r).min(1.0);
            let d = way * sin - above * (1.0 - sin * sin).sqrt();
            (d, (-BESIDE * outside(d)).exp())
        })
    })
}

/// Estimate of the light that the eyes get used to in this view, in scene units:
/// sunlit ground and air, day or dusk, and what is left of it when the view goes
/// past the Earth. What is brighter than daylight counts as daylight.
pub fn brightest(view: &View) -> f64 {
    let (o, rays) = rays(view);
    let sun = view.sun_dir.mul_elem(DVec3::new(1.0, 1.0, WGS84_A / WGS84_B)).normalize();
    let strength = view.sun_illuminance as f64 / core::f64::consts::PI;
    let seen = |d: DVec3| (radiance(o, d, sun, view.camera.fov_y) * strength).min(DAYLIGHT);
    let mut most = DARKEST;
    for d in rays {
        most = most.max(seen(d));
        if most >= DAYLIGHT {
            return most;
        }
    }
    for (d, counts) in rays_to_the_edge(view, o) {
        // Most of them are too far outside to matter.
        if DAYLIGHT * counts > most {
            most = most.max(seen(d) * counts);
        }
    }
    most
}

/// What the eyes get used to: the scene, and with [`Features::SUN`] the sun, if
/// it is in the picture. Even behind the thickest air its disc is far beyond what
/// an output can show. How much it blinds follows from how the light scatters in
/// the eye: ten degrees from a source that gives 1 lx it is as if a veil of
/// 0.1 cd/m^2 lay over everything (Stiles and Holladay). In space, and by day,
/// that is daylight; when the sun sets, a tenth of it.
pub fn light_in_view(view: &View, features: Features) -> f64 {
    let scene = brightest(view);
    if scene >= DAYLIGHT || !features.contains(Features::SUN) || !sun_in_sight(view) {
        return scene;
    }
    let to_unit = DVec3::new(1.0, 1.0, WGS84_A / WGS84_B);
    let (o, sun) = (view.camera.pos.mul_elem(to_unit) * (1.0 / WGS84_A), view.sun_dir.mul_elem(to_unit).normalize());
    let r = o.length();
    let arrives = (-way_from_the_sun(r, o.dot(sun) / r)).exp();
    scene.max(0.1 * view.sun_illuminance as f64 * arrives).min(DAYLIGHT)
}

/// The same with a Moon at this place (ECEF metres), which counts with [`Features::MOON`]. Where it
/// is the light, eyes get used to it as they would to the sun if that stood there, but only half
/// as well: a night by full Moon is half as bright as a day.
pub fn light_in_view_with(view: &View, features: Features, moon: Option<DVec3>) -> f64 {
    /// More than eyes ever find in a night. Before that it makes no difference.
    const NIGHT: f64 = 1.0e-6;
    let light = light_in_view(view, features);
    match moon.filter(|_| light < NIGHT && features.contains(Features::MOON)) {
        Some(place) => {
            let (sun_dir, share) = moonlight(view, place);
            light.max(2.0 * share * brightest(&View { sun_dir, ..*view }))
        }
        None => light,
    }
}

/// Whether any of the sun's disc may be in the picture: within its frame, and not
/// behind the Earth. "No" is certain.
pub fn sun_in_sight(view: &View) -> bool {
    let (cam, sun) = (&view.camera, view.sun_dir);
    let tan_y = (cam.fov_y * 0.5).tan();
    let tan_x = tan_y * view.width as f64 / view.height.max(1) as f64;
    let half_a_pixel = tan_y / view.height.max(1) as f64;
    // It is never drawn smaller than a pixel.
    let radius = SUN_RADIUS.max(half_a_pixel);
    let (right, up, forward) = (cam.right(), cam.up(), cam.forward());
    let sides = [forward * tan_x - right, forward * tan_x + right, forward * tan_y - up, forward * tan_y + up];
    if forward.dot(sun) <= 0.0 || sides.iter().any(|n| n.normalize().dot(sun) < -radius) {
        return false;
    }
    // Its point furthest from the Earth is the last one to set. What shows there
    // is decided in the middle of a pixel.
    let hidden = |dir: DVec3| ray_ellipsoid(cam.pos, dir.normalize()).is_some_and(|(near, _)| near > 0.0);
    let away = cam.pos.normalize();
    let away = away - sun * away.dot(sun);
    !hidden(sun) || (away.length() > 1.0e-6 && !hidden(sun + away.normalize() * (radius + half_a_pixel)))
}

/// Whether anything of an aurora of this activity would show in the picture:
/// it must be bright enough for the output at this exposure, and may be in view.
/// "No" is certain, so that nothing is missed when it is then not drawn.
pub fn aurora_in_sight(view: &View, kp: f32, output: OutputMode) -> bool {
    // Everything is as bright as the sun makes it, in the shader too.
    let exposure = view.exposure * view.sun_illuminance / core::f32::consts::PI;
    aurora_shows(kp, exposure, output) && oval_in_view(view, kp)
}

/// Whether an aurora of this activity can be seen at this exposure at all. By
/// day it cannot, and need not be drawn. What counts is the brightest point that
/// there can be anywhere in one.
pub fn aurora_shows(kp: f32, exposure: f32, output: OutputMode) -> bool {
    /// Radiance of a kilorayleigh of a curtain in green, the brightest channel.
    const GREEN: f64 = 5.866e-9;
    /// How much brighter than an average stretch of the oval seen from below it
    /// gets: along a curtain, at the edge of the Earth (docs/parts/aurora.md).
    const BRIGHTEST: f64 = 240.0;
    let straight_up = 0.5 * 10f64.powf(0.25 * activity(kp)) * GREEN;
    straight_up * BRIGHTEST * exposure as f64 > unseen(output)
}

/// Light that this output does not show, for a white of 1.
pub(crate) fn unseen(output: OutputMode) -> f64 {
    match output {
        // Half a step, where they are finest: at a hundredth of white the tone
        // curve and sRGB together rise 6.4 times as fast as the light.
        OutputMode::SdrSrgb | OutputMode::SdrSrgb10 => 0.5 / (6.4 * output.steps() as f64),
        // 0.004 cd/m^2, where white is 203. Curtains overhead, which are eight
        // times fainter than the brightest point, then come to 0.0005: what the
        // best displays show as black (VESA DisplayHDR True Black). Linear light
        // ends up on a display, too.
        OutputMode::Hdr10Pq | OutputMode::LinearHdr => 0.004 / 203.0,
    }
}

/// Kp as the shader gets it (`pack_sky`): what is no number is a quiet sky.
fn activity(kp: f32) -> f64 {
    if kp > 0.0 && kp.is_finite() { kp.min(9.0) as f64 } else { 0.0 }
}

/// Whether any of the two ovals may be in the picture, at this activity and at
/// any time of day. "No" is certain. "Yes" is also said where an oval comes
/// within some 300 km of the picture.
///
/// Balls cover all places where the light can be. If a point of it is in the
/// picture and not behind the Earth, so is a part of its ball.
pub fn oval_in_view(view: &View, kp: f32) -> bool {
    /// The layer, metres from the Earth's centre, wherever on Earth.
    const LAYER: (f64, f64) = (WGS84_B + AURORA_LAYER[0], WGS84_A + AURORA_LAYER[1]);
    const MIDDLE: f64 = 0.5 * (LAYER.0 + LAYER.1);
    /// The balls stand this far apart, seen from the centre, in both directions.
    /// From one to the furthest corner around it is 1/sqrt(2) of that.
    const APART: f64 = 0.0618;
    const CORNER: f64 = APART * core::f64::consts::FRAC_1_SQRT_2;

    let cam = &view.camera;
    let tan_y = (cam.fov_y * 0.5).tan();
    let tan_x = tan_y * view.width as f64 / view.height.max(1) as f64;
    let (right, up, forward) = (cam.right() * tan_x, cam.up() * tan_y, cam.forward());

    // Below the layer, with nothing but ground in the picture. A ray from there
    // that meets the ground has not been up; and if the four at the corners meet
    // it so do all in between.
    let on_ground = |dir: DVec3| ray_ellipsoid(cam.pos, dir.normalize()).is_some_and(|(near, _)| near > 0.0);
    let corners = [forward + right + up, forward + right - up, forward - right + up, forward - right - up];
    let from_centre = cam.pos.length();
    if from_centre < LAYER.0 && corners.into_iter().all(on_ground) {
        return false;
    }

    // In the picture is what lies on the right side of five planes through the
    // camera: x . n >= camera . n. And in front of the Earth is what is no
    // further around it than where a tangent goes from the camera to the top of
    // the layer: a plane too. A ball is touched if its middle is no more than a
    // radius on the wrong side.
    let radius = ((LAYER.1 - MIDDLE).powi(2) + LAYER.1 * MIDDLE * CORNER * CORNER).sqrt();
    let side = |n: DVec3| {
        let n = n.normalize();
        (n, cam.pos.dot(n) - radius)
    };
    let tangent = |r: f64| (WGS84_B / r).min(1.0).acos();
    let around = tangent(from_centre) + tangent(LAYER.1) + 1.01 * CORNER;
    let horizon = (cam.pos * (1.0 / from_centre), MIDDLE * around.cos());
    let sides = [
        horizon,
        side(cam.forward()),
        side(forward * tan_x - cam.right()),
        side(forward * tan_x + cam.right()),
        side(forward * tan_y - cam.up()),
        side(forward * tan_y + cam.up()),
    ];
    // The same seen from the magnetic pole.
    let across = DIPOLE.cross(DVec3::X).normalize();
    let along = DIPOLE.cross(across);
    let sides = sides.map(|(n, least)| (MIDDLE * n.dot(DIPOLE), MIDDLE * n.dot(across), MIDDLE * n.dot(along), least));

    // From the oval's inner edge at noon to its outer one at midnight, as in
    // shaders/globe.frag. There Kp comes in tenths, which makes a difference of
    // 0.1 degrees. And at the top of the layer the field lines, along which the
    // curtains stand, are up to 0.9 degrees further from the pole.
    let kp = activity(kp);
    let (from, to) = ((8.1 + 1.03 * kp - 0.2).to_radians(), (23.5 + 2.04 * kp + 1.1).to_radians());
    let rings = ((to - from) / APART).ceil();
    let width = (to - from) / rings;
    for ring in 0..rings as u32 {
        let from_pole = from + (ring as f64 + 0.5) * width;
        let (sin, cos) = from_pole.sin_cos();
        let balls = (core::f64::consts::TAU * (from_pole + 0.5 * width).sin() / APART).ceil();
        let (turn_sin, turn_cos) = (core::f64::consts::TAU / balls).sin_cos();
        let (mut x, mut y) = (sin, 0.0);
        for _ in 0..balls as u32 {
            // The southern oval is the northern one seen through the centre.
            let touched = |pole: f64| sides.iter().all(|(a, b, c, least)| pole * (a * cos + b * x + c * y) >= *least);
            if touched(1.0) || touched(-1.0) {
                return true;
            }
            (x, y) = (x * turn_cos - y * turn_sin, x * turn_sin + y * turn_cos);
        }
    }
    false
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

    /// Along a line upwards through the glow at the edge of the Earth the estimate
    /// has no step. The sun stands aside, so that the Earth's shadow begins to cut
    /// the rays in two right in the middle, where most of their light comes from.
    #[test]
    fn the_glow_fades_without_a_step() {
        let from = DVec3::X * (1.0 + 420_000.0 / WGS84_A);
        // The place at the edge: what is up there.
        let up = DVec3::new(1.0 / from.x, (1.0 - (1.0 / from.x).powi(2)).sqrt(), 0.0);
        for tenth in 5..90 {
            let (sin, cos) = (tenth as f64 * -0.1).to_radians().sin_cos();
            let sun = up * sin + DVec3::Z * cos;
            let at = |height: f64| {
                let sin = (1.0 + height / WGS84_A) / from.x;
                radiance(from, DVec3::new(-(1.0 - sin * sin).sqrt(), sin, 0.0), sun, 1.0)
            };
            let mut last = at(1_000.0);
            for quarter in 5..320 {
                let now = at(quarter as f64 * 250.0);
                let step = (now / last).max(last / now);
                assert!(step < 1.1, "sun {tenth} tenths under the edge, {quarter} quarters of a km up: {last:e} to {now:e}");
                last = now;
            }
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
