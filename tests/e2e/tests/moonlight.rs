//! Moonlight (docs/parts/moon.md): how much of it comes to the ground and into the air, from where, and
//! what eyes make of it. Judged by published magnitudes, by the reference for the atmosphere, in `f64`,
//! with the Moon as its sun, and by the day.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Engine, Scene, Settings, build_frame_with};
use atlas_frame::{Features, Frame, OutputMode, View};
use atlas_geo::{Geodetic, WGS84_A, WGS84_B, ecef_to_geodetic, enu_basis, geodetic_to_ecef};
use atlas_geo::{moon::moon_ecef, ray_ellipsoid, sun::sun_direction_ecef};
use atlas_globe::look::{DAY_EXPOSURE, NIGHT_EXPOSURE, brightest, exposure_for, light_in_view, light_in_view_with};
use atlas_globe::{ALBEDO, MAX_TIER};
use atlas_math::DVec3;
use e2e::atmosphere_reference::{EARTH, Quadrature, pixel_dir, pixels};
use e2e::{Rng, SUN, engine, globe_frame, gpu_lock, light_of};
use std::f64::consts::PI;

const SIZE: (u32, u32) = (64, 48);
const LINEAR: OutputMode = OutputMode::LinearHdr;
/// The Moon's mean distance and radius, metres.
const FAR: f64 = 384_400.0e3;
const RADIUS: f64 = 1_737_400.0;
const NIGHT: Features = Features::ATMOSPHERE.with(Features::MOON);

/// How much of the sun's illuminance the Moon gives from its mean distance at a phase angle in degrees:
/// the sun has a magnitude of -26.74, the full Moon one of -12.73, and less at other times (Allen,
/// *Astrophysical Quantities*). Of the 133 300 lx of the sun that is 0.33 lx at full Moon.
fn published(phase: f64) -> f64 {
    10f64.powf(-0.4 * (26.74 - 12.73 + 0.026 * phase + 4.0e-9 * phase.powi(4)))
}

/// A direction in the sky over a place: degrees above its horizon, and from north through east.
fn over(place: Geodetic, elevation: f64, azimuth: f64) -> DVec3 {
    let (east, north, up) = enu_basis(place.lat, place.lon);
    let (e, a) = (elevation.to_radians(), azimuth.to_radians());
    up * e.sin() + (north * a.cos() + east * a.sin()) * e.cos()
}

/// Where the sun is if it stands this high, and lights a Moon in this direction at this phase angle.
fn sun_for(place: Geodetic, moon: DVec3, phase: f64, elevation: f64) -> DVec3 {
    let up = enu_basis(place.lat, place.lon).2;
    let (q, full, high) = (moon.dot(up), phase.to_radians().cos(), elevation.to_radians().sin());
    let b = (high + q * full) / (1.0 - q * q);
    let a = -full - b * q;
    let rest = 1.0 - (a * a + b * b + 2.0 * a * b * q);
    assert!(rest >= 0.0, "no sun stands {elevation} degrees high there with a Moon at a phase of {phase}");
    moon * a + up * b + moon.cross(up).normalize() * rest.sqrt()
}

/// The same with the sun straight below the Moon, as low as it can be then.
fn sun_below(place: Geodetic, moon: DVec3, phase: f64) -> DVec3 {
    let up = enu_basis(place.lat, place.lon).2;
    let (sin, cos) = phase.to_radians().sin_cos();
    moon * -cos + (moon * moon.dot(up) - up).normalize() * sin
}

/// A night or a dusk: a view, and where the Moon is.
struct Night {
    name: &'static str,
    view: View,
    moon: DVec3,
}

