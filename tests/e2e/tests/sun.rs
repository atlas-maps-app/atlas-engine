//! The disc of the sun (docs/parts/sun.md): where it is, how large and how
//! bright, what hides and dims it, and what its edge looks like. Judged by a
//! circle in the sky that is sampled many times per pixel, in `f64`.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::Engine;
use atlas_frame::{Features, OutputMode, View};
use atlas_geo::Geodetic;
use atlas_globe::MAX_TIER;
use atlas_globe::look::{DAY_EXPOSURE, NIGHT_EXPOSURE, brightest, exposure_for, light_in_view, sun_in_sight};
use atlas_math::DVec3;
use e2e::atmosphere_reference::{EARTH, Quadrature, sun_transmittance};
use e2e::reference::{pixel_ray, project, ray_dips_below_ellipsoid, screen_ray};
use e2e::{Rng, SUN, engine, gpu_lock, shoot, shoot_encoded};
use std::f64::consts::PI;

/// Angular radius of the sun from the Earth: the nominal solar radius of the
/// International Astronomical Union over the astronomical unit, both in km.
const RADIUS: f64 = 695_700.0 / 149_597_870.7;
/// Radiance of the disc in space, if it is the same everywhere on it: what the
/// sun gives in illuminance comes from its solid angle.
const RADIANCE: f64 = SUN as f64 / (PI * RADIUS * RADIUS);
const LINEAR: OutputMode = OutputMode::LinearHdr;
const SIZE: (u32, u32) = (240, 160);

fn view(camera: Camera, size: (u32, u32), sun_dir: DVec3) -> View {
    View { camera, width: size.0, height: size.1, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: 1.0 }
}

/// From a place, `up` degrees above the horizon and `east` of north.
fn towards(lat: f64, alt: f64, up: f64, east: f64) -> DVec3 {
    let at = Geodetic::from_degrees(lat, 0.0, alt);
    Camera::from_geodetic(at, east.to_radians(), up.to_radians(), 0.0, 1.0).forward()
}

/// A camera there, that looks north and up by `up` degrees.
fn from(lat: f64, alt: f64, up: f64, fov: f64) -> Camera {
    Camera::from_geodetic(Geodetic::from_degrees(lat, 0.0, alt), 0.0, up.to_radians(), 0.0, fov.to_radians())
}

/// Far out, with the Earth behind the camera, and the sun anywhere in the
/// picture but for its margin.
fn in_space(rng: &mut Rng, size: (u32, u32), fov: f64, margin: f64) -> View {
    let out = rng.direction();
    let up = if out.x.abs() < 0.8 { DVec3::X } else { DVec3::Z };
    let camera = Camera::look_at(out * 2.0e7, out * 4.0e7 + rng.direction() * 5.0e6, up, fov.to_radians());
    let mut view = view(camera, size, DVec3::X);
    let mut within = |pixels: u32| rng.range(margin, 1.0 - margin) * pixels as f64;
    view.sun_dir = screen_ray(&view, within(size.0), within(size.1)).normalize();
    view
}

/// How large a pixel is in the middle of the picture, in radians.
fn pixel_size(view: &View) -> f64 {
    2.0 * (view.camera.fov_y * 0.5).tan() / view.height as f64
}

/// The share of a pixel that shows the sun.
fn covered(view: &View, (x, y): (u32, u32), hidden: impl Fn(DVec3) -> bool) -> f64 {
    const SIDE: u32 = 16;
    let at = |n: u32, i: u32| n as f64 + (i as f64 + 0.5) / SIDE as f64;
    let rays = (0..SIDE * SIDE).map(|i| screen_ray(view, at(x, i % SIDE), at(y, i / SIDE)).normalize());
    rays.filter(|ray| (*ray - view.sun_dir).length() < RADIUS && !hidden(*ray)).count() as f64 / (SIDE * SIDE) as f64
}

