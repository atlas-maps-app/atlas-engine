//! Independent CPU reference for the globe, in `f64`, in real ECEF space.
//!
//! It deliberately shares no code with the shader path: the shader works in
//! scaled "unit space" from packed `f32` push constants; this works on the
//! ellipsoid itself through `atlas_geo`. Agreement between the two is the
//! evidence that the GPU image is geometrically right.
//!
//! How far that independence goes (stated after the milestone-1 review):
//! [`render`] shares no *code* with the shader, but it shares *methods*.
//! `atlas_geo::ray_ellipsoid` scales space to the unit sphere exactly as the
//! shader does (in `f64` instead of `f32`), [`pixel_ray`] is the same pinhole
//! model as the vertex shader, and the graticule coverage in [`render`] is a
//! transcription of the shader's antialiasing formula. A mistake made in the
//! same way in both would pass every test built on [`render`] alone.
//!
//! The geometry functions at the end of this file avoid those shared methods
//! (they serve `tests/e2e/tests/geometry_strict.rs`):
//! [`ray_dips_below_ellipsoid`] decides hit or miss from the geodetic altitude
//! along the ray (`atlas_geo::ecef_to_geodetic`), never from the ellipsoid
//! quadratic; [`project`] maps world points *forward* to the screen, the
//! inverse direction of the ray model. The pinhole model itself is pinned to
//! closed-form limb sizes in that file, which need no ray casting.

use atlas_frame::View;
use atlas_geo::{WGS84_A, WGS84_B, ecef_to_geodetic, ray_ellipsoid, surface_normal};
use atlas_globe::{ALBEDO, GRATICULE_COLOR, GRATICULE_MAX_LAT_DEG, GRATICULE_OPACITY, GRATICULE_STEP_DEG};
use atlas_math::DVec3;

#[derive(Clone, Copy, Debug, Default)]
pub struct RefPixel {
    /// The pixel-centre ray hits the ellipsoid in front of the camera.
    pub hit: bool,
    /// Expected scene-linear colour (atmosphere off).
    pub rgb: [f64; 3],
    /// Graticule coverage in [0, 1] (0 when the graticule is off).
    pub line: f64,
    /// Geodetic latitude/longitude of the hit point, radians.
    pub lat: f64,
    pub lon: f64,
    /// Distance from the camera to the hit point, metres.
    pub t: f64,
    /// Cosine between the surface normal and the sun.
    pub n_dot_l: f64,
}

pub struct Reference {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<RefPixel>,
}

impl Reference {
    #[inline]
    pub fn at(&self, x: u32, y: u32) -> &RefPixel {
        &self.pixels[(y * self.width + x) as usize]
    }

    /// True when `hit` differs anywhere in the (2r+1)² neighbourhood: such
    /// pixels straddle the silhouette and are judged leniently.
    pub fn on_silhouette(&self, x: u32, y: u32, r: i32) -> bool {
        let here = self.at(x, y).hit;
        for dy in -r..=r {
            for dx in -r..=r {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if nx < 0 || ny < 0 || nx >= self.width as i32 || ny >= self.height as i32 {
                    continue;
                }
                if self.at(nx as u32, ny as u32).hit != here {
                    return true;
                }
            }
        }
        false
    }

    pub fn hit_count(&self) -> usize {
        self.pixels.iter().filter(|p| p.hit).count()
    }
}

/// Direction of the ray through the centre of pixel (x, y), not normalised
/// (forward component 1), in ECEF.
pub fn pixel_ray(view: &View, x: u32, y: u32) -> DVec3 {
    let cam = &view.camera;
    let tan_y = (cam.fov_y * 0.5).tan();
    let tan_x = tan_y * view.width as f64 / view.height as f64;
    let ndc_x = (x as f64 + 0.5) / view.width as f64 * 2.0 - 1.0;
    let ndc_y = (y as f64 + 0.5) / view.height as f64 * 2.0 - 1.0;
    cam.forward() + cam.right() * (ndc_x * tan_x) - cam.up() * (ndc_y * tan_y)
}

/// Renders the globe (no atmosphere) on the CPU.
pub fn render(view: &View, graticule: bool) -> Reference {
    render_with(view, graticule, &|_| ALBEDO)
}

