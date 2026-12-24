//! The Moon in the picture (docs/parts/moon.md): where it stands, how much of it the sun lights and
//! from which side, how bright that is, what hides and dims it, and what its edges look like. Judged
//! by a ball in the sky that is sampled many times per pixel, in `f64`, and by published tables. What its
//! light does to everything else is in moonlight.rs.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Engine, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::{Geodetic, geodetic_to_ecef, moon::moon_ecef, sun::sun_direction_ecef};
use atlas_globe::MAX_TIER;
use atlas_globe::look::{DAY_EXPOSURE, NIGHT_EXPOSURE};
use atlas_globe::moon::pack_moonlight;
use atlas_math::DVec3;
use atlas_measure::{AllocScope, heap_tracking_active};
use e2e::atmosphere_reference::{EARTH, Quadrature, sun_transmittance};
use e2e::reference::{pixel_ray, ray_dips_below_ellipsoid, screen_ray};
use e2e::{Rng, SUN, Shot, engine, gpu_lock};
use std::f64::consts::PI;

/// Mean radius of the Moon, metres.
const RADIUS: f64 = 1_737_400.0;
/// How far away it is in the mean, metres.
const FAR: f64 = 384_400.0e3;
const LINEAR: OutputMode = OutputMode::LinearHdr;
const SIZE: (u32, u32) = (240, 160);

/// The light of so many magnitudes, in units of the sun's, whose magnitude is -26.74 (Allen,
/// *Astrophysical Quantities*).
fn light_of(magnitude: f64) -> f64 {
    10f64.powf(-0.4 * (magnitude + 26.74))
}

/// The magnitude of the Moon at its mean distance and a phase angle in degrees (likewise).
fn magnitude(phase: f64) -> f64 {
    -12.73 + 0.026 * phase + 4.0e-9 * phase.powi(4)
}

/// A ball in the sky: the direction to its middle, the sine of its angular radius, and the
/// direction to the sun.
struct Ball {
    towards: DVec3,
    sine: f64,
    sun: DVec3,
}

impl Ball {
    fn of(view: &View, place: DVec3) -> Self {
        let way = place - view.camera.pos;
        Self { towards: way.normalize(), sine: RADIUS / way.length(), sun: view.sun_dir }
    }

    /// What a ray, a unit vector, meets there: how bright the ground is, by the law of Lommel and
    /// Seeliger, 1 where sun and viewer stand equally high above it. `None` if it goes past.
    fn meets(&self, ray: DVec3) -> Option<f64> {
        let along = ray.dot(self.towards);
        let inside = along * along - (1.0 - self.sine * self.sine);
        if along < 0.0 || inside < 0.0 {
            return None;
        }
        let up = (ray * (along - inside.sqrt()) - self.towards) * (1.0 / self.sine);
        let (sun, eye) = (up.dot(self.sun), -up.dot(ray));
        Some(if sun > 0.0 { 2.0 * sun / (sun + eye) } else { 0.0 })
    }

    /// Its radiance where that is 1, for all of it to have the light of its magnitude.
    fn radiance(&self) -> f64 {
        let phase = (-self.towards.dot(self.sun)).clamp(-1.0, 1.0).acos().to_degrees();
        light_of(magnitude(phase)) * SUN as f64 / (PI * (RADIUS / FAR).powi(2) * of_a_ball(phase))
    }
}

/// The light of a whole ball at a phase angle, in units of its area: 1 if it is full.
fn of_a_ball(phase: f64) -> f64 {
    const N: u32 = 800;
    let (sin, cos) = phase.to_radians().sin_cos();
    let ball = Ball { towards: DVec3::X, sine: 1.0e-6, sun: DVec3::X * -cos + DVec3::Y * sin };
    let at = |i: u32| ((i as f64 + 0.5) / N as f64 * 2.0 - 1.0) * ball.sine;
    let rays = (0..N * N).map(|i| (DVec3::X + DVec3::Y * at(i % N) + DVec3::Z * at(i / N)).normalize());
    rays.filter_map(|ray| ball.meets(ray)).sum::<f64>() * 4.0 / (PI * (N * N) as f64)
}

/// A pixel of the reference: which share of it shows the Moon, which share its lit side, and how
/// much light comes from there.
#[derive(Clone, Copy, Default, Debug)]
struct Seen {
    disc: f64,
    lit: f64,
    light: f64,
}

fn seen(view: &View, ball: &Ball, (x, y): (u32, u32), hidden: impl Fn(DVec3) -> bool) -> Seen {
    const SIDE: u32 = 16;
    let at = |n: u32, i: u32| n as f64 + (i as f64 + 0.5) / SIDE as f64;
    let mut out = Seen::default();
    for i in 0..SIDE * SIDE {
        let ray = screen_ray(view, at(x, i % SIDE), at(y, i / SIDE)).normalize();
        if let Some(light) = ball.meets(ray).filter(|_| !hidden(ray)) {
            out.disc += 1.0;
            out.lit += f64::from(u8::from(light > 0.0));
            out.light += light;
        }
    }
    let share = 1.0 / (SIDE * SIDE) as f64;
    Seen { disc: out.disc * share, lit: out.lit * share, light: out.light * share }
}

fn view(camera: Camera, size: (u32, u32), sun_dir: DVec3) -> View {
    View { camera, width: size.0, height: size.1, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: 1.0 }
}

/// A camera on the meridian of Greenwich, so many metres up, that looks north and so many degrees
/// up. (Degrees all, the field of view too.)
fn from(lat: f64, alt: f64, up: f64, fov: f64) -> Camera {
    Camera::from_geodetic(Geodetic::from_degrees(lat, 0.0, alt), 0.0, up.to_radians(), 0.0, fov.to_radians())
}

/// How large a pixel is in the middle of the picture, in radians.
fn pixel_size(view: &View) -> f64 {
    2.0 * (view.camera.fov_y * 0.5).tan() / view.height as f64
}

/// The light that a picture shows, in units of what the sun gives: radiance times solid angle.
fn light(view: &View, shot: &Shot) -> f64 {
    let at = |i: usize| {
        let cos = pixel_ray(view, i as u32 % view.width, i as u32 / view.width).normalize().dot(view.camera.forward());
        shot.rgba[i][1] as f64 * pixel_size(view).powi(2) * cos.powi(3)
    };
    (0..shot.rgba.len()).map(at).sum::<f64>() / (SUN * view.exposure) as f64
}

fn frame(view: &View, moon: Option<DVec3>, features: Features, tier: u8, output: OutputMode) -> Frame {
    let mut frame = Frame::new();
    let scene = Scene { moon, sky: Sky { kp: 5.0, seconds: 0.0 }, ..Scene::default() };
    build_frame_with(&mut frame, view, &scene, &Settings { features, tier, output }).expect("frame");
    frame
}

