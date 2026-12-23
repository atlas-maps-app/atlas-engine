//! The globe on the GPU must be the WGS84 ellipsoid, pixel for pixel, from
//! every position and attitude.
#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_frame::{Features, Frame, FrameTarget, OutputMode, Sky, View};
use atlas_geo::{Geodetic, geodetic_to_ecef};
use atlas_math::{DQuat, DVec3};
use e2e::reference::{self, Reference};
use e2e::{Rng, SUN, Shot, engine, gpu_lock, orbit_view, shoot};

struct Comparison {
    compared: usize,
    mask_mismatches: usize,
    worst_color_error: f64,
    silhouette_pixels: usize,
}

/// Compares a GPU shot with the reference. Pixels on the silhouette (within
/// `edge` pixels of a hit/miss transition) are counted but not judged.
fn compare(shot: &Shot, reference: &Reference, edge: i32) -> Comparison {
    let mut c = Comparison { compared: 0, mask_mismatches: 0, worst_color_error: 0.0, silhouette_pixels: 0 };
    for y in 0..shot.height {
        for x in 0..shot.width {
            if reference.on_silhouette(x, y, edge) {
                c.silhouette_pixels += 1;
                continue;
            }
            let r = reference.at(x, y);
            let g = shot.at(x, y);
            c.compared += 1;
            // Without atmosphere a miss is exactly black and lit ground is not;
            // alpha is always 1. (Ground too dark for the float format to
            // resolve - the night side - cannot be told from space here.)
            let expect_visible = r.hit && r.rgb.iter().any(|&v| v > 1.0e-4);
            let gpu_visible = g[0] > 0.0 || g[1] > 0.0 || g[2] > 0.0;
            if (!r.hit && gpu_visible) || (expect_visible && !gpu_visible) || g[3] != 1.0 {
                c.mask_mismatches += 1;
                continue;
            }
            for ch in 0..3 {
                // Half-float storage resolves 2^-11 relative; allow 2x that
                // plus a small absolute floor.
                let err = (g[ch] as f64 - r.rgb[ch]).abs() - r.rgb[ch] * 1.0e-3;
                c.worst_color_error = c.worst_color_error.max(err);
            }
        }
    }
    c
}

#[test]
fn e2e_globe_matches_f64_reference_from_orbit() {
    let _gpu = gpu_lock();
    let (w, h) = (320, 240);
    // Sun ~76° off the view axis: the terminator crosses the visible disc.
    let view = orbit_view(25.0, -40.0, 3.0, 50.0, w, h, DVec3::new(-0.5, -0.8, 0.3));
    let mut eng = engine(w, h, OutputMode::LinearHdr);
    let shot = shoot(&mut eng, &view, Features::NONE, 0);
    let reference = reference::render(&view, false);
    let c = compare(&shot, &reference, 1);
    shot.save("globe_orbit");

    assert!(reference.hit_count() > 9_000, "the globe should cover a good part of the frame");
    assert!(c.compared > 70_000);
    assert_eq!(c.mask_mismatches, 0, "silhouette differs from the WGS84 reference beyond 1 px");
    assert!(c.worst_color_error < 2.0e-5, "shading differs from reference by {}", c.worst_color_error);
    // The frame really contains lit ground, night ground and space.
    let lit = reference.pixels.iter().filter(|p| p.hit && p.n_dot_l > 0.2).count();
    let night = reference.pixels.iter().filter(|p| p.hit && p.n_dot_l == 0.0).count();
    assert!(lit > 3_000 && night > 1_000, "lit {lit}, night {night}");
}