/// The light that a picture shows, in units of what the sun gives: radiance
/// times solid angle.
fn light(view: &View, green: impl Fn(u32, u32) -> f64) -> f64 {
    let at = |x: u32, y: u32| {
        let cos = pixel_ray(view, x, y).normalize().dot(view.camera.forward());
        green(x, y) * pixel_size(view).powi(2) * cos.powi(3)
    };
    (0..view.height).flat_map(|y| (0..view.width).map(move |x| (x, y))).map(|(x, y)| at(x, y)).sum::<f64>() / SUN as f64
}

/// In space nothing is in its way: a white disc of 32 arc minutes, as bright as
/// it must be to light the Earth as it does, round also where the picture
/// stretches it, with black around it.
#[test]
fn e2e_the_sun_is_as_large_and_as_bright_as_it_is() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    let mut rng = Rng(7);
    let (mut squares, mut edge) = (0.0, 0u32);
    for fov in [5.0, 10.0, 20.0, 60.0] {
        for n in 0..12 {
            // At 60 degrees near the corners, where a pixel is half as wide as it is long.
            let mut v = in_space(&mut rng, SIZE, fov, 0.12);
            if fov == 60.0 {
                let corner = [(0.03, 0.03), (0.97, 0.03), (0.03, 0.97), (0.97, 0.97)][n % 4];
                v.sun_dir = screen_ray(&v, corner.0 * SIZE.0 as f64, corner.1 * SIZE.1 as f64).normalize();
            }
            let what = format!("{fov} degrees, view {n}");
            let shot = shoot(&mut eng, &v, Features::SUN, 0);
            let (mut sum, mut middle) = (0.0, (0.0, 0.0));
            for y in 0..SIZE.1 {
                for x in 0..SIZE.0 {
                    let [r, g, b, _] = shot.at(x, y);
                    assert!(r == g && g == b, "{what}: coloured {:?}", shot.at(x, y));
                    let shown = g as f64 / RADIANCE;
                    if (pixel_ray(&v, x, y).normalize() - v.sun_dir).length() > RADIUS + 1.5 * pixel_size(&v) {
                        assert_eq!(shown, 0.0, "{what}: light beside the sun at {x} {y}");
                        continue;
                    }
                    let exact = covered(&v, (x, y), |_| false);
                    let most = if fov == 60.0 { 0.12 } else { 0.08 };
                    assert!((shown - exact).abs() < most, "{what}: pixel {x} {y} is covered by {exact:.3} and shows {shown:.3}");
                    if fov < 60.0 {
                        (squares, edge) = (squares + (shown - exact).powi(2), edge + 1);
                    }
                    sum += shown;
                    middle = (middle.0 + shown * (x as f64 + 0.5), middle.1 + shown * (y as f64 + 0.5));
                }
            }
            let light = light(&v, |x, y| shot.at(x, y)[1] as f64);
            assert!((light - 1.0).abs() < if fov == 60.0 { 0.08 } else { 0.015 }, "{what}: {light:.3} times the sun's light");
            if fov < 60.0 {
                let (x, y) = project(&v, v.camera.pos + v.sun_dir * 1.0e12).expect("in front of the camera");
                let off = (middle.0 / sum - x).hypot(middle.1 / sum - y);
                assert!(off < 0.05, "{what}: its middle is {off:.3} pixels off");
            }
        }
    }
    let off = (squares / edge as f64).sqrt();
    assert!(edge > 1500 && off < 0.015, "{edge} pixels, off by {off:.4} (root mean square)");
}