/// The same frame, but with other numbers for the disc of the Moon, or for its light: four of them
/// from this byte on.
fn change(frame: Frame, at: usize, to: impl Fn([f32; 4]) -> [f32; 4]) -> Frame {
    let mut packet = frame.packets()[0];
    let bytes = &mut packet.push[at..at + 16];
    let number = |c: usize| f32::from_ne_bytes([bytes[4 * c], bytes[4 * c + 1], bytes[4 * c + 2], bytes[4 * c + 3]]);
    let numbers = to([number(0), number(1), number(2), number(3)]);
    bytes.copy_from_slice(&numbers.map(f32::to_ne_bytes).concat());
    let mut other = Frame::new();
    other.target = frame.target;
    other.push(packet).expect("room for one");
    other
}
const DISC: usize = 80;
const LIGHT: usize = 96;

/// A picture with a Moon at this place, as numbers.
fn shoot(engine: &mut Engine, view: &View, moon: DVec3, features: Features, tier: u8) -> Shot {
    let stats = engine.render(&frame(view, Some(moon), features, tier, LINEAR)).expect("render");
    let (width, height) = engine.size();
    let half = |p: &[u8], c: usize| e2e::light_of([p[2 * c], p[2 * c + 1]]);
    let rgba = engine.pixels().chunks_exact(8).map(|p| [half(p, 0), half(p, 1), half(p, 2), half(p, 3)]).collect();
    Shot { width, height, rgba, stats }
}

/// The same as it goes to a display.
fn shoot_encoded(engine: &mut Engine, view: &View, moon: Option<DVec3>, features: Features, tier: u8) -> Vec<u8> {
    engine.render(&frame(view, moon, features, tier, engine.output())).expect("render");
    engine.pixels().to_vec()
}

/// Any two directions across this one, and across each other.
fn across(axis: DVec3) -> [DVec3; 2] {
    let one = axis.cross(if axis.x.abs() < 0.8 { DVec3::X } else { DVec3::Z }).normalize();
    [one, axis.cross(one)]
}

/// The direction to the sun if it lights what stands there at this phase angle (degrees), from
/// a side given by an angle.
fn sun_at(towards: DVec3, phase: f64, side: f64) -> DVec3 {
    let [one, other] = across(towards);
    let (sin, cos) = phase.to_radians().sin_cos();
    towards * -cos + (one * side.cos() + other * side.sin()) * sin
}

/// Far out, with the Earth behind the camera, a Moon at a place in the picture that is given in
/// shares of its size, and there so many pixels in radius as if it stood in the middle. The sun
/// lights it at this phase angle, from any side.
fn in_space(rng: &mut Rng, size: (u32, u32), (x, y): (f64, f64), distance: f64, pixels: f64, phase: f64) -> (View, DVec3) {
    let out = rng.direction();
    let fov = 2.0 * (0.5 * size.1 as f64 * RADIUS / distance / pixels).atan();
    let camera = Camera::look_at(out * 2.0e7, out * 4.0e7 + rng.direction() * 5.0e6, across(out)[0], fov);
    let mut view = view(camera, size, DVec3::X);
    let towards = screen_ray(&view, x * size.0 as f64, y * size.1 as f64).normalize();
    view.sun_dir = sun_at(towards, phase, rng.range(-PI, PI));
    (view, view.camera.pos + towards * distance)
}

/// How far a picture is from the reference, in units of the brightness where sun and viewer stand
/// equally high over the ground.
struct Off {
    worst: f64,
    squares: f64,
    pixels: u32,
    /// How many of them are cut by the edge of the Moon or that of its lit side.
    edge: u32,
    light: f64,
    exact: f64,
}

fn compare(shot: &Shot, view: &View, moon: DVec3, what: &str) -> Off {
    let ball = Ball::of(view, moon);
    let unit = ball.radiance() * view.exposure as f64;
    // (What the Earth's light makes of the dark side has a test of its own. It is no more than this.)
    let glimmer = 0.1218 * 1.2e-4 * view.exposure as f64 / unit;
    let mut off = Off { worst: 0.0, squares: 0.0, pixels: 0, edge: 0, light: 0.0, exact: 0.0 };
    for (i, rgba) in shot.rgba.iter().enumerate() {
        let (x, y) = (i as u32 % shot.width, i as u32 / shot.width);
        assert!(rgba[0] == rgba[1] && rgba[1] == rgba[2], "{what}: coloured {rgba:?}");
        let shown = rgba[1] as f64 / unit;
        if (pixel_ray(view, x, y).normalize() - ball.towards).length() > ball.sine + 1.8 * pixel_size(view) {
            assert_eq!(shown, 0.0, "{what}: light beside the Moon at {x} {y}");
            continue;
        }
        let truth = seen(view, &ball, (x, y), |_| false);
        if truth.light == 0.0 && shown < glimmer {
            continue;
        }
        let gap = (shown - truth.light).abs();
        off.worst = off.worst.max(gap);
        off.squares += gap * gap;
        off.pixels += 1;
        off.edge += u32::from((0.02..0.98).contains(&truth.lit) || (0.02..0.98).contains(&truth.disc));
        off.light += shown;
        off.exact += truth.light;
    }
    off
}

/// Any size, any phase, lit from any side, anywhere in the picture: which part of it is lit, how
/// brightly, up to its edge, which is twice as bright as the unit where only the sun stands high.
#[test]
fn e2e_the_moon_is_a_ball_that_the_sun_lights() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut rng = Rng(7);
    for pixels in [3.0, 8.0, 25.0, 60.0] {
        for (phase, least) in
            [(0.5, 0.96), (20.0, 0.96), (50.0, 0.96), (80.0, 0.96), (90.0, 0.96), (100.0, 0.96), (130.0, 0.9), (150.0, 0.8), (165.0, 0.8)]
        {
            let what = format!("{pixels} pixels, {phase} degrees");
            let (mut squares, mut n, mut edge) = (0.0, 0, 0);
            for _ in 0..4 {
                let at = (rng.range(0.3, 0.7), rng.range(0.4, 0.6));
                let distance = 10f64.powf(rng.range(8.3, 8.7));
                let (mut v, moon) = in_space(&mut rng, SIZE, at, distance, pixels, phase);
                v.exposure = 100.0;
                let off = compare(&shoot(&mut eng, &v, moon, Features::MOON, 0), &v, moon, &what);
                let times = off.light / off.exact;
                assert!(off.worst < 0.26 && (least..1.02).contains(&times), "{what}: off by {:.3}, {times:.3} times the light", off.worst);
                (squares, n, edge) = (squares + off.squares, n + off.pixels, edge + off.edge);
            }
            let off = (squares / n as f64).sqrt();
            let most = if pixels > 20.0 && phase <= 100.0 { 0.02 } else { 0.07 };
            assert!(edge > 30 && off < most, "{what}: {n} pixels, {edge} of them at an edge, off by {off:.4} (root mean square)");
        }
    }
}