#[test]
fn e2e_ellipsoid_flattening_is_rendered_exactly() {
    let _gpu = gpu_lock();
    // From the equatorial plane the Earth is 0.335% wider than tall. With the
    // disc ~996 px across that is 3.3 px: a sphere would fail this test.
    let n = 1024;
    let view = orbit_view(0.0, 0.0, 10.0, 11.8, n, n, DVec3::new(1.0, 0.0, 0.0));
    let mut eng = engine(n, n, OutputMode::LinearHdr);
    let shot = shoot(&mut eng, &view, Features::NONE, 0);
    let reference = reference::render(&view, false);

    let lit = |x: u32, y: u32| shot.luminance(x, y) > 0.0;
    let row = n / 2; // just below the centre line
    let width_gpu = (0..n).filter(|&x| lit(x, row)).count() as i32;
    let height_gpu = (0..n).filter(|&y| lit(row, y)).count() as i32;
    let width_ref = (0..n).filter(|&x| reference.at(x, row).hit).count() as i32;
    let height_ref = (0..n).filter(|&y| reference.at(row, y).hit).count() as i32;

    assert!((width_gpu - width_ref).abs() <= 1, "equatorial width {width_gpu} vs reference {width_ref}");
    assert!((height_gpu - height_ref).abs() <= 1, "polar height {height_gpu} vs reference {height_ref}");
    assert!((990..=1000).contains(&width_ref), "disc should be ~996 px wide, is {width_ref}");
    let flattening_px = width_gpu - height_gpu;
    assert!((2..=5).contains(&flattening_px), "equatorial bulge should be ~3.3 px, measured {flattening_px}");
}

#[test]
fn e2e_fly_every_angle_matches_reference() {
    let _gpu = gpu_lock();
    let (w, h) = (160, 120);
    let mut eng = engine(w, h, OutputMode::LinearHdr);
    let mut rng = Rng(0x00C0_FFEE_1234_5678);
    let mut total_hit = 0usize;
    let mut total_silhouette = 0usize;
    let mut poses_with_ground_and_sky = 0;
    for pose in 0..48 {
        // Altitude log-uniform from 30 m to 30 000 km; any position, any
        // attitude (uniform random rotation), any roll, 20°..120° FOV.
        let altitude = 30.0 * (1.0e6f64).powf(rng.unit());
        let dir = rng.direction();
        let g = Geodetic { lat: dir.z.asin(), lon: dir.y.atan2(dir.x), height: altitude };
        let axis = rng.direction();
        let orient = DQuat::from_axis_angle(axis, rng.range(0.0, core::f64::consts::TAU));
        let view = View {
            camera: Camera { pos: geodetic_to_ecef(g), orient, fov_y: rng.range(20.0, 120.0f64).to_radians() },
            width: w,
            height: h,
            density: 1.0,
            sun_dir: rng.direction(),
            sun_illuminance: SUN,
            exposure: 1.0,
        };
        let shot = shoot(&mut eng, &view, Features::NONE, 0);
        let reference = reference::render(&view, false);
        // Near the ground the horizon is a grazing intersection: allow the
        // silhouette band to be 2 px there.
        let c = compare(&shot, &reference, 2);
        assert_eq!(
            c.mask_mismatches,
            0,
            "pose {pose}: altitude {altitude:.1} m, fov {:.1}°: {} of {} pixels disagree with the reference",
            view.camera.fov_y.to_degrees(),
            c.mask_mismatches,
            c.compared
        );
        assert!(c.worst_color_error < 2.0e-5, "pose {pose}: colour error {}", c.worst_color_error);
        assert!(shot.rgba.iter().all(|p| p.iter().all(|v| v.is_finite() && *v >= 0.0)), "pose {pose}: non-finite or negative output");
        let hits = reference.hit_count();
        total_hit += hits;
        total_silhouette += c.silhouette_pixels;
        if hits > 500 && hits < (w * h) as usize - 500 {
            poses_with_ground_and_sky += 1;
        }
    }
    // The sweep must actually exercise the horizon, not just space or ground.
    assert!(total_hit > 150_000, "only {total_hit} ground pixels in the sweep");
    assert!(poses_with_ground_and_sky >= 12, "only {poses_with_ground_and_sky} poses show a horizon");
    assert!(total_silhouette > 5_000);
}