/// [`render`] with an albedo for every place on the ground, given in ECEF.
pub fn render_with(view: &View, graticule: bool, albedo_at: &dyn Fn(DVec3) -> [f64; 3]) -> Reference {
    let cam = &view.camera;
    let tan_y = (cam.fov_y * 0.5).tan();
    let pixel_angle = 2.0 * tan_y / view.height as f64;
    let mut pixels = Vec::with_capacity((view.width * view.height) as usize);
    for y in 0..view.height {
        for x in 0..view.width {
            let ray = pixel_ray(view, x, y);
            let ray_len = ray.length();
            let dir = ray * (1.0 / ray_len);
            let mut px = RefPixel::default();
            let hit = ray_ellipsoid(cam.pos, dir).map(|(t_near, _)| t_near).filter(|&t_near| t_near > 0.0);
            if let Some(t_near) = hit {
                let p = cam.pos + dir * t_near;
                let g = ecef_to_geodetic(p);
                let n = surface_normal(g.lat, g.lon);
                let n_dot_l = n.dot(view.sun_dir).max(0.0);
                let mut albedo = albedo_at(p);
                if graticule {
                    let step = GRATICULE_STEP_DEG.to_radians();
                    let d_lat = (g.lat - (g.lat / step).round() * step).abs();
                    let d_lon = (g.lon - (g.lon / step).round() * step).abs() * g.lat.cos();
                    let dist = if g.lat.abs() < GRATICULE_MAX_LAT_DEG.to_radians() { d_lat.min(d_lon) } else { d_lat };
                    let cos_i = (-dir.dot(n)).max(0.05);
                    let w = (t_near / WGS84_A * pixel_angle / (ray_len * cos_i)).max(1e-9);
                    px.line = (1.5 - dist / w).clamp(0.0, 1.0);
                    for c in 0..3 {
                        albedo[c] += (GRATICULE_COLOR[c] - albedo[c]) * px.line * GRATICULE_OPACITY;
                    }
                }
                let k = view.sun_illuminance as f64 / core::f64::consts::PI * n_dot_l * view.exposure as f64;
                px.hit = true;
                px.rgb = [albedo[0] * k, albedo[1] * k, albedo[2] * k];
                px.lat = g.lat;
                px.lon = g.lon;
                px.t = t_near;
                px.n_dot_l = n_dot_l;
            }
            pixels.push(px);
        }
    }
    Reference { width: view.width, height: view.height, pixels }
}

/// Narkowicz ACES fit (must match `tonemap_aces` in globe.frag).
pub fn tonemap_aces(x: f64) -> f64 {
    ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
}

/// IEC 61966-2-1 sRGB encoding.
pub fn srgb_oetf(x: f64) -> f64 {
    if x <= 0.003_130_8 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }
}

