//! The atmosphere part, judged on physical behaviour: where there is light,
//! which colour it has, and that it never produces garbage.
#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_frame::{Features, OutputMode, View};
use atlas_geo::{Geodetic, geodetic_to_ecef};
use atlas_math::{DQuat, DVec3};
use e2e::reference;
use e2e::{Rng, SUN, Shot, engine, gpu_lock, orbit_view, shoot};

const W: u32 = 320;
const H: u32 = 240;

/// Brightest pixel that lies outside the planet (in the reference mask) and
/// satisfies `region`; returns (x, y, rgb).
fn brightest_sky(shot: &Shot, mask: &reference::Reference, region: impl Fn(u32, u32) -> bool) -> (u32, u32, [f32; 3]) {
    let mut best = (0, 0, [0.0f32; 3]);
    let mut best_lum = -1.0;
    for y in 0..shot.height {
        for x in 0..shot.width {
            if mask.at(x, y).hit || !region(x, y) {
                continue;
            }
            let lum = shot.luminance(x, y);
            if lum > best_lum {
                best_lum = lum;
                let p = shot.at(x, y);
                best = (x, y, [p[0], p[1], p[2]]);
            }
        }
    }
    best
}

#[test]
fn e2e_atmosphere_limb_is_blue_by_day_and_dark_by_night() {
    let _gpu = gpu_lock();
    // Camera on +X looking at the centre, north up; sun on +Y. In the image
    // the sun-side limb is on the right, the anti-solar limb on the left.
    let view = orbit_view(0.0, 0.0, 3.0, 50.0, W, H, DVec3::new(0.0, 1.0, 0.0));
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    let shot = shoot(&mut eng, &view, Features::ATMOSPHERE, 2);
    let mask = reference::render(&view, false);
    shot.save("atmosphere_half_lit");

    let (_, _, day) = brightest_sky(&shot, &mask, |x, _| x > W / 2);
    let (_, _, night) = brightest_sky(&shot, &mask, |x, _| x < W / 2 - 20);
    assert!(day[2] > 0.02, "no glow at the sunlit limb: {day:?}");
    // At ~70 km per pixel this is the lowest, longest light path: pale, with
    // blue still the strongest channel. (Green is the weakest: ozone absorbs
    // it along the grazing path. The close-up limb test checks the colours
    // by altitude.)
    assert!(day[2] > day[0] && day[2] > day[1], "sunlit limb should be blue-dominant: {day:?}");
    assert!(night.iter().all(|&v| v < 1.0e-4), "glow on the night-side limb: {night:?}");

    // Space away from the planet stays exactly black, alpha exactly 1.
    for (x, y) in [(0, 0), (W - 1, 0), (0, H - 1), (W - 1, H - 1), (2, H / 2), (W - 3, H / 2)] {
        assert_eq!(shot.at(x, y), [0.0, 0.0, 0.0, 1.0], "space at ({x},{y}) is not black");
    }
    // The night side of the ground is black too; the day side is not.
    let night_ground = shot.at(W / 2 - 40, H / 2);
    let day_ground = shot.at(W / 2 + 40, H / 2);
    assert!(night_ground[..3].iter().all(|&v| v < 1.0e-4), "night ground glows: {night_ground:?}");
    assert!(day_ground[2] > 0.01, "day ground is dark: {day_ground:?}");
}

/// Camera in a 400 km orbit above (0°, 0°) looking east at the limb, 10° FOV:
/// one pixel is ~1.7 km of tangent altitude, so the atmosphere is ~60 px tall.
/// Returns the view and the unit vectors at the tangent point of the view
/// axis: (outward normal, direction of view along the ground).
fn limb_view(sun_elevation_deg: f64) -> View {
    let altitude = 400_000.0;
    let dip = (atlas_geo::WGS84_A / (atlas_geo::WGS84_A + altitude)).acos();
    let g = Geodetic::from_degrees(0.0, 0.0, altitude);
    let camera = Camera::from_geodetic(g, core::f64::consts::FRAC_PI_2, -dip, 0.0, (10.0f64).to_radians());
    // Tangent point of the view axis: on the equator, `dip` east of the camera.
    let normal = DVec3::new(dip.cos(), dip.sin(), 0.0);
    let along = DVec3::new(-dip.sin(), dip.cos(), 0.0);
    // Sun ahead of the camera, at the given elevation as seen from that point.
    let e = sun_elevation_deg.to_radians();
    View { camera, width: W, height: H, density: 1.0, sun_dir: along * e.cos() + normal * e.sin(), sun_illuminance: SUN, exposure: 1.0 }
}