#[test]
fn e2e_horizon_is_exact_from_two_metres() {
    let _gpu = gpu_lock();
    // Standing on the ellipsoid (eye at 2 m) looking at the horizon: the dip
    // of the horizon is only 0.045°. The engine must put it within 1 px of the
    // f64 reference. What this proves: the horizon is where it belongs at an
    // ordinary scale. What it does not prove: that the f64 `c` term is needed.
    // At 2° over 256 px naive f32 maths is only 0.39 px off here, and at most
    // 0.75 px anywhere on the globe. The telephoto test in geometry_strict.rs
    // (`e2e_horizon_is_exact_under_a_telephoto_lens`) settles that.
    let (w, h) = (256, 256);
    let g = Geodetic::from_degrees(52.0, 4.0, 2.0);
    let view = View {
        camera: Camera::from_geodetic(g, 0.7, 0.0, 0.0, (2.0f64).to_radians()),
        width: w,
        height: h,
        density: 1.0,
        sun_dir: atlas_geo::surface_normal(g.lat, g.lon),
        sun_illuminance: SUN,
        exposure: 1.0,
    };
    let mut eng = engine(w, h, OutputMode::LinearHdr);
    let shot = shoot(&mut eng, &view, Features::NONE, 0);
    let reference = reference::render(&view, false);
    // 2° FOV over 256 px = 0.0078°/px, so the 0.045° dip is ~5.8 px below centre.
    let mut worst = 0i32;
    for x in 0..w {
        let first_ground = |f: &dyn Fn(u32) -> bool| (0..h).find(|&y| f(y)).expect("horizon in frame") as i32;
        let gpu = first_ground(&|y| shot.luminance(x, y) > 0.0);
        let cpu = first_ground(&|y| reference.at(x, y).hit);
        worst = worst.max((gpu - cpu).abs());
        assert!((131..=136).contains(&cpu), "reference horizon row {cpu} (expected ~128 + 5.8)");
    }
    assert!(worst <= 1, "horizon off by {worst} px at 2 m altitude");
}

/// Light, colours and lines from the Moon's distance and beyond, through a lens in which the
/// globe is 200 pixels wide. From 1000 radii a place on the ground is off by up to a thousandth
/// of a pixel in `f32`, and next to the globe's edge, where the ground falls away, by more.
#[test]
fn e2e_globe_from_far_away_matches_the_reference() {
    let _gpu = gpu_lock();
    let (w, h) = (280, 240);
    let mut eng = engine(w, h, OutputMode::LinearHdr);
    let mut rng = Rng(0x0060_0157);
    for (radii, allowed) in [(1.4, 2.0e-5), (1.45, 2.0e-5), (60.0, 2.0e-5), (157.0, 2.0e-5), (1000.0f64, 1.0e-4)] {
        let (under, sun) = (rng.direction(), rng.direction());
        let fov = 2.0 * ((1.0 / radii).asin().tan() * f64::from(h) / 200.0).atan();
        let view = orbit_view(under.z.asin().to_degrees(), under.y.atan2(under.x).to_degrees(), radii, fov.to_degrees(), w, h, sun + under);
        let plain = compare(&shoot(&mut eng, &view, Features::NONE, 0), &reference::render(&view, false), 1);
        assert_eq!(plain.mask_mismatches, 0, "from {radii} radii");
        assert!(plain.compared > 60_000 && plain.worst_color_error < allowed, "from {radii} radii: off by {}", plain.worst_color_error);
        // A line is two pixels wide: beside its place by a hundredth of one its edge is off by a
        // hundredth of the difference between line and ground.
        let reference = reference::render(&view, true);
        let lines = compare(&shoot(&mut eng, &view, Features::GRATICULE, 0), &reference, 1);
        let on_lines = reference.pixels.iter().filter(|p| p.line > 0.5).count();
        assert!(
            on_lines > 1500 && lines.worst_color_error < 0.01,
            "from {radii} radii: {on_lines} on lines, off by {}",
            lines.worst_color_error
        );
    }
}

/// The Earth exactly behind the viewer, whose rays all lead through it the other way: nothing
/// of it is in the picture, neither ground nor air nor aurora, from near by nor from far away.
#[test]
fn e2e_nothing_is_seen_of_what_is_behind_the_viewer() {
    let _gpu = gpu_lock();
    let (w, h) = (64, 48);
    let mut eng = engine(w, h, OutputMode::LinearHdr);
    let mut rng = Rng(0xbac2);
    for radii in [1.2, 1.4, 1.5, 3.0, 60.0, 1000.0f64] {
        let under = rng.direction();
        let fov = (3.0 * (1.0 / radii).asin()).min(1.5);
        let ahead = Camera::look_at(under * (radii * atlas_geo::WGS84_A), DVec3::ZERO, DVec3::Z, fov);
        let behind = Camera::look_at(ahead.pos, ahead.pos * 2.0, DVec3::Z, fov);
        let mut lit = |camera, features| {
            let view = View { camera, width: w, height: h, density: 1.0, sun_dir: under, sun_illuminance: SUN, exposure: 1.0 };
            // (The frame builder would leave an aurora out that nobody sees.)
            let mut frame = Frame::new();
            frame.target = FrameTarget { width: w, height: h, output: OutputMode::LinearHdr };
            atlas_globe::emit_under(&mut frame, &view, &Sky { kp: 9.0, seconds: 1.0 }, features, 3, OutputMode::LinearHdr).unwrap();
            eng.render(&frame).expect("render");
            eng.pixels().chunks_exact(8).filter(|p| p[..6].iter().any(|byte| *byte != 0)).count()
        };
        for part in [Features::NONE, Features::GRATICULE, Features::ATMOSPHERE, Features::AURORA] {
            assert!(lit(ahead, part) > 400, "{part:?} from {radii} radii");
            assert_eq!(lit(behind, part), 0, "{part:?} behind the viewer, {radii} radii away");
        }
    }
}