impl Night {
    /// From a place, looking there, with a Moon that stands so over the ground below (elevation and azimuth)
    /// in this phase, and a sun at this elevation.
    fn new(name: &'static str, place: [f64; 3], look: [f64; 3], moon: [f64; 2], phase: f64, sun: f64) -> Self {
        let [lat, lon, alt] = place;
        let at = Geodetic::from_degrees(lat, lon, alt);
        let [heading, pitch, fov] = look.map(f64::to_radians);
        let camera = Camera::from_geodetic(at, heading, pitch, 0.0, fov);
        let ground = geodetic_to_ecef(Geodetic { height: 0.0, ..at });
        let towards = over(at, moon[0], moon[1]);
        let sun_dir = sun_for(at, towards, phase, sun);
        let (width, height) = SIZE;
        let view = View { camera, width, height, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: 1.0 };
        let mut night = Self { name, view, moon: ground + towards * FAR };
        // From far away the last glow around the Earth keeps the eyes from getting used to the night, and
        // whoever wants to see it says so.
        night.view.exposure = if alt < 1.0e6 { night.eyes() } else { 2.5e5 };
        night
    }

    /// The exposure that eyes find there.
    fn eyes(&self) -> f32 {
        exposure_for(light_in_view_with(&self.view, NIGHT, Some(self.moon)))
    }

    /// The same view with a sun where the Moon is, seen from the ground below, that has its light.
    fn by_moonlight(&self) -> View {
        let below = Geodetic { height: 0.0, ..ecef_to_geodetic(self.view.camera.pos) };
        let way = self.moon - geodetic_to_ecef(below);
        let sun_dir = way.normalize();
        let phase = (-sun_dir.dot(self.view.sun_dir)).clamp(-1.0, 1.0).acos().to_degrees();
        let share = published(phase) * (FAR / way.length()).powi(2);
        View { sun_dir, sun_illuminance: (SUN as f64 * share) as f32, ..self.view }
    }

    fn frame(&self, features: Features, tier: u8, output: OutputMode) -> Frame {
        let mut frame = Frame::new();
        let scene = Scene { moon: Some(self.moon), ..Scene::default() };
        build_frame_with(&mut frame, &self.view, &scene, &Settings { features, tier, output }).expect("frame");
        frame
    }

    /// Pixels to judge: every third, but for those at the edge of the ground, where less than a
    /// pixel decides what is there, and those around the Moon.
    fn judged(&self) -> Vec<(u32, u32)> {
        let v = &self.view;
        let dir = |x: u32, y: u32| pixel_dir(v, x as f64 + 0.5, y as f64 + 0.5);
        let ground = |x: u32, y: u32| ray_ellipsoid(v.camera.pos, dir(x, y)).is_some_and(|(near, _)| near > 0.0);
        let towards = (self.moon - v.camera.pos).normalize();
        let pixel = 2.0 * (v.camera.fov_y * 0.5).tan() / v.height as f64;
        let good = |&(x, y): &(u32, u32)| {
            [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)].iter().all(|&(a, b)| ground(a, b) == ground(x, y))
                && (dir(x, y) - towards).length() > RADIUS / FAR + 2.0 * pixel
        };
        (1..SIZE.1).step_by(3).flat_map(|y| (1..SIZE.0).step_by(3).map(move |x| (x, y))).filter(good).collect()
    }
}

/// The pixels of a frame, as numbers.
fn shown(eng: &mut Engine, frame: &Frame) -> Vec<[f64; 3]> {
    eng.render(frame).expect("render");
    let half = |p: &[u8], c: usize| light_of([p[2 * c], p[2 * c + 1]]) as f64;
    eng.pixels().chunks_exact(8).map(|p| [half(p, 0), half(p, 1), half(p, 2)]).collect()
}

