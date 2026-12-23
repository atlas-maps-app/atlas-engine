//! The graticule where `geometry_strict.rs` does not look: at the ends of the
//! meridians, close to the horizon, far from the middle of a wide picture, and
//! in all three colours.
//!
//! What is expected comes from `docs/parts/globe.md` (lines of 2 px, meridians
//! that stop at 85°, a footprint capped at 20 times, a grey of 0.9 at 60 %)
//! and from where geodetic positions project to. The shader's antialiasing
//! formula is not used.
#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_engine::Engine;
use atlas_frame::{Features, OutputMode, View};
use atlas_geo::{Geodetic, enu_basis, geodetic_to_ecef};
use atlas_math::{DQuat, DVec3};
use core::ops::Range;
use e2e::reference::project;
use e2e::{SUN, Shot, engine, gpu_lock, shoot};

const N: u32 = 256;

/// Reflectance of the ground (docs/parts/atmosphere.md) and of a line at its
/// full strength: 60 % of a neutral 0.9 over the ground.
const GROUND: [f64; 3] = [0.020, 0.060, 0.140];
const LINE: [f64; 3] = [0.548, 0.564, 0.596];

/// Looking at `target` with the sun at its zenith, `roll` radians of bank.
fn looking_at(target: Geodetic, from: DVec3, up: DVec3, roll: f64, fov_deg: f64) -> View {
    let mut camera = Camera::look_at(from, geodetic_to_ecef(target), up, fov_deg.to_radians());
    camera.orient = camera.orient.mul(DQuat::from_axis_angle(DVec3::Z, -roll)).normalize();
    let sun_dir = enu_basis(target.lat, target.lon).2;
    View { camera, width: N, height: N, density: 1.0, sun_dir, sun_illuminance: SUN, exposure: 1.0 }
}

/// The same view with and without the lines.
struct Pair {
    view: View,
    lines: Shot,
    plain: Shot,
}

impl Pair {
    fn shoot(eng: &mut Engine, view: View) -> Self {
        let lines = shoot(eng, &view, Features::GRATICULE, 0);
        let plain = shoot(eng, &view, Features::NONE, 0);
        Self { view, lines, plain }
    }

    /// How much of a line covers the pixel, 0 to 1, from the red channel,
    /// where the contrast is largest.
    fn coverage(&self, x: u32, y: u32) -> f64 {
        let ground = f64::from(self.plain.at(x, y)[0]);
        assert!(ground > 0.0, "no ground at ({x}, {y}): too close to the horizon to measure a line");
        let brighter = f64::from(self.lines.at(x, y)[0]) / ground;
        (brighter - 1.0) / (LINE[0] / GROUND[0] - 1.0)
    }

    /// Where a point on the ground appears, in pixels from the corner.
    fn place(&self, lat: f64, lon: f64) -> (f64, f64) {
        project(&self.view, geodetic_to_ecef(Geodetic::from_degrees(lat, lon, 0.0))).expect("in front of the camera")
    }

