//! How bright the sun is: `View::sun_illuminance`. Everywhere else in the
//! suite it is π, the scene unit, and a shader that had π written into it
//! would look right. Here it is something else.
//!
//! On the ground and in the air there is no light but the sun's, so the picture
//! is proportional to it. An aurora glows by itself, but what it is measured in
//! is the sun's light as well: a white surface in full sun is 133 300 lx worth of
//! light, whatever number stands for it.
#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::{Engine, Settings, build_frame_under};
use atlas_frame::{Features, Frame, OutputMode, Sky, View};
use atlas_geo::{Geodetic, enu_basis, surface_normal};
use atlas_math::f16_to_f32;
use core::f64::consts::PI;
use e2e::atmosphere_reference::{self as truth, EARTH, Quadrature};
use e2e::{SUN, Shot, engine, gpu_lock, shoot};

const W: u32 = 64;
const H: u32 = 48;

/// Brighter and dimmer than the π of all other tests. The first is a factor of
/// two, which half floats hold exactly; the others also round.
const ILLUMINANCES: [f32; 3] = [2.0 * SUN, 10.0, 1.0];

/// Camera above 20° N 30° E with the sun at `elevation` in the south, degrees.
fn view(height: f64, pitch: f64, elevation: f64, sun_illuminance: f32) -> View {
    let g = Geodetic::from_degrees(20.0, 30.0, height);
    let (_, north, up) = enu_basis(g.lat, g.lon);
    let (s, c) = elevation.to_radians().sin_cos();
    View {
        camera: Camera::from_geodetic(g, 1.0, pitch.to_radians(), 0.0, 40f64.to_radians()),
        width: W,
        height: H,
        density: 1.0,
        sun_dir: up * s - north * c,
        sun_illuminance,
        exposure: 1.0,
    }
}

/// Every channel of every pixel of `shot` must be `factor` times that of
/// `unit`. Two half floats hold the ratio to 0.1 %.
fn assert_proportional(what: &str, unit: &Shot, shot: &Shot, factor: f64) {
    let mut worst = (0.0f64, 0.0);
    for (a, b) in unit.rgba.iter().zip(&shot.rgba) {
        for c in 0..3 {
            assert!(a[c] > 1.0e-3, "{what}: {a:?} is too dark to judge");
            let ratio = f64::from(b[c]) / f64::from(a[c]);
            if (ratio / factor - 1.0).abs() > worst.0 {
                worst = ((ratio / factor - 1.0).abs(), ratio);
            }
        }
    }
    println!("{what}: {factor:.4} x the light, brightness off by at most {:.3}%", worst.0 * 100.0);
    assert!(worst.0 < 0.002, "{what}: {factor:.4} times the light makes a pixel {:.4} times as bright", worst.1);
}

fn proportional_to_the_sun(what: &str, eng: &mut Engine, features: Features, scene: impl Fn(f32) -> View) {
    let unit = shoot(eng, &scene(SUN), features, 3);
    for e in ILLUMINANCES {
        let shot = shoot(eng, &scene(e), features, 3);
        assert_proportional(what, &unit, &shot, f64::from(e) / PI);
    }
}

#[test]
fn e2e_ground_is_as_bright_as_the_suns_illuminance_makes_it() {
    let _gpu = gpu_lock();
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    // Without air, straight down, the sun at the zenith: a Lambertian surface
    // of reflectance ρ under the illuminance E has the radiance ρ E / π. The
    // reflectances are those in docs/parts/atmosphere.md.
    for e in ILLUMINANCES {
        let v = view(1.0e5, -90.0, 90.0, e);
        assert!((v.sun_dir - surface_normal(20f64.to_radians(), 30f64.to_radians())).length() < 1e-12);
        let p = shoot(&mut eng, &v, Features::NONE, 0).at(W / 2, H / 2);
        for (c, reflectance) in [0.020, 0.060, 0.140].into_iter().enumerate() {
            let expected = reflectance * f64::from(e) / PI;
            let off = f64::from(p[c]) / expected - 1.0;
            assert!(
                off.abs() < 0.002,
                "sun of {e}: channel {c} of the ground has radiance {:.5}, a surface of reflectance {reflectance} has {expected:.5}",
                p[c]
            );
        }
    }
    // And everywhere in the picture, also at a slant and with a lower sun.
    proportional_to_the_sun("bare ground", &mut eng, Features::NONE, |e| view(1.0e5, -60.0, 35.0, e));
}

