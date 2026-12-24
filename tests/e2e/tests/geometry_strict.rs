//! Strict geometry: tests that close the holes the milestone-1 review found
//! in `globe_geometry.rs`.

#![forbid(unsafe_code)]

use atlas_camera::Camera;
use atlas_frame::{Features, OutputMode, View};
use atlas_geo::{Geodetic, WGS84_A, WGS84_B, geodetic_to_ecef};
use atlas_math::{DQuat, DVec3};
use e2e::reference::{project, ray_dips_below_ellipsoid, screen_ray};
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
            density: 1.0,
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
    View { camera, width, height, density: 1.0, sun_dir: camera.pos.normalize(), sun_illuminance: SUN, exposure: 1.0 }
}

#[derive(Default, Debug)]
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
    // Long lenses at middle latitudes: one pixel is 2.9e-5 rad, so an error
    // of 1e-5 in the scale of a ray direction is a sixth of a pixel here.
    let p = at(45.0, 30.0, 10e3);
    fixed("telephoto, 10 km, limb to the north", aimed_camera(p, limb_direction(p, 0.0), 0.3, deg(0.2)));
    let p = at(-50.0, -70.0, 1.0e6);
    fixed("telephoto, 1000 km, limb to the south", aimed_camera(p, limb_direction(p, deg(180.0)), 1.2, deg(0.2)));
    let p = at(35.0, 140.0, 300.0);
    fixed("telephoto, 300 m, horizon to the north-east", aimed_camera(p, limb_direction(p, deg(45.0)), -0.4, deg(0.2)));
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

/// From as far away as one likes, through a lens that makes up for it. In `f32` the way to the
/// globe's edge, computed as from near by, is a difference of two numbers as large as the
/// square of the distance: it was off by up to a pixel from the Moon (60 radii away) and by 47
/// from 1000. Pixels are no smaller than 3.3e-6 radians here, a lens of 0.2 degrees on 1080
/// rows: what `f32` makes of the direction of a ray is 0.04 of that at most.
#[test]
fn e2e_silhouette_is_as_exact_from_far_away() {
    silhouettes_from_far_away(Rng(0xfa7_ed6e), |_| 3.3e-6);
}

/// The same through telescopes that show a hundred metres of the ground in a pixel, from the
/// Moon as well as from 4500 radii: pixels of down to 3.5e-9 radians. A direction in 32 bits is right to
/// 2e-8 at best, but how far a ray goes aside from the middle of the picture is so small then that
/// it is known much better than that, and so is where the ray passes the Earth. (With every ray
/// starting out from the viewer 2 % of the pixels at the edge were wrong for pixels of 6e-7 radians.)
#[test]
fn e2e_silhouette_is_as_exact_through_a_telescope() {
    silhouettes_from_far_away(Rng(0x7e1e_5c0b), |radii| 100.0 / (radii * WGS84_A));
}

/// `smallest` says how small pixels are at least, in radians, seen from so many radii away.
fn silhouettes_from_far_away(mut rng: Rng, smallest: impl Fn(f64) -> f64) {
    let _gpu = gpu_lock();
    let (w, h) = (160, 120);
    let mut eng = engine(w, h, OutputMode::LinearHdr);
    // On both sides of where the shader changes how it computes, and then up to 4500 radii.
    let fixed = [1.3, 1.41, 1.4141, 1.4143, 1.42, 1.6];
    let (mut judged, mut edges) = (0usize, 0usize);
    for n in 0..100 {
        let radii = fixed.get(n).copied().unwrap_or_else(|| 1.5 * 3000.0f64.powf(rng.unit()));
        let p = rng.direction() * (radii * WGS84_A);
        // From the smallest pixels to those of which 80 are the whole globe.
        let widest = 2.0 * (1.0 / radii).asin() / 80.0;
        let smallest = smallest(radii);
        let pixel = smallest * (widest / smallest).powf(rng.unit());
        let limb = limb_direction(p, rng.range(0.0, core::f64::consts::TAU));
        let camera = aimed_camera(p, limb, rng.range(0.0, core::f64::consts::TAU), 2.0 * (pixel * 0.5 * f64::from(h)).atan());
        let view = sun_behind(camera, w, h);
        let c = check_silhouette(&view, &shoot(&mut eng, &view, Features::NONE, 0));
        let name = format!("view {n}, {radii:.4} radii away, pixels of {pixel:.2e}");
        assert_eq!(c.mismatches, 0, "{name}: {} judged pixels disagree, first at {:?}", c.mismatches, c.first_mismatch);
        assert!(c.unjudged <= w as usize && c.judged_hits >= 100 && c.judged_misses >= 100 && c.edges >= 50, "{name}: {c:?}");
        (judged, edges) = (judged + c.judged, edges + c.edges);
    }
    assert!(judged > 1_900_000 && edges > 15_000, "{judged} pixels judged, {edges} pixel edges on the limb");
}

