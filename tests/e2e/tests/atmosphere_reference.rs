//! The atmosphere against the truth: pixels of the real engine compared with
//! an independent `f64` single-scattering reference
//! (`tests/e2e/src/atmosphere_reference.rs`) in ECEF metres.
//!
//! Two questions are kept apart:
//!
//! - Is the shader's *model* right (geometry, coefficients, phase, shadow)?
//!   With very many march steps its quadrature error vanishes and what is
//!   left is the model: `e2e_atmosphere_shader_converges_to_the_f64_reference`.
//! - How far from the truth is each *tier* with its few steps? The numbers in
//!   the tables below are measurements (SwiftShader; Mesa's are within 0.04% of
//!   them), and a test fails beyond `MARGIN` times the measurement.
//!   `docs/parts/atmosphere.md` has the same tables;
//!   `cargo test -p e2e --test atmosphere_reference -- --nocapture` prints them.
//!
//! Errors are relative to the reference, worst of the three channels, with
//! the denominator floored at `FLOOR`.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::Engine;
use atlas_frame::{Features, OutputMode, View};
use atlas_geo::{Geodetic, WGS84_A, WGS84_E2, ecef_to_geodetic, enu_basis, geodetic_to_ecef, ray_ellipsoid};
use atlas_globe::look::{exposure_for, light_in_view};
use atlas_math::DVec3;
use e2e::atmosphere_reference::{self as truth, EARTH, Quadrature, Ray};
use e2e::reference::{srgb_oetf, tonemap_aces};
use e2e::{Rng, SUN, engine, globe_frame, gpu_lock, light_of, shoot};
use std::sync::OnceLock;

const W: u32 = 64;
const H: u32 = 48;

/// Radiance below which errors count as absolute: 1e-4 of a white surface in
/// full sun, darker than the first code of an 8-bit display.
const FLOOR: f64 = 1.0e-4;

/// Tolerance over the measurements recorded in this file.
const MARGIN: f64 = 1.1;

/// The shader's shell ends at |p| = 1 + 100 km / a in unit space, which is
/// 100 km at the equator and 99.66 km at the poles. Only rays that never come
/// below this height can tell.
const TOP_REGION: f64 = 80_000.0;

/// The air out of a table, which a pass before that of the picture fills.
const TABLE: Features = Features::ATMOSPHERE.with(Features::AIR_TABLE);

type Rgba = [f32; 4];

fn error(gpu: Rgba, r: &Ray) -> f64 {
    (0..3).map(|c| (gpu[c] as f64 - r.rgb[c]).abs() / r.rgb[c].max(FLOOR)).fold(0.0, f64::max)
}

/// The same in steps of an ordinary display, of which there are 255.
fn steps(gpu: Rgba, r: &Ray) -> f64 {
    let step = |light: f64| 255.0 * srgb_oetf(tonemap_aces(light));
    (0..3).map(|c| (step(gpu[c] as f64) - step(r.rgb[c])).abs()).fold(0.0, f64::max)
}

// ---------------------------------------------------------------- scenes

/// Direction to a sun that stands at `elevation` and `azimuth` (clockwise
/// from north), in degrees, as seen from (lat, lon).
fn sun_at(lat: f64, lon: f64, elevation: f64, azimuth: f64) -> DVec3 {
    let (east, north, up) = enu_basis(lat.to_radians(), lon.to_radians());
    let (e, a) = (elevation.to_radians(), azimuth.to_radians());
    (up * e.sin() + (north * a.cos() + east * a.sin()) * e.cos()).normalize()
}

/// Direction to a sun of the given declination above a longitude, degrees.
fn sun_over(declination: f64, lon: f64) -> DVec3 {
    let (d, l) = (declination.to_radians(), lon.to_radians());
    DVec3::new(d.cos() * l.cos(), d.cos() * l.sin(), d.sin())
}

fn view(camera: Camera, sun_dir: DVec3) -> View {
    View { camera, width: W, height: H, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: 1.0 }
}

/// Above (lat, lon), `radii` from the Earth's centre, looking at the centre.
fn orbit(lat: f64, lon: f64, radii: f64, fov: f64, sun: DVec3) -> View {
    let dir = geodetic_to_ecef(Geodetic::from_degrees(lat, lon, 0.0)).normalize();
    let up_hint = if lat.abs() > 80.0 { DVec3::X } else { DVec3::Z };
    view(Camera::look_at(dir * (radii * WGS84_A), DVec3::ZERO, up_hint, fov.to_radians()), sun)
}

fn at(lat: f64, lon: f64, height: f64, heading: f64, pitch: f64, fov: f64, sun: DVec3) -> View {
    let g = Geodetic::from_degrees(lat, lon, height);
    view(Camera::from_geodetic(g, heading.to_radians(), pitch.to_radians(), 0.0, fov.to_radians()), sun)
}

struct Scene {
    name: &'static str,
    view: View,
    /// Largest error of tier 3 at any judged pixel, measured, percent. (With a driver that cuts light to 16 bits and
    /// does not round it they are up to 0.04 more. So those below 0.5 have a little more here.)
    tier3: f64,
}

