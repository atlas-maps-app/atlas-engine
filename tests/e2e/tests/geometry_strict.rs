//! Strict geometry: tests that close the holes the milestone-1 review found
//! in `globe_geometry.rs`.

use atlas_camera::Camera;
use atlas_frame::{Features, OutputMode, View};
use atlas_geo::{Geodetic, WGS84_A, WGS84_B, geodetic_to_ecef};
use atlas_math::{DQuat, DVec3};
use e2e::reference::{ray_dips_below_ellipsoid, screen_ray};
use e2e::{Rng, SUN, Shot, engine, gpu_lock, shoot};

/// ECEF to the shader's unit space (the ellipsoid becomes the unit sphere).
fn unit_space(p: DVec3) -> DVec3 {
    p.mul_elem(DVec3::new(1.0 / WGS84_A, 1.0 / WGS84_A, 1.0 / WGS84_B))
}

/// `|o|² − 1` as `pack_push` computes it: in `f64`.
fn c_term_f64(pos: DVec3) -> f64 {
    let o = unit_space(pos);
    o.dot(o) - 1.0
}

/// `|o|² − 1` evaluated in single precision from the narrowed position: the
/// defect this file must notice (mutant `geometry_naive_f32_c_term`).
fn c_term_f32(pos: DVec3) -> f64 {
    let o = unit_space(pos);
    let (x, y, z) = (o.x as f32, o.y as f32, o.z as f32);
    (x * x + y * y + z * z - 1.0) as f64
}

/// The shader's own hit test (unit-sphere quadratic) in `f64`, with a chosen
/// `c`. Used only to predict where a wrong `c` would put the horizon.
fn quadratic_hit(view: &View, sx: f64, sy: f64, c: f64) -> bool {
    let o = unit_space(view.camera.pos);
    let d = unit_space(screen_ray(view, sx, sy));
    let b = o.dot(d);
    b < 0.0 && b * b - d.dot(d) * c > 0.0
}