/// An axis-aligned ellipse in the image, in pixels from the top-left corner.
#[derive(Clone, Copy, Debug)]
struct ImageEllipse {
    cx: f64,
    cy: f64,
    /// Horizontal and vertical semi-axes.
    ax: f64,
    ay: f64,
}

impl ImageEllipse {
    fn contains(&self, x: f64, y: f64) -> bool {
        let (u, v) = ((x - self.cx) / self.ax, (y - self.cy) / self.ay);
        u * u + v * v < 1.0
    }
}

/// Size and place of the lit region from its first and second moments. For a
/// filled ellipse the variance along a semi-axis r is r²/4, so r = 2 σ. Every
/// limb pixel contributes, so the rounding of the outline to whole pixels
/// mostly averages out: a few hundredths of a pixel remain.
fn measure_ellipse(shot: &Shot) -> ImageEllipse {
    let (mut n, mut sx, mut sy, mut sxx, mut syy) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for y in 0..shot.height {
        for x in 0..shot.width {
            if is_lit(shot.at(x, y)) {
                let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                n += 1.0;
                sx += px;
                sy += py;
                sxx += px * px;
                syy += py * py;
            }
        }
    }
    assert!(n > 0.0, "nothing is lit");
    let (mx, my) = (sx / n, sy / n);
    ImageEllipse { cx: mx, cy: my, ax: 2.0 * (sxx / n - mx * mx).sqrt(), ay: 2.0 * (syy / n - my * my).sqrt() }
}