/// In the corner of a wide picture the pixels are narrow, and there it is drawn as well.
#[test]
fn e2e_the_moon_is_as_round_in_the_corner_of_a_wide_picture() {
    let _gpu = gpu_lock();
    let size = (1200u32, 800u32);
    let mut eng = engine(size.0, size.1, LINEAR);
    let mut rng = Rng(3);
    for (n, at) in [(0.02, 0.03), (0.98, 0.03), (0.02, 0.97), (0.98, 0.97), (0.98, 0.5), (0.5, 0.03)].into_iter().enumerate() {
        let phase = [10.0, 60.0, 90.0, 120.0][n % 4];
        let (mut v, moon) = in_space(&mut rng, size, at, 1.0e8, 5.8, phase);
        assert!((v.camera.fov_y.to_degrees() - 100.0).abs() < 1.0);
        v.exposure = 100.0;
        let off = compare(&shoot(&mut eng, &v, moon, Features::MOON, 0), &v, moon, "in a corner");
        let (mean, times) = ((off.squares / off.pixels as f64).sqrt(), off.light / off.exact);
        assert!(off.edge > 50 && off.worst < 0.3 && mean < 0.04, "{at:?}: {} edges, off by {:.3}, {mean:.4}", off.edge, off.worst);
        assert!((0.98..1.02).contains(&times), "{at:?}: {times:.3} times the light");
    }
}

/// The Moon from 40 degrees north on the meridian of Greenwich, 100 m up, every 2980 minutes from
/// 2024-03-26, 00:00, on: from full to full. In degrees and arc seconds, without refraction:
/// azimuth, elevation, width, magnitude, where the sun stands overhead there (from the north of the
/// sky through its east), and the phase angle. From the
/// [Jet Propulsion Laboratory](https://ssd.jpl.nasa.gov/horizons/) (DE441).
const MONTH: [[f64; 6]; 15] = [
    [168.034_088, 43.495_781, 1791.592, -12.425, 115.42, 8.0399],
    [174.996_628, 32.851_053, 1807.123, -11.847, 113.57, 30.8354],
    [176.920_823, 24.278_932, 1835.182, -11.242, 104.56, 54.2065],
    [174.800_016, 20.368_290, 1878.145, -10.543, 90.95, 78.5298],
    [170.372_949, 22.976_376, 1933.891, -9.617, 76.21, 104.2826],
    [165.413_848, 32.172_786, 1989.876, -8.231, 65.11, 131.7862],
    [160.030_107, 45.735_531, 2022.758, -6.047, 60.18, 160.7696],
    [151.031_367, 59.467_263, 2012.667, -5.142, 244.77, 169.8629],
    [133.513_049, 68.076_792, 1962.972, -7.545, 253.32, 141.5593],
    [117.224_267, 68.911_540, 1897.728, -9.056, 267.14, 115.1876],
    [117.733_265, 65.647_860, 1840.836, -10.055, 280.83, 90.7310],
    [130.677_401, 60.841_151, 1804.358, -10.797, 290.58, 67.6087],
    [147.237_923, 53.927_216, 1789.846, -11.428, 295.19, 45.1073],
    [161.097_795, 44.609_168, 1793.231, -12.029, 293.36, 22.6532],
    [169.661_756, 34.206_026, 1809.011, -12.576, 196.67, 2.3294],
];

/// Whoever looks where the almanac says that the Moon is has it in the middle of the picture, lit
/// from the side that it says, and as bright.
#[test]
fn e2e_the_moon_looks_as_the_almanac_says() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    for (n, [azimuth, elevation, width, magnitude, side, phase]) in MONTH.into_iter().enumerate() {
        let time = 1_711_411_200.0 + n as f64 * 2980.0 * 60.0;
        let at = Geodetic::from_degrees(40.0, 0.0, 100.0);
        let camera = Camera::from_geodetic(at, azimuth.to_radians(), elevation.to_radians(), 0.0, 1f64.to_radians());
        let v = View { exposure: 1000.0, ..view(camera, SIZE, sun_direction_ecef(time)) };
        let shot = shoot(&mut eng, &v, moon_ecef(time), Features::MOON, 0);

        // The same Moon from the table alone.
        let towards = camera.forward();
        let east = DVec3::Z.cross(towards).normalize();
        let north = towards.cross(east);
        let (sin, cos) = side.to_radians().sin_cos();
        let bright = north * cos + east * sin;
        let (sin, cos) = phase.to_radians().sin_cos();
        let ball = Ball { towards, sine: (0.5 * width / 3600.0).to_radians().sin(), sun: towards * -cos + bright * sin };
        // Where the middle of the light is, without the little that the Earth's makes of the dark side.
        let glimmer = 0.0146;
        let middle = |light: &dyn Fn(u32, u32) -> f64| {
            let mut all = (0.0, 0.0, 0.0);
            for (x, y) in (0..SIZE.1).flat_map(|y| (0..SIZE.0).map(move |x| (x, y))) {
                let light = light(x, y);
                all = (all.0 + light, all.1 + light * (x as f64 + 0.5), all.2 + light * (y as f64 + 0.5));
            }
            (all.1 / all.0, all.2 / all.0)
        };
        let shown = middle(&|x, y| (shot.at(x, y)[1] as f64 - glimmer).max(0.0));
        let exact = middle(&|x, y| seen(&v, &ball, (x, y), |_| false).light);
        let seconds = (shown.0 - exact.0).hypot(shown.1 - exact.1) * pixel_size(&v).to_degrees() * 3600.0;
        let times = light(&v, &shot) / light_of(magnitude);
        // (Lit from 3 degrees beside the right place, a half Moon would be 28" off.)
        assert!(seconds < 16.0, "{phase} degrees: the middle of its light is {seconds:.1}\" off");
        // (The sun is up to 1.7% nearer or further away than the engine's: 3.4% of the light. A
        // crescent of a third of a pixel is hard to draw.)
        let most = if phase < 165.0 { 1.03 } else { 1.06 };
        assert!((0.99..most).contains(&times), "{phase} degrees: {times:.3} times the light");
    }
}