/// In the corner of a wide picture the pixels are narrow, and there the edge of the
/// sun is as sharp as elsewhere: one pixel wide, whichever way it runs.
#[test]
fn e2e_the_sun_is_as_sharp_in_the_corner_of_a_wide_picture() {
    let _gpu = gpu_lock();
    let size = (1200u32, 800u32);
    let mut eng = engine(size.0, size.1, LINEAR);
    let mut rng = Rng(3);
    for (x, y) in [(0.02, 0.03), (0.98, 0.03), (0.02, 0.97), (0.98, 0.97), (0.98, 0.5), (0.5, 0.03)] {
        let mut v = in_space(&mut rng, size, 100.0, 0.5);
        v.sun_dir = screen_ray(&v, x * size.0 as f64, y * size.1 as f64).normalize();
        let shot = shoot(&mut eng, &v, Features::SUN, 0);
        let (mut worst, mut edge) = (0.0f64, 0);
        for i in 0..size.0 * size.1 {
            let (px, py) = (i % size.0, i / size.0);
            let shown = shot.at(px, py)[1] as f64 / RADIANCE;
            let off = (pixel_ray(&v, px, py).normalize() - v.sun_dir).length();
            if off > RADIUS + 1.5 * pixel_size(&v) {
                assert_eq!(shown, 0.0, "{x} {y}: light beside the sun at {px} {py}");
                continue;
            }
            let exact = covered(&v, (px, py), |_| false);
            worst = worst.max((shown - exact).abs());
            edge += u32::from((0.02..0.98).contains(&exact));
        }
        assert!(edge > 15 && worst < 0.08, "{x} {y}: {edge} pixels at the edge, one of them off by {worst:.3}");
    }
}

/// In a picture of so few pixels that the sun is less than one, it neither goes
/// out nor flickers while it moves: somewhere there is always about as much
/// light, spread over a pixel's width.
#[test]
fn e2e_a_sun_of_less_than_a_pixel_stays_in_the_picture() {
    let _gpu = gpu_lock();
    let (mut linear, mut sdr) = (engine(120, 80, LINEAR), engine(120, 80, OutputMode::SdrSrgb));
    let mut rng = Rng(11);
    for fov in [70.0, 90.0, 110.0f64] {
        let mut v = in_space(&mut rng, (120, 80), fov, 0.5);
        assert!(RADIUS / pixel_size(&v) < 0.27, "{fov}: that is no small sun");
        for step in 0..60 {
            // Slowly across the pixels in the middle and further out.
            let (x, y) = (60.0 + 0.71 * step as f64, 40.0 + 0.37 * step as f64);
            v.sun_dir = screen_ray(&v, x, y).normalize();
            let shot = shoot(&mut linear, &v, Features::SUN, 0);
            let light = light(&v, |x, y| shot.at(x, y)[1] as f64);
            assert!((0.85..1.35).contains(&light), "{fov} degrees, step {step}: {light:.3} times the sun's light");
            let bytes = shoot_encoded(&mut sdr, &v, Features::SUN, 0);
            let shown: Vec<u8> = bytes.chunks_exact(4).map(|p| p[1]).filter(|g| *g > 0).collect();
            assert!((1..=5).contains(&shown.len()) && shown.iter().any(|g| *g > 128), "{fov} degrees, step {step}: {shown:?}");
        }
    }
}

/// The Earth covers the sun as far as its edge reaches, seen from the ground and
/// from space, and all of it when it stands behind.
#[test]
fn e2e_the_sun_sets_behind_the_edge_of_the_earth() {
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, LINEAR);
    for (lat, alt) in [(0.0, 2.0), (52.0, 3_000.0), (-35.0, 400_000.0), (80.0, 2.0e7)] {
        // The horizon: how far a ray may go down without meeting the ground.
        let pos = from(lat, alt, 0.0, 3.0).pos;
        let (mut above, mut below) = (0.0f64, -90.0f64);
        while above - below > 1.0e-6 {
            let middle = 0.5 * (above + below);
            let ground = ray_dips_below_ellipsoid(pos, towards(lat, alt, middle, 0.0));
            (above, below) = if ground { (above, middle) } else { (middle, below) };
        }
        let radius = RADIUS.to_degrees();
        let mut before = 2.0;
        for part in [1.3, 0.8, 0.4, 0.0, -0.4, -0.8, -1.3] {
            // Its middle stands this many of its radii above the horizon.
            let v = view(from(lat, alt, above, 3.0), SIZE, towards(lat, alt, above + part * radius, 0.1));
            let shot = shoot(&mut eng, &v, Features::SUN, 0);
            let without = shoot(&mut eng, &v, Features::NONE, 0);
            let (mut shown, mut exact) = (0.0, 0.0);
            for y in 0..SIZE.1 {
                for x in 0..SIZE.0 {
                    let share = (shot.at(x, y)[1] - without.at(x, y)[1]) as f64 / RADIANCE;
                    let ray = pixel_ray(&v, x, y);
                    assert!(share == 0.0 || !ray_dips_below_ellipsoid(pos, ray), "{lat} {alt} {part}: the sun shines through the Earth");
                    shown += share;
                    if (ray.normalize() - v.sun_dir).length() < 1.2 * RADIUS {
                        exact += covered(&v, (x, y), |ray| ray_dips_below_ellipsoid(pos, ray));
                    }
                }
            }
            // Which side of the horizon a pixel is on is decided at its middle:
            // up to half a row of pixels more or less. The disc is 28 rows high.
            let whole = PI * (RADIUS / pixel_size(&v)).powi(2);
            let (shown, exact) = (shown / whole, exact / whole);
            assert!((shown - exact).abs() < 0.03, "{lat} {alt} {part}: {shown:.3} of the sun, not {exact:.3}");
            assert!(shown < before || shown == 0.0, "{lat} {alt} {part}: it rises");
            assert!((part < 1.0 || shown > 0.98) && (part > -1.0 || shown == 0.0), "{lat} {alt} {part}: {shown:.3}");
            before = shown;
        }
    }
}

