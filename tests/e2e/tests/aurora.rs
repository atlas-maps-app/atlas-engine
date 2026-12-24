//! The aurora, seen from outside: where it is, at what height, in what
//! colour, how bright, and that it is absent when it is off. Expectations come
//! from the model as docs/parts/aurora.md states it, written out in
//! `e2e::aurora_reference`, from geodetic heights along the ray, and from the
//! CIE's colour matching functions; not from the shader.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Engine, PixelLayout, Settings, build_frame_under};
use atlas_frame::{Features, Frame, FrameTarget, OutputMode, Sky, View};
use atlas_geo::{Geodetic, WGS84_A, ecef_to_geodetic, ray_ellipsoid};
use atlas_globe::look::NIGHT_EXPOSURE;
use atlas_math::DVec3;
use e2e::atmosphere_reference::{EARTH, Quadrature, sun_transmittance};
use e2e::aurora_reference::{Aurora, LAYER, Place, curtain, kilorayleigh, magnetic_pole};
use e2e::reference::{bt709_to_bt2020, pq_oetf, screen_ray, srgb_oetf, tonemap_aces};
use e2e::{Rng, SUN, decode_rgb8, engine, gpu_lock, light_of};
use std::f64::consts::PI;

const LINEAR: OutputMode = OutputMode::LinearHdr;
/// Brings auroras near 1, where half floats are at their best.
const EXPOSURE: f32 = 4.0e6;

/// A sun that leaves the whole northern oval in the dark, and the direction of
/// magnetic midnight, at right angles to the dipole.
fn winter() -> (DVec3, DVec3) {
    let m = magnetic_pole();
    let sideways = m.cross(DVec3::X).normalize();
    let sun = (sideways * 1.0 - m * 0.7).normalize();
    (sun, (m * sun.dot(m) - sun).normalize())
}

/// A sun that is below the horizon where `up` is up, though it is so many hours after magnetic midnight there.
fn dark_at(hours: f64, up: DVec3) -> DVec3 {
    let m = magnetic_pole();
    let here = (up - m * up.dot(m)).normalize();
    let east = ((12.0 - hours) * 15.0).to_radians();
    (here * east.cos() + m.cross(here) * east.sin() - m * 0.7).normalize()
}

/// Renders. Pixels that show sunlit ground, a million times too bright at this
/// exposure, are reported black.
/// ([`sunlit`] tells which.)
fn shoot(eng: &mut Engine, view: &View, sky: Sky, features: Features, tier: u8) -> Vec<[f64; 3]> {
    let mut frame = Frame::new();
    build_frame_under(&mut frame, view, &sky, &Settings { features, tier, output: LINEAR }).expect("frame");
    eng.render(&frame).expect("render");
    let half = |b: &[u8]| light_of([b[0], b[1]]) as f64;
    let mut out: Vec<[f64; 3]> = eng.pixels().chunks_exact(8).map(|p| [half(&p[0..2]), half(&p[2..4]), half(&p[4..6])]).collect();
    for (n, rgb) in out.iter_mut().enumerate() {
        if sunlit(view, n as u32 % view.width, n as u32 / view.width) {
            *rgb = [0.0; 3];
        }
    }
    out
}

/// A frame of one packet that takes `samples` in place of its tier's.
fn with_samples(mut frame: Frame, samples: u32) -> Frame {
    let (mut packet, target) = (frame.packets()[0], frame.target);
    packet.key.spec[6] = samples;
    frame.reset();
    frame.target = target;
    frame.push(packet).expect("room");
    frame
}

/// The linear picture in tier 3, or with `samples` of its own. Sunlit ground
/// is not taken out.
fn drawn(eng: &mut Engine, view: &View, sky: Sky, features: Features, samples: Option<u32>) -> Vec<[f64; 3]> {
    let mut frame = Frame::new();
    build_frame_under(&mut frame, view, &sky, &Settings { features, tier: 3, output: LINEAR }).expect("frame");
    let frame = if let Some(samples) = samples { with_samples(frame, samples) } else { frame };
    eng.render(&frame).expect("render");
    let half = |b: &[u8]| light_of([b[0], b[1]]) as f64;
    eng.pixels().chunks_exact(8).map(|p| [half(&p[0..2]), half(&p[2..4]), half(&p[4..6])]).collect()
}

/// Whether a pixel shows ground, or passes over ground, with the sun up or
/// less than 14 degrees down.
fn sunlit(view: &View, x: u32, y: u32) -> bool {
    let dir = screen_ray(view, x as f64 + 0.5, y as f64 + 0.5).normalize();
    let from = view.camera.pos;
    let along = match ray_ellipsoid(from, dir) {
        Some((near, _)) if near > 0.0 => near,
        _ => -from.dot(dir),
    };
    (from + dir * along).normalize().dot(view.sun_dir) > -0.25
}

fn view(camera: Camera, size: (u32, u32), sun_dir: DVec3) -> View {
    View { camera, width: size.0, height: size.1, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: EXPOSURE }
}

/// Above the magnetic pole, looking down at it.
fn from_above(radii: f64, fov: f64, size: (u32, u32), sun: DVec3) -> View {
    let m = magnetic_pole();
    view(Camera::look_at(m * (radii * WGS84_A), DVec3::ZERO, DVec3::X, fov.to_radians()), size, sun)
}

/// From the side: where the rays graze the Earth they are over the middle of
/// the oval at midnight, 25 degrees from the magnetic pole.
fn from_the_side(size: (u32, u32)) -> View {
    from_farther_aside(size, 1.2)
}

/// The same from so many radii beside that place, and as large in the picture.
fn from_farther_aside(size: (u32, u32), radii: f64) -> View {
    let (sun, night) = winter();
    let m = magnetic_pole();
    let over = m * 25.0f64.to_radians().cos() + night * 25.0f64.to_radians().sin();
    let back = night * 25.0f64.to_radians().cos() - m * 25.0f64.to_radians().sin();
    let from = over * WGS84_A + back * (radii * WGS84_A);
    let lens = 2.0 * (2.3f64.to_radians().tan() * 1.2 / radii).atan();
    let camera = Camera::look_at(from, over * (WGS84_A * 1.03), over, lens);
    view(camera, size, sun)
}

/// One point of a ray inside the aurora's layer.
struct Spot {
    height_km: f64,
    /// Between the oval's edge towards the equator (0) and its inner edge (1).
    across: f64,
    place: Place,
    /// Cosine between the ray and the vertical.
    slant: f64,
}

/// The ray in the middle of a pixel, where it is 80 to 330 km high, until it meets
/// the ground.
fn spots(v: &View, x: u32, y: u32, aurora: &Aurora) -> Vec<Spot> {
    spots_along(v, x as f64 + 0.5, y as f64 + 0.5, aurora)
}

/// Whether nothing that a pixel sees lies in the oval: neither on the ray through its
/// middle nor on those through its corners.
///
/// Until the shader showed what a pixel sees, these tests asked for black wherever the
/// ray in the middle missed the oval. That is not true of a pixel: from three radii
/// away it is 77 km wide here, and at the edge of the Earth the ray may pass above the
/// layer while half of the pixel shows it.
fn misses_the_oval(v: &View, x: u32, y: u32, aurora: &Aurora) -> bool {
    let rays = [(0.5, 0.5), (0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)];
    let across: Vec<f64> =
        rays.iter().flat_map(|(right, down)| spots_along(v, x as f64 + right, y as f64 + down, aurora)).map(|spot| spot.across).collect();
    across.iter().all(|u| *u < -0.02) || across.iter().all(|u| *u > 1.02)
}

fn spots_along(v: &View, sx: f64, sy: f64, aurora: &Aurora) -> Vec<Spot> {
    let dir = screen_ray(v, sx, sy).normalize();
    let from = v.camera.pos;
    let nearest = -from.dot(dir);
    // A sphere around everything there is to find.
    let radius = WGS84_A + 335.0e3;
    let half = (radius * radius - (from + dir * nearest).length_squared()).max(0.0).sqrt();
    let mut out = Vec::new();
    let steps = (2.0 * half / 3000.0) as usize;
    for i in 0..steps {
        let along = nearest - half + (i as f64 + 0.5) * 3000.0;
        if along < 0.0 {
            continue; // behind the camera
        }
        let p = from + dir * along;
        let place = aurora.place(p);
        if place.height < 0.0 {
            break;
        }
        if (LAYER.0..=LAYER.1).contains(&place.height) {
            let slant = p.normalize().dot(dir).abs();
            out.push(Spot { height_km: place.height / 1000.0, across: aurora.across(&place), place, slant });
        }
    }
    out
}