/// In a picture of so few pixels that the Moon is less than one, it neither goes out nor flickers
/// while it moves: somewhere there is always about as much light as it has.
#[test]
fn e2e_a_moon_of_less_than_a_pixel_keeps_its_light() {
    let _gpu = gpu_lock();
    let size = (120, 80);
    let (mut linear, mut sdr) = (engine(120, 80, LINEAR), engine(120, 80, OutputMode::SdrSrgb));
    let mut rng = Rng(11);
    for (fov, phase) in [(70.0f64, 5.0), (90.0, 60.0), (110.0, 90.0), (70.0, 140.0)] {
        let pixels = RADIUS / FAR * 0.5 * size.1 as f64 / (0.5 * fov).to_radians().tan();
        assert!(pixels < 0.27, "{fov}: that is no small Moon");
        let (mut v, _) = in_space(&mut rng, size, (0.5, 0.5), FAR, pixels, phase);
        let (mut least, mut most) = (f64::MAX, 0.0f64);
        for step in 0..60 {
            // Slowly across the pixels in the middle and further out.
            let (x, y) = (60.0 + 0.71 * step as f64, 40.0 + 0.37 * step as f64);
            let towards = screen_ray(&v, x, y).normalize();
            v.sun_dir = sun_at(towards, phase, step as f64);
            let moon = v.camera.pos + towards * FAR;
            v.exposure = 1000.0;
            let shot = shoot(&mut linear, &v, moon, Features::MOON, 0);
            let times = light(&v, &shot) / light_of(magnitude(phase));
            (least, most) = (least.min(times), most.max(times));
            v.exposure = NIGHT_EXPOSURE;
            let bytes = shoot_encoded(&mut sdr, &v, Some(moon), Features::MOON, 0);
            let shown: Vec<u8> = bytes.chunks_exact(4).map(|p| p[1]).filter(|g| *g > 0).collect();
            assert!((1..=9).contains(&shown.len()) && shown.iter().any(|g| *g > 50), "{fov} degrees, step {step}: {shown:?}");
        }
        let few = if phase <= 90.0 { 0.85 } else { 0.68 };
        assert!(least > few && most < 1.15, "{fov} degrees, phase {phase}: {least:.3} to {most:.3} times its light");
    }
}

/// The Earth covers it as far as its edge reaches, seen from the ground and from space, and all of
/// it when it stands behind.
#[test]
fn e2e_the_moon_sets_behind_the_edge_of_the_earth() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    for (lat, alt) in [(0.0, 2.0), (52.0, 3_000.0), (-35.0, 400_000.0), (80.0, 2.0e7)] {
        let looking = |up: f64| from(lat, alt, up, 3.0);
        let pos = looking(0.0).pos;
        // The horizon: how far a ray may go down without meeting the ground.
        let (mut above, mut below) = (0.0f64, -90.0f64);
        while above - below > 1.0e-6 {
            let middle = 0.5 * (above + below);
            let ground = ray_dips_below_ellipsoid(pos, looking(middle).forward());
            (above, below) = if ground { (above, middle) } else { (middle, below) };
        }
        let radius = (RADIUS / FAR).asin().to_degrees();
        for part in [1.3, 0.8, 0.0, -0.8, -1.3] {
            // Its middle stands this many of its radii above the horizon, full.
            let towards = looking(above + part * radius).forward();
            let v = view(looking(above), SIZE, -towards);
            let moon = pos + towards * FAR;
            let shot = shoot(&mut eng, &v, moon, Features::MOON, 0);
            let without = shoot(&mut eng, &v, moon, Features::NONE, 0);
            let ball = Ball::of(&v, moon);
            let unit = ball.radiance();
            let (mut shown, mut exact) = (0.0, 0.0);
            for (x, y) in (0..SIZE.1).flat_map(|y| (0..SIZE.0).map(move |x| (x, y))) {
                let light = (shot.at(x, y)[1] - without.at(x, y)[1]) as f64 / unit;
                let ray = pixel_ray(&v, x, y);
                assert!(light == 0.0 || !ray_dips_below_ellipsoid(pos, ray), "{lat} {alt} {part}: the Moon shines through the Earth");
                shown += light;
                if (ray.normalize() - towards).length() < 1.5 * ball.sine {
                    exact += seen(&v, &ball, (x, y), |ray| ray_dips_below_ellipsoid(pos, ray)).light;
                }
            }
            let whole = PI * (ball.sine / pixel_size(&v)).powi(2);
            // Which side of the horizon a pixel is on is decided at its middle: up to half a row of
            // pixels more or less. The Moon is 28 rows high.
            let (shown, exact) = (shown / whole, exact / whole);
            assert!((shown - exact).abs() < 0.03, "{lat} {alt} {part}: {shown:.3} of the Moon, not {exact:.3}");
            assert!((part < 1.0 || shown > 0.98) && (part > -1.0 || shown == 0.0), "{lat} {alt} {part}: {shown:.3}");
        }
    }
}

/// Through the air the Moon is as much dimmer and redder as the model of the atmosphere says, held
/// against the reference's own way through it.
#[test]
fn e2e_the_moon_is_dimmed_and_reddened_by_the_air() {
    let _gpu = gpu_lock();
    let mut eng = engine(60, 40, LINEAR);
    let places = [(2.0, 70.0), (2.0, 10.0), (2.0, 1.0), (3_000.0, -1.4), (400_000.0, -18.7), (400_000.0, -19.6)];
    let most = [0.33, 0.13, 0.06, 0.02];
    // The sun is far below the horizon, behind the viewer.
    let sun_dir = -from(45.0, 0.0, 30.0, 1.0).forward();
    for (alt, up) in places {
        let camera = from(45.0, alt, up, 0.8);
        let v = View { exposure: 1000.0, ..view(camera, (60, 40), sun_dir) };
        let moon = camera.pos + camera.forward() * FAR;
        let ray = pixel_ray(&v, 30, 20).normalize();
        let exact = sun_transmittance(&EARTH, camera.pos, ray, Quadrature::DEFAULT);
        assert!(exact[0] > exact[1] && exact[1] > exact[2], "{alt} m, {up} degrees: {exact:?}");
        let ball = Ball::of(&v, moon);
        let unit = ball.radiance() * ball.meets(ray).expect("the middle of it") * v.exposure as f64;
        for tier in 0..=MAX_TIER {
            let mut shot = |features| shoot(&mut eng, &v, moon, features, tier).at(30, 20);
            let (with, without) = (shot(Features::ATMOSPHERE.with(Features::MOON)), shot(Features::ATMOSPHERE));
            for c in 0..3 {
                let arrives = (with[c] - without[c]) as f64 / unit;
                let close = (arrives / exact[c] - 1.0).abs() < most[tier as usize];
                assert!(close, "{alt} m, {up} degrees, tier {tier}: {arrives:.2e} of the light, not {:.2e}", exact[c]);
            }
        }
    }
}