/// Day side at nadir and at slant, limbs, terminator, twilight and night;
/// from 2 m, 10 km, 400 km and beyond; at the equator, mid latitudes and the
/// poles. The sun is out of the equatorial plane in most: a sun direction
/// that is not mapped into unit space is most wrong there.
fn scenes() -> Vec<Scene> {
    const JUNE: f64 = 23.44;
    let s = |name, tier3, view| Scene { name, view, tier3 };
    vec![
        s("orbit_day_midlat", 0.30, orbit(35.0, 20.0, 3.0, 40.0, sun_at(35.0, 20.0, 55.0, 160.0))),
        s("orbit_day_equator", 0.30, orbit(0.0, 0.0, 4.0, 30.0, sun_at(0.0, 0.0, 70.0, 90.0))),
        s("orbit_terminator_midlat", 1.27, orbit(45.0, -30.0, 2.5, 50.0, sun_at(45.0, -30.0, 2.0, 60.0))),
        s("orbit_terminator_june", 1.40, orbit(20.0, -80.0, 3.0, 45.0, sun_over(JUNE, 10.0))),
        s("orbit_polar", 1.18, orbit(82.0, 0.0, 2.0, 60.0, sun_at(82.0, 0.0, 20.0, 180.0))),
        s("orbit_polar_night", 2.01, orbit(-75.0, 40.0, 2.2, 55.0, sun_over(JUNE, 40.0))),
        s("limb_day_midlat", 1.09, at(45.0, 0.0, 4.0e5, 90.0, -19.0, 12.0, sun_at(45.0, 25.0, 25.0, 70.0))),
        s("limb_twilight_midlat", 0.46, at(45.0, 0.0, 4.0e5, 90.0, -19.0, 12.0, sun_at(45.0, 25.0, -2.0, 70.0))),
        s("limb_night_equator", 0.00, at(0.0, 0.0, 4.0e5, 90.0, -19.0, 12.0, sun_over(-JUNE, 200.0))),
        s("limb_day_polar", 1.25, at(70.0, 0.0, 4.0e5, 0.0, -19.0, 12.0, sun_at(85.0, 0.0, 30.0, 0.0))),
        s("limb_toward_sun_midlat", 2.45, limb_and_sun(13.0)),
        s("aircraft_midlat", 0.35, at(60.0, 30.0, 1.0e4, 0.0, -15.0, 60.0, sun_at(60.0, 30.0, 35.0, 120.0))),
        s("aircraft_down_polar", 0.30, at(-75.0, 0.0, 1.0e4, 90.0, -50.0, 60.0, sun_at(-75.0, 0.0, 12.0, 0.0))),
        s("aircraft_horizon_equator", 0.65, at(0.0, 30.0, 1.0e4, 45.0, 0.0, 60.0, sun_at(0.0, 30.0, 50.0, 180.0))),
        s("aircraft_dusk_polar", 5.38, at(80.0, 0.0, 1.0e4, 0.0, 5.0, 60.0, sun_at(80.0, 0.0, -2.0, 180.0))),
        s("ground_sky_midlat", 1.59, at(45.0, 10.0, 2.0, 90.0, 20.0, 60.0, sun_at(45.0, 10.0, 25.0, 200.0))),
        s("ground_zenith_equator", 11.91, at(1.0, -60.0, 2.0, 0.0, 70.0, 50.0, sun_at(1.0, -60.0, 60.0, 90.0))),
        s("ground_polar", 9.98, at(85.0, 0.0, 2.0, 0.0, 15.0, 60.0, sun_at(85.0, 0.0, 15.0, 30.0))),
        s("ground_low_sun_midlat", 6.07, at(50.0, 10.0, 2.0, 300.0, 5.0, 50.0, sun_at(50.0, 10.0, 4.0, 315.0))),
        s("ground_sunset_equator", 2.72, at(-3.0, 100.0, 2.0, 270.0, 10.0, 60.0, sun_at(-3.0, 100.0, 1.0, 260.0))),
        s("ground_twilight_midlat", 2.77, at(48.0, 0.0, 2.0, 135.0, 8.0, 60.0, sun_at(48.0, 0.0, -2.0, 315.0))),
        s("ground_dusk_midlat", 0.98, at(-40.0, 150.0, 2.0, 250.0, 15.0, 60.0, sun_at(-40.0, 150.0, -6.0, 240.0))),
    ]
}

/// The limb (19.8° below the horizontal) from a 400 km orbit above 45°N,
/// looking east with the sun ahead, `depression` degrees below the horizontal.
fn limb_and_sun(depression: f64) -> View {
    at(45.0, 0.0, 4.0e5, 90.0, -19.0, 12.0, sun_at(45.0, 0.0, -depression, 90.0))
}

// --------------------------------------------------------------- samples

struct Sample {
    x: u32,
    y: u32,
    truth: Ray,
    regime: Regime,
}

/// Where a tier's few steps matter differently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Regime {
    /// From space, sun at least 10° up where the ray is lowest.
    SpaceDay,
    /// From space, sun lower than that: terminator, twilight, night.
    SpaceLowSun,
    /// From 10 km by day.
    Aircraft,
    /// From 10 km, sun below what is level there.
    AircraftTwilight,
    /// From 2 m, sun up, more than 30° away from the ray.
    GroundAwayFromSun,
    /// From 2 m, sun up, within 30° of the ray.
    GroundTowardSun,
    /// From 2 m, sun below the horizon.
    GroundTwilight,
}

const REGIMES: [Regime; 7] = [
    Regime::SpaceDay,
    Regime::SpaceLowSun,
    Regime::Aircraft,
    Regime::AircraftTwilight,
    Regime::GroundAwayFromSun,
    Regime::GroundTowardSun,
    Regime::GroundTwilight,
];

fn regime(v: &View, x: u32, y: u32, r: &Ray) -> Regime {
    let cam = ecef_to_geodetic(v.camera.pos);
    if cam.height > EARTH.top {
        return if r.lowest_sun_elevation >= 10.0 { Regime::SpaceDay } else { Regime::SpaceLowSun };
    }
    let sun_is_up = enu_basis(cam.lat, cam.lon).2.dot(v.sun_dir) > 0.0;
    if cam.height > 5_000.0 {
        return if sun_is_up { Regime::Aircraft } else { Regime::AircraftTwilight };
    }
    match (sun_is_up, sun_angle(v, x, y) < 30.0) {
        (false, _) => Regime::GroundTwilight,
        (true, true) => Regime::GroundTowardSun,
        (true, false) => Regime::GroundAwayFromSun,
    }
}

/// Angle between the ray through a pixel and the sun, degrees.
fn sun_angle(v: &View, x: u32, y: u32) -> f64 {
    truth::pixel_dir(v, x as f64 + 0.5, y as f64 + 0.5).dot(v.sun_dir).clamp(-1.0, 1.0).acos().to_degrees()
}

/// Pixels of a 3-pixel grid, without those next to the silhouette of the
/// ground: there a sub-pixel shift decides between ground and sky, which
/// `globe_geometry.rs` judges.
fn judged_pixels(v: &View) -> Vec<(u32, u32)> {
    let hits = |x: i64, y: i64| {
        let d = truth::pixel_dir(v, x as f64 + 0.5, y as f64 + 0.5);
        matches!(ray_ellipsoid(v.camera.pos, d), Some((t, _)) if t > 0.0)
    };
    let mut out = Vec::new();
    for y in (1..H).step_by(3) {
        for x in (1..W).step_by(3) {
            let (i, j) = (x as i64, y as i64);
            let h = hits(i, j);
            if [(i - 1, j), (i + 1, j), (i, j - 1), (i, j + 1)].iter().all(|&(a, b)| hits(a, b) == h) {
                out.push((x, y));
            }
        }
    }
    out
}

/// Scenes with their reference values, computed once for all tests. Rays that
/// stay above `TOP_REGION` are left out; they have a test of their own.
fn samples() -> &'static [(Scene, Vec<Sample>)] {
    static ALL: OnceLock<Vec<(Scene, Vec<Sample>)>> = OnceLock::new();
    ALL.get_or_init(|| {
        let judged = |scene: Scene| {
            let at = judged_pixels(&scene.view);
            let rays = truth::pixels(&EARTH, &scene.view, &at, Quadrature::DEFAULT);
            let samples = at
                .iter()
                .zip(rays)
                .filter(|(_, r)| r.length > 0.0 && r.lowest_height <= TOP_REGION)
                .map(|(&(x, y), r)| Sample { x, y, truth: r, regime: regime(&scene.view, x, y, &r) })
                .collect();
            (scene, samples)
        };
        scenes().into_iter().map(judged).collect()
    })
}

