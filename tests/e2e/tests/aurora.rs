//! The aurora, seen from outside: where it is, at what height, in what
//! colour, how bright, and that it is absent when it is off. Expectations come
//! from the model as docs/parts/aurora.md states it, from geodetic heights
//! along the ray, and from the CIE's colour matching functions; not from the
//! shader.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Engine, PixelLayout, Settings, build_frame_under};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::{Geodetic, WGS84_A, ecef_to_geodetic, ray_ellipsoid};
use atlas_globe::look::NIGHT_EXPOSURE;
use atlas_math::{DVec3, f16_to_f32};
use e2e::atmosphere_reference::{EARTH, Quadrature, sun_transmittance};
use e2e::reference::{bt709_to_bt2020, pq_oetf, screen_ray, srgb_oetf, tonemap_aces};
use e2e::{Rng, SUN, decode_rgb8, engine, gpu_lock};
use std::f64::consts::PI;

const LINEAR: OutputMode = OutputMode::LinearHdr;
/// Brings auroras near 1, where half floats are at their best.
const EXPOSURE: f32 = 4.0e6;

/// The northern end of the Earth's magnetic dipole in 2025.
fn magnetic_pole() -> DVec3 {
    let (lat, lon) = (80.8f64.to_radians(), (-72.8f64).to_radians());
    DVec3::new(lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin())
}

/// A sun that leaves the whole northern oval in the dark, and the direction of
/// magnetic midnight, at right angles to the dipole.
fn winter() -> (DVec3, DVec3) {
    let m = magnetic_pole();
    let sideways = m.cross(DVec3::X).normalize();
    let sun = (sideways * 1.0 - m * 0.7).normalize();
    (sun, (m * sun.dot(m) - sun).normalize())
}

/// Renders. Pixels that show sunlit ground, a million times too bright at this
/// exposure, are reported black.
/// ([`sunlit`] tells which.)
fn shoot(eng: &mut Engine, view: &View, sky: Sky, features: Features, tier: u8) -> Vec<[f64; 3]> {
    let mut frame = Frame::new();
    build_frame_under(&mut frame, view, &sky, &Settings { features, tier, output: LINEAR }).expect("frame");
    eng.render(&frame).expect("render");
    let half = |b: &[u8]| f16_to_f32(u16::from_le_bytes([b[0], b[1]])) as f64;
    let mut out: Vec<[f64; 3]> = eng.pixels().chunks_exact(8).map(|p| [half(&p[0..2]), half(&p[2..4]), half(&p[4..6])]).collect();
    for (n, rgb) in out.iter_mut().enumerate() {
        if sunlit(view, n as u32 % view.width, n as u32 / view.width) {
            *rgb = [0.0; 3];
        }
    }
    out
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
    View { camera, width: size.0, height: size.1, sun_dir, sun_illuminance: SUN, exposure: EXPOSURE }
}

/// Above the magnetic pole, looking down at it.
fn from_above(radii: f64, fov: f64, size: (u32, u32), sun: DVec3) -> View {
    let m = magnetic_pole();
    view(Camera::look_at(m * (radii * WGS84_A), DVec3::ZERO, DVec3::X, fov.to_radians()), size, sun)
}

/// From the side: where the rays graze the Earth they are over the middle of
/// the oval at midnight, 25 degrees from the magnetic pole.
fn from_the_side(size: (u32, u32)) -> (View, DVec3) {
    let (sun, night) = winter();
    let m = magnetic_pole();
    let over = m * 25.0f64.to_radians().cos() + night * 25.0f64.to_radians().sin();
    let back = night * 25.0f64.to_radians().cos() - m * 25.0f64.to_radians().sin();
    let from = over * WGS84_A + back * (1.2 * WGS84_A);
    let camera = Camera::look_at(from, over * (WGS84_A * 1.03), over, 4.6f64.to_radians());
    (view(camera, size, sun), night)
}

/// One point of a ray inside the aurora's layer.
struct Spot {
    height_km: f64,
    /// Degrees from the nearer magnetic pole.
    colat: f64,
    /// 0 at magnetic midnight, 1 at magnetic noon.
    noon: f64,
    /// Cosine between the ray and the vertical.
    slant: f64,
}