#[test]
fn e2e_aurora_lies_on_the_oval_around_the_magnetic_pole() {
    let _gpu = gpu_lock();
    let size = (96, 96);
    let mut eng = engine(size.0, size.1, LINEAR);
    let (sun, _) = winter();
    for kp in [0.0, 3.0, 6.0, 9.0] {
        let v = from_above(4.0, 22.0, size, sun);
        let sky = Sky { kp, seconds: 40.0 };
        let aurora = Aurora::new(sky, sun);
        let shot = shoot(&mut eng, &v, sky, Features::AURORA, 3);
        let (mut dark, mut lit) = (0, 0);
        for (n, rgb) in shot.iter().enumerate() {
            let (x, y) = (n as u32 % size.0, n as u32 / size.0);
            if sunlit(&v, x, y) {
                continue;
            }
            let u: Vec<f64> = spots(&v, x, y, &aurora).iter().map(|s| s.across).collect();
            if misses_the_oval(&v, x, y, &aurora) {
                assert_eq!(*rgb, [0.0; 3], "Kp {kp}, pixel {x} {y}: light outside the oval");
                dark += 1;
            }
            if !u.is_empty() && u.iter().all(|u| (0.2..0.7).contains(u)) {
                assert!(rgb[0] > 0.0, "Kp {kp}, pixel {x} {y}: the oval is dark here");
                lit += 1;
            }
        }
        assert!(dark > 1500 && lit > 100, "Kp {kp}: {dark} pixels judged outside, {lit} inside");
    }
    // The southern lights: the same around the other pole.
    let mut v = from_above(4.0, 22.0, size, -sun);
    v.camera = Camera::look_at(magnetic_pole() * (-4.0 * WGS84_A), DVec3::ZERO, DVec3::X, 22.0f64.to_radians());
    let south = shoot(&mut eng, &v, Sky { kp: 6.0, seconds: 40.0 }, Features::AURORA, 3);
    assert!(south.iter().filter(|p| p[1] > 0.0).count() > 500);
    assert_eq!(south[(size.1 / 2 * size.0 + size.0 / 2) as usize], [0.0; 3], "the pole itself is dark");
}

/// The same from anywhere, in the lowest and the highest tier: no ray that
/// passes through the oval is taken for one that misses it.
#[test]
fn e2e_aurora_is_seen_from_everywhere_it_should_be() {
    let _gpu = gpu_lock();
    let size = (64, 40);
    let mut eng = engine(size.0, size.1, LINEAR);
    let mut rng = Rng(2026);
    let (mut dark, mut lit) = (0, 0);
    for n in 0..40 {
        let kind = &KINDS[n % KINDS.len()];
        let v = View { exposure: EXPOSURE, ..night_view(&mut rng, kind, size) };
        let sky = Sky { kp: (n % 10) as f32, seconds: n as f64 };
        let aurora = Aurora::new(sky, v.sun_dir);
        let (rough, fine) = (shoot(&mut eng, &v, sky, Features::AURORA, 0), shoot(&mut eng, &v, sky, Features::AURORA, 3));
        for _ in 0..120 {
            let (x, y) = (rng.next_u64() as u32 % size.0, rng.next_u64() as u32 % size.1);
            if sunlit(&v, x, y) {
                continue;
            }
            let path = spots(&v, x, y, &aurora);
            let colours = [rough[(y * size.0 + x) as usize], fine[(y * size.0 + x) as usize]];
            if misses_the_oval(&v, x, y, &aurora) {
                assert_eq!(colours, [[0.0; 3]; 2], "{} {n}, pixel {x} {y}: light outside the oval", kind.0);
                dark += 1;
            }
            // Sixty kilometres of the way in the thick of the red glow.
            let glowing = path.iter().filter(|s| (170.0..290.0).contains(&s.height_km) && (0.2..0.7).contains(&s.across));
            if glowing.count() >= 20 {
                assert!(colours.iter().all(|c| c[0] > 0.0), "{} {n}, pixel {x} {y}: the aurora is missing", kind.0);
                lit += 1;
            }
        }
    }
    assert!(dark > 1000 && lit > 500, "{dark} rays judged to miss the oval, {lit} to pass through it");
}

/// Seen from the ground the light has come through all of the air, seen from
/// space through none of it.
#[test]
fn e2e_aurora_shines_through_the_air() {
    let _gpu = gpu_lock();
    let size = (48, 96);
    let mut eng = engine(size.0, size.1, LINEAR);
    let (sun, night) = winter();
    let m = magnetic_pole();
    let up = m * 28.0f64.to_radians().cos() + night * 28.0f64.to_radians().sin();
    let place = Geodetic { height: 300.0, ..ecef_to_geodetic(up * WGS84_A) };
    let mut judged = 0;
    for heading in [0.0, 1.5, 3.0, 4.5] {
        // From the horizon to 50 degrees above it.
        let v = view(Camera::from_geodetic(place, heading, 0.44, 0.0, 0.88), size, sun);
        let mut shot = |features: Features| shoot(&mut eng, &v, Sky { kp: 6.0, seconds: 9.0 }, features, 3);
        let (bare, through) = (shot(Features::AURORA), shot(Features::AURORA.with(Features::ATMOSPHERE)));
        for n in (0..bare.len()).step_by(7) {
            let dir = screen_ray(&v, (n as u32 % size.0) as f64 + 0.5, (n as u32 / size.0) as f64 + 0.5).normalize();
            let elevation = dir.dot(up).asin().to_degrees();
            if elevation < 3.0 || bare[n][1] < 0.02 {
                continue;
            }
            let clear = sun_transmittance(&EARTH, v.camera.pos, dir, Quadrature::DEFAULT);
            for (c, clear) in clear.iter().enumerate().filter(|(c, _)| bare[n][*c].abs() > 0.01) {
                let share = through[n][c] / bare[n][c];
                assert!(
                    (share / clear - 1.0).abs() < 0.04,
                    "{elevation:.0} degrees up, channel {c}: {share:.3} gets through, not {clear:.3}"
                );
            }
            judged += 1;
        }
    }
    assert!(judged > 200, "{judged} pixels judged");
    let above = view(Camera::look_at(up * (WGS84_A + 2.0e6), DVec3::ZERO, m, 0.5), size, sun);
    let mut shot = |features: Features| shoot(&mut eng, &above, Sky { kp: 6.0, seconds: 9.0 }, features, 3);
    let bare = shot(Features::AURORA);
    assert!(bare.iter().filter(|p| p[1] > 0.0).count() > 500);
    assert!(bare == shot(Features::AURORA.with(Features::ATMOSPHERE)), "from above no air is in the way");
}

/// The red line lies outside what a display can show; from the side it is seen
/// by itself, above the curtains. The display gets the nearest of its own
/// colours, not whatever a tone curve makes of a negative.
#[test]
fn e2e_aurora_colours_are_clipped_not_folded() {
    let _gpu = gpu_lock();
    let size = (64, 120);
    let v = View { exposure: NIGHT_EXPOSURE, ..from_the_side(size) };
    let sky = Sky { kp: 7.0, seconds: 3.0 };
    let exact = shoot(&mut engine(size.0, size.1, LINEAR), &v, sky, Features::AURORA, 3);
    let encoded = |output: OutputMode| {
        let mut eng = engine(size.0, size.1, output);
        let mut frame = Frame::new();
        build_frame_under(&mut frame, &v, &sky, &Settings { features: Features::AURORA, tier: 3, output }).expect("frame");
        eng.render(&frame).expect("render");
        (eng.pixel_layout(), eng.pixels().to_vec())
    };
    let (layout, sdr) = encoded(OutputMode::SdrSrgb);
    let sdr = decode_rgb8(layout, &sdr);
    let (layout, hdr) = encoded(OutputMode::Hdr10Pq);
    assert!(matches!(layout, PixelLayout::Rgb10A2 | PixelLayout::Bgr10A2));
    let mut outside = 0;
    for (n, rgb) in exact.iter().enumerate().filter(|(n, _)| !sunlit(&v, *n as u32 % size.0, *n as u32 / size.0)) {
        let shown = rgb.map(|c| (srgb_oetf(tonemap_aces(c.max(0.0))) * 255.0).round());
        for c in 0..3 {
            assert!((shown[c] - sdr[n][c] as f64).abs() <= 1.0, "pixel {n}: {rgb:?} is {shown:?} in SDR, not {:?}", sdr[n]);
        }
        let wide = bt709_to_bt2020(*rgb).map(|c| (pq_oetf((c * 203.0 / 10_000.0).max(0.0)) * 1023.0).round());
        let word = u32::from_le_bytes([hdr[n * 4], hdr[n * 4 + 1], hdr[n * 4 + 2], hdr[n * 4 + 3]]);
        let mut ten = [word & 1023, (word >> 10) & 1023, (word >> 20) & 1023].map(|c| c as f64);
        if layout == PixelLayout::Bgr10A2 {
            ten.reverse();
        }
        for c in 0..3 {
            assert!((wide[c] - ten[c]).abs() <= 2.0, "pixel {n}: {rgb:?} is {wide:?} in HDR10, not {ten:?}");
        }
        outside += rgb.iter().any(|c| *c < -0.01) as u32;
    }
    assert!(outside > 500, "{outside} pixels outside BT.709");
}