/// From the ground, from an aircraft and from space, near the Moon and away from it, when the sun is far
/// away and when it has just set.
fn nights() -> Vec<Night> {
    let n = Night::new;
    // The ground has no light but the Moon's as soon as the sun is below its horizon. The sky has, but there is
    // hardly any of that between the eyes and the feet. (Eyes would not see it yet: these come out of the dark.)
    let mut feet = n("at one's feet when the sun has just set", [48.0, 0.0, 2.0], [0.0, -80.0, 40.0], [20.0, 100.0], 25.0, -1.5);
    feet.view.exposure = 2.5e5;
    vec![
        feet,
        n("a dusk from above", [45.0, 10.0, 3_000.0], [200.0, -40.0, 60.0], [60.0, 250.0], 60.0, -10.0),
        n("beside a full Moon", [45.0, 10.0, 100.0], [180.0, 35.0, 50.0], [45.0, 170.0], 10.0, -40.0),
        n("away from it", [45.0, 10.0, 100.0], [0.0, 25.0, 60.0], [45.0, 170.0], 10.0, -40.0),
        n("a low Moon", [-20.0, 100.0, 100.0], [90.0, 5.0, 50.0], [6.0, 100.0], 25.0, -28.0),
        n("a half Moon", [55.0, -3.0, 2_000.0], [200.0, 5.0, 60.0], [30.0, 230.0], 90.0, -40.0),
        n("a crescent", [10.0, 0.0, 100.0], [270.0, 10.0, 60.0], [18.0, 260.0], 140.0, -19.5),
        n("from an aircraft", [60.0, 30.0, 10_000.0], [0.0, -15.0, 60.0], [50.0, 100.0], 30.0, -30.0),
        n("the edge of the Earth", [45.0, 0.0, 400_000.0], [90.0, -19.0, 12.0], [40.0, 120.0], 20.0, -45.0),
        n("the night side from far away", [20.0, -80.0, 12_756_000.0], [0.0, -89.9, 30.0], [70.0, 200.0], 15.0, -70.0),
        n("a Moon that has set", [45.0, 10.0, 100.0], [180.0, 20.0, 50.0], [-6.0, 170.0], 20.0, -13.0),
        n("dusk with a full Moon", [48.0, 0.0, 100.0], [250.0, 8.0, 60.0], [12.0, 100.0], 3.0, -12.0),
        n("a late dusk", [-33.0, 0.0, 10_000.0], [300.0, 5.0, 60.0], [14.0, 100.0], 12.0, -13.0),
    ]
}

/// How far a pixel is off, in the worst of its colours: of what should be there, or of a hundredth of
/// white if that is less.
fn off(shown: [f64; 3], truth: [f64; 3]) -> f64 {
    (0..3).map(|c| (shown[c] - truth[c]).abs() / truth[c].max(0.01)).fold(0.0, f64::max)
}

/// The largest of these and their mean.
fn worst_and_mean(errors: impl Iterator<Item = f64>) -> (f64, f64) {
    let all: Vec<f64> = errors.collect();
    (all.iter().copied().fold(0.0, f64::max), all.iter().sum::<f64>() / all.len() as f64)
}