/// March steps (view, sun) with which the shader's own quadrature error is
/// small: the largest error is 0.24% at 512 x 64, 0.14% here, 0.09% at
/// 2048 x 256. (Storing a half float alone costs up to 0.05%.)
const CONVERGED: (u32, u32) = (1024, 128);

/// Looking toward the sun along the limb, the edge of the planet's shadow
/// lies in the densest air of the ray, and a midpoint rule converges only
/// linearly across a jump: 0.67% at 1024 view steps, 0.33% at 2048, 0.20% at
/// 4096, 0.10% here, whatever the number of sun steps.
const CONVERGED_TOWARD_SUN: (u32, u32) = (8192, 128);

/// The shader with that many march steps: the frame an application gets,
/// plus its packet once more with other step constants, drawn over it.
fn shoot_converged(eng: &mut Engine, v: &View, steps: (u32, u32)) -> Vec<Rgba> {
    let mut frame = globe_frame(v, Features::ATMOSPHERE, atlas_globe::MAX_TIER, OutputMode::LinearHdr);
    let mut fine = frame.packets()[0];
    (fine.key.spec[2], fine.key.spec[3]) = steps;
    frame.push(fine).expect("room for a second packet");
    eng.render(&frame).expect("render");
    eng.pixels().chunks_exact(8).map(|p| [0, 2, 4, 6].map(|i| light_of([p[i], p[i + 1]]))).collect()
}

fn pixel(image: &[Rgba], x: u32, y: u32) -> Rgba {
    image[(y * W + x) as usize]
}

fn percent(v: f64) -> String {
    format!("{:.2}%", v * 100.0)
}

// ----------------------------------------------------------------- tests

/// The reference may only judge the shader if its own integrals are done.
#[test]
fn e2e_atmosphere_reference_is_converged() {
    let mut worst = (0.0f64, "", 0.0f64);
    let mut n = 0;
    for scene in scenes() {
        let at: Vec<(u32, u32)> = judged_pixels(&scene.view).into_iter().step_by(4).collect();
        let once = truth::pixels(&EARTH, &scene.view, &at, Quadrature::DEFAULT);
        let twice = truth::pixels(&EARTH, &scene.view, &at, Quadrature::DEFAULT.doubled());
        for (a, b) in once.iter().zip(&twice) {
            for c in 0..3 {
                // A floor 100 times lower than the tests' own.
                let d = (a.rgb[c] - b.rgb[c]).abs() / b.rgb[c].max(0.01 * FLOOR);
                if d > worst.0 {
                    worst = (d, scene.name, b.rgb[c]);
                }
            }
            n += 1;
        }
    }
    println!("reference: {n} rays, doubling every step count changes the radiance by at most {:.1e} ({})", worst.0, worst.1);
    assert!(n > 1_000, "only {n} rays");
    assert!(worst.0 < 1.0e-4, "the reference is not converged: {:.2e} in {} at radiance {:.2e}", worst.0, worst.1, worst.2);
}

/// With its quadrature error gone, the shader is the reference: geometry,
/// coefficients, phase functions, ground and shadow are all right.
#[test]
fn e2e_atmosphere_shader_converges_to_the_f64_reference() {
    const LIMIT: f64 = 0.0020;
    let _gpu = gpu_lock();
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    let mut failures = Vec::new();
    let (mut n, mut sum, mut max) = (0, 0.0, 0.0f64);
    for (scene, samples) in samples() {
        let steps = if scene.name == "limb_toward_sun_midlat" { CONVERGED_TOWARD_SUN } else { CONVERGED };
        let image = shoot_converged(&mut eng, &scene.view, steps);
        let worst = samples.iter().map(|s| (error(pixel(&image, s.x, s.y), &s.truth), s)).max_by(|a, b| a.0.total_cmp(&b.0));
        let (e, s) = worst.expect("scene without pixels");
        println!("converged shader  {:26} {:4} px  max {:.3}%", scene.name, samples.len(), e * 100.0);
        if e > LIMIT {
            let g = pixel(&image, s.x, s.y);
            failures.push(format!("{} ({}, {}): {} off, engine {:?}, truth {:?}", scene.name, s.x, s.y, percent(e), &g[..3], s.truth.rgb));
        }
        n += samples.len();
        sum += samples.iter().map(|s| error(pixel(&image, s.x, s.y), &s.truth)).sum::<f64>();
        max = max.max(e);
    }
    println!("converged shader  {n} px  max {:.3}%  mean {:.3}%", max * 100.0, sum / n as f64 * 100.0);
    assert!(n > 5_000, "only {n} pixels");
    assert!(failures.is_empty(), "the shader's model is not the documented one (limit {}):\n  {}", percent(LIMIT), failures.join("\n  "));
}

/// No tier goes to the sun in steps: a formula says how deep the air is on the whole way
/// (`depth_to_space` in shaders/globe.frag). Here it is held against 128 steps in its place. The
/// pictures are the same otherwise, so it cannot hide behind the few samples along the view ray.
#[test]
fn e2e_atmosphere_formula_to_the_sun_is_as_good_as_many_steps() {
    // Measured, percent.
    const LARGEST: f64 = 0.65;
    const MEAN: f64 = 0.10;
    let _gpu = gpu_lock();
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    let (mut max, mut sum, mut n) = ((0.0, ""), 0.0, 0);
    for (scene, samples) in samples() {
        let [formula, steps] = [1, 128].map(|sun_steps| shoot_converged(&mut eng, &scene.view, (64, sun_steps)));
        let errors = samples.iter().map(|s| {
            let (f, t) = (pixel(&formula, s.x, s.y), pixel(&steps, s.x, s.y));
            (0..3).map(|c| f64::from((f[c] - t[c]).abs()) / f64::from(t[c]).max(FLOOR)).fold(0.0, f64::max)
        });
        let errors: Vec<f64> = errors.collect();
        let (most, all) = (errors.iter().copied().fold(0.0, f64::max), errors.iter().sum::<f64>());
        println!("formula to the sun  {:26} max {:>6}  mean {:>6}", scene.name, percent(most), percent(all / errors.len() as f64));
        if most > max.0 {
            max = (most, scene.name);
        }
        (sum, n) = (sum + all, n + errors.len());
    }
    let mean = sum / f64::from(n as u32);
    println!("formula to the sun  {n} px  max {} ({})  mean {:.3}%", percent(max.0), max.1, mean * 100.0);
    assert!(n > 5_000, "only {n} pixels");
    assert!(
        max.0 * 100.0 < LARGEST * MARGIN && mean * 100.0 < MEAN * MARGIN,
        "up to {} off in {}, {} on average",
        percent(max.0),
        max.1,
        percent(mean)
    );
}