/// Colours on the centre column at the given heights (in pixels) above the limb.
fn limb_samples(shot: &Shot, view: &View, px_above: &[u32]) -> Vec<[f32; 3]> {
    let mask = reference::render(view, false);
    let x = W / 2;
    let limb_row = (0..H).find(|&y| mask.at(x, y).hit).expect("limb in frame");
    assert!(limb_row > H / 3 && limb_row < 2 * H / 3, "limb should be near the centre row, is at {limb_row}");
    px_above
        .iter()
        .map(|&k| {
            let p = shot.at(x, limb_row - 1 - k);
            [p[0], p[1], p[2]]
        })
        .collect()
}

#[test]
fn e2e_atmosphere_reddens_at_the_terminator() {
    let _gpu = gpu_lock();
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    let ratio = |c: [f32; 3]| c[0] / c[2];

    // Sunset seen from orbit: the sun is 1° below the horizon of the limb,
    // straight ahead. Light reaching the low limb has grazed the ground.
    let sunset = limb_view(-1.0);
    let sunset_shot = shoot(&mut eng, &sunset, Features::ATMOSPHERE, 3);
    sunset_shot.save("atmosphere_sunset_limb");
    // ~5 km and ~60 km of tangent altitude.
    let s = limb_samples(&sunset_shot, &sunset, &[2, 35]);
    let (sunset_low, sunset_high) = (s[0], s[1]);

    // The same limb with the sun 60° high.
    let day = limb_view(60.0);
    let day_shot = shoot(&mut eng, &day, Features::ATMOSPHERE, 3);
    day_shot.save("atmosphere_day_limb");
    let d = limb_samples(&day_shot, &day, &[2, 35]);
    let (day_low, day_high) = (d[0], d[1]);

    assert!(sunset_low[0] > 1.0e-3, "no light at the sunset limb: {sunset_low:?}");
    assert!(ratio(sunset_low) > 1.5, "low sunset limb should be red, R/B = {} {sunset_low:?}", ratio(sunset_low));
    assert!(ratio(sunset_high) < 0.5 * ratio(sunset_low), "sunset should turn bluer with altitude: {sunset_low:?} -> {sunset_high:?}");
    assert!(ratio(day_high) < 0.35, "high day limb should be deep blue, R/B = {} {day_high:?}", ratio(day_high));
    assert!(ratio(day_low) < 1.0, "day limb should not be red: {day_low:?}");
    assert!(ratio(sunset_low) > 2.0 * ratio(day_low), "sunset R/B {} vs day R/B {}", ratio(sunset_low), ratio(day_low));
}

#[test]
fn e2e_atmosphere_adds_blue_haze_over_the_day_side() {
    let _gpu = gpu_lock();
    // Sun behind the camera: full disc lit.
    let view = orbit_view(10.0, 30.0, 3.0, 50.0, W, H, DVec3::new(0.85, 0.5, 0.17));
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    let with = shoot(&mut eng, &view, Features::ATMOSPHERE, 2);
    let without = shoot(&mut eng, &view, Features::NONE, 2);
    let (cx, cy) = (W / 2, H / 2);
    let (a, b) = (with.at(cx, cy), without.at(cx, cy));
    // Over dark ocean the light scattered towards the camera outweighs what
    // the air removes from the ground's reflection, in every channel.
    for c in 0..3 {
        assert!(a[c] > b[c], "channel {c}: with atmosphere {a:?}, without {b:?}");
    }
    // The ground's own blue is dimmed on the way down and up again
    // (two passes at ~77% transmittance), so what remains above
    // 0.59 * ground is in-scattered light; it must be blue-dominant.
    let inscatter_floor = [0, 1, 2].map(|c| a[c] - b[c]);
    let inscatter_ceiling = [0, 1, 2].map(|c| a[c]);
    assert!(inscatter_ceiling[0] < inscatter_floor[2] + 0.6 * b[2], "red in-scatter {} rivals blue", inscatter_ceiling[0]);
    // Magnitude: single Rayleigh back-scatter at nadir is
    // sun * phase(180°) * (1 - exp(-2 tau)) / 2 = pi * 0.119 * 0.206 = 0.077 in
    // blue (tau = 0.265). Blue seen = 0.59 * 0.14 + 0.077 = 0.16.
    assert!((a[2] - 0.16).abs() < 0.03, "blue radiance at nadir {} (expected ~0.16)", a[2]);
}