/// The ground straight below, without air: it gets as much light as published, less for every degree
/// after full Moon and by the square of the distance, and from where the Moon stands over that ground,
/// not over the middle of the Earth. When it has set there is none.
#[test]
fn e2e_moonlight_is_as_bright_as_published() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut rng = Rng(17);
    let (mut lit, mut dark) = (0, 0);
    for phase in [1.0, 20.0, 45.0, 70.0, 90.0, 110.0, 130.0, 150.0] {
        for elevation in [85.0f64, 50.0, 25.0, 10.0, 3.0, 0.5, -0.5, -20.0] {
            let at = Geodetic::from_degrees(rng.range(-85.0, 85.0), rng.range(-180.0, 180.0), 10f64.powf(rng.range(1.0, 7.3)));
            let towards = over(at, elevation, rng.range(0.0, 360.0));
            let sun_dir = sun_below(at, towards, phase);
            if sun_dir.dot(enu_basis(at.lat, at.lon).2) > -0.002 {
                continue; // it is day
            }
            let distance = rng.range(356_500.0e3, 406_700.0e3);
            let camera = Camera::from_geodetic(at, rng.range(0.0, 2.0 * PI), -0.5 * PI, 0.0, 0.01);
            let (width, height) = SIZE;
            let view = View { camera, width, height, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: NIGHT_EXPOSURE };
            let night = Night { name: "", view, moon: geodetic_to_ecef(Geodetic { height: 0.0, ..at }) + towards * distance };
            let image = shown(&mut eng, &night.frame(Features::MOON, 0, LINEAR));

            let ray = pixel_dir(&view, 32.5, 24.5);
            let (near, _) = ray_ellipsoid(camera.pos, ray).expect("the ground below");
            let point = ecef_to_geodetic(camera.pos + ray * near);
            let falls = enu_basis(point.lat, point.lon).2.dot(towards).max(0.0);
            let light = SUN as f64 / PI * published(phase) * (FAR / distance).powi(2) * NIGHT_EXPOSURE as f64;
            for (shown, albedo) in image[(24 * SIZE.0 + 32) as usize].into_iter().zip(ALBEDO) {
                // (It comes from up to 0.1 degrees beside: the shader has its direction in the space in which
                // the Earth is a ball.)
                let (shown, exact) = (shown / (albedo * light), falls);
                let close = (shown - exact).abs() <= 0.001 * exact + 0.1f64.to_radians();
                assert!(close && (elevation > -0.2 || shown == 0.0), "phase {phase}, {elevation} degrees high: {shown:.5}, not {exact:.5}");
            }
            (lit, dark) = (lit + u32::from(falls > 0.0), dark + u32::from(falls == 0.0));
        }
    }
    println!("{lit} grounds in moonlight, {dark} without");
    assert!(lit > 30 && dark > 10);
}

/// What the ground and the air make of it is what they would make of a sun there with as much light, and
/// at dusk that is added to what is left of the sun's. With so many steps that they make no
/// difference, against the reference.
#[test]
fn e2e_moonlight_is_what_a_sun_there_would_give() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut both = 0;
    for night in nights() {
        let at = night.judged();
        let sun = pixels(&EARTH, &night.view, &at, Quadrature::DEFAULT);
        let moon = pixels(&EARTH, &night.by_moonlight(), &at, Quadrature::DEFAULT);
        let mut frame = night.frame(NIGHT, 3, LINEAR);
        let mut fine = frame.packets()[0];
        (fine.key.spec[2], fine.key.spec[3]) = (1024, 128);
        frame.push(fine).expect("room for a second packet, drawn over the first");
        let image = shown(&mut eng, &frame);
        let errors = at.iter().zip(sun.iter().zip(&moon)).map(|(&(x, y), (sun, moon))| {
            both += u32::from(sun.rgb[2] > 0.001 && moon.rgb[2] > 0.001);
            off(image[(y * SIZE.0 + x) as usize], [0, 1, 2].map(|c| sun.rgb[c] + moon.rgb[c]))
        });
        let (worst, mean) = worst_and_mean(errors);
        println!("{:30} {} pixels, off by {:.3}%, {:.3}% on average", night.name, at.len(), 100.0 * worst, 100.0 * mean);
        assert!(at.len() > 300 && worst < 0.01 && mean < 0.0012, "{}: off by {worst:.5}, {mean:.5} on average", night.name);
        assert!(moon.iter().any(|ray| ray.rgb[2] > 0.001), "{}: there is no moonlight in it", night.name);
    }
    assert!(both > 60, "{both} pixels with the light of both");
}

/// The same with the few steps of every tier, held against two pictures of it with one light each.
#[test]
fn e2e_the_light_of_sun_and_moon_adds_up_in_every_tier() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    for night in nights() {
        let at = night.judged();
        for tier in 0..=MAX_TIER {
            let both = shown(&mut eng, &night.frame(NIGHT, tier, LINEAR));
            let mut alone = |view: &View| shown(&mut eng, &globe_frame(view, Features::ATMOSPHERE, tier, LINEAR));
            let (sun, moon) = (alone(&night.view), alone(&night.by_moonlight()));
            let (worst, _) = worst_and_mean(at.iter().map(|&(x, y)| {
                let i = (y * SIZE.0 + x) as usize;
                off(both[i], [0, 1, 2].map(|c| sun[i][c] + moon[i][c]))
            }));
            assert!(worst < 0.005, "{}, tier {tier}: off by {worst:.5}", night.name);
        }
    }
}