/// Where light comes in level the formula goes over from one side of a bell curve to both. All such places lie on
/// a plane through the Earth's centre, and who is on it sees it as a line that goes straight up, at a right angle
/// to the sun. There must be nothing to see. (A review found a step there, of 0.2% at the equator and of up
/// to 1.9% near a pole: the curve did not know how flat the Earth is, and one side of it was wider than the other.)
#[test]
fn e2e_atmosphere_has_no_edge_where_light_is_level() {
    // By how much more light changes across the line than beside it, percent. Measured: 0.055.
    const MOST: f64 = 0.1;
    let _gpu = gpu_lock();
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    let mut max = (0.0, String::new());
    for lat in [0.0, 45.0, 80.0] {
        // From the ground, from 10 km up and down, and from space.
        for (height, pitch) in [(2.0, 5.0), (1.0e4, 2.0), (1.0e4, -20.0), (4.0e5, -45.0)] {
            let eye = geodetic_to_ecef(Geodetic::from_degrees(lat, 20.0, height));
            let (east, north, up) = enu_basis(lat.to_radians(), 20f64.to_radians());
            let (sin, cos) = f64::to_radians(pitch).sin_cos();
            let ahead = (north * 0.8 + east * 0.6) * cos + up * sin;
            // The plane goes down the middle of the picture, between two columns. On the ellipsoid light is level
            // all over it if it comes from here.
            let camera = Camera::look_at(eye, eye + ahead * WGS84_A, eye, 1.5f64.to_radians());
            let aside = ahead.cross(eye).normalize();
            let sun = DVec3::new(aside.x, aside.y, aside.z * (1.0 - WGS84_E2)).normalize();
            // (The table is filled by the same formula, in every tier alike.)
            for (features, tier) in [(Features::ATMOSPHERE, 0), (Features::ATMOSPHERE, atlas_globe::MAX_TIER), (TABLE, 0)] {
                let shot = shoot(&mut eng, &view(camera, sun), features, tier);
                for (c, colour) in ["red", "green", "blue"].into_iter().enumerate() {
                    // From a column to the next, over all rows: that is finer than a half float.
                    let grows = |x: u32| {
                        let light = |x, y| f64::from(shot.at(x, y)[c]);
                        (0..H).map(|y| light(x + 1, y) / light(x, y) - 1.0).sum::<f64>() / f64::from(H)
                    };
                    let line = W / 2 - 1;
                    let beside = (1..=6).map(|n| grows(line - n) + grows(line + n)).sum::<f64>() / 12.0;
                    let edge = 100.0 * (grows(line) - beside);
                    let how = if features == TABLE { "table".to_string() } else { format!("tier {tier}") };
                    let place = format!("{lat} degrees north, {height} m, {pitch} degrees up, {how}, {colour}");
                    println!("level light  {place}: {edge:+.3}% across the line, {:+.3}% beside it", 100.0 * beside);
                    if edge.abs() > max.0 {
                        max = (edge.abs(), place);
                    }
                }
            }
        }
    }
    println!("level light  an edge of {:.3}% at most ({})", max.0, max.1);
    assert!(max.0 < MOST, "an edge of {:.3}% ({})", max.0, max.1);
}

/// The best tier, scene by scene.
#[test]
fn e2e_atmosphere_tier3_matches_the_f64_reference() {
    let _gpu = gpu_lock();
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    let mut failures = Vec::new();
    for (scene, samples) in samples() {
        let shot = shoot(&mut eng, &scene.view, Features::ATMOSPHERE, 3);
        let errors: Vec<f64> = samples.iter().map(|s| error(shot.at(s.x, s.y), &s.truth)).collect();
        let max = errors.iter().copied().fold(0.0, f64::max);
        let mean = errors.iter().sum::<f64>() / errors.len() as f64;
        println!("tier 3  {:26} {:4} px  max {:>7}  mean {:>7}", scene.name, errors.len(), percent(max), percent(mean));
        let limit = scene.tier3 / 100.0 * MARGIN;
        if max > limit {
            failures.push(format!("{}: {} off, limit {}", scene.name, percent(max), percent(limit)));
        }
    }
    assert!(failures.is_empty(), "tier 3 left the truth:\n  {}", failures.join("\n  "));
}

/// Every tier against the truth (not against the best tier, which would hide
/// an error they share): largest and mean error per regime.
#[test]
fn e2e_atmosphere_every_tier_is_measured_against_the_truth() {
    // Measured (largest, mean) error of tiers 0 to 3, percent. (Where an older one was a little smaller it stands: no
    // limit goes up. So 5.85 is written as 5.72 here.)
    let measured = |r: Regime| match r {
        Regime::SpaceDay => [(16.83, 9.61), (10.12, 4.48), (5.72, 2.13), (1.25, 0.42)],
        Regime::SpaceLowSun => [(47.22, 12.13), (29.45, 6.29), (13.97, 2.64), (2.45, 0.54)],
        Regime::Aircraft => [(28.83, 3.15), (10.66, 1.23), (4.17, 0.55), (0.65, 0.18)],
        Regime::AircraftTwilight => [(93.11, 10.75), (50.38, 4.95), (21.48, 2.01), (5.38, 0.52)],
        Regime::GroundAwayFromSun => [(58.68, 16.07), (20.05, 7.50), (12.32, 3.88), (2.99, 0.88)],
        Regime::GroundTowardSun => [(77.50, 31.92), (66.36, 22.15), (45.98, 13.68), (11.91, 3.18)],
        Regime::GroundTwilight => [(45.23, 21.65), (13.69, 7.54), (5.44, 3.28), (2.04, 0.77)],
    };
    let _gpu = gpu_lock();
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    // errors[regime][tier]
    let mut errors: Vec<[Vec<f64>; 4]> = REGIMES.iter().map(|_| Default::default()).collect();
    for (scene, samples) in samples() {
        for tier in 0..4u8 {
            let shot = shoot(&mut eng, &scene.view, Features::ATMOSPHERE, tier);
            // Rays that see no light are black in every tier; they would
            // only dilute the means.
            for s in samples.iter().filter(|s| s.truth.rgb.iter().any(|&c| c >= FLOOR)) {
                let r = REGIMES.iter().position(|&r| r == s.regime).unwrap();
                errors[r][tier as usize].push(error(shot.at(s.x, s.y), &s.truth));
            }
        }
    }
    let mut failures = Vec::new();
    for (regime, tiers) in REGIMES.iter().zip(&errors) {
        assert!(tiers[0].len() >= 100, "only {} pixels in {regime:?}", tiers[0].len());
        let stats = [0, 1, 2, 3].map(|t| {
            let e = &tiers[t];
            (e.iter().copied().fold(0.0, f64::max) * 100.0, e.iter().sum::<f64>() / e.len() as f64 * 100.0)
        });
        let row: Vec<String> = stats.iter().map(|(max, mean)| format!("{max:7.2} {mean:6.2}")).collect();
        println!("tiers 0-3, max and mean %  {:18} {:4} px  {}", format!("{regime:?}"), tiers[0].len(), row.join(" |"));
        for (t, ((max, mean), (max_then, mean_then))) in stats.iter().zip(measured(*regime)).enumerate() {
            let (max_limit, mean_limit) = (max_then * MARGIN, mean_then * MARGIN);
            if *max > max_limit || *mean > mean_limit {
                failures.push(format!("tier {t}, {regime:?}: max {max:.2}% mean {mean:.2}%, allowed {max_limit:.2}% and {mean_limit:.2}%"));
            }
        }
        for t in 1..4 {
            if stats[t].1 >= stats[t - 1].1 {
                failures.push(format!("{regime:?}: tier {t} is no closer to the truth than tier {}: {stats:?}", t - 1));
            }
        }
    }
    assert!(failures.is_empty(), "tiers against the truth:\n  {}", failures.join("\n  "));
}