/// The red line is a colour outside of BT.709: its green lies below zero, and all
/// of that reaches a linear and an HDR10 output, or the red would be paler. In the
/// greatest storm it is 0.15 at the exposure of the night. An application may ask
/// for more.
#[test]
fn e2e_aurora_keeps_its_deepest_red_at_any_exposure() {
    const MORE: f64 = 40.0;
    let _gpu = gpu_lock();
    let size = (64, 120);
    let v = View { exposure: NIGHT_EXPOSURE, ..from_the_side(size) };
    let bright = View { exposure: NIGHT_EXPOSURE * MORE as f32, ..v };
    let sky = Sky { kp: 9.0, seconds: 3.0 };
    let mut linear = engine(size.0, size.1, LINEAR);
    let [once, more] = [&v, &bright].map(|v| shoot(&mut linear, v, sky, Features::AURORA, 3));
    let (mut eng, mut frame) = (engine(size.0, size.1, OutputMode::Hdr10Pq), Frame::new());
    let settings = Settings { features: Features::AURORA, tier: 3, output: OutputMode::Hdr10Pq };
    build_frame_under(&mut frame, &bright, &sky, &settings).expect("frame");
    eng.render(&frame).expect("render");
    let code = |light: f64| pq_oetf((light * 203.0 / 10_000.0).max(0.0)) * 1023.0;
    let mut deep = 0;
    for ((once, more), p) in once.iter().zip(&more).zip(eng.pixels().chunks_exact(4)) {
        let expected = once.map(|c| c * MORE);
        if expected[1] > -1.2 {
            continue;
        }
        // Red is ten times as much and more, and none may be off by half a percent
        // of it.
        let near = 0.005 * expected[0];
        assert!((0..3).all(|c| (more[c] - expected[c]).abs() < near), "{expected:.2?} is {more:.2?} in linear light");
        let wide = bt709_to_bt2020(expected);
        let word = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
        let shown = [0, 10, 20].map(|at| (word >> at & 1023) as f64);
        let right = |c: usize| (code(wide[c] - near) - 1.0..code(wide[c] + near) + 1.0).contains(&shown[c]);
        assert!((0..3).all(right), "{expected:.2?} is {shown:?} in HDR10, not {:.0?}", wide.map(code));
        deep += 1;
    }
    assert!(deep > 100, "{deep} pixels of a deep red");
}

#[test]
fn e2e_aurora_has_the_heights_and_colours_of_its_lines() {
    let _gpu = gpu_lock();
    let size = (24, 1200);
    let v = from_the_side(size);
    let mut eng = engine(size.0, size.1, LINEAR);
    let sky = Sky { kp: 4.0, seconds: 0.0 };
    let aurora = Aurora::new(sky, v.sun_dir);
    let shot = shoot(&mut eng, &v, sky, Features::AURORA, 3);
    // Mean of each row by the lowest height its ray comes down to.
    let mut rows: Vec<(f64, [f64; 3])> = Vec::new();
    for y in 0..size.1 {
        let path = spots(&v, size.0 / 2, y, &aurora);
        let lowest = path.iter().map(|s| s.height_km).fold(f64::INFINITY, f64::min);
        let row = &shot[(y * size.0) as usize..((y + 1) * size.0) as usize];
        let mean = [0, 1, 2].map(|c| row.iter().map(|p| p[c]).sum::<f64>() / size.0 as f64);
        if lowest > 93.0 && lowest.is_finite() {
            rows.push((lowest, mean));
        }
    }
    assert!(rows.len() > 250, "{} rows graze the layer", rows.len());
    let peak = |c: usize, from: f64| {
        let best = rows.iter().filter(|(h, _)| *h > from).max_by(|a, b| a.1[c].total_cmp(&b.1[c]));
        best.expect("rows").0
    };
    // A ray collects most light a little below the brightest height.
    let green = peak(1, 93.0);
    assert!((104.0..116.0).contains(&green), "the green line is brightest at {green:.0} km, not near 114");
    let red = peak(0, 180.0);
    assert!((195.0..235.0).contains(&red), "the red line is brightest at {red:.0} km, not near 230");
    // High up only the red line is left, in its own colour, outside BT.709.
    let line = kilorayleigh(630.0);
    let mut judged = 0;
    for (h, rgb) in rows.iter().filter(|(h, rgb)| (245.0..300.0).contains(h) && rgb[0] > 0.02) {
        for c in [1, 2] {
            let (is, should) = (rgb[c] / rgb[0], line[c] / line[0]);
            assert!((is - should).abs() < 0.008, "at {h:.0} km channel {c} is {is:.4} of red, 630 nm has {should:.4}");
        }
        judged += 1;
    }
    assert!(judged > 60, "{judged} rows judged");
    // Everywhere the colour is a mixture of the two: what red and green say
    // about the shares, blue must confirm.
    let (green, red) = (curtain(), kilorayleigh(630.0));
    let mut judged = 0;
    for (h, rgb) in rows.iter().filter(|(_, rgb)| rgb[1] > 0.05) {
        let determinant = green[0] * red[1] - green[1] * red[0];
        let share = [(rgb[0] * red[1] - rgb[1] * red[0]) / determinant, (green[0] * rgb[1] - green[1] * rgb[0]) / determinant];
        let blue = share[0] * green[2] + share[1] * red[2];
        assert!((blue - rgb[2]).abs() < 0.01 * rgb[1], "at {h:.0} km blue is {:.4}, not {blue:.4}: {rgb:?}", rgb[2]);
        // Below the red layer its share is zero, give or take a rounding.
        assert!(share[0] > 0.0 && share[1] > -1.0e-3 * share[0], "at {h:.0} km: {rgb:?}");
        judged += 1;
    }
    assert!(judged > 100, "{judged} rows of curtains judged");
}

/// The whole model, pixel by pixel: where every curtain stands, how it folds,
/// leans along the magnetic field and breaks up into rays, how bright it is and
/// in what colour. With many samples the shader must show what a plain sum over
/// the rays gives, in `f64` and in metres. And not at one moment only.
#[test]
fn e2e_aurora_is_what_its_model_says() {
    let _gpu = gpu_lock();
    let size = (480, 300);
    let mut eng = engine(size.0, size.1, LINEAR);
    let mut rng = Rng(7);
    // Latitude, longitude, height; heading, pitch, field of view; Kp, seconds;
    // and by how much the picture may be off, in percent of its light. For all of these it is midnight at
    // the magnetic pole ("at noon" had been meant, and is not), and for those behind them another hour.
    #[rustfmt::skip]
    let views = [
        ("overhead",          [66.0, 19.0, 100.0],      [10.0, 25.0, 60.0],  (5.0, 100.0), 1.0),
        ("overhead, later",   [66.0, 19.0, 100.0],      [10.0, 25.0, 60.0],  (5.0, 777.0), 1.0),
        ("low in the north",  [60.0, 19.0, 100.0],      [0.0, 6.0, 10.0],    (3.0, 300.0), 1.0),
        ("at noon",           [75.0, 100.0, 100.0],     [0.0, 30.0, 60.0],   (5.0, 100.0), 1.0),
        ("inside the layer",  [66.0, 19.0, 114.0e3],    [90.0, 0.0, 50.0],   (6.0, 100.0), 1.0),
        ("the limb",          [50.0, 19.0, 420.0e3],    [0.0, -18.3, 5.0],   (5.0, 100.0), 1.0),
        ("below a station",   [66.0, 19.0, 420.0e3],    [0.0, -60.0, 40.0],  (5.0, 500.0), 1.5),
        ("the south",         [-55.0, 120.0, 420.0e3],  [180.0, -25.0, 30.0], (7.0, 250.0), 3.0),
        ("from high up",      [70.0, 19.0, 3000.0e3],   [0.0, -80.0, 40.0],  (8.0, 10.0), 5.0),
    ];
    #[rustfmt::skip]
    let at_other_hours = [
        (12.0, ("noon",       [62.0, -72.7, 100.0],     [180.0, 30.0, 60.0], (7.0, 100.0), 1.0)),
        (8.0,  ("morning",    [66.0, 19.0, 100.0],      [10.0, 25.0, 60.0],  (6.0, 500.0), 1.5)),
    ];
    let views = views.into_iter().map(|view| (0.0, view)).chain(at_other_hours);
    for (hours, (name, [lat, lon, height], [heading, pitch, fov], (kp, seconds), allowed)) in views {
        let place = Geodetic::from_degrees(lat, lon, height);
        let camera = Camera::from_geodetic(place, f64::to_radians(heading), f64::to_radians(pitch), 0.0, f64::to_radians(fov));
        let up = camera.pos.normalize();
        let sun = if hours == 0.0 { -up } else { dark_at(hours, up) };
        let v = View { exposure: 1.0e6, ..view(camera, size, sun) };
        let sky = Sky { kp, seconds };
        let shot = drawn(&mut eng, &v, sky, Features::AURORA, Some(512));
        let at: Vec<(u32, u32)> = (0..100).map(|_| (rng.next_u64() as u32 % size.0, rng.next_u64() as u32 % size.1)).collect();
        let exact = Aurora::new(sky, v.sun_dir).pixels(&v, &at, 3, 500.0);
        let (mut wrong, mut all, mut light) = (0.0, 0.0, [0.0; 2]);
        for (&(x, y), exact) in at.iter().zip(&exact) {
            let shown = shot[(y * size.0 + x) as usize];
            wrong += (0..3).map(|c| (shown[c] - exact[c]).powi(2)).sum::<f64>();
            all += exact.iter().map(|c| c * c).sum::<f64>();
            light = [light[0] + shown[1], light[1] + exact[1]];
        }
        let (off, share) = (100.0 * (wrong / all).sqrt(), light[0] / light[1]);
        println!("{name}: off by {off:.2}%, {share:.4} of the light");
        assert!(light[1] > 1.0, "{name}: next to no aurora in the picture: {}", light[1]);
        assert!(off < allowed, "{name}: off by {off:.2}% of the light, {allowed}% allowed");
        assert!((share - 1.0).abs() < 0.01, "{name}: {share:.4} of the light");
    }
}