/// So is the light of the Earth on its dark side. (Found by a review that left the air out there: the dark side of
/// a low crescent was grey then, and every test passed.)
#[test]
fn e2e_the_dark_side_of_the_moon_is_dimmed_and_reddened_too() {
    let _gpu = gpu_lock();
    let mut eng = engine(60, 40, LINEAR);
    let most = [0.33, 0.13, 0.06, 0.02];
    for (alt, up) in [(2.0, 10.0), (2.0, 1.0), (3_000.0, -1.4), (400_000.0, -18.7), (400_000.0, -19.6)] {
        let camera = from(45.0, alt, up, 0.8);
        // A crescent: the sun is 40 degrees below it. The pixel in the middle sees none of what that lights.
        let v = View { exposure: 2.0e4, ..view(camera, (60, 40), from(45.0, alt, up - 40.0, 1.0).forward()) };
        let moon = camera.pos + camera.forward() * FAR;
        let ray = pixel_ray(&v, 30, 20).normalize();
        assert_eq!(Ball::of(&v, moon).meets(ray), Some(0.0), "{alt} m, {up} degrees: that is not its dark side");
        let exact = sun_transmittance(&EARTH, camera.pos, ray, Quadrature::DEFAULT);
        for tier in 0..=MAX_TIER {
            let mut shot = |features| shoot(&mut eng, &v, moon, features, tier);
            let (air, bare) = (shot(Features::ATMOSPHERE.with(Features::MOON)), shot(Features::MOON).at(30, 20));
            for c in 0..3 {
                // Less the sky beside it, as high as this.
                let arrives = (air.at(30, 20)[c] - air.at(3, 20)[c]) as f64 / bare[c] as f64;
                let close = (arrives / exact[c] - 1.0).abs() < most[tier as usize] || (arrives - exact[c]).abs() < 1.0e-3;
                assert!(close, "{alt} m, {up} degrees, tier {tier}: {arrives:.2e} of the light, not {:.2e}", exact[c]);
            }
        }
    }
}

/// By day the air before it is as bright as beside it. The Moon adds its light to that, and its dark
/// side none: there the sky is as blue as if there was no Moon.
#[test]
fn e2e_by_day_the_sky_is_in_front_of_the_moon() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    for up in [60.0, 15.0] {
        let camera = from(45.0, 500.0, up, 0.8);
        // Half of it is lit, from above and from the right.
        let v = view(camera, SIZE, (camera.up() * 0.6 + camera.right() * 0.8).normalize());
        let moon = camera.pos + camera.forward() * FAR;
        let ball = Ball::of(&v, moon);
        let unit = ball.radiance();
        let mut shot = |features| shoot(&mut eng, &v, moon, features, 3);
        let (with, without) = (shot(Features::ATMOSPHERE.with(Features::MOON)), shot(Features::ATMOSPHERE));
        let (mut dark, mut lit) = (0, 0);
        for (x, y) in (2..SIZE.1 - 2).flat_map(|y| (2..SIZE.0 - 2).map(move |x| (x, y))) {
            let at = |dx: i32, dy: i32| ball.meets(pixel_ray(&v, x.wrapping_add_signed(dx), y.wrapping_add_signed(dy)).normalize());
            let around = [at(0, 0), at(2, 0), at(-2, 0), at(0, 2), at(0, -2)];
            let (with, without) = (with.at(x, y), without.at(x, y));
            assert!(without[2] > 0.02 && without[2] > 1.2 * without[0], "that is no blue sky: {without:?}");
            if around.iter().all(|light| *light == Some(0.0)) {
                assert!((0..3).all(|c| (with[c] / without[c] - 1.0).abs() < 0.002), "dark, but {with:?} in a sky of {without:?}");
                dark += 1;
            } else if around.iter().all(|light| light.is_some_and(|light| light > 0.3)) {
                let exact = sun_transmittance(&EARTH, camera.pos, pixel_ray(&v, x, y).normalize(), Quadrature::DEFAULT);
                let light = unit * around[0].expect("the Moon");
                let shares = [0, 1, 2].map(|c| (with[c] - without[c]) as f64 / (light * exact[c]));
                assert!(shares.iter().all(|share| (share - 1.0).abs() < 0.04), "lit, with {shares:?} times its light");
                lit += 1;
            }
        }
        assert!(dark > 3000 && lit > 3000, "{dark} dark pixels and {lit} lit ones");
    }
}

/// From close by it is a ball too, however much of the sky it fills: its edge is where it should be,
/// and inside there is no hole. (Where the day ends there is not right, docs/parts/moon.md.)
#[test]
fn e2e_the_moon_is_round_from_close_by() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut rng = Rng(31);
    for distance in [2.0e6, 3.0e6, 6.0e6, 2.0e7, 1.0e8] {
        for phase in [60.0, 120.0] {
            let towards = rng.direction();
            let [side, _] = across(towards);
            // The camera looks at its edge.
            let sine: f64 = RADIUS / distance;
            let ahead = towards * (1.0 - sine * sine).sqrt() + side * sine;
            let camera = Camera::look_at(towards * 2.0e7, towards * 2.0e7 + ahead, side.cross(towards), (1.2 * sine).min(1.0));
            let v = View { exposure: 100.0, ..view(camera, SIZE, sun_at(towards, phase, rng.range(-PI, PI))) };
            let moon = v.camera.pos + towards * distance;
            let unit = Ball::of(&v, moon).radiance() * v.exposure as f64;
            let shot = shoot(&mut eng, &v, moon, Features::MOON, 0);
            let (mut inside, mut outside) = (0, 0);
            for (x, y) in (0..SIZE.1).flat_map(|y| (0..SIZE.0).map(move |x| (x, y))) {
                let shown = shot.at(x, y)[1] as f64 / unit;
                // How many pixels beside its edge.
                let beside = (pixel_ray(&v, x, y).normalize().dot(towards).acos() - sine.asin()) / pixel_size(&v);
                if beside < -1.5 {
                    // (On the dark side by the light of the Earth.)
                    assert!(shown > 0.0, "{distance:e} m, phase {phase}: a hole at {x} {y}, {shown}");
                    inside += 1;
                } else if beside > 1.5 {
                    assert!(shown < 1.0e-3, "{distance:e} m, phase {phase}: {shown} beside it at {x} {y}");
                    outside += 1;
                }
            }
            assert!(inside > 15_000 && outside > 15_000, "{distance:e} m: {inside} pixels of it, {outside} beside it");
        }
    }
}