/// Through the air the disc is as much dimmer and redder as the model of the
/// atmosphere says, held against the reference's own way through it.
#[test]
fn e2e_the_sun_is_dimmed_and_reddened_by_the_air() {
    let _gpu = gpu_lock();
    let mut eng = engine(60, 40, LINEAR);
    // How high the sun stands over the horizon of whom, from noon to a sunrise
    // seen from orbit, and how far off each tier's light may be.
    let suns = [
        (2.0, 70.0),
        (2.0, 30.0),
        (2.0, 10.0),
        (2.0, 4.0),
        (2.0, 1.0),
        (2.0, 0.1),
        (3_000.0, 2.0),
        (3_000.0, -1.4),
        (10_000.0, 0.0),
        (400_000.0, -18.7),
        (400_000.0, -19.6),
    ];
    let most = [0.33, 0.13, 0.06, 0.02];
    let mut reddest = 0.0f64;
    for (alt, up) in suns {
        let v = view(from(45.0, alt, up, 1.5), (60, 40), towards(45.0, alt, up, 0.0));
        let exact = sun_transmittance(&EARTH, v.camera.pos, pixel_ray(&v, 30, 20).normalize(), Quadrature::DEFAULT);
        assert!(exact[0] > exact[1] && exact[1] > exact[2], "{alt} m, {up} degrees: {exact:?}");
        reddest = reddest.max(exact[0] / exact[2]);
        for tier in 0..=MAX_TIER {
            let mut shot = |features| shoot(&mut eng, &v, features, tier).at(30, 20);
            let (with, without) = (shot(Features::ATMOSPHERE.with(Features::SUN)), shot(Features::ATMOSPHERE));
            for c in 0..3 {
                let arrives = (with[c] - without[c]) as f64 / RADIANCE;
                let close = (arrives / exact[c] - 1.0).abs() < most[tier as usize];
                assert!(close, "{alt} m, {up} degrees, tier {tier}: {arrives:.2e} of the light, not {:.2e}", exact[c]);
            }
        }
    }
    assert!(reddest > 1000.0, "no sunset among them: {reddest}");
}