/// A ray that cannot meet the oval is left out. High up the oval reaches further
/// from the pole than its curtains stand 114 km high, as the field lines lean:
/// there the red glow fades out, and must do so by itself. Looking straight up or
/// down one sees nothing else.
#[test]
fn e2e_aurora_is_not_cut_off_at_its_outermost_edge() {
    let _gpu = gpu_lock();
    let size = (24, 16);
    let mut eng = engine(size.0, size.1, LINEAR);
    let mut rng = Rng(114);
    let (sun, night) = winter();
    let m = magnetic_pole();
    let field = ((WGS84_A + LAYER.1) / (WGS84_A + 114.0e3)).sqrt();
    let mut furthest = 0.0f64;
    for n in 0..24 {
        let sky = Sky { kp: rng.range(0.0, 90.0).round() as f32 * 0.1, seconds: rng.range(0.0, 1024.0) };
        let aurora = Aurora::new(sky, sun);
        let edge = aurora.edges(0.0).0;
        // Between the last curtain and the outermost field line at 330 km.
        let lean = (edge.to_radians().sin() * field).asin().to_degrees() - edge;
        let out = lean * rng.range(0.2, 0.75);
        let colat = (edge + out).to_radians();
        let around = rng.range(-0.15, 0.15);
        let up = m * colat.cos() + (night * around.cos() + m.cross(night) * around.sin()) * colat.sin();
        // From the ground, and from a station.
        let from = up * if n % 2 == 0 { WGS84_A + 1.0e3 } else { WGS84_A + 420.0e3 };
        let ahead = if n % 2 == 0 { up } else { -up };
        // The light there is a thousand times fainter than in the middle.
        let exposure = 1.0e11 * f32::powf(10.0, sky.kp / -4.0);
        let v = View { exposure, ..view(Camera::look_at(from, from + ahead, m, 0.02), size, sun) };
        let shot = drawn(&mut eng, &v, sky, Features::AURORA, Some(512));
        let at: Vec<(u32, u32)> = (0..size.0 * size.1).map(|n| (n % size.0, n / size.0)).collect();
        let exact = aurora.pixels(&v, &at, 1, 200.0);
        let sum = |picture: &[[f64; 3]]| picture.iter().map(|p| p[0]).sum::<f64>();
        let (shown, exact) = (sum(&shot), sum(&exact));
        println!("Kp {:.1}, {out:.2} degrees out: {shown:.3} of {exact:.3}", sky.kp);
        assert!(exact > 0.1, "{out:.2} degrees out: no light to look for");
        // It fades as the square of the way that is left to the edge: here a
        // hundredth of a degree makes a tenth of the light.
        assert!((shown / exact - 1.0).abs() < 0.1, "Kp {}, {out:.2} degrees out: {shown} instead of {exact}", sky.kp);
        furthest = furthest.max(out);
    }
    assert!(furthest > 0.5, "no further out than {furthest} degrees");
}

/// Seen from orbit the lights stand on the edge of the Earth. A ray that comes
/// lower than 80 km leaves their layer and enters it again, one that does not
/// stays in it all the way. What few samples get wrong may differ between the
/// two, and must not show as a line.
#[test]
fn e2e_aurora_has_no_seam_along_the_limb() {
    let _gpu = gpu_lock();
    let size = (96, 160);
    let mut eng = engine(size.0, size.1, LINEAR);
    let mut rng = Rng(80);
    let (sun, night) = winter();
    let m = magnetic_pole();
    // By the height of the ray's lowest point, 70 to 90 km in steps of 2: the
    // light in each tier, and with many samples.
    let mut rows = [[0.0f64; 5]; 10];
    for n in 0..60 {
        let (around, colat) = (rng.range(-1.2, 1.2), rng.range(28.0, 45.0).to_radians());
        let up = m * colat.cos() + (night * around.cos() + m.cross(night) * around.sin()) * colat.sin();
        let north = (m - up * up.dot(m)).normalize();
        let heading = rng.range(-0.8, 0.8);
        let ahead = north * heading.cos() + up.cross(north) * heading.sin();
        let from = ecef_to_geodetic(up * WGS84_A);
        let from = Camera::from_geodetic(Geodetic { height: 420.0e3, ..from }, 0.0, 0.0, 0.0, 1.0).pos;
        // The middle of the picture shows what stands 80 km above the ground.
        let dip = ((WGS84_A - 10.0e3 + 80.0e3) / from.length()).acos();
        let v = view(Camera::look_at(from, from + ahead * dip.cos() - up * dip.sin(), up, 0.03), size, sun);
        let sky = Sky { kp: 2.0 + (n % 6) as f32, seconds: 17.0 * n as f64 };
        let mut pictures: Vec<Vec<[f64; 3]>> = (0..4).map(|tier| shoot(&mut eng, &v, sky, Features::AURORA, tier)).collect();
        pictures.push(drawn(&mut eng, &v, sky, Features::AURORA, Some(512)));
        // A storm counts no more than a quiet night.
        let weight = f64::powf(10.0, sky.kp as f64 / -4.0);
        for pixel in 0..size.0 * size.1 {
            let dir = screen_ray(&v, (pixel % size.0) as f64 + 0.5, (pixel / size.0) as f64 + 0.5).normalize();
            let lowest = ecef_to_geodetic(v.camera.pos + dir * -v.camera.pos.dot(dir)).height;
            let row = ((lowest - 70.0e3) / 2.0e3).floor();
            if (0.0..10.0).contains(&row) {
                for (sum, picture) in rows[row as usize].iter_mut().zip(&pictures) {
                    *sum += picture[pixel as usize][1] * weight;
                }
            }
        }
    }
    let shares = rows.map(|row| [0, 1, 2, 3].map(|tier| row[tier] / row[4]));
    for (n, share) in shares.iter().enumerate() {
        println!("{} km: {share:.3?} of {:.0}", 70 + 2 * n, rows[n][4]);
    }
    assert!(rows.iter().all(|row| row[4] > 1000.0), "no aurora on the limb: {rows:?}");
    // 1.053 is the furthest off, in tier 0 at 78 km.
    assert!(
        shares.iter().flatten().all(|share| (0.96..1.06).contains(share)),
        "too much light along the limb, or too little: {shares:.3?}"
    );
    for (n, pair) in shares.windows(2).enumerate() {
        for tier in 0..4 {
            let step = (pair[1][tier] - pair[0][tier]).abs();
            assert!(step < 0.04, "tier {tier}: at {} km the light changes by {:.1}%", 72 + 2 * n, 100.0 * step);
        }
    }
}