/// The air out of a table (docs/parts/atmosphere.md, "The table"). No tier has a say in it. It takes the place of tier 0, which
/// phones begin with, and in every regime it is at least so many times as near to the truth as that, at its worst pixel and on
/// average. (That it would be nearer than tier 3 everywhere was a wish while it was built, and no promise. By day it is as near
/// or nearer, and from an aircraft at dusk. From space under a low sun, and from the ground in twilight, tier 3 is nearer, which
/// goes along every ray in 40 steps.)
#[test]
fn e2e_atmosphere_out_of_a_table_matches_the_f64_reference() {
    const NEARER: f64 = 8.0;
    // Measured (largest, mean) error, percent.
    let measured = |r: Regime| match r {
        Regime::SpaceDay => (1.18, 0.15),
        Regime::SpaceLowSun => (4.20, 0.66),
        Regime::Aircraft => (0.41, 0.19),
        Regime::AircraftTwilight => (4.77, 0.38),
        Regime::GroundAwayFromSun => (0.59, 0.13),
        Regime::GroundTowardSun => (0.63, 0.21),
        Regime::GroundTwilight => (3.29, 1.75),
    };
    let _gpu = gpu_lock();
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    // Of the table, of tier 0 and of tier 3.
    let mut errors: Vec<[Vec<f64>; 3]> = REGIMES.iter().map(|_| Default::default()).collect();
    // How many pixels there are with light in them. (The darkest of them are not judged: see `FLOOR`.)
    let mut lit = [0; REGIMES.len()];
    for (scene, samples) in samples() {
        let shots = [(TABLE, 0), (Features::ATMOSPHERE, 0), (Features::ATMOSPHERE, 3)]
            .map(|(features, tier)| shoot(&mut eng, &scene.view, features, tier));
        assert_eq!(shots.each_ref().map(|shot| shot.stats.passes), [2, 1, 1], "{}", scene.name);
        let mut of_scene = Vec::new();
        for s in samples.iter().filter(|s| s.truth.rgb.iter().any(|&c| c > 0.0)) {
            let regime = REGIMES.iter().position(|&r| r == s.regime).unwrap();
            lit[regime] += 1;
            if s.truth.rgb.iter().all(|&c| c < FLOOR) {
                continue;
            }
            for (errors, shot) in errors[regime].iter_mut().zip(&shots) {
                errors.push(error(shot.at(s.x, s.y), &s.truth));
            }
            of_scene.push(error(shots[0].at(s.x, s.y), &s.truth));
        }
        let (max, mean) = most_and_mean(&of_scene);
        println!("table  {:26} {:4} px  max {max:.2}%  mean {mean:.2}%", scene.name, of_scene.len());
    }
    let mut failures = Vec::new();
    for ((regime, errors), lit) in REGIMES.iter().zip(&errors).zip(lit) {
        let [table, tier0, tier3] = errors.each_ref().map(|errors| most_and_mean(errors));
        let numbers = [table, tier0, tier3].map(|(max, mean)| format!("{max:.2} {mean:.2}")).join(" | ");
        let judged = format!("{} of {lit}", errors[0].len());
        println!("table, tier 0, tier 3, max and mean %  {:18} {judged:12} px  {numbers}", format!("{regime:?}"));
        let (max_then, mean_then) = measured(*regime);
        if table.0 > max_then * MARGIN || table.1 > mean_then * MARGIN {
            failures.push(format!("{regime:?}: max {:.2}% mean {:.2}%, it was {max_then}% and {mean_then}%", table.0, table.1));
        }
        if NEARER * table.0 > tier0.0 || NEARER * table.1 > tier0.1 {
            failures.push(format!("{regime:?}: no more than {NEARER} times as near to the truth as tier 0: {numbers}"));
        }
    }
    assert!(failures.is_empty(), "the table left the truth:\n  {}", failures.join("\n  "));
}

/// The largest of these errors, and their mean, in percent.
fn most_and_mean(errors: &[f64]) -> (f64, f64) {
    let mean = errors.iter().sum::<f64>() / errors.len().max(1) as f64;
    (100.0 * errors.iter().copied().fold(0.0, f64::max), 100.0 * mean)
}