/// What the eye gets from the edge of the disc: as if the display had pixels so
/// fine that nobody sees them. Off by a sixteenth of white at most. (With the
/// sun's light mixed in before the output's curve the edge was jagged: up to 94%
/// of white off, because a hundredth of the sun is as white as all of it.)
#[test]
fn e2e_the_edge_of_the_sun_is_smooth_on_every_display() {
    let _gpu = gpu_lock();
    const FINE: u32 = 8;
    let size = (120u32, 80u32);
    let all = Features::ALL.with(Features::SUN);
    let views = [
        (view(from(40.0, 2.0e7, 30.0, 12.0), size, towards(40.0, 2.0e7, 31.0, 1.0)), Features::SUN),
        (view(from(40.0, 100.0, 40.0, 10.0), size, towards(40.0, 100.0, 40.7, 1.3)), all),
        (view(from(40.0, 1_000.0, 2.0, 10.0), size, towards(40.0, 1_000.0, 1.5, 0.7)), all),
    ];
    for output in [OutputMode::SdrSrgb, OutputMode::Hdr10Pq] {
        let (mut coarse, mut fine) = (engine(size.0, size.1, output), engine(size.0 * FINE, size.1 * FINE, output));
        for (n, (v, features)) in views.into_iter().enumerate() {
            let shown = displayed(&mut coarse, &v, features);
            let without = displayed(&mut coarse, &v, features.without(Features::SUN));
            let large = displayed(&mut fine, &View { width: size.0 * FINE, height: size.1 * FINE, ..v }, features);
            let mut edge = 0;
            for (i, (shown, without)) in shown.iter().zip(&without).enumerate() {
                let (x, y) = (i as u32 % size.0 * FINE, i as u32 / size.0 * FINE);
                let pixels = (0..FINE * FINE).map(|p| large[((y + p / FINE) * size.0 * FINE + x + p % FINE) as usize]);
                let mean = pixels.sum::<f64>() / (FINE * FINE) as f64;
                if (mean - without).abs() < 0.01 {
                    continue; // only sky
                }
                assert!((shown - mean).abs() < 0.08, "{output:?}, view {n}, pixel {i}: {shown:.3} of white, to the eye {mean:.3}");
                edge += u32::from((0.05..0.95).contains(&mean));
            }
            assert!(edge >= 8, "{output:?}, view {n}: only {edge} pixels at the edge");
        }
    }
}