#[test]
fn e2e_sky_is_as_bright_as_the_suns_illuminance_makes_it() {
    let _gpu = gpu_lock();
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    // Nothing but sky: from 10 km, looking 30° up.
    let scene = |e: f32| view(1.0e4, 30.0, 50.0, e);
    proportional_to_the_sun("sky", &mut eng, Features::ATMOSPHERE, scene);

    // In absolute terms, against the independent f64 reference. Tier 3 is
    // within 1.4 % of it from 10 km by day (docs/parts/atmosphere.md).
    let grid: Vec<(u32, u32)> = (4..H).step_by(8).flat_map(|y| (4..W).step_by(8).map(move |x| (x, y))).collect();
    for e in ILLUMINANCES {
        let shot = shoot(&mut eng, &scene(e), Features::ATMOSPHERE, 3);
        for (&(x, y), r) in grid.iter().zip(truth::pixels(&EARTH, &scene(e), &grid, Quadrature::DEFAULT)) {
            assert!(!r.ground, "the scene shows ground at ({x}, {y})");
            for (c, expected) in r.rgb.into_iter().enumerate() {
                let got = f64::from(shot.at(x, y)[c]);
                assert!(
                    (got / expected - 1.0).abs() < 0.03,
                    "sun of {e}: channel {c} of the sky at ({x}, {y}) has radiance {got:.5}, the reference {expected:.5}"
                );
            }
        }
    }
}

#[test]
fn e2e_ground_seen_through_the_air_is_proportional_to_the_sun_too() {
    let _gpu = gpu_lock();
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    // Light from the ground and from the air in one pixel, lines included.
    proportional_to_the_sun("ground, lines and air", &mut eng, Features::ALL, |e| view(3.0e5, -70.0, 40.0, e));
}

/// Over northern Norway at midnight, looking up into a storm.
#[test]
fn e2e_an_aurora_is_proportional_to_the_sun_too() {
    let _gpu = gpu_lock();
    let mut eng = engine(W, H, OutputMode::LinearHdr);
    let place = Geodetic::from_degrees(69.6, 19.0, 400.0);
    let (_, _, up) = enu_basis(place.lat, place.lon);
    let mut green = |sun_illuminance: f32| -> Vec<f64> {
        let camera = Camera::from_geodetic(place, 0.0, 0.7, 0.0, 1.0);
        let v = View { camera, width: W, height: H, density: 1.0, sun_dir: -up, sun_illuminance, exposure: 1.0e6 };
        let mut frame = Frame::new();
        let settings = Settings { features: Features::AURORA, tier: 3, output: OutputMode::LinearHdr };
        build_frame_under(&mut frame, &v, &Sky { kp: 6.0, seconds: 100.0 }, &settings).expect("frame");
        eng.render(&frame).expect("render");
        eng.pixels().chunks_exact(8).map(|p| f64::from(f16_to_f32(u16::from_le_bytes([p[2], p[3]])))).collect()
    };
    let unit = green(SUN);
    let bright = unit.iter().filter(|g| **g > 0.05).count();
    assert!(bright > 500, "only {bright} pixels show an aurora");
    for e in ILLUMINANCES {
        let factor = f64::from(e) / PI;
        for (a, b) in unit.iter().zip(green(e)).filter(|(a, _)| **a > 0.05) {
            assert!((b / a / factor - 1.0).abs() < 0.002, "a sun of {e}: {a:.4} becomes {b:.4}, not {factor:.4} times as much");
        }
    }
}