/// Continuous row coordinate where `hit` changes from sky (above) to ground
/// (below), by bisection over the whole image height.
fn boundary_row(height: u32, hit: impl Fn(f64) -> bool) -> f64 {
    let (mut lo, mut hi) = (0.0, height as f64);
    assert!(!hit(lo) && hit(hi), "the horizon must cross this column");
    for _ in 0..48 {
        let mid = 0.5 * (lo + hi);
        if hit(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    0.5 * (lo + hi)
}

/// First pixel row whose centre lies below the continuous boundary `y`.
fn first_row_below(y: f64) -> i64 {
    (y - 0.5).floor() as i64 + 1
}

fn is_lit(p: [f32; 4]) -> bool {
    p[0] > 0.0 || p[1] > 0.0 || p[2] > 0.0
}

#[test]
fn e2e_horizon_is_exact_under_a_telephoto_lens() {
    let _gpu = gpu_lock();
    // Eye 2 m above the ellipsoid, 0.25° field of view over 256 px: one pixel
    // is 1.7e-5 rad. The horizon dips 0.045° (~46 px below the centre).
    // Single-precision |o|² − 1 is wrong by up to a few 1e-7, against
    // c ≈ 6.3e-7: that moves the horizon by several pixels here, while at
    // the 2° of `e2e_horizon_is_exact_from_two_metres` it stays below 1 px.
    let n = 256;
    let fov = 0.25f64.to_radians();
    let height = 2.0;

    // Places: the reviewer's two, and the three worst of a seeded search for
    // where single-precision c is furthest off (the error depends only on
    // how the position rounds to f32; the shift scales with Δc / √c).
    let mut sites: Vec<(f64, f64, f64)> = vec![(52.0, 4.0, 0.7), (-57.63, -173.39, 0.7)];
    let mut rng = Rng(0x7e1e_9407_0000_0025);
    let mut candidates: Vec<(f64, f64, f64)> = (0..20_000)
        .map(|_| {
            let lat = rng.range(-1.0, 1.0).asin().to_degrees();
            let lon = rng.range(-180.0, 180.0);
            let pos = geodetic_to_ecef(Geodetic::from_degrees(lat, lon, height));
            let c = c_term_f64(pos);
            ((c_term_f32(pos) - c).abs() / c.sqrt(), lat, lon)
        })
        .collect();
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
    for &(_, lat, lon) in &candidates[..3] {
        sites.push((lat, lon, rng.range(0.0, core::f64::consts::TAU)));
    }

    let mut eng = engine(n, n, OutputMode::LinearHdr);
    for &(lat, lon, heading) in &sites {
        let g = Geodetic::from_degrees(lat, lon, height);
        let view = View {
            camera: Camera::from_geodetic(g, heading, 0.0, 0.0, fov),
            width: n,
            height: n,
            sun_dir: atlas_geo::surface_normal(g.lat, g.lon),
            sun_illuminance: SUN,
            exposure: 1.0,
        };
        let pos = view.camera.pos;
        let (c, c_naive) = (c_term_f64(pos), c_term_f32(pos));
        let shot = shoot(&mut eng, &view, Features::NONE, 0);

        let (mut worst_gpu, mut worst_naive, mut worst_methods) = (0i64, 0i64, 0.0f64);
        for x in 0..n {
            let sx = x as f64 + 0.5;
            // The f64 prediction, from geodetic altitude alone.
            let truth = boundary_row(n, |sy| ray_dips_below_ellipsoid(pos, screen_ray(&view, sx, sy)));
            // The same horizon by the shader's method in f64: must agree.
            let quadratic = boundary_row(n, |sy| quadratic_hit(&view, sx, sy, c));
            worst_methods = worst_methods.max((truth - quadratic).abs());
            // Where single-precision c would put it.
            let naive = boundary_row(n, |sy| quadratic_hit(&view, sx, sy, c_naive));
            let row = first_row_below(truth);
            worst_naive = worst_naive.max((first_row_below(naive) - row).abs());
            let gpu = (0..n).find(|&y| is_lit(shot.at(x, y))).expect("ground in every column") as i64;
            worst_gpu = worst_gpu.max((gpu - row).abs());
        }
        println!(
            "{lat:9.4} {lon:9.4}: c {c:.4e}, f32 c off by {:+.3e}; naive horizon off by {worst_naive} px, GPU off by {worst_gpu} px, methods differ by {worst_methods:.2e} px",
            c_naive - c
        );
        assert!(worst_methods < 1.0e-3, "{lat} {lon}: geodetic and quadratic f64 horizons differ by {worst_methods} px");
        // The test's own teeth: single-precision c would fail it here.
        assert!(worst_naive >= 2, "{lat} {lon}: f32 c would move the horizon by only {worst_naive} px; this site proves nothing");
        assert!(worst_gpu <= 1, "{lat} {lon}: rendered horizon is {worst_gpu} px from the f64 prediction");
    }
}

/// Camera at `pos` looking along `forward`, rolled by `roll` about it.
fn aimed_camera(pos: DVec3, forward: DVec3, roll: f64, fov_y: f64) -> Camera {
    let forward = forward.normalize();
    let hint = if forward.cross(DVec3::Z).length() > 0.1 { DVec3::Z } else { DVec3::X };
    let mut cam = Camera::look_at(pos, pos + forward, hint, fov_y);
    cam.orient = cam.orient.mul(DQuat::from_axis_angle(DVec3::Z, roll)).normalize();
    cam
}

/// Direction from `pos` to the limb at `azimuth` (radians from local north,
/// towards east), found with the geodetic hit test.
fn limb_direction(pos: DVec3, azimuth: f64) -> DVec3 {
    let g = atlas_geo::ecef_to_geodetic(pos);
    let (_, north, _) = atlas_geo::enu_basis(g.lat, g.lon);
    let nadir = -pos.normalize();
    let e1 = (north - nadir * north.dot(nadir)).normalize();
    let e2 = nadir.cross(e1);
    let side = e1 * azimuth.cos() + e2 * azimuth.sin();
    let dir = |theta: f64| nadir * theta.cos() + side * theta.sin();
    let (mut lo, mut hi) = (0.0, core::f64::consts::FRAC_PI_2 + 0.05);
    assert!(ray_dips_below_ellipsoid(pos, dir(lo)) && !ray_dips_below_ellipsoid(pos, dir(hi)));
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if ray_dips_below_ellipsoid(pos, dir(mid)) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    dir(0.5 * (lo + hi))
}

/// A view with the sun exactly behind the camera (atmosphere off): every
/// visible point of the ellipsoid is then lit, so lit pixels are hit pixels.
/// For a visible point p with outward normal n, n·(cam − p) > 0; the
/// ellipsoid is convex and contains the centre, so n·p > 0; hence
/// n·cam > n·p > 0 and n·sun > 0. The dimmest visible ground, at the limb
/// from 30 000 km, has n·sun ≥ b / |cam| ≈ 0.17.
fn sun_behind(camera: Camera, width: u32, height: u32) -> View {
    View { camera, width, height, sun_dir: camera.pos.normalize(), sun_illuminance: SUN, exposure: 1.0 }
}

#[derive(Default)]
struct SilhouetteCheck {
    judged: usize,
    unjudged: usize,
    mismatches: usize,
    judged_hits: usize,
    judged_misses: usize,
    /// Pairs of 4-neighbours whose reference centres disagree: the length of
    /// the limb in the frame, in pixel edges.
    edges: usize,
    first_mismatch: Option<(u32, u32, bool)>,
}

/// Every pixel whose reference is the same at its centre and ±0.05 px from it
/// in x and y is judged, and must match exactly.
fn check_silhouette(view: &View, shot: &Shot) -> SilhouetteCheck {
    let (w, h) = (view.width, view.height);
    let pos = view.camera.pos;
    let hit = |sx: f64, sy: f64| ray_dips_below_ellipsoid(pos, screen_ray(view, sx, sy));
    let centre: Vec<bool> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| hit(x as f64 + 0.5, y as f64 + 0.5)).collect();
    let mut c = SilhouetteCheck::default();
    for y in 0..h {
        for x in 0..w {
            let here = centre[(y * w + x) as usize];
            if x + 1 < w && centre[(y * w + x + 1) as usize] != here {
                c.edges += 1;
            }
            if y + 1 < h && centre[((y + 1) * w + x) as usize] != here {
                c.edges += 1;
            }
            let (sx, sy) = (x as f64 + 0.5, y as f64 + 0.5);
            const E: f64 = 0.05;
            let stable = [(E, 0.0), (-E, 0.0), (0.0, E), (0.0, -E)].iter().all(|&(dx, dy)| hit(sx + dx, sy + dy) == here);
            if !stable {
                c.unjudged += 1;
                continue;
            }
            c.judged += 1;
            if here {
                c.judged_hits += 1;
            } else {
                c.judged_misses += 1;
            }
            if is_lit(shot.at(x, y)) != here {
                c.mismatches += 1;
                c.first_mismatch.get_or_insert((x, y, here));
            }
        }
    }
    c
}

#[test]
fn e2e_silhouette_matches_geodetic_reference_to_a_tenth_of_a_pixel() {
    let _gpu = gpu_lock();
    let (w, h) = (160, 120);
    let deg = |d: f64| d.to_radians();
    let at = |lat: f64, lon: f64, height: f64| geodetic_to_ecef(Geodetic::from_degrees(lat, lon, height));

    // Poles and the date line, then seeded random poses.
    let mut poses: Vec<(String, Camera)> = Vec::new();
    let mut fixed = |name: &str, cam: Camera| poses.push((name.to_string(), cam));
    let p = at(90.0, 0.0, 2.0);
    fixed("north pole, 2 m, horizon", aimed_camera(p, limb_direction(p, 0.3), 0.0, deg(1.0)));
    let p = at(-90.0, 0.0, 400e3);
    fixed("south pole, 400 km, limb", aimed_camera(p, limb_direction(p, 2.0), 0.4, deg(30.0)));
    let p = at(90.0, 0.0, 3.0e7);
    fixed("north pole, 30 000 km, whole disc", aimed_camera(p, -p, 0.0, deg(30.0)));
    let p = at(-89.9, 180.0, 1.0e6);
    fixed("near the south pole on the date line, 1000 km, limb", aimed_camera(p, limb_direction(p, 0.0), -1.0, deg(20.0)));
    let p = at(0.0, 180.0, 3.0e7);
    fixed("date line, 30 000 km, whole disc", aimed_camera(p, -p, 0.7, deg(25.0)));
    let p = at(-10.0, 180.0, 10e3);
    fixed("date line, 10 km, limb to the west", aimed_camera(p, limb_direction(p, deg(-90.0)), 0.0, deg(8.0)));
    let p = at(60.0, -179.999, 2.0);
    fixed("date line, 2 m, horizon to the west", aimed_camera(p, limb_direction(p, deg(-90.0)), 0.2, deg(0.5)));
    let p = at(0.0, 180.0, 2.0);
    fixed("date line, 2 m, horizon to the north", aimed_camera(p, limb_direction(p, 0.0), 0.0, deg(3.0)));
    let fixed_count = poses.len();

    let mut rng = Rng(0x51_1407_7e77_e000);
    for i in 0..64 {
        // Altitude log-uniform from 2 m to 30 000 km, position anywhere,
        // field of view log-uniform from 0.5° to 120°.
        let altitude = 2.0 * (1.5e7f64).powf(rng.unit());
        let lat = rng.range(-1.0, 1.0).asin().to_degrees();
        let lon = rng.range(-180.0, 180.0);
        let fov = deg(0.5 * 240.0f64.powf(rng.unit()));
        let p = at(lat, lon, altitude);
        let cam = if i % 4 == 3 {
            // Any attitude.
            let orient = DQuat::from_axis_angle(rng.direction(), rng.range(0.0, core::f64::consts::TAU));
            Camera { pos: p, orient, fov_y: fov }
        } else {
            // Aimed near the limb in a random direction, offset by up to 35 %
            // of the half field of view, any roll.
            let limb = limb_direction(p, rng.range(0.0, core::f64::consts::TAU));
            let u1 = limb.cross(if limb.cross(DVec3::Z).length() > 0.1 { DVec3::Z } else { DVec3::X }).normalize();
            let u2 = limb.cross(u1);
            let k = 0.35 * (fov * 0.5).tan();
            let forward = limb + u1 * (k * rng.range(-1.0, 1.0)) + u2 * (k * rng.range(-1.0, 1.0));
            aimed_camera(p, forward, rng.range(0.0, core::f64::consts::TAU), fov)
        };
        poses.push((format!("random {i}: {lat:.3} {lon:.3} at {altitude:.1} m, fov {:.2}°", fov.to_degrees()), cam));
    }

    let mut eng = engine(w, h, OutputMode::LinearHdr);
    let (mut judged, mut total, mut edges) = (0usize, 0usize, 0usize);
    for (k, (name, cam)) in poses.iter().enumerate() {
        let view = sun_behind(*cam, w, h);
        let shot = shoot(&mut eng, &view, Features::NONE, 0);
        let c = check_silhouette(&view, &shot);
        assert_eq!(
            c.mismatches, 0,
            "{name}: {} judged pixels disagree, first at {:?} (x, y, reference hit)",
            c.mismatches, c.first_mismatch
        );
        // A horizon that runs along a pixel row can leave a good part of one
        // row unjudged, never more than that.
        assert!(c.unjudged <= w as usize, "{name}: {} pixels not judged", c.unjudged);
        // Every pose aimed at the limb shows it, with ground and sky.
        let any_attitude = k >= fixed_count && (k - fixed_count) % 4 == 3;
        if !any_attitude {
            assert!(
                c.judged_hits >= 100 && c.judged_misses >= 100 && c.edges >= 50,
                "{name}: {} hits, {} misses, {} limb edges: the limb is not in view",
                c.judged_hits,
                c.judged_misses,
                c.edges
            );
        }
        judged += c.judged;
        total += c.judged + c.unjudged;
        edges += c.edges;
    }
    println!("{} poses: judged {judged} of {total} pixels, {edges} pixel edges on the limb, 0 mismatches", poses.len());
    // Nearly everything is judged (measured: 99.94 %). The limb is long
    // enough for statistics: displaced by a tenth of a pixel it would flip
    // the pixel at about every tenth edge, over a thousand in the sweep.
    assert_eq!(total, poses.len() * (w * h) as usize);
    assert!(judged * 1000 >= total * 999, "only {judged} of {total} pixels judged");
    assert!(edges > 10_000, "only {edges} pixel edges on the limb in the whole sweep");
}