/// Two eclipses, every 20 minutes: from which place, when the first line was, and in each line for
/// the sun and for the Moon azimuth and elevation in degrees and the width in arc seconds, without
/// refraction. From the [Jet Propulsion Laboratory](https://ssd.jpl.nasa.gov/horizons/) (DE441).
type Eclipse = ([f64; 3], f64, &'static [[f64; 6]]);
const ECLIPSES: [Eclipse; 2] = [
    // 2024-04-08, 17:17:20 UT on, in Mexico. In the middle one it is total.
    (
        [25.3, -104.1, 1000.0],
        1_712_596_640.0,
        &[
            [122.065_463, 60.155_559, 1915.669, 122.892_778, 60.198_119, 2023.658],
            [129.149_950, 63.838_918, 1915.664, 129.771_173, 63.839_960, 2024.585],
            [138.127_889, 67.121_446, 1915.658, 138.475_729, 67.104_275, 2025.289],
            [149.520_824, 69.804_132, 1915.652, 149.523_103, 69.804_288, 2025.763],
            [163.531_021, 71.620_417, 1915.645, 163.163_200, 71.686_804, 2026.002],
            [179.436_380, 72.300_328, 1915.638, 178.803_085, 72.485_607, 2026.004],
            [195.422_333, 71.716_301, 1915.630, 194.750_945, 72.056_131, 2025.768],
        ],
    ),
    // 2023-10-14, 17:19:30 UT on, off the coast of Nicaragua. In the middle one a ring is left.
    (
        [11.4, -83.1, 0.0],
        1_697_303_970.0,
        &[
            [180.806_736, 70.364_088, 1923.319, 181.191_977, 70.509_532, 1832.691],
            [195.183_409, 69.671_997, 1923.327, 195.415_640, 69.725_940, 1832.750],
            [207.927_974, 67.855_565, 1923.333, 207.928_013, 67.855_108, 1832.599],
            [218.369_693, 65.160_277, 1923.339, 218.142_123, 65.142_241, 1832.239],
            [226.610_345, 61.837_400, 1923.345, 226.197_620, 61.830_801, 1831.676],
        ],
    ),
];

/// How much of a circle of this radius another one leaves uncovered whose middle is so far away.
fn uncovered(radius: f64, other: f64, apart: f64) -> f64 {
    if apart >= radius + other {
        return 1.0;
    }
    if apart <= (radius - other).abs() {
        return if other > radius { 0.0 } else { 1.0 - (other / radius).powi(2) };
    }
    // The part they share: of each circle what is beyond the line through where they meet.
    let segment = |r: f64, to_line: f64| r * r * (to_line / r).acos() - to_line * (r * r - to_line * to_line).sqrt();
    let to_line = (apart * apart + radius * radius - other * other) / (2.0 * apart);
    1.0 - (segment(radius, to_line) + segment(other, apart - to_line)) / (PI * radius * radius)
}

/// The Moon in front of the sun: at every moment of an eclipse it leaves as much of its light as
/// the two circles in the sky say, none of it where it is total, and a ring where it is too small.
#[test]
fn e2e_the_moon_covers_the_sun_in_an_eclipse() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let (mut total, mut ring) = (0, 0);
    for ([lat, lon, alt], start, lines) in ECLIPSES {
        for (n, line) in lines.iter().enumerate() {
            let time = start + 1200.0 * n as f64;
            let looking = |azimuth: f64, elevation: f64| {
                let at = Geodetic::from_degrees(lat, lon, alt);
                Camera::from_geodetic(at, azimuth.to_radians(), elevation.to_radians(), 0.0, 0.8f64.to_radians())
            };
            let [azimuth, elevation, width, moon_azimuth, moon_elevation, moon_width] = *line;
            let camera = looking(azimuth, elevation);
            let apart = (camera.forward() - looking(moon_azimuth, moon_elevation).forward()).length().to_degrees() * 3600.0;
            let exact = uncovered(0.5 * width, 0.5 * moon_width, apart);

            let v = view(camera, SIZE, sun_direction_ecef(time));
            let mut left = |features| light(&v, &shoot(&mut eng, &v, moon_ecef(time), features, 0));
            let (with, without) = (left(Features::SUN.with(Features::MOON)), left(Features::SUN));
            let left = with / without;
            assert!((left - exact).abs() < 0.015, "{lat}, line {n}: {left:.4} of the sun's light is left, not {exact:.4}");
            total += u32::from(exact == 0.0 && left < 1.0e-6);
            ring += u32::from(apart < 5.0 && left > 0.08);
        }
    }
    assert_eq!((total, ring), (1, 1));
}

/// Two cities at the edge of the path of 2024-04-08: latitude, longitude and height, from when to when it was
/// total there by [NASA's table](https://science.nasa.gov/eclipses/future-eclipses/eclipse-2024/where-when/),
/// which is printed to the minute, and how much of the sun's light the engine leaves at the least.
const AT_THE_EDGE: [([f64; 3], [f64; 2], f64); 2] = [
    // Little Rock, 18:51 to 18:54 universal time.
    ([34.75, -92.29, 100.0], [1_712_602_260.0, 1_712_602_440.0], 0.0),
    // Paducah, 19:00 to 19:02.
    ([37.08, -88.60, 100.0], [1_712_602_800.0, 1_712_602_920.0], 5.4e-4),
];

/// A known flaw, held as it is (docs/parts/moon.md). An eclipse is not total everywhere where it was: the Moon
/// stands 7 seconds of arc beside its place on that day and the sun 3, so the path lies 7 to 10 km beside where it
/// was, and all is up to half a minute late. In two cities near its edge it was dark for minutes. In one of
/// them it is here as well, for 84 seconds, and in the other a crescent of the sun remains, 3.2 seconds of arc wide.
/// (Until the sun went the way that the planets and the Moon make it go it was 17 seconds beside its place, and a crescent
/// remained in both: 2.4e-4 and 1.8e-3 of its light. Who mends the rest finds nothing left, and has to say so
/// here and there.)
#[test]
fn e2e_an_eclipse_is_not_total_at_the_edge_of_where_it_was() {
    let _gpu = gpu_lock();
    const SIZE: (u32, u32) = (1200, 800);
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    for ([lat, lon, alt], [from, to], least) in AT_THE_EDGE {
        let pos = geodetic_to_ecef(Geodetic::from_degrees(lat, lon, alt));
        let mut darkest = (1.0, 0.0);
        for time in (-3..=9).map(|n| from + 30.0 * f64::from(n)) {
            let sun = sun_direction_ecef(time);
            let v = view(Camera::look_at(pos, pos + sun * 1.0e9, pos.normalize(), 0.6f64.to_radians()), SIZE, sun);
            let mut left = |features| light(&v, &shoot(&mut eng, &v, moon_ecef(time), features, 0));
            let left = left(Features::SUN.with(Features::MOON)) / left(Features::SUN);
            println!("{lat} {lon}, {:+.0} s: {left:.6}", time - from);
            darkest = if left < darkest.0 { (left, time) } else { darkest };
        }
        let (left, when) = darkest;
        let as_said = if least > 0.0 { (0.5..2.0).contains(&(left / least)) } else { left < 1.0e-6 };
        assert!(as_said, "{lat} {lon}: {left:.6} of the sun's light is left, not {least}");
        assert!((from..to + 90.0).contains(&when), "{lat} {lon}: darkest {:.0} s after it became dark", when - from);
    }
}