/// The same from every height and under every sun, to every side, through wide lenses and long ones. The table has the same rows and
/// columns for all of that, so there could be a place where they are too far apart. It is held against tiers 0 and 3 in the
/// same pictures.
///
/// Every view has the exposure of eyes that are used to it, so what is too dark to be judged (`FLOOR`) is too dark to be
/// seen. (With the exposure of a day in every view nothing of dusk is judged but its brightest parts. The table is 0.46% off on
/// average then and 11% at most, which is true of little else than day.)
///
/// So there are pixels here with next to no light, and what is far off as a part of that need not be seen. The farthest looks
/// through the air 35 km over a place where the sun is 17 degrees below the horizon. There the table has seven times the blue
/// that is right, and with that 0.4 of a step of a display. Hence the largest error is judged in such steps, and in percent the
/// mean, and what 99 of 100 pixels are within.
#[test]
fn e2e_atmosphere_out_of_a_table_holds_everywhere() {
    // Measured: percent, percent, and steps of a display.
    const MEAN: f64 = 0.96;
    const OF_99_IN_100: f64 = 4.29;
    const LARGEST: f64 = 2.08;
    // How many times as near to the truth as tier 0 it is at least, on average.
    const NEARER: f64 = 15.0;
    const HEIGHTS: [f64; 13] = [2.0, 300.0, 3.0e3, 1.0e4, 3.0e4, 9.9e4, 1.01e5, 4.0e5, 2.0e6, 6.4e6, 5.7e7, 3.8e8, 2.9e10];
    // How high the sun stands where the viewer is, in degrees: around the horizon near the ground, and anywhere from space.
    const NEAR: [f64; 10] = [85.0, 45.0, 20.0, 8.0, 3.0, 0.5, -1.0, -3.0, -6.0, -12.0];
    const FAR: [f64; 7] = [80.0, 45.0, 15.0, -10.0, -35.0, -60.0, -80.0];
    let _gpu = gpu_lock();
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    let mut rng = Rng(0x0074_6162_6c65);
    // As a part of the light, in steps, and where it is.
    type Off = (f64, f64, String);
    // Of the table, of tier 0 and of tier 3.
    let (mut errors, mut views): ([Vec<Off>; 3], _) = (Default::default(), 0);
    for height in HEIGHTS {
        for sun in if height < 5.0e6 { &NEAR[..] } else { &FAR } {
            let (lat, lon, azimuth) = (rng.range(-89.0, 89.0), rng.range(-180.0, 180.0), rng.range(0.0, 360.0));
            // How large the Earth looks from there: so far around straight down it reaches.
            let earth = (1.0 / (1.0 + height / WGS84_A)).asin().to_degrees();
            // Towards the sun, wide; away from it or to a side, through any lens. The horizon is in all of them. (A pixel is no
            // smaller than 3.3e-6 radians, as in the test below.)
            let lens = [1.0, 0.3, 0.03, 0.001][views / 2 % 4] * earth;
            for (heading, lens) in [(rng.range(-20.0, 20.0), 70.0f64.min(2.3 * earth)), (rng.range(60.0, 300.0), lens.max(0.0091))] {
                let pitch = earth - 90.0 + rng.range(-0.3, 0.3) * lens;
                let v = at(lat, lon, height, azimuth + heading, pitch, lens, sun_at(lat, lon, *sun, azimuth));
                let v = View { exposure: exposure_for(light_in_view(&v, Features::ATMOSPHERE)), ..v };
                let shots = [(TABLE, 0), (Features::ATMOSPHERE, 0), (Features::ATMOSPHERE, 3)]
                    .map(|(features, tier)| shoot(&mut eng, &v, features, tier));
                let at: Vec<(u32, u32)> = judged_pixels(&v).into_iter().skip(views % 16).step_by(16).collect();
                for (&(x, y), r) in at.iter().zip(truth::pixels(&EARTH, &v, &at, Quadrature::DEFAULT)) {
                    if r.length > 0.0 && r.lowest_height <= TOP_REGION && r.rgb.iter().any(|&c| c >= FLOOR) {
                        for (errors, shot) in errors.iter_mut().zip(&shots) {
                            let place = format!("({x}, {y}) from {height} m, sun {sun} degrees high, lens {lens:.2}, lat {lat:.1}");
                            errors.push((error(shot.at(x, y), &r), steps(shot.at(x, y), &r), place));
                        }
                    }
                }
                views += 1;
            }
        }
    }
    let n = errors[0].len();
    let [table, tier0, tier3] = errors.each_mut().map(|errors| {
        errors.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (max, mean) = most_and_mean(&errors.iter().map(|(error, ..)| *error).collect::<Vec<_>>());
        let most = 100.0 * errors[n / 100].0;
        println!("largest, in percent: {:.2?}", &errors[..3]);
        errors.sort_by(|a, b| b.1.total_cmp(&a.1));
        println!("largest, in steps of a display: {:.4?}", &errors[..3]);
        (max, mean, most, errors[0].1)
    });
    for (what, (max, mean, most, steps)) in [("table", table), ("tier 0", tier0), ("tier 3", tier3)] {
        println!(
            "{what:7} {n} px in {views} views from everywhere: mean {mean:.2}%, 99 of 100 within {most:.2}%, max {max:.2}%, {steps:.2} steps of a display"
        );
    }
    assert!(n > 2_500 && views == 2 * (9 * 10 + 4 * 7), "only {n} pixels in {views} views");
    assert!(
        table.1 < MEAN * MARGIN && table.2 < OF_99_IN_100 * MARGIN && table.3 < LARGEST * MARGIN,
        "off by {:.2}% on average, 99 of 100 within {:.2}%, and {:.2} steps of a display at {}",
        table.1,
        table.2,
        table.3,
        errors[0][0].2
    );
    assert!(NEARER * table.1 < tier0.1, "{:.2}% on average, and tier 0 {:.2}%", table.1, tier0.1);
}