#[test]
fn e2e_graticule_follows_geodetic_coordinates() {
    let _gpu = gpu_lock();
    // 1000 km above 40°N 10°E, looking straight down: one parallel and one
    // meridian cross the frame. At ~1.8 km per pixel, drawing the parallel at
    // *geocentric* latitude would shift it by ~11 px and fail.
    let (w, h) = (512, 512);
    let g = Geodetic::from_degrees(40.0, 10.0, 1.0e6);
    let view = View {
        camera: Camera::from_geodetic(g, 0.0, -core::f64::consts::FRAC_PI_2, 0.0, (50.0f64).to_radians()),
        width: w,
        height: h,
        density: 1.0,
        sun_dir: atlas_geo::surface_normal(g.lat, g.lon),
        sun_illuminance: SUN,
        exposure: 1.0,
    };
    let mut eng = engine(w, h, OutputMode::LinearHdr);
    let shot = shoot(&mut eng, &view, Features::GRATICULE, 0);
    let reference = reference::render(&view, true);
    shot.save("graticule_40n_10e");

    let (mut on_line, mut off_line, mut worst_on, mut worst_off) = (0, 0, 0.0f64, 0.0f64);
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let r = reference.at(x, y);
            if !r.hit {
                continue;
            }
            // Judge pixels that are fully on a line, and pixels whose whole
            // 3x3 neighbourhood is fully off; antialiased edges in between
            // are not judged.
            let mut all_off = true;
            for dy in 0..3 {
                for dx in 0..3 {
                    all_off &= reference.at(x + dx - 1, y + dy - 1).line <= 0.0;
                }
            }
            let centre_on = r.line >= 1.0;
            if !(centre_on || all_off) {
                continue;
            }
            let gpu = shot.at(x, y);
            let err = (0..3).map(|c| ((gpu[c] as f64 - r.rgb[c]).abs() - r.rgb[c] * 2.0e-3).max(0.0)).fold(0.0, f64::max);
            if centre_on {
                // Fully covered in the reference: the GPU pixel may be up to
                // one antialiasing step short, never far off.
                on_line += 1;
                worst_on = worst_on.max(err);
            } else {
                off_line += 1;
                worst_off = worst_off.max(err);
            }
        }
    }
    assert!(on_line > 800, "only {on_line} line pixels: is the graticule drawn?");
    assert!(off_line > 200_000);
    assert!(worst_off < 2.0e-5, "ground between lines differs from the reference by {worst_off}");
    // Line centres: allow a quarter of the line's contrast for sub-pixel
    // differences between the f32 shader and the f64 reference.
    let contrast = (atlas_globe::GRATICULE_COLOR[1] - atlas_globe::ALBEDO[1]) * atlas_globe::GRATICULE_OPACITY;
    assert!(worst_on < 0.25 * contrast, "line pixels differ from the reference by {worst_on} (contrast {contrast})");

    // The frame centre is the crossing of 40°N and 10°E: it must be on a line.
    let centre = shot.at(w / 2, h / 2);
    let line_green = atlas_globe::ALBEDO[1] + contrast;
    assert!((centre[1] as f64 - line_green).abs() < 0.02 * line_green, "centre pixel {centre:?} is not on the 40°N/10°E crossing");

    // And with the part off, the same view shows no lines at all.
    let plain = shoot(&mut eng, &view, Features::NONE, 0);
    let plain_ref = reference::render(&view, false);
    let c = compare(&plain, &plain_ref, 1);
    assert_eq!(c.mask_mismatches, 0);
    assert!(c.worst_color_error < 2.0e-5);
}