/// The angle around the pole leaps by a whole turn at magnetic noon. The aurora can be
/// seen there: in December, at midday over Svalbard. The step of a ray that crosses noon
/// must not take the leap for a way around the Earth, or the rays of the curtains blur
/// in it and a seam stands in the sky: the errors there grow by a third to four fifths.
#[test]
fn e2e_aurora_has_no_seam_at_magnetic_noon() {
    let _gpu = gpu_lock();
    let size = (240, 150);
    let mut eng = engine(size.0, size.1, OutputMode::SdrSrgb);
    let mut rng = Rng(12);
    let (sun, night) = winter();
    let m = magnetic_pole();
    // By tier: squares of the errors, in steps of an 8-bit display, and how many. First
    // where a ray crosses noon inside a curtain, then where it does not cross noon.
    let mut squares = [[(0.0f64, 0u32); 4]; 2];
    for n in 0..12 {
        let (colat, around) = (rng.range(12.0, 20.0).to_radians(), rng.range(-0.1, 0.1));
        let up = m * colat.cos() - (night * around.cos() + m.cross(night) * around.sin()) * colat.sin();
        let place = Geodetic { height: 10.0, ..ecef_to_geodetic(up * WGS84_A) };
        let camera = Camera::from_geodetic(place, rng.range(0.0, 2.0 * PI), rng.range(0.2, 1.4), 0.0, 1.0);
        let v = View { exposure: NIGHT_EXPOSURE, ..view(camera, size, sun) };
        let sky = Sky { kp: 1.0 + (n % 6) as f32, seconds: rng.range(0.0, 1024.0) };
        let mut shown = |samples: Option<u32>, tier: u8| {
            let mut frame = Frame::new();
            let settings = Settings { features: Features::AURORA, tier, output: OutputMode::SdrSrgb };
            build_frame_under(&mut frame, &v, &sky, &settings).expect("frame");
            let frame = if let Some(samples) = samples { with_samples(frame, samples) } else { frame };
            eng.render(&frame).expect("render");
            eng.pixels().to_vec()
        };
        let exact = shown(Some(512), 3);
        let tiers = [0, 1, 2, 3].map(|tier| shown(None, tier));
        let aurora = Aurora::new(sky, sun);
        for (x, y) in (0..size.1).step_by(3).flat_map(|y| (0..size.0).step_by(3).map(move |x| (x, y))) {
            let path = spots(&v, x, y, &aurora);
            let light: Vec<f64> = path.iter().map(|s| aurora.light(&s.place)[1]).collect();
            let noon = path.windows(2).position(|s| (s[1].place.turn - s[0].place.turn).abs() > 0.5);
            // A fifth of its light comes from within 15 km of noon.
            let crosses = noon.is_some_and(|at| {
                light[at.saturating_sub(4)..light.len().min(at + 6)].iter().sum::<f64>() > 0.2 * light.iter().sum::<f64>()
            });
            let pixel = ((y * size.0 + x) * 4) as usize;
            if (noon.is_some() && !crosses) || exact[pixel..pixel + 3] == [0; 3] {
                continue;
            }
            for (sum, tier) in squares[usize::from(!crosses)].iter_mut().zip(&tiers) {
                let off = (pixel..pixel + 3).map(|at| tier[at].abs_diff(exact[at])).max().unwrap();
                *sum = (sum.0 + f64::from(off).powi(2), sum.1 + 1);
            }
        }
    }
    let [across, elsewhere] = squares.map(|tiers| tiers.map(|(sum, n)| (sum / n as f64).sqrt()));
    println!("off by {across:.2?} steps across noon ({} pixels), {elsewhere:.2?} elsewhere ({})", squares[0][0].1, squares[1][0].1);
    assert!(squares[0][0].1 > 1000, "only {} pixels across noon", squares[0][0].1);
    // 10% above what was measured. The steps are short here, and the errors smaller than
    // elsewhere.
    for (tier, (off, allowed)) in across.iter().zip([2.9, 1.65, 1.36, 0.85]).enumerate() {
        assert!(*off < allowed && *off < elsewhere[tier], "tier {tier}: off by {off:.2} steps across noon, {allowed} allowed");
    }
}

/// From orbit, what is in front of the limb has no air before it, what is
/// behind it all of the air. Of rays that pass 8 to 40 km above the ground and
/// find an aurora behind the limb only, as much light must be left as the air
/// lets through.
#[test]
fn e2e_aurora_behind_the_limb_shines_through_the_air() {
    let _gpu = gpu_lock();
    let size = (160, 120);
    let mut eng = engine(size.0, size.1, LINEAR);
    let (sun, night) = winter();
    let m = magnetic_pole();
    let sky = Sky { kp: 3.0, seconds: 200.0 };
    let aurora = Aurora::new(sky, sun);
    let (mut behind, mut before) = (0, 0);
    // At magnetic midnight, 40 degrees from the pole: north-east and
    // north-west of there the way to the oval is so long that the near part of
    // the layer lies outside it. And the same way back.
    for (colat, heading) in [(40.0f64, 0.75), (40.0, -0.75), (16.0, 2.2), (16.0, -2.2)] {
        let up = m * colat.to_radians().cos() + night * colat.to_radians().sin();
        let north = (m - up * up.dot(m)).normalize();
        let ahead = north * f64::cos(heading) + up.cross(north) * -f64::sin(heading);
        let from = up * (WGS84_A + 420.0e3);
        let dip = ((WGS84_A - 5.0e3 + 20.0e3) / from.length()).acos();
        let aim = from + ahead * dip.cos() - up * dip.sin();
        let v = view(Camera::look_at(from, aim, up, 0.05), size, sun);
        let bare = drawn(&mut eng, &v, sky, Features::AURORA, None);
        let through = drawn(&mut eng, &v, sky, Features::AURORA.with(Features::ATMOSPHERE), None);
        let air = drawn(&mut eng, &v, sky, Features::ATMOSPHERE, None);
        for n in (0..bare.len()).step_by(11) {
            let (x, y) = (n as u32 % size.0, n as u32 / size.0);
            let dir = screen_ray(&v, x as f64 + 0.5, y as f64 + 0.5).normalize();
            let turn = -from.dot(dir);
            let lowest = ecef_to_geodetic(from + dir * turn).height;
            if !(8.0e3..40.0e3).contains(&lowest) || bare[n][1] < 0.02 {
                continue;
            }
            // Which of the two passes through the layer meets the oval.
            let meets = |from_km: f64, to_km: f64| {
                (0..200).any(|i| {
                    let along = turn + 1000.0 * (from_km + (to_km - from_km) * i as f64 / 199.0);
                    let place = aurora.place(from + dir * along);
                    (LAYER.0..=LAYER.1).contains(&place.height) && (-0.02..1.02).contains(&aurora.across(&place))
                })
            };
            let expected = match (meets(-2500.0, 0.0), meets(0.0, 2500.0)) {
                (false, true) => {
                    behind += 1;
                    sun_transmittance(&EARTH, from, dir, Quadrature::DEFAULT)
                }
                (true, false) => {
                    before += 1;
                    [1.0; 3]
                }
                _ => continue,
            };
            for c in (0..3).filter(|c| bare[n][*c].abs() > 0.01) {
                let share = (through[n][c] - air[n][c]) / bare[n][c];
                assert!(
                    (share - expected[c]).abs() < 0.03,
                    "{:.1} km above the ground, channel {c}: {share:.3} gets through, not {:.3}",
                    lowest / 1000.0,
                    expected[c]
                );
            }
        }
    }
    println!("{behind} rays with an aurora behind the limb, {before} in front of it");
    assert!(behind > 100 && before > 100, "{behind} behind, {before} before");
}

/// Where the oval cannot be, no sample is taken: five hundred times as many
/// make no difference to the time. Where it is they do.
///
/// Both are timed in turns, so that whatever else the machine is busy with slows
/// down both, and until each has once had the machine to itself: the shortest
/// times only ever come closer to the truth. (Five in a row of the one and then of
/// the other failed once, next to other programs, with nothing wrong.)
#[test]
fn e2e_aurora_takes_no_samples_where_no_oval_is() {
    let _gpu = gpu_lock();
    let size = (64, 40);
    let mut eng = engine(size.0, size.1, LINEAR);
    let (sun, night) = winter();
    let m = magnetic_pole();
    let mut slower = |colat: f64, height: f64, down: f64, as_expected: fn(f64) -> bool| {
        let up = m * colat.to_radians().cos() + night * colat.to_radians().sin();
        let from = up * (WGS84_A + height);
        let away = (up * up.dot(m) - m).normalize();
        let v = view(Camera::look_at(from, from + away * f64::cos(down) - up * f64::sin(down), up, 0.6), size, sun);
        let frames = [4, 2048].map(|samples| {
            // Not through the frame builder, which would leave the part out.
            let mut frame = Frame::new();
            atlas_globe::emit_under(&mut frame, &v, &Sky { kp: 2.0, seconds: 5.0 }, Features::AURORA, 3, LINEAR).expect("frame");
            frame.target = FrameTarget { width: size.0, height: size.1, output: LINEAR };
            with_samples(frame, samples)
        });
        let mut shortest = [f64::INFINITY; 2];
        for round in 1..=60 {
            for (frame, shortest) in frames.iter().zip(&mut shortest) {
                let start = std::time::Instant::now();
                eng.render(frame).expect("render");
                *shortest = shortest.min(start.elapsed().as_secs_f64());
            }
            if round >= 5 && as_expected(shortest[1] / shortest[0]) {
                break;
            }
        }
        shortest[1] / shortest[0]
    };
    // From the ground and from orbit, both a long way from the oval; and in the
    // middle of it, near the pole, looking up.
    for (name, colat, height, down) in [("the ground", 60.0, 100.0, -0.4), ("orbit", 60.0, 420.0e3, 0.5), ("the pole", 0.5, 100.0, -1.5)] {
        let times = slower(colat, height, down, |times| times < 3.0);
        println!("{name}: {times:.2} times the time");
        assert!(times < 3.0, "from {name} the aurora is looked for where it cannot be: {times:.1} times the time");
    }
    let times = slower(20.0, 100.0, -0.6, |times| times > 10.0);
    println!("under the oval: {times:.1} times the time");
    assert!(times > 10.0, "samples cost nothing: {times:.1} times the time; then this proves nothing");
}