/// Green light of every pixel as a display gives it off, 1 = the most there is.
fn displayed(eng: &mut Engine, view: &View, features: Features) -> Vec<f64> {
    let bytes = shoot_encoded(eng, view, features, 3);
    let green = bytes.chunks_exact(4).map(|p| match eng.output() {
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

/// The part adds the disc and nothing else, whatever else is on: every pixel
/// further from it than its edge stays the same, bit for bit.
#[test]
fn e2e_the_sun_changes_only_the_pixels_it_covers() {
    let _gpu = gpu_lock();
    let everything = Features::ALL.with(Features::AURORA).with(Features::DITHER);
    let mut rng = Rng(23);
    for output in [LINEAR, OutputMode::SdrSrgb, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq] {
        let mut eng = engine(SIZE.0, SIZE.1, output);
        for (n, features) in [Features::NONE, Features::ALL, everything].into_iter().enumerate() {
            for (alt, up) in [(500.0, 15.0), (300_000.0, -10.0), (2.0e7, 20.0)] {
                let camera = from(66.0, alt, up, 40.0);
                let sun_dir = towards(66.0, alt, up + rng.range(-5.0, 15.0), rng.range(-20.0, 20.0));
                let v = View { exposure: [1.0, 3.0, 0.2][n], ..view(camera, SIZE, sun_dir) };
                let (with, without) =
                    (shoot_encoded(&mut eng, &v, features.with(Features::SUN), 1), shoot_encoded(&mut eng, &v, features, 1));
                let size = with.len() / (SIZE.0 * SIZE.1) as usize;
                let mut covered = 0;
                for (i, (a, b)) in with.chunks_exact(size).zip(without.chunks_exact(size)).enumerate() {
                    if a != b {
                        let gap = (pixel_ray(&v, i as u32 % SIZE.0, i as u32 / SIZE.0).normalize() - v.sun_dir).length();
                        assert!(gap < RADIUS + 0.75 * pixel_size(&v), "{output:?}, {features:?}, {alt} m: pixel {i}");
                        covered += 1;
                    }
                }
                assert!((1..=12).contains(&covered), "{output:?}, {features:?}, {alt} m: {covered} pixels show it");
            }
        }
    }
}

/// Whoever looks into the sun does not see in the dark. The eyes are told of the
/// disc exactly when it is in the picture, and by how much the air dims it.
#[test]
fn e2e_eyes_are_told_of_the_sun_when_it_is_in_the_picture() {
    let _gpu = gpu_lock();
    let size = (64, 40);
    let mut eng = engine(size.0, size.1, LINEAR);
    let mut rng = Rng(5);
    let (mut seen, mut unseen, mut near) = (0, 0, 0);
    for n in 0..1500 {
        let alt = 10f64.powf(rng.range(0.3, 7.6));
        let lat = rng.range(-89.0, 89.0);
        let at = Geodetic::from_degrees(lat, 0.0, alt);
        let camera = Camera::from_geodetic(at, rng.range(-PI, PI), rng.range(-1.5, 1.5), rng.range(-PI, PI), rng.range(0.2, 1.8));
        let mut v = view(camera, size, DVec3::X);
        // Mostly near the picture's edge or the horizon, where it is decided.
        let (x, y) = (rng.range(-0.1, 1.1) * size.0 as f64, rng.range(-0.1, 1.1) * size.1 as f64);
        v.sun_dir = screen_ray(&v, x, y).normalize();
        let there = shoot(&mut eng, &v, Features::SUN, 0).rgba != shoot(&mut eng, &v, Features::NONE, 0).rgba;
        let told = sun_in_sight(&v);
        assert!(told || !there, "view {n}: the sun is in the picture and nobody says so");
        near += u32::from(told && !there);
        seen += u32::from(there);
        unseen += u32::from(!told);
    }
    assert!(seen > 400 && unseen > 300, "{seen} seen, {unseen} not");
    // Through a telescope whose picture is smaller than the sun, away from it.
    let away = view(from(10.0, 2.0e7, 60.0, 0.3), size, -towards(10.0, 2.0e7, 60.0, 0.0));
    assert!(!sun_in_sight(&away) && sun_in_sight(&View { sun_dir: -away.sun_dir, ..away }));
    assert!(near < seen / 8, "{near} times it was only near the picture, {seen} times in it");
}

/// Eyes that look into the sun do not see in the dark: in space and by day it
/// blinds, when it sets much less, and when the part is off, or the Earth in the
/// way, not at all.
#[test]
fn e2e_the_sun_blinds_whoever_looks_into_it() {
    let size = (320, 200);
    let exposure = |v: &View, features| exposure_for(light_in_view(v, features));
    let looking = |alt, up: f64, sun: f64| view(from(45.0, alt, up, 45.0), size, towards(45.0, alt, sun, 0.0));

    // From orbit away from the Earth.
    let orbit = looking(400_000.0, 45.0, 40.0);
    assert!(brightest(&orbit) < 1.0e-3, "there is nothing else to see");
    assert_eq!(exposure(&orbit, Features::ALL.with(Features::SUN)), DAY_EXPOSURE);
    assert_eq!(exposure(&orbit, Features::ALL), exposure_for(brightest(&orbit)), "switched off, it blinds nobody");
    // Behind the Earth, and outside the picture.
    for hidden in [looking(400_000.0, -15.0, -30.0), looking(400_000.0, 45.0, 75.0)] {
        assert_eq!(light_in_view(&hidden, Features::SUN), brightest(&hidden));
    }

    // From the ground, from a mountain and from the edge of space the exposure
    // rises all through the sunset, and goes on when the sun is gone: no leap to
    // the darkness. (If the sun blinded until it has set, the leap would be
    // threefold on the mountain, and eightfold up there.)
    for (alt, up, last) in [(100.0, 5.0, -20), (3_000.0, 0.0, -35), (100_000.0, -10.0, -110)] {
        let mut before = 0.0;
        for tenths in (last..=200).rev() {
            let sun = tenths as f64 * 0.1;
            let now = exposure(&looking(alt, up, sun), Features::ALL.with(Features::SUN));
            assert!(now >= before * 0.99, "{alt} m, the sun at {sun} degrees: {now}, before {before}");
            assert!(before == 0.0 || now < before * 2.0, "{alt} m, the sun at {sun} degrees: {now}, before {before}");
            before = now;
        }
        assert!((3.0 * DAY_EXPOSURE..0.01 * NIGHT_EXPOSURE).contains(&before), "{alt} m: {before}");
    }
}