/// The air at the globe's edge from farther and farther away, through longer and longer lenses.
/// In `f32` a place on the ray, counted from the viewer, is as coarse as the distance is large:
/// computed like that, pixels were off by up to 88% from 157 radii, and from 600 there was up to
/// 74 times the light. Counted from the ray's place nearest to the Earth's centre, they were
/// off by 1% from 157 radii, and by 4.6% from 600: what `f32` left out of a ray's direction moved it
/// by up to 500 m there, in which the air loses 6% of its density. Rays start out beside the Earth
/// now, and nothing grows with the distance any more. (Pixels are no smaller than 3.3e-6
/// radians here: from 600 radii one is 13 km high.)
#[test]
fn e2e_atmosphere_is_as_exact_from_far_away() {
    // Measured: the largest error of tier 3, and the largest and mean one with many steps, percent. (On
    // a driver that rounds light and on one that cuts it, whichever is more.)
    let measured = [(3.0, 0.71, 0.08, 0.030), (60.0, 0.70, 0.09, 0.031), (157.0, 0.70, 0.09, 0.031), (600.0, 0.29, 0.08, 0.027)];
    let _gpu = gpu_lock();
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    let mut failures = Vec::new();
    for (radii, tier3, converged, mean) in measured {
        let mut rng = Rng(0x7e1e);
        let (mut coarse, mut fine) = (Vec::new(), Vec::new());
        for _ in 0..6 {
            let up = rng.direction();
            let side = up.cross(rng.direction()).normalize();
            let (eye, limb) = (up * (radii * WGS84_A), up * (1.0 / radii) + side * (1.0 - 1.0 / (radii * radii)).sqrt());
            // 50 km above the ground there, in the middle of a picture that is 200 km high or more.
            let aim = geodetic_to_ecef(Geodetic { height: 50.0e3, ..ecef_to_geodetic(limb * WGS84_A) });
            let angle = (200.0e3 / f64::from(H) / (aim - eye).length()).max(3.3e-6);
            let camera = Camera::look_at(eye, aim, limb, 2.0 * (angle * 0.5 * f64::from(H)).atan());
            let v = view(camera, (up + side * rng.range(0.2, 1.0) + rng.direction() * 0.5).normalize());
            let at = judged_pixels(&v);
            let shot = shoot(&mut eng, &v, Features::ATMOSPHERE, 3);
            let many = shoot_converged(&mut eng, &v, CONVERGED);
            for (&(x, y), r) in at.iter().zip(truth::pixels(&EARTH, &v, &at, Quadrature::DEFAULT)) {
                if r.length > 0.0 && r.lowest_height <= TOP_REGION && r.rgb.iter().any(|&c| c >= 10.0 * FLOOR) {
                    coarse.push(error(shot.at(x, y), &r));
                    fine.push(error(pixel(&many, x, y), &r));
                }
            }
        }
        let most = |errors: &[f64]| errors.iter().copied().fold(0.0, f64::max) * 100.0;
        let of_all = fine.iter().sum::<f64>() / fine.len() as f64 * 100.0;
        println!(
            "from {radii} radii: {} px, tier 3 max {:.2}%, converged max {:.2}% mean {of_all:.3}%",
            fine.len(),
            most(&coarse),
            most(&fine)
        );
        assert!(fine.len() > 300, "only {} pixels from {radii} radii", fine.len());
        if most(&coarse) > tier3 * MARGIN || most(&fine) > converged * MARGIN || of_all > mean * MARGIN {
            failures.push(format!("from {radii} radii: tier 3 {:.2}%, converged {:.2}%, mean {of_all:.3}%", most(&coarse), most(&fine)));
        }
    }
    assert!(failures.is_empty(), "the air from far away:\n  {}", failures.join("\n  "));
}

/// The highest 20 km of the shell, where the shader's top is not the
/// documented one (see `TOP_REGION`): judged absolutely.
#[test]
fn e2e_atmosphere_top_of_the_shell_fades_out_in_the_right_place() {
    const MEASURED: f64 = 4.9e-6;
    let _gpu = gpu_lock();
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    let mut worst = (0.0f64, "", 0.0);
    let (mut n, mut above, mut brightest) = (0, 0, 0.0f64);
    for scene in scenes().into_iter().filter(|s| s.name.starts_with("limb_day")) {
        let shot = shoot(&mut eng, &scene.view, Features::ATMOSPHERE, 3);
        let at: Vec<(u32, u32)> = (0..H).flat_map(|y| (0..W).step_by(2).map(move |x| (x, y))).collect();
        for (&(x, y), r) in at.iter().zip(truth::pixels(&EARTH, &scene.view, &at, Quadrature::DEFAULT)) {
            let g = shot.at(x, y);
            if r.length == 0.0 {
                assert_eq!(g[..3], [0.0; 3], "{}: light above the atmosphere at ({x}, {y})", scene.name);
                above += 1;
            } else if r.lowest_height > TOP_REGION {
                n += 1;
                for c in 0..3 {
                    brightest = brightest.max(r.rgb[c]);
                    let d = (g[c] as f64 - r.rgb[c]).abs();
                    if d > worst.0 {
                        worst = (d, scene.name, r.lowest_height);
                    }
                }
            }
        }
    }
    println!(
        "top of the shell: {n} px, radiance up to {brightest:.1e}, off by at most {:.1e} ({} at {:.0} m); {above} px above it",
        worst.0, worst.1, worst.2
    );
    assert!(n > 100 && above > 100, "{n} pixels at the top, {above} above it");
    assert!(worst.0 < MEASURED * MARGIN, "off by {:.2e} in {} at {:.0} m", worst.0, worst.1, worst.2);
}

/// Haze scatters forward: the limb around the sun glares, and tier 3 gets
/// the shape of the peak right.
#[test]
fn e2e_atmosphere_forward_scattering_peak_toward_the_sun() {
    let _gpu = gpu_lock();
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    let grid: Vec<(u32, u32)> = (0..H).flat_map(|y| (1..W).step_by(3).map(move |x| (x, y))).collect();
    let mut failures = Vec::new();
    // The sun this far below the camera's horizontal, ahead of it; measured
    // largest error, percent.
    for (depression, measured) in [(13.0, 0.92), (15.0, 0.80), (17.0, 0.68)] {
        let limit = measured / 100.0 * MARGIN;
        let toward = limb_and_sun(depression);
        // The sun mirrored about the vertical where the view axis grazes the
        // Earth: as high there, but behind. The light crosses the same air;
        // only the scattering angle turns around.
        let (eye, axis) = (toward.camera.pos, toward.camera.forward());
        let up = (eye - axis * eye.dot(axis)).normalize();
        let away = View { sun_dir: up * (2.0 * toward.sun_dir.dot(up)) - toward.sun_dir, ..toward };
        let glare = shoot(&mut eng, &toward, Features::ATMOSPHERE, 3);
        let dull = shoot(&mut eng, &away, Features::ATMOSPHERE, 3);
        let mut worst = (0.0f64, String::new());
        let (mut n, mut hazy, mut nearest, mut factor) = (0, 0, f64::INFINITY, f32::INFINITY);
        for (&(x, y), r) in grid.iter().zip(truth::pixels(&EARTH, &toward, &grid, Quadrature::DEFAULT)) {
            if r.ground || r.length == 0.0 || r.lowest_height > TOP_REGION {
                continue;
            }
            n += 1;
            let (g, angle) = (glare.at(x, y), sun_angle(&toward, x, y));
            nearest = nearest.min(angle);
            let e = error(g, &r);
            if e > worst.0 {
                let low = r.lowest_height / 1000.0;
                worst =
                    (e, format!("({x}, {y}), {angle:.1}° from the sun, lowest at {low:.1} km: engine {:?}, truth {:?}", &g[..3], r.rgb));
            }
            // Low rays cross the haze (scale height 1.2 km). The grazing air
            // is deep even in red, so the glare is only 1.3 to 1.4 times the
            // mirrored view; backward scattering would put it below 1.
            if r.lowest_height < 5_000.0 {
                factor = factor.min(g[0] / dull.at(x, y)[0]);
                hazy += 1;
            }
        }
        println!(
            "sun {depression}° down: {n} px from {nearest:.1}° off the sun, max error {}; haze ({hazy} px) at least {factor:.1} x as bright in red as with the sun behind",
            percent(worst.0)
        );
        assert!(n > 100 && hazy >= 5, "only {n} pixels, {hazy} in the haze");
        if worst.0 > limit {
            failures.push(format!("sun {depression}° down: {} off (limit {}) at {}", percent(worst.0), percent(limit), worst.1));
        }
        if factor < 1.2 {
            failures.push(format!("sun {depression}° down: no glare, only {factor:.1} x the limb with the sun behind"));
        }
    }
    assert!(failures.is_empty(), "looking toward the sun:\n  {}", failures.join("\n  "));
}