#[test]
fn e2e_aurora_is_as_bright_as_its_kilorayleighs() {
    let _gpu = gpu_lock();
    // From so far away that a pixel is wider than any curtain: each shows the
    // mean of its stretch, and the whole oval the mean of all stretches. (At a
    // single moment that is only roughly so: a quiet night has room for four
    // curtains, and the lively stretches may lie where the oval is strongest.
    // One moment happened to be within 4% until the oval's inner edge changed;
    // the exact model, too, is up to 7% off at times. Its mean over the time in
    // which the pattern comes back is what the document states.)
    let size = (48, 48);
    let mut eng = engine(size.0, size.1, LINEAR);
    let (sun, _) = winter();
    for kp in [2.0, 5.0, 8.0] {
        let v = from_above(12.0, 9.0, size, sun);
        let (mut seen, mut expected) = (0.0, 0.0);
        for moment in 0..8 {
            let sky = Sky { kp, seconds: 128.0 * moment as f64 };
            let aurora = Aurora::new(sky, sun);
            let shot = shoot(&mut eng, &v, sky, Features::AURORA, 3);
            for (n, rgb) in shot.iter().enumerate() {
                let path = spots(&v, n as u32 % size.0, n as u32 / size.0, &aurora);
                let nearest_114 = path.iter().min_by(|a, b| (a.height_km - 114.0).abs().total_cmp(&(b.height_km - 114.0).abs()));
                let Some(s) = nearest_114.filter(|_| !sunlit(&v, n as u32 % size.0, n as u32 / size.0)) else { continue };
                // A vertical column of 10^(Kp/4) / 2 kR, seen at a slant, that
                // fades at both edges of the oval, and by day.
                expected += 0.5 * 10f64.powf(kp as f64 / 4.0) * aurora.band(&s.place) / s.slant * curtain()[1];
                seen += rgb[1] / EXPOSURE as f64;
            }
        }
        let ratio = seen / expected;
        println!("Kp {kp}: {ratio:.4} of the light it should give");
        assert!((0.98..1.02).contains(&ratio), "Kp {kp}: {ratio:.3} of the light it should give");
    }
}

/// A night near the oval, seen from `kind` of places, by a sun behind the Earth.
fn night_view(rng: &mut Rng, kind: &Kind, size: (u32, u32)) -> View {
    let (_, heights, pitches, fov, _) = *kind;
    let m = magnetic_pole();
    let night = (DVec3::new(1.0, 0.3, 0.0) - m * m.dot(DVec3::new(1.0, 0.3, 0.0))).normalize();
    let around = rng.range(-1.2, 1.2);
    let colat = rng.range(20.0, 40.0).to_radians();
    let up = m * colat.cos() + (night * around.cos() + m.cross(night) * around.sin()) * colat.sin();
    let height = (heights.0 as f64).ln() + (heights.1 as f64 / heights.0 as f64).ln() * rng.unit();
    let place = Geodetic { height: height.exp(), ..ecef_to_geodetic(up * WGS84_A) };
    let camera = Camera::from_geodetic(place, rng.range(0.0, 2.0 * PI), rng.range(pitches.0, pitches.1), rng.range(-0.2, 0.2), fov);
    View { exposure: NIGHT_EXPOSURE, ..view(camera, size, (-night - m * 0.5).normalize()) }
}