#[test]
fn e2e_limb_has_the_closed_form_size() {
    let _gpu = gpu_lock();
    // What is derived here, without casting a ray:
    //
    // The limb is where lines from the camera C touch the ellipsoid
    // (x² + y²)/a² + z²/b² = 1. Those points lie in the polar plane of C.
    //
    // On the polar axis, C = (0, 0, d): the plane is z = b²/d. The limb is a
    // circle of radius a √(1 − b²/d²) at distance d − b²/d = (d² − b²)/d, so
    // its angular radius θ has tan θ = a / √(d² − b²).
    //
    // In the equatorial plane, C = (d, 0, 0): the plane is x = a²/d and the
    // limb there is the ellipse y²/a² + z²/b² = 1 − a²/d², at distance
    // (d² − a²)/d. Divided by the distance: an ellipse with the semi-axes
    // a / √(d² − a²) along the equator and b / √(d² − a²) along the axis.
    //
    // A pinhole image is that same picture scaled by the focal length in
    // pixels, F = (H/2) / tan(fov_y/2): the definition of the field of view
    // (the top edge is fov_y/2 above the centre), with square pixels.
    //
    // Turned away from the centre by δ, a cone of half angle θ is cut by the
    // image plane in an ellipse from tan(δ − θ) to tan(δ + θ) along the turn;
    // its other semi-axis is sin θ / √(cos²θ − sin²δ). (Put X = tan(angle)
    // into the cone (cos δ + X sin δ)² = cos²θ (1 + X² + Y²), maximise Y.)
    let a = WGS84_A;
    let b = WGS84_B;
    let deg = |v: f64| v.to_radians();
    let polar_tan = |d: f64| a / (d * d - b * b).sqrt();
    let focal = |h: u32, fov: f64| 0.5 * h as f64 / (0.5 * fov).tan();

    // Camera at `pos` with the Earth's centre `turn` radians from the image
    // centre towards image +x (right).
    let camera = |pos: DVec3, up: DVec3, turn: f64, fov_y: f64| {
        let f = -pos.normalize();
        let r = f.cross(up).normalize();
        let forward = f * turn.cos() - r * turn.sin();
        let right = r * turn.cos() + f * turn.sin();
        Camera { pos, orient: DQuat::from_axes(right, right.cross(forward), -forward), fov_y }
    };
    let equator = |lon: f64| DVec3::new(deg(lon).cos(), deg(lon).sin(), 0.0);
    let centred = |w: u32, h: u32, ax: f64, ay: f64| ImageEllipse { cx: 0.5 * w as f64, cy: 0.5 * h as f64, ax, ay };

    let mut cases: Vec<(&str, Camera, u32, u32, ImageEllipse)> = Vec::new();

    // Polar axis: a circle, in landscape and portrait, narrow and very wide.
    let (d, w, h, fov) = (3.0 * a, 640, 480, deg(50.0));
    let r = focal(h, fov) * polar_tan(d);
    cases.push(("north pole, 3 radii", camera(DVec3::Z * d, DVec3::X, 0.0, fov), w, h, centred(w, h, r, r)));
    let (d, w, h, fov) = (1.2 * a, 480, 640, deg(130.0));
    let r = focal(h, fov) * polar_tan(d);
    cases.push(("south pole, 1.2 radii, portrait, 130°", camera(DVec3::Z * -d, equator(77.0), 0.0, fov), w, h, centred(w, h, r, r)));

    // Equatorial plane: wider along the equator than along the axis.
    let (d, w, h, fov) = (10.0 * a, 640, 640, deg(12.0));
    let k = focal(h, fov) / (d * d - a * a).sqrt();
    cases.push(("equator, 10 radii", camera(equator(30.0) * d, DVec3::Z, 0.0, fov), w, h, centred(w, h, k * a, k * b)));
    // The same with the axis of the Earth lying across the image.
    let (d, w, h, fov) = (2.0 * a, 640, 480, deg(75.0));
    let k = focal(h, fov) / (d * d - a * a).sqrt();
    let east = DVec3::Z.cross(equator(200.0));
    cases.push(("equator, 2 radii, on its side", camera(equator(200.0) * d, east, 0.0, fov), w, h, centred(w, h, k * b, k * a)));

    // Off the image centre: pins the projection away from the axis.
    let (d, w, h, fov, turn) = (3.0 * a, 640, 480, deg(70.0), deg(20.0));
    let theta = polar_tan(d).atan();
    let f = focal(h, fov);
    let (near, far) = (f * (turn - theta).tan(), f * (turn + theta).tan());
    let off_axis = ImageEllipse {
        cx: 0.5 * w as f64 + 0.5 * (near + far),
        cy: 0.5 * h as f64,
        ax: 0.5 * (far - near),
        ay: f * theta.sin() / (theta.cos().powi(2) - turn.sin().powi(2)).sqrt(),
    };
    cases.push(("north pole, 3 radii, 20° off the axis", camera(DVec3::Z * d, DVec3::Y, turn, fov), w, h, off_axis));

    // No focal length at all: when the vertical field of view equals the
    // angular diameter, the disc touches the top and bottom edges.
    let (d, w, h) = (2.5 * a, 768, 512);
    let half = 0.5 * h as f64;
    let fov = 2.0 * polar_tan(d).atan();
    cases.push(("disc as tall as the image", camera(DVec3::Z * d, equator(10.0), 0.0, fov), w, h, centred(w, h, half, half)));

    for (name, cam, w, h, limb) in cases {
        let view = sun_behind(cam, w, h);
        let mut eng = engine(w, h, OutputMode::LinearHdr);
        let shot = shoot(&mut eng, &view, Features::NONE, 0);

        // The derivation, checked numerically against the geodetic hit test:
        // just inside each of the four extremes hits, just outside misses.
        const EPS: f64 = 1.0e-6;
        for (ux, uy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            let at = |s: f64| screen_ray(&view, limb.cx + ux * (limb.ax + s), limb.cy + uy * (limb.ay + s));
            assert!(
                ray_dips_below_ellipsoid(cam.pos, at(-EPS)) && !ray_dips_below_ellipsoid(cam.pos, at(EPS)),
                "{name}: the closed form is not the limb in direction ({ux}, {uy})"
            );
        }

        // Size and place of the rendered disc.
        let m = measure_ellipse(&shot);
        let errors = [m.cx - limb.cx, m.cy - limb.cy, m.ax - limb.ax, m.ay - limb.ay];
        // And every pixel: inside or outside the closed-form outline, unless
        // the outline passes within 0.05 px of the pixel centre.
        let (mut judged, mut wrong) = (0usize, 0usize);
        for y in 0..h {
            for x in 0..w {
                let (sx, sy) = (x as f64 + 0.5, y as f64 + 0.5);
                let inside = limb.contains(sx, sy);
                const E: f64 = 0.05;
                if [(E, 0.0), (-E, 0.0), (0.0, E), (0.0, -E)].iter().any(|&(dx, dy)| limb.contains(sx + dx, sy + dy) != inside) {
                    continue;
                }
                judged += 1;
                wrong += (is_lit(shot.at(x, y)) != inside) as usize;
            }
        }
        println!(
            "{name}: semi-axes {:.3} x {:.3} px; measured minus closed form: centre {:+.4} {:+.4}, semi-axes {:+.4} {:+.4} px; {wrong} of {judged} judged pixels wrong ({} not judged)",
            limb.ax,
            limb.ay,
            errors[0],
            errors[1],
            errors[2],
            errors[3],
            (w * h) as usize - judged
        );
        // The per-pixel check first: it names the sharper failure.
        assert_eq!(
            wrong, 0,
            "{name}: {wrong} of {judged} pixels are on the wrong side of the closed-form limb; size errors {errors:.3?} px"
        );
        assert!(judged * 1000 >= (w * h) as usize * 999, "{name}: only {judged} pixels judged");
        // Measured: 0.046 px at worst, the residue of the whole-pixel outline.
        assert!(
            errors.iter().all(|e| e.abs() < 0.07),
            "{name}: rendered limb differs from the closed form by {errors:.3?} px (centre x, y, semi-axes x, y)"
        );
        if name == "disc as tall as the image" {
            assert!(is_lit(shot.at(w / 2, 0)) && is_lit(shot.at(w / 2, h - 1)), "the disc does not reach the top and bottom edges");
        }
    }
}