/// What the eye gets from its edges and from the one between day and night there: as if the display
/// had pixels so fine that nobody sees them.
#[test]
fn e2e_the_edges_of_the_moon_are_smooth_on_every_display() {
    let _gpu = gpu_lock();
    const FINE: u32 = 8;
    let size = (120u32, 80u32);
    let all = Features::ALL.with(Features::SUN).with(Features::MOON);
    let ground = |up, fov| from(40.0, 100.0, up, fov);
    let sun = |heading: f64, up: f64| {
        let at = Geodetic::from_degrees(40.0, 0.0, 100.0);
        Camera::from_geodetic(at, heading.to_radians(), up.to_radians(), 0.0, 1.0).forward()
    };
    // From where, how bright all is made, where the sun stands, with which parts.
    let views = [
        // By day, in a blue sky. Its dark side is as blue.
        (ground(40.0, 8.0), 1.0, sun(100.0, 35.0), all),
        // Nearly full, to eyes that are used to such a night, and to some that are used to its own light.
        (ground(30.0, 10.0), 2.5e5, sun(190.0, -38.0), all),
        (ground(30.0, 6.0), 12.0, sun(130.0, -40.0), all),
        // A crescent over the horizon when the sun has set, and one in space.
        (ground(8.0, 5.0), 1000.0, sun(10.0, -8.0), all),
        (from(40.0, 2.0e7, 30.0, 5.0), NIGHT_EXPOSURE, sun(60.0, 10.0), Features::MOON),
    ];
    for output in [OutputMode::SdrSrgb, OutputMode::Hdr10Pq] {
        let (mut coarse, mut fine) = (engine(size.0, size.1, output), engine(size.0 * FINE, size.1 * FINE, output));
        for (n, (camera, exposure, sun_dir, features)) in views.into_iter().enumerate() {
            if output == OutputMode::Hdr10Pq && exposure < 1.0e5 {
                continue; // a hundredth of what such a display can do
            }
            let towards = (camera.forward() + camera.up() * 0.011 + camera.right() * 0.007).normalize();
            let v = View { exposure, ..view(camera, size, sun_dir) };
            let seen = |view: &View| frame(view, Some(camera.pos + towards * FAR), features, 3, output);
            let shown = displayed(&mut coarse, &seen(&v));
            // The same night with its disc behind the viewer.
            let without = displayed(&mut coarse, &change(seen(&v), DISC, |[x, y, z, light]| [-x, -y, -z, light]));
            let large = displayed(&mut fine, &seen(&View { width: size.0 * FINE, height: size.1 * FINE, ..v }));
            let mut covered = 0;
            for (i, (shown, without)) in shown.iter().zip(&without).enumerate() {
                let (x, y) = (i as u32 % size.0 * FINE, i as u32 / size.0 * FINE);
                let pixels = (0..FINE * FINE).map(|p| large[((y + p / FINE) * size.0 * FINE + x + p % FINE) as usize]);
                let mean = pixels.sum::<f64>() / (FINE * FINE) as f64;
                assert!((shown - mean).abs() < 0.12, "{output:?}, view {n}, pixel {i}: {shown:.3} of white, to the eye {mean:.3}");
                covered += u32::from((mean - without).abs() > 0.01);
            }
            assert!((5..1000).contains(&covered), "{output:?}, view {n}: {covered} pixels show it");
        }
    }
}

/// Green light of every pixel as a display gives it off, 1 = the most there is.
fn displayed(eng: &mut Engine, frame: &Frame) -> Vec<f64> {
    eng.render(frame).expect("render");
    let green = eng.pixels().chunks_exact(4).map(|p| match eng.output() {
        OutputMode::SdrSrgb => {
            let c = p[1] as f64 / 255.0;
            if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        }
        _ => {
            // SMPTE ST 2084, from code to light.
            let code = (u32::from_le_bytes([p[0], p[1], p[2], p[3]]) >> 10 & 1023) as f64 / 1023.0;
            let e = code.powf(1.0 / 78.84375);
            ((e - 0.8359375).max(0.0) / (18.8515625 - 18.6875 * e)).powf(1.0 / 0.1593017578125)
        }
    });
    green.collect()
}

/// But for its light, which is everywhere, it changes nothing, whatever else is on: every pixel further
/// from it than its edge stays the same, bit for bit.
#[test]
fn e2e_the_disc_of_the_moon_changes_only_the_pixels_it_covers() {
    let _gpu = gpu_lock();
    let everything = Features::ALL.with(Features::SUN).with(Features::AURORA).with(Features::DITHER);
    let mut rng = Rng(23);
    for output in [LINEAR, OutputMode::SdrSrgb, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq] {
        let mut eng = engine(SIZE.0, SIZE.1, output);
        for (n, features) in [Features::NONE, Features::ALL, everything].into_iter().enumerate() {
            for (alt, up) in [(500.0, 15.0), (300_000.0, -10.0), (2.0e7, 20.0)] {
                let camera = from(66.0, alt, up, 40.0);
                let (x, y) = (rng.range(0.2, 0.8) * SIZE.0 as f64, rng.range(0.1, 0.4) * SIZE.1 as f64);
                let towards = screen_ray(&view(camera, SIZE, DVec3::X), x, y).normalize();
                // Anywhere, but far below the horizon: in a dark sky the Moon shows all it changes.
                let sun = |rng: &mut Rng| sun_at(towards, rng.range(10.0, 130.0), rng.range(-PI, PI));
                let sun_dir = (0..1000).map(|_| sun(&mut rng)).find(|sun| sun.dot(camera.pos.normalize()) < -0.4).expect("a night");
                let v = View { exposure: [10.0, 30.0, NIGHT_EXPOSURE][n], ..view(camera, SIZE, sun_dir) };
                let mut shot = |moon: DVec3, features: Features| {
                    let moon = camera.pos + moon * FAR;
                    let mut frame = frame(&v, Some(moon), features, 1, output);
                    if features.contains(Features::MOON) {
                        let by_day = pack_moonlight(&View { exposure: DAY_EXPOSURE, ..v }, moon, output);
                        frame = change(frame, LIGHT, |_| by_day);
                    }
                    eng.render(&frame).expect("render");
                    eng.pixels().to_vec()
                };
                let without = shot(towards, features);
                let with = shot(towards, features.with(Features::MOON));
                // Behind the viewer it is not in the picture, though its program is the same.
                let behind = shot(-towards, features.with(Features::MOON));
                assert!(behind == without, "{output:?}, {features:?}, {alt} m: a Moon behind the viewer shows");
                let size = with.len() / (SIZE.0 * SIZE.1) as usize;
                let mut covered = 0;
                for (i, (a, b)) in with.chunks_exact(size).zip(without.chunks_exact(size)).enumerate() {
                    if a != b {
                        let gap = (pixel_ray(&v, i as u32 % SIZE.0, i as u32 / SIZE.0).normalize() - towards).length();
                        assert!(
                            gap < (RADIUS / FAR).max(0.7 * pixel_size(&v)) + pixel_size(&v),
                            "{output:?}, {features:?}, {alt} m: pixel {i}"
                        );
                        covered += 1;
                    }
                }
                assert!((1..=14).contains(&covered), "{output:?}, {features:?}, {alt} m: {covered} pixels show it");
            }
        }
    }
}