    /// Width in pixels, across the line, of the line that appears along
    /// `curve` (t in degrees, over `t`), at every pixel row (`by_rows`) or
    /// column in `cuts`: the coverage summed along the cut, times the cosine
    /// of the line's slant.
    fn widths(&self, by_rows: bool, cuts: Range<u32>, curve: &dyn Fn(f64) -> (f64, f64), t: Range<f64>) -> Vec<f64> {
        // (position along the cut, position of the cut)
        let place = |t: f64| {
            let (lat, lon) = curve(t);
            let (x, y) = self.place(lat, lon);
            if by_rows { (x, y) } else { (y, x) }
        };
        let rising = place(t.end).1 > place(t.start).1;
        let crossing = |cut: f64| {
            let (mut lo, mut hi) = (t.start, t.end);
            assert!((place(lo).1 < cut) == rising && (place(hi).1 > cut) == rising, "the line does not reach cut {cut}");
            for _ in 0..50 {
                let mid = 0.5 * (lo + hi);
                if (place(mid).1 < cut) == rising { lo = mid } else { hi = mid }
            }
            place(0.5 * (lo + hi)).0
        };
        let width = |i: u32| {
            let cut = f64::from(i) + 0.5;
            let slope = crossing(cut + 0.5) - crossing(cut - 0.5);
            let first = (crossing(cut) - 6.0).floor() as u32;
            let sum: f64 = (first..first + 13).map(|j| if by_rows { self.coverage(j, i) } else { self.coverage(i, j) }).sum();
            sum / (1.0 + slope * slope).sqrt()
        };
        cuts.map(width).collect()
    }
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

#[test]
fn e2e_meridians_end_at_85_degrees() {
    let _gpu = gpu_lock();
    let mut eng = engine(N, N, OutputMode::LinearHdr);
    for (lat, lon, roll) in [(85.0, 40.0, 0.0), (-85.0, -130.0, 0.15)] {
        // Straight down from 100 km at the end of a meridian: 0.35° of
        // latitude in the picture, 0.0012° (140 m) in a pixel.
        let end = Geodetic::from_degrees(lat, lon, 0.0);
        let (_, north, up) = enu_basis(end.lat, end.lon);
        let view = looking_at(end, geodetic_to_ecef(Geodetic { height: 1.0e5, ..end }), north, roll, 20.0);
        assert!(view.camera.forward().dot(up) < -0.999_999);
        let pair = Pair::shoot(&mut eng, view);
        // Rows of the picture that the meridian crosses on either side of the
        // end, from 2 px away from it to 100 px.
        let (_, row) = pair.place(lat, lon);
        let row = row.round() as u32;
        let (north_side, south_side) = (row - 100..row - 2, row + 2..row + 100);
        let (below, beyond) = if lat > 0.0 { (south_side, north_side) } else { (north_side, south_side) };
        let curve = |t: f64| (t, lon);
        let (below, beyond) =
            (pair.widths(true, below, &curve, lat - 0.2..lat + 0.2), pair.widths(true, beyond, &curve, lat - 0.2..lat + 0.2));
        println!("meridian {lon}° at {lat}°: {:.3} px wide before its end, {:.3} px beyond", mean(&below), mean(&beyond));
        assert!(
            below.iter().all(|w| (w - 2.0).abs() < 0.5) && (mean(&below) - 2.0).abs() < 0.04,
            "the meridian {lon}° has ended before {lat}°: {:.3} px wide there, 2 expected",
            mean(&below)
        );
        assert!(
            beyond.iter().all(|w| *w == 0.0),
            "the meridian {lon}° goes on beyond {lat}°, {:.3} px wide: it has to stop there",
            mean(&beyond)
        );
    }
}

/// A picture of the parallel 40° from the south, 300 km away, under the
/// elevation angle `elevation` in degrees, and the width of the line in it.
fn parallel_at(eng: &mut Engine, elevation: f64) -> f64 {
    let target = Geodetic::from_degrees(40.0, 25.0, 0.0);
    let (_, north, up) = enu_basis(target.lat, target.lon);
    let (s, c) = elevation.to_radians().sin_cos();
    let from = geodetic_to_ecef(target) + (up * s - north * c) * 3.0e5;
    // A little roll, so that the line crosses the pixels at every phase.
    let pair = Pair::shoot(eng, looking_at(target, from, north * s + up * c, 0.1, 5.0));
    // Meridians cross the parallel at 20° and 30°, far outside the picture.
    let widths = pair.widths(false, N / 2 - 60..N / 2 + 60, &|t| (40.0, t), 24.7..25.3);
    mean(&widths)
}

#[test]
fn e2e_lines_across_the_view_keep_their_width_down_to_the_footprint_floor() {
    let _gpu = gpu_lock();
    let mut eng = engine(N, N, OutputMode::LinearHdr);
    let mut failures = Vec::new();
    // The pixel's footprint grows by 1 / sin(elevation), and the line with it,
    // so it stays 2 px wide in the picture. The factor stops at 20, which is
    // an elevation of 2.87°: below that the line gets thinner in proportion.
    for elevation in [30.0, 20.0, 10.0, 5.0, 3.5, 2.0, 1.5, 1.0] {
        let expected = 2.0 * (20.0 * f64::to_radians(elevation).sin()).min(1.0);
        let width = parallel_at(&mut eng, elevation);
        println!("parallel 40° seen at {elevation}°: {width:.3} px wide, expected {expected:.3}");
        if (width / expected - 1.0).abs() > 0.05 {
            failures.push(format!("at {elevation}° above the horizon the line is {width:.3} px wide, not {expected:.3}"));
        }
    }
    assert!(failures.is_empty(), "parallel 40° seen from the south:\n  {}", failures.join("\n  "));
}

#[test]
fn e2e_lines_keep_their_width_near_the_corner_of_a_wide_picture() {
    let _gpu = gpu_lock();
    let mut eng = engine(N, N, OutputMode::LinearHdr);
    // 90° field of view, 300 km above the meridian 10°. The camera is turned
    // up from the vertical along the meridian and banked, so that the point
    // straight below, which is seen without any slant, appears towards a
    // corner, and the meridian runs from there to the middle. The ray to it is
    // longer by 1 / cos(off axis) than the one in the middle, and the pixels
    // are that much finer across the line. (Not banked by 45°: every row would
    // then cut the line at the same phase of the pixel grid.)
    let under = Geodetic::from_degrees(44.0, 10.0, 0.0);
    let (_, north, up) = enu_basis(under.lat, under.lon);
    let from = geodetic_to_ecef(under) + up * 3.0e5;
    for (off_axis, bank) in [(0.0, 40.0), (35.0, 40.0), (48.0, 40.0), (48.0, -142.0)] {
        let (s, c) = f64::to_radians(off_axis).sin_cos();
        let forward = north * s - up * c;
        let mut view = looking_at(under, from, north, 0.0, 90.0);
        let level = Camera::look_at(from, from + forward, north, view.camera.fov_y);
        view.camera.orient = level.orient.mul(DQuat::from_axis_angle(DVec3::Z, f64::to_radians(-bank))).normalize();
        let pair = Pair::shoot(&mut eng, view);
        let (x, y) = pair.place(44.0, 10.0);
        // Where that is, by the pinhole model: tan(off axis) half pictures
        // from the middle, turned from straight down by the bank.
        let (sb, cb) = f64::to_radians(bank).sin_cos();
        let (px, py) = (128.0 * (1.0 + s / c * sb), 128.0 * (1.0 + s / c * cb));
        assert!((x - px).abs() < 1e-6 && (y - py).abs() < 1e-6, "({x}, {y}), expected ({px}, {py})");
        let row = y.round() as u32;
        let widths = pair.widths(true, row - 12..row + 12, &|t| (t, 10.0), 43.0..45.0);
        let width = mean(&widths);
        println!("meridian 10° at ({x:.0}, {y:.0}), {off_axis}° off the axis: {width:.3} px wide");
        assert!(
            (width - 2.0).abs() < 0.06,
            "{off_axis}° off the axis, at ({x:.0}, {y:.0}) of {N} x {N}, the line is {width:.3} px wide instead of 2 (rays there are {:.2} x as long)",
            1.0 / c
        );
    }
}

#[test]
fn e2e_lines_are_a_neutral_grey_over_the_ground() {
    let _gpu = gpu_lock();
    let mut eng = engine(N, N, OutputMode::LinearHdr);
    // The constants in atlas_globe that the shader's are kept in step with.
    let mixed = [0, 1, 2]
        .map(|c| atlas_globe::ALBEDO[c] + (atlas_globe::GRATICULE_COLOR[c] - atlas_globe::ALBEDO[c]) * atlas_globe::GRATICULE_OPACITY);
    assert!((0..3).all(|c| (mixed[c] - LINE[c]).abs() < 1e-12), "atlas_globe mixes {mixed:?}, documented {LINE:?}");

    // Straight down on the parallel 40° from 100 km with the sun behind the
    // camera: a surface of reflectance ρ has the radiance ρ.
    let at = Geodetic::from_degrees(40.0, 25.0, 0.0);
    let (_, north, _) = enu_basis(at.lat, at.lon);
    let pair = Pair::shoot(&mut eng, looking_at(at, geodetic_to_ecef(Geodetic { height: 1.0e5, ..at }), north, 0.1, 5.0));
    let (mut on, mut off) = (0, 0);
    for x in 0..N {
        // The line's centre in this column, by projection. (Over 0.05° of
        // longitude the parallel is straight to 1e-3 px.)
        let ((x0, y0), (x1, y1)) = (pair.place(40.0, 24.95), pair.place(40.0, 25.05));
        let line = y0 + (y1 - y0) * (f64::from(x) + 0.5 - x0) / (x1 - x0);
        for y in 0..N {
            let away = (f64::from(y) + 0.5 - line).abs();
            // The middle pixel of a line of 2 px is covered in full.
            let expected = match away {
                a if a < 0.4 => LINE,
                a if a > 2.5 => GROUND,
                _ => continue,
            };
            let counter = if away < 0.4 { &mut on } else { &mut off };
            *counter += 1;
            let found = pair.lines.at(x, y);
            for c in 0..3 {
                let color = ["red", "green", "blue"][c];
                assert!(
                    (f64::from(found[c]) / expected[c] - 1.0).abs() < 0.002,
                    "{color} {away:.2} px from the line's centre is {:.4}, not {:.4}: the pixel is {:?}, expected {expected:?}",
                    found[c],
                    expected[c],
                    &found[..3]
                );
            }
        }
    }
    println!("{on} pixels on the line, {off} beside it, all of the documented colour");
    assert!(on > 180 && off > 60_000, "{on} pixels on the line, {off} beside it");
}