#[test]
fn e2e_atmosphere_tiers_converge() {
    let _gpu = gpu_lock();
    let view = orbit_view(20.0, -60.0, 2.5, 55.0, W, H, DVec3::new(0.3, -0.8, 0.5));
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    let shots: Vec<Shot> = (0..=atlas_globe::MAX_TIER).map(|t| shoot(&mut eng, &view, Features::ATMOSPHERE, t)).collect();
    let best = shots.last().unwrap();
    // Mean absolute difference to the best tier, relative to its mean level.
    let mean: f64 = best.rgba.iter().map(|p| (p[0] + p[1] + p[2]) as f64).sum::<f64>() / best.rgba.len() as f64;
    let diff = |s: &Shot| {
        s.rgba.iter().zip(&best.rgba).map(|(a, b)| (0..3).map(|c| (a[c] - b[c]).abs() as f64).sum::<f64>()).sum::<f64>()
            / best.rgba.len() as f64
            / mean
    };
    let errors: Vec<f64> = shots.iter().map(diff).collect();
    assert!(mean > 0.01, "frame is nearly black: mean {mean}");
    // Each tier is closer to the reference tier than the one below it...
    assert!(errors[0] > errors[1] && errors[1] > errors[2], "tiers do not converge: {errors:?}");
    // ...and even the cheapest tier is recognisably the same image.
    assert!(errors[0] < 0.25, "tier 0 is {:.1}% off the best tier", errors[0] * 100.0);
    assert!(errors[2] < 0.08, "tier 2 is {:.1}% off the best tier", errors[2] * 100.0);
    assert_eq!(errors[3], 0.0);
}

#[test]
fn e2e_atmosphere_is_finite_and_sane_from_every_angle() {
    let _gpu = gpu_lock();
    let (w, h) = (96, 72);
    let mut eng = engine(w, h, OutputMode::LinearHdr);
    let mut rng = Rng(0x5EED_0000_0000_0042);
    let mut inside_atmosphere = 0;
    let mut frames_with_light = 0;
    for pose in 0..64 {
        let altitude = 2.0 * (1.5e7f64).powf(rng.unit());
        let dir = rng.direction();
        let g = Geodetic { lat: dir.z.asin(), lon: dir.y.atan2(dir.x), height: altitude };
        let view = View {
            camera: Camera {
                pos: geodetic_to_ecef(g),
                orient: DQuat::from_axis_angle(rng.direction(), rng.range(0.0, core::f64::consts::TAU)),
                fov_y: rng.range(20.0, 120.0f64).to_radians(),
            },
            width: w,
            height: h,
            density: 1.0,
            sun_dir: rng.direction(),
            sun_illuminance: SUN,
            exposure: 1.0,
        };
        let tier = (pose % 4) as u8;
        let shot = shoot(&mut eng, &view, Features::ALL, tier);
        let mut max = 0.0f32;
        for p in &shot.rgba {
            assert!(p.iter().all(|v| v.is_finite()), "pose {pose}: NaN/Inf at altitude {altitude:.1} m");
            assert!(p[..3].iter().all(|&v| v >= 0.0), "pose {pose}: negative radiance {p:?}");
            assert_eq!(p[3], 1.0);
            max = max.max(p[0]).max(p[1]).max(p[2]);
        }
        // Looking into the sun the Mie forward peak reaches ~10x a white
        // surface; a numerical blow-up would be orders of magnitude beyond.
        assert!(max < 50.0, "pose {pose}: radiance {max} at altitude {altitude:.1} m");
        inside_atmosphere += (altitude < atlas_globe::ATMOSPHERE_HEIGHT) as u32;
        frames_with_light += (max > 1.0e-3) as u32;
    }
    assert!(inside_atmosphere >= 20, "only {inside_atmosphere} poses inside the atmosphere");
    assert!(frames_with_light >= 20, "only {frames_with_light} poses see any light");
}

#[test]
fn e2e_sky_from_the_ground_is_blue_at_noon_and_dark_at_midnight() {
    let _gpu = gpu_lock();
    let (w, h) = (64, 64);
    let g = Geodetic::from_degrees(0.0, 0.0, 2.0);
    let up = atlas_geo::surface_normal(g.lat, g.lon);
    // Look 45° above the horizon, away from the sun's azimuth.
    let cam = Camera::from_geodetic(g, 0.0, (45.0f64).to_radians(), 0.0, (40.0f64).to_radians());
    let mut eng = engine(w, h, OutputMode::LinearHdr);
    let look =
        |sun: DVec3| View { camera: cam, width: w, height: h, density: 1.0, sun_dir: sun.normalize(), sun_illuminance: SUN, exposure: 1.0 };
    // Sun 30° from the zenith, towards the east.
    let noon = shoot(&mut eng, &look(up * 0.866 + DVec3::new(0.0, 0.5, 0.0)), Features::ATMOSPHERE, 3);
    let midnight = shoot(&mut eng, &look(-up), Features::ATMOSPHERE, 3);
    let c = noon.at(w / 2, h / 2);
    assert!(c[2] > c[1] && c[1] > c[0], "noon sky is not blue: {c:?}");
    assert!(c[2] > 0.02 && c[2] < 1.0, "noon sky blue radiance {}", c[2]);
    assert!(midnight.rgba.iter().all(|p| p[0] == 0.0 && p[1] == 0.0 && p[2] == 0.0), "light in the midnight sky");
}