/// The three colours of every pixel in steps of the output, or in ten-thousandths of white where it has
/// none.
fn steps(eng: &mut Engine, frame: &Frame) -> Vec<[i64; 3]> {
    eng.render(frame).expect("render");
    let ten_bits = |p: &[u8]| {
        let word = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
        [0, 10, 20].map(|shift| (word >> shift & 1023) as i64)
    };
    match eng.output() {
        OutputMode::LinearHdr => shown(eng, frame).into_iter().map(|p| p.map(|c| (c * 1.0e4).round() as i64)).collect(),
        OutputMode::SdrSrgb => eng.pixels().chunks_exact(4).map(|p| [0, 1, 2].map(|c| p[c] as i64)).collect(),
        _ => eng.pixels().chunks_exact(4).map(ten_bits).collect(),
    }
}

/// By day there is none: the picture is, bit for bit, the one without a Moon. While eyes open in the
/// dark it begins before anybody sees it.
#[test]
fn e2e_moonlight_begins_before_it_can_be_seen() {
    let _gpu = gpu_lock();
    let parts = Features::ALL.with(Features::MOON);
    // Down to the ground, with its bright lines, and up to the sky, away from the Moon.
    let place = [40.0, 0.0, 3_000.0];
    let looks = [[0.0, -40.0, 60.0], [0.0, 15.0, 60.0]];
    for output in [LINEAR, OutputMode::SdrSrgb, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq] {
        let mut eng = engine(SIZE.0, SIZE.1, output);
        for look in looks {
            let mut night = Night::new("", place, look, [55.0, 180.0], 5.0, -55.0);
            let sent = |frame: &Frame| {
                let push = &frame.packets()[0].push;
                [96, 100, 104, 108].map(|at| f32::from_ne_bytes(push[at..at + 4].try_into().expect("four bytes")))
            };
            // While there is none it is said to come from where the sun is. So nobody looks for it where the sun does
            // not shine, and a day costs nothing.
            night.view.exposure = DAY_EXPOSURE;
            let [x, y, z, _] = sent(&night.frame(parts, 1, output)).map(f64::from);
            let to_sun = night.view.sun_dir.mul_elem(DVec3::new(1.0, 1.0, WGS84_A / WGS84_B)).normalize();
            assert!((DVec3::new(x, y, z) - to_sun).length() < 1.0e-6, "{output:?}: by day it comes from {x} {y} {z}");
            let mut at = |exposure: f32| {
                night.view.exposure = exposure;
                let frame = night.frame(parts, 1, output);
                (sent(&frame)[3], steps(&mut eng, &frame))
            };
            let (none, some) = (at(DAY_EXPOSURE), at(NIGHT_EXPOSURE));
            assert!(none.0 == 0.0 && (2.0e-6..3.0e-6).contains(&some.0), "{output:?}: {} by day, {} by night", none.0, some.0);
            let (mut before, mut after) = (DAY_EXPOSURE, NIGHT_EXPOSURE);
            while after / before > 1.0001 {
                let middle = (before * after).sqrt();
                (before, after) = if at(middle).0 == 0.0 { (middle, after) } else { (before, middle) };
            }
            let (before, after) = (at(before).1, at(after).1);
            let leap = before.iter().zip(&after).flat_map(|(a, b)| [0, 1, 2].map(|c| (a[c] - b[c]).abs())).max().expect("pixels");
            // A step of an output for the light of day, and with ten bits for high dynamic range as many as
            // there are up to 0.002 cd/m^2.
            let most = if output == OutputMode::Hdr10Pq { 9 } else { 1 };
            assert!(leap <= most, "{output:?}, {look:?}: it begins with a leap of {leap} steps");
        }
        // By day, with the Moon behind the viewer.
        let day = Night::new("", place, [0.0, 0.0, 60.0], [20.0, 180.0], 60.0, 35.0);
        let without = steps(&mut eng, &globe_frame(&day.view, Features::ALL, 1, output));
        assert_eq!(day.view.exposure, DAY_EXPOSURE);
        assert!(steps(&mut eng, &day.frame(parts, 1, output)) == without, "{output:?}: the Moon changes the day");
    }
}