/// Red-channel graticule coverage of a pixel in [0, 1], from the same view
/// with and without the lines: (lit colour with / without) goes from 1 to
/// `full` as the line covers the pixel.
fn line_coverage(lines: &Shot, plain: &Shot, x: u32, y: u32) -> f64 {
    let (albedo, line) = (atlas_globe::ALBEDO[0], atlas_globe::GRATICULE_COLOR[0]);
    let full = 1.0 + (line - albedo) * atlas_globe::GRATICULE_OPACITY / albedo;
    let ratio = lines.at(x, y)[0] as f64 / plain.at(x, y)[0] as f64;
    (ratio - 1.0) / (full - 1.0)
}

struct LineMeasurement {
    samples: usize,
    mean_offset: f64,
    worst_offset: f64,
    mean_width: f64,
    min_width: f64,
    max_width: f64,
}

/// Measures the rendered line that follows `point(t)`, `t` in [`t0`, `t1`],
/// near the centre of the image. The line is cut by pixel rows (`by_rows`) or
/// columns. For each cut, the true crossing is the forward projection of the
/// geodetic curve; the rendered one is the intensity-weighted centroid of the
/// coverage across the cut, and the width is the sum of the coverage times
/// the cosine of the line's slant.
fn measure_line(
    view: &View,
    lines: &Shot,
    plain: &Shot,
    by_rows: bool,
    point: &dyn Fn(f64) -> Geodetic,
    (t0, t1): (f64, f64),
    usable: &dyn Fn(f64) -> bool,
) -> LineMeasurement {
    // (along the cut, position of the cut) of the projected curve point.
    let place = |t: f64| {
        let (sx, sy) = project(view, geodetic_to_ecef(point(t))).expect("in front of the camera");
        if by_rows { (sx, sy) } else { (sy, sx) }
    };
    let crossing = |cut: f64| {
        let (mut lo, mut hi) = (t0, t1);
        let rising = place(hi).1 > place(lo).1;
        assert!((place(lo).1 < cut) == rising && (place(hi).1 > cut) == rising, "the curve does not cross cut {cut}");
        for _ in 0..60 {
            let mid = 0.5 * (lo + hi);
            if (place(mid).1 < cut) == rising {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        0.5 * (lo + hi)
    };
    let mut m = LineMeasurement { samples: 0, mean_offset: 0.0, worst_offset: 0.0, mean_width: 0.0, min_width: f64::MAX, max_width: 0.0 };
    let half = if by_rows { view.height } else { view.width } / 2;
    for i in half - 40..half + 40 {
        let cut = i as f64 + 0.5;
        let t = crossing(cut);
        if !usable(t) {
            continue;
        }
        let truth = place(t).0;
        let slope = place(crossing(cut + 0.5)).0 - place(crossing(cut - 0.5)).0;
        let (mut sum, mut moment) = (0.0, 0.0);
        let first = (truth - 12.0).floor() as u32;
        for j in first..first + 25 {
            let c = if by_rows { line_coverage(lines, plain, j, i) } else { line_coverage(lines, plain, i, j) };
            sum += c;
            moment += c * (j as f64 + 0.5 - truth);
        }
        let cos_slant = 1.0 / (1.0 + slope * slope).sqrt();
        let width = sum * cos_slant;
        let offset = if sum > 0.0 { moment / sum * cos_slant } else { f64::INFINITY };
        m.samples += 1;
        m.mean_offset += offset;
        m.worst_offset = m.worst_offset.max(offset.abs());
        m.mean_width += width;
        m.min_width = m.min_width.min(width);
        m.max_width = m.max_width.max(width);
    }
    m.mean_offset /= m.samples as f64;
    m.mean_width /= m.samples as f64;
    m
}

/// Width of a graticule line as `docs/parts/globe.md` states it: the coverage
/// integrated across the line, in pixels.
const GRATICULE_WIDTH_PX: f64 = 2.0;

#[test]
fn e2e_graticule_lines_have_true_places_and_one_width() {
    let _gpu = gpu_lock();
    // Straight down from 300 km, 50° field of view over 256 px: one pixel is
    // 1.09 km on the ground at the image centre. The camera is rolled, so a
    // line crosses the pixel grid at every sub-pixel phase.
    let n = 256;
    let fov = 50.0f64.to_radians();
    let mut eng = engine(n, n, OutputMode::LinearHdr);
    // Measures the line `line_deg` (a meridian or a parallel) in a view of
    // the ground point `at` (degrees) from 300 km away, seen under the
    // elevation angle `elevation` by a camera south of it (90°: from above).
    let mut measure = |at: (f64, f64), elevation: f64, roll: f64, meridian: bool, line_deg: f64| {
        let g = Geodetic::from_degrees(at.0, at.1, 0.0);
        let (_, north, up) = atlas_geo::enu_basis(g.lat, g.lon);
        let (se, ce) = elevation.to_radians().sin_cos();
        let from_ground = up * se - north * ce;
        let target = geodetic_to_ecef(g);
        let mut camera = Camera::look_at(target + from_ground * 300e3, target, north * se + up * ce, fov);
        camera.orient = camera.orient.mul(DQuat::from_axis_angle(DVec3::Z, roll)).normalize();
        let view = View { camera, width: n, height: n, density: 1.0, sun_dir: up, sun_illuminance: SUN, exposure: 1.0 };
        let lines = shoot(&mut eng, &view, Features::GRATICULE, 0);
        let plain = shoot(&mut eng, &view, Features::NONE, 0);
        // Stay 0.15° (15 px from above) away from the lines that cross this one.
        let clear = |t: f64| (t - (t / 10.0).round() * 10.0).abs() > 0.15;
        if meridian {
            let curve = |t: f64| Geodetic::from_degrees(t, line_deg, 0.0);
            measure_line(&view, &lines, &plain, true, &curve, (at.0 - 2.0, at.0 + 3.0), &clear)
        } else {
            let curve = |t: f64| Geodetic::from_degrees(line_deg, t, 0.0);
            let reach = 1.5 / g.lat.cos();
            measure_line(&view, &lines, &plain, false, &curve, (at.1 - reach, at.1 + reach), &clear)
        }
    };

    // From above, rolled, and a little beside the line; then at a slant.
    // (name, elevation, whether the line runs away from the camera, result)
    let mut results: Vec<(String, f64, bool, LineMeasurement)> = Vec::new();
    for (lat, roll) in [(0.3, 0.2), (40.3, -0.15), (60.3, 0.25), (75.0, 0.1), (-40.3, 0.3)] {
        results.push((format!("meridian 10° at latitude {lat}°"), 90.0, false, measure((lat, 10.03), 90.0, roll, true, 10.0)));
    }
    results.push(("meridian 180° at latitude -20.3°".to_string(), 90.0, false, measure((-20.3, 179.97), 90.0, 0.2, true, 180.0)));
    for (line, roll) in [(0.0, 0.2), (40.0, -0.15), (-60.0, 0.25), (80.0, 0.1)] {
        results.push((format!("parallel {line}°"), 90.0, false, measure((line + 0.02, 25.0), 90.0, roll, false, line)));
    }
    for e in [60.0, 45.0, 30.0] {
        results.push((format!("parallel 40° seen at {e}°"), e, false, measure((40.02, 25.0), e, 0.1, false, 40.0)));
        results.push((format!("meridian 10° seen at {e}°"), e, true, measure((44.0, 10.01), e, 0.1, true, 10.0)));
    }

    let (mut narrowest, mut widest) = (f64::MAX, 0.0f64);
    for (name, elevation, receding, m) in &results {
        println!(
            "{name}: {} cuts; offset mean {:+.4} px, worst {:.4} px; width mean {:.4} px, from {:.4} to {:.4}",
            m.samples, m.mean_offset, m.worst_offset, m.mean_width, m.min_width, m.max_width
        );
        assert!(m.samples >= 50, "{name}: only {} cuts measured", m.samples);
        assert!(m.min_width > 0.1, "{name}: a cut has no line within 12 px of the true geodetic position");
        // Places: measured 0.0082 px (mean) and 0.081 px (single cut) at worst.
        assert!(
            m.mean_offset.abs() < 0.02 && m.worst_offset < 0.15,
            "{name}: line centre is off by {:+.4} px on average, {:.4} px at worst",
            m.mean_offset,
            m.worst_offset
        );
        if *receding {
            // Known flaw (docs/parts/globe.md): a line that runs away from the
            // camera is drawn wider, by 1 / sin(elevation). Bounded, not wanted.
            let limit = 1.1 * GRATICULE_WIDTH_PX / elevation.to_radians().sin();
            assert!(
                m.mean_width > 0.98 * GRATICULE_WIDTH_PX && m.mean_width < limit,
                "{name}: receding line is {:.4} px wide, expected {GRATICULE_WIDTH_PX} to {limit:.4}",
                m.mean_width
            );
        } else {
            assert!(
                (m.mean_width - GRATICULE_WIDTH_PX).abs() < 0.02 * GRATICULE_WIDTH_PX,
                "{name}: line is {:.4} px wide, documented {GRATICULE_WIDTH_PX}",
                m.mean_width
            );
            narrowest = narrowest.min(m.mean_width);
            widest = widest.max(m.mean_width);
        }
    }
    // Measured 1.9938 to 2.0134: the Earth's radii of curvature differ by 1 %.
    assert!(widest - narrowest < 0.04, "line widths range from {narrowest:.4} to {widest:.4} px");
}