/// The Earth lights what the sun does not, seen best shortly before and after new Moon: as much as
/// it sends there at its own phase. To eyes that are used to the night it stays a glimmer, for the
/// crescent beside it to be one.
#[test]
fn e2e_the_earth_shines_on_the_dark_side_of_the_moon() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut rng = Rng(5);
    let mut before = 0.0;
    for phase in [30.0, 80.0, 100.0, 120.0, 140.0, 160.0, 175.0] {
        let (mut v, moon) = in_space(&mut rng, SIZE, (0.5, 0.5), FAR, 40.0, phase);
        v.exposure = 1000.0;
        let ball = Ball::of(&v, moon);
        // How bright the Moon is under the full Earth, whose geometric albedo is 0.434 (NASA), and
        // how that goes down with the phase of the Earth, which is what the Moon's is not (Mallama
        // and Hilton, *Computing apparent planetary magnitudes for The Astronomical Almanac*, 2018).
        let of_earth = 0.434 * (6_371.0e3 / FAR).powi(2);
        let earth = 180.0 - phase;
        let law = 10f64.powf(-0.4 * (-1.060e-3 * earth + 2.054e-4 * earth * earth));
        let of_moon = light_of(-12.73) / (RADIUS / FAR).powi(2);
        let exact = SUN as f64 / PI * of_moon * of_earth * law;
        for exposure in [1000.0, NIGHT_EXPOSURE] {
            v.exposure = exposure;
            let shot = shoot(&mut eng, &v, moon, Features::MOON, 0);
            let (mut least, mut most) = (f64::MAX, 0.0f64);
            for (i, rgba) in shot.rgba.iter().enumerate() {
                let (x, y) = (i as u32 % SIZE.0, i as u32 / SIZE.0);
                let at = |dx: i32, dy: i32| {
                    pixel_ray(&v, (x as i32 + dx).clamp(0, 239) as u32, (y as i32 + dy).clamp(0, 159) as u32).normalize()
                };
                // Well inside the dark side.
                if [(0, 0), (2, 0), (-2, 0), (0, 2), (0, -2)].iter().all(|(dx, dy)| ball.meets(at(*dx, *dy)) == Some(0.0)) {
                    (least, most) = (least.min(rgba[1] as f64), most.max(rgba[1] as f64));
                }
            }
            let what = format!("phase {phase}, exposure {exposure}: {least:.5} to {most:.5}");
            assert!(least > 0.0 && most < 1.01 * least, "{what}: not even");
            if exposure == NIGHT_EXPOSURE {
                assert!(most < 0.051 && least > before, "{what}: no glimmer, or no more than before");
                before = least;
            } else {
                let exact = exact * exposure as f64;
                // (What a thin Earth sends is not worth more: a few thousandths of the glimmer.)
                assert!((least - exact).abs() < 0.08 * exact + 0.0002, "{what}, not {exact:.5}");
            }
        }
    }
    assert!(before > 0.049, "the darkest night's glimmer is {before}");
}

/// Off, or without a place, there is no Moon: not in the picture, not in what is sent to the GPU, and
/// not in its program. A place that is none, or in which the viewer stands, is the same.
#[test]
fn e2e_a_moon_that_is_off_or_nowhere_is_not_there() {
    let camera = from(40.0, 100.0, 30.0, 40.0);
    let v = view(camera, SIZE, camera.up());
    let there = camera.pos + camera.forward() * FAR;
    for output in [LINEAR, OutputMode::SdrSrgb, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq] {
        for features in [Features::NONE, Features::ALL, Features::ALL.with(Features::SUN).with(Features::DITHER)] {
            let sent = |moon, features| {
                let frame = frame(&v, moon, features, 2, output);
                let [packet] = frame.packets() else { panic!("one draw") };
                (packet.key, packet.push[..packet.push_len as usize].to_vec())
            };
            let with = features.with(Features::MOON);
            let without = sent(None, features);
            assert_eq!(without.1.len(), 80);
            assert_eq!(sent(Some(there), features), without, "{features:?}, {output:?}: off");
            let nowhere = [DVec3::X * f64::NAN, DVec3::X * f64::INFINITY, DVec3::X * f64::MAX, camera.pos, camera.pos + DVec3::Z * 1.0e6];
            for moon in nowhere.map(Some).into_iter().chain([None]) {
                assert_eq!(sent(moon, with), without, "{features:?}, {output:?}: at {moon:?}");
            }
            let there = sent(Some(there), with);
            assert_eq!((there.1.len(), &there.1[..80]), (112, &without.1[..]), "{features:?}, {output:?}: it changes something else");
            assert_ne!(there.0, without.0);
        }
    }
}

/// With the Moon a frame is the same one draw, of 112 bytes. Whoever turns around, and has it in the
/// picture or not, waits for no new program and makes nobody ask for memory.
#[test]
fn e2e_a_moon_adds_some_bytes_and_no_draw_no_program_and_no_allocation() {
    let _gpu = gpu_lock();
    assert!(heap_tracking_active(), "the counting allocator must be installed for this test to mean anything");
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::SdrSrgb);
    let mut frame = Frame::new();
    let place = Geodetic::from_degrees(40.0, 0.0, 100.0);
    let settings = Settings { features: Features::ALL.with(Features::MOON), tier: 1, output: OutputMode::SdrSrgb };
    let (mut before, mut pictures) = (None, 0);
    for n in 0..60 {
        let time = 1_711_411_200.0 + n as f64;
        let camera = Camera::from_geodetic(place, n as f64 * 0.105, 0.7, 0.0, 0.8);
        // (So bright that the Moon is white, and the night by its light still black.)
        let v = View { exposure: 1000.0, ..view(camera, SIZE, sun_direction_ecef(time)) };
        let scope = AllocScope::begin();
        build_frame_with(&mut frame, &v, &Scene { moon: Some(moon_ecef(time)), ..Scene::default() }, &settings).unwrap();
        let s = eng.render(&frame).unwrap();
        assert_eq!((s.passes, s.draw_calls, s.vertices, s.pipeline_binds), (1, 1, 3, 1), "frame {n}");
        assert_eq!((s.push_constant_bytes, s.upload_bytes), (112, 0), "frame {n}");
        if n > 0 {
            assert_eq!((s.pipelines_created, s.heap_allocs, scope.allocs()), (0, 0, 0), "frame {n}");
        }
        let white = eng.pixels().chunks_exact(4).any(|p| p[..3] == [255; 3]);
        pictures += u32::from(before.is_some_and(|before| before != white));
        before = Some(white);
    }
    assert_eq!(pictures, 2, "it comes into the picture once and leaves it once");
}