/// The ray of a pixel where it is 80 to 330 km high, until it meets the ground.
fn spots(v: &View, x: u32, y: u32, night: DVec3) -> Vec<Spot> {
    let m = magnetic_pole();
    let dir = screen_ray(v, x as f64 + 0.5, y as f64 + 0.5).normalize();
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
        let g = ecef_to_geodetic(p);
        if g.height < 0.0 {
            break;
        }
        if (80.0e3..=330.0e3).contains(&g.height) {
            let q = p.normalize();
            let away = q - m * q.dot(m);
            out.push(Spot {
                height_km: g.height / 1000.0,
                colat: q.dot(m).abs().min(1.0).acos().to_degrees(),
                noon: 0.5 - 0.5 * away.dot(night) / away.length().max(1.0e-9),
                slant: q.dot(dir).abs(),
            });
        }
    }
    out
}

/// Where between the oval's edge towards the equator (0) and its inner edge (1).
fn in_oval(s: &Spot, kp: f64) -> f64 {
    let edge = 23.5 + 2.04 * kp - (8.0 + 0.7 * kp) * s.noon;
    let inner = 14.0 + 5.0 * (1.0 - s.noon);
    (edge - s.colat) / (edge - inner)
}

#[test]
fn e2e_aurora_lies_on_the_oval_around_the_magnetic_pole() {
    let _gpu = gpu_lock();
    let size = (96, 96);
    let mut eng = engine(size.0, size.1, LINEAR);
    let (sun, night) = winter();
    for kp in [0.0, 3.0, 6.0, 9.0] {
        let v = from_above(4.0, 22.0, size, sun);
        let shot = shoot(&mut eng, &v, Sky { kp, seconds: 40.0 }, Features::AURORA, 3);
        let (mut dark, mut lit) = (0, 0);
        for (n, rgb) in shot.iter().enumerate() {
            let (x, y) = (n as u32 % size.0, n as u32 / size.0);
            if sunlit(&v, x, y) {
                continue;
            }
            let path = spots(&v, x, y, night);
            let u: Vec<f64> = path.iter().map(|s| in_oval(s, kp as f64)).collect();
            if u.iter().all(|u| *u < -0.02) || u.iter().all(|u| *u > 1.02) {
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
        let m = magnetic_pole();
        let night = (m * v.sun_dir.dot(m) - v.sun_dir).normalize();
        let kp = (n % 10) as f32;
        let sky = Sky { kp, seconds: n as f64 };
        let (rough, fine) = (shoot(&mut eng, &v, sky, Features::AURORA, 0), shoot(&mut eng, &v, sky, Features::AURORA, 3));
        for _ in 0..120 {
            let (x, y) = (rng.next_u64() as u32 % size.0, rng.next_u64() as u32 % size.1);
            if sunlit(&v, x, y) {
                continue;
            }
            let path = spots(&v, x, y, night);
            let colours = [rough[(y * size.0 + x) as usize], fine[(y * size.0 + x) as usize]];
            let places: Vec<f64> = path.iter().map(|s| in_oval(s, kp as f64)).collect();
            if places.iter().all(|u| *u < -0.02) || places.iter().all(|u| *u > 1.02) {
                assert_eq!(colours, [[0.0; 3]; 2], "{} {n}, pixel {x} {y}: light outside the oval", kind.0);
                dark += 1;
            }
            // Sixty kilometres of the way in the thick of the red glow.
            let glowing = path.iter().zip(&places).filter(|(s, u)| (170.0..290.0).contains(&s.height_km) && (0.2..0.7).contains(*u));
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
    let v = View { exposure: NIGHT_EXPOSURE, ..from_the_side(size).0 };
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
fn kilorayleigh(nm: f64) -> [f64; 3] {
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
fn curtain() -> [f64; 3] {
    let (green, violet) = (kilorayleigh(557.7), kilorayleigh(427.8));
    [0, 1, 2].map(|c| green[c] + 0.2 * violet[c])
}

#[test]
fn e2e_aurora_has_the_heights_and_colours_of_its_lines() {
    let _gpu = gpu_lock();
    let size = (24, 1200);
    let (v, night) = from_the_side(size);
    let mut eng = engine(size.0, size.1, LINEAR);
    let shot = shoot(&mut eng, &v, Sky { kp: 4.0, seconds: 0.0 }, Features::AURORA, 3);
    // Mean of each row by the lowest height its ray comes down to.
    let mut rows: Vec<(f64, [f64; 3])> = Vec::new();
    for y in 0..size.1 {
        let path = spots(&v, size.0 / 2, y, night);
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

#[test]
fn e2e_aurora_is_as_bright_as_its_kilorayleighs() {
    let _gpu = gpu_lock();
    // From so far away that a pixel is wider than any curtain: each shows the
    // mean of its stretch, and the whole oval the mean of all stretches.
    let size = (48, 48);
    let mut eng = engine(size.0, size.1, LINEAR);
    let (sun, night) = winter();
    for kp in [2.0, 5.0, 8.0] {
        let v = from_above(12.0, 9.0, size, sun);
        let shot = shoot(&mut eng, &v, Sky { kp, seconds: 0.0 }, Features::AURORA, 3);
        let (mut seen, mut expected) = (0.0, 0.0);
        for (n, rgb) in shot.iter().enumerate() {
            let path = spots(&v, n as u32 % size.0, n as u32 / size.0, night);
            let nearest_114 = path.iter().min_by(|a, b| (a.height_km - 114.0).abs().total_cmp(&(b.height_km - 114.0).abs()));
            let Some(s) = nearest_114.filter(|_| !sunlit(&v, n as u32 % size.0, n as u32 / size.0)) else { continue };
            let u = in_oval(s, kp as f64);
            // The stated fade at both edges of the oval, and by day.
            let ease = |t: f64| t.clamp(0.0, 1.0).powi(2) * (3.0 - 2.0 * t.clamp(0.0, 1.0));
            let band = ease(u / 0.3) * (1.0 - ease((u - 0.6) / 0.4)) * (1.0 - 0.75 * s.noon);
            // A vertical column of 10^(Kp/4) / 2 kR, seen at a slant.
            expected += 0.5 * 10f64.powf(kp as f64 / 4.0) * band / s.slant * curtain()[1];
            seen += rgb[1] / EXPOSURE as f64;
        }
        let ratio = seen / expected;
        assert!((0.96..1.04).contains(&ratio), "Kp {kp}: {ratio:.3} of the light it should give");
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
const KINDS: [Kind; 6] = [
    ("ground", (10, 20_000), (-0.1, 1.2), 1.0, [[23.8, 15.7, 10.8, 4.8], [14.6, 10.9, 7.9, 3.5]]),
    ("aircraft", (5_000, 80_000), (-0.1, 0.5), 0.8, [[36.9, 26.5, 17.4, 9.6], [28.1, 20.7, 13.5, 7.3]]),
    ("limb", (380_000, 450_000), (-0.32, -0.26), 0.12, [[37.0, 30.5, 22.3, 14.4], [25.7, 24.1, 17.7, 11.9]]),
    ("low orbit", (380_000, 450_000), (-0.7, 0.1), 1.0, [[27.7, 19.5, 13.5, 7.9], [18.5, 12.5, 8.4, 4.5]]),
    ("high orbit", (800_000, 5_000_000), (-1.5, -0.5), 1.0, [[13.6, 7.4, 3.7, 1.4], [6.2, 3.4, 1.8, 0.6]]),
    ("far away", (10_000_000, 25_000_000), (-1.57, -1.4), 0.7, [[8.6, 4.0, 1.7, 0.6], [2.2, 0.9, 0.4, 0.2]]),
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
        let (mut packet, target) = (frame.packets()[0], frame.target);
        packet.key.spec[6] = samples.unwrap_or(packet.key.spec[6]);
        frame.reset();
        frame.target = target;
        frame.push(packet).expect("room");
        eng.render(&frame).expect("render");
        eng.pixels().to_vec()
    };
    let green = |p: &[u8]| p.chunks_exact(8).map(|p| f16_to_f32(u16::from_le_bytes([p[2], p[3]])) as f64).sum::<f64>();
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
            let allowed = [0.08, 0.03, 0.025, 0.01][tier];
            assert!((shares[tier] - 1.0).abs() < allowed, "{name}, tier {tier}: {:.3} of the light", shares[tier]);
        }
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