/// And the other way round.
pub fn srgb_eotf(v: f64) -> f64 {
    if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// SMPTE ST 2084 (PQ) encoding of luminance / 10 000 cd/m².
pub fn pq_oetf(y: f64) -> f64 {
    let (m1, m2) = (2610.0 / 16384.0, 2523.0 / 4096.0 * 128.0);
    let (c1, c2, c3) = (3424.0 / 4096.0, 2413.0 / 4096.0 * 32.0, 2392.0 / 4096.0 * 32.0);
    let p = y.clamp(0.0, 1.0).powf(m1);
    ((c1 + c2 * p) / (1.0 + c3 * p)).powf(m2)
}

/// BT.709 to BT.2020 primaries (ITU-R BT.2087).
pub fn bt709_to_bt2020(c: [f64; 3]) -> [f64; 3] {
    [
        0.6274 * c[0] + 0.3293 * c[1] + 0.0433 * c[2],
        0.0691 * c[0] + 0.9195 * c[1] + 0.0114 * c[2],
        0.0164 * c[0] + 0.0880 * c[1] + 0.8956 * c[2],
    ]
}

// ---------------------------------------------------------------------------
// Geometry without the unit sphere.
// ---------------------------------------------------------------------------

/// Direction of the ray through the continuous screen position (`sx`, `sy`)
/// in pixels from the top-left corner of the image: pixel (x, y) covers
/// [x, x + 1) × [y, y + 1) and its centre is (x + 0.5, y + 0.5). Not
/// normalised (forward component 1), in ECEF. The camera model is the
/// documented one: a pinhole with vertical field of view `fov_y` and square
/// pixels.
pub fn screen_ray(view: &View, sx: f64, sy: f64) -> DVec3 {
    let cam = &view.camera;
    let tan_y = (cam.fov_y * 0.5).tan();
    let tan_x = tan_y * view.width as f64 / view.height as f64;
    let ndc_x = sx / view.width as f64 * 2.0 - 1.0;
    let ndc_y = sy / view.height as f64 * 2.0 - 1.0;
    cam.forward() + cam.right() * (ndc_x * tan_x) - cam.up() * (ndc_y * tan_y)
}

/// Continuous screen position (same convention as [`screen_ray`]) of the
/// world point `p`, by central projection; `None` when `p` is not in front
/// of the camera.
pub fn project(view: &View, p: DVec3) -> Option<(f64, f64)> {
    let cam = &view.camera;
    let v = p - cam.pos;
    let z = v.dot(cam.forward());
    if z <= 0.0 {
        return None;
    }
    let tan_y = (cam.fov_y * 0.5).tan();
    let tan_x = tan_y * view.width as f64 / view.height as f64;
    let ndc_x = v.dot(cam.right()) / (z * tan_x);
    let ndc_y = -v.dot(cam.up()) / (z * tan_y);
    Some(((ndc_x + 1.0) * 0.5 * view.width as f64, (ndc_y + 1.0) * 0.5 * view.height as f64))
}

/// Geodetic altitude at `p` and its rate of change along `dir`. The gradient
/// of the geodetic altitude is the surface normal at the foot point, so the
/// rate is `n · dir`.
fn altitude_and_slope(p: DVec3, dir: DVec3) -> (f64, f64) {
    let g = ecef_to_geodetic(p);
    (g.height, surface_normal(g.lat, g.lon).dot(dir))
}

/// Whether the ray `origin + t · dir`, `t > 0`, passes below the WGS84
/// ellipsoid. `origin` must be above the ellipsoid.
///
/// Decided from the geodetic altitude alone (`atlas_geo::ecef_to_geodetic`):
/// the ray hits exactly when its lowest point is below the surface. No
/// ellipsoid quadratic, no scaled space. Two exact shortcuts come first: a
/// line that stays outside the sphere of radius `a` misses, and a ray that
/// enters the sphere of radius `b` in front of the camera hits.
///
/// Between those, every point considered is at least `b` from the centre, so
/// the geodetic altitude is the signed distance to the ellipsoid there, which
/// is convex along any line (the ellipsoid is convex). Each evaluation gives
/// the altitude and its slope; the two tangents at the ends of the bracket
/// bound the altitude from below, so the search stops as soon as a point
/// below the surface is found (hit) or the lower bound is above it (miss).
pub fn ray_dips_below_ellipsoid(origin: DVec3, dir: DVec3) -> bool {
    let dd = dir.dot(dir);
    let tc = -origin.dot(dir) / dd;
    let closest = origin + dir * tc;
    let r2 = closest.dot(closest);
    let a2 = WGS84_A * WGS84_A;
    if r2 >= a2 {
        return false;
    }
    if tc > 0.0 && r2 < WGS84_B * WGS84_B {
        return true;
    }
    // The part of the ray inside the sphere of radius a.
    let half = ((a2 - r2) / dd).sqrt();
    let (mut t0, mut t1) = ((tc - half).max(0.0), tc + half);
    if t1 <= 0.0 {
        return false;
    }
    let (mut h0, mut g0) = altitude_and_slope(origin + dir * t0, dir);
    if h0 < 0.0 {
        return true;
    }
    if g0 >= 0.0 {
        return false; // rising from the start: the lowest point is t0
    }
    let (mut h1, mut g1) = altitude_and_slope(origin + dir * t1, dir);
    if h1 < 0.0 {
        return true;
    }
    if g1 <= 0.0 {
        return false; // still falling where it leaves the sphere of radius a
    }
    let min_width = 1.0e-7 / dd.sqrt(); // 0.1 µm along the ray
    for _ in 0..400 {
        // h lies above both tangents; they cross at tx.
        let tx = (h1 - h0 + g0 * t0 - g1 * t1) / (g0 - g1);
        if h0 + g0 * (tx - t0) > 0.0 {
            return false;
        }
        let width = t1 - t0;
        if width < min_width {
            break;
        }
        // For a parabola tx is the midpoint; keep it, but never let a step
        // shrink the bracket by less than 5 %.
        let t = if tx > t0 + 0.05 * width && tx < t1 - 0.05 * width { tx } else { t0 + 0.5 * width };
        let (h, g) = altitude_and_slope(origin + dir * t, dir);
        if h < 0.0 {
            return true;
        }
        if g < 0.0 {
            (t0, h0, g0) = (t, h, g);
        } else {
            (t1, h1, g1) = (t, h, g);
        }
    }
    // Tangent to within 0.1 µm: decide by the lowest point found.
    h0.min(h1) < 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_functions_hit_published_points() {
        // sRGB: mid grey 0.2140 linear <-> 0.5 encoded; continuity at the knee.
        assert!((srgb_oetf(0.214_041_14) - 0.5).abs() < 1e-6);
        assert!((srgb_oetf(0.003_130_8) - 12.92 * 0.003_130_8).abs() < 1e-7);
        assert_eq!(srgb_oetf(0.0), 0.0);
        assert!((srgb_oetf(1.0) - 1.0).abs() < 1e-12);
        // PQ: 100 cd/m² -> 0.5081, 10 000 -> 1, 0 -> ~0 (c1^m2 offset is tiny).
        assert!((pq_oetf(0.01) - 0.508_078).abs() < 1e-5, "{}", pq_oetf(0.01));
        assert!((pq_oetf(1.0) - 1.0).abs() < 1e-12);
        assert!(pq_oetf(0.0) < 1e-6);
        // White stays white across the primaries conversion (rows sum to 1).
        let w = bt709_to_bt2020([1.0, 1.0, 1.0]);
        assert!(w.iter().all(|v| (v - 1.0).abs() < 1e-3));
    }
}