/// To eyes that are used to it a night by full Moon looks like a day with the sun where the Moon is, half
/// as bright. The part counts when it is on and there is a Moon, and by day it does not.
#[test]
fn e2e_a_night_by_full_moon_is_half_as_bright_as_a_day() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut moonlit = 0;
    for night in nights() {
        let dark = light_in_view(&night.view, NIGHT);
        assert_eq!(light_in_view_with(&night.view, NIGHT, None), dark);
        assert_eq!(light_in_view_with(&night.view, NIGHT.without(Features::MOON), Some(night.moon)), dark);
        let light = light_in_view_with(&night.view, NIGHT, Some(night.moon));
        assert!(light >= dark, "{}: it takes light away", night.name);
        if light == dark {
            continue; // there is more than moonlight, or too little of it
        }
        let day = View { sun_illuminance: SUN, ..night.by_moonlight() };
        let day = View { exposure: exposure_for(brightest(&day)), ..day };
        let by_day = shown(&mut eng, &globe_frame(&day, Features::ATMOSPHERE, 1, LINEAR));
        let by_night = shown(&mut eng, &night.frame(NIGHT, 1, LINEAR));
        let mut seen = 0;
        for (x, y) in night.judged() {
            let i = (y * SIZE.0 + x) as usize;
            for c in 0..3 {
                if by_day[i][c] > 0.01 {
                    let share = by_night[i][c] / by_day[i][c];
                    assert!((0.49..0.51).contains(&share), "{}, {x} {y}: {share:.4} of the day", night.name);
                    seen += 1;
                }
            }
        }
        assert!(seen > 300, "{}: {seen}", night.name);
        moonlit += 1;
    }
    assert!(moonlit >= 4, "{moonlit}");
}

/// A month, minute by minute, in four places: the Moon rises and sets, waxes and wanes, and the light
/// that eyes follow never leaps. It changes no faster than at dusk.
#[test]
fn e2e_eyes_follow_the_moon_without_a_leap() {
    for (lat, lon, heading) in [(0.0, 0.0, 90.0f64), (40.0, 0.0, 0.0), (-55.0, 100.0, 270.0), (69.6, 19.0, 180.0)] {
        let camera = Camera::from_geodetic(Geodetic::from_degrees(lat, lon, 100.0), heading.to_radians(), 0.2, 0.0, 1.0);
        let (mut last, mut worst, mut minutes) = ((0.0, false), 1.0f64, 0);
        for minute in 0..42_524 {
            let time = 1_711_411_200.0 + 60.0 * minute as f64;
            let sun_dir = sun_direction_ecef(time);
            let (width, height) = SIZE;
            let view = View { camera, width, height, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: 1.0 };
            let light = light_in_view_with(&view, NIGHT, Some(moon_ecef(time)));
            let by_moon = light > light_in_view(&view, NIGHT);
            if minute > 0 && (by_moon || last.1) {
                worst = worst.max(light / last.0).max(last.0 / light);
            }
            last = (light, by_moon);
            minutes += u32::from(by_moon);
        }
        assert!(minutes > 600 && worst < 1.25, "{lat} {lon}: {minutes} minutes by moonlight, a leap of {worst:.3}");
    }
}