/// Beer-Lambert on the sun's way down: straight above the ground, what is
/// seen is albedo x sin(sun elevation) x exp(-optical depth x air mass).
#[test]
fn e2e_atmosphere_ground_radiance_follows_beer_lambert() {
    let _gpu = gpu_lock();
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    let vertical = EARTH.vertical_column();
    let mut failures = Vec::new();
    // Sun elevation; measured largest error to the closed form and to the
    // reference, percent. The closed form itself is good to 0.03% down to 20°
    // and to 0.3% at 10°; below that only the reference can judge.
    for (elevation, to_closed_form, to_reference) in [
        (90.0, Some(0.14), 0.13),
        (60.0, Some(0.16), 0.15),
        (45.0, Some(0.23), 0.22),
        (30.0, Some(0.29), 0.28),
        (20.0, Some(0.37), 0.37),
        (10.0, Some(0.40), 0.66),
        (5.0, None, 1.12),
        (2.0, None, 0.63),
    ] {
        let closed_limit = to_closed_form.map_or(f64::INFINITY, |e: f64| e / 100.0 * MARGIN);
        let limit = to_reference / 100.0 * MARGIN;
        let (mut e_closed, mut e_truth, mut truth_closed) = (0.0f64, 0.0f64, 0.0f64);
        for (lat, azimuth) in [(0.0, 90.0), (45.0, 180.0), (-45.0, 30.0), (80.0, 0.0)] {
            // From 2 m, looking straight down: no air to speak of in between.
            let v = at(lat, 15.0, 2.0, 0.0, -90.0, 10.0, sun_at(lat, 15.0, elevation, azimuth));
            let g = shoot(&mut eng, &v, Features::ATMOSPHERE, 3).at(W / 2, H / 2);
            let r = truth::pixel(&EARTH, &v, W / 2, H / 2, Quadrature::DEFAULT);
            // Air mass of a thin spherical shell at the mean height of each
            // profile (its scale height; the ozone's peak).
            let (sin_e, cos_e) = f64::to_radians(elevation).sin_cos();
            let air_mass = |h: f64| 1.0 / (1.0 - (cos_e / (1.0 + h / 6_371_000.0)).powi(2)).sqrt();
            let heights = [EARTH.rayleigh_scale_height, EARTH.mie_scale_height, EARTH.ozone_peak];
            let column = [0, 1, 2].map(|k| vertical[k] * air_mass(heights[k]));
            let t = EARTH.transmittance(column);
            for c in 0..3 {
                let closed = EARTH.ground_albedo[c] * sin_e * t[c];
                e_closed = e_closed.max((g[c] as f64 / closed - 1.0).abs());
                truth_closed = truth_closed.max((r.rgb[c] / closed - 1.0).abs());
            }
            e_truth = e_truth.max(error(g, &r));
        }
        println!(
            "sun {elevation:2}° up: ground off by {} from Beer-Lambert, {} from the reference (closed form and reference differ by {})",
            percent(e_closed),
            percent(e_truth),
            percent(truth_closed)
        );
        assert!(elevation < 10.0 || truth_closed < 0.003, "the reference breaks Beer-Lambert by {}", percent(truth_closed));
        if e_closed > closed_limit || e_truth > limit {
            failures.push(format!(
                "sun {elevation}° up: {} from Beer-Lambert (limit {}), {} from the reference (limit {})",
                percent(e_closed),
                percent(closed_limit),
                percent(e_truth),
                percent(limit)
            ));
        }
    }
    assert!(failures.is_empty(), "sunlight on the ground:\n  {}", failures.join("\n  "));
}

/// After sunset the planet's shadow climbs the sky opposite the sun. A ray
/// that stays below its edge meets no sunlight at all: exactly black.
///
/// These pictures have to show the edge, or black would say nothing: there is light above it. That is
/// counted in red. It was counted in blue at first, more than 300 pixels in the four tiers together,
/// and no picture can hold any there. All the sunlight that comes here has crossed the air close to
/// the ground, and the brightest blue of all 756 pixels above the edge is 2.0e-8, a third of the
/// smallest number that a half float has. With 1024 x 128 samples the shader shows blue in none of them
/// either. The 504 that were counted were false light of tiers 0 and 1, whose steps are too long to
/// meet the densest air on the way to the sun. Red there is, in 693 of the 756.
#[test]
fn e2e_atmosphere_sky_in_the_planets_shadow_is_black() {
    let _gpu = gpu_lock();
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    let (mut dark, mut lit) = (0, 0);
    for (lat, sun_azimuth) in [(0.0, 270.0), (45.0, 315.0), (-60.0, 200.0)] {
        for depression in [0.5, 1.0, 2.0, 4.0] {
            // Away from the sun, the lowest `depression` degrees of the sky.
            let away = sun_azimuth - 180.0;
            let v = at(lat, 15.0, 2.0, away, 0.5 * depression, 2.0 * depression, sun_at(lat, 15.0, -depression, sun_azimuth));
            let grid: Vec<(u32, u32)> = (1..H).step_by(3).flat_map(|y| (1..W).step_by(3).map(move |x| (x, y))).collect();
            let rays = truth::pixels(&EARTH, &v, &grid, Quadrature::DEFAULT);
            for tier in 0..4 {
                let shot = shoot(&mut eng, &v, Features::ATMOSPHERE, tier);
                for (&(x, y), r) in grid.iter().zip(&rays) {
                    let g = shot.at(x, y);
                    if r.length > 0.0 && r.shadowed_length == r.length && !r.ground {
                        assert_eq!(r.rgb, [0.0; 3], "the reference shines in the shadow");
                        assert_eq!(g[..3], [0.0; 3], "tier {tier}: light in the shadow at ({x}, {y}), sun {depression}° down at {lat}°N");
                        dark += 1;
                    } else if !r.ground {
                        lit += (g[0] > 0.0) as u32;
                    }
                }
            }
        }
    }
    println!("shadow: {dark} sky pixels exactly black, {lit} lit ones above its edge");
    // Measured: 2782, and 2835 as long as the tiers went to the sun in steps.
    assert!(dark > 5_000 && lit > 2_500, "{dark} pixels in the shadow, {lit} lit ones above it");
}