/// Name; lowest and highest place, metres; lowest and highest pitch; field of
/// view; and the error allowed in each tier, of single pixels and of the mean
/// of 4 x 4 (docs/parts/aurora.md).
type Kind = (&'static str, (u32, u32), (f64, f64), f64, [[f64; 4]; 2]);
const KINDS: [Kind; 7] = [
    ("ground", (10, 20_000), (-0.1, 1.2), 1.0, [[21.2, 15.1, 10.1, 4.7], [13.7, 10.6, 7.6, 3.5]]),
    ("aircraft", (5_000, 80_000), (-0.1, 0.5), 0.8, [[31.1, 22.8, 17.4, 9.0], [23.5, 17.8, 12.9, 6.8]]),
    ("limb", (380_000, 450_000), (-0.32, -0.26), 0.12, [[28.6, 21.5, 16.9, 10.2], [20.4, 16.5, 13.8, 8.2]]),
    ("low orbit", (380_000, 450_000), (-0.7, 0.1), 1.0, [[19.8, 14.7, 10.8, 5.8], [13.5, 9.6, 6.9, 3.3]]),
    ("high orbit", (800_000, 5_000_000), (-1.5, -0.5), 1.0, [[8.2, 5.0, 3.1, 1.4], [3.7, 2.2, 1.4, 0.6]]),
    ("far away", (10_000_000, 25_000_000), (-1.57, -1.4), 0.7, [[4.9, 2.6, 1.6, 0.6], [1.3, 0.6, 0.4, 0.2]]),
    ("inside", (80_000, 330_000), (-1.0, 1.0), 1.0, [[10.5, 8.7, 7.3, 4.3], [6.0, 4.8, 4.6, 2.4]]),
];

/// The means of all blocks of `k` x `k` pixels, in steps of an 8-bit display.
fn blocks(pixels: &[u8], width: usize, k: usize) -> Vec<[f64; 3]> {
    let height = pixels.len() / (4 * width);
    let block = |x: usize, y: usize| {
        let inside = (0..k * k).map(|i| ((y * k + i / k) * width + x * k + i % k) * 4);
        inside.fold([0.0; 3], |sum: [f64; 3], at| [0, 1, 2].map(|c| sum[c] + pixels[at + c] as f64 / (k * k) as f64))
    };
    (0..height / k).flat_map(|y| (0..width / k).map(move |x| (x, y))).map(|(x, y)| block(x, y)).collect()
}

/// Every tier against the same picture with 512 samples: how far it is off,
/// and that it neither loses light nor adds any. The error is the root mean
/// square over what is not black. That of 4 x 4 pixels together is what an eye
/// sees that does not make out single ones: there, errors have to cancel
/// between neighbours. The limits are 10% above what was measured.
#[test]
fn e2e_every_tier_of_the_aurora_is_as_exact_as_documented() {
    let _gpu = gpu_lock();
    let size = (480, 300);
    let mut sdr = engine(size.0, size.1, OutputMode::SdrSrgb);
    let mut linear = engine(size.0, size.1, LINEAR);
    let mut rng = Rng(99);
    let picture = |eng: &mut Engine, view: &View, sky: Sky, tier: u8, samples: Option<u32>| -> Vec<u8> {
        let settings = Settings { features: Features::AURORA, tier, output: eng.output() };
        let mut frame = Frame::new();
        build_frame_under(&mut frame, view, &sky, &settings).expect("frame");
        eng.render(&if let Some(samples) = samples { with_samples(frame, samples) } else { frame }).expect("render");
        eng.pixels().to_vec()
    };
    let green = |p: &[u8]| p.chunks_exact(8).map(|p| light_of([p[2], p[3]]) as f64).sum::<f64>();
    for kind in &KINDS {
        let mut squares = [[(0.0f64, 0u32); 4]; 2];
        let mut light = [0.0f64; 5];
        for n in 0..5 {
            let v = night_view(&mut rng, kind, size);
            let sky = Sky { kp: 2.0 + n as f32, seconds: n as f64 * 11.0 };
            let exact = picture(&mut sdr, &v, sky, 0, Some(512));
            light[4] += green(&picture(&mut linear, &v, sky, 0, Some(512)));
            for tier in 0..4 {
                let shown = picture(&mut sdr, &v, sky, tier as u8, None);
                light[tier] += green(&picture(&mut linear, &v, sky, tier as u8, None));
                for (scale, k) in [1, 4].into_iter().enumerate() {
                    let (a, b) = (blocks(&exact, size.0 as usize, k), blocks(&shown, size.0 as usize, k));
                    for (a, b) in a.iter().zip(&b).filter(|(a, b)| **a != [0.0; 3] || **b != [0.0; 3]) {
                        let worst = (0..3).map(|c| (a[c] - b[c]).abs()).fold(0.0, f64::max);
                        let (sum, n) = &mut squares[scale][tier];
                        (*sum, *n) = (*sum + worst * worst, *n + 1);
                    }
                }
            }
        }
        let errors = squares.map(|s| s.map(|(sum, n)| (sum / n.max(1) as f64).sqrt()));
        let shares = [0, 1, 2, 3].map(|t| light[t] / light[4]);
        println!("{}: pixels off by {:.1?}, 4 x 4 by {:.1?} steps, {shares:.3?} of the light", kind.0, errors[0], errors[1]);
        for tier in 0..4 {
            let name = kind.0;
            for (scale, of) in ["pixels", "4 x 4 pixels"].iter().enumerate() {
                let (error, limit) = (errors[scale][tier], kind.4[scale][tier]);
                assert!(error < limit, "{name}, tier {tier}: {of} off by {error:.1} steps, {limit} allowed");
            }
            // Inside the layer the camera may stand in a curtain: then a few
            // places decide about all of the light.
            let allowed = if name == "inside" { [0.10, 0.06, 0.04, 0.015] } else { [0.08, 0.03, 0.025, 0.01] }[tier];
            assert!((shares[tier] - 1.0).abs() < allowed, "{name}, tier {tier}: {:.3} of the light", shares[tier]);
        }
    }
}

/// From far away a pixel is taller than the layer that glows. The shader takes one
/// ray for it, which may pass above or below all of the light; the reference takes
/// many. Where the aurora stands on the edge of the Earth both must show it in the
/// same rows and as bright, wherever the rows happen to lie: else it comes and goes
/// while the Earth moves through the picture.
#[test]
fn e2e_aurora_is_as_tall_from_far_away() {
    // Rows in 615 km, and how much of the light may be in other rows, or missing. Of the two at the end
    // the upper one has its middle 23 km above all of the light, and still sees much of the red: 17%, which
    // a program loses that takes such a row for empty. As it is up to 4.5% are off there, and 6% may be.
    aurora_is_as_tall_from(1.2, &[(20, 0.01), (12, 0.02), (6, 0.03), (3, 0.03), (2, 0.06)]);
}

/// From the Moon's distance and beyond, too, where a place on the ray that is counted from the
/// viewer is as coarse as the distance is large.
#[test]
fn e2e_aurora_is_as_tall_from_the_moon() {
    for radii in [60.0, 157.0, 600.0] {
        aurora_is_as_tall_from(radii, &[(20, 0.015), (6, 0.03)]);
    }
}

fn aurora_is_as_tall_from(radii: f64, rows_and_allowed: &[(u32, f64)]) {
    let _gpu = gpu_lock();
    let mut rng = Rng(30);
    for &(rows, allowed) in rows_and_allowed {
        let size = (rows * 3 / 2, rows);
        let km = 614.7 / rows as f64;
        let mut eng = engine(size.0, size.1, LINEAR);
        let at: Vec<(u32, u32)> = (0..size.0 * size.1).map(|n| (n % size.0, n / size.0)).collect();
        for lower in [0.0, 0.5] {
            let mut v = from_farther_aside(size, radii);
            let c = v.camera;
            let row = 2.0 * (0.5 * c.fov_y).tan() / rows as f64;
            v.camera = Camera::look_at(c.pos, c.pos + (c.forward() + c.up() * (lower * row)) * 1.0e6, c.up(), c.fov_y);
            let (mut shown, mut exact) = (vec![[0.0; 3]; rows as usize], vec![[0.0; 3]; rows as usize]);
            for kp in [3.0, 6.0] {
                let sky = Sky { kp, seconds: rng.range(0.0, 1024.0) };
                let shot = drawn(&mut eng, &v, sky, Features::AURORA, Some(512));
                // A ray every five kilometres.
                let truth = Aurora::new(sky, v.sun_dir).pixels(&v, &at, (km / 5.0).round() as u32, 5000.0);
                for (n, (a, b)) in shot.iter().zip(&truth).enumerate() {
                    let row = n / size.0 as usize;
                    for c in 0..3 {
                        shown[row][c] += a[c] * 10f64.powf(-0.25 * kp as f64);
                        exact[row][c] += b[c] * 10f64.powf(-0.25 * kp as f64);
                    }
                }
            }
            // The green of the curtains, and the red above them.
            for (c, colour) in [(1, "green"), (0, "red")] {
                let all: f64 = exact.iter().map(|row| row[c]).sum();
                let elsewhere = shown.iter().zip(&exact).map(|(a, b)| (a[c] - b[c]).abs()).sum::<f64>() / all;
                let share = shown.iter().map(|row| row[c]).sum::<f64>() / all;
                println!(
                    "{radii} radii, pixels of {km:.0} km, {lower} lower, {colour}: {share:.3} of the light, {elsewhere:.3} in other rows"
                );
                let from = format!("from {radii} radii, pixels of {km:.0} km");
                assert!(elsewhere < allowed, "{from}: {:.1}% of the {colour} light is in other rows", 100.0 * elsewhere);
                assert!((share - 1.0).abs() < allowed, "{from}: {share:.3} of the {colour} light");
            }
        }
    }
}

/// What a pixel shows from far away, where it covers several folds of a curtain and
/// more than one ray, is what 36 rays through it see on average. In steps of an 8-bit
/// display, the root mean square over pixels and over the means of 4 x 4 of them, for
/// each tier. The limits are 5% to 12% above what was measured (docs/parts/aurora.md).
#[test]
fn e2e_aurora_from_far_away_is_what_many_rays_see() {
    /// Of 4 x 4 pixels, in each view.
    const BLOCKS: usize = 80;
    let _gpu = gpu_lock();
    let size = (480, 300);
    let mut eng = engine(size.0, size.1, OutputMode::SdrSrgb);
    let mut rng = Rng(41);
    let steps = |light: &[f64; 3]| light.map(|c| 255.0 * srgb_oetf(tonemap_aces(c.max(0.0))));
    let worst = |a: &[f64; 3], b: &[f64; 3]| (0..3).map(|c| (a[c] - b[c]).abs()).fold(0.0, f64::max);
    let mean = |of: &[[f64; 3]]| [0, 1, 2].map(|c| of.iter().map(|x| x[c]).sum::<f64>() / of.len() as f64);
    // Pixels of 3 to 18 km straight down, larger towards the edge of the Earth, and of
    // 36 to 61 km.
    const PLACES: [Kind; 2] = [
        ("high orbit", (800_000, 5_000_000), (-1.5, -0.5), 1.0, [[9.1, 5.9, 4.1, 2.4], [4.5, 2.9, 2.0, 0.95]]),
        ("far away", (15_000_000, 25_000_000), (-1.57, -1.4), 0.7, [[5.6, 5.4, 5.4, 5.4], [1.3, 1.2, 1.18, 1.18]]),
    ];
    for kind in &PLACES {
        let (name, .., allowed) = kind;
        let mut squares = [[0.0f64; 4]; 2];
        for n in 0..4 {
            let sky = Sky { kp: 2.0 + n as f32, seconds: rng.range(0.0, 1024.0) };
            let mut shown = |v: &View| {
                [0, 1, 2, 3].map(|tier| {
                    let mut frame = Frame::new();
                    let settings = Settings { features: Features::AURORA, tier, output: OutputMode::SdrSrgb };
                    build_frame_under(&mut frame, v, &sky, &settings).expect("frame");
                    eng.render(&frame).expect("render");
                    eng.pixels().chunks_exact(4).map(|p| [p[0], p[1], p[2]].map(f64::from)).collect::<Vec<_>>()
                })
            };
            // Blocks of 4 x 4 pixels in the dark, with some aurora in them.
            let found = (0..100).find_map(|_| {
                let v = night_view(&mut rng, kind, size);
                let shown = shown(&v);
                let mut at = Vec::new();
                for _ in 0..2_000 {
                    let (x, y) = (rng.next_u64() as u32 % (size.0 / 4) * 4, rng.next_u64() as u32 % (size.1 / 4) * 4);
                    let block = (0..16).map(|k| (x + k % 4, y + k / 4));
                    let lit = block.clone().any(|(x, y)| shown[3][(y * size.0 + x) as usize] != [0.0; 3]);
                    if at.len() < BLOCKS * 16 && lit && !block.clone().any(|(x, y)| sunlit(&v, x, y)) {
                        at.extend(block);
                    }
                }
                (at.len() == BLOCKS * 16).then_some((v, shown, at))
            });
            let (v, shown, at) = found.expect("a view of an aurora");
            let exact: Vec<_> = Aurora::new(sky, v.sun_dir).pixels(&v, &at, 6, 5000.0).iter().map(steps).collect();
            for (tier, shown) in shown.iter().enumerate() {
                let shown: Vec<_> = at.iter().map(|(x, y)| shown[(y * size.0 + x) as usize]).collect();
                squares[0][tier] += shown.iter().zip(&exact).map(|(a, b)| worst(a, b).powi(2)).sum::<f64>() / 16.0;
                squares[1][tier] += shown.chunks(16).zip(exact.chunks(16)).map(|(a, b)| worst(&mean(a), &mean(b)).powi(2)).sum::<f64>();
            }
        }
        let off = squares.map(|of| of.map(|sum| (sum / (4 * BLOCKS) as f64).sqrt()));
        println!("{name}: pixels off by {:.2?}, 4 x 4 by {:.2?} steps", off[0], off[1]);
        for (off, allowed) in off.as_flattened().iter().zip(allowed.as_flattened()) {
            assert!(off < allowed, "{name}: off by {off:.2} steps, {allowed} allowed");
        }
    }
}

/// The grain of few samples stays on the screen while the sky moves past: as the
/// camera turns, a place shows another error in every picture. Single pixels
/// flicker with that. What an eye sees does not: a few of them together hardly
/// change, and over the pictures that it sees as one while it follows the turn, the
/// grain averages out. Without the shift every place would keep its error.
///
/// Here the camera turns by a pixel per picture. The numbers are those of the table
/// in docs/parts/aurora.md, the limits 10% above.
#[test]
fn e2e_grain_of_the_aurora_averages_out_as_the_camera_turns() {
    /// A piece out of the middle of pictures 300 pixels high, with room to turn.
    const SIZE: (u32, u32) = (96, 80);
    const PART: usize = 80;
    let _gpu = gpu_lock();
    let mut eng = engine(SIZE.0, SIZE.1, OutputMode::SdrSrgb);
    let mut rng = Rng(11);
    let mut picture = |view: &View, sky: Sky, tier: u8, samples: Option<u32>, turned: usize| -> Vec<u8> {
        let c = &view.camera;
        let pixel = 2.0 * (0.5 * c.fov_y).tan() / SIZE.1 as f64;
        let ahead = c.forward() + c.right() * (turned as f64 * pixel);
        let v = View { camera: Camera::look_at(c.pos, c.pos + ahead * 1.0e6, c.up(), c.fov_y), ..*view };
        let mut frame = Frame::new();
        build_frame_under(&mut frame, &v, &sky, &Settings { features: Features::AURORA, tier, output: OutputMode::SdrSrgb })
            .expect("frame");
        eng.render(&if let Some(samples) = samples { with_samples(frame, samples) } else { frame }).expect("render");
        // What was in the middle at first has moved to the left by as much.
        let left = 8 - turned;
        let rows = eng.pixels().chunks_exact(4 * SIZE.0 as usize);
        rows.flat_map(|row| row[4 * left..4 * (left + PART)].to_vec()).collect()
    };
    // By tier: squares of what a pixel, and 4 x 4 of them, change from one picture to
    // the next, are off in one, and in the mean of four.
    let mut squares = [[[(0.0f64, 0u32); 2]; 3]; 4];
    for kind in KINDS.iter().filter(|kind| ["ground", "aircraft", "limb", "low orbit"].contains(&kind.0)) {
        for n in 0..4 {
            let sky = Sky { kp: 2.0 + n as f32, seconds: n as f64 * 11.0 };
            // One with an aurora all over it.
            let found = (0..200).find_map(|_| {
                let mut v = night_view(&mut rng, kind, SIZE);
                v.camera.fov_y = 2.0 * ((0.5 * kind.3).tan() * SIZE.1 as f64 / 300.0).atan();
                let exact = picture(&v, sky, 0, Some(512), 0);
                let lit = exact.chunks_exact(4).filter(|p| p[..3] != [0; 3]).count();
                (lit > PART * PART * 2 / 3).then_some((v, exact))
            });
            let (v, exact) = found.expect("a view of an aurora");
            for (tier, squares) in squares.iter_mut().enumerate() {
                let shown: Vec<Vec<u8>> = (0..4).map(|k| picture(&v, sky, tier as u8, None, k)).collect();
                for (scale, k) in [1, 4].into_iter().enumerate() {
                    let exact = blocks(&exact, PART, k);
                    let shown: Vec<_> = shown.iter().map(|p| blocks(p, PART, k)).collect();
                    let mean: Vec<[f64; 3]> =
                        (0..exact.len()).map(|n| [0, 1, 2].map(|c| shown.iter().map(|p| p[n][c]).sum::<f64>() / 4.0)).collect();
                    let mut add = |what: usize, a: &[[f64; 3]], b: &[[f64; 3]]| {
                        for (a, b) in a.iter().zip(b).filter(|(a, b)| **a != [0.0; 3] || **b != [0.0; 3]) {
                            let worst = (0..3).map(|c| (a[c] - b[c]).abs()).fold(0.0, f64::max);
                            let (sum, n) = &mut squares[what][scale];
                            (*sum, *n) = (*sum + worst * worst, *n + 1);
                        }
                    };
                    (1..4).for_each(|k| add(0, &shown[k - 1], &shown[k]));
                    shown.iter().for_each(|shown| add(1, &exact, shown));
                    add(2, &exact, &mean);
                }
            }
        }
    }
    let allowed = [([31.6, 2.6], 20.4), ([21.1, 1.8], 17.3), ([16.8, 1.4], 14.7), ([10.9, 0.8], 7.8)];
    for (tier, (all, (flicker, error))) in squares.iter().zip(allowed).enumerate() {
        let [change, one, four] = all.map(|of| of.map(|(sum, n)| (sum / n as f64).sqrt()));
        println!("tier {tier}: from picture to picture {change:.1?}, one is off by {one:.1?}, four by {four:.1?} (pixels, 4 x 4)");
        assert!(change[0] < flicker[0] && change[1] < flicker[1], "tier {tier}: changes by {change:.1?} from picture to picture");
        assert!(four[0] < error && four[0] < 0.9 * one[0], "tier {tier}: four pictures are off by {:.1}, one by {:.1}", four[0], one[0]);
        assert!(four[1] < 1.01 * one[1], "tier {tier}: over 4 x 4 pixels four pictures are off by {:.1}, one by {:.1}", four[1], one[1]);
    }
}

#[test]
fn e2e_aurora_moves_slowly_and_never_jumps() {
    let _gpu = gpu_lock();
    let size = (128, 128);
    let mut eng = engine(size.0, size.1, LINEAR);
    let v = from_above(2.0, 60.0, size, winter().0);
    let mut at = |seconds: f64| shoot(&mut eng, &v, Sky { kp: 5.0, seconds }, Features::AURORA, 2);
    let total = |a: &[[f64; 3]]| a.iter().map(|p| p[1]).sum::<f64>();
    let change = |a: &[[f64; 3]], b: &[[f64; 3]]| a.iter().zip(b).map(|(a, b)| (a[1] - b[1]).abs()).sum::<f64>() / total(a);
    let first = at(0.0);
    assert!(total(&first) > 1.0);
    // The pattern comes back after 1024 s, and time may be any number.
    assert!(at(1024.0) == first && at(1_700_000_000.0 - 1_700_000_000.0f64.rem_euclid(1024.0)) == first && at(-1024.0) == first);
    let frame = change(&first, &at(1.0 / 60.0));
    assert!(frame < 0.01, "one frame later {:.1}% of the light has moved", 100.0 * frame);
    let around_the_wrap = change(&at(1023.99), &at(1024.01));
    assert!(around_the_wrap < 0.01, "at the wrap {:.1}% jumps", 100.0 * around_the_wrap);
    assert!(change(&first, &at(20.0)) > 0.1, "it does not move");
}

#[test]
fn e2e_aurora_that_is_off_is_absent() {
    let _gpu = gpu_lock();
    let size = (96, 96);
    let mut eng = engine(size.0, size.1, LINEAR);
    let v = from_above(3.0, 40.0, size, winter().0);
    // Off, neither the picture nor the packet knows of the sky.
    let packet = |sky: Sky, features: Features| {
        let mut f = Frame::new();
        build_frame_under(&mut f, &v, &sky, &Settings { features, tier: 3, output: LINEAR }).unwrap();
        f.packets()[0]
    };
    let (quiet, storm) = (Sky { kp: 0.0, seconds: 0.0 }, Sky { kp: 9.0, seconds: 500.0 });
    for features in [Features::NONE, Features::GRATICULE, Features::ATMOSPHERE, Features::ALL] {
        assert_eq!(packet(quiet, features), packet(storm, features), "{features:?}");
        assert!(shoot(&mut eng, &v, quiet, features, 1) == shoot(&mut eng, &v, storm, features, 1));
        assert_ne!(packet(quiet, features.with(Features::AURORA)), packet(storm, features.with(Features::AURORA)));
    }
    assert!(!Features::ALL.contains(Features::AURORA), "the foundation's set stays what it was");
    // On, it adds light and takes none away, with whatever else is on.
    let without = shoot(&mut eng, &v, storm, Features::ATMOSPHERE, 1);
    let with = shoot(&mut eng, &v, storm, Features::ATMOSPHERE.with(Features::AURORA), 1);
    let luminance = |p: &[f64; 3]| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
    let brighter = without.iter().zip(&with).filter(|(a, b)| luminance(b) > luminance(a)).count();
    assert!(brighter > 1000 && without.iter().zip(&with).all(|(a, b)| luminance(b) >= luminance(a)), "{brighter}");
}

/// A frame that asks for a sky without sense gets a quiet one.
#[test]
fn e2e_aurora_takes_any_number_for_an_answer() {
    let _gpu = gpu_lock();
    let mut eng = engine(48, 48, LINEAR);
    let v = from_above(3.0, 40.0, (48, 48), winter().0);
    let numbers = [f32::NAN, f32::INFINITY, -5.0, 1.0e30, 9.04, 0.0];
    for kp in numbers {
        for seconds in [f64::NAN, f64::NEG_INFINITY, -1.0e300, 1.0e300, 1023.9999999] {
            let shot = shoot(&mut eng, &v, Sky { kp, seconds }, Features::AURORA, 0);
            assert!(shot.iter().flatten().all(|c| c.is_finite()), "Kp {kp}, {seconds} s");
        }
    }
}