/// From full Moon on eyes open further every night. From two days before half Moon on, or a little later, they
/// cannot open any more.
#[test]
fn e2e_the_nights_get_darker_until_eyes_are_wide_open() {
    let at = Geodetic::from_degrees(45.0, 10.0, 100.0);
    let camera = Camera::from_geodetic(at, 0.0, 0.4, 0.0, 1.0);
    let moon = over(at, 45.0, 170.0);
    let place = geodetic_to_ecef(Geodetic { height: 0.0, ..at }) + moon * FAR;
    let exposure = |phase: f64| {
        let (width, height) = SIZE;
        let sun_dir = sun_below(at, moon, phase);
        let view = View { camera, width, height, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: 1.0 };
        exposure_for(light_in_view_with(&view, NIGHT, Some(place)))
    };
    // As white as a sunlit surface by day, and half of that.
    let full = 1.0 / (2.0 * published(0.0));
    assert!((exposure(0.0) as f64 / full - 1.0).abs() < 0.01, "{} by full Moon, not {full}", exposure(0.0));
    let mut last = 0.0;
    for phase in 0..64 {
        let now = exposure(phase as f64);
        assert!(now > last && now < NIGHT_EXPOSURE, "{phase} degrees after full Moon: {now} after {last}");
        last = now;
    }
    for phase in [70.0, 90.0, 110.0] {
        assert_eq!(exposure(phase), NIGHT_EXPOSURE, "{phase} degrees after full Moon");
    }
}

/// (A trial, not for the engine.) By day, with a Moon that sends no light: which of twelve ways to write the same sum gives the
/// picture without a Moon, bit for bit?
#[test]
fn e2e_trial_ways_that_are_the_same_without_a_moon() {
    let _gpu = gpu_lock();
    let with = |frame: &Frame, way: u32| {
        let mut packet = frame.packets()[0];
        packet.key.spec[6] = way;
        let mut changed = Frame::new();
        changed.target = frame.target;
        changed.push(packet).expect("frame");
        changed
    };
    for output in [LINEAR, OutputMode::SdrSrgb, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq] {
        let mut eng = engine(SIZE.0, SIZE.1, output);
        for way in 1..=12 {
            let (mut other, mut most, mut all, mut places) = (0, 0, 0, String::new());
            for (sun, look) in [
                (35.0, [0.0, 0.0, 60.0]),
                (35.0, [0.0, -40.0, 60.0]),
                (38.0, [90.0, -90.0, 60.0]),
                (12.0, [180.0, 5.0, 60.0]),
                (3.0, [40.0, -5.0, 60.0]),
            ] {
                for height in [3_000.0, 400_000.0, 2.5e6] {
                    let mut day = Night::new("", [40.0, 0.0, height], look, [20.0, 180.0], 60.0, sun);
                    day.view.exposure = DAY_EXPOSURE;
                    let raw = |eng: &mut Engine, frame: &Frame| {
                        eng.render(frame).expect("render");
                        eng.pixels().to_vec()
                    };
                    let a = raw(&mut eng, &with(&day.frame(Features::ALL.with(Features::MOON), 1, output), way));
                    let b = raw(&mut eng, &with(&globe_frame(&day.view, Features::ALL, 1, output), way));
                    // (Four bytes are one pixel, or two numbers of 16 bits in linear light.)
                    all += a.len() / 4;
                    let before = other;
                    for (a, b) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
                        let [a, b] = [a, b].map(|word| u32::from_le_bytes(word.try_into().expect("four bytes")));
                        other += usize::from(a != b);
                        let parts = |word: u32| match output {
                            OutputMode::LinearHdr => [word & 0xffff, word >> 16, 0],
                            OutputMode::SdrSrgb => [word & 255, word >> 8 & 255, word >> 16 & 255],
                            _ => [word & 1023, word >> 10 & 1023, word >> 20 & 1023],
                        };
                        most = parts(a).iter().zip(parts(b)).map(|(a, b)| a.abs_diff(b)).fold(most, u32::max);
                    }
                    places += &format!(" {}", other - before);
                }
            }
            println!("way {way}, {output:?}: {other} of {all} are others, by {most} steps at most; by look and height:{places}");
        }
    }
}
